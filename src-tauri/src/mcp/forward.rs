//! Forwarding a project's ledger to the person's own syslog server.
//!
//! **Off by default, and per project.** Nothing is sent until the person
//! names a server in the project's Settings → Audit and turns forwarding on.
//! From then on every record of that project's chain is sent as an RFC 5424
//! message, over TLS (the default, RFC 5425), plain TCP (octet-counted,
//! RFC 6587) or UDP (RFC 5426), to that one server. The application's own
//! chain is never forwarded: it names other projects and workspaces, which
//! are not this server's business.
//!
//! **Each record with its hash.** A cursor (`sent_seq`, `sent_hash`) says
//! which record was sent last. Turning forwarding on sets it to the chain's
//! head, so the server receives every record written after that and nothing
//! before. The cursor moves only after a record was handed to the
//! connection, and only while the forwarding it was sent under is still the
//! one that is on: turning it off, or on again, makes a new generation, and
//! a send that raced with that does not move the new cursor.
//!
//! **Turning it off stops the next record.** Just before each record is
//! written, under a gate that turning off takes too, the row and the record
//! are read again: if forwarding was turned off or on again meanwhile (say
//! while a slow connection was being opened), nothing is written and the
//! connection is dropped, and a body erased meanwhile goes as erased.
//! Turning off waits only for a message already being written, at most the
//! write timeout, which bounds the whole message, not each write. The
//! connection itself is closed by the worker on its next pass.
//!
//! **The ledger is the queue.** Records are never copied anywhere to wait:
//! while the server cannot be reached, the cursor stays where it is and the
//! records after it are the queue. When the server answers again they are
//! sent from the cursor on, in order. A record pruned for its age before it
//! could be sent is not sent; the pruning's own record, which is, says
//! which records went.
//!
//! **What a message holds.** The record as the ledger keeps it: chain,
//! number, time, kind, actor, the hash of its body, the hash before it, its
//! own hash, and its body as stored, which went through the redaction gate
//! before it was written. Nothing else is read for it: no device is
//! contacted and no setting, credential or other record is added. A body
//! longer than the transport's limit is left out, its hashes kept, and an
//! erased body is sent as erased. The host name field is left empty.
//!
//! **What TCP cannot promise.** Syslog over TCP and TLS has no
//! acknowledgement: a record counts as sent once the connection took it,
//! which says nothing of whether the server read it. Before each record,
//! and on each pass, the connection is checked. A server that closed it
//! after reading everything (a FIN) is noticed and the next record waits
//! for a new connection. A server that went away with records unread (an
//! ordinary restart of a busy collector) resets it, and so does a failed
//! write: then every record sent over that connection is sent again over
//! the next one, so the server may receive a record twice and tells by its
//! number and hash. What stays possible is a record written in the instant
//! the server closes, or over a link cut without a word (a cable pulled, a
//! firewall dropping the session): each message carries its number and the
//! hash before it, so the server sees the gap, and an export of the ledger
//! fills it. UDP has no acknowledgement at all: a record sent while nothing
//! listens is lost, and the setting says so.
//!
//! **Local only keeps it here.** Forwarding sends the ledger off this
//! computer, so it is refused while local only is on, for this computer or
//! for the project's workspace: it cannot be turned on, and local only
//! coming on (either switch, or the project moved into a local-only
//! workspace) turns forwarding already on off, as turning it off by hand
//! does: a new generation, the cursor left where it is, and a record in
//! the ledger saying it was turned off because of local only. That is done
//! at once when a switch is turned or a project moved, on every pass of
//! the worker whether or not anything was written, and just before each
//! record is written; and the change is saved only once a record checked
//! before it is no longer being written, so none leaves after it. Nothing written while local only is on waits to be
//! sent: turning forwarding on again, once local only is off, starts from
//! the chain's head as turning it on always does. The reason is kept for
//! the page.
//!
//! **TLS verifies the server.** Its certificate is checked against the
//! system's trusted certificates, plus the CA certificate the person may
//! paste for a private CA, and against the host name typed. There is no
//! setting that turns the check off.
//!
//! **Not refused while read-only.** Forwarding starts no collection,
//! contacts no device, calls no AI provider and proposes or applies no
//! change: it copies records already kept, as an export does. An expired
//! licence leaves the ledger exportable, and so it leaves it forwarded.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Map, Value};
use tauri::{AppHandle, Manager, State};

use super::{ledger, redact};
use crate::commands::{open_project, AppState};
use crate::vault_commands::db_err;

type CmdResult<T> = Result<T, String>;

/// The kind of the record that says forwarding was turned on.
pub const ON_KIND: &str = "forwarding.on";
/// The kind of the record that says it was turned off.
pub const OFF_KIND: &str = "forwarding.off";

/// RFC 5424's priority: facility 13 (log audit), severity 6 (informational).
const PRI: u32 = 13 * 8 + 6;
const APP_NAME: &str = "corelens";

/// The longest message sent whole over a stream, and over UDP. A record
/// longer than that is sent without its body, its hashes kept.
pub const STREAM_LIMIT: usize = 64 * 1024;
pub const DATAGRAM_LIMIT: usize = 8 * 1024;

/// How many records one pass sends before letting another project's turn
/// come.
const BATCH: usize = 1000;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// The longest a read waits, and the longest one whole message may take to
/// write.
const IO_TIMEOUT: Duration = Duration::from_secs(10);
/// How often the worker looks for records written without waking it, while
/// anything is forwarded.
const POLL: Duration = Duration::from_secs(2);
/// The longest wait between attempts while the server cannot be reached.
const MAX_BACKOFF_MS: i64 = 60_000;

/// How a message travels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    Tls,
    Tcp,
    Udp,
}

impl Transport {
    pub fn parse(s: &str) -> Result<Transport, String> {
        match s {
            "tls" => Ok(Transport::Tls),
            "tcp" => Ok(Transport::Tcp),
            "udp" => Ok(Transport::Udp),
            other => Err(format!(
                "Forwarding goes over tls, tcp or udp, not {other:?}."
            )),
        }
    }

    fn word(self) -> &'static str {
        match self {
            Transport::Tls => "tls",
            Transport::Tcp => "tcp",
            Transport::Udp => "udp",
        }
    }

    /// The port a server listens on for it by convention.
    pub fn default_port(self) -> u16 {
        match self {
            Transport::Tls => 6514,
            Transport::Tcp | Transport::Udp => 514,
        }
    }

    fn limit(self) -> usize {
        match self {
            Transport::Udp => DATAGRAM_LIMIT,
            _ => STREAM_LIMIT,
        }
    }
}

/// Where a project's records go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destination {
    pub host: String,
    pub port: u16,
    pub transport: Transport,
    /// A CA certificate, PEM, trusted beside the system's for TLS.
    pub ca_pem: Option<String>,
}

impl Destination {
    /// A destination as typed, checked: a host name or address alone, a
    /// port, and for TLS a CA certificate that parses and holds no key.
    pub fn checked(
        host: &str,
        port: Option<u16>,
        transport: Transport,
        ca_pem: Option<&str>,
    ) -> Result<Destination, String> {
        let host = host
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_string();
        if host.is_empty() {
            return Err("Name the syslog server: a host name or an address.".into());
        }
        if host.len() > 253
            || !host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '_'))
        {
            return Err("The syslog server is a host name or an address alone, without a scheme, a path or a port.".into());
        }
        if host.contains(':') && host.parse::<std::net::Ipv6Addr>().is_err() {
            return Err("The syslog server is a host name or an address alone; give the port in its own field.".into());
        }
        let port = port.unwrap_or_else(|| transport.default_port());
        if port == 0 {
            return Err("The port is a number from 1 to 65535.".into());
        }
        let ca_pem = ca_pem
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(str::to_string);
        if let Some(pem) = &ca_pem {
            if transport != Transport::Tls {
                return Err("A CA certificate is used only over TLS.".into());
            }
            if pem.contains("PRIVATE KEY") {
                return Err("That text holds a private key. Paste only the CA’s certificate; its key stays with the CA.".into());
            }
        }
        // Only the certificates found are kept, written out again: whatever
        // else was pasted beside them (a key in a form without that header
        // among it) is neither stored nor shown back.
        let ca_pem = ca_pem
            .as_deref()
            .map(certificates)
            .transpose()?
            .map(|certs| as_pem(&certs));
        Ok(Destination {
            host,
            port,
            transport,
            ca_pem,
        })
    }
}

/// The certificates in a PEM text; at least one.
fn certificates(pem: &str) -> Result<Vec<rustls_pki_types::CertificateDer<'static>>, String> {
    use rustls_pki_types::pem::PemObject;
    let certs: Vec<_> = rustls_pki_types::CertificateDer::pem_slice_iter(pem.as_bytes()).collect::<Result<_, _>>().map_err(|_| "The CA certificate could not be read: paste it as PEM, from -----BEGIN CERTIFICATE----- to -----END CERTIFICATE-----.".to_string())?;
    if certs.is_empty() {
        return Err("No certificate was found in that text: paste it as PEM, from -----BEGIN CERTIFICATE----- to -----END CERTIFICATE-----.".into());
    }
    Ok(certs)
}

/// Certificates as PEM, 64 characters of base64 to a line.
fn as_pem(certs: &[rustls_pki_types::CertificateDer<'_>]) -> String {
    use base64::Engine;
    let mut out = String::new();
    for cert in certs {
        let b64 = base64::engine::general_purpose::STANDARD.encode(cert.as_ref());
        out.push_str("-----BEGIN CERTIFICATE-----\n");
        for line in b64.as_bytes().chunks(64) {
            out.push_str(std::str::from_utf8(line).unwrap_or_default());
            out.push('\n');
        }
        out.push_str("-----END CERTIFICATE-----\n");
    }
    out
}

/// The table: one row per project that ever had forwarding set.
pub fn table(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS syslog_forward (
            project_id TEXT PRIMARY KEY,
            enabled INTEGER NOT NULL DEFAULT 0,
            host TEXT NOT NULL,
            port INTEGER NOT NULL,
            transport TEXT NOT NULL CHECK (transport IN ('tls', 'tcp', 'udp')),
            -- A CA certificate trusted beside the system's; public, never a key.
            ca_pem TEXT,
            -- Made new at every turning on or off: a send under an older
            -- one never moves the cursor.
            generation INTEGER NOT NULL DEFAULT 0,
            opted_in_ms INTEGER,
            -- The last record sent, by number and hash.
            sent_seq INTEGER NOT NULL DEFAULT 0,
            sent_hash TEXT,
            last_sent_ms INTEGER,
            last_error TEXT,
            last_error_ms INTEGER
        );",
    )
}

/// What the page shows of a project's forwarding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub configured: bool,
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub transport: Transport,
    pub ca_pem: Option<String>,
    pub opted_in_ms: Option<i64>,
    /// The last record sent, and the chain's last record.
    pub sent_seq: i64,
    pub head_seq: i64,
    /// Records written since the last one sent, while forwarding is on.
    pub pending: i64,
    pub last_sent_ms: Option<i64>,
    pub last_error: Option<String>,
    pub last_error_ms: Option<i64>,
    /// Why forwarding is off when it was not turned off by hand:
    /// `localOnly` when local only turned it off.
    pub off_reason: Option<String>,
}

/// A project's row, as the worker reads it.
#[derive(Debug, Clone)]
struct Config {
    enabled: bool,
    destination: Destination,
    generation: i64,
    sent_seq: i64,
    opted_in_ms: Option<i64>,
    last_sent_ms: Option<i64>,
    last_error: Option<String>,
    last_error_ms: Option<i64>,
}

fn config(conn: &Connection, project_id: &str) -> rusqlite::Result<Option<Config>> {
    conn.query_row(
        "SELECT enabled, host, port, transport, ca_pem, generation, sent_seq, opted_in_ms, last_sent_ms, last_error, last_error_ms FROM syslog_forward WHERE project_id = ?1",
        params![project_id],
        |r| {
            let transport: String = r.get(3)?;
            Ok(Config {
                enabled: r.get::<_, i64>(0)? != 0,
                destination: Destination { host: r.get(1)?, port: r.get::<_, i64>(2)? as u16, transport: Transport::parse(&transport).unwrap_or(Transport::Tls), ca_pem: r.get(4)? },
                generation: r.get(5)?,
                sent_seq: r.get(6)?,
                opted_in_ms: r.get(7)?,
                last_sent_ms: r.get(8)?,
                last_error: r.get(9)?,
                last_error_ms: r.get(10)?,
            })
        },
    )
    .optional()
}

fn head(conn: &Connection, chain: &str) -> rusqlite::Result<(i64, Option<String>)> {
    conn.query_row(
        "SELECT seq, hash FROM ledger WHERE chain = ?1 ORDER BY seq DESC LIMIT 1",
        params![chain],
        |r| Ok((r.get(0)?, Some(r.get(1)?))),
    )
    .optional()
    .map(|h| h.unwrap_or((0, None)))
}

/// A project's forwarding as the page shows it.
pub fn status(conn: &Connection, project_id: &str) -> rusqlite::Result<Status> {
    let chain = ledger::project_chain(project_id);
    let (head_seq, _) = head(conn, &chain)?;
    let Some(c) = config(conn, project_id)? else {
        return Ok(Status {
            configured: false,
            enabled: false,
            host: String::new(),
            port: Transport::Tls.default_port(),
            transport: Transport::Tls,
            ca_pem: None,
            opted_in_ms: None,
            sent_seq: 0,
            head_seq,
            pending: 0,
            last_sent_ms: None,
            last_error: None,
            last_error_ms: None,
            off_reason: None,
        });
    };
    let off_reason = (!c.enabled && c.last_error.as_deref() == Some(LOCAL_ONLY_TURNED_OFF))
        .then(|| "localOnly".to_string());
    let pending = if c.enabled {
        conn.query_row(
            "SELECT count(*) FROM ledger WHERE chain = ?1 AND seq > ?2",
            params![chain, c.sent_seq],
            |r| r.get(0),
        )?
    } else {
        0
    };
    Ok(Status {
        configured: true,
        enabled: c.enabled,
        host: c.destination.host,
        port: c.destination.port,
        transport: c.destination.transport,
        ca_pem: c.destination.ca_pem,
        opted_in_ms: c.opted_in_ms,
        sent_seq: c.sent_seq,
        head_seq,
        pending,
        last_sent_ms: c.last_sent_ms,
        last_error: c.last_error,
        last_error_ms: c.last_error_ms,
        off_reason,
    })
}

/// Turns forwarding on: the cursor goes to the chain's head, so only what
/// is written from now on is sent. Already on to the same place, nothing
/// changes and nothing queued is skipped; on to another place is refused,
/// so no record queued for one server is quietly dropped or sent to another.
/// Returns whether it was turned on now.
pub fn turn_on(
    conn: &Connection,
    project_id: &str,
    to: &Destination,
    now_ms: i64,
) -> Result<bool, String> {
    turn_on_at(conn, project_id, to, now_ms, false)
}

/// [`turn_on`], with the cursor at the chain's beginning, so every record
/// the project has written is sent, those from before this moment too: how
/// an administrator's policy turns it on, so nothing written before the
/// policy was first followed is missing at its server.
pub fn turn_on_whole(
    conn: &Connection,
    project_id: &str,
    to: &Destination,
    now_ms: i64,
) -> Result<bool, String> {
    turn_on_at(conn, project_id, to, now_ms, true)
}

fn turn_on_at(
    conn: &Connection,
    project_id: &str,
    to: &Destination,
    now_ms: i64,
    whole: bool,
) -> Result<bool, String> {
    if let Some(c) = config(conn, project_id).map_err(db_err)? {
        if c.enabled {
            return if c.destination == *to {
                Ok(false)
            } else {
                Err("Forwarding is on. Turn it off before changing where it sends.".into())
            };
        }
    }
    let (seq, hash) = if whole {
        (0, None)
    } else {
        head(conn, &ledger::project_chain(project_id)).map_err(db_err)?
    };
    conn.execute(
        "INSERT INTO syslog_forward (project_id, enabled, host, port, transport, ca_pem, generation, opted_in_ms, sent_seq, sent_hash, last_sent_ms, last_error, last_error_ms)
         VALUES (?1, 1, ?2, ?3, ?4, ?5, 1, ?6, ?7, ?8, NULL, NULL, NULL)
         ON CONFLICT(project_id) DO UPDATE SET enabled = 1, host = excluded.host, port = excluded.port, transport = excluded.transport, ca_pem = excluded.ca_pem,
             generation = syslog_forward.generation + 1, opted_in_ms = excluded.opted_in_ms, sent_seq = excluded.sent_seq, sent_hash = excluded.sent_hash,
             last_sent_ms = NULL, last_error = NULL, last_error_ms = NULL",
        params![project_id, to.host, to.port as i64, to.transport.word(), to.ca_pem, now_ms, seq, hash],
    )
    .map_err(db_err)?;
    Ok(true)
}

/// Turns forwarding off at once: the next record is not sent, whatever is
/// queued. The server and port are kept for the form. Returns whether it
/// was on.
pub fn turn_off(conn: &Connection, project_id: &str) -> Result<bool, String> {
    let n = conn.execute("UPDATE syslog_forward SET enabled = 0, generation = generation + 1 WHERE project_id = ?1 AND enabled = 1", params![project_id]).map_err(db_err)?;
    Ok(n > 0)
}

/// A deleted project's forwarding goes with it.
pub fn forget(conn: &Connection, project_id: &str) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM syslog_forward WHERE project_id = ?1",
        params![project_id],
    )
    .map(|_| ())
}

/// The rows of projects that are gone.
pub fn purge_orphans(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM syslog_forward WHERE project_id NOT IN (SELECT id FROM projects)",
        [],
    )
}

/// Why nothing is forwarded while local only is on.
pub const LOCAL_ONLY_REFUSAL: &str = "Local only is on for this project's workspace or this computer: the ledger is not forwarded off this computer. Turn local only off to forward it.";

/// Why forwarding is off after local only turned it off, kept for the page.
pub const LOCAL_ONLY_TURNED_OFF: &str = "Local only was turned on for this project's workspace or this computer, so forwarding was turned off. Nothing written while local only is on is ever sent: turn local only off, then turn forwarding on again, and it sends what is written from then on.";

/// Turns forwarding off because local only was seen on, as turning it off
/// by hand does, the reason kept; the ledger says so. Whoever calls holds
/// the project's gate. Returns whether it was on.
fn off_for_local_only(state: &AppState, project_id: &str) -> Result<bool, String> {
    let (was_on, before) = {
        let conn = state
            .db
            .lock()
            .map_err(|_| "the database is busy".to_string())?;
        let before = status(&conn, project_id).map_err(db_err)?;
        let n = conn
            .execute(
                "UPDATE syslog_forward SET enabled = 0, generation = generation + 1, last_error = ?1, last_error_ms = ?2 WHERE project_id = ?3 AND enabled = 1",
                params![LOCAL_ONLY_TURNED_OFF, super::now_ms(), project_id],
            )
            .map_err(db_err)?;
        (n > 0, before)
    };
    if was_on {
        let body = json!({ "host": before.host, "port": before.port, "transport": before.transport.word(), "sentSeq": before.sent_seq, "notSent": before.pending, "reason": "localOnly", "osAccount": ledger::os_account() });
        ledger::note_logged(
            state,
            &redact::Secrets::default(),
            Some(project_id),
            OFF_KIND,
            ledger::CORELENS,
            body,
        );
    }
    Ok(was_on)
}

/// Turns forwarding off for every project local only now holds for.
/// Called when a local-only switch is turned or a project is moved, and on
/// every pass of the worker, so local only coming on is followed even if
/// nothing more is written. Returns how many were turned off.
pub fn follow_local_only(state: &AppState) -> usize {
    let on = match state.db.lock() {
        Ok(conn) => enabled_projects(&conn).unwrap_or_default(),
        Err(_) => return 0,
    };
    let mut turned = 0;
    for (project, _) in on {
        let gate = gate(&project);
        let _held = gate.lock().unwrap_or_else(|e| e.into_inner());
        let kept_here = state
            .db
            .lock()
            .map(|conn| local_only(&conn, &project))
            .unwrap_or(true);
        if kept_here {
            match off_for_local_only(state, &project) {
                Ok(true) => turned += 1,
                Ok(false) => {}
                Err(e) => crate::applog::warn("forward", &e),
            }
        }
    }
    turned
}

/// Held for reading by the worker from checking local only before a
/// record to the end of writing it, and for writing while a change that
/// may turn local only on is saved: no record checked before the change
/// is written after it.
static SENDING: std::sync::RwLock<()> = std::sync::RwLock::new(());

/// Which destinations a record is being written to at this moment, and how
/// many records each has been handed, keyed by the destination's port: a
/// test waits on it for the worker to be held inside a write rather than
/// guessing with a sleep.
#[cfg(test)]
pub(crate) mod writing {
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// Port to (records begun, a write in progress).
    static WRITES: Mutex<Option<HashMap<u16, (u64, bool)>>> = Mutex::new(None);

    pub(crate) fn began(port: u16) {
        let mut w = WRITES.lock().unwrap_or_else(|e| e.into_inner());
        let e = w.get_or_insert_with(HashMap::new).entry(port).or_default();
        *e = (e.0 + 1, true);
    }

    pub(crate) fn ended(port: u16) {
        let mut w = WRITES.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = w.get_or_insert_with(HashMap::new).get_mut(&port) {
            e.1 = false;
        }
    }

    /// The number of records begun to `port`, and whether one is being
    /// written now.
    pub(crate) fn to(port: u16) -> (u64, bool) {
        let w = WRITES.lock().unwrap_or_else(|e| e.into_inner());
        w.as_ref()
            .and_then(|m| m.get(&port).copied())
            .unwrap_or_default()
    }
}

/// Saves a change that may turn local only on for a project (a switch
/// turned, a project moved or placed), once no record checked before it
/// is still being written, at most the write timeout. Nothing that
/// changes forwarding is done inside it.
pub fn saving_local_only<T>(save: impl FnOnce() -> T) -> T {
    let _held = SENDING.write().unwrap_or_else(|e| e.into_inner());
    save()
}

/// Whether local only holds for a project: this computer's switch or its
/// workspace's. A switch or workspace that cannot be read counts as on.
fn local_only(conn: &Connection, project_id: &str) -> bool {
    // Forwarding an administrator's policy sets is not held back by it.
    if crate::policy::audit_destination().is_some() {
        return false;
    }
    match crate::workspaces::workspace_of(conn, project_id) {
        Ok(workspace) => crate::ai::local_only_in(conn, workspace.as_deref()).on(),
        Err(_) => true,
    }
}

fn enabled_projects(conn: &Connection) -> rusqlite::Result<Vec<(String, i64)>> {
    let mut q = conn.prepare(
        "SELECT project_id, generation FROM syslog_forward WHERE enabled = 1 ORDER BY project_id",
    )?;
    let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}

// ------------------------------------------------------------------ messages

/// One record as kept, to be sent.
#[derive(Debug, Clone)]
pub struct Kept {
    pub chain: String,
    pub seq: i64,
    pub at_ms: i64,
    pub kind: String,
    pub project_id: Option<String>,
    pub actor: String,
    pub body_hash: String,
    pub prev_hash: String,
    pub hash: String,
    pub body: Option<String>,
    pub erased: Option<String>,
}

fn next_record(conn: &Connection, chain: &str, after: i64) -> rusqlite::Result<Option<Kept>> {
    conn.query_row(
        "SELECT l.seq, l.at_ms, l.kind, l.project_id, l.actor, l.body_hash, l.prev_hash, l.hash, b.body, b.erased
         FROM ledger l LEFT JOIN ledger_body b ON b.chain = l.chain AND b.seq = l.seq
         WHERE l.chain = ?1 AND l.seq > ?2 ORDER BY l.seq LIMIT 1",
        params![chain, after],
        |r| {
            Ok(Kept {
                chain: chain.to_string(),
                seq: r.get(0)?,
                at_ms: r.get(1)?,
                kind: r.get(2)?,
                project_id: r.get(3)?,
                actor: r.get(4)?,
                body_hash: r.get(5)?,
                prev_hash: r.get(6)?,
                hash: r.get(7)?,
                body: r.get(8)?,
                erased: r.get(9)?,
            })
        },
    )
    .optional()
}

/// RFC 5424's time: UTC, to the millisecond.
fn timestamp(ms: i64) -> String {
    format!(
        "{}.{:03}Z",
        crate::tabular::iso_utc(ms).trim_end_matches('Z'),
        ms.rem_euclid(1000)
    )
}

/// A MSGID: printable US-ASCII without spaces, at most 32 characters.
fn msgid(kind: &str) -> String {
    let id: String = kind
        .chars()
        .filter(|c| c.is_ascii_graphic())
        .take(32)
        .collect();
    if id.is_empty() {
        "-".into()
    } else {
        id
    }
}

/// The record as one RFC 5424 message, without framing. Its MSG is the
/// record as JSON, UTF-8 behind a byte-order mark: the fields its hash
/// covers, the hash itself, and its body as the ledger keeps it (the text
/// whose SHA-256 is `bodyHash`), unless the body was erased or is longer
/// than `limit`.
pub fn message(r: &Kept, limit: usize) -> Vec<u8> {
    let mut fields = Map::new();
    fields.insert("chain".into(), json!(r.chain));
    fields.insert("seq".into(), json!(r.seq));
    fields.insert("atMs".into(), json!(r.at_ms));
    fields.insert("kind".into(), json!(r.kind));
    fields.insert("projectId".into(), json!(r.project_id));
    fields.insert("actor".into(), json!(r.actor));
    fields.insert("bodyHash".into(), json!(r.body_hash));
    fields.insert("prevHash".into(), json!(r.prev_hash));
    fields.insert("hash".into(), json!(r.hash));
    let header = format!(
        "<{PRI}>1 {} - {APP_NAME} - {} - \u{feff}",
        timestamp(r.at_ms),
        msgid(&r.kind)
    );
    let build = |fields: &Map<String, Value>| {
        let mut out = header.clone().into_bytes();
        out.extend_from_slice(ledger::canonical(&Value::Object(fields.clone())).as_bytes());
        out
    };
    match (&r.erased, &r.body) {
        (Some(reason), _) => {
            fields.insert("erased".into(), json!(reason));
        }
        (None, Some(body)) => {
            let mut whole = fields.clone();
            whole.insert("body".into(), json!(body));
            let out = build(&whole);
            if out.len() <= limit {
                return out;
            }
            fields.insert(
                "bodyOmitted".into(),
                json!({ "length": body.len(), "limit": limit }),
            );
        }
        (None, None) => {}
    }
    build(&fields)
}

/// Octet counting (RFC 6587 3.4.1, RFC 5425 4.3): the length, a space,
/// the message.
fn framed(message: &[u8]) -> Vec<u8> {
    let mut out = format!("{} ", message.len()).into_bytes();
    out.extend_from_slice(message);
    out
}

// ---------------------------------------------------------------- connection

enum Link {
    Tcp(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
    Udp(UdpSocket),
}

fn tls_config(ca_pem: Option<&str>) -> Result<Arc<rustls::ClientConfig>, String> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let extra = match ca_pem {
        Some(pem) => certificates(pem)?,
        None => Vec::new(),
    };
    // The system's trusted certificates and the one CA the person gave;
    // the name and the chain are always checked.
    let verifier =
        rustls_platform_verifier::Verifier::new_with_extra_roots(extra, provider.clone())
            .map_err(|e| format!("The system’s trusted certificates could not be read: {e}"))?;
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    Ok(Arc::new(config))
}

fn addresses(to: &Destination) -> Result<Vec<SocketAddr>, String> {
    let found: Vec<SocketAddr> = (to.host.as_str(), to.port)
        .to_socket_addrs()
        .map_err(|e| format!("{} could not be found: {e}", to.host))?
        .collect();
    if found.is_empty() {
        return Err(format!("{} could not be found.", to.host));
    }
    Ok(found)
}

fn connect(to: &Destination) -> Result<TcpStream, String> {
    let mut last = String::new();
    for addr in addresses(to)? {
        match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(s) => {
                s.set_read_timeout(Some(IO_TIMEOUT))
                    .map_err(|e| e.to_string())?;
                s.set_write_timeout(Some(IO_TIMEOUT))
                    .map_err(|e| e.to_string())?;
                let _ = s.set_nodelay(true);
                return Ok(s);
            }
            Err(e) => last = format!("{}:{} did not answer: {e}", to.host, to.port),
        }
    }
    Err(last)
}

impl Link {
    fn open(to: &Destination) -> Result<Link, String> {
        match to.transport {
            Transport::Tcp => Ok(Link::Tcp(connect(to)?)),
            Transport::Udp => {
                let addr = addresses(to)?[0];
                let local: SocketAddr = if addr.is_ipv4() {
                    ([0, 0, 0, 0], 0).into()
                } else {
                    (std::net::Ipv6Addr::UNSPECIFIED, 0).into()
                };
                let s = UdpSocket::bind(local).map_err(|e| e.to_string())?;
                s.connect(addr).map_err(|e| e.to_string())?;
                Ok(Link::Udp(s))
            }
            Transport::Tls => {
                let config = tls_config(to.ca_pem.as_deref())?;
                let name =
                    rustls_pki_types::ServerName::try_from(to.host.clone()).map_err(|_| {
                        format!(
                            "{} is not a name a certificate can be checked against.",
                            to.host
                        )
                    })?;
                let conn =
                    rustls::ClientConnection::new(config, name).map_err(|e| e.to_string())?;
                let mut tls = rustls::StreamOwned::new(conn, connect(to)?);
                // The handshake now, so a certificate that is refused is
                // said before any record is counted as sent.
                while tls.conn.is_handshaking() {
                    tls.conn.complete_io(&mut tls.sock).map_err(|e| {
                        format!("The TLS connection to {}:{} failed: {e}", to.host, to.port)
                    })?;
                }
                Ok(Link::Tls(Box::new(tls)))
            }
        }
    }

    /// Whether the server still holds the connection: a syslog server
    /// sends nothing, so a read that would block means it is there. The end
    /// of the stream means it closed it after reading what it was sent; a
    /// reset, or an error, means what it was sent may not have been read.
    fn health(&mut self) -> Health {
        let mut byte = [0u8; 1];
        let (sock, outcome) = match self {
            Link::Udp(_) => return Health::Open,
            Link::Tcp(s) => {
                if s.set_nonblocking(true).is_err() {
                    return Health::Broken;
                }
                let r = s.peek(&mut byte);
                (s as &TcpStream, r)
            }
            Link::Tls(t) => {
                if t.sock.set_nonblocking(true).is_err() {
                    return Health::Broken;
                }
                let r = t.read(&mut byte);
                (&t.sock, r)
            }
        };
        // A reset that came after the end of the stream is kept as the
        // socket's error, not returned by the read.
        let ended = || {
            if matches!(sock.take_error(), Ok(None)) {
                Health::Closed
            } else {
                Health::Broken
            }
        };
        let health = match outcome {
            Ok(0) => ended(),
            Ok(_) => Health::Open,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Health::Open,
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => ended(),
            Err(_) => Health::Broken,
        };
        if health == Health::Open && sock.set_nonblocking(false).is_err() {
            return Health::Broken;
        }
        health
    }

    fn send(&mut self, message: &[u8]) -> std::io::Result<()> {
        self.send_within(message, IO_TIMEOUT)
    }

    /// Writes one message, whole within `within` or not at all: a server
    /// that keeps reading, only slowly, does not hold the gate longer than
    /// that, however much each write moves. A message not written whole
    /// fails the connection, so it is dropped and opened again.
    fn send_within(&mut self, message: &[u8], within: Duration) -> std::io::Result<()> {
        let deadline = std::time::Instant::now() + within;
        match self {
            Link::Udp(s) => {
                let n = s.send(message)?;
                if n != message.len() {
                    return Err(std::io::Error::other("the datagram was cut short"));
                }
                Ok(())
            }
            Link::Tcp(s) => write_by(s, &framed(message), deadline),
            Link::Tls(t) => {
                // Sealed here, then written by the same deadline: rustls's
                // own writing loops on the socket without one.
                let plain = framed(message);
                let mut wire = Vec::with_capacity(plain.len() + plain.len() / 8 + 64);
                let mut at = 0;
                while at < plain.len() {
                    let n = t.conn.writer().write(&plain[at..])?;
                    at += n;
                    let mut drained = false;
                    while t.conn.wants_write() {
                        t.conn.write_tls(&mut wire)?;
                        drained = true;
                    }
                    if n == 0 && !drained {
                        return Err(std::io::Error::other("the TLS connection took nothing"));
                    }
                }
                write_by(&mut t.sock, &wire, deadline)
            }
        }
    }
}

/// Writes all of `data` before `deadline`, or fails: each write is given
/// only the time left.
fn write_by(
    sock: &mut TcpStream,
    mut data: &[u8],
    deadline: std::time::Instant,
) -> std::io::Result<()> {
    while !data.is_empty() {
        #[cfg(test)]
        let looked = std::time::Instant::now();
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "the message was not taken in time",
            ));
        }
        sock.set_write_timeout(Some(left))?;
        #[cfg(test)]
        write_times::given(looked, sock.write_timeout().ok().flatten(), deadline);
        match sock.write(data) {
            Ok(0) => return Err(std::io::ErrorKind::WriteZero.into()),
            Ok(n) => data = &data[n..],
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// What each write of a message was given, for a test on the thread that
/// asked: when the time left was looked at, the timeout the socket held for
/// the write, and the message's deadline. A test checks every write was
/// begun in time and given no more than the time left, which does not
/// depend on how busy the machine is.
#[cfg(test)]
pub(crate) mod write_times {
    use std::cell::RefCell;
    use std::time::{Duration, Instant};

    pub(crate) struct Given {
        pub(crate) looked: Instant,
        pub(crate) timeout: Option<Duration>,
        pub(crate) deadline: Instant,
    }

    thread_local! {
        static GIVEN: RefCell<Option<Vec<Given>>> = const { RefCell::new(None) };
    }

    /// From now on, this thread's writes are kept.
    pub(crate) fn watch() {
        GIVEN.with(|g| *g.borrow_mut() = Some(Vec::new()));
    }

    pub(crate) fn given(looked: Instant, timeout: Option<Duration>, deadline: Instant) {
        GIVEN.with(|g| {
            if let Some(kept) = g.borrow_mut().as_mut() {
                kept.push(Given {
                    looked,
                    timeout,
                    deadline,
                });
            }
        });
    }

    /// The writes kept since [`watch`], which stops keeping them.
    pub(crate) fn taken() -> Vec<Given> {
        GIVEN.with(|g| g.borrow_mut().take().unwrap_or_default())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Health {
    Open,
    /// The server closed it after reading what it was sent.
    Closed,
    /// Reset, or failed: what was sent over it may not have been read.
    Broken,
}

/// A connection, the generation it was opened for, and the cursor before
/// the first record sent over it: where sending starts again if the
/// server resets it. None over UDP, which promises nothing.
struct Open {
    generation: i64,
    link: Link,
    first: Option<(i64, String)>,
}

/// The connections the worker holds, one per project.
#[derive(Default)]
pub struct Links(HashMap<String, Open>);

impl Links {
    fn drop_all_but(&mut self, keep: &[(String, i64)]) {
        self.0
            .retain(|p, o| keep.iter().any(|(k, kg)| k == p && *kg == o.generation));
    }
}

/// Per project: held while a record is checked and written, and while
/// forwarding is turned off, so that once turning off returns nothing more
/// is written.
fn gate(project_id: &str) -> Arc<Mutex<()>> {
    static GATES: std::sync::OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> =
        std::sync::OnceLock::new();
    let mut gates = GATES
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    gates.entry(project_id.to_string()).or_default().clone()
}

/// The cursor goes back to before the first record sent over a connection
/// the server reset, so those records are sent again; only under the same
/// generation, and never forward.
fn send_again_from(
    state: &AppState,
    project_id: &str,
    generation: i64,
    (seq, hash): &(i64, String),
) -> Result<(), String> {
    let conn = state
        .db
        .lock()
        .map_err(|_| "the database is busy".to_string())?;
    conn.execute(
        "UPDATE syslog_forward SET sent_seq = ?1, sent_hash = ?2 WHERE project_id = ?3 AND generation = ?4 AND enabled = 1 AND sent_seq > ?1",
        params![seq, hash, project_id, generation],
    )
    .map_err(db_err)?;
    Ok(())
}

fn failed(state: &AppState, project_id: &str, generation: i64, why: &str) -> String {
    if let Ok(conn) = state.db.lock() {
        let _ = conn.execute(
            "UPDATE syslog_forward SET last_error = ?1, last_error_ms = ?2 WHERE project_id = ?3 AND generation = ?4",
            params![why, super::now_ms(), project_id, generation],
        );
    }
    why.to_string()
}

/// Sends a project's records from its cursor on, up to a batch, while
/// forwarding stays on: what is on, and the record, are read again just
/// before each record is written, so turning it off stops the next one.
/// Returns how many were sent; an error says why it stopped, and is kept
/// for the page.
pub fn pump(state: &AppState, project_id: &str, links: &mut Links) -> Result<usize, String> {
    let chain = ledger::project_chain(project_id);
    let mut sent = 0;
    while sent < BATCH {
        let (c, kept_here) = {
            let conn = state
                .db
                .lock()
                .map_err(|_| "the database is busy".to_string())?;
            (
                config(&conn, project_id)
                    .map_err(db_err)?
                    .filter(|c| c.enabled),
                local_only(&conn, project_id),
            )
        };
        let Some(c) = c else {
            links.0.remove(project_id);
            return Ok(sent);
        };
        if kept_here {
            links.0.remove(project_id);
            let gate = gate(project_id);
            let _held = gate.lock().unwrap_or_else(|e| e.into_inner());
            off_for_local_only(state, project_id)?;
            return Err(LOCAL_ONLY_TURNED_OFF.into());
        }
        if let Some(open) = links.0.get_mut(project_id) {
            let health = if open.generation == c.generation {
                open.link.health()
            } else {
                Health::Closed
            };
            if health != Health::Open {
                let gone = links.0.remove(project_id);
                if let Some(first) = gone
                    .filter(|o| health == Health::Broken && o.generation == c.generation)
                    .and_then(|o| o.first)
                {
                    send_again_from(state, project_id, c.generation, &first)?;
                    continue;
                }
            }
        }
        let next = {
            let conn = state
                .db
                .lock()
                .map_err(|_| "the database is busy".to_string())?;
            next_record(&conn, &chain, c.sent_seq).map_err(db_err)?
        };
        if next.is_none() {
            return Ok(sent);
        }
        if !links.0.contains_key(project_id) {
            let link = Link::open(&c.destination)
                .map_err(|e| failed(state, project_id, c.generation, &e))?;
            links.0.insert(
                project_id.to_string(),
                Open {
                    generation: c.generation,
                    link,
                    first: None,
                },
            );
        }
        let gate = gate(project_id);
        let _held = gate.lock().unwrap_or_else(|e| e.into_inner());
        // Until the record is written, no change to local only is saved.
        let _sending = SENDING.read().unwrap_or_else(|e| e.into_inner());
        // Opening the connection can take seconds: read the row and the
        // record again, so a turning off, on again or an erasure meanwhile
        // is honoured.
        let record = {
            let conn = state
                .db
                .lock()
                .map_err(|_| "the database is busy".to_string())?;
            if local_only(&conn, project_id) {
                drop(conn);
                links.0.remove(project_id);
                off_for_local_only(state, project_id)?;
                return Err(LOCAL_ONLY_TURNED_OFF.into());
            }
            match config(&conn, project_id).map_err(db_err)? {
                Some(now)
                    if now.enabled
                        && now.generation == c.generation
                        && now.sent_seq == c.sent_seq =>
                {
                    next_record(&conn, &chain, c.sent_seq).map_err(db_err)?
                }
                _ => None,
            }
        };
        let Some(record) = record else {
            // Changed meanwhile: the next turn reads what is on now.
            continue;
        };
        let Some(open) = links.0.get_mut(project_id) else {
            continue;
        };
        #[cfg(test)]
        writing::began(c.destination.port);
        let written = open
            .link
            .send(&message(&record, c.destination.transport.limit()));
        #[cfg(test)]
        writing::ended(c.destination.port);
        if let Err(e) = written {
            if let Some(first) = links.0.remove(project_id).and_then(|o| o.first) {
                send_again_from(state, project_id, c.generation, &first)?;
            }
            return Err(failed(
                state,
                project_id,
                c.generation,
                &format!(
                    "Sending to {}:{} failed: {e}",
                    c.destination.host, c.destination.port
                ),
            ));
        }
        if c.destination.transport != Transport::Udp && open.first.is_none() {
            open.first = Some((record.seq - 1, record.prev_hash.clone()));
        }
        let moved = {
            let conn = state
                .db
                .lock()
                .map_err(|_| "the database is busy".to_string())?;
            conn.execute(
                "UPDATE syslog_forward SET sent_seq = ?1, sent_hash = ?2, last_sent_ms = ?3, last_error = NULL, last_error_ms = NULL
                 WHERE project_id = ?4 AND generation = ?5 AND enabled = 1 AND sent_seq = ?6",
                params![record.seq, record.hash, super::now_ms(), project_id, c.generation, c.sent_seq],
            )
            .map_err(db_err)?
        };
        if moved == 0 {
            links.0.remove(project_id);
            return Ok(sent);
        }
        sent += 1;
    }
    Ok(sent)
}

// -------------------------------------------------------------------- worker

/// The worker's bell, and whether its last pass found anything to send to:
/// while nothing is forwarded it sleeps on the bell, untimed, and only
/// turning forwarding on (or a policy that sets it) wakes it.
#[derive(Default)]
pub(crate) struct Worker {
    bell: super::bell::Bell,
    awake: AtomicBool,
    /// Passes finished, and whether the last found anything to forward,
    /// read together by the tests that count them.
    #[cfg(test)]
    last: Mutex<(u64, bool)>,
}

impl Worker {
    const fn new() -> Worker {
        Worker {
            bell: super::bell::Bell::new(),
            awake: AtomicBool::new(false),
            #[cfg(test)]
            last: Mutex::new((0, false)),
        }
    }
}

static WORKER: Worker = Worker::new();

#[cfg(test)]
thread_local! {
    /// A test's own worker, rung from the test's thread in place of the
    /// application's: tests run side by side and never ring one another's.
    static TEST_WORKER: std::cell::RefCell<Option<Arc<Worker>>> = const { std::cell::RefCell::new(None) };
}

fn with_worker(f: impl FnOnce(&Worker)) {
    #[cfg(test)]
    if let Some(w) = TEST_WORKER.with(|t| t.borrow().clone()) {
        return f(&w);
    }
    f(&WORKER)
}

/// Tells the worker a record was written, so it does not wait for its
/// next look. Asleep, with nothing forwarded, it is left asleep: a record
/// written then is never sent.
pub fn wake() {
    with_worker(|w| {
        if w.awake.load(Ordering::SeqCst) {
            w.bell.ring();
        }
    });
}

/// Tells the worker forwarding was turned on or off, or the policy that
/// may set it was read again: it wakes whether or not it was asleep.
pub fn switched() {
    with_worker(|w| w.bell.ring());
}

/// Ends the worker at its next wait, its connections closed.
pub fn stop() {
    with_worker(|w| w.bell.stop());
}

/// Per project: the generation, when to try next, how long to wait after that.
type Retry = HashMap<String, (i64, i64, i64)>;

/// One look: local only and the policy followed, then each project whose
/// forwarding is on sent to, unless it waits to try again. Returns whether
/// there is anything to forward, which is whether to look again. A pass
/// that could not read which projects forward knows nothing, so it changes
/// nothing and looks again.
fn pass(state: &AppState, links: &mut Links, retry: &mut Retry) -> bool {
    // Local only that came on since the last pass, written to or not, and
    // whatever the wait before the next attempt.
    follow_local_only(state);
    crate::policy::follow_audit_syslog(state);
    let read = match state.db.lock() {
        Ok(c) => enabled_projects(&c).map_err(|e| e.to_string()),
        Err(_) => Err("the database lock is poisoned".to_string()),
    };
    let on = match read {
        Ok(on) => on,
        Err(e) => {
            crate::applog::warn(
                "forward",
                &format!("which projects forward could not be read: {e}"),
            );
            return true;
        }
    };
    links.drop_all_but(&on);
    retry.retain(|p, (g, _, _)| on.iter().any(|(k, kg)| k == p && kg == g));
    for (project, generation) in &on {
        let now = super::now_ms();
        if retry.get(project).is_some_and(|(_, at, _)| now < *at) {
            continue;
        }
        match pump(state, project, links) {
            Ok(_) => {
                retry.remove(project);
            }
            Err(e) => {
                let wait = retry
                    .get(project)
                    .map(|(_, _, w)| (w * 2).min(MAX_BACKOFF_MS))
                    .unwrap_or(2_000);
                retry.insert(project.clone(), (*generation, now + wait, wait));
                crate::applog::warn("forward", &e);
            }
        }
    }
    // A policy that forwards turns on projects made from now on too.
    !on.is_empty() || crate::policy::audit_destination().is_some()
}

/// The worker's loop until its bell is stopped: a pass at once, then one
/// every [`POLL`] or when rung while anything is forwarded, and none at all
/// while nothing is until it is rung.
fn run(state: &AppState, w: &Worker) {
    let mut links = Links::default();
    let mut retry = Retry::new();
    loop {
        let busy = pass(state, &mut links, &mut retry);
        // Set before the wait: a record written or forwarding turned on
        // after the pass looked rings the bell, and the wait returns.
        w.awake.store(busy, Ordering::SeqCst);
        #[cfg(test)]
        {
            let mut last = w.last.lock().unwrap_or_else(|e| e.into_inner());
            *last = (last.0 + 1, busy);
        }
        if !w.bell.wait(busy.then_some(POLL)) {
            return;
        }
    }
}

/// The worker: sends each project's records while its forwarding is on,
/// waits longer between attempts while its server cannot be reached, and
/// closes a connection on its first pass after its forwarding is turned
/// off. With nothing forwarded it sleeps until forwarding is turned on.
pub fn start(app: AppHandle) {
    let spawned = std::thread::Builder::new()
        .name("ledger-forward".into())
        .spawn(move || run(&app.state::<AppState>(), &WORKER));
    if let Err(e) = spawned {
        crate::applog::warn(
            "forward",
            &format!("the forwarding worker could not start: {e}"),
        );
    }
}

// ------------------------------------------------------------------ commands

/// The project the page was sent from, refused unless it is the one open:
/// a page left over from a project since closed, or a switch that ran
/// first, never reads or sets another project's forwarding.
fn the_pages_project(state: &AppState, project_id: &str) -> CmdResult<String> {
    let open = open_project(state)
        .ok_or_else(|| "Open a project first: forwarding is set per project.".to_string())?;
    crate::commands::not_another_project(state, project_id)?;
    Ok(open)
}

/// The forwarding of the project whose page asks, which is the open one.
#[tauri::command(async)]
pub fn forward_status(state: State<'_, AppState>, project_id: String) -> CmdResult<Status> {
    forward_status_for(&state, &project_id)
}

/// [`forward_status`], without the window.
pub fn forward_status_for(state: &AppState, project_id: &str) -> CmdResult<Status> {
    let project = the_pages_project(state, project_id)?;
    let conn = state.db.lock().map_err(db_err)?;
    status(&conn, &project).map_err(db_err)
}

/// Turns the forwarding of the project whose page asks, which is the open
/// one, on to a server, or off. Both are records in the project's chain:
/// turning on is the first record the server receives, and turning off is
/// written after the last.
#[tauri::command(async)]
pub fn forward_set(
    state: State<'_, AppState>,
    project_id: String,
    enabled: bool,
    host: Option<String>,
    port: Option<u16>,
    transport: Option<String>,
    ca_pem: Option<String>,
) -> CmdResult<Status> {
    forward_set_for(
        &state,
        &project_id,
        enabled,
        host.as_deref(),
        port,
        transport.as_deref(),
        ca_pem.as_deref(),
    )
}

/// [`forward_set`], without the window.
pub fn forward_set_for(
    state: &AppState,
    project_id: &str,
    enabled: bool,
    host: Option<&str>,
    port: Option<u16>,
    transport: Option<&str>,
    ca_pem: Option<&str>,
) -> CmdResult<Status> {
    let project = the_pages_project(state, project_id)?;
    set(state, &project, enabled, host, port, transport, ca_pem)
}

/// [`forward_set`] for a project named.
pub fn set(
    state: &AppState,
    project_id: &str,
    enabled: bool,
    host: Option<&str>,
    port: Option<u16>,
    transport: Option<&str>,
    ca_pem: Option<&str>,
) -> CmdResult<Status> {
    crate::policy::permit_forward_setting()?;
    let none = redact::Secrets::default();
    if enabled {
        let transport = Transport::parse(transport.unwrap_or("tls"))?;
        let to = Destination::checked(host.unwrap_or_default(), port, transport, ca_pem)?;
        let turned = {
            let conn = state.db.lock().map_err(db_err)?;
            if crate::db::load_project(&conn, project_id)
                .map_err(db_err)?
                .is_none()
            {
                return Err("That project no longer exists.".into());
            }
            if local_only(&conn, project_id) {
                return Err(LOCAL_ONLY_REFUSAL.into());
            }
            turn_on(&conn, project_id, &to, super::now_ms())?
        };
        if turned {
            let body = json!({ "host": to.host, "port": to.port, "transport": to.transport.word(), "caCertificate": to.ca_pem.is_some(), "osAccount": ledger::os_account() });
            ledger::note_logged(
                state,
                &none,
                Some(project_id),
                ON_KIND,
                ledger::ENGINEER,
                body,
            );
        }
    } else {
        let gate = gate(project_id);
        let _held = gate.lock().unwrap_or_else(|e| e.into_inner());
        let (was_on, before) = {
            let conn = state.db.lock().map_err(db_err)?;
            let before = status(&conn, project_id).map_err(db_err)?;
            (turn_off(&conn, project_id)?, before)
        };
        if was_on {
            let body = json!({ "host": before.host, "port": before.port, "transport": before.transport.word(), "sentSeq": before.sent_seq, "notSent": before.pending, "osAccount": ledger::os_account() });
            ledger::note_logged(
                state,
                &none,
                Some(project_id),
                OFF_KIND,
                ledger::ENGINEER,
                body,
            );
        }
    }
    switched();
    let conn = state.db.lock().map_err(db_err)?;
    status(&conn, project_id).map_err(db_err)
}

#[cfg(test)]
#[path = "forward_tests.rs"]
mod tests;
