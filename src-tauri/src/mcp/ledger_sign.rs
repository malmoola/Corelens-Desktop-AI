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
//! **What the application keeps of them.** A list of every checkpoint
//! signed, in order (`ledger_checkpoint_made`), and in the operating
//! system's keychain beside the sealed key how many the list held when one
//! was last signed and a hash over them ([`HEAD_ACCOUNT`]). A chain with a
//! checkpoint on the list and not in the ledger is missing signatures
//! ([`Standing`]); where the list itself does not agree with the keychain,
//! which it cannot be made to, any chain may be, and each is held to be.
//!
//! **A chain missing signatures is not signed again by itself**, whatever
//! asks for a checkpoint: that would vouch for what somebody may have
//! changed after taking out the signatures that said otherwise. It is not
//! pruned either. It goes on being reported until a person decides: leave
//! it so, or sign it from here on ([`sign_from_here`]), which writes a
//! record in the chain saying that signatures before it were missing. A
//! deleted project's chain is decided on with the application's
//! ([`missing_of_deleted_projects`]). A chain no checkpoint has signed yet is signed as any other.
//!
//! **Where nothing is kept.** An installation updated from a version that
//! kept no such list has every chain signed once, as before, and the list
//! taken then. So has one whose person put other data in place through the
//! application ([`SigningKeys::other_data`]), and a new ledger.
//!
//! **What this does not show.** Whoever can write this account's keychain
//! can make the list agree with anything. A copy kept somewhere else (an
//! export, a forwarded record) is what shows that.

use corelens_diagnose::report::counted;
use std::collections::{BTreeMap, BTreeSet, HashSet};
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

/// The keychain account that holds how many entries the list of checkpoints
/// made had when one was last signed, and the hash over them.
pub const HEAD_ACCOUNT: &str = "ledger-checkpoints";

/// The application chain's record of a key made, and of the key it replaces.
pub const KEY_KIND: &str = "signing_key";

/// The application chain's record of a key destroyed with the vault.
pub const KEY_DESTROYED_KIND: &str = "signing_key_destroyed";

/// The record a chain gets when a person has it signed from here on
/// although signatures before it were missing.
pub const MISSING_KIND: &str = "signatures_missing";

/// The record a chain gets when a checkpoint was due and could not be
/// signed.
pub const OWED_KIND: &str = "checkpoint_owed";

/// On the list of checkpoints made: a signature of this chain is missing,
/// and which it was is not known.
const GONE: &str = "gone";

/// On the list of checkpoints made: a person had this chain signed from here
/// on, so what is missing of it before this is said by the chain itself.
const ACCEPTED: &str = "accepted";

/// Every 500th record of a chain is followed by a checkpoint.
pub const EVERY: i64 = 500;

/// What a signature covers comes after this line, so a checkpoint's
/// signature can never be taken for a signature of anything else.
const DOMAIN: &str = "corelens-ledger-checkpoint-v1";

/// What an export's signature covers comes after this line, so it can
/// never be taken for a checkpoint's.
const EXPORT_DOMAIN: &str = "corelens-ledger-export-v1";

/// The checkpoints table, append-only, and the list of those made, which
/// the keychain vouches for.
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
        END;

        CREATE TABLE IF NOT EXISTS ledger_checkpoint_made (
            n INTEGER PRIMARY KEY AUTOINCREMENT,
            chain TEXT NOT NULL,
            signature TEXT NOT NULL
        );",
    )
}

/// Where the sealed key is kept.
trait Store: Send + Sync {
    fn get(&self) -> Result<Option<String>, String>;
    fn set(&self, value: &str) -> Result<(), String>;
    fn forget(&self) -> Result<(), String>;
}

/// One account of the operating system's keychain, and what is kept there,
/// for a message.
struct Keychain {
    account: &'static str,
    what: &'static str,
}

impl Keychain {
    fn entry(&self) -> Result<keyring::Entry, String> {
        keyring::Entry::new(crate::keychain::SERVICE, self.account)
            .map_err(|e| format!("the system keychain is not available: {e}"))
    }
}

impl Store for Keychain {
    fn get(&self) -> Result<Option<String>, String> {
        match self.entry()?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(format!("the system keychain could not be read: {e}")),
        }
    }
    fn set(&self, value: &str) -> Result<(), String> {
        self.entry()?.set_password(value).map_err(|e| {
            format!(
                "{} could not be kept in the system keychain: {e}",
                self.what
            )
        })
    }
    fn forget(&self) -> Result<(), String> {
        match self.entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!(
                "{} could not be removed from the system keychain: {e}",
                self.what
            )),
        }
    }
}

/// A store in memory, for tests: each application state its own.
#[cfg(test)]
#[derive(Default)]
struct Memory(Mutex<Option<String>>);

#[cfg(test)]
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
    /// What is kept of the checkpoints signed, and the lock that writes it
    /// from one reading of the ledger at a time.
    head: Box<dyn Store>,
    heading: Mutex<()>,
}

impl SigningKeys {
    /// The operating system's keychain: what the application uses.
    pub fn keychain() -> Self {
        Self {
            store: Box::new(Keychain {
                account: KEY_ACCOUNT,
                what: "the signing key",
            }),
            making: Mutex::new(()),
            head: Box::new(Keychain {
                account: HEAD_ACCOUNT,
                what: "the number of signed checkpoints",
            }),
            heading: Mutex::new(()),
        }
    }

    /// Other data was put in place of what the ledger was in, by the person
    /// and through the application, or a first vault is made on a ledger
    /// nothing ever signed: what is kept of the checkpoints may be of
    /// another ledger. If it does not agree with the one there is, it is
    /// taken anew when every chain is signed next, instead of the chains
    /// being reported. A failure is logged.
    pub fn other_data(&self) {
        let Ok(_one_at_a_time) = self.heading.lock() else {
            return;
        };
        let marked = match self.head.get() {
            Ok(kept) => match kept.as_deref().and_then(KeptHead::read) {
                Some(kept) if !kept.other_data => self.head.set(
                    &KeptHead {
                        other_data: true,
                        ..kept
                    }
                    .text(),
                ),
                _ => Ok(()),
            },
            Err(e) => Err(e),
        };
        if let Err(e) = marked {
            crate::applog::warn("ledger", &e);
        }
    }

    /// A store of its own in memory, for a test's application state.
    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self {
            store: Box::new(Memory::default()),
            making: Mutex::new(()),
            head: Box::new(Memory::default()),
            heading: Mutex::new(()),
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
    /// Checkpoints this computer signed of the chain are missing from the
    /// ledger, so it was not signed: a person decides ([`sign_from_here`]).
    Missing,
    /// Nothing could be signed; the chain says it is owed, in the record
    /// numbered here (appended now, or already its last).
    Owed { seq: i64, because: String },
}

/// Signs a checkpoint of `chain`'s head, or, when nothing can be signed,
/// appends a `checkpoint_owed` record unless the chain's last record is one
/// already. Takes the vault and then the database, neither held by the
/// caller.
pub fn checkpoint(state: &AppState, chain: &str, reason: &str) -> Result<Outcome, String> {
    let done = checkpoint_each(state, &[chain.to_string()], reason)
        .remove(0)
        .map(|(_, done)| done)?;
    if matches!(done, Outcome::Signed { .. }) {
        keep_head(state);
    }
    Ok(done)
}

/// [`checkpoint`] of each chain named, or, with none named, of every chain
/// the ledger holds, with what is kept of the checkpoints left for the
/// caller to bring up to date ([`keep_head`]). At least one result.
fn checkpoint_each(
    state: &AppState,
    chains: &[String],
    reason: &str,
) -> Vec<Result<(String, Outcome), String>> {
    let key = signing_key(state);
    let busy = || {
        vec![Err(
            "the database could not be opened for writing".to_string()
        )]
    };
    let Ok(_one_at_a_time) = state.ledger_keys.heading.lock() else {
        return busy();
    };
    // Only where something can be signed is the keychain asked what was; and
    // where it does not say, nothing is.
    let (key, kept) = match key {
        Ok(key) => match kept_head(state) {
            Ok(kept) => (Ok(key), kept),
            Err(e) => (Err(Unsigned::Failed(e)), None),
        },
        Err(e) => (Err(e), None),
    };
    let Ok(conn) = state.db.lock() else {
        return busy();
    };
    let standing = match &key {
        Ok(_) => match Standing::read(&conn, kept.as_ref()) {
            Ok(s) => s,
            Err(e) => {
                return vec![Err(format!(
                    "the checkpoints signed could not be read, so nothing was signed: {e}"
                ))]
            }
        },
        Err(_) => Standing::Unknown,
    };
    let every = if chains.is_empty() {
        match conn
            .prepare("SELECT DISTINCT chain FROM ledger ORDER BY chain")
            .and_then(|mut q| q.query_map([], |r| r.get(0))?.collect())
        {
            Ok(every) => every,
            Err(e) => return vec![Err(format!("the chains to sign could not be listed: {e}"))],
        }
    } else {
        chains.to_vec()
    };
    every
        .into_iter()
        .map(|chain| {
            if standing.of(&chain) == CheckpointsThere::Missing {
                return Ok((chain, Outcome::Missing));
            }
            checkpoint_with(
                &conn,
                &chain,
                reason,
                key.as_ref().map_err(Clone::clone),
                now_ms(),
            )
            .map(|done| (chain, done))
        })
        .collect()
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
    let mut missing = 0;
    for done in checkpoint_each(state, &[], reason) {
        match done {
            Ok((_, Outcome::Missing)) => missing += 1,
            Ok(_) => {}
            Err(e) => crate::applog::warn("ledger", &e),
        }
    }
    if missing > 0 {
        crate::applog::warn(
            "ledger",
            &format!(
                "checkpoints this computer signed are missing from {}: not signed again until a person decides in Audit",
                counted(missing, "chain", "chains")
            ),
        );
    }
    // With the vault locked nothing was signed, and the keychain is not
    // asked.
    if state.vault_key.lock().is_ok_and(|k| k.is_some()) {
        keep_head(state);
    }
}

/// What the keychain keeps of the checkpoints made: how many entries the
/// list of them had, and the hash over those.
#[derive(Debug, Clone, PartialEq, Eq)]
struct KeptHead {
    count: i64,
    hash: String,
    /// The person put other data in place: see [`SigningKeys::other_data`].
    other_data: bool,
}

impl KeptHead {
    /// `None` for what an earlier form wrote, which counted otherwise.
    fn read(text: &str) -> Option<KeptHead> {
        let v: Value = serde_json::from_str(text).ok()?;
        (v["v"] == 2).then_some(())?;
        Some(KeptHead {
            count: v["count"].as_i64()?,
            hash: v["hash"].as_str()?.to_string(),
            other_data: v["otherData"] == true,
        })
    }

    fn text(&self) -> String {
        json!({ "v": 2, "count": self.count, "hash": self.hash, "otherData": self.other_data })
            .to_string()
    }
}

/// What the keychain keeps, asked before the database is taken.
fn kept_head(state: &AppState) -> Result<Option<KeptHead>, String> {
    Ok(state
        .ledger_keys
        .head
        .get()?
        .as_deref()
        .and_then(KeptHead::read))
}

/// Whether the checkpoints this computer signed of a chain are all still in
/// the ledger, by what the keychain keeps of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckpointsThere {
    /// Every one that was signed of it is there.
    All,
    /// Some are gone or changed: removed, or the database was put back to
    /// an earlier copy.
    Missing,
    /// Nothing is kept yet, or the keychain could not be read.
    Unknown,
}

/// How the checkpoints in the ledger stand against those made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    /// Nothing is kept of the checkpoints yet, or what is kept is of other
    /// data the person put away.
    Unknown,
    /// The list of checkpoints made is the one the keychain vouches for:
    /// the chains missing some, each with how many, where that is known.
    Known(BTreeMap<String, Option<i64>>),
    /// The list is not the one the keychain vouches for: it was changed, or
    /// the database was put back to an earlier copy.
    Altered,
}

impl Standing {
    fn read(conn: &Connection, kept: Option<&KeptHead>) -> rusqlite::Result<Standing> {
        let Some(kept) = kept else {
            return Ok(Standing::Unknown);
        };
        let there: HashSet<(String, String)> = conn
            .prepare("SELECT chain, signature FROM ledger_checkpoint")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut head = Head::default();
        let mut agrees = kept.count == 0 && head.is(kept);
        let mut missing: BTreeMap<String, Option<i64>> = BTreeMap::new();
        let mut q =
            conn.prepare("SELECT chain, signature FROM ledger_checkpoint_made ORDER BY n")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let made: (String, String) = (r.get(0)?, r.get(1)?);
            head.add(&made.0, &made.1);
            agrees |= head.count == kept.count && head.is(kept);
            match made.1.as_str() {
                // Only one the keychain vouches for settles anything.
                ACCEPTED if head.count <= kept.count => {
                    missing.remove(&made.0);
                }
                ACCEPTED => {}
                GONE => {
                    missing.insert(made.0, None);
                }
                _ if there.contains(&made) => {}
                _ => {
                    let n = missing.entry(made.0).or_insert(Some(0));
                    *n = n.map(|n| n + 1);
                }
            }
        }
        Ok(match (agrees, kept.other_data) {
            (true, _) => Standing::Known(missing),
            (false, true) => Standing::Unknown,
            (false, false) => Standing::Altered,
        })
    }

    /// How a chain stands.
    pub fn of(&self, chain: &str) -> CheckpointsThere {
        match self {
            Standing::Unknown => CheckpointsThere::Unknown,
            Standing::Altered => CheckpointsThere::Missing,
            Standing::Known(missing) if missing.contains_key(chain) => CheckpointsThere::Missing,
            Standing::Known(_) => CheckpointsThere::All,
        }
    }
}

/// The hash over the list of checkpoints made, entry by entry.
#[derive(Default)]
struct Head {
    count: i64,
    hash: sha2::Sha256,
}

impl Head {
    fn add(&mut self, chain: &str, signature: &str) {
        use sha2::Digest as _;
        self.hash
            .update(ledger::canonical(&json!([chain, signature])).as_bytes());
        self.hash.update(b"\n");
        self.count += 1;
    }

    fn is(&self, kept: &KeptHead) -> bool {
        self.count == kept.count && self.hash() == kept.hash
    }

    fn hash(&self) -> String {
        use sha2::Digest as _;
        hex(&self.hash.clone().finalize())
    }

    fn of(conn: &Connection) -> rusqlite::Result<KeptHead> {
        let mut head = Head::default();
        let mut q =
            conn.prepare("SELECT chain, signature FROM ledger_checkpoint_made ORDER BY n")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            head.add(&r.get::<_, String>(0)?, &r.get::<_, String>(1)?);
        }
        Ok(KeptHead {
            count: head.count,
            hash: head.hash(),
            other_data: false,
        })
    }
}

/// How every chain's checkpoints stand. Takes the database, not held by the
/// caller; the keychain is asked before it.
pub fn standing(state: &AppState) -> Standing {
    let Ok(_one_at_a_time) = state.ledger_keys.heading.lock() else {
        return Standing::Unknown;
    };
    let kept = match kept_head(state) {
        Ok(k) => k,
        Err(e) => {
            crate::applog::warn("ledger", &e);
            None
        }
    };
    let Ok(conn) = state.db.lock() else {
        return Standing::Unknown;
    };
    // A list that cannot be read is not one that agrees.
    Standing::read(&conn, kept.as_ref()).unwrap_or_else(|e| {
        crate::applog::warn("ledger", &e.to_string());
        Standing::Altered
    })
}

/// Every chain there is or was: with records, with a checkpoint, or on the
/// list of checkpoints made.
fn chains_known(conn: &Connection) -> rusqlite::Result<BTreeSet<String>> {
    conn.prepare(
        "SELECT chain FROM ledger UNION SELECT chain FROM ledger_checkpoint
         UNION SELECT chain FROM ledger_checkpoint_made",
    )
    .and_then(|mut q| q.query_map([], |r| r.get(0))?.collect())
}

/// The chains of projects that are no longer here and that are missing
/// signatures. No project and no workspace holds one, so the application's
/// scope is where it is said, and where a person decides about it. Takes the
/// database, not held by the caller.
pub fn missing_of_deleted_projects(state: &AppState) -> Result<Vec<String>, String> {
    let standing = standing(state);
    let conn = state
        .db
        .lock()
        .map_err(|_| "the database could not be read".to_string())?;
    let fail = |e: rusqlite::Error| format!("the deleted projects' chains could not be read: {e}");
    let here: HashSet<String> = conn
        .prepare("SELECT id FROM projects")
        .and_then(|mut q| q.query_map([], |r| r.get(0))?.collect())
        .map_err(fail)?;
    Ok(chains_known(&conn)
        .map_err(fail)?
        .into_iter()
        .filter(|chain| {
            chain
                .strip_prefix("project:")
                .is_some_and(|id| !here.contains(id))
                && standing.of(chain) == CheckpointsThere::Missing
        })
        .collect())
}

/// Brings the list of checkpoints made up to those there are now, and the
/// keychain with it. A failure stops nothing and is logged.
fn keep_head(state: &AppState) {
    let Ok(_one_at_a_time) = state.ledger_keys.heading.lock() else {
        return;
    };
    if let Err(e) = keep_head_now(state) {
        crate::applog::warn("ledger", &e);
    }
}

/// [`keep_head`], with its lock held by the caller. What is on the list
/// stays there, so a checkpoint removed is not forgotten by the next one
/// signed. A list the keychain does not vouch for is written anew with every
/// chain there is said to be missing signatures. Nothing kept yet is taken
/// once every chain is signed, since a chain without a checkpoint could
/// until then have lost it.
fn keep_head_now(state: &AppState) -> Result<(), String> {
    let was = kept_head(state)?;
    let fail = |e: rusqlite::Error| format!("the checkpoints signed could not be listed: {e}");
    let now = {
        let conn = state
            .db
            .lock()
            .map_err(|_| "the database could not be opened for writing".to_string())?;
        let tx = conn.unchecked_transaction().map_err(fail)?;
        match Standing::read(&tx, was.as_ref()).map_err(fail)? {
            Standing::Unknown => {
                let every_chain_signed: bool = tx
                    .query_row(
                        "SELECT NOT EXISTS (SELECT 1 FROM ledger WHERE chain NOT IN (SELECT chain FROM ledger_checkpoint))",
                        [],
                        |r| r.get(0),
                    )
                    .map_err(fail)?;
                if !every_chain_signed {
                    return Ok(());
                }
                tx.execute("DELETE FROM ledger_checkpoint_made", [])
                    .map_err(fail)?;
            }
            Standing::Known(_) => {
                // One nothing vouches for: written, and not by a decision
                // that was seen through.
                tx.execute(
                    "DELETE FROM ledger_checkpoint_made WHERE signature = ?1
                     AND n NOT IN (SELECT n FROM ledger_checkpoint_made ORDER BY n LIMIT ?2)",
                    params![ACCEPTED, was.as_ref().map_or(0, |w| w.count)],
                )
                .map_err(fail)?;
            }
            Standing::Altered => {
                let chains = chains_known(&tx).map_err(fail)?;
                tx.execute("DELETE FROM ledger_checkpoint_made", [])
                    .map_err(fail)?;
                for chain in chains {
                    made(&tx, &chain, GONE).map_err(fail)?;
                }
            }
        }
        tx.execute(
            "INSERT INTO ledger_checkpoint_made (chain, signature)
             SELECT chain, signature FROM ledger_checkpoint c
             WHERE (chain, signature) NOT IN (SELECT chain, signature FROM ledger_checkpoint_made)
             ORDER BY id",
            [],
        )
        .map_err(fail)?;
        let now = Head::of(&tx).map_err(fail)?;
        // The list first: one longer than what the keychain keeps still
        // agrees with it, should the process end here.
        tx.commit().map_err(fail)?;
        now
    };
    if was.as_ref() == Some(&now) {
        return Ok(());
    }
    state.ledger_keys.head.set(&now.text())
}

/// What a version that kept nothing of the checkpoints leaves: no list,
/// and nothing in the keychain.
#[cfg(test)]
pub fn forget_what_is_kept(state: &AppState) {
    state.ledger_keys.head.forget().unwrap();
    state
        .db
        .lock()
        .unwrap()
        .execute("DROP TABLE ledger_checkpoint_made", [])
        .unwrap();
    tables(&state.db.lock().unwrap()).unwrap();
}

/// An entry at the end of the list of checkpoints made.
fn made(conn: &Connection, chain: &str, signature: &str) -> rusqlite::Result<usize> {
    conn.execute(
        "INSERT INTO ledger_checkpoint_made (chain, signature) VALUES (?1, ?2)",
        params![chain, signature],
    )
}

/// A person has a chain signed from here on although signatures of it are
/// missing: a record in the chain says so, and a checkpoint signs the chain
/// with it. Returns whether the chain was missing any; one that is not is
/// left alone. Takes the vault and then the database, neither held by the
/// caller.
pub fn sign_from_here(state: &AppState, chain: &str) -> Result<bool, String> {
    let key = signing_key(state).map_err(|e| e.because())?;
    let _one_at_a_time = state
        .ledger_keys
        .heading
        .lock()
        .map_err(|_| "the ledger's checkpoints could not be read".to_string())?;
    // First the list, so that what is settled here is on one the keychain
    // vouches for.
    keep_head_now(state)?;
    let kept = kept_head(state)?;
    let fail = |e: rusqlite::Error| format!("{chain} could not be signed from here on: {e}");
    {
        let conn = state
            .db
            .lock()
            .map_err(|_| "the database could not be opened for writing".to_string())?;
        let missing = match Standing::read(&conn, kept.as_ref()).map_err(fail)? {
            Standing::Known(missing) => match missing.get(chain) {
                Some(n) => *n,
                None => return Ok(false),
            },
            Standing::Unknown => return Ok(false),
            Standing::Altered => return Err("the checkpoints signed could not be read".to_string()),
        };
        let left: i64 = conn
            .query_row(
                "SELECT count(*) FROM ledger_checkpoint WHERE chain = ?1",
                params![chain],
                |r| r.get(0),
            )
            .map_err(fail)?;
        let at_ms = now_ms();
        let tx = conn.unchecked_transaction().map_err(fail)?;
        let record = Record {
            at_ms,
            kind: MISSING_KIND.into(),
            project_id: chain.strip_prefix("project:").map(str::to_string),
            actor: ledger::ENGINEER.into(),
            body: json!({
                "what": "Checkpoints this computer signed of this chain before this record were missing from the ledger. The chain is signed from this record on, as asked; nothing here vouches for the records before it.",
                "missing": missing,
                "left": left,
                "osAccount": ledger::os_account(),
            }),
        };
        ledger::append(&tx, chain, &record).map_err(fail)?;
        made(&tx, chain, ACCEPTED).map_err(fail)?;
        checkpoint_with(&tx, chain, "signed from here on", Ok(&key), at_ms)?;
        tx.execute(
            "INSERT INTO ledger_checkpoint_made (chain, signature) SELECT chain, signature FROM ledger_checkpoint WHERE chain = ?1 ORDER BY id DESC LIMIT 1",
            params![chain],
        )
        .map_err(fail)?;
        let now = Head::of(&tx).map_err(fail)?;
        tx.commit().map_err(fail)?;
        state.ledger_keys.head.set(&now.text())?;
    }
    Ok(true)
}

/// The records of a chain that say it was signed from there on although
/// signatures before them were missing: each one's number and time.
pub fn signed_from(conn: &Connection, chain: &str) -> rusqlite::Result<Option<(i64, i64)>> {
    conn.query_row(
        "SELECT seq, at_ms FROM ledger WHERE chain = ?1 AND kind = ?2 ORDER BY seq DESC LIMIT 1",
        params![chain, MISSING_KIND],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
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

/// A vault was made: what [`vault_opened`] does. Where nothing in the ledger
/// was ever signed, which is a new ledger the first vault is made on, what
/// the keychain may still keep is of a ledger that is gone, such as one
/// deleted with its folder.
pub fn vault_made(state: &AppState) {
    let never_signed = state.db.lock().is_ok_and(|conn| {
        current_fingerprint(&conn).is_ok_and(|f| f.is_none())
            && conn
                .query_row(
                    "SELECT NOT EXISTS (SELECT 1 FROM ledger_checkpoint) AND NOT EXISTS (SELECT 1 FROM ledger_checkpoint_made)",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(false)
    });
    if never_signed {
        state.ledger_keys.other_data();
    }
    vault_opened(state);
}

/// The vault was opened: the key is made if there is none, the ledger is
/// pruned to its retention where that was put off while the vault was
/// locked, and every chain is signed, what was owed included, but for one
/// missing signatures.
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
/// since that record is what names the key, and everything after it. A
/// chain missing signatures is left as it is until a person has decided.
/// Takes the vault and then the database, neither held by the caller.
pub fn prune(state: &AppState, now_ms: i64) -> Result<Pruning, String> {
    let key = match signing_key(state) {
        Ok(k) => k,
        Err(e) => return Ok(Pruning::Skipped(e.because())),
    };
    let done = {
        let _one_at_a_time = state
            .ledger_keys
            .heading
            .lock()
            .map_err(|_| "the ledger's checkpoints could not be read".to_string())?;
        let kept = kept_head(state)?;
        let conn = state
            .db
            .lock()
            .map_err(|_| "the database could not be opened for writing".to_string())?;
        let standing = Standing::read(&conn, kept.as_ref())
            .map_err(|e| format!("the ledger could not be pruned: {e}"))?;
        prune_with(&conn, &key, now_ms, &standing)?
    };
    if matches!(&done, Pruning::Done(d) if !d.is_empty()) {
        keep_head(state);
    }
    Ok(done)
}

fn prune_with(
    conn: &Connection,
    key: &SigningKey,
    now_ms: i64,
    standing: &Standing,
) -> Result<Pruning, String> {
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
        if standing.of(&chain) == CheckpointsThere::Missing {
            continue;
        }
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
                "pruned {} to the retention, each with a signed anchor",
                counted(d.len(), "chain", "chains")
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

    /// Whether a checkpoint signed now could make the chain hold, where
    /// signatures of it are missing: its records follow one another, and no
    /// checkpoint that is left says otherwise.
    pub fn can_be_signed_from_here(&self) -> bool {
        self.chain.ok()
            && !matches!(
                self.problem,
                Some(
                    Problem::BadSignature { .. }
                        | Problem::Rewritten { .. }
                        | Problem::Truncated { .. }
                )
            )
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
            ..SigningKeys::in_memory()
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

    /// Pruning signs a chain and removes what an examination would need: one
    /// missing signatures is left as it is, and the others are pruned.
    #[test]
    fn a_chain_missing_signatures_is_not_pruned_until_a_person_decided() {
        let state = state();
        let now = now_ms();
        let other = ledger::project_chain("p2");
        {
            let c = state.db.lock().unwrap();
            crate::db::set_setting(&c, super::super::audit::RETENTION_SETTING, Some("30")).unwrap();
            for name in [&chain(), &other] {
                at_times(&c, name, &[now - 40 * DAY, now - 35 * DAY, now - DAY]);
            }
        }
        checkpoint_all(&state, "test");
        state
            .db
            .lock()
            .unwrap()
            .execute_batch("DROP TRIGGER ledger_checkpoint_no_delete; DELETE FROM ledger_checkpoint WHERE chain = 'project:p1';")
            .unwrap();
        let Pruning::Done(done) = prune(&state, now).unwrap() else {
            panic!("the vault is open")
        };
        assert_eq!(done.len(), 1, "{done:?}");
        assert_eq!(done[0].0, other);
        assert_eq!(records_of(&state, &chain()).len(), 3);
        assert_eq!(standing(&state).of(&chain()), CheckpointsThere::Missing);
        assert!(sign_from_here(&state, &chain()).unwrap());
        assert!(matches!(prune(&state, now).unwrap(), Pruning::Done(d) if d.len() == 1));
        assert!(verified(&state, &pin(&state)).ok());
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
            prune_with(&c, &k, now, &Standing::Unknown).unwrap(),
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
