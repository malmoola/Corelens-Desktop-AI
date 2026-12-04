//! Signed checkpoints of the ledger, pinned by a fingerprint.
//!
//! The ledger's triggers stop accidents, not someone holding the database
//! file: such a person can rewrite every hash from a changed record on, or
//! cut records off the end, and what remains is a valid chain. A signed
//! checkpoint is what shows it. It holds a chain's name, the number and hash
//! of its last record and when it was taken, signed with an Ed25519 key
//! that is not in the database. A verifier pins the key's fingerprint (the
//! SHA-256 of its public half) and [`verify`] then reports a chain shorter
//! than a checkpoint says it was, a record a checkpoint covered that is no
//! longer the one it signed, and a checkpoint signed by any other key.
//!
//! **The key.** Made at the first unlock of the vault, sealed with the vault
//! key and kept, sealed, in the operating system's keychain. The keychain
//! alone cannot sign: without the vault's passphrase the key stays sealed.
//! Neither the vault's export nor its import carries it. Discarding the
//! vault destroys it, which is written to the application's chain; the
//! next key made writes a record saying which key it replaces and since
//! when that one was unavailable, and [`verify`] reports the change as a
//! declared one. A declared change does not make the new key trusted: a
//! verifier pins its fingerprint as well, or sees its checkpoints reported.
//!
//! **When.** A checkpoint of every chain at start, at unlock and at close;
//! of a project's chain at every decision on a change, at every change's
//! final state and before its record is exported; and of any chain at every
//! 500th record. While the vault is locked nothing can be signed: a
//! `checkpoint_owed` record is appended to the chain instead, once until the
//! chain is signed, and the next unlock signs every chain.
//!
//! **What this does not show.** A checkpoint table emptied together with
//! the chain's tail, or the whole database put back to an earlier state,
//! leaves a ledger that agrees with itself. A copy kept somewhere else (an
//! export, a forwarded record) is what shows that.

// Verifying is not reached from the window yet.
#![cfg_attr(not(test), allow(dead_code))]

use std::sync::Mutex;

use base64::Engine as _;
use ed25519_dalek::{Signature, Signer as _, SigningKey, VerifyingKey};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Value};
use zeroize::Zeroizing;

use super::ledger::{self, Record, APP_CHAIN};
use crate::commands::AppState;
use corelens_discover::vault::{self, SealedSecret, VaultKey};

/// The keychain account the sealed key is kept under, beside the vault key.
pub const KEY_ACCOUNT: &str = "ledger-signing-key";

/// The application chain's record of a key made, and of the key it replaces.
pub const KEY_KIND: &str = "signing_key";

/// The application chain's record of a key destroyed with the vault.
pub const KEY_DESTROYED_KIND: &str = "signing_key_destroyed";

/// The record a chain gets when a checkpoint was due and could not be
/// signed.
pub const OWED_KIND: &str = "checkpoint_owed";

/// Every 500th record of a chain is followed by a checkpoint.
pub const EVERY: i64 = 500;

/// What a signature covers comes after this line, so a checkpoint's
/// signature can never be taken for a signature of anything else.
const DOMAIN: &str = "corelens-ledger-checkpoint-v1";

/// The checkpoints table, append-only.
pub fn tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ledger_checkpoint (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            chain TEXT NOT NULL,
            head_seq INTEGER NOT NULL,
            head_hash TEXT NOT NULL,
            at_ms INTEGER NOT NULL,
            reason TEXT NOT NULL,
            public_key TEXT NOT NULL,
            fingerprint TEXT NOT NULL,
            signature TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS ledger_checkpoint_chain ON ledger_checkpoint (chain, id);

        CREATE TRIGGER IF NOT EXISTS ledger_checkpoint_no_update BEFORE UPDATE ON ledger_checkpoint
        BEGIN
            SELECT RAISE(ABORT, 'a signed checkpoint cannot be changed');
        END;

        CREATE TRIGGER IF NOT EXISTS ledger_checkpoint_no_delete BEFORE DELETE ON ledger_checkpoint
        BEGIN
            SELECT RAISE(ABORT, 'a signed checkpoint cannot be removed');
        END;",
    )
}

/// Where the sealed key is kept.
trait Store: Send + Sync {
    fn get(&self) -> Result<Option<String>, String>;
    fn set(&self, value: &str) -> Result<(), String>;
    fn forget(&self) -> Result<(), String>;
}

/// The operating system's keychain.
struct Keychain;

impl Keychain {
    fn entry() -> Result<keyring::Entry, String> {
        keyring::Entry::new(crate::keychain::SERVICE, KEY_ACCOUNT).map_err(|e| format!("the system keychain is not available: {e}"))
    }
}

impl Store for Keychain {
    fn get(&self) -> Result<Option<String>, String> {
        match Self::entry()?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(format!("the system keychain could not be read: {e}")),
        }
    }
    fn set(&self, value: &str) -> Result<(), String> {
        Self::entry()?.set_password(value).map_err(|e| format!("the signing key could not be kept in the system keychain: {e}"))
    }
    fn forget(&self) -> Result<(), String> {
        match Self::entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("the signing key could not be removed from the system keychain: {e}")),
        }
    }
}

/// A store in memory, for tests: each application state its own.
#[derive(Default)]
struct Memory(Mutex<Option<String>>);

impl Store for Memory {
    fn get(&self) -> Result<Option<String>, String> {
        Ok(self.0.lock().map_err(|_| "poisoned".to_string())?.clone())
    }
    fn set(&self, value: &str) -> Result<(), String> {
        *self.0.lock().map_err(|_| "poisoned".to_string())? = Some(value.to_string());
        Ok(())
    }
    fn forget(&self) -> Result<(), String> {
        *self.0.lock().map_err(|_| "poisoned".to_string())? = None;
        Ok(())
    }
}

/// Where the application keeps its sealed signing key, and the lock that
/// makes one key at a time.
pub struct SigningKeys {
    store: Box<dyn Store>,
    making: Mutex<()>,
}

impl SigningKeys {
    /// The operating system's keychain: what the application uses.
    pub fn keychain() -> Self {
        Self { store: Box::new(Keychain), making: Mutex::new(()) }
    }

    /// A store of its own in memory, for a test's application state.
    pub fn in_memory() -> Self {
        Self { store: Box::new(Memory::default()), making: Mutex::new(()) }
    }
}

/// Lower-case hex.
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != N * 2 || !text.is_ascii() {
        return None;
    }
    let mut out = [0u8; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// The fingerprint a verifier pins: the SHA-256 of the public key's 32
/// bytes, in lower-case hex.
pub fn fingerprint(public: &VerifyingKey) -> String {
    ledger::sha256_hex(public.as_bytes())
}

/// The text a checkpoint's signature is made over.
fn message(chain: &str, head_seq: i64, head_hash: &str, at_ms: i64, reason: &str, fingerprint: &str) -> String {
    let fields = json!({ "chain": chain, "headSeq": head_seq, "headHash": head_hash, "atMs": at_ms, "reason": reason, "fingerprint": fingerprint });
    format!("{DOMAIN}\n{}", ledger::canonical(&fields))
}

/// The key as the keychain keeps it: the public half in the clear, the
/// private half sealed with the vault key.
fn seal(vault_key: &VaultKey, key: &SigningKey) -> Result<String, String> {
    let secret = Zeroizing::new(hex(&key.to_bytes()));
    let sealed = vault::seal(vault_key, &secret).map_err(|e| format!("the signing key could not be sealed: {e}"))?;
    let b64 = base64::engine::general_purpose::STANDARD;
    Ok(json!({ "v": 1, "publicKey": hex(key.verifying_key().as_bytes()), "nonce": b64.encode(&sealed.nonce), "ciphertext": b64.encode(&sealed.ciphertext) }).to_string())
}

/// The key a kept value holds, when the vault key opens it and its two
/// halves agree.
fn unseal(vault_key: &VaultKey, kept: &str) -> Option<SigningKey> {
    let v: Value = serde_json::from_str(kept).ok()?;
    let b64 = base64::engine::general_purpose::STANDARD;
    let sealed = SealedSecret { nonce: b64.decode(v["nonce"].as_str()?).ok()?, ciphertext: b64.decode(v["ciphertext"].as_str()?).ok()? };
    let secret = Zeroizing::new(vault::open(vault_key, &sealed).ok()?);
    let key = SigningKey::from_bytes(&unhex::<32>(&secret)?);
    (hex(key.verifying_key().as_bytes()) == v["publicKey"].as_str()?).then_some(key)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// The newest record of `kind` on the application's chain: its number,
/// time and body.
fn newest(conn: &Connection, kind: &str) -> rusqlite::Result<Option<(i64, i64, Value)>> {
    conn.query_row(
        "SELECT l.seq, l.at_ms, b.body FROM ledger l LEFT JOIN ledger_body b ON b.chain = l.chain AND b.seq = l.seq
         WHERE l.chain = ?1 AND l.kind = ?2 ORDER BY l.seq DESC LIMIT 1",
        params![APP_CHAIN, kind],
        |r| {
            let body: Option<String> = r.get(2)?;
            Ok((r.get(0)?, r.get(1)?, body.and_then(|b| serde_json::from_str(&b).ok()).unwrap_or(Value::Null)))
        },
    )
    .optional()
}

/// The fingerprint of the key the application signs with now, as its
/// record on the application's chain names it.
pub fn current_fingerprint(conn: &Connection) -> rusqlite::Result<Option<String>> {
    Ok(newest(conn, KEY_KIND)?.and_then(|(_, _, b)| b["fingerprint"].as_str().map(str::to_string)))
}

/// Why nothing could be signed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unsigned {
    /// The vault is locked.
    Locked,
    /// The key could not be read, made or kept.
    Failed(String),
}

impl Unsigned {
    fn because(&self) -> String {
        match self {
            Unsigned::Locked => "the vault is locked".into(),
            Unsigned::Failed(e) => e.clone(),
        }
    }
}

/// The key to sign with: the one kept, opened with the vault key, or a new
/// one when none is kept or the one kept no longer opens. A new key is kept
/// in the store first and then written to the application's chain, with
/// the key it replaces and since when that one was unavailable.
fn signing_key(state: &AppState) -> Result<SigningKey, Unsigned> {
    let keys = &state.ledger_keys;
    let _one_at_a_time = keys.making.lock().map_err(|_| Unsigned::Failed("the signing key's lock was poisoned".into()))?;
    // The vault before the database, wherever both are held.
    let guard = state.vault_key.lock().map_err(|_| Unsigned::Failed("the vault could not be read".into()))?;
    let vault_key = guard.as_ref().ok_or(Unsigned::Locked)?;
    let kept = keys.store.get().map_err(Unsigned::Failed)?;
    if let Some(key) = kept.as_deref().and_then(|k| unseal(vault_key, k)) {
        return Ok(key);
    }
    let mut secret = Zeroizing::new([0u8; 32]);
    getrandom::getrandom(&mut secret[..]).map_err(|e| Unsigned::Failed(format!("no randomness for a signing key: {e}")))?;
    let key = SigningKey::from_bytes(&secret);
    keys.store.set(&seal(vault_key, &key).map_err(Unsigned::Failed)?).map_err(Unsigned::Failed)?;
    let conn = state.db.lock().map_err(|_| Unsigned::Failed("the database could not be opened for writing".into()))?;
    let written = record_key(&conn, &key, kept.is_some());
    if let Err(e) = written {
        // A key nothing records is not kept: the next attempt makes another.
        let _ = keys.store.forget();
        return Err(Unsigned::Failed(format!("the new signing key could not be recorded: {e}")));
    }
    Ok(key)
}

/// Writes a new key's record, naming the key it replaces if there was one.
fn record_key(conn: &Connection, key: &SigningKey, something_was_kept: bool) -> rusqlite::Result<ledger::Appended> {
    let now = now_ms();
    let public = key.verifying_key();
    let mut body = json!({ "publicKey": hex(public.as_bytes()), "fingerprint": fingerprint(&public), "replaces": Value::Null });
    if let Some((seq, made_ms, before)) = newest(conn, KEY_KIND)? {
        let destroyed = newest(conn, KEY_DESTROYED_KIND)?.filter(|(s, _, _)| *s > seq);
        let (since, cause) = match destroyed {
            Some((_, at, _)) => (at, "the vault it was sealed with was discarded"),
            None if something_was_kept => (now, "the key kept in the system keychain no longer opens with this vault"),
            None => (now, "no key was found in the system keychain"),
        };
        let old = before["fingerprint"].as_str().unwrap_or_default().to_string();
        body["replaces"] = json!({ "fingerprint": old, "madeMs": made_ms, "unavailableSinceMs": since, "cause": cause });
        body["note"] = json!(format!("signing key replaced; previous key unavailable since {}", super::audit_time(since)));
    }
    let record = Record { at_ms: now, kind: KEY_KIND.into(), project_id: None, actor: ledger::CORELENS.into(), body };
    ledger::append(conn, APP_CHAIN, &record)
}

/// What [`checkpoint`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// A checkpoint was signed of the chain's head.
    Signed { head_seq: i64, fingerprint: String },
    /// The chain's head is already signed.
    Covered,
    /// The chain has no records.
    Empty,
    /// Nothing could be signed; the chain says it is owed, in the record
    /// numbered here (appended now, or already its last).
    Owed { seq: i64, because: String },
}

/// Signs a checkpoint of `chain`'s head, or, when nothing can be signed,
/// appends a `checkpoint_owed` record unless the chain's last record is one
/// already. Takes the vault and then the database, neither held by the
/// caller.
pub fn checkpoint(state: &AppState, chain: &str, reason: &str) -> Result<Outcome, String> {
    let key = signing_key(state);
    let conn = state.db.lock().map_err(|_| "the database could not be opened for writing".to_string())?;
    checkpoint_with(&conn, chain, reason, key.as_ref().map_err(Clone::clone), now_ms())
}

fn checkpoint_with(conn: &Connection, chain: &str, reason: &str, key: Result<&SigningKey, Unsigned>, at_ms: i64) -> Result<Outcome, String> {
    let fail = |e: rusqlite::Error| format!("the checkpoint of {chain} could not be written: {e}");
    let head: Option<(i64, String, String)> = conn
        .query_row("SELECT seq, hash, kind FROM ledger WHERE chain = ?1 ORDER BY seq DESC LIMIT 1", params![chain], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()
        .map_err(fail)?;
    let Some((head_seq, head_hash, head_kind)) = head else { return Ok(Outcome::Empty) };
    let last: Option<(i64, String, String)> = conn
        .query_row("SELECT head_seq, head_hash, fingerprint FROM ledger_checkpoint WHERE chain = ?1 ORDER BY id DESC LIMIT 1", params![chain], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()
        .map_err(fail)?;
    let covered = |fp: Option<&str>| last.as_ref().is_some_and(|(s, h, f)| *s == head_seq && *h == head_hash && fp.is_none_or(|fp| fp == f));
    let key = match key {
        Ok(k) => k,
        Err(why) => {
            if covered(None) {
                return Ok(Outcome::Covered);
            }
            let because = why.because();
            if head_kind == OWED_KIND {
                return Ok(Outcome::Owed { seq: head_seq, because });
            }
            let project_id: Option<String> = chain.strip_prefix("project:").map(str::to_string);
            let record = Record {
                at_ms,
                kind: OWED_KIND.into(),
                project_id,
                actor: ledger::CORELENS.into(),
                body: json!({ "reason": reason, "because": because, "headSeq": head_seq, "headHash": head_hash }),
            };
            let appended = ledger::append(conn, chain, &record).map_err(fail)?;
            return Ok(Outcome::Owed { seq: appended.seq, because });
        }
    };
    let public = key.verifying_key();
    let fp = fingerprint(&public);
    if covered(Some(&fp)) {
        return Ok(Outcome::Covered);
    }
    let signature = key.sign(message(chain, head_seq, &head_hash, at_ms, reason, &fp).as_bytes());
    conn.execute(
        "INSERT INTO ledger_checkpoint (chain, head_seq, head_hash, at_ms, reason, public_key, fingerprint, signature) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![chain, head_seq, head_hash, at_ms, reason, hex(public.as_bytes()), fp, hex(&signature.to_bytes())],
    )
    .map_err(fail)?;
    Ok(Outcome::Signed { head_seq, fingerprint: fp })
}

/// [`checkpoint`], where a failure stops nothing: it is written to the
/// application's log.
pub fn checkpoint_logged(state: &AppState, chain: &str, reason: &str) {
    if let Err(e) = checkpoint(state, chain, reason) {
        crate::applog::warn("ledger", &e);
    }
}

/// A checkpoint of every chain the ledger holds. Each failure is logged.
pub fn checkpoint_all(state: &AppState, reason: &str) {
    let chains: Vec<String> = match state.db.lock() {
        Ok(conn) => match conn.prepare("SELECT DISTINCT chain FROM ledger ORDER BY chain").and_then(|mut q| q.query_map([], |r| r.get(0))?.collect()) {
            Ok(c) => c,
            Err(e) => {
                crate::applog::warn("ledger", &format!("the chains to sign could not be listed: {e}"));
                return;
            }
        },
        Err(_) => return,
    };
    for chain in chains {
        checkpoint_logged(state, &chain, reason);
    }
}

/// After a record numbered `seq` is appended: every 500th is followed by a
/// checkpoint of its chain.
pub fn after_append(state: &AppState, chain: &str, seq: i64) {
    if seq % EVERY == 0 {
        checkpoint_logged(state, chain, "every 500 records");
    }
}

/// The vault was opened: the key is made if there is none, and every chain
/// is signed, what was owed while it was locked included.
pub fn vault_opened(state: &AppState) {
    if let Err(e) = signing_key(state) {
        crate::applog::warn("ledger", &format!("no signing key: {}", e.because()));
    }
    checkpoint_all(state, "unlock");
}

/// The vault is being discarded: the signing key sealed with it is
/// destroyed, and the application's chain says so. The caller holds the
/// database.
pub fn vault_discarded(keys: &SigningKeys, conn: &Connection) -> Result<(), String> {
    keys.store.forget()?;
    let Some(fp) = current_fingerprint(conn).map_err(|e| e.to_string())? else { return Ok(()) };
    let record = Record {
        at_ms: now_ms(),
        kind: KEY_DESTROYED_KIND.into(),
        project_id: None,
        actor: ledger::ENGINEER.into(),
        body: json!({ "fingerprint": fp, "cause": "the vault was discarded", "osAccount": ledger::os_account() }),
    };
    ledger::append(conn, APP_CHAIN, &record).map(|_| ()).map_err(|e| format!("the signing key's destruction could not be recorded: {e}"))
}

/// A checkpoint as [`verify`] reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Signed {
    pub head_seq: i64,
    pub at_ms: i64,
    pub reason: String,
    pub fingerprint: String,
}

/// A key change the application's chain declares.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyChange {
    /// The application chain's record of the new key.
    pub seq: i64,
    pub at_ms: i64,
    pub from: String,
    pub to: String,
    pub unavailable_since_ms: i64,
    pub cause: String,
}

/// What the checkpoints show is wrong.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Problem {
    /// A checkpoint's signature does not verify with the public key it
    /// names, or that key is not the one its fingerprint is of.
    BadSignature { head_seq: i64, at_ms: i64 },
    /// The record a checkpoint signed is not the one the chain holds at
    /// that number: the chain was rewritten from there or before.
    Rewritten { seq: i64, at_ms: i64 },
    /// A checkpoint signed a longer chain than the one there is: records
    /// were cut off the end.
    Truncated { signed_head_seq: i64, chain_ends_at: i64, at_ms: i64 },
    /// A checkpoint signed by a key whose fingerprint is not pinned.
    /// `declared` when the application's chain names it as a key that
    /// replaced another; that names it, it does not vouch for it.
    UnpinnedKey { fingerprint: String, declared: bool },
    /// The chain has records and no checkpoint signed by a pinned key.
    NoSignedCheckpoint,
    /// No fingerprint was pinned, so no signature can be trusted.
    KeyNotPinned,
}

/// What [`verify`] found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignedVerification {
    /// The chain read on its own.
    pub chain: ledger::Verification,
    /// The first problem the checkpoints show, the gravest first.
    pub problem: Option<Problem>,
    /// The newest checkpoint signed by a pinned key that verifies.
    pub last_signed: Option<Signed>,
    /// How many checkpoints there are, and how many of them verify with a
    /// pinned key.
    pub checkpoints: usize,
    pub pinned_checkpoints: usize,
    /// Records after the last checkpoint by a pinned key, not yet signed.
    pub unsigned_after: i64,
    /// `checkpoint_owed` records after the last checkpoint by a pinned key.
    pub owed: Vec<i64>,
    /// Every key change the application's chain declares.
    pub key_changes: Vec<KeyChange>,
}

impl SignedVerification {
    pub fn ok(&self) -> bool {
        self.chain.ok() && self.problem.is_none()
    }
}

/// Every key change the application's chain declares.
pub fn key_changes(conn: &Connection) -> rusqlite::Result<Vec<KeyChange>> {
    let mut q = conn.prepare(
        "SELECT l.seq, l.at_ms, b.body FROM ledger l JOIN ledger_body b ON b.chain = l.chain AND b.seq = l.seq
         WHERE l.chain = ?1 AND l.kind = ?2 ORDER BY l.seq",
    )?;
    let rows = q.query_map(params![APP_CHAIN, KEY_KIND], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (seq, at_ms, body) = row?;
        let body: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
        let replaces = &body["replaces"];
        if replaces.is_object() {
            out.push(KeyChange {
                seq,
                at_ms,
                from: replaces["fingerprint"].as_str().unwrap_or_default().into(),
                to: body["fingerprint"].as_str().unwrap_or_default().into(),
                unavailable_since_ms: replaces["unavailableSinceMs"].as_i64().unwrap_or_default(),
                cause: replaces["cause"].as_str().unwrap_or_default().into(),
            });
        }
    }
    Ok(out)
}

/// Verifies a chain and its checkpoints against the pinned fingerprints.
/// Every checkpoint is checked: its signature, that the chain still holds
/// the record it signed at that number, and that the chain is at least as
/// long as it says. A checkpoint by a key that is not pinned is a problem,
/// declared or not. With nothing pinned, the answer is never that it holds.
pub fn verify(conn: &Connection, chain: &str, pinned: &[String]) -> rusqlite::Result<SignedVerification> {
    let checked = ledger::verify(conn, chain)?;
    let chain_end: i64 = conn.query_row("SELECT coalesce(max(seq), 0) FROM ledger WHERE chain = ?1", params![chain], |r| r.get(0))?;
    let changes = key_changes(conn)?;
    let mut q = conn.prepare("SELECT head_seq, head_hash, at_ms, reason, public_key, fingerprint, signature FROM ledger_checkpoint WHERE chain = ?1 ORDER BY id")?;
    let rows: Vec<(i64, String, i64, String, String, String, String)> =
        q.query_map(params![chain], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?.collect::<rusqlite::Result<_>>()?;
    // (rank, problem): the lower the rank, the graver.
    let mut found: Option<(u8, Problem)> = None;
    let mut note = |rank: u8, p: Problem| {
        if found.as_ref().is_none_or(|(r, _)| rank < *r) {
            found = Some((rank, p));
        }
    };
    let mut last_signed: Option<Signed> = None;
    let mut pinned_checkpoints = 0;
    for (head_seq, head_hash, at_ms, reason, public_key, fp, signature) in &rows {
        let verifies = (|| {
            let public = VerifyingKey::from_bytes(&unhex::<32>(public_key)?).ok()?;
            let sig = Signature::from_bytes(&unhex::<64>(signature)?);
            (fingerprint(&public) == *fp && public.verify_strict(message(chain, *head_seq, head_hash, *at_ms, reason, fp).as_bytes(), &sig).is_ok()).then_some(())
        })()
        .is_some();
        if !verifies {
            note(0, Problem::BadSignature { head_seq: *head_seq, at_ms: *at_ms });
            continue;
        }
        if *head_seq > chain_end {
            note(2, Problem::Truncated { signed_head_seq: *head_seq, chain_ends_at: chain_end, at_ms: *at_ms });
        } else {
            let held: Option<String> = conn.query_row("SELECT hash FROM ledger WHERE chain = ?1 AND seq = ?2", params![chain, head_seq], |r| r.get(0)).optional()?;
            if held.as_deref() != Some(head_hash.as_str()) {
                note(1, Problem::Rewritten { seq: *head_seq, at_ms: *at_ms });
            }
        }
        if pinned.contains(fp) {
            pinned_checkpoints += 1;
            if last_signed.as_ref().is_none_or(|l| *head_seq >= l.head_seq) {
                last_signed = Some(Signed { head_seq: *head_seq, at_ms: *at_ms, reason: reason.clone(), fingerprint: fp.clone() });
            }
        } else if !pinned.is_empty() {
            note(3, Problem::UnpinnedKey { fingerprint: fp.clone(), declared: changes.iter().any(|c| c.to == *fp) });
        }
    }
    if pinned.is_empty() {
        note(5, Problem::KeyNotPinned);
    } else if chain_end > 0 && last_signed.is_none() {
        note(4, Problem::NoSignedCheckpoint);
    }
    let signed_to = last_signed.as_ref().map(|l| l.head_seq).unwrap_or(0);
    let mut q = conn.prepare("SELECT seq FROM ledger WHERE chain = ?1 AND kind = ?2 AND seq > ?3 ORDER BY seq")?;
    let owed = q.query_map(params![chain, OWED_KIND, signed_to], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(SignedVerification {
        chain: checked,
        problem: found.map(|(_, p)| p),
        last_signed,
        checkpoints: rows.len(),
        pinned_checkpoints,
        unsigned_after: (chain_end - signed_to).max(0),
        owed,
        key_changes: changes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(n: i64) -> Record {
        Record { at_ms: 1_000 + n, kind: "note".into(), project_id: Some("p1".into()), actor: "test".into(), body: json!({ "n": n }) }
    }

    fn fill(c: &Connection, chain: &str, n: i64) {
        for i in 0..n {
            ledger::append(c, chain, &rec(i)).unwrap();
        }
    }

    /// An application state whose vault is open, with its own key store.
    fn state() -> AppState {
        super::super::roundtrip::app_state()
    }

    fn chain() -> String {
        ledger::project_chain("p1")
    }

    fn pin(state: &AppState) -> Vec<String> {
        vec![current_fingerprint(&state.db.lock().unwrap()).unwrap().expect("a key was made")]
    }

    fn verified(state: &AppState, pinned: &[String]) -> SignedVerification {
        verify(&state.db.lock().unwrap(), &chain(), pinned).unwrap()
    }

    fn records_of(state: &AppState, chain: &str) -> Vec<(i64, String, String, Value)> {
        ledger::records(&state.db.lock().unwrap(), chain).unwrap()
    }

    fn key(seed: u8) -> SigningKey {
        SigningKey::from_bytes(&[seed; 32])
    }

    #[test]
    fn a_signed_chain_verifies_against_its_pinned_fingerprint() {
        let state = state();
        fill(&state.db.lock().unwrap(), &chain(), 5);
        let Outcome::Signed { head_seq, fingerprint } = checkpoint(&state, &chain(), "test").unwrap() else { panic!("signed") };
        assert_eq!(head_seq, 5);
        assert_eq!(vec![fingerprint], pin(&state));
        let v = verified(&state, &pin(&state));
        assert!(v.ok(), "{v:?}");
        assert_eq!(v.last_signed.as_ref().map(|l| l.head_seq), Some(5));
        assert_eq!((v.checkpoints, v.pinned_checkpoints, v.unsigned_after), (1, 1, 0));
        assert_eq!(checkpoint(&state, &chain(), "again").unwrap(), Outcome::Covered, "an unchanged head is not signed twice");
        fill(&state.db.lock().unwrap(), &chain(), 2);
        assert_eq!(verified(&state, &pin(&state)).unsigned_after, 2, "records since are reported as not yet signed, which is no break");
        assert!(verified(&state, &pin(&state)).ok());
    }

    #[test]
    fn without_a_pinned_fingerprint_a_chain_never_holds() {
        let state = state();
        fill(&state.db.lock().unwrap(), &chain(), 3);
        checkpoint(&state, &chain(), "test").unwrap();
        let v = verified(&state, &[]);
        assert!(v.chain.ok());
        assert_eq!(v.problem, Some(Problem::KeyNotPinned));
        assert!(!v.ok());
    }

    #[test]
    fn truncating_the_tail_after_a_checkpoint_is_reported() {
        let state = state();
        fill(&state.db.lock().unwrap(), &chain(), 10);
        checkpoint(&state, &chain(), "test").unwrap();
        {
            let c = state.db.lock().unwrap();
            assert_eq!(ledger::remove(&c, &chain(), 8, 10, 2_000).unwrap(), 3);
            assert!(ledger::verify(&c, &chain()).unwrap().ok(), "the chain alone still verifies");
        }
        let v = verified(&state, &pin(&state));
        assert!(matches!(v.problem, Some(Problem::Truncated { signed_head_seq: 10, chain_ends_at: 7, .. })), "{v:?}");
        assert!(!v.ok());
        // Records appended after the cut do not hide it: the record the
        // checkpoint signed at 10 is not the one there now.
        fill(&state.db.lock().unwrap(), &chain(), 3);
        let v = verified(&state, &pin(&state));
        assert!(matches!(v.problem, Some(Problem::Rewritten { seq: 10, .. })), "{v:?}");
    }

    #[test]
    fn a_chain_rewritten_and_signed_again_with_another_key_fails_against_the_pinned_fingerprint() {
        let state = state();
        fill(&state.db.lock().unwrap(), &chain(), 6);
        checkpoint(&state, &chain(), "test").unwrap();
        let pinned = pin(&state);
        let c = state.db.lock().unwrap();
        // Someone holding the file: the triggers dropped, a record changed
        // and every hash after it made again, the old checkpoint removed,
        // and a new one signed with a key of their own.
        c.execute_batch("DROP TRIGGER ledger_no_update; DROP TRIGGER ledger_body_erase_needs_permit; DROP TRIGGER ledger_checkpoint_no_delete; DELETE FROM ledger_checkpoint;").unwrap();
        let all: Vec<(i64, i64, String, Option<String>, String, String)> = {
            let mut q = c.prepare("SELECT seq, at_ms, kind, project_id, actor, body_hash FROM ledger WHERE chain = ?1 ORDER BY seq").unwrap();
            q.query_map(params![chain()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap()
        };
        let forged = ledger::canonical(&json!({ "n": "forged" }));
        c.execute("UPDATE ledger_body SET body = ?2 WHERE chain = ?1 AND seq = 3", params![chain(), forged]).unwrap();
        let mut prev = ledger::GENESIS.to_string();
        for (seq, at_ms, kind, project_id, actor, body_hash) in all {
            let body_hash = if seq == 3 { ledger::sha256_hex(forged.as_bytes()) } else { body_hash };
            let fields = json!({ "chain": chain(), "seq": seq, "atMs": at_ms, "kind": kind, "projectId": project_id, "actor": actor, "bodyHash": body_hash, "prevHash": prev });
            let hash = ledger::sha256_hex(ledger::canonical(&fields).as_bytes());
            c.execute("UPDATE ledger SET body_hash = ?3, prev_hash = ?4, hash = ?5 WHERE chain = ?1 AND seq = ?2", params![chain(), seq, body_hash, prev, hash]).unwrap();
            prev = hash;
        }
        assert!(ledger::verify(&c, &chain()).unwrap().ok(), "the rewritten chain agrees with itself");
        let other = key(7);
        assert_eq!(checkpoint_with(&c, &chain(), "forged", Ok(&other), 3_000).unwrap(), Outcome::Signed { head_seq: 6, fingerprint: fingerprint(&other.verifying_key()) });
        let v = verify(&c, &chain(), &pinned).unwrap();
        assert_eq!(v.problem, Some(Problem::UnpinnedKey { fingerprint: fingerprint(&other.verifying_key()), declared: false }), "{v:?}");
        assert!(v.last_signed.is_none() && !v.ok());
        // Pinning the forger's key instead is what makes it pass: the pin
        // is the trust.
        assert!(verify(&c, &chain(), &[fingerprint(&other.verifying_key())]).unwrap().ok());
    }

    #[test]
    fn a_rewritten_record_under_a_kept_checkpoint_is_named() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        fill(&c, "app", 4);
        let k = key(1);
        checkpoint_with(&c, "app", "test", Ok(&k), 2_000).unwrap();
        let pinned = [fingerprint(&k.verifying_key())];
        assert!(verify(&c, "app", &pinned).unwrap().ok());
        c.execute_batch("DROP TRIGGER ledger_no_update; UPDATE ledger SET hash = upper(hash) WHERE chain = 'app' AND seq = 4;").unwrap();
        let v = verify(&c, "app", &pinned).unwrap();
        assert!(matches!(v.problem, Some(Problem::Rewritten { seq: 4, .. })), "{v:?}");
    }

    #[test]
    fn a_checkpoint_altered_in_any_field_does_not_verify() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        fill(&c, "app", 4);
        let k = key(2);
        checkpoint_with(&c, "app", "test", Ok(&k), 2_000).unwrap();
        let pinned = [fingerprint(&k.verifying_key())];
        c.execute_batch("DROP TRIGGER ledger_checkpoint_no_update;").unwrap();
        for edit in ["head_seq = 3", "head_hash = upper(head_hash)", "at_ms = at_ms + 1", "reason = 'other'"] {
            c.execute_batch("SAVEPOINT e").unwrap();
            c.execute(&format!("UPDATE ledger_checkpoint SET {edit}"), []).unwrap();
            let v = verify(&c, "app", &pinned).unwrap();
            assert!(matches!(v.problem, Some(Problem::BadSignature { .. })), "{edit}: {v:?}");
            c.execute_batch("ROLLBACK TO e; RELEASE e").unwrap();
        }
        assert!(verify(&c, "app", &pinned).unwrap().ok(), "as signed");
        // A checkpoint carrying another key's public half under the pinned
        // fingerprint is refused for the mismatch.
        let other = key(3);
        c.execute("UPDATE ledger_checkpoint SET public_key = ?1", params![hex(other.verifying_key().as_bytes())]).unwrap();
        assert!(matches!(verify(&c, "app", &pinned).unwrap().problem, Some(Problem::BadSignature { .. })));
    }

    #[test]
    fn a_checkpoint_is_neither_changed_nor_removed() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        fill(&c, "app", 1);
        checkpoint_with(&c, "app", "test", Ok(&key(4)), 2_000).unwrap();
        assert!(c.execute("UPDATE ledger_checkpoint SET reason = 'x'", []).unwrap_err().to_string().contains("cannot be changed"));
        assert!(c.execute("DELETE FROM ledger_checkpoint", []).unwrap_err().to_string().contains("cannot be removed"));
    }

    #[test]
    fn a_vault_locked_at_close_leaves_an_owed_checkpoint_signed_at_the_next_unlock() {
        let state = state();
        fill(&state.db.lock().unwrap(), &chain(), 3);
        checkpoint(&state, &chain(), "decision").unwrap();
        fill(&state.db.lock().unwrap(), &chain(), 2);
        let pinned = pin(&state);
        let vault = state.vault_key.lock().unwrap().take().expect("the vault was open");
        // Closing with the vault locked: the chain says what it is owed,
        // once, however often a checkpoint comes due.
        checkpoint_all(&state, "close");
        assert_eq!(checkpoint(&state, &chain(), "start").unwrap(), Outcome::Owed { seq: 6, because: "the vault is locked".into() });
        let recs = records_of(&state, &chain());
        assert_eq!(recs.iter().filter(|r| r.1 == OWED_KIND).count(), 1);
        let owed = &recs.last().unwrap().3;
        assert_eq!((owed["reason"].as_str(), owed["headSeq"].as_i64(), owed["because"].as_str()), (Some("close"), Some(5), Some("the vault is locked")));
        let v = verified(&state, &pinned);
        assert!(v.ok(), "owed is not broken: {v:?}");
        assert_eq!((v.owed.clone(), v.unsigned_after), (vec![6], 3));
        // The next unlock signs it.
        *state.vault_key.lock().unwrap() = Some(vault);
        vault_opened(&state);
        let v = verified(&state, &pinned);
        assert!(v.ok(), "{v:?}");
        assert_eq!((v.owed.clone(), v.unsigned_after, v.last_signed.as_ref().map(|l| l.reason.as_str())), (vec![], 0, Some("unlock")));
        assert_eq!(pin(&state), pinned, "the same key, opened again");
    }

    #[test]
    fn a_chain_with_nothing_signed_while_locked_is_owed_and_unsigned() {
        let state = super::super::roundtrip::app_state_as("SW1", false);
        fill(&state.db.lock().unwrap(), &chain(), 2);
        assert!(matches!(checkpoint(&state, &chain(), "decision").unwrap(), Outcome::Owed { seq: 3, .. }));
        assert_eq!(current_fingerprint(&state.db.lock().unwrap()).unwrap(), None, "no key is made while the vault is locked");
        assert_eq!(checkpoint(&state, "project:none", "start").unwrap(), Outcome::Empty);
    }

    #[test]
    fn a_discarded_vault_leaves_a_declared_key_change() {
        let state = state();
        fill(&state.db.lock().unwrap(), &chain(), 3);
        checkpoint(&state, &chain(), "decision").unwrap();
        let first = pin(&state);
        crate::vault_commands::discard(&state).unwrap();
        let destroyed = records_of(&state, APP_CHAIN).into_iter().find(|r| r.1 == KEY_DESTROYED_KIND).expect("the destruction is recorded").3;
        assert_eq!(destroyed["fingerprint"].as_str(), Some(first[0].as_str()));
        fill(&state.db.lock().unwrap(), &chain(), 2);
        crate::vault_commands::create(&state, "fixture vault passphrase two").unwrap();
        let second = pin(&state);
        assert_ne!(first, second, "a new key");
        let changes = key_changes(&state.db.lock().unwrap()).unwrap();
        assert_eq!(changes.len(), 1, "{changes:?}");
        assert_eq!((changes[0].from.as_str(), changes[0].to.as_str(), changes[0].cause.as_str()), (first[0].as_str(), second[0].as_str(), "the vault it was sealed with was discarded"));
        let made = records_of(&state, APP_CHAIN).into_iter().rev().find(|r| r.1 == KEY_KIND).unwrap().3;
        assert!(made["note"].as_str().is_some_and(|n| n.starts_with("signing key replaced; previous key unavailable since ")), "{made}");
        assert!(changes[0].unavailable_since_ms <= changes[0].at_ms);
        // Against the first key alone, the new key's checkpoints are
        // reported, named as a declared change.
        let v = verified(&state, &first);
        assert_eq!(v.problem, Some(Problem::UnpinnedKey { fingerprint: second[0].clone(), declared: true }), "{v:?}");
        // Both pinned, the chain holds, and the change is listed.
        let both = [first[0].clone(), second[0].clone()];
        let v = verified(&state, &both);
        assert!(v.ok(), "{v:?}");
        assert_eq!(v.key_changes, changes);
        assert_eq!((v.pinned_checkpoints, v.last_signed.as_ref().map(|l| l.head_seq)), (2, Some(5)));
    }

    #[test]
    fn a_kept_key_that_no_longer_opens_is_replaced_and_declared() {
        let state = state();
        fill(&state.db.lock().unwrap(), &chain(), 1);
        checkpoint(&state, &chain(), "test").unwrap();
        let first = pin(&state);
        // Another vault's key in the slot: what is kept does not open.
        *state.vault_key.lock().unwrap() = Some(vault::create("fixture other passphrase").unwrap().1);
        fill(&state.db.lock().unwrap(), &chain(), 1);
        checkpoint(&state, &chain(), "test").unwrap();
        let changes = key_changes(&state.db.lock().unwrap()).unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].from, first[0]);
        assert_eq!(changes[0].cause, "the key kept in the system keychain no longer opens with this vault");
    }

    #[test]
    fn the_sealed_key_holds_no_private_half_in_the_clear() {
        let (_, vault_key) = vault::create("fixture vault passphrase").unwrap();
        let k = key(9);
        let kept = seal(&vault_key, &k).unwrap();
        assert!(!kept.contains(&hex(&k.to_bytes())));
        assert_eq!(unseal(&vault_key, &kept).map(|u| u.to_bytes()), Some(k.to_bytes()));
        let (_, other) = vault::create("fixture vault passphrase").unwrap();
        assert!(unseal(&other, &kept).is_none());
    }

    #[test]
    fn every_five_hundredth_record_is_signed() {
        let state = state();
        let secrets = super::super::redact::Secrets::default();
        for i in 0..EVERY {
            ledger::note(&state, &secrets, Some("p1"), "note", "test", json!({ "n": i })).unwrap();
        }
        let v = verified(&state, &pin(&state));
        assert_eq!((v.checkpoints, v.last_signed.map(|l| (l.head_seq, l.reason))), (1, Some((EVERY, "every 500 records".to_string()))));
    }
}
