//! The licence file and its offline check.
//!
//! A licence is a small JSON file:
//!
//! ```json
//! {
//!   "format": "corelens-licence",
//!   "payload": "<base64 of the licence's own JSON>",
//!   "signature": "<base64 of the Ed25519 signature over those exact bytes>"
//! }
//! ```
//!
//! The signature covers the payload's bytes as issued, so nothing has to be
//! re-serialised the same way to check it. The payload carries the format
//! `version`, the licence `id`, the `customer`, the number of `seats`, the
//! `issued` and `expiry` dates (`YYYY-MM-DD`, UTC, the licence runs to the end
//! of its expiry date), the `features` it grants, and the `machine`: the
//! request code of the one computer it was issued for ([`machine`]).
//!
//! Format version 2 is the first with `machine`, and the only one read: a
//! version 1 licence names no computer and is refused ([`Refusal::Unbound`]).
//!
//! Checking needs only the publisher's public key ([`publisher_key`]), this
//! computer's code and the date: no network, no clock other than the one
//! passed in. Signing lives
//! behind the `issue` feature, which only the issuing tool turns on; the
//! private key is never part of this crate.

mod date;
mod key;
pub mod machine;

use std::fmt;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

pub use date::Date;
pub use ed25519_dalek;
pub use key::{parse_public_key, public_key_text, publisher_key, PUBLISHER_KEY};
pub use machine::{MachineCode, Request};

/// The `format` every licence file names.
pub const FORMAT: &str = "corelens-licence";
/// The payload version this build writes and reads. A licence of a later
/// version is refused rather than half-read, and one of version 1, which is
/// tied to no computer, is refused as such.
pub const VERSION: u32 = 2;
/// The first version, whose licences named no computer.
pub const UNBOUND_VERSION: u32 = 1;

/// The most seats one licence may grant.
pub const MAX_SEATS: u32 = 100_000;
const MAX_CUSTOMER: usize = 200;
const MAX_ID: usize = 64;
const MAX_FEATURE: usize = 64;
const MAX_FEATURES: usize = 64;

/// What a genuine licence says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Licence {
    pub version: u32,
    pub id: String,
    pub customer: String,
    pub seats: u32,
    pub issued: Date,
    pub expiry: Date,
    pub features: Vec<String>,
    /// The request code of the computer this licence is for, as
    /// [`MachineCode`] writes it.
    pub machine: String,
}

impl Licence {
    /// Whether the fields are ones the publisher could have meant: a customer
    /// and an id that are printable text, at least one seat, an expiry on or
    /// after the issue date, and features named in lower-case letters, digits
    /// and dashes, each once.
    pub fn check_fields(&self) -> Result<(), String> {
        if self.version != VERSION {
            return Err(format!(
                "format version {} is not version {VERSION}",
                self.version
            ));
        }
        text_field("customer", &self.customer, MAX_CUSTOMER)?;
        text_field("licence id", &self.id, MAX_ID)?;
        let code = MachineCode::parse(&self.machine)
            .map_err(|e| format!("its computer's request code cannot be used: {e}"))?;
        if code.to_string() != self.machine {
            return Err(format!(
                "its computer's request code is not written as {code}"
            ));
        }
        if self.seats == 0 {
            return Err("a licence grants at least one seat".into());
        }
        if self.seats > MAX_SEATS {
            return Err(format!(
                "{} seats is more than one licence grants ({MAX_SEATS})",
                self.seats
            ));
        }
        if self.expiry < self.issued {
            return Err(format!(
                "it expires ({}) before it was issued ({})",
                self.expiry, self.issued
            ));
        }
        if self.features.len() > MAX_FEATURES {
            return Err(format!(
                "{} features is more than one licence names ({MAX_FEATURES})",
                self.features.len()
            ));
        }
        for (i, f) in self.features.iter().enumerate() {
            let well_formed = !f.is_empty()
                && f.len() <= MAX_FEATURE
                && f.bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
                && !f.starts_with('-')
                && !f.ends_with('-');
            if !well_formed {
                return Err(format!(
                    "feature “{f}” is not a name of lower-case letters, digits and dashes"
                ));
            }
            if self.features[..i].contains(f) {
                return Err(format!("feature “{f}” is named twice"));
            }
        }
        Ok(())
    }

    /// Days from `today` to the expiry date: 0 on the last day, negative once
    /// it has passed.
    pub fn days_left(&self, today: Date) -> i64 {
        today.days_until(self.expiry)
    }

    /// Whether the licence has run out on `today`. It still holds on its
    /// expiry date.
    pub fn is_expired(&self, today: Date) -> bool {
        today > self.expiry
    }

    pub fn has_feature(&self, name: &str) -> bool {
        self.features.iter().any(|f| f == name)
    }

    /// The computer this licence is for. Its form is held by
    /// [`Self::check_fields`], so a licence that was read has one.
    pub fn machine_code(&self) -> Option<MachineCode> {
        MachineCode::parse(&self.machine).ok()
    }
}

fn text_field(what: &str, value: &str, max: usize) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err(format!("the {what} is empty"));
    }
    if value.trim() != value {
        return Err(format!("the {what} begins or ends with a space"));
    }
    if value.chars().count() > max {
        return Err(format!("the {what} is longer than {max} characters"));
    }
    if value.chars().any(char::is_control) {
        return Err(format!("the {what} holds a control character"));
    }
    Ok(())
}

/// Why a licence file was not accepted. Each says it in a sentence a person
/// can act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Not a licence file at all, or one damaged past reading.
    Malformed(String),
    /// The signature does not match the payload under this key: the file was
    /// changed after it was issued, or it was signed with another key.
    BadSignature,
    /// Signed, but by a format version newer than this build reads.
    NewerFormat { version: u64 },
    /// Signed, but its fields do not make a licence.
    Invalid(String),
    /// Genuine, and past its expiry date. The licence is kept so its holder
    /// can still be shown what it was.
    Expired { licence: Licence, days_ago: i64 },
    /// Genuine, and issued for another computer than this one.
    OtherComputer { licence: Licence },
    /// Genuine, but of the first format, which ties a licence to no computer.
    Unbound,
}

impl Refusal {
    /// A short name for the reason, which the window says in its own words.
    pub fn kind(&self) -> &'static str {
        match self {
            Refusal::Malformed(_) => "malformed",
            Refusal::BadSignature => "signature",
            Refusal::NewerFormat { .. } => "newer",
            Refusal::Invalid(_) => "invalid",
            Refusal::Expired { .. } => "expired",
            Refusal::OtherComputer { .. } => "otherComputer",
            Refusal::Unbound => "unbound",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Malformed(why) => write!(f, "This is not a readable Corelens licence file: {why}."),
            Refusal::BadSignature => f.write_str(
                "This licence's signature does not match: the file was changed after it was issued, \
                 or it was not issued for this program.",
            ),
            Refusal::NewerFormat { version } => write!(
                f,
                "This licence is in format version {version}, which is newer than this version of \
                 Corelens reads (version {VERSION}). Update Corelens and add it again."
            ),
            Refusal::Invalid(why) => write!(f, "This licence cannot be used: {why}."),
            Refusal::Expired { licence, days_ago } => write!(
                f,
                "This licence ({}) expired on {}, {days_ago} {} ago.",
                licence.id,
                licence.expiry,
                if *days_ago == 1 { "day" } else { "days" }
            ),
            Refusal::OtherComputer { licence } => write!(
                f,
                "This licence ({}) was issued for another computer, whose request code is {}. A licence works \
                 only on the computer it was issued for: send this computer's request code, shown in \
                 Settings → Licence, to your supplier for a licence for this computer.",
                licence.id, licence.machine
            ),
            Refusal::Unbound => f.write_str(
                "This licence is not tied to a computer, and Corelens accepts only a licence issued for one \
                 computer: send this computer's request code, shown in Settings → Licence, to your supplier \
                 for a licence for this computer.",
            ),
        }
    }
}

impl std::error::Error for Refusal {}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    format: String,
    payload: String,
    signature: String,
}

/// Largest licence file read; a real one is well under a kilobyte.
const MAX_FILE: usize = 64 * 1024;

/// Checks a licence file's text against `key` for the computer `machine` on
/// `today`, offline.
///
/// Returns the licence when it is genuine, readable by this build, well
/// formed, issued for `machine` and not past its expiry date; otherwise the
/// reason it was refused. A licence for another computer is refused as that
/// whatever its date.
pub fn verify(
    file: &str,
    key: &VerifyingKey,
    machine: &MachineCode,
    today: Date,
) -> Result<Licence, Refusal> {
    let licence = verify_for(file, key, machine)?;
    if licence.is_expired(today) {
        let days_ago = -licence.days_left(today);
        return Err(Refusal::Expired { licence, days_ago });
    }
    Ok(licence)
}

/// Everything [`verify`] checks except the date: whether the file is a
/// genuine, readable, well-formed licence for the computer `machine`.
pub fn verify_for(
    file: &str,
    key: &VerifyingKey,
    machine: &MachineCode,
) -> Result<Licence, Refusal> {
    let licence = verify_signed(file, key)?;
    if licence.machine_code().as_ref() != Some(machine) {
        return Err(Refusal::OtherComputer { licence });
    }
    Ok(licence)
}

/// Whether the file is a genuine, readable, well-formed licence, for
/// whichever computer it names. The issuing tool reads back what it wrote
/// with this; the application asks [`verify_for`] or [`verify`].
pub fn verify_signed(file: &str, key: &VerifyingKey) -> Result<Licence, Refusal> {
    let file = file.strip_prefix('\u{feff}').unwrap_or(file);
    if file.len() > MAX_FILE {
        return Err(Refusal::Malformed(format!(
            "the file is larger than {} KB",
            MAX_FILE / 1024
        )));
    }
    let envelope: Envelope = serde_json::from_str(file)
        .map_err(|e| Refusal::Malformed(format!("it is not the expected JSON ({e})")))?;
    if envelope.format != FORMAT {
        return Err(Refusal::Malformed(format!(
            "its format is “{}”, not “{FORMAT}”",
            envelope.format
        )));
    }
    let payload = B64
        .decode(envelope.payload.trim())
        .map_err(|e| Refusal::Malformed(format!("its payload is not base64 ({e})")))?;
    let signature = B64
        .decode(envelope.signature.trim())
        .map_err(|e| Refusal::Malformed(format!("its signature is not base64 ({e})")))?;
    let signature = Signature::from_slice(&signature).map_err(|_| {
        Refusal::Malformed(format!(
            "its signature is {} bytes, not 64",
            signature.len()
        ))
    })?;
    key.verify_strict(&payload, &signature)
        .map_err(|_| Refusal::BadSignature)?;

    // From here on the bytes are the publisher's own.
    let value: serde_json::Value = serde_json::from_slice(&payload)
        .map_err(|e| Refusal::Malformed(format!("its payload is not JSON ({e})")))?;
    let version = value
        .get("version")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| Refusal::Malformed("its payload names no format version".into()))?;
    if version > u64::from(VERSION) {
        return Err(Refusal::NewerFormat { version });
    }
    if version == u64::from(UNBOUND_VERSION) {
        return Err(Refusal::Unbound);
    }
    if version < u64::from(VERSION) {
        return Err(Refusal::Malformed(format!(
            "format version {version} does not exist"
        )));
    }
    let licence: Licence = serde_json::from_value(value).map_err(|e| {
        Refusal::Malformed(format!(
            "its payload is not a version {VERSION} licence ({e})"
        ))
    })?;
    licence.check_fields().map_err(Refusal::Invalid)?;
    Ok(licence)
}

/// Signs `licence` into a licence file's text. Refuses fields that
/// [`verify`] would refuse, so a licence that is issued is one that is read.
#[cfg(any(test, feature = "issue"))]
pub fn sign(licence: &Licence, key: &ed25519_dalek::SigningKey) -> Result<String, String> {
    use ed25519_dalek::Signer as _;
    licence.check_fields()?;
    let payload = serde_json::to_vec(licence).map_err(|e| e.to_string())?;
    let signature = key.sign(&payload);
    let envelope = Envelope {
        format: FORMAT.into(),
        payload: B64.encode(&payload),
        signature: B64.encode(signature.to_bytes()),
    };
    let mut text = serde_json::to_string_pretty(&envelope).map_err(|e| e.to_string())?;
    text.push('\n');
    Ok(text)
}

#[cfg(test)]
mod tests;
