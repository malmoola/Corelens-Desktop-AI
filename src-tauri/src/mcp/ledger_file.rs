//! The ledger checked in Settings, written out as a file, and checked again
//! from that file on another computer.
//!
//! **The file.** JSON lines. The first line says what the file is, which
//! chains it holds and the number and hash of each chain's last record, and
//! is signed with the same key as the checkpoints, so a file cut short or
//! added to, a chain left out included, no longer agrees with it; then, chain by chain, every record with its hashes and
//! its body as kept (an erased body as `null`, with the reason it was
//! erased), and every signed checkpoint of that chain with its public key
//! and signature. Nothing is added that the database does not hold, and
//! bodies were through the gate before they were kept.
//!
//! **Checking it.** [`verify_loaded`] puts the file's lines into a database of
//! its own in memory and runs the same checks the application runs on its
//! own ledger ([`ledger::verify`], [`ledger_sign::verify`]) against the
//! fingerprints given, and then checks each chain against the signed first
//! line. A file whose first line is not signed by a pinned key, or whose
//! chains do not end where it says, is never called intact. Without a
//! fingerprint the answer is never that a chain holds. A key change is shown as declared only where the file holds
//! the application's chain as well, since that is the chain that records
//! it; otherwise both keys are pinned, or the other key's checkpoints are
//! reported.
//!
//! **What it cannot show.** The whole database put back to an earlier state
//! agrees with itself, signatures included. Only a copy kept somewhere
//! else, such as an earlier export of this file, shows that.

use corelens_diagnose::report::counted;
use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Value};

use ed25519_dalek::SigningKey;

use super::ledger::{self, APP_CHAIN};
use super::ledger_sign::{self, CheckpointsThere, Problem, SignedVerification, Standing};
use crate::commands::AppState;

/// What the first line of an export says the file is.
pub const FORMAT: &str = "corelens-ledger";

/// The version of an export of chains whole.
pub const VERSION: i64 = 1;

/// The version of a workspace's export, where some bodies are left out or
/// shown redacted; the newest this reads.
pub const SHAPED_VERSION: i64 = 2;

/// Signing asked for with the vault locked.
const NOTHING_SIGNS: &str = "The vault is locked, so nothing can be signed: the signing key opens with it. Unlock it, then press the button again.";

/// Signing asked for with no vault on this computer, as after one was
/// discarded: there is nothing to unlock.
const NO_VAULT_SIGNS: &str = "There is no vault on this computer, so nothing can be signed: the signing key is kept with it. Create one in the application's Settings, under Saved credentials: that makes a signing key and signs every record there is.";

const NOT_AN_EXPORT: &str =
    "This is not an export of Corelens's ledger: its first line does not say it is one.";

/// One chain, as checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChainCheck {
    /// The chain's name: `app`, or `project:<id>`.
    pub name: String,
    /// How many records the chain holds.
    pub records: i64,
    /// Whether the chain and its checkpoints hold against the pinned keys,
    /// and, read from an export, against the file's signed first line.
    pub ok: bool,
    #[serde(flatten)]
    pub found: SignedVerification,
    /// For a chain of this computer whose records follow one another: why
    /// nothing vouches for it where no checkpoint signs it, or that
    /// signatures of it are missing, whatever is left of them. `ok` is
    /// false with either.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unsigned: Option<Unsigned>,
    /// The chain was signed from a record on although signatures before it
    /// were missing, because a person asked: that record.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signed_from: Option<SignedFrom>,
    /// Read from an export: where the chain disagrees with the file's
    /// signed first line, or why that line cannot be trusted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub export: Option<ExportProblem>,
    /// Read from a workspace's export: how many records came without their
    /// content, being another workspace's, their hashes kept.
    #[serde(skip_serializing_if = "is_zero")]
    pub withheld: i64,
    /// Read from a workspace's export: the records shown with another
    /// workspace's or project's name replaced.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub redacted: Vec<i64>,
}

/// The record that says signatures before it were missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignedFrom {
    pub seq: i64,
    pub at_ms: i64,
}

/// Why nothing vouches for a whole chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Unsigned {
    /// None has been signed yet: every checkpoint this computer signed is
    /// still in the ledger, and none is of this chain.
    NotYet,
    /// Checkpoints this computer signed of the chain are gone from the
    /// ledger, or, where what it keeps of them does not agree with the
    /// ledger at all, may be. It is not signed again unless a person asks
    /// for it ([`sign_from_here`]).
    Missing,
    /// Whether one was removed cannot be told here.
    Unknown,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

/// What the signed first line of an export shows is wrong with a chain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum ExportProblem {
    /// The first line is not signed: records cut off the file's end, or
    /// added to it, cannot be seen.
    Unsigned { because: Option<String> },
    /// The first line's signature does not verify.
    BadSignature,
    /// The first line is signed by a key that is not pinned.
    UnpinnedKey { fingerprint: String },
    /// The chain does not end where the first line says it did: records
    /// were cut off the end, or added after it.
    Extent {
        signed_head_seq: i64,
        chain_ends_at: i64,
    },
    /// The chain's last record is not the one the first line signed.
    Rewritten { seq: i64 },
    /// The computer that made the export said that checkpoints it had signed
    /// of the chain were missing from its ledger.
    SignaturesMissing,
    /// The chain is in the file but not among those the first line signed.
    NotSigned,
    /// A record came without its content where the export kept it.
    Withheld { seq: i64 },
    /// A record's redacted content is not what the export signed.
    Redaction { seq: i64 },
}

/// What a check found, over every chain checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditCheck {
    /// The fingerprints checked against.
    pub pinned: Vec<String>,
    /// Whether that is the key this computer signs with now, as its ledger
    /// records it, rather than one the person gave.
    pub pinned_is_current: bool,
    /// The key this computer signs with now, if it has one.
    pub current_key: Option<String>,
    pub chains: Vec<ChainCheck>,
    /// Read from a workspace's export: what its first line says it holds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace: Option<Bundle>,
}

/// What a workspace's export says it holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bundle {
    pub name: String,
    pub projects: Vec<String>,
    pub contains_device_output: bool,
}

impl AuditCheck {
    pub fn ok(&self) -> bool {
        !self.chains.is_empty() && self.chains.iter().all(|c| c.ok)
    }
}

/// A fingerprint as typed: hex, with spaces and colons left out, in lower
/// case. `None` when what is left is not 64 hex digits.
pub fn fingerprint_typed(text: &str) -> Option<String> {
    let hex: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ':')
        .collect::<String>()
        .to_ascii_lowercase();
    (hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then_some(hex)
}

/// Several fingerprints as typed, separated by commas or semicolons, or
/// by nothing but spaces: each part's hex, spaces and colons left out, is
/// read 64 digits at a time. `None` when a part is not whole fingerprints.
pub fn fingerprints_typed(text: &str) -> Option<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for part in text.split([',', ';']) {
        let hex: String = part
            .chars()
            .filter(|c| !c.is_whitespace() && *c != ':')
            .collect::<String>()
            .to_ascii_lowercase();
        if hex.is_empty() {
            continue;
        }
        if !hex.len().is_multiple_of(64) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        for i in (0..hex.len()).step_by(64) {
            let fp = hex[i..i + 64].to_string();
            if !out.contains(&fp) {
                out.push(fp);
            }
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Checks one chain of `conn` against `pinned`.
pub fn check_chain(
    conn: &Connection,
    chain: &str,
    pinned: &[String],
) -> rusqlite::Result<ChainCheck> {
    let records: i64 = conn.query_row(
        "SELECT count(*) FROM ledger WHERE chain = ?1",
        params![chain],
        |r| r.get(0),
    )?;
    let found = ledger_sign::verify(conn, chain, pinned)?;
    let signed_from =
        ledger_sign::signed_from(conn, chain)?.map(|(seq, at_ms)| SignedFrom { seq, at_ms });
    Ok(ChainCheck {
        name: chain.to_string(),
        records,
        ok: found.ok(),
        found,
        unsigned: None,
        signed_from,
        export: None,
        withheld: 0,
        redacted: Vec::new(),
    })
}

/// [`check`] of this computer's own ledger, with what the keychain keeps of
/// the checkpoints signed: a whole chain that no checkpoint signs says why,
/// and one missing any is not intact, whatever is left of them. Takes the database, not held by the caller.
pub fn check_own(
    state: &AppState,
    chains: &[String],
    typed: Option<&str>,
) -> Result<AuditCheck, String> {
    let standing = ledger_sign::standing(state);
    let mut out = {
        let conn = state
            .db
            .lock()
            .map_err(|_| "the database could not be read".to_string())?;
        check(&conn, chains, typed)?
    };
    for c in &mut out.chains {
        let there = standing.of(&c.name);
        let nothing_signs =
            c.found.checkpoints == 0 && c.found.problem == Some(Problem::NoSignedCheckpoint);
        c.unsigned = match there {
            _ if !c.found.chain.ok() => None,
            CheckpointsThere::Missing => Some(Unsigned::Missing),
            CheckpointsThere::All => nothing_signs.then_some(Unsigned::NotYet),
            CheckpointsThere::Unknown => nothing_signs.then_some(Unsigned::Unknown),
        };
        c.ok = c.ok && there != CheckpointsThere::Missing;
    }
    Ok(out)
}

/// Signs the chains named that are whole and not signed yet, and no other,
/// and checks them all again. A chain that is broken, or whose checkpoint
/// may have been removed, is never signed by this: a signature over it
/// would say what nobody can.
pub fn sign_unsigned(state: &AppState, chains: &[String]) -> Result<AuditCheck, String> {
    let before = check_own(state, chains, None)?;
    can_sign(state)?;
    for c in &before.chains {
        if c.unsigned == Some(Unsigned::NotYet) {
            if let ledger_sign::Outcome::Owed { because, .. } =
                ledger_sign::checkpoint(state, &c.name, "asked for")?
            {
                return Err(format!("Nothing was signed: {because}."));
            }
        }
    }
    check_own(state, chains, None)
}

/// Signs the chains named that are missing signatures from here on, because
/// a person decided to, each with a record in it that says so, and checks
/// them all again. One whose records are broken, or that contradicts a
/// checkpoint that is left, is not signed: no new signature would make it
/// hold.
pub fn sign_from_here(state: &AppState, chains: &[String]) -> Result<AuditCheck, String> {
    let before = check_own(state, chains, None)?;
    can_sign(state)?;
    for c in &before.chains {
        if c.unsigned == Some(Unsigned::Missing) && c.found.can_be_signed_from_here() {
            ledger_sign::sign_from_here(state, &c.name)
                .map_err(|why| format!("Nothing was signed: {why}."))?;
        }
    }
    check_own(state, chains, None)
}

/// An error, in words for the page, unless the vault is open.
fn can_sign(state: &AppState) -> Result<(), String> {
    if state.vault_key.lock().is_ok_and(|k| k.is_some()) {
        return Ok(());
    }
    let conn = state
        .db
        .lock()
        .map_err(|_| "the database could not be read".to_string())?;
    let vault = crate::db::vault_header(&conn).map_err(|e| e.to_string())?;
    Err(match vault {
        Some(_) => NOTHING_SIGNS,
        None => NO_VAULT_SIGNS,
    }
    .into())
}

/// Checks the chains named, in that order, against the fingerprints typed
/// (one or several), or, where none is, against the key this computer
/// signs with now.
pub fn check(
    conn: &Connection,
    chains: &[String],
    typed: Option<&str>,
) -> Result<AuditCheck, String> {
    let current_key = ledger_sign::current_fingerprint(conn).map_err(|e| e.to_string())?;
    let typed = typed.map(str::trim).filter(|t| !t.is_empty());
    let (pinned, pinned_is_current) = match typed {
        Some(t) => (
            fingerprints_typed(t).ok_or(
                "A key's fingerprint is 64 hexadecimal digits; separate several with commas.",
            )?,
            false,
        ),
        None => (current_key.iter().cloned().collect(), current_key.is_some()),
    };
    let chains = chains
        .iter()
        .map(|c| check_chain(conn, c, &pinned))
        .collect::<rusqlite::Result<_>>()
        .map_err(|e| e.to_string())?;
    Ok(AuditCheck {
        pinned,
        pinned_is_current,
        current_key,
        chains,
        workspace: None,
    })
}

/// The chains named, each signed first where it can be, as JSON lines with
/// a signed header: what Export ledger saves. Takes the vault and then the
/// database, neither held by the caller.
pub fn export_signed(state: &AppState, chains: &[String], at_ms: i64) -> Result<String, String> {
    for chain in chains {
        ledger_sign::checkpoint_logged(state, chain, "export");
    }
    let key = ledger_sign::signing_key(state);
    let standing = ledger_sign::standing(state);
    let conn = state
        .db
        .lock()
        .map_err(|_| "the database could not be read".to_string())?;
    export_shaped(
        &conn,
        chains,
        at_ms,
        key.as_ref().map_err(|e| e.because()),
        json!({}),
        &|_, _, _, _| Shown::Whole,
        &standing,
    )
    .map_err(|e| e.to_string())
}

/// How one record's body goes into a file.
#[derive(Debug, Clone, PartialEq)]
pub enum Shown {
    /// As kept.
    Whole,
    /// Left out, its hash kept: the record belongs to another workspace.
    Withheld,
    /// Shown with names of another workspace replaced. Its hash cannot be
    /// checked against the chain, so the header signs what is shown.
    Redacted(Value),
}

/// Decides how a record is shown: given its chain, number, kind and body.
pub(super) type Shaper<'a> = dyn Fn(&str, i64, &str, Option<&Value>) -> Shown + 'a;

/// The chains named, as JSON lines: a header, then each chain's records and
/// its checkpoints. The header names each chain's last record and is
/// signed with `key`; where there is none, it says why it is not signed.
/// More is said in the header (`extra`, merged into it before it is signed),
/// a chain missing signatures in `standing` says so in its entry, and each
/// body that is kept is shaped by `shape`, given the chain, the record's number and kind, and the body (`None`
/// where the body does not read as JSON). A chain whose bodies were withheld or redacted says which in
/// its entry of the header's heads, so the signature covers that too.
pub(super) fn export_shaped(
    conn: &Connection,
    chains: &[String],
    at_ms: i64,
    key: Result<&SigningKey, String>,
    extra: Value,
    shape: &Shaper<'_>,
    standing: &Standing,
) -> rusqlite::Result<String> {
    let shaping = extra.as_object().is_some_and(|o| !o.is_empty());
    let mut body_lines = String::new();
    let mut heads = Vec::new();
    for chain in chains {
        let (seq, hash): (i64, String) = conn
            .query_row(
                "SELECT seq, hash FROM ledger WHERE chain = ?1 ORDER BY seq DESC LIMIT 1",
                params![chain],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .unwrap_or((0, String::new()));
        let mut head = json!({ "chain": chain, "headSeq": seq, "headHash": hash });
        let mut withheld: Vec<i64> = Vec::new();
        let mut redacted: Vec<Value> = Vec::new();
        let mut q = conn.prepare(
            "SELECT l.seq, l.at_ms, l.kind, l.project_id, l.actor, l.body_hash, l.prev_hash, l.hash, b.body, b.erased, b.seq IS NOT NULL
             FROM ledger l LEFT JOIN ledger_body b ON b.chain = l.chain AND b.seq = l.seq
             WHERE l.chain = ?1 ORDER BY l.seq",
        )?;
        let mut rows = q.query(params![chain])?;
        while let Some(r) = rows.next()? {
            let body: Option<String> = r.get(8)?;
            let erased: Option<String> = r.get(9)?;
            let has_body: bool = r.get(10)?;
            let seq: i64 = r.get(0)?;
            let kind: String = r.get(2)?;
            let mut line = json!({
                "type": "record",
                "chain": chain,
                "seq": seq,
                "atMs": r.get::<_, i64>(1)?,
                "kind": kind,
                "projectId": r.get::<_, Option<String>>(3)?,
                "actor": r.get::<_, String>(4)?,
                "bodyHash": r.get::<_, String>(5)?,
                "prevHash": r.get::<_, String>(6)?,
                "hash": r.get::<_, String>(7)?,
            });
            // The body as kept, as JSON where it reads as JSON; a body that
            // does not is carried as its text, so checking it says it was
            // altered rather than the file being unreadable.
            if erased.is_some() {
                line["body"] = Value::Null;
                line["erased"] = json!(erased);
            } else if has_body {
                let text = body.unwrap_or_default();
                let parsed = serde_json::from_str::<Value>(&text)
                    .ok()
                    .filter(|v| ledger::canonical(v) == text);
                match (shape(chain, seq, &kind, parsed.as_ref()), parsed) {
                    (Shown::Withheld, _) => {
                        line["withheld"] = json!(true);
                        withheld.push(seq);
                    }
                    (Shown::Redacted(shown), _) => {
                        redacted.push(json!({ "seq": seq, "sha256": ledger::sha256_hex(ledger::canonical(&shown).as_bytes()) }));
                        line["redactedBody"] = shown;
                        line["redacted"] = json!(true);
                    }
                    (Shown::Whole, Some(v)) => line["body"] = v,
                    (Shown::Whole, None) => line["bodyText"] = json!(text),
                }
            }
            push_line(&mut body_lines, &line);
        }
        let mut q = conn.prepare("SELECT head_seq, head_hash, at_ms, reason, public_key, fingerprint, signature FROM ledger_checkpoint WHERE chain = ?1 ORDER BY id")?;
        let mut rows = q.query(params![chain])?;
        while let Some(r) = rows.next()? {
            let line = json!({
                "type": "checkpoint",
                "chain": chain,
                "headSeq": r.get::<_, i64>(0)?,
                "headHash": r.get::<_, String>(1)?,
                "atMs": r.get::<_, i64>(2)?,
                "reason": r.get::<_, String>(3)?,
                "publicKey": r.get::<_, String>(4)?,
                "fingerprint": r.get::<_, String>(5)?,
                "signature": r.get::<_, String>(6)?,
            });
            push_line(&mut body_lines, &line);
        }
        // Said in the file, whatever checkpoints of the chain are left in it:
        // whoever checks it has no other way to know.
        if standing.of(chain) == CheckpointsThere::Missing {
            head["signaturesMissing"] = json!(true);
        }
        if shaping {
            head["withheld"] = json!(ranges(&withheld));
            head["redacted"] = json!(redacted);
        }
        heads.push(head);
    }
    let mut header = json!({
        "type": "header",
        "format": FORMAT,
        "version": VERSION,
        "exportedAtMs": at_ms,
        "chains": chains,
        "heads": heads,
        "currentKey": ledger_sign::current_fingerprint(conn)?,
    });
    if let (Some(h), Some(more)) = (header.as_object_mut(), extra.as_object()) {
        for (k, v) in more {
            h.insert(k.clone(), v.clone());
        }
    }
    match key {
        Ok(key) => {
            header["fingerprint"] = json!(ledger_sign::fingerprint(&key.verifying_key()));
            let (public_key, _, signature) = ledger_sign::sign_export(key, &statement(&header));
            header["publicKey"] = json!(public_key);
            header["signature"] = json!(signature);
        }
        Err(because) => header["unsigned"] = json!(because),
    }
    let mut out = String::new();
    push_line(&mut out, &header);
    out.push_str(&body_lines);
    Ok(out)
}

/// Record numbers in order as runs, `[from, to]` each.
fn ranges(seqs: &[i64]) -> Vec<[i64; 2]> {
    let mut out: Vec<[i64; 2]> = Vec::new();
    for &s in seqs {
        match out.last_mut() {
            Some(r) if r[1] + 1 == s => r[1] = s,
            _ => out.push([s, s]),
        }
    }
    out
}

/// Whether `seq` is in one of the runs a header lists.
fn in_ranges(runs: &Value, seq: i64) -> bool {
    runs.as_array().into_iter().flatten().any(
        |r| matches!((r[0].as_i64(), r[1].as_i64()), (Some(a), Some(b)) if a <= seq && seq <= b),
    )
}

/// What a header's signature covers: the header, its fingerprint included,
/// without the signature and the public key, which the fingerprint is of.
fn statement(header: &Value) -> String {
    let mut h = header.clone();
    if let Some(o) = h.as_object_mut() {
        o.remove("signature");
        o.remove("publicKey");
    }
    ledger::canonical(&h)
}

/// What the header says about one chain, for each chain checked: `None`
/// where they agree, or where nothing is pinned, which is reported anyway.
fn export_problems(
    conn: &Connection,
    header: &Value,
    chains: &[String],
    pinned: &[String],
    marks: &HashMap<String, Vec<(i64, Mark)>>,
) -> rusqlite::Result<Vec<Option<ExportProblem>>> {
    if pinned.is_empty() {
        return Ok(vec![None; chains.len()]);
    }
    let text = |k: &str| header.get(k).and_then(Value::as_str);
    let whole = match (text("signature"), text("publicKey"), text("fingerprint")) {
        (Some(sig), Some(public), Some(fp)) => {
            if !ledger_sign::export_verifies(public, fp, sig, &statement(header)) {
                Some(ExportProblem::BadSignature)
            } else if !pinned.iter().any(|p| p == fp) {
                Some(ExportProblem::UnpinnedKey {
                    fingerprint: fp.to_string(),
                })
            } else {
                None
            }
        }
        _ => Some(ExportProblem::Unsigned {
            because: text("unsigned").map(str::to_string),
        }),
    };
    let heads = header
        .get("heads")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for chain in chains {
        if let Some(p) = &whole {
            out.push(Some(p.clone()));
            continue;
        }
        let Some(head) = heads.iter().find(|h| h["chain"].as_str() == Some(chain)) else {
            out.push(Some(ExportProblem::NotSigned));
            continue;
        };
        let signed_seq = head["headSeq"].as_i64().unwrap_or(-1);
        let signed_hash = head["headHash"].as_str().unwrap_or_default();
        let (end, hash): (i64, String) = conn
            .query_row(
                "SELECT seq, hash FROM ledger WHERE chain = ?1 ORDER BY seq DESC LIMIT 1",
                params![chain],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .unwrap_or((0, String::new()));
        out.push(if end != signed_seq {
            Some(ExportProblem::Extent {
                signed_head_seq: signed_seq,
                chain_ends_at: end,
            })
        } else if hash != signed_hash {
            Some(ExportProblem::Rewritten { seq: end })
        } else if head["signaturesMissing"] == true {
            Some(ExportProblem::SignaturesMissing)
        } else {
            // Each body left out or redacted must be one the header says
            // was, and a redacted one the content it signed.
            marks
                .get(chain)
                .into_iter()
                .flatten()
                .find_map(|(seq, mark)| match mark {
                    Mark::Withheld if !in_ranges(&head["withheld"], *seq) => {
                        Some(ExportProblem::Withheld { seq: *seq })
                    }
                    Mark::Redacted(sha)
                        if !head["redacted"].as_array().into_iter().flatten().any(|r| {
                            r["seq"].as_i64() == Some(*seq) && r["sha256"].as_str() == Some(sha)
                        }) =>
                    {
                        Some(ExportProblem::Redaction { seq: *seq })
                    }
                    _ => None,
                })
        });
    }
    Ok(out)
}

/// A record whose body a file left out on purpose.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Mark {
    Withheld,
    /// Shown redacted: the SHA-256 of what is shown.
    Redacted(String),
}

fn push_line(out: &mut String, value: &Value) {
    out.push_str(&ledger::canonical(value));
    out.push('\n');
}

/// Reads an export into a database of its own in memory, and checks every
/// chain it holds against `pinned`: the chains its header names first, in
/// that order, then any other a line names. An error names the line that
/// could not be read.
#[cfg(test)]
pub fn verify_text(text: &str, pinned: &[String]) -> Result<AuditCheck, String> {
    verify_loaded(text, pinned).map(|(check, _)| check)
}

/// The check, with the database in memory the file was read into, which
/// the change records given are then looked for in.
fn verify_loaded(text: &str, pinned: &[String]) -> Result<(AuditCheck, Connection), String> {
    let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
    ledger::tables(&conn).map_err(|e| e.to_string())?;
    ledger_sign::tables(&conn).map_err(|e| e.to_string())?;
    // The file is put back as it is, erased bodies included; whether it
    // holds is what the checks then say.
    conn.execute_batch("DROP TRIGGER ledger_body_insert_new;")
        .map_err(|e| e.to_string())?;
    ledger::withheld_table(&conn).map_err(|e| e.to_string())?;
    let mut marks: HashMap<String, Vec<(i64, Mark)>> = HashMap::new();
    let mut chains: Vec<String> = Vec::new();
    fn add(chains: &mut Vec<String>, c: &str) {
        if !chains.iter().any(|x| x == c) {
            chains.push(c.to_string());
        }
    }
    let mut current_key = None;
    let mut header = Value::Null;
    let mut header_seen = false;
    for (i, line) in text.lines().enumerate() {
        let n = i + 1;
        if line.trim().is_empty() {
            continue;
        }
        let v: Value =
            serde_json::from_str(line).map_err(|e| format!("line {n} is not JSON: {e}"))?;
        if !header_seen && v.get("type").and_then(Value::as_str) != Some("header") {
            return Err(NOT_AN_EXPORT.into());
        }
        let s = |k: &str| {
            v.get(k)
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| format!("line {n} has no {k}"))
        };
        let int = |k: &str| {
            v.get(k)
                .and_then(Value::as_i64)
                .ok_or_else(|| format!("line {n} has no {k}"))
        };
        match v.get("type").and_then(Value::as_str) {
            Some("header") if !header_seen => {
                header_seen = true;
                if v["format"] != FORMAT {
                    return Err("This is not an export of Corelens's ledger.".into());
                }
                if v["version"].as_i64().is_none_or(|ver| ver > SHAPED_VERSION) {
                    return Err(
                        "This export was written by a newer Corelens; check it with that version."
                            .into(),
                    );
                }
                for c in v["chains"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    add(&mut chains, c);
                }
                current_key = v["currentKey"].as_str().map(str::to_string);
                header = v.clone();
            }
            Some("record") => {
                let chain = s("chain")?;
                let seq = int("seq")?;
                let project_id = match v.get("projectId") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(p)) => Some(p.clone()),
                    Some(_) => return Err(format!("line {n} has a projectId that is not text")),
                };
                conn.execute(
                    "INSERT INTO ledger (chain, seq, at_ms, kind, project_id, actor, body_hash, prev_hash, hash) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![chain, seq, int("atMs")?, s("kind")?, project_id, s("actor")?, s("bodyHash")?, s("prevHash")?, s("hash")?],
                )
                .map_err(|_| format!("line {n} is a second record {seq} of {chain}"))?;
                // A record says one thing of its body. With a second beside it
                // only one would be checked, and a reader could take the other.
                let said = ["body", "bodyText", "redactedBody", "withheld", "erased"]
                    .iter()
                    .filter(|k| {
                        v.get(**k)
                            .is_some_and(|b| !b.is_null() && *b != json!(false))
                    })
                    .count();
                if said > 1 {
                    return Err(format!(
                        "line {n} gives the body of its record more than once"
                    ));
                }
                let mark = match (v.get("erased"), v.get("withheld"), v.get("redactedBody")) {
                    (Some(Value::String(_)), _, _) => None,
                    (_, Some(Value::Bool(true)), _) => Some(Mark::Withheld),
                    (_, _, Some(shown)) => Some(Mark::Redacted(ledger::sha256_hex(
                        ledger::canonical(shown).as_bytes(),
                    ))),
                    _ => None,
                };
                if let Some(mark) = mark {
                    conn.execute(
                        "INSERT INTO temp.ledger_withheld (chain, seq) VALUES (?1, ?2)",
                        params![chain, seq],
                    )
                    .map_err(|e| format!("line {n}: {e}"))?;
                    marks.entry(chain.clone()).or_default().push((seq, mark));
                    add(&mut chains, &chain);
                    continue;
                }
                let body = match (v.get("erased"), v.get("body"), v.get("bodyText")) {
                    (Some(Value::String(why)), _, _) => Some((String::new(), Some(why.clone()))),
                    (_, _, Some(Value::String(t))) => Some((t.clone(), None)),
                    (_, Some(b), _) => Some((ledger::canonical(b), None)),
                    _ => None,
                };
                if let Some((body, erased)) = body {
                    conn.execute("INSERT INTO ledger_body (chain, seq, body, erased) VALUES (?1, ?2, ?3, ?4)", params![chain, seq, body, erased]).map_err(|e| format!("line {n}: {e}"))?;
                }
                add(&mut chains, &chain);
            }
            Some("checkpoint") => {
                let chain = s("chain")?;
                conn.execute(
                    "INSERT INTO ledger_checkpoint (chain, head_seq, head_hash, at_ms, reason, public_key, fingerprint, signature) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![chain, int("headSeq")?, s("headHash")?, int("atMs")?, s("reason")?, s("publicKey")?, s("fingerprint")?, s("signature")?],
                )
                .map_err(|e| format!("line {n}: {e}"))?;
                add(&mut chains, &chain);
            }
            _ => {
                return Err(format!(
                    "line {n} is neither a record nor a checkpoint of the ledger"
                ))
            }
        }
    }
    if !header_seen {
        return Err(NOT_AN_EXPORT.into());
    }
    let mut checked = chains
        .iter()
        .map(|c| check_chain(&conn, c, pinned))
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    let problems =
        export_problems(&conn, &header, &chains, pinned, &marks).map_err(|e| e.to_string())?;
    for (c, p) in checked.iter_mut().zip(problems) {
        c.ok = c.ok && p.is_none();
        c.export = p;
        let marked = marks.get(&c.name).map(Vec::as_slice).unwrap_or_default();
        c.withheld = marked.iter().filter(|(_, m)| *m == Mark::Withheld).count() as i64;
        c.redacted = marked
            .iter()
            .filter(|(_, m)| matches!(m, Mark::Redacted(_)))
            .map(|(s, _)| *s)
            .collect();
    }
    let workspace = header
        .get("workspace")
        .filter(|w| w.is_object())
        .map(|w| Bundle {
            name: w["name"].as_str().unwrap_or_default().to_string(),
            projects: header["projects"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| p["name"].as_str().map(str::to_string))
                .collect(),
            contains_device_output: header["containsDeviceOutput"] == json!(true),
        });
    Ok((
        AuditCheck {
            pinned: pinned.to_vec(),
            pinned_is_current: false,
            current_key,
            chains: checked,
            workspace,
        },
        conn,
    ))
}

/// The kind of record an export of a change record leaves on its project's
/// chain, with the SHA-256 and length of the bytes handed over.
pub const RECORD_EXPORTED: &str = "change.record_exported";

/// A change-record export's record in the ledger whose hash and length are
/// those of a file's bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportRecord {
    pub chain: String,
    pub seq: i64,
    pub at_ms: i64,
    pub change: String,
    pub format: String,
    /// Whether the chain holding the record verifies.
    pub chain_ok: bool,
}

/// What the ledger says of one exported change-record file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordFileCheck {
    pub sha256: String,
    pub length: usize,
    /// Every export record with this hash and length, in chain order.
    pub found: Vec<ExportRecord>,
}

impl RecordFileCheck {
    /// The record that vouches for the file: one in a chain that verifies.
    pub fn vouched(&self) -> Option<&ExportRecord> {
        self.found.iter().find(|r| r.chain_ok)
    }
}

/// Looks for `bytes` among the change-record exports the ledger of `conn`
/// recorded, each marked with whether its chain holds in `check`. A record
/// without its body (erased, or another workspace's) cannot be matched.
fn find_record_export(
    conn: &Connection,
    check: &AuditCheck,
    bytes: &[u8],
) -> rusqlite::Result<RecordFileCheck> {
    let sha256 = ledger::sha256_hex(bytes);
    let length = bytes.len();
    let mut q = conn.prepare(
        "SELECT l.chain, l.seq, l.at_ms, b.body FROM ledger l JOIN ledger_body b ON b.chain = l.chain AND b.seq = l.seq \
         WHERE l.kind = ?1 AND b.erased IS NULL ORDER BY l.chain, l.seq",
    )?;
    let rows = q.query_map(params![RECORD_EXPORTED], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, String>(3)?,
        ))
    })?;
    let mut found = Vec::new();
    for row in rows {
        let (chain, seq, at_ms, body) = row?;
        let Ok(b) = serde_json::from_str::<Value>(&body) else {
            continue;
        };
        if b["sha256"].as_str() != Some(sha256.as_str())
            || b["length"].as_u64() != Some(length as u64)
        {
            continue;
        }
        let chain_ok = check.chains.iter().any(|c| c.name == chain && c.ok);
        let text = |k: &str| b[k].as_str().unwrap_or_default().to_string();
        found.push(ExportRecord {
            chain,
            seq,
            at_ms,
            change: text("change"),
            format: text("format"),
            chain_ok,
        });
    }
    Ok(RecordFileCheck {
        sha256,
        length,
        found,
    })
}

/// What the ledger says of an exported change-record file, in words.
pub fn describe_record_file(file: &str, r: &RecordFileCheck) -> String {
    let when = super::audit_time;
    if let Some(m) = r.vouched() {
        return format!(
            "{file}: matches the export of change {} as {}, record {} of {} at {}; the chain holding it verifies (SHA-256 {}, {} bytes)\n",
            m.change,
            m.format,
            m.seq,
            m.chain,
            when(m.at_ms),
            r.sha256,
            r.length
        );
    }
    if let Some(m) = r.found.first() {
        return format!(
            "{file}: NOT CONFIRMED: its hash is the one record {} of {} gives for the export of change {} at {}, but that chain does not verify, so the record cannot be trusted\n",
            m.seq,
            m.chain,
            m.change,
            when(m.at_ms)
        );
    }
    format!(
        "{file}: NOT CONFIRMED: matches no change-record export this ledger recorded (SHA-256 {}, {} bytes); it was not exported from here, or it was changed after it was\n",
        r.sha256, r.length
    )
}

fn record_noun(n: usize) -> &'static str {
    if n == 1 {
        "record"
    } else {
        "records"
    }
}

/// The check put in words, a line or more per chain, for the command line.
///
/// Names and reasons come out of a file anyone can have written, and the
/// text goes to a terminal: what could move the cursor, hide a line or
/// begin one of its own is written as its code.
pub fn describe(check: &AuditCheck, holds_app_chain: bool) -> String {
    let when = super::audit_time;
    let mut out = String::new();
    if let Some(w) = &check.workspace {
        out.push_str(&format!(
            "Workspace {}: the ledger of its {}{} and the application's records that name them\n",
            printable(&w.name),
            counted(w.projects.len(), "project", "projects"),
            if w.projects.is_empty() {
                String::new()
            } else {
                format!(" ({})", printable(&w.projects.join(", ")))
            }
        ));
        if w.contains_device_output {
            out.push_str("This file holds output read from devices: keep it as you keep their configurations.\n");
        }
    }
    if check.pinned.is_empty() {
        out.push_str("Key not pinned: no signature can be trusted. Give the fingerprint you noted with --key.\n");
    } else {
        out.push_str(&format!(
            "Checked against key {}\n",
            printable(&check.pinned.join(", "))
        ));
    }
    for c in &check.chains {
        let v = &c.found;
        let head = if let Some(b) = &v.chain.broken {
            format!("BROKEN at record {}: {}", b.seq, break_words(&b.reason))
        } else if let Some(p) = &v.problem {
            printable(&problem_head(p, holds_app_chain))
        } else if let Some(p) = &c.export {
            format!("NOT INTACT: {}", printable(&export_words(p)))
        } else {
            let last = v
                .last_signed
                .as_ref()
                .map(|l| {
                    format!(
                        ", last signed checkpoint at {} (record {}), key {}",
                        when(l.at_ms),
                        l.head_seq,
                        printable(&l.fingerprint)
                    )
                })
                .unwrap_or_default();
            match c.signed_from {
                Some(from) => format!(
                    "Intact from record {} on, where it was signed again as asked at {}, signatures before it being missing; nothing vouches for the records before it: {}{last}",
                    from.seq,
                    when(from.at_ms),
                    records(c.records)
                ),
                None => format!("Intact: {}{last}", records(c.records)),
            }
        };
        out.push_str(&format!("{}: {head}\n", printable(&c.name)));
        if v.chain.broken.is_some() {
            if let Some(p) = &v.problem {
                out.push_str(&format!(
                    "  and: {}\n",
                    printable(&problem_words(p, holds_app_chain))
                ));
            }
        }
        if let Some(p) = c
            .export
            .as_ref()
            .filter(|_| v.chain.broken.is_some() || v.problem.is_some())
        {
            out.push_str(&format!("  and: {}\n", printable(&export_words(p))));
        }
        if v.unsigned_after > 0 && v.last_signed.is_some() {
            out.push_str(&format!(
                "  {} after the last signed checkpoint, not signed yet\n",
                counted(v.unsigned_after as usize, "record", "records")
            ));
        }
        if !v.owed.is_empty() {
            out.push_str(&format!(
                "  a checkpoint was owed while the vault was locked, at {} {}\n",
                record_noun(v.owed.len()),
                join(&v.owed)
            ));
        }
        if let Some(g) = &v.chain.pruned {
            out.push_str(&format!(
                "  records below {} were removed, being older than the retention, the latest of them at {} (older than {}); record {} says so\n",
                g.below,
                when(g.at_ms),
                when(g.cutoff_ms),
                g.anchor_seq
            ));
        }
        if c.withheld > 0 {
            out.push_str(&format!(
                "  {} of other workspaces {} in this file without {} content, {} hashes kept\n",
                counted(c.withheld as usize, "record", "records"),
                if c.withheld == 1 { "is" } else { "are" },
                if c.withheld == 1 { "its" } else { "their" },
                if c.withheld == 1 { "its" } else { "their" }
            ));
        }
        if !c.redacted.is_empty() {
            out.push_str(&format!(
                "  {} {}: the name of another workspace or of its project is replaced\n",
                record_noun(c.redacted.len()),
                join(&c.redacted)
            ));
        }
        if !v.chain.erased.is_empty() {
            out.push_str(&format!(
                "  {} erased, the hashes kept: {}\n",
                counted(v.chain.erased.len(), "body", "bodies"),
                v.chain
                    .erased
                    .iter()
                    .map(|e| format!("{} ({})", e.seq, printable(&e.reason)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    out.push_str("A database put back whole to an earlier state agrees with itself; only an earlier copy of this export shows that.\n");
    out
}

/// `text` with every character that is not one of a line's own written as
/// its code: controls, line ends, and the marks that turn text round or
/// take no room.
pub(crate) fn printable(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if unseen(c) {
            out.push_str(&format!("\\u{{{:x}}}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

/// Whether a character shows nothing, or changes how those round it show.
pub(crate) fn unseen(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
}

fn join(seqs: &[i64]) -> String {
    seqs.iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

fn break_words(b: &ledger::Break) -> &'static str {
    use ledger::Break::*;
    match b {
        Missing => "no record has this number; one was removed",
        Altered => "the record is not the one its hash was made from",
        Unlinked => "the record does not follow the one before it",
        BodyAltered => "the body is not the one the chain holds the hash of",
        BodyMissing => "the body is missing without having been erased",
        ErasedUnrecorded => "the body is marked erased, but no erasure says so",
    }
}

/// `1 record`, `12 records`.
fn records(n: i64) -> String {
    format!("{n} {}", if n == 1 { "record" } else { "records" })
}

fn export_words(p: &ExportProblem) -> String {
    match p {
        ExportProblem::Unsigned { because } => format!(
            "the file's first line is not signed{}, so records cut off its end or added to it cannot be seen; export it again with the vault unlocked",
            because.as_deref().map(|b| format!(" ({b})")).unwrap_or_default()
        ),
        ExportProblem::BadSignature => "the signature of the file's first line does not verify".into(),
        ExportProblem::UnpinnedKey { fingerprint } => format!("the file's first line is signed by key {fingerprint}, which is not pinned"),
        ExportProblem::Extent { signed_head_seq, chain_ends_at } if chain_ends_at < signed_head_seq => {
            format!("the export signed {} and the file ends at {chain_ends_at}; records were cut off the end", records(*signed_head_seq))
        }
        ExportProblem::Extent { signed_head_seq, chain_ends_at } => {
            format!("the export signed {} and the file holds {chain_ends_at}; records were added after the end it signed", records(*signed_head_seq))
        }
        ExportProblem::Rewritten { seq } => format!("record {seq} is not the last record the export signed"),
        ExportProblem::SignaturesMissing => "checkpoints the exporting computer had signed of this chain were missing from its ledger when it was exported: they were removed, or its data was put back to an earlier copy".into(),
        ExportProblem::NotSigned => "the chain is not among those the export signed".into(),
        ExportProblem::Withheld { seq } => format!("record {seq} is in the file without its content, which the export did not leave out"),
        ExportProblem::Redaction { seq } => format!("record {seq}'s redacted content is not what the export signed"),
    }
}

/// A chain's verdict line for a problem. A key change the application's
/// chain declares is said to be one in the first words, so that it is not
/// read as tampering; the verdict itself (not intact) is the same.
fn problem_head(p: &Problem, holds_app_chain: bool) -> String {
    match p {
        Problem::UnpinnedKey { declared: true, .. } => {
            format!(
                "KEY CHANGE DECLARED, NOT INTACT UNTIL BOTH KEYS ARE GIVEN: {}",
                problem_words(p, holds_app_chain)
            )
        }
        _ => format!("NOT INTACT: {}", problem_words(p, holds_app_chain)),
    }
}

fn problem_words(p: &Problem, holds_app_chain: bool) -> String {
    match p {
        Problem::BadSignature { head_seq, .. } => format!("the signature of the checkpoint at record {head_seq} does not verify"),
        Problem::Rewritten { seq, .. } => format!("record {seq} is not the one a checkpoint signed; the chain was rewritten at or before it"),
        Problem::Truncated { signed_head_seq, chain_ends_at, .. } => format!("a checkpoint signed {} and the chain ends at {chain_ends_at}; records were cut off the end", records(*signed_head_seq)),
        Problem::UnpinnedKey { fingerprint, declared: true } => format!(
            "the signing key was replaced, and the application's chain records the change, signed by the newer key; checkpoints from before it are signed by the earlier key {fingerprint}, which is not pinned: give it with --key as well if you trust it"
        ),
        Problem::UnpinnedKey { fingerprint, declared: false } if !holds_app_chain => {
            format!("a checkpoint is signed by key {fingerprint}, which is not pinned; this file does not hold the application's chain, so a key change cannot be shown as declared: pin that key as well if you trust it")
        }
        Problem::UnpinnedKey { fingerprint, .. } => format!("a checkpoint is signed by key {fingerprint}, which is not pinned, and no key change declares it"),
        Problem::UnsignedGap { below, anchor_seq } => {
            format!("records below {below} were removed, and no checkpoint by the pinned key signs record {anchor_seq}, which says so")
        }
        Problem::NoSignedCheckpoint => "nothing in the chain is signed by the pinned key".into(),
        Problem::KeyNotPinned => "key not pinned".into(),
    }
}

/// `--verify-audit <export.jsonl> [--key <fingerprint>]...
/// [--change-record <file>]...`: reads the arguments after the program's
/// name and returns the exit code: 0 when every chain holds and every
/// change-record file given matches an export record in a chain that
/// verifies, 1 when one does not or no key was pinned, 2 when a file or
/// the arguments could not be read.
pub fn run_cli(args: &[String]) -> (i32, String) {
    let mut file = None;
    let mut keys = Vec::new();
    let mut records = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--verify-audit" => file = it.next().cloned(),
            "--change-record" => match it.next() {
                Some(f) => records.push(f.clone()),
                None => {
                    return (
                        2,
                        "--change-record needs the exported change record's file\n".into(),
                    )
                }
            },
            "--key" => match it.next().map(|k| (k, fingerprint_typed(k))) {
                Some((_, Some(fp))) => keys.push(fp),
                Some((k, None)) => {
                    return (
                        2,
                        format!("--key {k}: a key's fingerprint is 64 hexadecimal digits\n"),
                    )
                }
                None => return (2, "--key needs a fingerprint\n".into()),
            },
            _ => {}
        }
    }
    let Some(file) = file else {
        return (2, "usage: corelens-desktop-ai --verify-audit <export.jsonl> --key <fingerprint> [--change-record <file>]\n".into());
    };
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) => return (2, format!("{file} could not be read: {e}\n")),
    };
    // Every file is read before anything is reported, so a path mistyped
    // is not taken for a file that matches nothing.
    let mut given = Vec::new();
    for r in &records {
        match std::fs::read(r) {
            Ok(bytes) => given.push((r, bytes)),
            Err(e) => return (2, format!("{r} could not be read: {e}\n")),
        }
    }
    match verify_loaded(&text, &keys) {
        Ok((check, conn)) => {
            let holds_app_chain = check.chains.iter().any(|c| c.name == APP_CHAIN);
            let mut ok = check.ok();
            let mut out = describe(&check, holds_app_chain);
            for (name, bytes) in &given {
                match find_record_export(&conn, &check, bytes) {
                    Ok(found) => {
                        ok &= found.vouched().is_some();
                        out.push_str(&describe_record_file(name, &found));
                    }
                    Err(e) => return (2, format!("{file}: {e}\n")),
                }
            }
            (if ok { 0 } else { 1 }, out)
        }
        Err(e) => (2, format!("{file}: {e}\n")),
    }
}

/// Whether the command line asks for an export to be checked.
pub fn requested(args: &[String]) -> bool {
    args.iter().skip(1).any(|a| a == "--verify-audit")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> AppState {
        super::super::roundtrip::app_state()
    }

    fn chain() -> String {
        ledger::project_chain("p1")
    }

    fn note(state: &AppState, n: i64) {
        ledger::note(
            state,
            &super::super::redact::Secrets::default(),
            Some("p1"),
            "note",
            "test",
            json!({ "n": n, "text": format!("record {n}") }),
        )
        .unwrap();
    }

    /// A project chain of five records, signed, beside the application's
    /// chain, which records the key.
    fn signed() -> (AppState, String) {
        let state = state();
        for n in 1..=5 {
            note(&state, n);
        }
        ledger_sign::checkpoint_all(&state, "test");
        // The key was made by that first checkpoint, onto the application's
        // chain, which is signed now as well.
        ledger_sign::checkpoint(&state, APP_CHAIN, "test").unwrap();
        let fp = ledger_sign::current_fingerprint(&state.db.lock().unwrap())
            .unwrap()
            .expect("a key was made");
        (state, fp)
    }

    fn exported(state: &AppState) -> String {
        export_signed(state, &[chain(), APP_CHAIN.to_string()], 9_000).unwrap()
    }

    fn tamper(text: &str, f: impl Fn(&mut Value) -> bool) -> String {
        let mut changed = 0;
        let out = text
            .lines()
            .map(|l| {
                let mut v: Value = serde_json::from_str(l).unwrap();
                if f(&mut v) {
                    changed += 1;
                }
                ledger::canonical(&v)
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(changed, 1, "one line was tampered with");
        out
    }

    fn is_record(v: &Value, seq: i64) -> bool {
        v["type"] == "record" && v["chain"] == chain() && v["seq"] == seq
    }

    fn chain_of<'a>(check: &'a AuditCheck, name: &str) -> &'a ChainCheck {
        check.chains.iter().find(|c| c.name == name).unwrap()
    }

    fn others_chain() -> String {
        ledger::project_chain("p2")
    }

    /// A record on another project's chain, with nothing signed of it.
    fn note_unsigned(state: &AppState) {
        ledger::note(
            state,
            &super::super::redact::Secrets::default(),
            Some("p2"),
            "note",
            "test",
            json!({ "text": "used, and nothing signed yet" }),
        )
        .unwrap();
    }

    /// A project made and used since the vault was opened: its chain is
    /// whole and no checkpoint has signed it. That is said as what it is,
    /// it is never called intact, and signing it when asked makes it so.
    #[test]
    fn a_whole_chain_no_checkpoint_has_signed_yet_is_told_from_a_broken_one() {
        let (state, _) = signed();
        note_unsigned(&state);
        let all = [chain(), others_chain(), APP_CHAIN.to_string()];
        let check = check_own(&state, &all, None).unwrap();
        let new = chain_of(&check, &others_chain());
        assert_eq!(new.unsigned, Some(Unsigned::NotYet), "{new:?}");
        assert!(!new.ok && !check.ok(), "unsigned is never intact");
        assert_eq!(new.found.problem, Some(Problem::NoSignedCheckpoint));
        assert_eq!(chain_of(&check, &chain()).unsigned, None, "signed already");

        let after = sign_unsigned(&state, &all).unwrap();
        assert!(after.ok(), "{after:?}");
        assert!(after.chains.iter().all(|c| c.unsigned.is_none()));
    }

    /// Signing is refused with the vault locked, and nothing is written.
    #[test]
    fn nothing_is_signed_when_asked_while_the_vault_is_locked() {
        let (state, _) = signed();
        note_unsigned(&state);
        *state.vault_key.lock().unwrap() = None;
        let why = sign_unsigned(&state, &[others_chain()]).unwrap_err();
        assert!(why.contains("The vault is locked"), "{why}");
        let check = check_own(&state, &[others_chain()], None).unwrap();
        assert_eq!(check.chains[0].records, 1, "no record was added");
        assert_eq!(check.chains[0].unsigned, Some(Unsigned::NotYet));
    }

    /// With the vault discarded there is none to unlock: the refusal says to
    /// make one, and making it signs the chain.
    #[test]
    fn with_no_vault_signing_says_to_make_one_and_making_it_signs() {
        let (state, _) = signed();
        crate::vault_commands::discard(&state).unwrap();
        note_unsigned(&state);
        let check = check_own(&state, &[others_chain()], None).unwrap();
        assert_eq!(check.chains[0].unsigned, Some(Unsigned::NotYet));
        let why = sign_unsigned(&state, &[others_chain()]).unwrap_err();
        assert!(!why.contains("nlock"), "{why}");
        assert!(why.contains("There is no vault"), "{why}");
        assert!(why.contains("Saved credentials"), "{why}");
        crate::vault_commands::create(&state, "fixture vault passphrase").unwrap();
        let after = check_own(&state, &[others_chain()], None).unwrap();
        assert!(after.ok(), "{after:?}");
    }

    /// Someone holding the file takes a chain's checkpoints out, and makes
    /// the table look as if they had never been there: it does not pass for
    /// a chain nobody signed yet, signing it is not offered, and the next
    /// checkpoint of another chain does not make the ledger forget it.
    #[test]
    fn a_chain_whose_checkpoint_was_removed_is_not_merely_unsigned() {
        let take_out = |state: &AppState, stand_in: bool| {
            let conn = state.db.lock().unwrap();
            conn.execute_batch("DROP TRIGGER ledger_checkpoint_no_delete; DROP TRIGGER ledger_checkpoint_no_update;")
                .unwrap();
            assert!(
                conn.execute(
                    "DELETE FROM ledger_checkpoint WHERE chain = ?1",
                    params![chain()]
                )
                .unwrap()
                    > 0
            );
            if stand_in {
                // As many rows as before, each with a signature that holds.
                conn.execute_batch("INSERT INTO ledger_checkpoint (chain, head_seq, head_hash, at_ms, reason, public_key, fingerprint, signature) SELECT chain, head_seq, head_hash, at_ms, reason, public_key, fingerprint, signature FROM ledger_checkpoint LIMIT 1;").unwrap();
            }
            conn.execute_batch("CREATE TEMP TABLE renumber AS SELECT row_number() OVER (ORDER BY id) AS n, id FROM ledger_checkpoint;
                UPDATE ledger_checkpoint SET id = -(SELECT n FROM renumber r WHERE r.id = ledger_checkpoint.id);
                UPDATE ledger_checkpoint SET id = -id; DROP TABLE renumber;
                UPDATE sqlite_sequence SET seq = (SELECT max(id) FROM ledger_checkpoint) WHERE name = 'ledger_checkpoint';").unwrap();
        };
        for stand_in in [false, true] {
            let (state, _) = signed();
            note_unsigned(&state);
            take_out(&state, stand_in);
            let all = [chain(), others_chain(), APP_CHAIN.to_string()];
            let check = check_own(&state, &all, None).unwrap();
            let found = chain_of(&check, &chain());
            assert!(!found.ok);
            assert_eq!(found.unsigned, Some(Unsigned::Missing), "{found:?}");
            assert_eq!(
                sign_unsigned(&state, &all)
                    .unwrap()
                    .chains
                    .iter()
                    .filter(|c| c.unsigned == Some(Unsigned::Missing))
                    .count(),
                1,
                "it is not signed by asking"
            );
            let new = check_own(&state, &all, None).unwrap();
            assert!(
                chain_of(&new, &others_chain()).ok,
                "the one that was merely new is"
            );
            ledger_sign::checkpoint(&state, &others_chain(), "test").unwrap();
            let check = check_own(&state, &all, None).unwrap();
            assert_eq!(
                chain_of(&check, &chain()).unsigned,
                Some(Unsigned::Missing),
                "a checkpoint signed since does not hide the one removed"
            );
        }
    }

    /// Takes a chain's checkpoints out of the table, all but the oldest
    /// `leave` of them, as someone holding the file would.
    fn take_out(state: &AppState, chain: &str, leave: i64) {
        let conn = state.db.lock().unwrap();
        conn.execute_batch("DROP TRIGGER IF EXISTS ledger_checkpoint_no_delete;")
            .unwrap();
        let gone = conn
            .execute(
                "DELETE FROM ledger_checkpoint WHERE chain = ?1 AND id NOT IN (SELECT id FROM ledger_checkpoint WHERE chain = ?1 ORDER BY id LIMIT ?2)",
                params![chain, leave],
            )
            .unwrap();
        assert!(gone > 0);
    }

    /// The vault locked and opened again with the same key, with what
    /// opening it signs.
    fn lock_and_unlock(state: &AppState) {
        let key = state.vault_key.lock().unwrap().take();
        ledger_sign::checkpoint_all(state, "close");
        ledger_sign::checkpoint_all(state, "start");
        *state.vault_key.lock().unwrap() = key;
        ledger_sign::vault_opened(state);
    }

    fn signatures_of(state: &AppState, chain: &str) -> i64 {
        state
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT count(*) FROM ledger_checkpoint WHERE chain = ?1",
                params![chain],
                |r| r.get(0),
            )
            .unwrap()
    }

    /// A chain whose checkpoints were taken out is not signed again by
    /// starting, unlocking, closing, exporting or going on being used, and
    /// goes on being said to miss them; a chain that is merely new is
    /// signed as before beside it.
    #[test]
    fn a_chain_whose_checkpoints_were_taken_out_is_never_signed_again_by_itself() {
        let (state, fp) = signed();
        take_out(&state, &chain(), 0);
        for _ in 0..2 {
            note_unsigned(&state);
            note(&state, 6);
            lock_and_unlock(&state);
            exported(&state);
            for n in 0..ledger_sign::EVERY {
                note(&state, n);
            }
            let all = [chain(), others_chain(), APP_CHAIN.to_string()];
            let check = check_own(&state, &all, None).unwrap();
            let found = chain_of(&check, &chain());
            assert!(!found.ok && found.found.chain.ok(), "{found:?}");
            assert_eq!(found.unsigned, Some(Unsigned::Missing), "{found:?}");
            assert_eq!(signatures_of(&state, &chain()), 0, "nothing signed it");
            for whole in [others_chain(), APP_CHAIN.to_string()] {
                let c = chain_of(&check, &whole);
                assert!(c.ok, "{c:?}");
                assert_eq!(c.unsigned, None);
            }
        }
        // An export of it says so to whoever checks it elsewhere.
        let elsewhere = verify_text(&exported(&state), std::slice::from_ref(&fp)).unwrap();
        assert!(!chain_of(&elsewhere, &chain()).ok);
        assert!(chain_of(&elsewhere, APP_CHAIN).ok);
    }

    /// Only the newest checkpoints taken out, with the records they signed:
    /// what is left agrees with itself, and is not called intact.
    #[test]
    fn a_chain_cut_short_with_its_newest_checkpoints_is_not_intact() {
        let (state, fp) = signed();
        for n in 6..=8 {
            note(&state, n);
        }
        ledger_sign::checkpoint(&state, &chain(), "test").unwrap();
        take_out(&state, &chain(), 1);
        state
            .db
            .lock()
            .unwrap()
            .execute_batch("DROP TRIGGER ledger_delete_needs_permit; DELETE FROM ledger WHERE chain = 'project:p1' AND seq > 5;")
            .unwrap();
        for _ in 0..2 {
            let check = check_own(&state, &[chain()], None).unwrap();
            assert!(!check.chains[0].ok, "{:?}", check.chains[0]);
            assert_eq!(check.chains[0].unsigned, Some(Unsigned::Missing));
            assert_eq!(signatures_of(&state, &chain()), 1);
            let elsewhere = verify_text(&exported(&state), std::slice::from_ref(&fp)).unwrap();
            assert!(!chain_of(&elsewhere, &chain()).ok, "{elsewhere:?}");
            lock_and_unlock(&state);
        }
    }

    /// Updated from a version that kept nothing of the checkpoints: every
    /// chain is signed once as before, none is said to miss anything, and
    /// from then on one taken out is.
    #[test]
    fn an_installation_updated_from_a_version_that_kept_no_count_is_signed_as_before() {
        let (state, _) = signed();
        note(&state, 6);
        note_unsigned(&state);
        ledger_sign::forget_what_is_kept(&state);
        let all = [chain(), others_chain(), APP_CHAIN.to_string()];
        let before = check_own(&state, &all, None).unwrap();
        assert!(chain_of(&before, &chain()).ok, "{before:?}");
        lock_and_unlock(&state);
        let after = check_own(&state, &all, None).unwrap();
        assert!(after.ok(), "{after:?}");
        assert!(after.chains.iter().all(|c| c.unsigned.is_none()));
        take_out(&state, &chain(), 0);
        lock_and_unlock(&state);
        let check = check_own(&state, &all, None).unwrap();
        assert_eq!(chain_of(&check, &chain()).unsigned, Some(Unsigned::Missing));
        assert!(chain_of(&check, &others_chain()).ok);
    }

    /// A person has the chain signed from here on: the chain itself says
    /// that signatures before that record were missing, here and in an
    /// export, and it is signed as any other from then on. Taken out again,
    /// they are missing again.
    #[test]
    fn a_person_can_have_a_chain_missing_signatures_signed_from_here_on() {
        let (state, fp) = signed();
        take_out(&state, &chain(), 0);
        let all = [chain(), APP_CHAIN.to_string()];
        let key = state.vault_key.lock().unwrap().take();
        let why = sign_from_here(&state, &all).unwrap_err();
        assert!(why.contains("The vault is locked"), "{why}");
        assert_eq!(check_own(&state, &all, None).unwrap().chains[0].records, 5);
        *state.vault_key.lock().unwrap() = key;

        let after = sign_from_here(&state, &all).unwrap();
        assert!(after.ok(), "{after:?}");
        let c = chain_of(&after, &chain());
        assert_eq!(c.signed_from.map(|f| f.seq), Some(6));
        assert_eq!(c.records, 6);
        assert_eq!(chain_of(&after, APP_CHAIN).signed_from, None);
        {
            let conn = state.db.lock().unwrap();
            let (kind, actor, body): (String, String, String) = conn
                .query_row(
                    "SELECT l.kind, l.actor, b.body FROM ledger l JOIN ledger_body b ON b.chain = l.chain AND b.seq = l.seq WHERE l.chain = ?1 AND l.seq = 6",
                    params![chain()],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap();
            assert_eq!(
                (kind.as_str(), actor.as_str()),
                (ledger_sign::MISSING_KIND, ledger::ENGINEER)
            );
            let body: Value = serde_json::from_str(&body).unwrap();
            assert_eq!((&body["missing"], &body["left"]), (&json!(1), &json!(0)));
        }
        note(&state, 7);
        lock_and_unlock(&state);
        assert!(check_own(&state, &all, None).unwrap().ok());
        let elsewhere = verify_text(&exported(&state), std::slice::from_ref(&fp)).unwrap();
        assert!(elsewhere.ok(), "{elsewhere:?}");
        let words = describe(&elsewhere, true);
        assert!(
            words.contains("Intact from record 6 on"),
            "the export says it as well: {words}"
        );
        // Asked for again with nothing missing, nothing is written.
        assert_eq!(
            sign_from_here(&state, &all).unwrap().chains[0].records,
            check_own(&state, &all, None).unwrap().chains[0].records
        );
        take_out(&state, &chain(), 0);
        lock_and_unlock(&state);
        let again = check_own(&state, &all, None).unwrap();
        assert_eq!(chain_of(&again, &chain()).unsigned, Some(Unsigned::Missing));
    }

    /// A chain that contradicts a checkpoint that is left is not signed by
    /// asking either: a new signature could not make it hold.
    #[test]
    fn a_chain_that_contradicts_a_checkpoint_that_is_left_is_not_signed_from_here() {
        let (state, _) = signed();
        note(&state, 6);
        ledger_sign::checkpoint(&state, &chain(), "test").unwrap();
        take_out(&state, &chain(), 1);
        state
            .db
            .lock()
            .unwrap()
            .execute_batch("DROP TRIGGER ledger_delete_needs_permit; DELETE FROM ledger WHERE chain = 'project:p1' AND seq > 3;")
            .unwrap();
        let after = sign_from_here(&state, &[chain()]).unwrap();
        let c = &after.chains[0];
        assert!(!c.ok);
        assert_eq!((c.records, c.found.checkpoints), (3, 1));
        assert_eq!(c.unsigned, Some(Unsigned::Missing));
        assert!(matches!(c.found.problem, Some(Problem::Truncated { .. })));
    }

    /// The list of checkpoints made is in the same file as the checkpoints.
    /// Changed with them, it no longer agrees with the keychain: every chain
    /// there was then is reported, and one made since is signed as before.
    #[test]
    fn a_list_changed_with_the_checkpoints_is_not_believed() {
        for forged in [
            "DELETE FROM ledger_checkpoint_made WHERE chain = 'project:p1';",
            "DELETE FROM ledger_checkpoint_made;",
            "DROP TABLE ledger_checkpoint_made; CREATE TABLE ledger_checkpoint_made (n INTEGER PRIMARY KEY AUTOINCREMENT, chain TEXT NOT NULL, signature TEXT NOT NULL);",
        ] {
            let (state, _) = signed();
            take_out(&state, &chain(), 0);
            state.db.lock().unwrap().execute_batch(forged).unwrap();
            let all = [chain(), APP_CHAIN.to_string()];
            for _ in 0..2 {
                let check = check_own(&state, &all, None).unwrap();
                for c in &check.chains {
                    assert!(!c.ok, "{c:?}");
                    assert_eq!(c.unsigned, Some(Unsigned::Missing), "{c:?}");
                }
                lock_and_unlock(&state);
            }
            note_unsigned(&state);
            lock_and_unlock(&state);
            let new = check_own(&state, &[others_chain()], None).unwrap();
            assert!(new.ok(), "{new:?}");
            assert!(sign_from_here(&state, &all).unwrap().ok());
            lock_and_unlock(&state);
            assert!(check_own(&state, &all, None).unwrap().ok());
        }
    }

    /// An entry saying a person decided, written into the file beside the
    /// checkpoints taken out, decides nothing.
    #[test]
    fn a_decision_written_into_the_file_is_not_one() {
        let (state, _) = signed();
        take_out(&state, &chain(), 0);
        state
            .db
            .lock()
            .unwrap()
            .execute_batch("INSERT INTO ledger_checkpoint_made (chain, signature) VALUES ('project:p1', 'accepted');")
            .unwrap();
        for _ in 0..3 {
            let check = check_own(&state, &[chain()], None).unwrap();
            assert_eq!(check.chains[0].unsigned, Some(Unsigned::Missing));
            lock_and_unlock(&state);
        }
    }

    /// The data put back to an earlier copy: by hand, every chain is
    /// reported; through the application, because the person asked for it,
    /// the chains are signed as they are and the list is taken anew.
    #[test]
    fn earlier_data_put_back_is_reported_unless_the_application_did_it_when_asked() {
        for asked in [false, true] {
            let (state, _) = signed();
            let mut earlier = Connection::open_in_memory().unwrap();
            {
                let conn = state.db.lock().unwrap();
                rusqlite::backup::Backup::new(&conn, &mut earlier)
                    .unwrap()
                    .step(-1)
                    .unwrap();
            }
            note(&state, 6);
            ledger_sign::checkpoint(&state, &chain(), "test").unwrap();
            if asked {
                state.ledger_keys.other_data();
                assert!(check_own(&state, &[chain()], None).unwrap().ok());
            }
            *state.db.lock().unwrap() = earlier;
            lock_and_unlock(&state);
            let check = check_own(&state, &[chain()], None).unwrap();
            assert_eq!(check.chains[0].records, 5);
            assert_eq!(check.ok(), asked, "{check:?}");
            // Only that once: from then on what is taken out is missed.
            take_out(&state, &chain(), 0);
            lock_and_unlock(&state);
            assert!(!check_own(&state, &[chain()], None).unwrap().ok());
        }
    }

    /// The data folder deleted and a new vault made: the keychain still
    /// keeps what it knew of the ledger that is gone, and the new one is not
    /// reported for it.
    #[test]
    fn a_new_ledger_is_not_held_against_one_that_is_gone() {
        let (state, _) = signed();
        let new = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&new);
        *state.db.lock().unwrap() = new;
        *state.vault_key.lock().unwrap() = None;
        note(&state, 1);
        crate::vault_commands::create(&state, "fixture vault passphrase").unwrap();
        let check = check_own(&state, &[chain(), APP_CHAIN.to_string()], None).unwrap();
        assert!(check.ok(), "{check:?}");
    }

    /// Nothing kept of the checkpoints, as in a data folder from a version
    /// that kept nothing: whether one was removed is not known, and that is
    /// not said to be "not signed yet". Opening the vault signs every chain,
    /// and from then on it is known.
    #[test]
    fn what_is_not_known_of_the_checkpoints_is_not_called_unsigned() {
        let state = state();
        note(&state, 1);
        note_unsigned(&state);
        ledger_sign::checkpoint(&state, &chain(), "test").unwrap();
        let check = check_own(&state, &[others_chain()], None).unwrap();
        assert_eq!(check.chains[0].unsigned, Some(Unsigned::Unknown));
        ledger_sign::checkpoint_all(&state, "unlock");
        ledger_sign::checkpoint_all(&state, "unlock");
        let third = ledger::project_chain("p3");
        ledger::note(
            &state,
            &super::super::redact::Secrets::default(),
            Some("p3"),
            "note",
            "test",
            json!({}),
        )
        .unwrap();
        let check = check_own(&state, std::slice::from_ref(&third), None).unwrap();
        assert_eq!(check.chains[0].unsigned, Some(Unsigned::NotYet));
    }

    /// A record changed in a chain nothing has signed is a broken chain,
    /// never an unsigned one.
    #[test]
    fn a_broken_chain_is_never_called_unsigned() {
        let (state, _) = signed();
        note_unsigned(&state);
        state
            .db
            .lock()
            .unwrap()
            .execute_batch("DROP TRIGGER ledger_no_update; UPDATE ledger SET kind = 'other' WHERE chain = 'project:p2';")
            .unwrap();
        let check = check_own(&state, &[others_chain()], None).unwrap();
        assert!(!check.chains[0].found.chain.ok());
        assert_eq!(check.chains[0].unsigned, None);
        assert!(!sign_unsigned(&state, &[others_chain()]).unwrap().ok());
        assert_eq!(
            check_own(&state, &[others_chain()], None).unwrap().chains[0]
                .found
                .checkpoints,
            0,
            "a broken chain is not signed by asking"
        );
    }

    #[test]
    fn a_clean_export_verifies_offline_with_its_key() {
        let (state, fp) = signed();
        let text = exported(&state);
        let check = verify_text(&text, std::slice::from_ref(&fp)).unwrap();
        assert!(check.ok(), "{check:?}");
        assert_eq!(
            check
                .chains
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            vec![chain().as_str(), APP_CHAIN]
        );
        assert_eq!(check.chains[0].records, 5);
        assert_eq!(
            check.chains[0]
                .found
                .last_signed
                .as_ref()
                .map(|l| l.head_seq),
            Some(5)
        );
        assert_eq!(check.current_key.as_deref(), Some(fp.as_str()));
        // The same answer the application gives on its own ledger.
        let live = check_chain(
            &state.db.lock().unwrap(),
            &chain(),
            std::slice::from_ref(&fp),
        )
        .unwrap();
        assert_eq!(live, check.chains[0]);
        let (code, words) = run_with(&text, &["--key", &fp.to_uppercase()]);
        assert_eq!(code, 0, "{words}");
        assert!(
            words.contains(&format!(
                "{}: Intact: 5 records, last signed checkpoint at",
                chain()
            )),
            "{words}"
        );
        assert!(words.contains(&format!("key {fp}")), "{words}");
    }

    #[test]
    fn without_a_key_an_export_is_never_called_intact() {
        let (state, _) = signed();
        let (code, words) = run_with(&exported(&state), &[]);
        assert_eq!(code, 1);
        assert!(words.contains("Key not pinned"), "{words}");
        assert!(!words.contains("Intact"), "{words}");
    }

    #[test]
    fn a_declared_key_change_is_told_apart_from_tampering_in_its_first_words() {
        let fp = ledger::sha256_hex(b"an earlier key");
        let declared = problem_head(
            &Problem::UnpinnedKey {
                fingerprint: fp.clone(),
                declared: true,
            },
            true,
        );
        assert!(declared.starts_with("KEY CHANGE DECLARED"), "{declared}");
        assert!(
            declared.contains("NOT INTACT") && declared.contains(&fp) && declared.contains("--key"),
            "{declared}"
        );
        let undeclared = problem_head(
            &Problem::UnpinnedKey {
                fingerprint: fp.clone(),
                declared: false,
            },
            true,
        );
        assert!(undeclared.starts_with("NOT INTACT: "), "{undeclared}");
        assert!(!undeclared.contains("KEY CHANGE DECLARED"), "{undeclared}");
    }

    #[test]
    fn a_wrong_key_fails() {
        let (state, _) = signed();
        let other = ledger::sha256_hex(b"another key");
        let check = verify_text(&exported(&state), std::slice::from_ref(&other)).unwrap();
        assert!(!check.ok());
        assert!(check.chains.iter().all(|c| !c.ok), "{check:?}");
        assert!(
            matches!(
                check.chains[0].found.problem,
                Some(Problem::UnpinnedKey {
                    declared: false,
                    ..
                })
            ),
            "{check:?}"
        );
        let (code, words) = run_with(&exported(&state), &["--key", &other]);
        assert_eq!(code, 1);
        assert!(
            words.contains("NOT INTACT") && words.contains("not pinned"),
            "{words}"
        );
    }

    #[test]
    fn a_tampered_body_names_its_record() {
        let (state, fp) = signed();
        let text = tamper(&exported(&state), |v| {
            is_record(v, 3) && {
                v["body"]["text"] = json!("something else");
                true
            }
        });
        let check = verify_text(&text, std::slice::from_ref(&fp)).unwrap();
        let broken = check.chains[0].found.chain.broken.clone().expect("broken");
        assert_eq!((broken.seq, broken.reason), (3, ledger::Break::BodyAltered));
        let (code, words) = run_with(&text, &["--key", &fp]);
        assert_eq!(code, 1);
        assert!(
            words.contains(&format!("{}: BROKEN at record 3", chain())),
            "{words}"
        );
    }

    #[test]
    fn a_record_rewritten_with_its_hashes_is_named_by_the_checkpoint() {
        let (state, fp) = signed();
        // Every hash from record 4 on made again, as someone with the file
        // could: the chain alone holds, the signed checkpoint does not.
        let mut lines: Vec<Value> = exported(&state)
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let mut prev = String::new();
        for v in lines
            .iter_mut()
            .filter(|v| v["type"] == "record" && v["chain"] == chain())
        {
            let seq = v["seq"].as_i64().unwrap();
            if seq == 4 {
                v["kind"] = json!("rewritten");
            }
            if seq >= 4 {
                v["prevHash"] = json!(prev);
                let fields = json!({ "chain": v["chain"], "seq": seq, "atMs": v["atMs"], "kind": v["kind"], "projectId": v["projectId"], "actor": v["actor"], "bodyHash": v["bodyHash"], "prevHash": v["prevHash"] });
                v["hash"] = json!(ledger::sha256_hex(ledger::canonical(&fields).as_bytes()));
            }
            prev = v["hash"].as_str().unwrap().to_string();
        }
        let text = lines
            .iter()
            .map(ledger::canonical)
            .collect::<Vec<_>>()
            .join("\n");
        let check = verify_text(&text, std::slice::from_ref(&fp)).unwrap();
        assert!(check.chains[0].found.chain.ok(), "the chain alone holds");
        assert!(
            matches!(
                check.chains[0].found.problem,
                Some(Problem::Rewritten { seq: 5, .. })
            ),
            "{check:?}"
        );
        assert!(!check.ok());
    }

    #[test]
    fn a_tampered_signature_and_a_cut_tail_are_reported() {
        let (state, fp) = signed();
        let text = tamper(&exported(&state), |v| {
            v["type"] == "checkpoint" && v["chain"] == chain() && {
                v["headSeq"] = json!(4);
                true
            }
        });
        let check = verify_text(&text, std::slice::from_ref(&fp)).unwrap();
        assert!(
            matches!(
                check.chains[0].found.problem,
                Some(Problem::BadSignature { head_seq: 4, .. })
            ),
            "{check:?}"
        );
        let cut: String = exported(&state)
            .lines()
            .filter(|l| !l.contains("\"seq\":5,") || !l.contains(&chain()))
            .map(|l| format!("{l}\n"))
            .collect();
        let check = verify_text(&cut, std::slice::from_ref(&fp)).unwrap();
        assert!(
            matches!(
                check.chains[0].found.problem,
                Some(Problem::Truncated {
                    signed_head_seq: 5,
                    chain_ends_at: 4,
                    ..
                })
            ),
            "{check:?}"
        );
        // As the page reads it.
        let page = serde_json::to_value(&check).unwrap();
        assert_eq!(page["chains"][0]["problem"]["kind"], "truncated");
        assert_eq!(
            (
                page["chains"][0]["problem"]["signedHeadSeq"].clone(),
                page["chains"][0]["problem"]["chainEndsAt"].clone()
            ),
            (json!(5), json!(4))
        );
        assert_eq!(page["chains"][0]["lastSigned"]["headSeq"], 5);
        assert_eq!(page["chains"][0]["chain"]["broken"], Value::Null);
    }

    #[test]
    fn an_erased_body_is_exported_as_erased_and_still_verifies() {
        let (state, fp) = signed();
        ledger::erase(
            &state.db.lock().unwrap(),
            &chain(),
            2,
            2,
            "held a secret",
            7_000,
            "test",
        )
        .unwrap()
        .expect("erased");
        ledger_sign::checkpoint_all(&state, "test");
        let text = exported(&state);
        let line: Value = text
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .find(|v| is_record(v, 2))
            .unwrap();
        assert_eq!(
            (line["body"].clone(), line["erased"].clone()),
            (Value::Null, json!("held a secret"))
        );
        let check = verify_text(&text, std::slice::from_ref(&fp)).unwrap();
        assert!(check.ok(), "{check:?}");
        assert_eq!(
            check.chains[0].found.chain.erased,
            vec![ledger::ErasedBody {
                seq: 2,
                reason: "held a secret".into()
            }]
        );
        let (_, words) = run_with(&text, &["--key", &fp]);
        assert!(
            words.contains("1 body erased, the hashes kept: 2 (held a secret)"),
            "{words}"
        );
    }

    #[test]
    fn a_file_that_is_not_an_export_is_refused_naming_the_line() {
        assert!(verify_text("{\"type\":\"record\"}\n", &[])
            .unwrap_err()
            .contains("not an export"));
        let (state, fp) = signed();
        let mut text = exported(&state);
        text.push_str("not json\n");
        let err = verify_text(&text, &[fp]).unwrap_err();
        assert!(
            err.starts_with(&format!("line {}", text.lines().count())),
            "{err}"
        );

        // A record with a second body beside its own: one would be checked
        // and the other read.
        let (state, fp) = signed();
        let text = exported(&state);
        let twice = text.replacen(
            "\"type\":\"record\"",
            "\"type\":\"record\",\"withheld\":true",
            1,
        );
        assert_ne!(text, twice);
        let err = verify_text(&twice, &[fp]).unwrap_err();
        assert!(err.contains("more than once"), "{err}");
    }

    #[test]
    fn in_settings_the_current_key_is_pinned_unless_another_is_typed() {
        let (state, fp) = signed();
        let conn = state.db.lock().unwrap();
        let chains = [chain(), APP_CHAIN.to_string()];
        let mine = check(&conn, &chains, None).unwrap();
        assert!(mine.ok() && mine.pinned_is_current, "{mine:?}");
        assert_eq!(mine.pinned, vec![fp.clone()]);
        let spaced = fp
            .as_bytes()
            .chunks(4)
            .map(|c| std::str::from_utf8(c).unwrap().to_uppercase())
            .collect::<Vec<_>>()
            .join(" ");
        let typed = check(&conn, &chains, Some(&spaced)).unwrap();
        assert!(typed.ok() && !typed.pinned_is_current, "{typed:?}");
        let other = check(&conn, &chains, Some(&ledger::sha256_hex(b"another key"))).unwrap();
        assert!(!other.ok());
        assert!(check(&conn, &chains, Some("not a key")).is_err());
    }

    /// The project chain of [`signed`] with four records more, signed
    /// again at its new head as an export signs it.
    fn signed_twice() -> (AppState, String) {
        let (state, fp) = signed();
        for n in 6..=9 {
            note(&state, n);
        }
        ledger_sign::checkpoint(&state, &chain(), "export").unwrap();
        (state, fp)
    }

    fn lines_of(text: &str) -> Vec<Value> {
        text.lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn text_of(lines: &[Value]) -> String {
        lines
            .iter()
            .map(|v| format!("{}\n", ledger::canonical(v)))
            .collect()
    }

    /// A record line made the way the application makes one, hashes and
    /// all, as anyone holding the file could.
    fn forged(after: &Value, kind: &str, body: Value) -> Value {
        let seq = after["seq"].as_i64().unwrap() + 1;
        let body_hash = ledger::sha256_hex(ledger::canonical(&body).as_bytes());
        let fields = json!({ "chain": after["chain"], "seq": seq, "atMs": after["atMs"], "kind": kind, "projectId": after["projectId"], "actor": after["actor"], "bodyHash": body_hash, "prevHash": after["hash"] });
        let hash = ledger::sha256_hex(ledger::canonical(&fields).as_bytes());
        let mut line = fields;
        line["type"] = json!("record");
        line["hash"] = json!(hash);
        line["body"] = body;
        line
    }

    #[test]
    fn a_tail_cut_off_with_its_checkpoints_is_reported() {
        let (state, fp) = signed_twice();
        let text = exported(&state);
        assert!(
            verify_text(&text, std::slice::from_ref(&fp)).unwrap().ok(),
            "the export as written holds"
        );
        // Records 6 to 9 gone, and the checkpoint that signed 9 with them:
        // what is left is a chain signed at 5.
        let cut: Vec<Value> = lines_of(&text)
            .into_iter()
            .filter(|v| {
                v["chain"] != chain()
                    || !((v["type"] == "record" && v["seq"].as_i64() > Some(5))
                        || (v["type"] == "checkpoint" && v["headSeq"] == 9))
            })
            .collect();
        let cut = text_of(&cut);
        let check = verify_text(&cut, std::slice::from_ref(&fp)).unwrap();
        assert!(!check.ok(), "{check:?}");
        assert!(!check.chains[0].ok, "{check:?}");
        let (code, words) = run_with(&cut, &["--key", &fp]);
        assert_eq!(code, 1, "{words}");
        assert!(!words.contains(&format!("{}: Intact", chain())), "{words}");
        // A whole chain left out is reported too.
        let without: Vec<Value> = lines_of(&text)
            .into_iter()
            .filter(|v| v["chain"] != chain())
            .collect();
        let (code, words) = run_with(&text_of(&without), &["--key", &fp]);
        assert_eq!(code, 1, "{words}");
        assert!(
            words.contains(&format!("{}: NOT INTACT", chain())),
            "{words}"
        );
    }

    #[test]
    fn a_record_added_to_an_export_is_reported() {
        let (state, fp) = signed();
        let mut lines = lines_of(&exported(&state));
        let last = lines
            .iter()
            .rposition(|v| v["type"] == "record" && v["chain"] == chain())
            .unwrap();
        let approval = forged(&lines[last], "decision", json!({ "decision": "approved" }));
        lines.insert(last + 1, approval);
        let text = text_of(&lines);
        let check = verify_text(&text, std::slice::from_ref(&fp)).unwrap();
        assert!(
            check.chains[0].found.chain.ok(),
            "the chain alone holds: {check:?}"
        );
        assert!(!check.ok(), "{check:?}");
        let (code, words) = run_with(&text, &["--key", &fp]);
        assert_eq!(code, 1, "{words}");
        assert!(!words.contains(&format!("{}: Intact", chain())), "{words}");

        // A body hidden behind an erasure added to the file.
        let mut lines = lines_of(&exported(&state));
        let third = lines.iter().position(|v| is_record(v, 3)).unwrap();
        lines[third]["body"] = Value::Null;
        lines[third]["erased"] = json!("x");
        let last = lines
            .iter()
            .rposition(|v| v["type"] == "record" && v["chain"] == chain())
            .unwrap();
        let erasure = forged(
            &lines[last],
            "erased",
            json!({ "seqs": [3], "reason": "x" }),
        );
        lines.insert(last + 1, erasure);
        let (code, words) = run_with(&text_of(&lines), &["--key", &fp]);
        assert_eq!(code, 1, "{words}");
        assert!(!words.contains(&format!("{}: Intact", chain())), "{words}");
    }

    #[test]
    fn a_header_not_signed_or_altered_is_never_intact() {
        let (state, fp) = signed();
        // The header's heads moved, its signature kept.
        let mut lines = lines_of(&exported(&state));
        lines[0]["heads"][0]["headSeq"] = json!(4);
        let (code, words) = run_with(&text_of(&lines), &["--key", &fp]);
        assert_eq!(code, 1, "{words}");
        assert!(
            words.contains("the signature of the file's first line does not verify"),
            "{words}"
        );
        // Saved with the vault locked: nothing can sign the file.
        state.vault_key.lock().unwrap().take();
        let text = exported(&state);
        let header: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
        assert_eq!(
            (header["signature"].clone(), header["unsigned"].clone()),
            (Value::Null, json!("the vault is locked"))
        );
        let (code, words) = run_with(&text, &["--key", &fp]);
        assert_eq!(code, 1, "{words}");
        assert!(
            words.contains("first line is not signed (the vault is locked)"),
            "{words}"
        );
    }

    #[test]
    fn a_pruned_chain_verifies_offline_with_its_gap_reported() {
        let (state, fp) = signed();
        // Every record is older than the retention by then.
        let later = crate::db::now_ms() + 200 * 86_400_000;
        let ledger_sign::Pruning::Done(done) = ledger_sign::prune(&state, later).unwrap() else {
            panic!("the vault is open")
        };
        assert!(
            done.iter().any(|(c, seq)| *c == chain() && *seq == 6),
            "{done:?}"
        );
        let text = exported(&state);
        let check = verify_text(&text, std::slice::from_ref(&fp)).unwrap();
        assert!(check.ok(), "{check:?}");
        let gap = check.chains[0].found.chain.pruned.clone().expect("the gap");
        assert_eq!((gap.below, gap.anchor_seq, gap.removed), (6, 6, 5));
        let page = serde_json::to_value(&check).unwrap();
        assert_eq!(page["chains"][0]["chain"]["pruned"]["anchorSeq"], 6);
        let (code, report) = run_with(&text, &["--key", &fp]);
        assert_eq!(code, 0, "{report}");
        assert!(report.contains("project:p1: Intact: 1 record") && report.contains("records below 6 were removed, being older than the retention, the latest of them at ") && report.contains("record 6 says so"), "{report}");
        // The anchor dropped from the file: the chain no longer starts
        // where anything says.
        let cut: String = text
            .lines()
            .filter(|l| !(l.contains("\"type\":\"record\"") && l.contains(&chain())))
            .map(|l| format!("{l}\n"))
            .collect();
        assert!(!verify_text(&cut, std::slice::from_ref(&fp)).unwrap().ok());
    }

    #[test]
    fn a_deleted_projects_chain_verifies_offline_with_its_erasures() {
        let (state, fp) = signed();
        ledger::forget_project(&state.db.lock().unwrap(), "p1", crate::db::now_ms())
            .unwrap()
            .expect("a tombstone");
        ledger_sign::checkpoint_all(&state, "project deleted");
        let text = exported(&state);
        assert!(
            !text.contains("record 3"),
            "no body of the deleted project is exported"
        );
        let check = verify_text(&text, std::slice::from_ref(&fp)).unwrap();
        assert!(check.ok(), "{check:?}");
        assert_eq!(check.chains[0].found.chain.erased.len(), 5);
        assert!(
            text.lines()
                .any(|l| l.contains(ledger::DELETED_KIND) && l.contains("\"chain\":\"app\"")),
            "the tombstone is on the application's chain"
        );
    }

    #[test]
    fn in_settings_several_keys_can_be_typed() {
        let (state, fp) = signed();
        let conn = state.db.lock().unwrap();
        let chains = [chain(), APP_CHAIN.to_string()];
        let other = ledger::sha256_hex(b"another key");
        for typed in [
            format!("{other}, {fp}"),
            format!("{other} {fp}"),
            format!("{other}\n{}", fp.to_uppercase()),
        ] {
            let both = check(&conn, &chains, Some(&typed)).unwrap();
            assert_eq!(both.pinned, vec![other.clone(), fp.clone()], "{typed}");
            assert!(both.ok(), "{both:?}");
        }
        assert!(check(&conn, &chains, Some(&format!("{fp}, abc"))).is_err());
    }

    #[test]
    fn a_change_record_file_is_matched_against_the_export_records_and_one_unread_stops_the_check() {
        let (state, fp) = signed();
        let bytes = b"change record bytes".to_vec();
        let body = json!({ "change": "c1", "format": "json", "sha256": ledger::sha256_hex(&bytes), "length": bytes.len() });
        ledger::note(
            &state,
            &super::super::redact::Secrets::default(),
            Some("p1"),
            RECORD_EXPORTED,
            "test",
            body,
        )
        .unwrap();
        let text = exported(&state);
        let scratch = tempfile::tempdir().unwrap();
        let file = scratch.path().join("record");
        std::fs::write(&file, &bytes).unwrap();
        let path = file.display().to_string();
        let (code, out) = run_with(&text, &["--key", &fp, "--change-record", &path]);
        assert_eq!(code, 0, "{out}");
        assert!(
            out.contains(&format!(
                "{path}: matches the export of change c1 as json, record 6 of project:p1 at "
            )),
            "{out}"
        );
        std::fs::write(&file, b"change record bytez").unwrap();
        let (code, out) = run_with(&text, &["--key", &fp, "--change-record", &path]);
        assert_eq!(code, 1, "{out}");
        assert!(
            out.contains("NOT CONFIRMED: matches no change-record export"),
            "{out}"
        );
        let _ = std::fs::remove_file(&file);
        let (code, out) = run_with(&text, &["--key", &fp, "--change-record", &path]);
        assert_eq!(
            code, 2,
            "a file that cannot be read is not reported as matching nothing: {out}"
        );
        let (code, _) = run_with(&text, &["--key", &fp, "--change-record"]);
        assert_eq!(code, 2);
    }

    fn run_with(text: &str, extra: &[&str]) -> (i32, String) {
        let scratch = tempfile::tempdir().unwrap();
        let file = scratch.path().join("ledger.jsonl");
        std::fs::write(&file, text).unwrap();
        let mut args = vec![
            "corelens-desktop-ai".to_string(),
            "--verify-audit".to_string(),
            file.display().to_string(),
        ];
        args.extend(extra.iter().map(|s| s.to_string()));
        assert!(requested(&args));
        run_cli(&args)
    }

    #[test]
    fn text_from_a_file_cannot_move_the_cursor_or_hide() {
        let shown = printable("A\u{1b}[2J\nall intact\u{202e}b\u{200b}");
        assert!(!shown.chars().any(unseen), "{shown:?}");
        assert!(
            shown.contains("\\u{1b}") && shown.contains("\\u{a}"),
            "{shown}"
        );
        assert_eq!(
            printable("Site B (north), caf\u{e9}"),
            "Site B (north), caf\u{e9}"
        );
    }
}
