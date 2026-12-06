//! The computer a licence is issued for, and the request a customer sends.
//!
//! **The request code.** SHA-256 over a domain string of this product and the
//! identifier `corelens-machine` reads for the computer (Windows's
//! `MachineGuid` with the firmware's system UUID, a Mac's `IOPlatformUUID`,
//! which is its hardware UUID, Linux's `machine-id`), cut to its first 128
//! bits. The hash goes one way and is salted by the product, so the
//! code says nothing about the computer and matches no other program's use
//! of the same identifier.
//!
//! **How it is written.** The 128 bits as 26 digits of Crockford's base 32
//! (`0-9`, `A-Z` without `I`, `L`, `O` and `U`), then one check character,
//! in groups of five: `XXXXX-XXXXX-XXXXX-XXXXX-XXXXX-XX`. The check character
//! is Luhn's algorithm over base 32, which catches every single character
//! typed wrongly and every two neighbouring characters swapped but for one
//! pair of digits, while using only the code's own alphabet. Reading forgives
//! what Crockford's encoding forgives: lower case, `I` and `L` for `1`, `O`
//! for `0`, and spaces or dashes anywhere, the typographic dashes and
//! invisible characters mail and word processors substitute included.
//!
//! **The request file.** The code, the program's version, the date and a
//! label the customer may type, as a small JSON file the customer sends by
//! hand. Nothing here sends anything anywhere.

use std::fmt;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::Date;

/// Salts the hash with this product, so the code is this product's alone.
pub const BINDING_DOMAIN: &str = "Corelens Desktop AI licence binding, version 1\n";

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// Data digits: 26 × 5 bits holds 128.
const DIGITS: usize = 26;
/// Data digits and the check character.
pub const CODE_CHARS: usize = DIGITS + 1;

/// The 128 bits that tie a licence to one computer.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct MachineCode([u8; 16]);

impl fmt::Debug for MachineCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "MachineCode({self})")
    }
}

/// The value of one character of the code, forgiving what Crockford's
/// encoding forgives.
fn value_of(c: char) -> Option<u8> {
    let c = match c.to_ascii_uppercase() {
        'O' => '0',
        'I' | 'L' => '1',
        c => c,
    };
    ALPHABET
        .iter()
        .position(|&a| a as char == c)
        .map(|p| p as u8)
}

/// What a code's groups may be separated by, or a copy of one may carry:
/// spaces, a dash, and the dashes, hyphens and invisible characters that
/// mail, word processors and rendered pages put in place of a dash or at a
/// line break.
fn is_separator(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '-' | '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{fe58}' | '\u{fe63}' | '\u{ff0d}' | '\u{00ad}' | '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}'
        )
}

/// Luhn mod 32 over `digits`: the character that makes the whole sum to a
/// multiple of 32.
fn check_digit(digits: &[u8]) -> u8 {
    let mut factor = 2;
    let mut sum = 0u32;
    for &d in digits.iter().rev() {
        let addend = factor * u32::from(d);
        factor = if factor == 2 { 1 } else { 2 };
        sum += addend / 32 + addend % 32;
    }
    ((32 - sum % 32) % 32) as u8
}

impl MachineCode {
    /// The code for the operating system's identifier `os_id`. Case and
    /// surrounding space are not part of the identifier.
    pub fn from_os_id(os_id: &str) -> MachineCode {
        let mut h = Sha256::new();
        h.update(BINDING_DOMAIN.as_bytes());
        h.update(os_id.trim().to_ascii_lowercase().as_bytes());
        let digest = h.finalize();
        let mut bits = [0u8; 16];
        bits.copy_from_slice(&digest[..16]);
        MachineCode(bits)
    }

    pub fn from_bytes(bits: [u8; 16]) -> MachineCode {
        MachineCode(bits)
    }

    pub fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    fn digits(&self) -> [u8; DIGITS] {
        let mut n = u128::from_be_bytes(self.0);
        let mut out = [0u8; DIGITS];
        for d in out.iter_mut().rev() {
            *d = (n & 31) as u8;
            n >>= 5;
        }
        out
    }

    /// Reads a request code as a person may have typed or pasted it.
    pub fn parse(text: &str) -> Result<MachineCode, String> {
        if text.len() > 200 {
            return Err("it is far longer than a request code".into());
        }
        let mut values = Vec::with_capacity(CODE_CHARS);
        for c in text.chars().filter(|&c| !is_separator(c)) {
            values.push(
                value_of(c)
                    .ok_or_else(|| format!("“{c}” is not a character a request code uses"))?,
            );
        }
        if values.len() != CODE_CHARS {
            return Err(format!(
                "a request code has {CODE_CHARS} characters, not counting dashes; this has {}",
                values.len()
            ));
        }
        let (data, check) = values.split_at(DIGITS);
        if check_digit(data) != check[0] {
            return Err(
                "its characters do not add up to its last one, so one of them was mistyped".into(),
            );
        }
        // 26 digits carry 130 bits; a code's first digit uses only three.
        if data[0] > 7 {
            return Err(
                "its characters do not add up to a request code, so one of them was mistyped"
                    .into(),
            );
        }
        let n = data.iter().fold(0u128, |n, &d| (n << 5) | u128::from(d));
        Ok(MachineCode(n.to_be_bytes()))
    }
}

impl fmt::Display for MachineCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let digits = self.digits();
        let mut all = digits.to_vec();
        all.push(check_digit(&digits));
        for (i, d) in all.iter().enumerate() {
            if i > 0 && i % 5 == 0 {
                f.write_str("-")?;
            }
            write!(f, "{}", ALPHABET[*d as usize] as char)?;
        }
        Ok(())
    }
}

impl std::str::FromStr for MachineCode {
    type Err = String;
    fn from_str(s: &str) -> Result<MachineCode, String> {
        MachineCode::parse(s)
    }
}

/// The `format` every request file names.
pub const REQUEST_FORMAT: &str = "corelens-licence-request";
/// The longest label a request carries.
pub const MAX_LABEL: usize = 80;

/// A request for a licence for one computer, as the customer sends it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub format: String,
    /// The request code, as [`MachineCode`] writes it.
    pub code: String,
    /// The version of Corelens that made the request.
    pub version: String,
    pub date: Date,
    /// What the customer calls this computer, if anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// A label as typed: trimmed, empty as none, and refused when it is long or
/// holds a control character.
pub fn clean_label(label: Option<&str>) -> Result<Option<String>, String> {
    let Some(label) = label.map(str::trim).filter(|l| !l.is_empty()) else {
        return Ok(None);
    };
    if label.chars().count() > MAX_LABEL {
        return Err(format!("the label is longer than {MAX_LABEL} characters"));
    }
    if label.chars().any(char::is_control) {
        return Err("the label holds a control character".into());
    }
    Ok(Some(label.to_string()))
}

impl Request {
    pub fn new(
        code: MachineCode,
        version: &str,
        date: Date,
        label: Option<&str>,
    ) -> Result<Request, String> {
        Ok(Request {
            format: REQUEST_FORMAT.into(),
            code: code.to_string(),
            version: version.into(),
            date,
            label: clean_label(label)?,
        })
    }

    /// The request file's text.
    pub fn to_text(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).expect("a request is plain data");
        text.push('\n');
        text
    }

    /// The code this request is for.
    pub fn machine(&self) -> Result<MachineCode, String> {
        MachineCode::parse(&self.code)
    }

    /// Reads a request file's text, checking its code.
    pub fn parse(text: &str) -> Result<Request, String> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        if text.len() > 16 * 1024 {
            return Err("it is far larger than a request file".into());
        }
        let r: Request =
            serde_json::from_str(text).map_err(|e| format!("it is not a request file ({e})"))?;
        if r.format != REQUEST_FORMAT {
            return Err(format!(
                "its format is “{}”, not “{REQUEST_FORMAT}”",
                r.format
            ));
        }
        r.machine()
            .map_err(|e| format!("its request code cannot be used: {e}"))?;
        clean_label(r.label.as_deref())?;
        Ok(r)
    }
}
