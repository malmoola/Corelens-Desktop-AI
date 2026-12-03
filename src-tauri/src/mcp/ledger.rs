//! The ledger: an append-only, hash-chained record of what was done.
//!
//! **Chains.** One chain per project (`project:<id>`, [`project_chain`]) and
//! one for the application itself ([`APP_CHAIN`]). A chain's records are
//! numbered from 1 with no gaps. Each record's hash covers its own fields and
//! the hash of the record before it, so a record that is edited, removed or
//! moved breaks the chain at that point, and [`verify`] says where.
//!
//! **Bodies sit outside the chain.** A record's content is kept in
//! `ledger_body`, and the chain covers only its SHA-256. A body can therefore
//! be erased (a body later found to hold a secret, or the bodies of a deleted
//! project) under a permit, leaving its hash, the reason it was erased and an
//! `erased` record in the chain, and the chain still verifies.
//!
//! **What the triggers do, and what they do not.** An UPDATE of a chain row
//! is always refused. A DELETE of one, and any change to a body, is refused
//! unless a row of `ledger_permit` covers it, and the triggers remove the
//! permit once its range has been used, so one permit allows one removal or
//! one erasure. A body is erased only to the empty text with a reason, and
//! only once. These triggers stop accidents: code that writes to the wrong
//! table, a query with the wrong range. They do not stop anyone who holds the
//! database file, who can drop them, rewrite every hash from the first
//! changed row on, or cut records off the end. What shows that kind of
//! tampering is a copy kept somewhere else: signed checkpoints, an exported
//! ledger, a forwarded record.
//!
//! **Encoding.** Hashes are SHA-256 of canonical JSON ([`canonical`]): object
//! keys sorted by their UTF-8 bytes, no white space, strings escaped as
//! serde_json escapes them, arrays in their order. A body is stored in the
//! same encoding, so the text kept is the text hashed.

// Nothing in the application writes to the ledger yet; the change pipeline's
// records are the first writers.
#![cfg_attr(not(test), allow(dead_code))]

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// The chain of what belongs to no project: the application's own settings
/// and refusals.
pub const APP_CHAIN: &str = "app";

/// The hash a chain's first record links to.
pub const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// The kind of the record an erasure appends.
pub const ERASED_KIND: &str = "erased";

/// The chain that holds one project's records.
pub fn project_chain(project_id: &str) -> String {
    format!("project:{project_id}")
}

/// The ledger's tables and the triggers that guard them.
pub fn tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ledger (
            chain TEXT NOT NULL,
            seq INTEGER NOT NULL,
            at_ms INTEGER NOT NULL,
            kind TEXT NOT NULL,
            project_id TEXT,
            actor TEXT NOT NULL,
            body_hash TEXT NOT NULL,
            prev_hash TEXT NOT NULL,
            hash TEXT NOT NULL,
            PRIMARY KEY (chain, seq)
        );
        CREATE TABLE IF NOT EXISTS ledger_body (
            chain TEXT NOT NULL,
            seq INTEGER NOT NULL,
            body TEXT NOT NULL,
            -- Why the body was erased; NULL while it is kept.
            erased TEXT,
            PRIMARY KEY (chain, seq)
        );
        CREATE TABLE IF NOT EXISTS ledger_permit (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            chain TEXT NOT NULL,
            from_seq INTEGER NOT NULL,
            to_seq INTEGER NOT NULL,
            action TEXT NOT NULL CHECK (action IN ('delete', 'erase')),
            granted_ms INTEGER NOT NULL
        );

        CREATE TRIGGER IF NOT EXISTS ledger_no_update BEFORE UPDATE ON ledger
        BEGIN
            SELECT RAISE(ABORT, 'ledger records cannot be changed');
        END;

        CREATE TRIGGER IF NOT EXISTS ledger_delete_needs_permit BEFORE DELETE ON ledger
        WHEN NOT EXISTS (SELECT 1 FROM ledger_permit p
                         WHERE p.action = 'delete' AND p.chain = OLD.chain AND OLD.seq BETWEEN p.from_seq AND p.to_seq)
        BEGIN
            SELECT RAISE(ABORT, 'ledger records are removed only under a permit');
        END;

        CREATE TRIGGER IF NOT EXISTS ledger_delete_uses_permit AFTER DELETE ON ledger
        BEGIN
            DELETE FROM ledger_body WHERE chain = OLD.chain AND seq = OLD.seq;
            DELETE FROM ledger_permit
            WHERE action = 'delete' AND chain = OLD.chain
              AND NOT EXISTS (SELECT 1 FROM ledger l
                              WHERE l.chain = ledger_permit.chain AND l.seq BETWEEN ledger_permit.from_seq AND ledger_permit.to_seq);
        END;

        CREATE TRIGGER IF NOT EXISTS ledger_body_erase_needs_permit BEFORE UPDATE ON ledger_body
        WHEN NOT (NEW.chain = OLD.chain AND NEW.seq = OLD.seq
                  AND OLD.erased IS NULL AND NEW.erased IS NOT NULL AND NEW.body = ''
                  AND EXISTS (SELECT 1 FROM ledger_permit p
                              WHERE p.action = 'erase' AND p.chain = OLD.chain AND OLD.seq BETWEEN p.from_seq AND p.to_seq))
        BEGIN
            SELECT RAISE(ABORT, 'a ledger body is only erased, once, under a permit');
        END;

        CREATE TRIGGER IF NOT EXISTS ledger_body_erase_uses_permit AFTER UPDATE ON ledger_body
        BEGIN
            DELETE FROM ledger_permit
            WHERE action = 'erase' AND chain = NEW.chain
              AND NOT EXISTS (SELECT 1 FROM ledger_body b
                              WHERE b.chain = ledger_permit.chain AND b.seq BETWEEN ledger_permit.from_seq AND ledger_permit.to_seq
                                AND b.erased IS NULL);
        END;

        CREATE TRIGGER IF NOT EXISTS ledger_body_delete_with_record BEFORE DELETE ON ledger_body
        WHEN EXISTS (SELECT 1 FROM ledger l WHERE l.chain = OLD.chain AND l.seq = OLD.seq)
        BEGIN
            SELECT RAISE(ABORT, 'a ledger body goes only with its record');
        END;",
    )
}

/// One record to append. `body` is stored in canonical JSON and must already
/// hold nothing that may not be kept: the ledger stores what it is given.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub at_ms: i64,
    pub kind: String,
    pub project_id: Option<String>,
    /// Who did it: the person, an assistant, the application.
    pub actor: String,
    pub body: Value,
}

/// Where an appended record landed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Appended {
    pub chain: String,
    pub seq: i64,
    pub hash: String,
}

/// Appends one record to a chain, in one transaction: inside the caller's
/// if there is one (as a savepoint), its own otherwise. The caller holds the
/// database's lock and must not hold it across a device's reply. An error
/// means nothing was appended, and the caller decides what that stops.
pub fn append(conn: &Connection, chain: &str, record: &Record) -> rusqlite::Result<Appended> {
    in_transaction(conn, || append_now(conn, chain, record))
}

fn append_now(conn: &Connection, chain: &str, record: &Record) -> rusqlite::Result<Appended> {
    let last: Option<(i64, String)> = conn
        .query_row("SELECT seq, hash FROM ledger WHERE chain = ?1 ORDER BY seq DESC LIMIT 1", params![chain], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let (seq, prev_hash) = match last {
        Some((seq, hash)) => (seq + 1, hash),
        None => (1, GENESIS.to_string()),
    };
    let body = canonical(&record.body);
    let body_hash = sha256_hex(body.as_bytes());
    let row = Row {
        chain: chain.to_string(),
        seq,
        at_ms: record.at_ms,
        kind: record.kind.clone(),
        project_id: record.project_id.clone(),
        actor: record.actor.clone(),
        body_hash,
        prev_hash,
        hash: String::new(),
    };
    let hash = row.computed_hash();
    conn.execute(
        "INSERT INTO ledger (chain, seq, at_ms, kind, project_id, actor, body_hash, prev_hash, hash) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![row.chain, row.seq, row.at_ms, row.kind, row.project_id, row.actor, row.body_hash, row.prev_hash, hash],
    )?;
    conn.execute("INSERT INTO ledger_body (chain, seq, body) VALUES (?1, ?2, ?3)", params![chain, seq, body])?;
    Ok(Appended { chain: chain.to_string(), seq, hash })
}

/// Erases the bodies of records `from_seq..=to_seq` of a chain that are not
/// erased already, under a permit that is used up by it, and appends an
/// `erased` record saying which and why. The hashes stay, so the chain still
/// verifies. Returns the `erased` record, or `None` when the range held no
/// body to erase.
pub fn erase(conn: &Connection, chain: &str, from_seq: i64, to_seq: i64, reason: &str, at_ms: i64, actor: &str) -> rusqlite::Result<Option<Appended>> {
    in_transaction(conn, || {
        let permit = grant(conn, chain, from_seq, to_seq, Permit::Erase, at_ms)?;
        let seqs: Vec<i64> = {
            let mut q = conn.prepare("SELECT seq FROM ledger_body WHERE chain = ?1 AND seq BETWEEN ?2 AND ?3 AND erased IS NULL ORDER BY seq")?;
            let rows = q.query_map(params![chain, from_seq, to_seq], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        conn.execute("UPDATE ledger_body SET body = '', erased = ?4 WHERE chain = ?1 AND seq BETWEEN ?2 AND ?3 AND erased IS NULL", params![chain, from_seq, to_seq, reason])?;
        // A range with nothing to erase never fired the trigger that uses
        // the permit up.
        conn.execute("DELETE FROM ledger_permit WHERE id = ?1", params![permit])?;
        if seqs.is_empty() {
            return Ok(None);
        }
        let project_id: Option<String> = conn.query_row("SELECT project_id FROM ledger WHERE chain = ?1 AND seq = ?2", params![chain, seqs[0]], |r| r.get(0)).optional()?.flatten();
        let record = Record {
            at_ms,
            kind: ERASED_KIND.to_string(),
            project_id,
            actor: actor.to_string(),
            body: serde_json::json!({ "seqs": seqs, "reason": reason }),
        };
        append_now(conn, chain, &record).map(Some)
    })
}

/// What a permit allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Permit {
    Delete,
    Erase,
}

/// Grants one removal or erasure of `from_seq..=to_seq` of a chain. The
/// triggers remove the row once no record (for a removal) or no kept body
/// (for an erasure) is left in its range.
pub(crate) fn grant(conn: &Connection, chain: &str, from_seq: i64, to_seq: i64, action: Permit, at_ms: i64) -> rusqlite::Result<i64> {
    let action = match action {
        Permit::Delete => "delete",
        Permit::Erase => "erase",
    };
    conn.execute(
        "INSERT INTO ledger_permit (chain, from_seq, to_seq, action, granted_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![chain, from_seq, to_seq, action, at_ms],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Why a chain does not verify, at the first record where it stops.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Break {
    /// No record has this number: one was removed, or the records after it
    /// were renumbered.
    Missing,
    /// The record's fields are not the ones its hash was made from: it was
    /// edited, or moved to another number.
    Altered,
    /// The record does not link to the one before it: the order was
    /// changed, or a record before it was replaced.
    Unlinked,
    /// The body is not the one the chain holds the hash of.
    BodyAltered,
    /// The body is gone without having been erased.
    BodyMissing,
}

/// The first broken record of a chain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Broken {
    pub seq: i64,
    pub reason: Break,
}

/// A body that was erased, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErasedBody {
    pub seq: i64,
    pub reason: String,
}

/// What [`verify`] found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Verification {
    pub chain: String,
    /// The records read before the first break, or all of them.
    pub checked: i64,
    /// The last record's number and hash, when the chain verifies and is
    /// not empty.
    pub head: Option<(i64, String)>,
    pub broken: Option<Broken>,
    pub erased: Vec<ErasedBody>,
}

impl Verification {
    pub fn ok(&self) -> bool {
        self.broken.is_none()
    }
}

/// Reads a chain from its first record and reports the first one that does
/// not verify, with every body that was erased. Records cut off the end of a
/// chain leave what remains a valid chain: this cannot see them.
pub fn verify(conn: &Connection, chain: &str) -> rusqlite::Result<Verification> {
    let mut q = conn.prepare(
        "SELECT l.chain, l.seq, l.at_ms, l.kind, l.project_id, l.actor, l.body_hash, l.prev_hash, l.hash, b.body, b.erased, b.seq IS NOT NULL
         FROM ledger l LEFT JOIN ledger_body b ON b.chain = l.chain AND b.seq = l.seq
         WHERE l.chain = ?1 ORDER BY l.seq",
    )?;
    let mut rows = q.query(params![chain])?;
    let mut expected = 1i64;
    let mut prev = GENESIS.to_string();
    let mut checked = 0i64;
    let mut broken = None;
    while let Some(r) = rows.next()? {
        let row = Row {
            chain: r.get(0)?,
            seq: r.get(1)?,
            at_ms: r.get(2)?,
            kind: r.get(3)?,
            project_id: r.get(4)?,
            actor: r.get(5)?,
            body_hash: r.get(6)?,
            prev_hash: r.get(7)?,
            hash: r.get(8)?,
        };
        let body: Option<String> = r.get(9)?;
        let erased: Option<String> = r.get(10)?;
        let has_body: bool = r.get(11)?;
        let at = row.seq.min(expected);
        let reason = if row.seq > expected {
            Some(Break::Missing)
        } else if row.seq < expected || row.computed_hash() != row.hash {
            Some(Break::Altered)
        } else if row.prev_hash != prev {
            Some(Break::Unlinked)
        } else if !has_body {
            Some(Break::BodyMissing)
        } else if erased.is_none() && sha256_hex(body.unwrap_or_default().as_bytes()) != row.body_hash {
            Some(Break::BodyAltered)
        } else {
            None
        };
        if let Some(reason) = reason {
            broken = Some(Broken { seq: at, reason });
            break;
        }
        checked += 1;
        expected += 1;
        prev = row.hash;
    }
    let head = (broken.is_none() && checked > 0).then(|| (expected - 1, prev));
    let mut q = conn.prepare("SELECT seq, erased FROM ledger_body WHERE chain = ?1 AND erased IS NOT NULL ORDER BY seq")?;
    let erased = q.query_map(params![chain], |r| Ok(ErasedBody { seq: r.get(0)?, reason: r.get(1)? }))?.collect::<rusqlite::Result<_>>()?;
    Ok(Verification { chain: chain.to_string(), checked, head, broken, erased })
}

/// A chain row as stored.
struct Row {
    chain: String,
    seq: i64,
    at_ms: i64,
    kind: String,
    project_id: Option<String>,
    actor: String,
    body_hash: String,
    prev_hash: String,
    hash: String,
}

impl Row {
    /// The hash of every field but the hash itself.
    fn computed_hash(&self) -> String {
        let fields = serde_json::json!({
            "chain": self.chain,
            "seq": self.seq,
            "atMs": self.at_ms,
            "kind": self.kind,
            "projectId": self.project_id,
            "actor": self.actor,
            "bodyHash": self.body_hash,
            "prevHash": self.prev_hash,
        });
        sha256_hex(canonical(&fields).as_bytes())
    }
}

/// Runs `f` in a transaction: a savepoint inside the caller's, or one begun
/// here that takes the write lock at once. Rolled back on an error.
fn in_transaction<T>(conn: &Connection, f: impl FnOnce() -> rusqlite::Result<T>) -> rusqlite::Result<T> {
    let outer = !conn.is_autocommit();
    conn.execute_batch(if outer { "SAVEPOINT ledger_write" } else { "BEGIN IMMEDIATE" })?;
    match f() {
        Ok(v) => {
            conn.execute_batch(if outer { "RELEASE ledger_write" } else { "COMMIT" })?;
            Ok(v)
        }
        Err(e) => {
            let _ = conn.execute_batch(if outer { "ROLLBACK TO ledger_write; RELEASE ledger_write" } else { "ROLLBACK" });
            Err(e)
        }
    }
}

/// Lower-case hex of a SHA-256.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(64);
    for b in Sha256::digest(bytes) {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Canonical JSON: object keys sorted by their UTF-8 bytes, no white space,
/// strings escaped as serde_json escapes them (`"`, `\`, and control
/// characters; everything else as UTF-8), numbers as serde_json writes them,
/// arrays in their order.
pub fn canonical(value: &Value) -> String {
    let mut out = String::new();
    write_canonical(value, &mut out);
    out
}

fn write_canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
            out.push('{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_string(k, out);
                out.push(':');
                write_canonical(&map[k], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, v) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(v, out);
            }
            out.push(']');
        }
        Value::String(s) => write_string(s, out),
        // Null, booleans and numbers have one serde_json form each.
        other => out.push_str(&other.to_string()),
    }
}

fn write_string(s: &str, out: &mut String) {
    out.push_str(&Value::String(s.to_string()).to_string());
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        c
    }

    fn rec(n: i64) -> Record {
        Record { at_ms: 1_000 + n, kind: "note".into(), project_id: Some("p1".into()), actor: "tester".into(), body: json!({ "n": n, "text": format!("record {n}") }) }
    }

    fn fill(c: &Connection, chain: &str, n: i64) {
        for i in 1..=n {
            append(c, chain, &rec(i)).unwrap();
        }
    }

    fn drop_triggers(c: &Connection) {
        c.execute_batch(
            "DROP TRIGGER ledger_no_update; DROP TRIGGER ledger_delete_needs_permit; DROP TRIGGER ledger_delete_uses_permit;
             DROP TRIGGER ledger_body_erase_needs_permit; DROP TRIGGER ledger_body_erase_uses_permit; DROP TRIGGER ledger_body_delete_with_record;",
        )
        .unwrap();
    }

    fn count(c: &Connection, sql: &str) -> i64 {
        c.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    fn refused(r: rusqlite::Result<usize>) -> String {
        r.expect_err("the triggers refuse this").to_string()
    }

    #[test]
    fn canonical_json_sorts_keys_at_every_depth_and_keeps_array_order() {
        let v = json!({ "b": 1, "a": { "z": [3, 1, 2], "y": null }, "A": true });
        assert_eq!(canonical(&v), r#"{"A":true,"a":{"y":null,"z":[3,1,2]},"b":1}"#);
        // The same value built in another order encodes the same.
        let mut m = serde_json::Map::new();
        m.insert("A".into(), json!(true));
        m.insert("b".into(), json!(1));
        m.insert("a".into(), json!({ "y": null, "z": [3, 1, 2] }));
        assert_eq!(canonical(&Value::Object(m)), canonical(&v));
    }

    #[test]
    fn canonical_json_orders_keys_by_their_bytes_and_escapes_only_what_json_must() {
        let v = json!({ "é": 1, "z": 2, "Z": 3, "": 4 });
        assert_eq!(canonical(&v), "{\"\":4,\"Z\":3,\"z\":2,\"é\":1}");
        let s = json!("quote \" back \\ tab \t nl \n bell \u{7} café ✓");
        assert_eq!(canonical(&s), "\"quote \\\" back \\\\ tab \\t nl \\n bell \\u0007 café ✓\"");
        assert_eq!(canonical(&json!([])), "[]");
        assert_eq!(canonical(&json!({})), "{}");
        assert_eq!(canonical(&json!([-7, 0, 9_007_199_254_740_993_i64, 1.5, false])), "[-7,0,9007199254740993,1.5,false]");
    }

    #[test]
    fn hashes_are_sha256_in_lower_case_hex() {
        assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn a_record_hash_is_fixed_by_its_fields() {
        let c = db();
        let a = append(&c, APP_CHAIN, &Record { at_ms: 5, kind: "k".into(), project_id: None, actor: "app".into(), body: json!({ "x": 1 }) }).unwrap();
        assert_eq!(a.seq, 1);
        let body_hash = sha256_hex(br#"{"x":1}"#);
        let fields = format!(r#"{{"actor":"app","atMs":5,"bodyHash":"{body_hash}","chain":"app","kind":"k","prevHash":"{GENESIS}","projectId":null,"seq":1}}"#);
        assert_eq!(a.hash, sha256_hex(fields.as_bytes()));
        let stored: String = c.query_row("SELECT body FROM ledger_body WHERE chain = 'app' AND seq = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(stored, r#"{"x":1}"#);
    }

    #[test]
    fn ten_thousand_appends_verify() {
        let c = db();
        fill(&c, "project:p1", 10_000);
        let v = verify(&c, "project:p1").unwrap();
        assert!(v.ok(), "{v:?}");
        assert_eq!(v.checked, 10_000);
        let last: String = c.query_row("SELECT hash FROM ledger WHERE chain = 'project:p1' AND seq = 10000", [], |r| r.get(0)).unwrap();
        assert_eq!(v.head, Some((10_000, last)));
        assert!(v.erased.is_empty());
    }

    #[test]
    fn chains_are_numbered_apart() {
        let c = db();
        let p = project_chain("p1");
        assert_eq!(p, "project:p1");
        fill(&c, &p, 3);
        let a = append(&c, APP_CHAIN, &rec(1)).unwrap();
        assert_eq!(a.seq, 1);
        assert_eq!(append(&c, &p, &rec(4)).unwrap().seq, 4);
        assert!(verify(&c, &p).unwrap().ok());
        assert!(verify(&c, APP_CHAIN).unwrap().ok());
        let empty = verify(&c, "project:none").unwrap();
        assert!(empty.ok());
        assert_eq!((empty.checked, empty.head), (0, None));
    }

    #[test]
    fn an_append_inside_a_transaction_goes_with_it() {
        let c = db();
        fill(&c, APP_CHAIN, 2);
        let tx = c.unchecked_transaction().unwrap();
        assert_eq!(append(&tx, APP_CHAIN, &rec(3)).unwrap().seq, 3);
        tx.rollback().unwrap();
        assert_eq!(count(&c, "SELECT count(*) FROM ledger"), 2);
        assert_eq!(count(&c, "SELECT count(*) FROM ledger_body"), 2);
        let tx = c.unchecked_transaction().unwrap();
        append(&tx, APP_CHAIN, &rec(3)).unwrap();
        tx.commit().unwrap();
        assert!(verify(&c, APP_CHAIN).unwrap().ok());
        assert_eq!(verify(&c, APP_CHAIN).unwrap().checked, 3);
    }

    #[test]
    fn a_failed_append_appends_nothing() {
        let c = db();
        fill(&c, APP_CHAIN, 2);
        // A body row already in the way makes the second insert fail after
        // the first succeeded.
        c.execute("INSERT INTO ledger_body (chain, seq, body) VALUES ('app', 3, 'stray')", []).unwrap();
        assert!(append(&c, APP_CHAIN, &rec(3)).is_err());
        assert_eq!(count(&c, "SELECT count(*) FROM ledger"), 2);
        assert!(c.is_autocommit(), "the transaction was closed");
    }

    #[test]
    fn an_update_is_refused_whatever_it_changes() {
        let c = db();
        fill(&c, APP_CHAIN, 3);
        for sql in [
            "UPDATE ledger SET kind = 'other' WHERE seq = 2",
            "UPDATE ledger SET hash = hash WHERE seq = 2",
            "UPDATE ledger SET seq = 9 WHERE seq = 3",
            "UPDATE ledger_body SET body = '{}' WHERE seq = 2",
            "UPDATE ledger_body SET erased = 'why' WHERE seq = 2",
        ] {
            let e = refused(c.execute(sql, []));
            assert!(e.contains("ledger"), "{sql}: {e}");
        }
        // Not even under a permit, for a chain row.
        grant(&c, APP_CHAIN, 1, 3, Permit::Delete, 0).unwrap();
        grant(&c, APP_CHAIN, 1, 3, Permit::Erase, 0).unwrap();
        refused(c.execute("UPDATE ledger SET kind = 'other' WHERE seq = 2", []));
        // An erase permit allows erasing a body, not rewriting it.
        refused(c.execute("UPDATE ledger_body SET body = '{\"forged\":1}', erased = 'x' WHERE seq = 2", []));
        refused(c.execute("UPDATE ledger_body SET body = '' WHERE seq = 2", []));
        assert!(verify(&c, APP_CHAIN).unwrap().ok());
    }

    #[test]
    fn a_delete_is_refused_without_a_permit() {
        let c = db();
        fill(&c, APP_CHAIN, 3);
        refused(c.execute("DELETE FROM ledger WHERE seq = 2", []));
        refused(c.execute("DELETE FROM ledger", []));
        refused(c.execute("DELETE FROM ledger_body WHERE seq = 2", []));
        // A permit for another chain, or another range, covers nothing here.
        grant(&c, "project:p1", 1, 3, Permit::Delete, 0).unwrap();
        grant(&c, APP_CHAIN, 3, 3, Permit::Erase, 0).unwrap();
        refused(c.execute("DELETE FROM ledger WHERE seq = 3", []));
        assert_eq!(count(&c, "SELECT count(*) FROM ledger"), 3);
    }

    #[test]
    fn a_permit_allows_one_removal_and_is_used_up_by_it() {
        let c = db();
        fill(&c, APP_CHAIN, 6);
        grant(&c, APP_CHAIN, 6, 6, Permit::Delete, 0).unwrap();
        assert_eq!(c.execute("DELETE FROM ledger WHERE chain = 'app' AND seq = 6", []).unwrap(), 1);
        assert_eq!(count(&c, "SELECT count(*) FROM ledger_body WHERE seq = 6"), 0, "the body went with it");
        assert_eq!(count(&c, "SELECT count(*) FROM ledger_permit"), 0, "the permit is used up");
        // A second delete is refused.
        refused(c.execute("DELETE FROM ledger WHERE chain = 'app' AND seq = 5", []));

        // A range is removed in one statement, and its permit goes with it.
        grant(&c, APP_CHAIN, 3, 4, Permit::Delete, 0).unwrap();
        assert_eq!(c.execute("DELETE FROM ledger WHERE chain = 'app' AND seq BETWEEN 3 AND 4", []).unwrap(), 2);
        assert_eq!(count(&c, "SELECT count(*) FROM ledger_permit"), 0);
        refused(c.execute("DELETE FROM ledger WHERE chain = 'app' AND seq = 2", []));
        let left: Vec<i64> = c.prepare("SELECT seq FROM ledger ORDER BY seq").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        assert_eq!(left, vec![1, 2, 5]);
    }

    #[test]
    fn an_edited_row_is_reported_at_its_seq() {
        let c = db();
        fill(&c, APP_CHAIN, 10);
        drop_triggers(&c);
        c.execute("UPDATE ledger SET actor = 'someone else' WHERE chain = 'app' AND seq = 4", []).unwrap();
        let v = verify(&c, APP_CHAIN).unwrap();
        assert_eq!(v.broken, Some(Broken { seq: 4, reason: Break::Altered }));
        assert_eq!((v.checked, v.head), (3, None));
    }

    #[test]
    fn an_edited_body_is_reported_at_its_seq() {
        let c = db();
        fill(&c, APP_CHAIN, 10);
        drop_triggers(&c);
        c.execute("UPDATE ledger_body SET body = '{\"n\":7,\"text\":\"something else\"}' WHERE chain = 'app' AND seq = 7", []).unwrap();
        assert_eq!(verify(&c, APP_CHAIN).unwrap().broken, Some(Broken { seq: 7, reason: Break::BodyAltered }));
        // A body that is simply gone is reported as such.
        c.execute("DELETE FROM ledger_body WHERE chain = 'app' AND seq = 2", []).unwrap();
        assert_eq!(verify(&c, APP_CHAIN).unwrap().broken, Some(Broken { seq: 2, reason: Break::BodyMissing }));
    }

    #[test]
    fn a_deleted_middle_row_is_reported_at_its_seq() {
        let c = db();
        fill(&c, APP_CHAIN, 10);
        drop_triggers(&c);
        c.execute("DELETE FROM ledger WHERE chain = 'app' AND seq = 5", []).unwrap();
        assert_eq!(verify(&c, APP_CHAIN).unwrap().broken, Some(Broken { seq: 5, reason: Break::Missing }));
        // Renumbering the rest to close the gap is caught too.
        for s in 6..=10 {
            c.execute("UPDATE ledger SET seq = seq - 1 WHERE chain = 'app' AND seq = ?1", params![s]).unwrap();
        }
        assert_eq!(verify(&c, APP_CHAIN).unwrap().broken, Some(Broken { seq: 5, reason: Break::Altered }));
    }

    #[test]
    fn the_first_record_removed_is_reported() {
        let c = db();
        fill(&c, APP_CHAIN, 4);
        grant(&c, APP_CHAIN, 1, 1, Permit::Delete, 0).unwrap();
        c.execute("DELETE FROM ledger WHERE chain = 'app' AND seq = 1", []).unwrap();
        assert_eq!(verify(&c, APP_CHAIN).unwrap().broken, Some(Broken { seq: 1, reason: Break::Missing }));
    }

    #[test]
    fn a_swapped_pair_is_reported_at_the_first_of_them() {
        let c = db();
        fill(&c, APP_CHAIN, 10);
        drop_triggers(&c);
        // The two rows trade places: their numbers are exchanged.
        c.execute_batch(
            "UPDATE ledger SET seq = -1 WHERE chain = 'app' AND seq = 6;
             UPDATE ledger SET seq = 6 WHERE chain = 'app' AND seq = 7;
             UPDATE ledger SET seq = 7 WHERE chain = 'app' AND seq = -1;
             UPDATE ledger_body SET seq = -1 WHERE chain = 'app' AND seq = 6;
             UPDATE ledger_body SET seq = 6 WHERE chain = 'app' AND seq = 7;
             UPDATE ledger_body SET seq = 7 WHERE chain = 'app' AND seq = -1;",
        )
        .unwrap();
        assert_eq!(verify(&c, APP_CHAIN).unwrap().broken, Some(Broken { seq: 6, reason: Break::Altered }));
    }

    #[test]
    fn a_record_rehashed_out_of_order_is_reported_as_unlinked() {
        let c = db();
        fill(&c, APP_CHAIN, 5);
        drop_triggers(&c);
        // Row 4 rebuilt, its own hash correct, but linked to row 2 instead
        // of row 3: the order was changed.
        let h2: String = c.query_row("SELECT hash FROM ledger WHERE chain = 'app' AND seq = 2", [], |r| r.get(0)).unwrap();
        let (at_ms, kind, project_id, actor, body_hash): (i64, String, Option<String>, String, String) = c
            .query_row("SELECT at_ms, kind, project_id, actor, body_hash FROM ledger WHERE chain = 'app' AND seq = 4", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
            .unwrap();
        let row = Row { chain: APP_CHAIN.into(), seq: 4, at_ms, kind, project_id, actor, body_hash, prev_hash: h2.clone(), hash: String::new() };
        c.execute("UPDATE ledger SET prev_hash = ?1, hash = ?2 WHERE chain = 'app' AND seq = 4", params![h2, row.computed_hash()]).unwrap();
        assert_eq!(verify(&c, APP_CHAIN).unwrap().broken, Some(Broken { seq: 4, reason: Break::Unlinked }));
    }

    #[test]
    fn an_erased_body_verifies_and_is_listed_as_erased() {
        let c = db();
        fill(&c, "project:p1", 5);
        let e = erase(&c, "project:p1", 2, 3, "held a secret", 9_000, "app").unwrap().expect("an erased record");
        assert_eq!(e.seq, 6);
        let v = verify(&c, "project:p1").unwrap();
        assert!(v.ok(), "{v:?}");
        assert_eq!(v.checked, 6);
        assert_eq!(v.erased, vec![ErasedBody { seq: 2, reason: "held a secret".into() }, ErasedBody { seq: 3, reason: "held a secret".into() }]);
        assert_eq!(count(&c, "SELECT count(*) FROM ledger_body WHERE seq IN (2, 3) AND body = ''"), 2);
        let (kind, body): (String, String) = c.query_row("SELECT l.kind, b.body FROM ledger l JOIN ledger_body b USING (chain, seq) WHERE l.chain = 'project:p1' AND l.seq = 6", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(kind, ERASED_KIND);
        assert_eq!(body, r#"{"reason":"held a secret","seqs":[2,3]}"#);
        assert_eq!(count(&c, "SELECT count(*) FROM ledger_permit"), 0, "the permit is used up");
        // A body is erased once; erasing it again finds nothing.
        assert_eq!(erase(&c, "project:p1", 2, 2, "again", 9_001, "app").unwrap(), None);
        refused(c.execute("UPDATE ledger_body SET body = '', erased = 'again' WHERE chain = 'project:p1' AND seq = 4", []));
        assert_eq!(count(&c, "SELECT count(*) FROM ledger_permit"), 0);
        assert_eq!(verify(&c, "project:p1").unwrap().checked, 6);
    }

    /// Records cut off the end leave a shorter chain that is still valid:
    /// nothing in the chain itself can show they existed. Signed
    /// checkpoints and a copy kept elsewhere are what show it.
    #[test]
    fn truncating_the_tail_is_not_detectable_from_the_chain_alone() {
        let c = db();
        fill(&c, APP_CHAIN, 8);
        grant(&c, APP_CHAIN, 6, 8, Permit::Delete, 0).unwrap();
        c.execute("DELETE FROM ledger WHERE chain = 'app' AND seq >= 6", []).unwrap();
        let v = verify(&c, APP_CHAIN).unwrap();
        assert!(v.ok(), "undetectable without a checkpoint: {v:?}");
        assert_eq!(v.checked, 5);
    }

    #[test]
    fn opened_again_the_tables_and_triggers_stay_as_they_are() {
        let c = db();
        fill(&c, APP_CHAIN, 2);
        tables(&c).unwrap();
        crate::db::migrate_for_tests(&c);
        assert!(verify(&c, APP_CHAIN).unwrap().ok());
        assert_eq!(count(&c, "SELECT count(*) FROM sqlite_master WHERE type = 'trigger' AND name LIKE 'ledger%'"), 6);
    }
}
