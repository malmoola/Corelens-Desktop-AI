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
//! is always refused, and so is an INSERT over a record or body already kept
//! (`INSERT OR REPLACE` and `REPLACE` included, which would otherwise remove
//! the old row without firing any delete trigger) and a body inserted as
//! erased. A DELETE of a chain row, and any change to a body, is refused
//! unless a row of `ledger_permit` covers it. A permit exists only inside the
//! one call that grants it, [`remove`] or [`erase`], which runs its one
//! statement under it and removes it again in the same transaction, so no
//! permit is left for a later statement to use, whatever the first one
//! matched. A body is erased only to the empty text with a reason, only once,
//! and never the body of an `erased` record, which is what says which bodies
//! were erased. These triggers stop accidents: code that writes to the wrong
//! table, a query with the wrong range, an upsert. They do not stop anyone
//! who holds the database file, who can drop them, rewrite every hash from
//! the first changed row on, or cut records off the end. What shows that
//! kind of tampering is a copy kept somewhere else: signed checkpoints
//! ([`super::ledger_sign`]), an exported ledger, a forwarded record.
//!
//! **Gaps that are declared.** Two things take content out of the ledger,
//! and each leaves a record that says so. A chain is pruned by age only
//! ([`prune`]): the records older than the retention, from the chain's
//! start up to the first one that is not, are removed together, and an
//! anchor record (`pruned`) is appended naming the first record kept, the
//! hash it links to, how many went and the head the chain had. [`verify`]
//! then reads the chain from that record and reports the gap with its
//! anchor; the anchor is signed like any other record
//! ([`super::ledger_sign::prune`] runs only when it can be). A deleted
//! project's chain keeps every record and loses every body
//! ([`forget_project`]), and the application's chain gets a tombstone
//! (`project_deleted`) with the chain's name, its count and its head.
//!
//! **Encoding.** Hashes are SHA-256 of canonical JSON ([`canonical`]): object
//! keys sorted by their UTF-8 bytes, no white space, strings escaped as
//! serde_json escapes them, arrays in their order. A body is stored in the
//! same encoding, so the text kept is the text hashed.

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::redact;
use crate::commands::AppState;

/// The chain of what belongs to no project: the application's own settings
/// and refusals.
pub const APP_CHAIN: &str = "app";

/// The hash a chain's first record links to.
pub const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// The kind of the record an erasure appends.
pub const ERASED_KIND: &str = "erased";

/// The kind of the record a pruning appends: the anchor that says which
/// records were removed and what the first one kept links to.
pub const PRUNED_KIND: &str = "pruned";

/// The kind of the record the application's chain gets when a project is
/// deleted: the tombstone naming its chain, how many records it holds and
/// its last record's number and hash.
pub const DELETED_KIND: &str = "project_deleted";

/// Why a deleted project's bodies were erased.
pub const DELETED_REASON: &str = "the project was deleted";

/// Why the bodies of a deleted workspace's records on the application's
/// chain were erased.
pub const WORKSPACE_DELETED_REASON: &str = "the workspace was deleted";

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

        -- Earlier forms of these triggers removed a permit only once its
        -- whole range was used; a permit now lives inside one call instead.
        DROP TRIGGER IF EXISTS ledger_delete_uses_permit;
        DROP TRIGGER IF EXISTS ledger_body_erase_uses_permit;
        -- An earlier form of the erasure's trigger let a pruning's anchor
        -- be erased, which is what says where its chain starts.
        DROP TRIGGER IF EXISTS ledger_body_erase_needs_permit;

        CREATE TRIGGER IF NOT EXISTS ledger_no_update BEFORE UPDATE ON ledger
        BEGIN
            SELECT RAISE(ABORT, 'ledger records cannot be changed');
        END;

        CREATE TRIGGER IF NOT EXISTS ledger_insert_new BEFORE INSERT ON ledger
        WHEN EXISTS (SELECT 1 FROM ledger l WHERE l.chain = NEW.chain AND l.seq = NEW.seq)
        BEGIN
            SELECT RAISE(ABORT, 'ledger records cannot be replaced');
        END;

        CREATE TRIGGER IF NOT EXISTS ledger_delete_needs_permit BEFORE DELETE ON ledger
        WHEN NOT EXISTS (SELECT 1 FROM ledger_permit p
                         WHERE p.action = 'delete' AND p.chain = OLD.chain AND OLD.seq BETWEEN p.from_seq AND p.to_seq)
        BEGIN
            SELECT RAISE(ABORT, 'ledger records are removed only under a permit');
        END;

        CREATE TRIGGER IF NOT EXISTS ledger_delete_takes_body AFTER DELETE ON ledger
        BEGIN
            DELETE FROM ledger_body WHERE chain = OLD.chain AND seq = OLD.seq;
        END;

        CREATE TRIGGER IF NOT EXISTS ledger_body_insert_new BEFORE INSERT ON ledger_body
        WHEN NEW.erased IS NOT NULL
          OR EXISTS (SELECT 1 FROM ledger_body b WHERE b.chain = NEW.chain AND b.seq = NEW.seq)
        BEGIN
            SELECT RAISE(ABORT, 'a ledger body is written once, and erased only by an erasure');
        END;

        CREATE TRIGGER IF NOT EXISTS ledger_body_erased_under_permit BEFORE UPDATE ON ledger_body
        WHEN NOT (NEW.chain = OLD.chain AND NEW.seq = OLD.seq
                  AND OLD.erased IS NULL AND NEW.erased IS NOT NULL AND NEW.body = ''
                  AND NOT EXISTS (SELECT 1 FROM ledger l
                                  WHERE l.chain = OLD.chain AND l.seq = OLD.seq AND l.kind IN ('erased', 'pruned'))
                  AND EXISTS (SELECT 1 FROM ledger_permit p
                              WHERE p.action = 'erase' AND p.chain = OLD.chain AND OLD.seq BETWEEN p.from_seq AND p.to_seq))
        BEGIN
            SELECT RAISE(ABORT, 'a ledger body is only erased, once, under a permit');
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
        .query_row(
            "SELECT seq, hash FROM ledger WHERE chain = ?1 ORDER BY seq DESC LIMIT 1",
            params![chain],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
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
    conn.execute(
        "INSERT INTO ledger_body (chain, seq, body) VALUES (?1, ?2, ?3)",
        params![chain, seq, body],
    )?;
    Ok(Appended {
        chain: chain.to_string(),
        seq,
        hash,
    })
}

/// Who a record says acted when the application did it on its own, or on
/// an approval already recorded.
pub const CORELENS: &str = "Corelens";

/// Who a record says acted when the person at this computer did, in the
/// window; such a record also holds [`os_account`].
pub const ENGINEER: &str = "the engineer";

/// The account the person at this computer is signed in to, as the system
/// names it: what a decision is recorded under.
pub fn os_account() -> String {
    account_name().unwrap_or_else(|| "unknown".into())
}

/// The name of the account this process runs as, asked of the system
/// itself: the environment's `USER`, `USERNAME` and `LOGNAME` can be set
/// to anything by whoever starts the program, so they are never read.
#[cfg(unix)]
pub fn account_name() -> Option<String> {
    // SAFETY: geteuid cannot fail. getpwuid_r writes into `entry` and
    // `buf`, both of which outlive the call, and `found` is set to null or
    // to `&entry`; the name it points at lies inside `buf`.
    unsafe {
        let uid = libc::geteuid();
        let mut buf = vec![0 as libc::c_char; 4096];
        loop {
            let mut entry: libc::passwd = std::mem::zeroed();
            let mut found: *mut libc::passwd = std::ptr::null_mut();
            let rc = libc::getpwuid_r(uid, &mut entry, buf.as_mut_ptr(), buf.len(), &mut found);
            if rc == libc::ERANGE && buf.len() < 1 << 20 {
                buf.resize(buf.len() * 2, 0);
                continue;
            }
            if rc != 0 || found.is_null() || entry.pw_name.is_null() {
                return None;
            }
            let name = std::ffi::CStr::from_ptr(entry.pw_name)
                .to_string_lossy()
                .trim()
                .to_string();
            return (!name.is_empty()).then_some(name);
        }
    }
}

/// The name of the account this process runs as, asked of Windows itself.
#[cfg(windows)]
pub fn account_name() -> Option<String> {
    use windows_sys::Win32::System::WindowsProgramming::GetUserNameW;
    // UNLEN + 1.
    let mut buf = vec![0u16; 257];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` holds `len` UTF-16 units and lives past the call;
    // on success `len` is the count written, its terminating NUL included.
    let ok = unsafe { GetUserNameW(buf.as_mut_ptr(), &mut len) };
    if ok == 0 || len == 0 {
        return None;
    }
    let name = String::from_utf16_lossy(&buf[..(len as usize - 1).min(buf.len())])
        .trim()
        .to_string();
    (!name.is_empty()).then_some(name)
}

#[cfg(not(any(unix, windows)))]
pub fn account_name() -> Option<String> {
    None
}

/// `value` with every string in it through the gate, keys included: a body
/// holds nothing a change record would not show. A string that cannot be
/// made safe is kept as the mark alone. An array of strings is a list of
/// lines, such as a change's commands, and is gated as lines typed one at a
/// time ([`redact::gate_lines`]), so a key spread across them is found.
pub fn gated(value: Value, secrets: &redact::Secrets) -> Value {
    let text = |s: &str| redact::gate(s, secrets).unwrap_or_else(|_| redact::MARK.to_string());
    match value {
        Value::String(s) => Value::String(text(&s)),
        Value::Array(a) if a.len() > 1 && a.iter().all(Value::is_string) => {
            let lines: Vec<&str> = a.iter().filter_map(Value::as_str).collect();
            Value::Array(
                redact::gate_lines(&lines, secrets)
                    .into_iter()
                    .map(|l| Value::String(l.unwrap_or_else(|_| redact::MARK.to_string())))
                    .collect(),
            )
        }
        Value::Array(a) => Value::Array(a.into_iter().map(|v| gated(v, secrets)).collect()),
        Value::Object(m) => Value::Object(
            m.into_iter()
                .map(|(k, v)| (text(&k), gated(v, secrets)))
                .collect(),
        ),
        other => other,
    }
}

/// The SHA-256 and length of a text, for a record that keeps neither the
/// text nor anything it could be read back from. Only of text that has
/// been through the gate.
pub fn digest(text: &str) -> Value {
    json!({ "sha256": sha256_hex(text.as_bytes()), "length": text.len() })
}

/// Appends one record to the chain of `project_id`, or to the
/// application's where there is none, with its body through [`gated`]
/// first. Takes the database's lock for the append alone; every 500th
/// record is then followed by a signed checkpoint of its chain. An error says
/// why nothing was appended; the caller decides what that stops.
pub fn note(
    state: &AppState,
    secrets: &redact::Secrets,
    project_id: Option<&str>,
    kind: &str,
    actor: &str,
    body: Value,
) -> Result<Appended, String> {
    let chain = project_id
        .map(project_chain)
        .unwrap_or_else(|| APP_CHAIN.to_string());
    let record = Record {
        at_ms: now_ms(),
        kind: kind.to_string(),
        project_id: project_id.map(str::to_string),
        actor: actor.to_string(),
        body: gated(body, secrets),
    };
    let appended = {
        let conn = state
            .db
            .lock()
            .map_err(|_| "the database could not be opened for writing".to_string())?;
        append(&conn, &chain, &record)
            .map_err(|e| format!("the ledger could not record {kind}: {e}"))?
    };
    super::ledger_sign::after_append(state, &chain, appended.seq);
    super::forward::wake();
    Ok(appended)
}

/// [`note`] where a failure stops nothing: it is written to the
/// application's log.
pub fn note_logged(
    state: &AppState,
    secrets: &redact::Secrets,
    project_id: Option<&str>,
    kind: &str,
    actor: &str,
    body: Value,
) -> Option<Appended> {
    match note(state, secrets, project_id, kind, actor, body) {
        Ok(a) => Some(a),
        Err(e) => {
            crate::applog::warn("ledger", &e);
            None
        }
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Every record of a chain, oldest first: its kind and its body as kept.
/// What the tests read a chain back with; the window reads it through
/// verification and the exports.
#[cfg(test)]
pub fn records(
    conn: &Connection,
    chain: &str,
) -> rusqlite::Result<Vec<(i64, String, String, Value)>> {
    let mut q = conn.prepare("SELECT l.seq, l.kind, l.actor, b.body FROM ledger l LEFT JOIN ledger_body b ON b.chain = l.chain AND b.seq = l.seq WHERE l.chain = ?1 ORDER BY l.seq")?;
    let rows = q.query_map(params![chain], |r| {
        let body: Option<String> = r.get(3)?;
        Ok((
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            body.and_then(|b| serde_json::from_str(&b).ok())
                .unwrap_or(Value::Null),
        ))
    })?;
    rows.collect()
}

/// Erases the bodies of records `from_seq..=to_seq` of a chain that are not
/// erased already, under a permit that lasts only this call, and appends an
/// `erased` record saying which and why. The hashes stay, so the chain still
/// verifies. The body of an `erased` record is never erased: it is what
/// shows which bodies were; nor is a pruning's anchor, which says where the
/// chain starts. Returns the `erased` record, or `None` when the range held
/// no body to erase.
pub fn erase(
    conn: &Connection,
    chain: &str,
    from_seq: i64,
    to_seq: i64,
    reason: &str,
    at_ms: i64,
    actor: &str,
) -> rusqlite::Result<Option<Appended>> {
    in_transaction(conn, || {
        const ERASABLE: &str = "chain = ?1 AND seq BETWEEN ?2 AND ?3 AND erased IS NULL
             AND NOT EXISTS (SELECT 1 FROM ledger l WHERE l.chain = ledger_body.chain AND l.seq = ledger_body.seq AND l.kind IN ('erased', 'pruned'))";
        let seqs: Vec<i64> = {
            let mut q = conn.prepare(&format!(
                "SELECT seq FROM ledger_body WHERE {ERASABLE} ORDER BY seq"
            ))?;
            let rows = q.query_map(params![chain, from_seq, to_seq], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        under_permit(conn, chain, from_seq, to_seq, Permit::Erase, at_ms, || {
            conn.execute(
                &format!("UPDATE ledger_body SET body = '', erased = ?4 WHERE {ERASABLE}"),
                params![chain, from_seq, to_seq, reason],
            )
        })?;
        if seqs.is_empty() {
            return Ok(None);
        }
        let project_id: Option<String> = conn
            .query_row(
                "SELECT project_id FROM ledger WHERE chain = ?1 AND seq = ?2",
                params![chain, seqs[0]],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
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

/// Removes records `from_seq..=to_seq` of a chain, with their bodies, in one
/// statement under a permit that lasts only this call: a permit is granted,
/// used by that statement and removed again in one transaction, whether the
/// statement matched every record of the range, some or none. Returns how
/// many records were removed. Nothing in the app removes records but a
/// pruning; the tests use this to make the gaps verification must find.
#[cfg(test)]
pub fn remove(
    conn: &Connection,
    chain: &str,
    from_seq: i64,
    to_seq: i64,
    at_ms: i64,
) -> rusqlite::Result<usize> {
    in_transaction(conn, || {
        under_permit(conn, chain, from_seq, to_seq, Permit::Delete, at_ms, || {
            conn.execute(
                "DELETE FROM ledger WHERE chain = ?1 AND seq BETWEEN ?2 AND ?3",
                params![chain, from_seq, to_seq],
            )
        })
    })
}

/// Where a chain starts: the first record it should hold and the hash that
/// record links to. A chain never pruned starts at 1 from [`GENESIS`]; a
/// pruned one where its newest anchor says. `None` for the anchor when
/// there is none; an anchor whose body cannot be read says nothing, and the
/// chain is read from 1.
fn start_of(conn: &Connection, chain: &str) -> rusqlite::Result<(i64, String, Option<i64>)> {
    let anchor: Option<(i64, Option<String>)> = conn
        .query_row(
            "SELECT l.seq, b.body FROM ledger l LEFT JOIN ledger_body b ON b.chain = l.chain AND b.seq = l.seq
             WHERE l.chain = ?1 AND l.kind = ?2 ORDER BY l.seq DESC LIMIT 1",
            params![chain, PRUNED_KIND],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((anchor_seq, body)) = anchor else {
        return Ok((1, GENESIS.to_string(), None));
    };
    let body: Value = body
        .and_then(|b| serde_json::from_str(&b).ok())
        .unwrap_or(Value::Null);
    match (
        body.get("below").and_then(Value::as_i64),
        body.get("link").and_then(Value::as_str),
    ) {
        // An anchor names a start at or before itself.
        (Some(below), Some(link)) if below >= 1 && below <= anchor_seq => {
            Ok((below, link.to_string(), Some(anchor_seq)))
        }
        _ => Ok((1, GENESIS.to_string(), Some(anchor_seq))),
    }
}

/// Removes, by age only, the records of a chain older than `cutoff_ms`:
/// from the chain's start up to the first record that is not older, and
/// never `keep_from` or after it. Then appends an anchor saying which went
/// and what the first record kept links to, so the chain still verifies,
/// with the gap reported. All in one transaction. Returns the anchor, or
/// `None` when nothing was old enough to go. A chain is never cut to fit a
/// size: what is younger than the cutoff stays, whatever is older than it
/// after it.
pub fn prune(
    conn: &Connection,
    chain: &str,
    cutoff_ms: i64,
    at_ms: i64,
    keep_from: Option<i64>,
) -> rusqlite::Result<Option<Appended>> {
    in_transaction(conn, || {
        let (start, _, _) = start_of(conn, chain)?;
        let head: Option<(i64, String)> = conn
            .query_row(
                "SELECT seq, hash FROM ledger WHERE chain = ?1 ORDER BY seq DESC LIMIT 1",
                params![chain],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((head_seq, head_hash)) = head else {
            return Ok(None);
        };
        let first_young: Option<i64> = conn.query_row(
            "SELECT min(seq) FROM ledger WHERE chain = ?1 AND seq >= ?2 AND at_ms >= ?3",
            params![chain, start, cutoff_ms],
            |r| r.get(0),
        )?;
        let mut below = first_young.unwrap_or(head_seq + 1);
        if let Some(keep) = keep_from {
            below = below.min(keep);
        }
        if below <= start {
            return Ok(None);
        }
        // What the first record kept links to: the anchor's own link when
        // every record goes.
        let link: String = if below > head_seq {
            head_hash.clone()
        } else {
            conn.query_row(
                "SELECT prev_hash FROM ledger WHERE chain = ?1 AND seq = ?2",
                params![chain, below],
                |r| r.get(0),
            )?
        };
        let removed: i64 = conn.query_row(
            "SELECT count(*) FROM ledger WHERE chain = ?1 AND seq BETWEEN ?2 AND ?3",
            params![chain, start, below - 1],
            |r| r.get(0),
        )?;
        let record = Record {
            at_ms,
            kind: PRUNED_KIND.to_string(),
            project_id: chain.strip_prefix("project:").map(str::to_string),
            actor: CORELENS.to_string(),
            body: json!({
                "below": below,
                "from": start,
                "removed": removed,
                "cutoffMs": cutoff_ms,
                "link": link,
                "head": { "seq": head_seq, "hash": head_hash },
            }),
        };
        // The anchor first, after the head, so it keeps the chain's
        // numbering even when every record before it goes.
        let anchor = append_now(conn, chain, &record)?;
        under_permit(conn, chain, start, below - 1, Permit::Delete, at_ms, || {
            conn.execute(
                "DELETE FROM ledger WHERE chain = ?1 AND seq BETWEEN ?2 AND ?3",
                params![chain, start, below - 1],
            )
        })?;
        Ok(Some(anchor))
    })
}

/// What deleting a project leaves in its chain: every record, with every
/// body erased that may be (an erasure's own body and a pruning's anchor,
/// which hold only numbers, hashes and a reason, stay), and on the
/// application's chain a tombstone naming the chain, how many records it
/// holds and its last record's number and hash, with who deleted it. One
/// transaction. `None` when the project has no chain.
pub fn forget_project(
    conn: &Connection,
    project_id: &str,
    at_ms: i64,
) -> rusqlite::Result<Option<Appended>> {
    let chain = project_chain(project_id);
    in_transaction(conn, || {
        let last: Option<i64> = conn.query_row(
            "SELECT max(seq) FROM ledger WHERE chain = ?1",
            params![chain],
            |r| r.get(0),
        )?;
        let Some(last) = last else { return Ok(None) };
        let erasure = erase(conn, &chain, 1, last, DELETED_REASON, at_ms, ENGINEER)?;
        let erased: i64 = conn.query_row(
            "SELECT count(*) FROM ledger_body WHERE chain = ?1 AND erased IS NOT NULL",
            params![chain],
            |r| r.get(0),
        )?;
        let records: i64 = conn.query_row(
            "SELECT count(*) FROM ledger WHERE chain = ?1",
            params![chain],
            |r| r.get(0),
        )?;
        let (head_seq, head_hash): (i64, String) = conn.query_row(
            "SELECT seq, hash FROM ledger WHERE chain = ?1 ORDER BY seq DESC LIMIT 1",
            params![chain],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let record = Record {
            at_ms,
            kind: DELETED_KIND.to_string(),
            project_id: None,
            actor: ENGINEER.to_string(),
            body: json!({
                "chain": chain,
                "records": records,
                "erasedBodies": erased,
                "erasure": erasure.map(|e| e.seq),
                "head": { "seq": head_seq, "hash": head_hash },
                "osAccount": os_account(),
            }),
        };
        append_now(conn, APP_CHAIN, &record).map(Some)
    })
}

/// Erases the bodies of the application chain's records that name a
/// workspace (a workspace's login used where none of its projects was
/// open), as the workspace is deleted: the device and the login's label do
/// not outlive the customer's workspace. Their numbers and hashes stay,
/// with one `erased` record naming them and the reason, so the chain still
/// verifies. Returns that record, or `None` when no body named it.
pub fn forget_workspace(
    conn: &Connection,
    workspace_id: &str,
    at_ms: i64,
) -> rusqlite::Result<Option<Appended>> {
    in_transaction(conn, || {
        const ERASABLE: &str = "chain = ?1 AND erased IS NULL
             AND NOT EXISTS (SELECT 1 FROM ledger l WHERE l.chain = ledger_body.chain AND l.seq = ledger_body.seq AND l.kind IN ('erased', 'pruned'))";
        let seqs: Vec<i64> = {
            let mut q = conn.prepare(&format!(
                "SELECT seq, body FROM ledger_body WHERE {ERASABLE} ORDER BY seq"
            ))?;
            let rows = q.query_map(params![APP_CHAIN], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })?;
            let mut seqs = Vec::new();
            for row in rows {
                let (seq, body) = row?;
                let named = serde_json::from_str::<Value>(&body).ok().is_some_and(|b| {
                    b.get("workspace").and_then(Value::as_str) == Some(workspace_id)
                });
                if named {
                    seqs.push(seq);
                }
            }
            seqs
        };
        let (Some(&first), Some(&last)) = (seqs.first(), seqs.last()) else {
            return Ok(None);
        };
        under_permit(conn, APP_CHAIN, first, last, Permit::Erase, at_ms, || {
            let mut q = conn.prepare(&format!(
                "UPDATE ledger_body SET body = '', erased = ?3 WHERE {ERASABLE} AND seq = ?2"
            ))?;
            for seq in &seqs {
                q.execute(params![APP_CHAIN, seq, WORKSPACE_DELETED_REASON])?;
            }
            Ok(())
        })?;
        let record = Record {
            at_ms,
            kind: ERASED_KIND.to_string(),
            project_id: None,
            actor: ENGINEER.to_string(),
            body: serde_json::json!({ "seqs": seqs, "reason": WORKSPACE_DELETED_REASON }),
        };
        append_now(conn, APP_CHAIN, &record).map(Some)
    })
}

/// What a permit allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Permit {
    Delete,
    Erase,
}

/// Runs `f` with a permit for `from_seq..=to_seq` of a chain and removes the
/// permit by its id afterwards, so it outlives nothing. The caller holds a
/// transaction, so an error inside `f` takes the permit back with it.
fn under_permit<T>(
    conn: &Connection,
    chain: &str,
    from_seq: i64,
    to_seq: i64,
    action: Permit,
    at_ms: i64,
    f: impl FnOnce() -> rusqlite::Result<T>,
) -> rusqlite::Result<T> {
    let permit = grant(conn, chain, from_seq, to_seq, action, at_ms)?;
    let out = f()?;
    conn.execute("DELETE FROM ledger_permit WHERE id = ?1", params![permit])?;
    Ok(out)
}

/// Writes a permit row. Only [`under_permit`] calls it outside the tests,
/// which is what keeps a permit from outliving the call that wanted it.
fn grant(
    conn: &Connection,
    chain: &str,
    from_seq: i64,
    to_seq: i64,
    action: Permit,
    at_ms: i64,
) -> rusqlite::Result<i64> {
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
    /// The body is marked erased, but no later `erased` record of the chain
    /// names it with that reason: it was not erased by an erasure.
    ErasedUnrecorded,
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
    /// The gap a pruning left at the chain's start, as its anchor declares
    /// it; `None` for a chain never pruned.
    pub pruned: Option<Pruned>,
}

/// Records removed from a chain's start by a pruning, as the newest anchor
/// declares them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pruned {
    /// The first record kept: every record below it was removed.
    pub below: i64,
    /// The anchor that says so.
    pub anchor_seq: i64,
    /// When the pruning ran.
    pub at_ms: i64,
    /// Records older than this were the ones removed.
    pub cutoff_ms: i64,
    /// How many records that pruning removed.
    pub removed: i64,
}

impl Verification {
    pub fn ok(&self) -> bool {
        self.broken.is_none()
    }

    /// The number of the first record the chain was read from: 1, or the
    /// first one a pruning kept.
    pub fn start(&self) -> i64 {
        self.pruned.as_ref().map(|p| p.below).unwrap_or(1)
    }

    /// The number of the last record read before the first break, or of
    /// the chain's last record; one less than [`Self::start`] when none was.
    pub fn read_to(&self) -> i64 {
        self.start() + self.checked - 1
    }
}

/// Reads a chain from its first record and reports the first one that does
/// not verify, with every body that was erased. An erased body must be the
/// empty text and be named, with its reason, by an `erased` record later in
/// the chain. A pruned chain is read from the first record its newest
/// anchor says was kept, linking to the hash the anchor names; the anchor
/// is read with the rest, so one altered is reported, and the gap is
/// reported with it. Records cut off the end of a chain leave what remains
/// a valid chain: this cannot see them, nor whether an anchor was appended
/// by someone holding the file. Signed checkpoints show both.
pub fn verify(conn: &Connection, chain: &str) -> rusqlite::Result<Verification> {
    let (start, link, anchor) = start_of(conn, chain)?;
    let withheld = withheld_of(conn, chain)?;
    let mut q = conn.prepare(
        "SELECT l.chain, l.seq, l.at_ms, l.kind, l.project_id, l.actor, l.body_hash, l.prev_hash, l.hash, b.body, b.erased, b.seq IS NOT NULL
         FROM ledger l LEFT JOIN ledger_body b ON b.chain = l.chain AND b.seq = l.seq
         WHERE l.chain = ?1 ORDER BY l.seq",
    )?;
    // Every record of the chain is read, those numbered before its start
    // too: one there was put back or added, and is reported as altered.
    let mut rows = q.query(params![chain])?;
    let mut expected = start;
    let mut prev = link;
    // What the anchor says, once its record is read and its body's hash
    // checked.
    let mut pruned: Option<Pruned> = None;
    let mut checked = 0i64;
    let mut broken = None;
    // Bodies marked erased, and the (seq, reason) pairs the chain's `erased`
    // records name for a record before their own.
    let mut marked: Vec<(i64, String)> = Vec::new();
    let mut named: std::collections::HashSet<(i64, String)> = std::collections::HashSet::new();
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
            // A body left out of an export on purpose is listed as such
            // there; anywhere else a missing body is a break.
            (!withheld.contains(&row.seq)).then_some(Break::BodyMissing)
        } else if match &erased {
            Some(_) => body.as_deref() != Some(""),
            None => sha256_hex(body.as_deref().unwrap_or_default().as_bytes()) != row.body_hash,
        } {
            Some(Break::BodyAltered)
        } else {
            None
        };
        if let Some(reason) = reason {
            broken = Some(Broken { seq: at, reason });
            break;
        }
        if start > 1 && Some(row.seq) == anchor && erased.is_none() {
            let a: Value =
                serde_json::from_str(body.as_deref().unwrap_or_default()).unwrap_or(Value::Null);
            pruned = Some(Pruned {
                below: start,
                anchor_seq: row.seq,
                at_ms: row.at_ms,
                cutoff_ms: a
                    .get("cutoffMs")
                    .and_then(Value::as_i64)
                    .unwrap_or_default(),
                removed: a.get("removed").and_then(Value::as_i64).unwrap_or_default(),
            });
        }
        match erased {
            Some(why) => marked.push((row.seq, why)),
            None if row.kind == ERASED_KIND => {
                // The body's hash was checked above, so what it names is
                // what was recorded.
                let erasure: Value = serde_json::from_str(body.as_deref().unwrap_or_default())
                    .unwrap_or(Value::Null);
                if let (Some(seqs), Some(why)) = (
                    erasure.get("seqs").and_then(Value::as_array),
                    erasure.get("reason").and_then(Value::as_str),
                ) {
                    named.extend(
                        seqs.iter()
                            .filter_map(Value::as_i64)
                            .filter(|&n| n < row.seq)
                            .map(|n| (n, why.to_string())),
                    );
                }
            }
            None => {}
        }
        checked += 1;
        expected += 1;
        prev = row.hash;
    }
    // Only a chain read to its end has had every `erased` record seen.
    if broken.is_none() {
        if let Some((seq, _)) = marked.into_iter().find(|m| !named.contains(m)) {
            broken = Some(Broken {
                seq,
                reason: Break::ErasedUnrecorded,
            });
            checked = seq - start;
        }
    }
    // A chain read from where an anchor says it starts is only as good as
    // that anchor: if the anchor was not read, the gap is not declared, and
    // the chain is reported missing its first record.
    if start > 1 && pruned.is_none() && broken.is_none() {
        broken = Some(Broken {
            seq: 1,
            reason: Break::Missing,
        });
        checked = 0;
    }
    let head = (broken.is_none() && checked > 0).then(|| (expected - 1, prev));
    let mut q = conn.prepare("SELECT seq, erased FROM ledger_body WHERE chain = ?1 AND seq >= ?2 AND erased IS NOT NULL ORDER BY seq")?;
    let erased = q
        .query_map(params![chain, start], |r| {
            Ok(ErasedBody {
                seq: r.get(0)?,
                reason: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Verification {
        chain: chain.to_string(),
        checked,
        head,
        broken,
        erased,
        pruned,
    })
}

/// The temporary table an export is read into when some of its records
/// came without their body: those of another workspace in a workspace's
/// export, whose content was left out and whose hashes were kept, and
/// those whose content was shown with another workspace's names replaced.
/// It is made only on the connection that reads such an export, never in
/// the application's own database, where a missing body is always a break.
pub const WITHHELD_TABLE: &str = "ledger_withheld";

/// Makes [`WITHHELD_TABLE`] on a connection that reads an export.
pub fn withheld_table(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch("CREATE TEMP TABLE IF NOT EXISTS ledger_withheld (chain TEXT NOT NULL, seq INTEGER NOT NULL, PRIMARY KEY (chain, seq));")
}

/// The records of a chain whose body an export left out on purpose; none
/// where the connection has no such table.
fn withheld_of(conn: &Connection, chain: &str) -> rusqlite::Result<std::collections::HashSet<i64>> {
    let made: i64 = conn.query_row(
        "SELECT count(*) FROM sqlite_temp_master WHERE type = 'table' AND name = ?1",
        params![WITHHELD_TABLE],
        |r| r.get(0),
    )?;
    if made == 0 {
        return Ok(Default::default());
    }
    let mut q = conn.prepare("SELECT seq FROM temp.ledger_withheld WHERE chain = ?1")?;
    let seqs = q
        .query_map(params![chain], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(seqs)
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
fn in_transaction<T>(
    conn: &Connection,
    f: impl FnOnce() -> rusqlite::Result<T>,
) -> rusqlite::Result<T> {
    let outer = !conn.is_autocommit();
    conn.execute_batch(if outer {
        "SAVEPOINT ledger_write"
    } else {
        "BEGIN IMMEDIATE"
    })?;
    match f() {
        Ok(v) => {
            conn.execute_batch(if outer {
                "RELEASE ledger_write"
            } else {
                "COMMIT"
            })?;
            Ok(v)
        }
        Err(e) => {
            let _ = conn.execute_batch(if outer {
                "ROLLBACK TO ledger_write; RELEASE ledger_write"
            } else {
                "ROLLBACK"
            });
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
        Record {
            at_ms: 1_000 + n,
            kind: "note".into(),
            project_id: Some("p1".into()),
            actor: "tester".into(),
            body: json!({ "n": n, "text": format!("record {n}") }),
        }
    }

    fn fill(c: &Connection, chain: &str, n: i64) {
        for i in 1..=n {
            append(c, chain, &rec(i)).unwrap();
        }
    }

    fn drop_triggers(c: &Connection) {
        c.execute_batch(
            "DROP TRIGGER ledger_no_update; DROP TRIGGER ledger_insert_new; DROP TRIGGER ledger_delete_needs_permit; DROP TRIGGER ledger_delete_takes_body;
             DROP TRIGGER ledger_body_insert_new; DROP TRIGGER ledger_body_erased_under_permit; DROP TRIGGER ledger_body_delete_with_record;",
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
        assert_eq!(
            canonical(&v),
            r#"{"A":true,"a":{"y":null,"z":[3,1,2]},"b":1}"#
        );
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
        assert_eq!(
            canonical(&s),
            "\"quote \\\" back \\\\ tab \\t nl \\n bell \\u0007 café ✓\""
        );
        assert_eq!(canonical(&json!([])), "[]");
        assert_eq!(canonical(&json!({})), "{}");
        assert_eq!(
            canonical(&json!([-7, 0, 9_007_199_254_740_993_i64, 1.5, false])),
            "[-7,0,9007199254740993,1.5,false]"
        );
    }

    #[test]
    fn hashes_are_sha256_in_lower_case_hex() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn a_record_hash_is_fixed_by_its_fields() {
        let c = db();
        let a = append(
            &c,
            APP_CHAIN,
            &Record {
                at_ms: 5,
                kind: "k".into(),
                project_id: None,
                actor: "app".into(),
                body: json!({ "x": 1 }),
            },
        )
        .unwrap();
        assert_eq!(a.seq, 1);
        let body_hash = sha256_hex(br#"{"x":1}"#);
        let fields = format!(
            r#"{{"actor":"app","atMs":5,"bodyHash":"{body_hash}","chain":"app","kind":"k","prevHash":"{GENESIS}","projectId":null,"seq":1}}"#
        );
        assert_eq!(a.hash, sha256_hex(fields.as_bytes()));
        let stored: String = c
            .query_row(
                "SELECT body FROM ledger_body WHERE chain = 'app' AND seq = 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stored, r#"{"x":1}"#);
    }

    #[test]
    fn ten_thousand_appends_verify() {
        let c = db();
        fill(&c, "project:p1", 10_000);
        let v = verify(&c, "project:p1").unwrap();
        assert!(v.ok(), "{v:?}");
        assert_eq!(v.checked, 10_000);
        let last: String = c
            .query_row(
                "SELECT hash FROM ledger WHERE chain = 'project:p1' AND seq = 10000",
                [],
                |r| r.get(0),
            )
            .unwrap();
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
        c.execute(
            "INSERT INTO ledger_body (chain, seq, body) VALUES ('app', 3, 'stray')",
            [],
        )
        .unwrap();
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
        refused(c.execute(
            "UPDATE ledger_body SET body = '{\"forged\":1}', erased = 'x' WHERE seq = 2",
            [],
        ));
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
        assert_eq!(remove(&c, APP_CHAIN, 6, 6, 0).unwrap(), 1);
        assert_eq!(
            count(&c, "SELECT count(*) FROM ledger_body WHERE seq = 6"),
            0,
            "the body went with it"
        );
        assert_eq!(
            count(&c, "SELECT count(*) FROM ledger_permit"),
            0,
            "the permit is used up"
        );
        // A second delete is refused.
        refused(c.execute("DELETE FROM ledger WHERE chain = 'app' AND seq = 5", []));

        // A range is removed in one statement, and its permit goes with it.
        assert_eq!(remove(&c, APP_CHAIN, 3, 4, 0).unwrap(), 2);
        assert_eq!(count(&c, "SELECT count(*) FROM ledger_permit"), 0);
        refused(c.execute("DELETE FROM ledger WHERE chain = 'app' AND seq = 2", []));
        let left: Vec<i64> = c
            .prepare("SELECT seq FROM ledger ORDER BY seq")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(left, vec![1, 2, 5]);
    }

    #[test]
    fn an_edited_row_is_reported_at_its_seq() {
        let c = db();
        fill(&c, APP_CHAIN, 10);
        drop_triggers(&c);
        c.execute(
            "UPDATE ledger SET actor = 'someone else' WHERE chain = 'app' AND seq = 4",
            [],
        )
        .unwrap();
        let v = verify(&c, APP_CHAIN).unwrap();
        assert_eq!(
            v.broken,
            Some(Broken {
                seq: 4,
                reason: Break::Altered
            })
        );
        assert_eq!((v.checked, v.head), (3, None));
    }

    #[test]
    fn an_edited_body_is_reported_at_its_seq() {
        let c = db();
        fill(&c, APP_CHAIN, 10);
        drop_triggers(&c);
        c.execute("UPDATE ledger_body SET body = '{\"n\":7,\"text\":\"something else\"}' WHERE chain = 'app' AND seq = 7", []).unwrap();
        assert_eq!(
            verify(&c, APP_CHAIN).unwrap().broken,
            Some(Broken {
                seq: 7,
                reason: Break::BodyAltered
            })
        );
        // A body that is simply gone is reported as such.
        c.execute(
            "DELETE FROM ledger_body WHERE chain = 'app' AND seq = 2",
            [],
        )
        .unwrap();
        assert_eq!(
            verify(&c, APP_CHAIN).unwrap().broken,
            Some(Broken {
                seq: 2,
                reason: Break::BodyMissing
            })
        );
    }

    #[test]
    fn a_deleted_middle_row_is_reported_at_its_seq() {
        let c = db();
        fill(&c, APP_CHAIN, 10);
        drop_triggers(&c);
        c.execute("DELETE FROM ledger WHERE chain = 'app' AND seq = 5", [])
            .unwrap();
        assert_eq!(
            verify(&c, APP_CHAIN).unwrap().broken,
            Some(Broken {
                seq: 5,
                reason: Break::Missing
            })
        );
        // Renumbering the rest to close the gap is caught too.
        for s in 6..=10 {
            c.execute(
                "UPDATE ledger SET seq = seq - 1 WHERE chain = 'app' AND seq = ?1",
                params![s],
            )
            .unwrap();
        }
        assert_eq!(
            verify(&c, APP_CHAIN).unwrap().broken,
            Some(Broken {
                seq: 5,
                reason: Break::Altered
            })
        );
    }

    #[test]
    fn the_first_record_removed_is_reported() {
        let c = db();
        fill(&c, APP_CHAIN, 4);
        remove(&c, APP_CHAIN, 1, 1, 0).unwrap();
        assert_eq!(
            verify(&c, APP_CHAIN).unwrap().broken,
            Some(Broken {
                seq: 1,
                reason: Break::Missing
            })
        );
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
        assert_eq!(
            verify(&c, APP_CHAIN).unwrap().broken,
            Some(Broken {
                seq: 6,
                reason: Break::Altered
            })
        );
    }

    #[test]
    fn a_record_rehashed_out_of_order_is_reported_as_unlinked() {
        let c = db();
        fill(&c, APP_CHAIN, 5);
        drop_triggers(&c);
        // Row 4 rebuilt, its own hash correct, but linked to row 2 instead
        // of row 3: the order was changed.
        let h2: String = c
            .query_row(
                "SELECT hash FROM ledger WHERE chain = 'app' AND seq = 2",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let (at_ms, kind, project_id, actor, body_hash): (i64, String, Option<String>, String, String) = c
            .query_row("SELECT at_ms, kind, project_id, actor, body_hash FROM ledger WHERE chain = 'app' AND seq = 4", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
            .unwrap();
        let row = Row {
            chain: APP_CHAIN.into(),
            seq: 4,
            at_ms,
            kind,
            project_id,
            actor,
            body_hash,
            prev_hash: h2.clone(),
            hash: String::new(),
        };
        c.execute(
            "UPDATE ledger SET prev_hash = ?1, hash = ?2 WHERE chain = 'app' AND seq = 4",
            params![h2, row.computed_hash()],
        )
        .unwrap();
        assert_eq!(
            verify(&c, APP_CHAIN).unwrap().broken,
            Some(Broken {
                seq: 4,
                reason: Break::Unlinked
            })
        );
    }

    #[test]
    fn an_erased_body_verifies_and_is_listed_as_erased() {
        let c = db();
        fill(&c, "project:p1", 5);
        let e = erase(&c, "project:p1", 2, 3, "held a secret", 9_000, "app")
            .unwrap()
            .expect("an erased record");
        assert_eq!(e.seq, 6);
        let v = verify(&c, "project:p1").unwrap();
        assert!(v.ok(), "{v:?}");
        assert_eq!(v.checked, 6);
        assert_eq!(
            v.erased,
            vec![
                ErasedBody {
                    seq: 2,
                    reason: "held a secret".into()
                },
                ErasedBody {
                    seq: 3,
                    reason: "held a secret".into()
                }
            ]
        );
        assert_eq!(
            count(
                &c,
                "SELECT count(*) FROM ledger_body WHERE seq IN (2, 3) AND body = ''"
            ),
            2
        );
        let (kind, body): (String, String) = c.query_row("SELECT l.kind, b.body FROM ledger l JOIN ledger_body b USING (chain, seq) WHERE l.chain = 'project:p1' AND l.seq = 6", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(kind, ERASED_KIND);
        assert_eq!(body, r#"{"reason":"held a secret","seqs":[2,3]}"#);
        assert_eq!(
            count(&c, "SELECT count(*) FROM ledger_permit"),
            0,
            "the permit is used up"
        );
        // A body is erased once; erasing it again finds nothing.
        assert_eq!(
            erase(&c, "project:p1", 2, 2, "again", 9_001, "app").unwrap(),
            None
        );
        // The erased record's own body says which bodies were erased, and is
        // never erased itself.
        assert_eq!(
            erase(&c, "project:p1", 6, 6, "again", 9_001, "app").unwrap(),
            None
        );
        grant(&c, "project:p1", 6, 6, Permit::Erase, 0).unwrap();
        refused(c.execute("UPDATE ledger_body SET body = '', erased = 'again' WHERE chain = 'project:p1' AND seq = 6", []));
        c.execute("DELETE FROM ledger_permit", []).unwrap();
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
        assert_eq!(remove(&c, APP_CHAIN, 6, 8, 0).unwrap(), 3);
        let v = verify(&c, APP_CHAIN).unwrap();
        assert!(v.ok(), "undetectable without a checkpoint: {v:?}");
        assert_eq!(v.checked, 5);
    }

    #[test]
    fn a_replace_overwrites_neither_a_record_nor_a_body() {
        let c = db();
        fill(&c, APP_CHAIN, 3);
        let body2: String = c
            .query_row(
                "SELECT body FROM ledger_body WHERE chain = 'app' AND seq = 2",
                [],
                |r| r.get(0),
            )
            .unwrap();
        for sql in [
            "INSERT OR REPLACE INTO ledger_body (chain, seq, body) VALUES ('app', 2, 'forged')",
            "REPLACE INTO ledger_body (chain, seq, body, erased) VALUES ('app', 3, '', 'x')",
            "INSERT OR REPLACE INTO ledger SELECT chain, seq, at_ms, 'forged', project_id, actor, body_hash, prev_hash, hash FROM ledger WHERE chain = 'app' AND seq = 3",
            "REPLACE INTO ledger SELECT chain, seq, at_ms, kind, project_id, 'someone else', body_hash, prev_hash, hash FROM ledger WHERE chain = 'app' AND seq = 2",
        ] {
            let e = refused(c.execute(sql, []));
            assert!(e.contains("ledger"), "{sql}: {e}");
        }
        // Not under a permit either.
        grant(&c, APP_CHAIN, 1, 3, Permit::Delete, 0).unwrap();
        grant(&c, APP_CHAIN, 1, 3, Permit::Erase, 0).unwrap();
        refused(c.execute(
            "REPLACE INTO ledger_body (chain, seq, body, erased) VALUES ('app', 2, '', 'x')",
            [],
        ));
        refused(c.execute("INSERT OR REPLACE INTO ledger SELECT chain, seq, at_ms, 'forged', project_id, actor, body_hash, prev_hash, hash FROM ledger WHERE chain = 'app' AND seq = 1", []));
        c.execute("DELETE FROM ledger_permit", []).unwrap();
        // A body is never written as erased: only an erasure marks it.
        refused(c.execute(
            "INSERT INTO ledger_body (chain, seq, body, erased) VALUES ('app', 4, '', 'x')",
            [],
        ));
        let kept: String = c
            .query_row(
                "SELECT body FROM ledger_body WHERE chain = 'app' AND seq = 2",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kept, body2);
        let v = verify(&c, APP_CHAIN).unwrap();
        assert!(v.ok() && v.erased.is_empty(), "{v:?}");
        assert_eq!(
            count(
                &c,
                "SELECT count(*) FROM ledger WHERE kind = 'forged' OR actor = 'someone else'"
            ),
            0
        );
    }

    #[test]
    fn a_body_marked_erased_verifies_only_when_empty_and_named_by_an_erased_record() {
        let c = db();
        fill(&c, APP_CHAIN, 4);
        drop_triggers(&c);
        // Marked erased with no erased record in the chain.
        c.execute(
            "UPDATE ledger_body SET body = '', erased = 'x' WHERE chain = 'app' AND seq = 3",
            [],
        )
        .unwrap();
        let v = verify(&c, APP_CHAIN).unwrap();
        assert_eq!(v.broken.as_ref().map(|b| b.seq), Some(3), "{v:?}");
        assert_eq!(v.broken.unwrap().reason, Break::ErasedUnrecorded);
        assert_eq!((v.checked, v.head), (2, None));

        let c = db();
        fill(&c, APP_CHAIN, 4);
        let body2: String = c
            .query_row(
                "SELECT body FROM ledger_body WHERE chain = 'app' AND seq = 2",
                [],
                |r| r.get(0),
            )
            .unwrap();
        erase(&c, APP_CHAIN, 2, 2, "held a secret", 9_000, "app")
            .unwrap()
            .unwrap();
        assert!(verify(&c, APP_CHAIN).unwrap().ok());
        drop_triggers(&c);
        // Marked erased, but with a body other than the empty text.
        c.execute(
            "UPDATE ledger_body SET body = '{\"anything\":1}' WHERE chain = 'app' AND seq = 2",
            [],
        )
        .unwrap();
        assert_eq!(
            verify(&c, APP_CHAIN).unwrap().broken,
            Some(Broken {
                seq: 2,
                reason: Break::BodyAltered
            })
        );
        c.execute(
            "UPDATE ledger_body SET body = ?1 WHERE chain = 'app' AND seq = 2",
            params![body2],
        )
        .unwrap();
        assert_eq!(
            verify(&c, APP_CHAIN).unwrap().broken,
            Some(Broken {
                seq: 2,
                reason: Break::BodyAltered
            })
        );
        // Erased properly, but a further body marked erased that the
        // erased record does not name.
        c.execute(
            "UPDATE ledger_body SET body = '' WHERE chain = 'app' AND seq = 2",
            [],
        )
        .unwrap();
        c.execute("UPDATE ledger_body SET body = '', erased = 'held a secret' WHERE chain = 'app' AND seq = 4", []).unwrap();
        let v = verify(&c, APP_CHAIN).unwrap();
        assert_eq!(
            v.broken,
            Some(Broken {
                seq: 4,
                reason: Break::ErasedUnrecorded
            })
        );
        // Named, but for another reason than the one kept with the body.
        c.execute(
            "UPDATE ledger_body SET body = ?1, erased = NULL WHERE chain = 'app' AND seq = 4",
            params![canonical(&rec(4).body)],
        )
        .unwrap();
        c.execute(
            "UPDATE ledger_body SET erased = 'something else' WHERE chain = 'app' AND seq = 2",
            [],
        )
        .unwrap();
        assert_eq!(
            verify(&c, APP_CHAIN).unwrap().broken,
            Some(Broken {
                seq: 2,
                reason: Break::ErasedUnrecorded
            })
        );
    }

    #[test]
    fn a_permit_allows_one_statement_and_outlives_nothing() {
        let c = db();
        fill(&c, APP_CHAIN, 5);
        // A removal that matches part of the range leaves nothing behind
        // that a later statement could use on the rest of it.
        assert_eq!(remove(&c, APP_CHAIN, 5, 9, 0).unwrap(), 1);
        assert_eq!(
            count(&c, "SELECT count(*) FROM ledger_permit"),
            0,
            "no permit outlives its statement"
        );
        refused(c.execute("DELETE FROM ledger WHERE chain = 'app' AND seq = 4", []));
        // A removal of records not appended yet leaves no permit for them.
        assert_eq!(remove(&c, APP_CHAIN, 10, 10, 0).unwrap(), 0);
        assert_eq!(
            count(&c, "SELECT count(*) FROM ledger_permit"),
            0,
            "no permit outlives its statement"
        );
        fill(&c, APP_CHAIN, 6);
        assert_eq!(
            count(&c, "SELECT max(seq) FROM ledger WHERE chain = 'app'"),
            10
        );
        refused(c.execute("DELETE FROM ledger WHERE chain = 'app' AND seq = 10", []));
        // The same holds for an erasure.
        assert_eq!(
            erase(&c, APP_CHAIN, 8, 20, "held a secret", 0, "app")
                .unwrap()
                .map(|a| a.seq),
            Some(11)
        );
        assert_eq!(count(&c, "SELECT count(*) FROM ledger_permit"), 0);
        refused(c.execute(
            "UPDATE ledger_body SET body = '', erased = 'x' WHERE chain = 'app' AND seq = 7",
            [],
        ));
        assert!(verify(&c, APP_CHAIN).unwrap().ok());
    }

    fn seqs(c: &Connection, chain: &str) -> Vec<i64> {
        c.prepare("SELECT seq FROM ledger WHERE chain = ?1 ORDER BY seq")
            .unwrap()
            .query_map(params![chain], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    #[test]
    fn pruning_by_age_leaves_a_declared_gap_that_verifies() {
        let c = db();
        let p = project_chain("p1");
        // Records at 1001..=1010.
        fill(&c, &p, 10);
        let anchor = prune(&c, &p, 1_006, 5_000, None)
            .unwrap()
            .expect("an anchor");
        assert_eq!(anchor.seq, 11);
        assert_eq!(
            seqs(&c, &p),
            [6, 7, 8, 9, 10, 11],
            "records older than the cutoff went, from the start"
        );
        assert_eq!(
            count(
                &c,
                "SELECT count(*) FROM ledger_body WHERE chain = 'project:p1' AND seq < 6"
            ),
            0,
            "their bodies with them"
        );
        assert_eq!(
            count(&c, "SELECT count(*) FROM ledger_permit"),
            0,
            "the permit is used up"
        );
        let v = verify(&c, &p).unwrap();
        assert!(v.ok(), "{v:?}");
        assert_eq!(
            v.pruned,
            Some(Pruned {
                below: 6,
                anchor_seq: 11,
                at_ms: 5_000,
                cutoff_ms: 1_006,
                removed: 5
            })
        );
        assert_eq!(
            (
                v.checked,
                v.start(),
                v.read_to(),
                v.head.as_ref().map(|h| h.0)
            ),
            (6, 6, 11, Some(11))
        );
        let (_, kind, actor, body) = records(&c, &p).unwrap().pop().unwrap();
        assert_eq!((kind.as_str(), actor.as_str()), (PRUNED_KIND, CORELENS));
        let h5_gone = body["link"].as_str().unwrap().to_string();
        assert_eq!(body["head"]["seq"], 10);
        assert_eq!(
            c.query_row(
                "SELECT prev_hash FROM ledger WHERE chain = 'project:p1' AND seq = 6",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            h5_gone,
            "the anchor names what the first record kept links to"
        );
        // Nothing is old enough now: no second anchor.
        assert_eq!(prune(&c, &p, 1_006, 5_001, None).unwrap(), None);
        // Appending goes on from the anchor, and a later pruning declares
        // the newer start; the anchor before it is pruned like any record.
        fill(&c, &p, 2);
        // The anchor, at 5000, is younger than this cutoff and stops it.
        let anchor = prune(&c, &p, 4_000, 6_000, None)
            .unwrap()
            .expect("a second anchor");
        assert_eq!((anchor.seq, seqs(&c, &p)), (14, vec![11, 12, 13, 14]));
        let v = verify(&c, &p).unwrap();
        assert!(v.ok(), "{v:?}");
        assert_eq!(
            v.pruned.map(|g| (g.below, g.anchor_seq, g.removed)),
            Some((11, 14, 5))
        );
        let anchor = prune(&c, &p, 5_500, 7_000, None)
            .unwrap()
            .expect("a third anchor");
        assert_eq!(
            (anchor.seq, seqs(&c, &p)),
            (15, vec![14, 15]),
            "the earlier anchor is pruned like any record"
        );
        let v = verify(&c, &p).unwrap();
        assert!(v.ok(), "{v:?}");
        assert_eq!(
            v.pruned.map(|g| (g.below, g.anchor_seq, g.removed)),
            Some((14, 15, 3))
        );
    }

    #[test]
    fn pruning_stops_at_the_first_young_record_and_where_it_is_told() {
        let c = db();
        let p = project_chain("p1");
        fill(&c, &p, 3);
        // A record young enough to keep, then older ones after it: they
        // stay, since a chain is cut only from its start.
        append(
            &c,
            &p,
            &Record {
                at_ms: 9_000,
                ..rec(4)
            },
        )
        .unwrap();
        fill(&c, &p, 3);
        prune(&c, &p, 5_000, 10_000, None).unwrap().unwrap();
        assert_eq!(seqs(&c, &p), [4, 5, 6, 7, 8]);
        assert!(verify(&c, &p).unwrap().ok());
        // Told to keep from a record, it keeps that one and every record
        // after it, however old.
        let q = project_chain("p2");
        fill(&c, &q, 6);
        prune(&c, &q, 5_000, 10_000, Some(3)).unwrap().unwrap();
        assert_eq!(seqs(&c, &q), [3, 4, 5, 6, 7]);
        assert_eq!(
            prune(&c, &q, 5_000, 10_001, Some(3)).unwrap(),
            None,
            "nothing more before it"
        );
        assert!(verify(&c, &q).unwrap().ok());
    }

    #[test]
    fn a_chain_pruned_whole_is_its_anchor() {
        let c = db();
        fill(&c, APP_CHAIN, 4);
        let a = prune(&c, APP_CHAIN, 9_999, 10_000, None).unwrap().unwrap();
        assert_eq!((a.seq, seqs(&c, APP_CHAIN)), (5, vec![5]));
        let v = verify(&c, APP_CHAIN).unwrap();
        assert!(v.ok(), "{v:?}");
        assert_eq!(
            (v.checked, v.pruned.as_ref().map(|g| g.below)),
            (1, Some(5))
        );
        assert_eq!(append(&c, APP_CHAIN, &rec(6)).unwrap().seq, 6);
        assert!(verify(&c, APP_CHAIN).unwrap().ok());
    }

    #[test]
    fn a_pruned_chain_still_shows_what_is_removed_or_altered_after_its_start() {
        let c = db();
        let p = project_chain("p1");
        fill(&c, &p, 10);
        prune(&c, &p, 1_004, 5_000, None).unwrap().unwrap();
        // The anchor's content is never erased: it is what says where the
        // chain starts.
        assert_eq!(
            erase(&c, &p, 1, 11, "held a secret", 6_000, "app")
                .unwrap()
                .map(|a| a.seq),
            Some(12)
        );
        assert_eq!(count(&c, "SELECT count(*) FROM ledger_body WHERE chain = 'project:p1' AND seq = 11 AND erased IS NULL AND body <> ''"), 1);
        grant(&c, &p, 11, 11, Permit::Erase, 0).unwrap();
        refused(c.execute("UPDATE ledger_body SET body = '', erased = 'x' WHERE chain = 'project:p1' AND seq = 11", []));
        c.execute("DELETE FROM ledger_permit", []).unwrap();
        let v = verify(&c, &p).unwrap();
        assert!(v.ok(), "{v:?}");
        assert_eq!(v.erased.len(), 7, "records 4 to 10 erased, the anchor not");

        drop_triggers(&c);
        // A record removed after the start is still missing.
        c.execute(
            "DELETE FROM ledger WHERE chain = 'project:p1' AND seq = 6",
            [],
        )
        .unwrap();
        assert_eq!(
            verify(&c, &p).unwrap().broken,
            Some(Broken {
                seq: 6,
                reason: Break::Missing
            })
        );
        // The anchor's content altered to claim an earlier start is caught:
        // its hash is checked with the rest.
        let c = db();
        fill(&c, &p, 10);
        prune(&c, &p, 1_004, 5_000, None).unwrap().unwrap();
        drop_triggers(&c);
        let link: String = c
            .query_row(
                "SELECT prev_hash FROM ledger WHERE chain = 'project:p1' AND seq = 6",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let forged = canonical(
            &json!({ "below": 6, "from": 1, "removed": 5, "cutoffMs": 1_006, "link": link, "head": { "seq": 10, "hash": "x" } }),
        );
        c.execute(
            "UPDATE ledger_body SET body = ?1 WHERE chain = 'project:p1' AND seq = 11",
            params![forged],
        )
        .unwrap();
        c.execute(
            "DELETE FROM ledger WHERE chain = 'project:p1' AND seq IN (4, 5)",
            [],
        )
        .unwrap();
        assert_eq!(
            verify(&c, &p).unwrap().broken,
            Some(Broken {
                seq: 11,
                reason: Break::BodyAltered
            })
        );
    }

    #[test]
    fn a_record_numbered_before_the_chains_start_breaks_it() {
        // Numbered 0, before a chain never pruned starts.
        let c = db();
        let p = project_chain("p1");
        fill(&c, &p, 3);
        drop_triggers(&c);
        c.execute(
            "INSERT INTO ledger (chain, seq, at_ms, kind, project_id, actor, body_hash, prev_hash, hash) VALUES (?1, 0, 0, 'x', NULL, 'app', '00', '00', '00')",
            params![p],
        )
        .unwrap();
        c.execute(
            "INSERT INTO ledger_body (chain, seq, body) VALUES (?1, 0, '{}')",
            params![p],
        )
        .unwrap();
        let v = verify(&c, &p).unwrap();
        assert_eq!(
            v.broken,
            Some(Broken {
                seq: 0,
                reason: Break::Altered
            }),
            "{v:?}"
        );
        assert_eq!(v.head, None);

        // Put back into the range a pruning removed.
        let c = db();
        fill(&c, &p, 10);
        prune(&c, &p, 1_006, 5_000, None).unwrap().unwrap();
        assert!(verify(&c, &p).unwrap().ok());
        drop_triggers(&c);
        c.execute(
            "INSERT INTO ledger (chain, seq, at_ms, kind, project_id, actor, body_hash, prev_hash, hash) VALUES (?1, 3, 0, 'x', NULL, 'app', '00', '00', '00')",
            params![p],
        )
        .unwrap();
        c.execute(
            "INSERT INTO ledger_body (chain, seq, body) VALUES (?1, 3, '{}')",
            params![p],
        )
        .unwrap();
        let v = verify(&c, &p).unwrap();
        assert_eq!(
            v.broken,
            Some(Broken {
                seq: 3,
                reason: Break::Altered
            }),
            "{v:?}"
        );
    }

    #[test]
    fn deleting_a_project_erases_its_bodies_and_leaves_a_tombstone() {
        let c = db();
        let p = project_chain("p1");
        fill(&c, &p, 5);
        erase(&c, &p, 2, 2, "held a secret", 2_000, "app")
            .unwrap()
            .unwrap();
        fill(&c, APP_CHAIN, 1);
        let tomb = forget_project(&c, "p1", 9_000)
            .unwrap()
            .expect("a tombstone");
        assert_eq!((tomb.chain.as_str(), tomb.seq), (APP_CHAIN, 2));
        // Every body is gone but the erasures' own, which hold only numbers
        // and a reason.
        let kept: Vec<(i64, String)> = c
            .prepare("SELECT seq, body FROM ledger_body WHERE chain = 'project:p1' AND body <> '' ORDER BY seq").unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();
        assert_eq!(
            kept,
            [
                (6, r#"{"reason":"held a secret","seqs":[2]}"#.to_string()),
                (
                    7,
                    format!(r#"{{"reason":"{DELETED_REASON}","seqs":[1,3,4,5]}}"#)
                )
            ]
        );
        let v = verify(&c, &p).unwrap();
        assert!(v.ok(), "{v:?}");
        assert_eq!(v.checked, 7);
        assert_eq!(
            v.erased
                .iter()
                .map(|e| (e.seq, e.reason.as_str()))
                .collect::<Vec<_>>(),
            [
                (1, DELETED_REASON),
                (2, "held a secret"),
                (3, DELETED_REASON),
                (4, DELETED_REASON),
                (5, DELETED_REASON)
            ]
        );
        let (_, kind, actor, body) = records(&c, APP_CHAIN).unwrap().pop().unwrap();
        assert_eq!((kind.as_str(), actor.as_str()), (DELETED_KIND, ENGINEER));
        let head: String = c
            .query_row(
                "SELECT hash FROM ledger WHERE chain = 'project:p1' AND seq = 7",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(body["chain"], "project:p1");
        assert_eq!(
            (
                body["records"].as_i64(),
                body["erasedBodies"].as_i64(),
                body["erasure"].as_i64()
            ),
            (Some(7), Some(5), Some(7))
        );
        assert_eq!(
            (body["head"]["seq"].as_i64(), body["head"]["hash"].as_str()),
            (Some(7), Some(head.as_str()))
        );
        assert!(body["osAccount"].is_string());
        assert!(verify(&c, APP_CHAIN).unwrap().ok());
        // A project with no chain leaves nothing to declare.
        assert_eq!(forget_project(&c, "none", 9_001).unwrap(), None);
    }

    #[test]
    fn opened_again_the_tables_and_triggers_stay_as_they_are() {
        let c = db();
        fill(&c, APP_CHAIN, 2);
        // Triggers from earlier forms of these tables are dropped.
        c.execute_batch(
            "CREATE TRIGGER ledger_delete_uses_permit AFTER DELETE ON ledger BEGIN SELECT 1; END;
             CREATE TRIGGER ledger_body_erase_needs_permit BEFORE UPDATE ON ledger_body BEGIN SELECT 1; END;",
        )
        .unwrap();
        tables(&c).unwrap();
        crate::db::migrate_for_tests(&c);
        assert!(verify(&c, APP_CHAIN).unwrap().ok());
        assert_eq!(count(&c, "SELECT count(*) FROM sqlite_master WHERE type = 'trigger' AND tbl_name IN ('ledger', 'ledger_body', 'ledger_permit')"), 7);
        assert_eq!(count(&c, "SELECT count(*) FROM sqlite_master WHERE name LIKE 'ledger%uses_permit' OR name = 'ledger_body_erase_needs_permit'"), 0);
    }
}
