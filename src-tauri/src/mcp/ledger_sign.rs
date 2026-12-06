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
//! key and kept, sealed, in the operating system's keychain. The sealed key
//! alone cannot sign: it opens only with the vault key. Where the vault key
//! is kept in the same keychain as well (the vault opened from the
//! keychain), whoever can read that account's keychain holds both and can
//! sign; only with the vault key left out of the keychain does signing need
//! the passphrase. Neither the vault's export nor its import carries the
//! signing key. Discarding the vault destroys it, which is written to the
//! application's chain; the next key made writes a record saying which key
//! it replaces and since when that one was unavailable. [`verify`] reports a
//! checkpoint by either key of such a change as a declared one when a
//! pinned key signed the application's chain past that record: a verifier
//! pinning the new key sees the old key's checkpoints as declared. Pinning
//! only the old key, the new key's are not, since nothing the old key signed
//! names it and a record anyone holding the file could append declares
//! nothing. A declared change does not make a key trusted: a verifier pins
//! its fingerprint as well, or sees its checkpoints reported.
//!
//! **When.** A checkpoint of every chain at start, at unlock and at close;
//! of a project's chain at every decision on a change, at every change's
//! final state, at a device's after a rollback or a read-back, and before
//! its record is exported; and of any chain once in every block of 500
//! records, after the record that ends the block or, where that one was
//! appended directly, after the next one noted; of a chain as soon as it is
//! pruned, so its anchor is signed ([`prune`]), and of a deleted project's
//! chain and the application's, which holds its tombstone. While the vault is locked
//! nothing can be signed: a
//! `checkpoint_owed` record is appended to the chain instead, once until the
//! chain is signed, and the next unlock signs every chain.
//!
//! **What this does not show.** A checkpoint table emptied together with
//! the chain's tail, or the whole database put back to an earlier state,
//! leaves a ledger that agrees with itself. A copy kept somewhere else (an
//! export, a forwarded record) is what shows that.

// Some of what verifying reports is not shown in the window yet.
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

/// What an export's signature covers comes after this line, so it can
/// never be taken for a checkpoint's.
const EXPORT_DOMAIN: &str = "corelens-ledger-export-v1";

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
        keyring::Entry::new(crate::keychain::SERVICE, KEY_ACCOUNT)
            .map_err(|e| format!("the system keychain is not available: {e}"))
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
        Self::entry()?
            .set_password(value)
            .map_err(|e| format!("the signing key could not be kept in the system keychain: {e}"))
    }
    fn forget(&self) -> Result<(), String> {
        match Self::entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!(
                "the signing key could not be removed from the system keychain: {e}"
            )),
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
        Self {
            store: Box::new(Keychain),
            making: Mutex::new(()),
        }
    }

    /// A store of its own in memory, for a test's application state.
    pub fn in_memory() -> Self {
        Self {
            store: Box::new(Memory::default()),
            making: Mutex::new(()),
        }
    }
}

/// Lower-case hex.
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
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
fn message(
    chain: &str,
    head_seq: i64,
    head_hash: &str,
    at_ms: i64,
    reason: &str,
    fingerprint: &str,
) -> String {
    let fields = json!({ "chain": chain, "headSeq": head_seq, "headHash": head_hash, "atMs": at_ms, "reason": reason, "fingerprint": fingerprint });
    format!("{DOMAIN}\n{}", ledger::canonical(&fields))
}

/// An export's statement signed: the public key, its fingerprint and the
/// signature, in hex.
pub(super) fn sign_export(key: &SigningKey, statement: &str) -> (String, String, String) {
    let public = key.verifying_key();
    let signature = key.sign(format!("{EXPORT_DOMAIN}\n{statement}").as_bytes());
    (
        hex(public.as_bytes()),
        fingerprint(&public),
        hex(&signature.to_bytes()),
    )
}

/// Whether an export's statement is signed by the public key given, and
/// that key is the one the fingerprint is of.
pub(super) fn export_verifies(
    public_key: &str,
    fingerprint_of: &str,
    signature: &str,
    statement: &str,
) -> bool {
    (|| {
        let public = VerifyingKey::from_bytes(&unhex::<32>(public_key)?).ok()?;
        let sig = Signature::from_bytes(&unhex::<64>(signature)?);
        (fingerprint(&public) == fingerprint_of
            && public
                .verify_strict(format!("{EXPORT_DOMAIN}\n{statement}").as_bytes(), &sig)
                .is_ok())
        .then_some(())
    })()
    .is_some()
}

/// The key as the keychain keeps it: the public half in the clear, the
/// private half sealed with the vault key.
fn seal(vault_key: &VaultKey, key: &SigningKey) -> Result<String, String> {
    let secret = Zeroizing::new(hex(&key.to_bytes()));
    let sealed = vault::seal(vault_key, &secret)
        .map_err(|e| format!("the signing key could not be sealed: {e}"))?;
    let b64 = base64::engine::general_purpose::STANDARD;
    Ok(json!({ "v": 1, "publicKey": hex(key.verifying_key().as_bytes()), "nonce": b64.encode(&sealed.nonce), "ciphertext": b64.encode(&sealed.ciphertext) }).to_string())
}

/// The key a kept value holds, when the vault key opens it and its two
/// halves agree.
fn unseal(vault_key: &VaultKey, kept: &str) -> Option<SigningKey> {
    let v: Value = serde_json::from_str(kept).ok()?;
    let b64 = base64::engine::general_purpose::STANDARD;
    let sealed = SealedSecret {
        nonce: b64.decode(v["nonce"].as_str()?).ok()?,
        ciphertext: b64.decode(v["ciphertext"].as_str()?).ok()?,
    };
    let secret = Zeroizing::new(vault::open(vault_key, &sealed).ok()?);
    let key = SigningKey::from_bytes(&unhex::<32>(&secret)?);
    (hex(key.verifying_key().as_bytes()) == v["publicKey"].as_str()?).then_some(key)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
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
    pub(super) fn because(&self) -> String {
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
pub(super) fn signing_key(state: &AppState) -> Result<SigningKey, Unsigned> {
    let keys = &state.ledger_keys;
    let _one_at_a_time = keys
        .making
        .lock()
        .map_err(|_| Unsigned::Failed("the signing key's lock was poisoned".into()))?;
    // The vault before the database, wherever both are held.
    let guard = state
        .vault_key
        .lock()
        .map_err(|_| Unsigned::Failed("the vault could not be read".into()))?;
    let vault_key = guard.as_ref().ok_or(Unsigned::Locked)?;
    let kept = keys.store.get().map_err(Unsigned::Failed)?;
    if let Some(key) = kept.as_deref().and_then(|k| unseal(vault_key, k)) {
        return Ok(key);
    }
    let mut secret = Zeroizing::new([0u8; 32]);
    getrandom::getrandom(&mut secret[..])
        .map_err(|e| Unsigned::Failed(format!("no randomness for a signing key: {e}")))?;
    let key = SigningKey::from_bytes(&secret);
    keys.store
        .set(&seal(vault_key, &key).map_err(Unsigned::Failed)?)
        .map_err(Unsigned::Failed)?;
    let conn = state
        .db
        .lock()
        .map_err(|_| Unsigned::Failed("the database could not be opened for writing".into()))?;
    let written = record_key(&conn, &key, kept.is_some());
    if let Err(e) = written {
        // A key nothing records is not kept: the next attempt makes another.
        let _ = keys.store.forget();
        return Err(Unsigned::Failed(format!(
            "the new signing key could not be recorded: {e}"
        )));
    }
    Ok(key)
}

/// Writes a new key's record, naming the key it replaces if there was one.
fn record_key(
    conn: &Connection,
    key: &SigningKey,
    something_was_kept: bool,
) -> rusqlite::Result<ledger::Appended> {
    let now = now_ms();
    let public = key.verifying_key();
    let mut body = json!({ "publicKey": hex(public.as_bytes()), "fingerprint": fingerprint(&public), "replaces": Value::Null });
    if let Some((seq, made_ms, before)) = newest(conn, KEY_KIND)? {
        let destroyed = newest(conn, KEY_DESTROYED_KIND)?.filter(|(s, _, _)| *s > seq);
        let (since, cause) = match destroyed {
            Some((_, at, _)) => (at, "the vault it was sealed with was discarded"),
            None if something_was_kept => (
                now,
                "the key kept in the system keychain no longer opens with this vault",
            ),
            None => (now, "no key was found in the system keychain"),
        };
        let old = before["fingerprint"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        body["replaces"] = json!({ "fingerprint": old, "madeMs": made_ms, "unavailableSinceMs": since, "cause": cause });
        body["note"] = json!(format!(
            "signing key replaced; previous key unavailable since {}",
            super::audit_time(since)
        ));
    }
    let record = Record {
        at_ms: now,
        kind: KEY_KIND.into(),
        project_id: None,
        actor: ledger::CORELENS.into(),
        body,
    };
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
    let conn = state
        .db
        .lock()
        .map_err(|_| "the database could not be opened for writing".to_string())?;
    checkpoint_with(
        &conn,
        chain,
        reason,
        key.as_ref().map_err(Clone::clone),
        now_ms(),
    )
}

fn checkpoint_with(
    conn: &Connection,
    chain: &str,
    reason: &str,
    key: Result<&SigningKey, Unsigned>,
    at_ms: i64,
) -> Result<Outcome, String> {
    let fail = |e: rusqlite::Error| format!("the checkpoint of {chain} could not be written: {e}");
    let head: Option<(i64, String, String)> = conn
        .query_row(
            "SELECT seq, hash, kind FROM ledger WHERE chain = ?1 ORDER BY seq DESC LIMIT 1",
            params![chain],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(fail)?;
    let Some((head_seq, head_hash, head_kind)) = head else {
        return Ok(Outcome::Empty);
    };
    let last: Option<(i64, String, String)> = conn
        .query_row("SELECT head_seq, head_hash, fingerprint FROM ledger_checkpoint WHERE chain = ?1 ORDER BY id DESC LIMIT 1", params![chain], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()
        .map_err(fail)?;
    let covered = |fp: Option<&str>| {
        last.as_ref().is_some_and(|(s, h, f)| {
            *s == head_seq && *h == head_hash && fp.is_none_or(|fp| fp == f)
        })
    };
    let key = match key {
        Ok(k) => k,
        Err(why) => {
            if covered(None) {
                return Ok(Outcome::Covered);
            }
            let because = why.because();
            if head_kind == OWED_KIND {
                return Ok(Outcome::Owed {
                    seq: head_seq,
                    because,
                });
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
            return Ok(Outcome::Owed {
                seq: appended.seq,
                because,
            });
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
    Ok(Outcome::Signed {
        head_seq,
        fingerprint: fp,
    })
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
        Ok(conn) => match conn
            .prepare("SELECT DISTINCT chain FROM ledger ORDER BY chain")
            .and_then(|mut q| q.query_map([], |r| r.get(0))?.collect())
        {
            Ok(c) => c,
            Err(e) => {
                crate::applog::warn(
                    "ledger",
                    &format!("the chains to sign could not be listed: {e}"),
                );
                return;
            }
        },
        Err(_) => return,
    };
    for chain in chains {
        checkpoint_logged(state, &chain, reason);
    }
}

/// After a record numbered `seq` is noted: every 500th is followed by a
/// checkpoint of its chain. Records appended directly (a key's record, a
/// checkpoint owed) can take the 500th number; the next record noted then
/// signs the block, unless a checkpoint or a `checkpoint_owed` record
/// already reaches into it.
pub fn after_append(state: &AppState, chain: &str, seq: i64) {
    let block = seq - seq % EVERY;
    if block == 0 {
        return;
    }
    let due = seq == block
        || match state.db.lock() {
            Ok(conn) => match block_unsigned(&conn, chain, block) {
                Ok(due) => due,
                Err(e) => {
                    crate::applog::warn(
                        "ledger",
                        &format!("whether {chain} is owed a checkpoint could not be read: {e}"),
                    );
                    false
                }
            },
            Err(_) => false,
        };
    if due {
        checkpoint_logged(state, chain, "every 500 records");
    }
}

/// Whether nothing signed or owed reaches the block of 500 starting at
/// `block`.
fn block_unsigned(conn: &Connection, chain: &str, block: i64) -> rusqlite::Result<bool> {
    let signed: Option<i64> = conn
        .query_row(
            "SELECT head_seq FROM ledger_checkpoint WHERE chain = ?1 ORDER BY id DESC LIMIT 1",
            params![chain],
            |r| r.get(0),
        )
        .optional()?;
    if signed.is_some_and(|s| s >= block) {
        return Ok(false);
    }
    let owed: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM ledger WHERE chain = ?1 AND kind = ?2 AND seq >= ?3)",
        params![chain, OWED_KIND, block],
        |r| r.get(0),
    )?;
    Ok(!owed)
}

/// The vault was opened: the key is made if there is none, the ledger is
/// pruned to its retention where that was put off while the vault was
/// locked, and every chain is signed, what was owed included.
pub fn vault_opened(state: &AppState) {
    if let Err(e) = signing_key(state) {
        crate::applog::warn("ledger", &format!("no signing key: {}", e.because()));
    }
    prune_logged(state, now_ms());
    checkpoint_all(state, "unlock");
}

/// What a pruning of the ledger did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pruning {
    /// The chains pruned, each with its anchor's number; empty when nothing
    /// was old enough to go.
    Done(Vec<(String, i64)>),
    /// Nothing was pruned, because the anchors could not have been signed.
    Skipped(String),
}

/// Prunes every chain of the ledger by age, at the retention the activity
/// list is kept for, never to fit a size. A chain loses the records older
/// than that from its start up to the first one that is not, and gains an
/// anchor saying so, signed at once with a checkpoint; the two are written
/// together or not at all. Runs only when the anchors can be signed: with
/// the vault locked nothing is pruned, and the next unlock does it. The
/// application's chain keeps the record of the key it signs with now,
/// since that record is what names the key, and everything after it.
/// Takes the vault and then the database, neither held by the caller.
pub fn prune(state: &AppState, now_ms: i64) -> Result<Pruning, String> {
    let key = match signing_key(state) {
        Ok(k) => k,
        Err(e) => return Ok(Pruning::Skipped(e.because())),
    };
    let conn = state
        .db
        .lock()
        .map_err(|_| "the database could not be opened for writing".to_string())?;
    prune_with(&conn, &key, now_ms)
}

fn prune_with(conn: &Connection, key: &SigningKey, now_ms: i64) -> Result<Pruning, String> {
    let fail = |e: rusqlite::Error| format!("the ledger could not be pruned: {e}");
    let days = super::audit::retention_days(conn);
    let cutoff = now_ms - days * 86_400_000;
    let chains: Vec<String> = conn
        .prepare("SELECT DISTINCT chain FROM ledger ORDER BY chain")
        .and_then(|mut q| q.query_map([], |r| r.get(0))?.collect())
        .map_err(fail)?;
    let keep_key = newest(conn, KEY_KIND).map_err(fail)?.map(|(seq, _, _)| seq);
    let mut done = Vec::new();
    for chain in chains {
        let keep = if chain == APP_CHAIN { keep_key } else { None };
        let tx = conn.unchecked_transaction().map_err(fail)?;
        let Some(anchor) = ledger::prune(&tx, &chain, cutoff, now_ms, keep).map_err(fail)? else {
            continue;
        };
        checkpoint_with(&tx, &chain, "prune", Ok(key), now_ms)?;
        tx.commit().map_err(fail)?;
        done.push((chain, anchor.seq));
    }
    Ok(Pruning::Done(done))
}

/// [`prune`], with what it did or why it did not written to the
/// application's log.
pub fn prune_logged(state: &AppState, now_ms: i64) {
    match prune(state, now_ms) {
        Ok(Pruning::Done(d)) if d.is_empty() => {}
        Ok(Pruning::Done(d)) => crate::applog::info(
            "ledger",
            &format!(
                "pruned {} chain(s) to the retention, each with a signed anchor",
                d.len()
            ),
        ),
        Ok(Pruning::Skipped(why)) => crate::applog::info(
            "ledger",
            &format!("the ledger was not pruned: {why}; it is pruned at the next unlock"),
        ),
        Err(e) => crate::applog::warn("ledger", &e),
    }
}

/// The vault is being discarded: the signing key sealed with it is
/// destroyed, and the application's chain says so. The vault key is gone
/// whether or not the keychain lets the sealed copy be removed, so the
/// destruction is recorded either way and a refused removal is returned
/// after it. The caller holds the database.
pub fn vault_discarded(keys: &SigningKeys, conn: &Connection) -> Result<(), String> {
    let forgotten = keys.store.forget();
    let recorded = match current_fingerprint(conn) {
        Ok(None) => Ok(()),
        Ok(Some(fp)) => {
            let record = Record {
                at_ms: now_ms(),
                kind: KEY_DESTROYED_KIND.into(),
                project_id: None,
                actor: ledger::ENGINEER.into(),
                body: json!({ "fingerprint": fp, "cause": "the vault was discarded", "osAccount": ledger::os_account() }),
            };
            ledger::append(conn, APP_CHAIN, &record)
                .map(|_| ())
                .map_err(|e| format!("the signing key's destruction could not be recorded: {e}"))
        }
        Err(e) => Err(format!(
            "the signing key's destruction could not be recorded: {e}"
        )),
    };
    match (recorded, forgotten) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(e), Ok(())) | (Ok(()), Err(e)) => Err(e),
        (Err(a), Err(b)) => Err(format!("{a}; {b}")),
    }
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
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum Problem {
    /// A checkpoint's signature does not verify with the public key it
    /// names, or that key is not the one its fingerprint is of.
    BadSignature { head_seq: i64, at_ms: i64 },
    /// The record a checkpoint signed is not the one the chain holds at
    /// that number: the chain was rewritten from there or before.
    Rewritten { seq: i64, at_ms: i64 },
    /// A checkpoint signed a longer chain than the one there is: records
    /// were cut off the end.
    Truncated {
        signed_head_seq: i64,
        chain_ends_at: i64,
        at_ms: i64,
    },
    /// A checkpoint signed by a key whose fingerprint is not pinned.
    /// `declared` when the application's chain names it in a key change,
    /// as the new key or the one replaced, in a record a pinned key signed
    /// a checkpoint of the application's chain at or after; that names it,
    /// it does not vouch for it.
    UnpinnedKey { fingerprint: String, declared: bool },
    /// The chain was pruned, and no checkpoint by a pinned key signs the
    /// anchor that says so: records before `below` may have been removed by
    /// someone holding the file, the anchor appended to hide it.
    UnsignedGap { below: i64, anchor_seq: i64 },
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
    let rows = q.query_map(params![APP_CHAIN, KEY_KIND], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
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

/// A checkpoint as the table keeps it.
struct Kept {
    head_seq: i64,
    head_hash: String,
    at_ms: i64,
    reason: String,
    public_key: String,
    fingerprint: String,
    signature: String,
}

impl Kept {
    /// Whether its signature verifies with the public key it names, and
    /// that key is the one its fingerprint is of.
    fn verifies(&self, chain: &str) -> bool {
        (|| {
            let public = VerifyingKey::from_bytes(&unhex::<32>(&self.public_key)?).ok()?;
            let sig = Signature::from_bytes(&unhex::<64>(&self.signature)?);
            (fingerprint(&public) == self.fingerprint
                && public
                    .verify_strict(
                        message(
                            chain,
                            self.head_seq,
                            &self.head_hash,
                            self.at_ms,
                            &self.reason,
                            &self.fingerprint,
                        )
                        .as_bytes(),
                        &sig,
                    )
                    .is_ok())
            .then_some(())
        })()
        .is_some()
    }
}

/// Every checkpoint of `chain`, oldest first.
fn kept(conn: &Connection, chain: &str) -> rusqlite::Result<Vec<Kept>> {
    let mut q = conn.prepare("SELECT head_seq, head_hash, at_ms, reason, public_key, fingerprint, signature FROM ledger_checkpoint WHERE chain = ?1 ORDER BY id")?;
    let rows = q.query_map(params![chain], |r| {
        Ok(Kept {
            head_seq: r.get(0)?,
            head_hash: r.get(1)?,
            at_ms: r.get(2)?,
            reason: r.get(3)?,
            public_key: r.get(4)?,
            fingerprint: r.get(5)?,
            signature: r.get(6)?,
        })
    })?;
    rows.collect()
}

/// How far a pinned key vouches for the application's chain: the newest
/// head a pinned key signed that the chain, read from its first record,
/// still holds as signed. Every record up to it is as that key saw it.
fn app_vouched_to(conn: &Connection, pinned: &[String]) -> rusqlite::Result<i64> {
    if pinned.is_empty() {
        return Ok(0);
    }
    let read = ledger::verify(conn, APP_CHAIN)?.read_to();
    let mut to = 0;
    for k in kept(conn, APP_CHAIN)? {
        if k.head_seq > to
            && k.head_seq <= read
            && pinned.contains(&k.fingerprint)
            && k.verifies(APP_CHAIN)
        {
            let held: Option<String> = conn
                .query_row(
                    "SELECT hash FROM ledger WHERE chain = ?1 AND seq = ?2",
                    params![APP_CHAIN, k.head_seq],
                    |r| r.get(0),
                )
                .optional()?;
            if held.as_deref() == Some(k.head_hash.as_str()) {
                to = k.head_seq;
            }
        }
    }
    Ok(to)
}

/// Verifies a chain and its checkpoints against the pinned fingerprints.
/// Every checkpoint is checked: its signature, that the chain still holds
/// the record it signed at that number, and that the chain is at least as
/// long as it says. A checkpoint of a record a pruning removed is checked
/// for its signature alone; the pruning's anchor must itself be signed by
/// a pinned key, or the gap is a problem. A checkpoint by a key that is not
/// pinned is a problem, declared or not. With nothing pinned, the answer is
/// never that it holds.
pub fn verify(
    conn: &Connection,
    chain: &str,
    pinned: &[String],
) -> rusqlite::Result<SignedVerification> {
    let checked = ledger::verify(conn, chain)?;
    let start = checked.start();
    let chain_end: i64 = conn.query_row(
        "SELECT coalesce(max(seq), 0) FROM ledger WHERE chain = ?1",
        params![chain],
        |r| r.get(0),
    )?;
    let changes = key_changes(conn)?;
    // Only key changes a pinned key signed past are declared ones.
    let vouched_to = if changes.is_empty() {
        0
    } else {
        app_vouched_to(conn, pinned)?
    };
    let rows = kept(conn, chain)?;
    // (rank, problem): the lower the rank, the graver.
    let mut found: Option<(u8, Problem)> = None;
    let mut note = |rank: u8, p: Problem| {
        if found.as_ref().is_none_or(|(r, _)| rank < *r) {
            found = Some((rank, p));
        }
    };
    let mut last_signed: Option<Signed> = None;
    let mut pinned_checkpoints = 0;
    for k in &rows {
        let Kept {
            head_seq,
            head_hash,
            at_ms,
            reason,
            fingerprint: fp,
            ..
        } = k;
        if !k.verifies(chain) {
            note(
                0,
                Problem::BadSignature {
                    head_seq: *head_seq,
                    at_ms: *at_ms,
                },
            );
            continue;
        }
        if *head_seq < start {
            // Its record was pruned; the anchor answers for the gap.
            if pinned.contains(fp) {
                pinned_checkpoints += 1;
            } else if !pinned.is_empty() {
                let declared = changes
                    .iter()
                    .any(|c| c.seq <= vouched_to && (c.to == *fp || c.from == *fp));
                note(
                    3,
                    Problem::UnpinnedKey {
                        fingerprint: fp.clone(),
                        declared,
                    },
                );
            }
            continue;
        }
        if *head_seq > chain_end {
            note(
                2,
                Problem::Truncated {
                    signed_head_seq: *head_seq,
                    chain_ends_at: chain_end,
                    at_ms: *at_ms,
                },
            );
        } else {
            let held: Option<String> = conn
                .query_row(
                    "SELECT hash FROM ledger WHERE chain = ?1 AND seq = ?2",
                    params![chain, head_seq],
                    |r| r.get(0),
                )
                .optional()?;
            if held.as_deref() != Some(head_hash.as_str()) {
                note(
                    1,
                    Problem::Rewritten {
                        seq: *head_seq,
                        at_ms: *at_ms,
                    },
                );
            }
        }
        if pinned.contains(fp) {
            pinned_checkpoints += 1;
            if last_signed.as_ref().is_none_or(|l| *head_seq >= l.head_seq) {
                last_signed = Some(Signed {
                    head_seq: *head_seq,
                    at_ms: *at_ms,
                    reason: reason.clone(),
                    fingerprint: fp.clone(),
                });
            }
        } else if !pinned.is_empty() {
            let declared = changes
                .iter()
                .any(|c| c.seq <= vouched_to && (c.to == *fp || c.from == *fp));
            note(
                3,
                Problem::UnpinnedKey {
                    fingerprint: fp.clone(),
                    declared,
                },
            );
        }
    }
    if pinned.is_empty() {
        note(5, Problem::KeyNotPinned);
    } else if chain_end > 0 && last_signed.is_none() {
        note(4, Problem::NoSignedCheckpoint);
    }
    if let (Some(p), false) = (&checked.pruned, pinned.is_empty()) {
        // Signed at or after the anchor by a pinned key, over a record the
        // chain still holds as signed.
        let mut vouched = false;
        for k in rows.iter().filter(|k| {
            k.head_seq >= p.anchor_seq && k.head_seq <= chain_end && pinned.contains(&k.fingerprint)
        }) {
            let held: Option<String> = conn
                .query_row(
                    "SELECT hash FROM ledger WHERE chain = ?1 AND seq = ?2",
                    params![chain, k.head_seq],
                    |r| r.get(0),
                )
                .optional()?;
            if held.as_deref() == Some(k.head_hash.as_str()) && k.verifies(chain) {
                vouched = true;
                break;
            }
        }
        if !vouched {
            note(
                2,
                Problem::UnsignedGap {
                    below: p.below,
                    anchor_seq: p.anchor_seq,
                },
            );
        }
    }
    let signed_to = last_signed.as_ref().map(|l| l.head_seq).unwrap_or(0);
    let mut q = conn.prepare(
        "SELECT seq FROM ledger WHERE chain = ?1 AND kind = ?2 AND seq > ?3 ORDER BY seq",
    )?;
    let owed = q
        .query_map(params![chain, OWED_KIND, signed_to], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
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

    /// A record of a minute ago, inside any retention, since unlocking
    /// the vault prunes the ledger.
    fn rec(n: i64) -> Record {
        Record {
            at_ms: now_ms() - 60_000 + n,
            kind: "note".into(),
            project_id: Some("p1".into()),
            actor: "test".into(),
            body: json!({ "n": n }),
        }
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
        vec![current_fingerprint(&state.db.lock().unwrap())
            .unwrap()
            .expect("a key was made")]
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
        let Outcome::Signed {
            head_seq,
            fingerprint,
        } = checkpoint(&state, &chain(), "test").unwrap()
        else {
            panic!("signed")
        };
        assert_eq!(head_seq, 5);
        assert_eq!(vec![fingerprint], pin(&state));
        let v = verified(&state, &pin(&state));
        assert!(v.ok(), "{v:?}");
        assert_eq!(v.last_signed.as_ref().map(|l| l.head_seq), Some(5));
        assert_eq!(
            (v.checkpoints, v.pinned_checkpoints, v.unsigned_after),
            (1, 1, 0)
        );
        assert_eq!(
            checkpoint(&state, &chain(), "again").unwrap(),
            Outcome::Covered,
            "an unchanged head is not signed twice"
        );
        fill(&state.db.lock().unwrap(), &chain(), 2);
        assert_eq!(
            verified(&state, &pin(&state)).unsigned_after,
            2,
            "records since are reported as not yet signed, which is no break"
        );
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
            assert!(
                ledger::verify(&c, &chain()).unwrap().ok(),
                "the chain alone still verifies"
            );
        }
        let v = verified(&state, &pin(&state));
        assert!(
            matches!(
                v.problem,
                Some(Problem::Truncated {
                    signed_head_seq: 10,
                    chain_ends_at: 7,
                    ..
                })
            ),
            "{v:?}"
        );
        assert!(!v.ok());
        // Records appended after the cut do not hide it: the record the
        // checkpoint signed at 10 is not the one there now.
        fill(&state.db.lock().unwrap(), &chain(), 3);
        let v = verified(&state, &pin(&state));
        assert!(
            matches!(v.problem, Some(Problem::Rewritten { seq: 10, .. })),
            "{v:?}"
        );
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
        c.execute_batch("DROP TRIGGER ledger_no_update; DROP TRIGGER ledger_body_erased_under_permit; DROP TRIGGER ledger_checkpoint_no_delete; DELETE FROM ledger_checkpoint;").unwrap();
        let all: Vec<(i64, i64, String, Option<String>, String, String)> = {
            let mut q = c.prepare("SELECT seq, at_ms, kind, project_id, actor, body_hash FROM ledger WHERE chain = ?1 ORDER BY seq").unwrap();
            q.query_map(params![chain()], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
        };
        let forged = ledger::canonical(&json!({ "n": "forged" }));
        c.execute(
            "UPDATE ledger_body SET body = ?2 WHERE chain = ?1 AND seq = 3",
            params![chain(), forged],
        )
        .unwrap();
        let mut prev = ledger::GENESIS.to_string();
        for (seq, at_ms, kind, project_id, actor, body_hash) in all {
            let body_hash = if seq == 3 {
                ledger::sha256_hex(forged.as_bytes())
            } else {
                body_hash
            };
            let fields = json!({ "chain": chain(), "seq": seq, "atMs": at_ms, "kind": kind, "projectId": project_id, "actor": actor, "bodyHash": body_hash, "prevHash": prev });
            let hash = ledger::sha256_hex(ledger::canonical(&fields).as_bytes());
            c.execute("UPDATE ledger SET body_hash = ?3, prev_hash = ?4, hash = ?5 WHERE chain = ?1 AND seq = ?2", params![chain(), seq, body_hash, prev, hash]).unwrap();
            prev = hash;
        }
        assert!(
            ledger::verify(&c, &chain()).unwrap().ok(),
            "the rewritten chain agrees with itself"
        );
        let other = key(7);
        assert_eq!(
            checkpoint_with(&c, &chain(), "forged", Ok(&other), 3_000).unwrap(),
            Outcome::Signed {
                head_seq: 6,
                fingerprint: fingerprint(&other.verifying_key())
            }
        );
        let v = verify(&c, &chain(), &pinned).unwrap();
        assert_eq!(
            v.problem,
            Some(Problem::UnpinnedKey {
                fingerprint: fingerprint(&other.verifying_key()),
                declared: false
            }),
            "{v:?}"
        );
        assert!(v.last_signed.is_none() && !v.ok());
        // Pinning the forger's key instead is what makes it pass: the pin
        // is the trust.
        assert!(verify(&c, &chain(), &[fingerprint(&other.verifying_key())])
            .unwrap()
            .ok());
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
        assert!(
            matches!(v.problem, Some(Problem::Rewritten { seq: 4, .. })),
            "{v:?}"
        );
    }

    #[test]
    fn a_checkpoint_altered_in_any_field_does_not_verify() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        fill(&c, "app", 4);
        let k = key(2);
        checkpoint_with(&c, "app", "test", Ok(&k), 2_000).unwrap();
        let pinned = [fingerprint(&k.verifying_key())];
        c.execute_batch("DROP TRIGGER ledger_checkpoint_no_update;")
            .unwrap();
        for edit in [
            "head_seq = 3",
            "head_hash = upper(head_hash)",
            "at_ms = at_ms + 1",
            "reason = 'other'",
        ] {
            c.execute_batch("SAVEPOINT e").unwrap();
            c.execute(&format!("UPDATE ledger_checkpoint SET {edit}"), [])
                .unwrap();
            let v = verify(&c, "app", &pinned).unwrap();
            assert!(
                matches!(v.problem, Some(Problem::BadSignature { .. })),
                "{edit}: {v:?}"
            );
            c.execute_batch("ROLLBACK TO e; RELEASE e").unwrap();
        }
        assert!(verify(&c, "app", &pinned).unwrap().ok(), "as signed");
        // A checkpoint carrying another key's public half under the pinned
        // fingerprint is refused for the mismatch.
        let other = key(3);
        c.execute(
            "UPDATE ledger_checkpoint SET public_key = ?1",
            params![hex(other.verifying_key().as_bytes())],
        )
        .unwrap();
        assert!(matches!(
            verify(&c, "app", &pinned).unwrap().problem,
            Some(Problem::BadSignature { .. })
        ));
    }

    #[test]
    fn a_checkpoint_is_neither_changed_nor_removed() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        fill(&c, "app", 1);
        checkpoint_with(&c, "app", "test", Ok(&key(4)), 2_000).unwrap();
        assert!(c
            .execute("UPDATE ledger_checkpoint SET reason = 'x'", [])
            .unwrap_err()
            .to_string()
            .contains("cannot be changed"));
        assert!(c
            .execute("DELETE FROM ledger_checkpoint", [])
            .unwrap_err()
            .to_string()
            .contains("cannot be removed"));
    }

    #[test]
    fn a_vault_locked_at_close_leaves_an_owed_checkpoint_signed_at_the_next_unlock() {
        let state = state();
        fill(&state.db.lock().unwrap(), &chain(), 3);
        checkpoint(&state, &chain(), "decision").unwrap();
        fill(&state.db.lock().unwrap(), &chain(), 2);
        let pinned = pin(&state);
        let vault = state
            .vault_key
            .lock()
            .unwrap()
            .take()
            .expect("the vault was open");
        // Closing with the vault locked: the chain says what it is owed,
        // once, however often a checkpoint comes due.
        checkpoint_all(&state, "close");
        assert_eq!(
            checkpoint(&state, &chain(), "start").unwrap(),
            Outcome::Owed {
                seq: 6,
                because: "the vault is locked".into()
            }
        );
        let recs = records_of(&state, &chain());
        assert_eq!(recs.iter().filter(|r| r.1 == OWED_KIND).count(), 1);
        let owed = &recs.last().unwrap().3;
        assert_eq!(
            (
                owed["reason"].as_str(),
                owed["headSeq"].as_i64(),
                owed["because"].as_str()
            ),
            (Some("close"), Some(5), Some("the vault is locked"))
        );
        let v = verified(&state, &pinned);
        assert!(v.ok(), "owed is not broken: {v:?}");
        assert_eq!((v.owed.clone(), v.unsigned_after), (vec![6], 3));
        // The next unlock signs it.
        *state.vault_key.lock().unwrap() = Some(vault);
        vault_opened(&state);
        let v = verified(&state, &pinned);
        assert!(v.ok(), "{v:?}");
        assert_eq!(
            (
                v.owed.clone(),
                v.unsigned_after,
                v.last_signed.as_ref().map(|l| l.reason.as_str())
            ),
            (vec![], 0, Some("unlock"))
        );
        assert_eq!(pin(&state), pinned, "the same key, opened again");
    }

    #[test]
    fn a_chain_with_nothing_signed_while_locked_is_owed_and_unsigned() {
        let state = super::super::roundtrip::app_state_as("SW1", false);
        fill(&state.db.lock().unwrap(), &chain(), 2);
        assert!(matches!(
            checkpoint(&state, &chain(), "decision").unwrap(),
            Outcome::Owed { seq: 3, .. }
        ));
        assert_eq!(
            current_fingerprint(&state.db.lock().unwrap()).unwrap(),
            None,
            "no key is made while the vault is locked"
        );
        assert_eq!(
            checkpoint(&state, "project:none", "start").unwrap(),
            Outcome::Empty
        );
    }

    #[test]
    fn a_discarded_vault_leaves_a_declared_key_change() {
        let state = state();
        fill(&state.db.lock().unwrap(), &chain(), 3);
        checkpoint(&state, &chain(), "decision").unwrap();
        let first = pin(&state);
        crate::vault_commands::discard(&state).unwrap();
        let destroyed = records_of(&state, APP_CHAIN)
            .into_iter()
            .find(|r| r.1 == KEY_DESTROYED_KIND)
            .expect("the destruction is recorded")
            .3;
        assert_eq!(destroyed["fingerprint"].as_str(), Some(first[0].as_str()));
        fill(&state.db.lock().unwrap(), &chain(), 2);
        crate::vault_commands::create(&state, "fixture vault passphrase two").unwrap();
        let second = pin(&state);
        assert_ne!(first, second, "a new key");
        let changes = key_changes(&state.db.lock().unwrap()).unwrap();
        assert_eq!(changes.len(), 1, "{changes:?}");
        assert_eq!(
            (
                changes[0].from.as_str(),
                changes[0].to.as_str(),
                changes[0].cause.as_str()
            ),
            (
                first[0].as_str(),
                second[0].as_str(),
                "the vault it was sealed with was discarded"
            )
        );
        let made = records_of(&state, APP_CHAIN)
            .into_iter()
            .rev()
            .find(|r| r.1 == KEY_KIND)
            .unwrap()
            .3;
        assert!(
            made["note"].as_str().is_some_and(
                |n| n.starts_with("signing key replaced; previous key unavailable since ")
            ),
            "{made}"
        );
        assert!(changes[0].unavailable_since_ms <= changes[0].at_ms);
        // Against the new key alone, the old key's checkpoints are reported
        // as a declared change: the new key signed the record naming it.
        let v = verified(&state, &second);
        assert_eq!(
            v.problem,
            Some(Problem::UnpinnedKey {
                fingerprint: first[0].clone(),
                declared: true
            }),
            "{v:?}"
        );
        // Against the old key alone, the new key's are reported and not as
        // declared: nothing the old key signed names the new one, and a
        // record anyone could append is no declaration.
        let v = verified(&state, &first);
        assert_eq!(
            v.problem,
            Some(Problem::UnpinnedKey {
                fingerprint: second[0].clone(),
                declared: false
            }),
            "{v:?}"
        );
        // Both pinned, the chain holds, and the change is listed.
        let both = [first[0].clone(), second[0].clone()];
        let v = verified(&state, &both);
        assert!(v.ok(), "{v:?}");
        assert_eq!(v.key_changes, changes);
        assert_eq!(
            (
                v.pinned_checkpoints,
                v.last_signed.as_ref().map(|l| l.head_seq)
            ),
            (2, Some(5))
        );
    }

    #[test]
    fn a_key_change_appended_by_hand_declares_nothing() {
        let state = state();
        fill(&state.db.lock().unwrap(), &chain(), 3);
        checkpoint(&state, &chain(), "decision").unwrap();
        let pinned = pin(&state);
        let c = state.db.lock().unwrap();
        // Someone holding the file appends a well-formed record naming the
        // pinned key as replaced by one of their own, and signs with it.
        let other = key(11);
        let public = other.verifying_key();
        let body = json!({ "publicKey": hex(public.as_bytes()), "fingerprint": fingerprint(&public), "replaces": { "fingerprint": pinned[0], "madeMs": 1, "unavailableSinceMs": 2, "cause": "the vault it was sealed with was discarded" } });
        ledger::append(
            &c,
            APP_CHAIN,
            &Record {
                at_ms: 3_000,
                kind: KEY_KIND.into(),
                project_id: None,
                actor: ledger::CORELENS.into(),
                body,
            },
        )
        .unwrap();
        checkpoint_with(&c, APP_CHAIN, "forged", Ok(&other), 3_001).unwrap();
        fill(&c, &chain(), 1);
        checkpoint_with(&c, &chain(), "forged", Ok(&other), 3_002).unwrap();
        assert_eq!(key_changes(&c).unwrap().len(), 1, "the record is there");
        let v = verify(&c, &chain(), &pinned).unwrap();
        assert_eq!(
            v.problem,
            Some(Problem::UnpinnedKey {
                fingerprint: fingerprint(&public),
                declared: false
            }),
            "{v:?}"
        );
    }

    /// A store whose removal the keychain refuses.
    struct RefusesRemoval;

    impl Store for RefusesRemoval {
        fn get(&self) -> Result<Option<String>, String> {
            Ok(None)
        }
        fn set(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn forget(&self) -> Result<(), String> {
            Err("the keychain refused the removal".into())
        }
    }

    #[test]
    fn a_discard_the_keychain_refuses_still_records_the_destruction() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        let k = key(12);
        record_key(&c, &k, false).unwrap();
        let keys = SigningKeys {
            store: Box::new(RefusesRemoval),
            making: Mutex::new(()),
        };
        let e = vault_discarded(&keys, &c).unwrap_err();
        assert!(e.contains("refused"), "{e}");
        let destroyed = newest(&c, KEY_DESTROYED_KIND)
            .unwrap()
            .expect("the destruction is recorded although the keychain refused");
        assert_eq!(
            destroyed.2["fingerprint"].as_str(),
            Some(fingerprint(&k.verifying_key()).as_str())
        );
    }

    #[test]
    fn a_five_hundredth_record_appended_directly_is_signed_with_the_next_one_noted() {
        let state = state();
        let secrets = super::super::redact::Secrets::default();
        fill(&state.db.lock().unwrap(), &chain(), 1);
        checkpoint(&state, &chain(), "start").unwrap();
        // The 500th record is one appended directly, as a key's record or a
        // checkpoint owed is.
        fill(&state.db.lock().unwrap(), &chain(), EVERY - 1);
        ledger::note(
            &state,
            &secrets,
            Some("p1"),
            "note",
            "test",
            json!({ "n": 0 }),
        )
        .unwrap();
        let v = verified(&state, &pin(&state));
        assert_eq!(
            v.last_signed.clone().map(|l| (l.head_seq, l.reason)),
            Some((EVERY + 1, "every 500 records".to_string())),
            "{v:?}"
        );
        // Once signed, the rest of the block is not signed again.
        ledger::note(
            &state,
            &secrets,
            Some("p1"),
            "note",
            "test",
            json!({ "n": 1 }),
        )
        .unwrap();
        assert_eq!(verified(&state, &pin(&state)).checkpoints, 2);
    }

    #[test]
    fn a_block_passed_while_locked_is_owed_once() {
        let state = super::super::roundtrip::app_state_as("SW1", false);
        let secrets = super::super::redact::Secrets::default();
        fill(&state.db.lock().unwrap(), &chain(), EVERY);
        for n in 0..3 {
            ledger::note(
                &state,
                &secrets,
                Some("p1"),
                "note",
                "test",
                json!({ "n": n }),
            )
            .unwrap();
        }
        let owed: Vec<i64> = records_of(&state, &chain())
            .into_iter()
            .filter(|r| r.1 == OWED_KIND)
            .map(|r| r.0)
            .collect();
        assert_eq!(owed, [EVERY + 2]);
    }

    #[test]
    fn a_kept_key_that_no_longer_opens_is_replaced_and_declared() {
        let state = state();
        fill(&state.db.lock().unwrap(), &chain(), 1);
        checkpoint(&state, &chain(), "test").unwrap();
        let first = pin(&state);
        // Another vault's key in the slot: what is kept does not open.
        *state.vault_key.lock().unwrap() =
            Some(vault::create("fixture other passphrase").unwrap().1);
        fill(&state.db.lock().unwrap(), &chain(), 1);
        checkpoint(&state, &chain(), "test").unwrap();
        let changes = key_changes(&state.db.lock().unwrap()).unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].from, first[0]);
        assert_eq!(
            changes[0].cause,
            "the key kept in the system keychain no longer opens with this vault"
        );
    }

    #[test]
    fn the_sealed_key_holds_no_private_half_in_the_clear() {
        let (_, vault_key) = vault::create("fixture vault passphrase").unwrap();
        let k = key(9);
        let kept = seal(&vault_key, &k).unwrap();
        assert!(!kept.contains(&hex(&k.to_bytes())));
        assert_eq!(
            unseal(&vault_key, &kept).map(|u| u.to_bytes()),
            Some(k.to_bytes())
        );
        let (_, other) = vault::create("fixture vault passphrase").unwrap();
        assert!(unseal(&other, &kept).is_none());
    }

    const DAY: i64 = 86_400_000;

    /// Records of `chain` at the times given, appended as the application
    /// appends them.
    fn at_times(c: &Connection, chain: &str, times: &[i64]) {
        for (i, t) in times.iter().enumerate() {
            ledger::append(
                c,
                chain,
                &Record {
                    at_ms: *t,
                    ..rec(i as i64)
                },
            )
            .unwrap();
        }
    }

    #[test]
    fn a_pruned_chain_verifies_with_its_gap_reported_and_its_anchor_signed() {
        let state = state();
        let now = now_ms();
        {
            let c = state.db.lock().unwrap();
            crate::db::set_setting(&c, super::super::audit::RETENTION_SETTING, Some("30")).unwrap();
            at_times(
                &c,
                &chain(),
                &[now - 40 * DAY, now - 35 * DAY, now - 31 * DAY],
            );
        }
        // A checkpoint of a record that will be pruned.
        checkpoint(&state, &chain(), "decision").unwrap();
        at_times(
            &state.db.lock().unwrap(),
            &chain(),
            &[now - 29 * DAY, now - DAY],
        );
        let pinned = pin(&state);
        let Pruning::Done(done) = prune(&state, now).unwrap() else {
            panic!("the vault is open")
        };
        assert!(done.contains(&(chain(), 6)), "{done:?}");
        let recs = records_of(&state, &chain());
        assert_eq!(
            recs.iter().map(|r| r.0).collect::<Vec<_>>(),
            [4, 5, 6],
            "only what is older than 30 days went"
        );
        let v = verified(&state, &pinned);
        assert!(v.ok(), "{v:?}");
        let gap = v.chain.pruned.clone().expect("the gap is reported");
        assert_eq!(
            (gap.below, gap.anchor_seq, gap.removed, gap.cutoff_ms),
            (4, 6, 3, now - 30 * DAY)
        );
        assert_eq!(
            v.last_signed
                .as_ref()
                .map(|l| (l.head_seq, l.reason.as_str())),
            Some((6, "prune")),
            "the anchor is signed at once"
        );
        assert_eq!(v.unsigned_after, 0);
        // The checkpoint of a pruned record is kept, and checked for its
        // signature alone.
        assert_eq!((v.checkpoints, v.pinned_checkpoints), (2, 2));
        assert_eq!(
            prune(&state, now).unwrap(),
            Pruning::Done(vec![]),
            "nothing more is old enough"
        );
    }

    #[test]
    fn with_the_vault_locked_nothing_is_pruned_until_the_next_unlock() {
        let state = state();
        let now = now_ms();
        at_times(
            &state.db.lock().unwrap(),
            &chain(),
            &[now - 200 * DAY, now - 100 * DAY, now - DAY],
        );
        checkpoint(&state, &chain(), "decision").unwrap();
        let pinned = pin(&state);
        let vault = state
            .vault_key
            .lock()
            .unwrap()
            .take()
            .expect("the vault was open");
        assert_eq!(
            prune(&state, now).unwrap(),
            Pruning::Skipped("the vault is locked".into())
        );
        assert_eq!(records_of(&state, &chain()).len(), 3, "nothing went");
        *state.vault_key.lock().unwrap() = Some(vault);
        vault_opened(&state);
        let recs = records_of(&state, &chain());
        assert_eq!(
            recs.iter().map(|r| (r.0, r.1.as_str())).collect::<Vec<_>>(),
            [(3, "note"), (4, ledger::PRUNED_KIND)]
        );
        let v = verified(&state, &pinned);
        assert!(v.ok(), "{v:?}");
        assert_eq!(v.chain.pruned.map(|g| g.below), Some(3));
    }

    #[test]
    fn a_gap_whose_anchor_no_pinned_key_signed_is_reported() {
        let state = state();
        let now = now_ms();
        at_times(
            &state.db.lock().unwrap(),
            &chain(),
            &[now - 3_000, now - 2_000, now - 1_000, now - 500],
        );
        checkpoint(&state, &chain(), "decision").unwrap();
        let pinned = pin(&state);
        // Someone holding the file removes the first records and appends an
        // anchor of their own: the chain alone agrees with itself.
        let c = state.db.lock().unwrap();
        assert!(ledger::prune(&c, &chain(), now - 1_500, now, None)
            .unwrap()
            .is_some());
        assert!(
            ledger::verify(&c, &chain()).unwrap().ok(),
            "the chain alone cannot tell"
        );
        let v = verify(&c, &chain(), &pinned).unwrap();
        assert_eq!(
            v.problem,
            Some(Problem::UnsignedGap {
                below: 3,
                anchor_seq: 5
            }),
            "{v:?}"
        );
        assert!(!v.ok());
        // Signed by another key, it is still not vouched for.
        checkpoint_with(&c, &chain(), "forged", Ok(&key(21)), now).unwrap();
        assert!(!verify(&c, &chain(), &pinned).unwrap().ok());
    }

    #[test]
    fn the_application_chain_keeps_the_record_of_the_key_it_signs_with() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        let now = now_ms();
        at_times(&c, APP_CHAIN, &[now - 400 * DAY, now - 300 * DAY]);
        let k = key(31);
        let public = k.verifying_key();
        let body = json!({ "publicKey": hex(public.as_bytes()), "fingerprint": fingerprint(&public), "replaces": Value::Null });
        ledger::append(
            &c,
            APP_CHAIN,
            &Record {
                at_ms: now - 200 * DAY,
                kind: KEY_KIND.into(),
                project_id: None,
                actor: ledger::CORELENS.into(),
                body,
            },
        )
        .unwrap();
        at_times(&c, APP_CHAIN, &[now - 150 * DAY]);
        at_times(&c, &chain(), &[now - 150 * DAY, now - DAY]);
        assert_eq!(
            prune_with(&c, &k, now).unwrap(),
            Pruning::Done(vec![(APP_CHAIN.to_string(), 5), (chain(), 3)])
        );
        assert_eq!(
            ledger::records(&c, APP_CHAIN)
                .unwrap()
                .iter()
                .map(|r| r.0)
                .collect::<Vec<_>>(),
            [3, 4, 5],
            "kept from the key's record on, however old"
        );
        assert_eq!(current_fingerprint(&c).unwrap(), Some(fingerprint(&public)));
        let pinned = [fingerprint(&public)];
        for ch in [APP_CHAIN.to_string(), chain()] {
            let v = verify(&c, &ch, &pinned).unwrap();
            assert!(v.ok(), "{ch}: {v:?}");
        }
    }

    #[test]
    fn every_five_hundredth_record_is_signed() {
        let state = state();
        let secrets = super::super::redact::Secrets::default();
        for i in 0..EVERY {
            ledger::note(
                &state,
                &secrets,
                Some("p1"),
                "note",
                "test",
                json!({ "n": i }),
            )
            .unwrap();
        }
        let v = verified(&state, &pin(&state));
        assert_eq!(
            (v.checkpoints, v.last_signed.map(|l| (l.head_seq, l.reason))),
            (1, Some((EVERY, "every 500 records".to_string())))
        );
    }
}
