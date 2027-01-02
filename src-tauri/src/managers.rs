//! The managers Corelens reads from beside the devices themselves: an FMC
//! on premises, a cloud-delivered FMC, and Cisco ISE.
//!
//! **The connections are a project's**, like its logins and its Meraki
//! scope: each customer's FMC and ISE are set up in that project's
//! Settings, and only the project open reaches them. Nothing here lists,
//! opens, tests or changes another project's connection, and a deleted
//! project takes its connections with it. The login or API token is sealed
//! under the vault's key, as a project's own logins are, in its own table
//! and opened only while the vault is unlocked; the page never receives it.
//!
//! Connections saved before they were a project's (rows with no project)
//! are offered in every project's Settings, to be copied into that project
//! with their secret and kept certificates, or deleted. Nothing reads
//! through them, and none is given to a project by itself. Each connection keeps the
//! certificate fingerprint the person approved (and, for ISE, the ERS
//! port's), and a different certificate later stops the login being sent:
//! the reads and Diagnose refuse and never keep the new one. Test
//! connection in Settings ([`manager_connection_test`]) shows a new or
//! changed certificate and sends the login only after the person trusts
//! the fingerprint shown, which is then kept.
//!
//! Every read is a GET. The assistant's tools here go through the same
//! gate, redaction, audit record and ledger as every other tool; Diagnose
//! adds what the managers say to a run as devices of their own
//! ([`diagnose_inputs`]).

use std::collections::BTreeMap;
use std::net::Ipv4Addr;

use corelens_collect::api::fmc_troubleshoot::{self as fmct, Flow, Fmc, Objects};
use corelens_collect::api::{conntest, ApiError, PinPolicy};
use corelens_diagnose::model::{DeviceInput, Output};
use corelens_discover::vault::{self, SealedSecret};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::State;
use zeroize::Zeroizing;

use crate::commands::AppState;
use crate::mcp::{Host, Raw};
use crate::vault_commands::db_err;

type CmdResult<T> = Result<T, String>;

/// The kinds of connection.
pub const KINDS: [&str; 3] = ["fmc", "cdfmc", "ise"];

/// The assistant's tools that read a manager.
pub const TOOLS: &[&str] = &[
    "fmc_device_health",
    "fmc_interfaces",
    "fmc_deployment_state",
    "fmc_access_rules",
    "fmc_nat",
    "fmc_routes",
    "fmc_vpn_status",
    "fmc_ha_state",
    "ise_auth_failures",
    "ise_sessions",
];

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// The project a connection saved before connections were a project's is
/// kept under: none.
const BEFORE: &str = "";

/// The table. Idempotent; made where it is first used. A table from before
/// connections were a project's gains the column, every row it held left
/// with no project.
fn table(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS manager_connections (
            id TEXT PRIMARY KEY,
            kind TEXT NOT NULL,
            label TEXT NOT NULL,
            host TEXT NOT NULL,
            username TEXT NOT NULL,
            nonce BLOB NOT NULL,
            cipher BLOB NOT NULL,
            pin TEXT,
            pin_ers TEXT,
            saved_ms INTEGER NOT NULL,
            project_id TEXT NOT NULL DEFAULT ''
        );",
    )?;
    let has_project = conn
        .prepare(
            "SELECT 1 FROM pragma_table_info('manager_connections') WHERE name = 'project_id'",
        )?
        .exists([])?;
    if !has_project {
        conn.execute_batch(
            "ALTER TABLE manager_connections ADD COLUMN project_id TEXT NOT NULL DEFAULT '';",
        )?;
    }
    Ok(())
}

/// A connection as the page sees it: never its secret.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionSummary {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub host: String,
    pub username: String,
    /// Whether a certificate has been seen and is now required.
    pub pinned: bool,
}

struct Row {
    id: String,
    kind: String,
    label: String,
    host: String,
    username: String,
    nonce: Vec<u8>,
    cipher: Vec<u8>,
    pin: Option<String>,
    pin_ers: Option<String>,
}

/// The connections of `project`, and only those. [`BEFORE`] gives the
/// ones saved before connections were a project's.
fn rows(conn: &Connection, project: &str) -> rusqlite::Result<Vec<Row>> {
    table(conn)?;
    let mut st = conn.prepare(
        "SELECT id, kind, label, host, username, nonce, cipher, pin, pin_ers
         FROM manager_connections WHERE project_id = ?1 ORDER BY kind, label",
    )?;
    let out = st
        .query_map(params![project], |r| {
            Ok(Row {
                id: r.get(0)?,
                kind: r.get(1)?,
                label: r.get(2)?,
                host: r.get(3)?,
                username: r.get(4)?,
                nonce: r.get(5)?,
                cipher: r.get(6)?,
                pin: r.get(7)?,
                pin_ers: r.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(out)
}

/// The project's FMC and cloud-delivered FMC connections, by name, for
/// saying how a device is reached. Nothing is opened and no secret is read.
pub(crate) fn fmc_names(conn: &Connection, project: &str) -> Vec<String> {
    if project.trim().is_empty() {
        return Vec::new();
    }
    rows(conn, project)
        .unwrap_or_default()
        .into_iter()
        .filter(|r| r.kind == "fmc" || r.kind == "cdfmc")
        .map(|r| r.label)
        .collect()
}

/// Every connection's secret, whichever project's, for the redaction of
/// what a tool returns: hiding more than the open project's is safe.
pub(crate) fn secrets(conn: &Connection, key: &vault::VaultKey) -> Vec<String> {
    let every = || -> rusqlite::Result<Vec<(Vec<u8>, Vec<u8>)>> {
        table(conn)?;
        let mut st = conn.prepare("SELECT nonce, cipher FROM manager_connections")?;
        let out = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(out)
    };
    every()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(nonce, cipher)| {
            vault::open(
                key,
                &SealedSecret {
                    nonce,
                    ciphertext: cipher,
                },
            )
            .ok()
        })
        .collect()
}

/// How many connections are saved, whoever's: what discarding the vault
/// takes besides the logins.
pub(crate) fn count(conn: &Connection) -> rusqlite::Result<usize> {
    table(conn)?;
    conn.query_row("SELECT count(*) FROM manager_connections", [], |r| {
        r.get::<_, i64>(0)
    })
    .map(|n| n as usize)
}

/// Removes every connection, as the vault they were sealed under goes.
pub(crate) fn discard(conn: &Connection) -> rusqlite::Result<usize> {
    table(conn)?;
    conn.execute("DELETE FROM manager_connections", [])
}

/// Removes a project's connections, as the project goes.
pub(crate) fn forget_project(conn: &Connection, project: &str) -> rusqlite::Result<usize> {
    if project.is_empty() {
        return Ok(0);
    }
    table(conn)?;
    conn.execute(
        "DELETE FROM manager_connections WHERE project_id = ?1",
        params![project],
    )
}

/// Removes the connections of projects that no longer exist. The ones
/// saved before connections were a project's are left for the person.
pub(crate) fn purge_orphans(conn: &Connection) -> rusqlite::Result<usize> {
    table(conn)?;
    conn.execute(
        "DELETE FROM manager_connections WHERE project_id <> '' AND project_id NOT IN (SELECT id FROM projects)",
        [],
    )
}

/// The project a command from the page is for: the one it names, which
/// may not be another than the one open. A connection belongs to one
/// project; the start screen has none.
fn project_of(state: &AppState, project_id: &str) -> CmdResult<String> {
    crate::commands::not_another_project(state, project_id)?;
    let p = project_id.trim();
    if p.is_empty() {
        return Err(
            "Open a project first: an FMC or ISE connection belongs to one project.".into(),
        );
    }
    Ok(p.to_string())
}

fn summary(r: Row) -> ConnectionSummary {
    ConnectionSummary {
        id: r.id,
        kind: r.kind,
        label: r.label,
        host: r.host,
        username: r.username,
        pinned: r.pin.is_some(),
    }
}

/// The host a connection of `kind` may be saved with, as it is kept.
fn checked_host(kind: &str, host: &str) -> CmdResult<String> {
    let h = host
        .trim()
        .trim_start_matches("https://")
        .trim_end_matches('/')
        .to_ascii_lowercase();
    match kind {
        "cdfmc" => fmct::cdfmc_host(&h).map(str::to_string).ok_or_else(|| {
            let known: Vec<&str> = fmct::CDFMC_HOSTS.iter().map(|(_, h)| *h).collect();
            format!(
                "A cloud-delivered FMC is reached at one of Cisco's regional API hosts: {}.",
                known.join(", ")
            )
        }),
        "fmc" | "ise" if corelens_ise::host_ok(&h) && !h.contains('/') => Ok(h),
        "fmc" | "ise" => {
            Err("That is not an address or a host name (with an optional :port).".into())
        }
        _ => Err(format!("{kind} is not a kind of connection Corelens has.")),
    }
}

/// The open project's FMC and ISE connections.
#[tauri::command(async)]
pub fn manager_connections(
    state: State<'_, AppState>,
    project_id: String,
) -> CmdResult<Vec<ConnectionSummary>> {
    list(&state, &project_id)
}

fn list(state: &AppState, project_id: &str) -> CmdResult<Vec<ConnectionSummary>> {
    let project = project_of(state, project_id)?;
    let conn = state.db.lock().map_err(db_err)?;
    Ok(rows(&conn, &project)
        .map_err(db_err)?
        .into_iter()
        .map(summary)
        .collect())
}

/// The connections saved before they were a project's: offered in every
/// project's Settings to be used there or deleted. Names, hosts and users
/// only, as for the project's own.
#[tauri::command(async)]
pub fn manager_connections_before(
    state: State<'_, AppState>,
    project_id: String,
) -> CmdResult<Vec<ConnectionSummary>> {
    before(&state, &project_id)
}

fn before(state: &AppState, project_id: &str) -> CmdResult<Vec<ConnectionSummary>> {
    project_of(state, project_id)?;
    let conn = state.db.lock().map_err(db_err)?;
    Ok(rows(&conn, BEFORE)
        .map_err(db_err)?
        .into_iter()
        .map(summary)
        .collect())
}

/// Copies a connection saved before connections were a project's into the
/// open project: its name, host, user, sealed secret and kept certificates.
/// The one it was copied from stays, for other projects, until deleted.
#[tauri::command(async)]
pub fn manager_connection_adopt(
    state: State<'_, AppState>,
    project_id: String,
    id: String,
) -> CmdResult<String> {
    adopt(&state, &project_id, &id)
}

fn adopt(state: &AppState, project_id: &str, id: &str) -> CmdResult<String> {
    let project = project_of(state, project_id)?;
    let conn = state.db.lock().map_err(db_err)?;
    let Some(r) = rows(&conn, BEFORE)
        .map_err(db_err)?
        .into_iter()
        .find(|r| r.id == id)
    else {
        return Err("No such connection saved before connections were a project's.".into());
    };
    let already = rows(&conn, &project)
        .map_err(db_err)?
        .into_iter()
        .any(|o| o.kind == r.kind && o.host == r.host && o.label.eq_ignore_ascii_case(&r.label));
    if already {
        return Err(format!("{} is already in this project.", r.label));
    }
    let new_id = uuid::Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO manager_connections (id, kind, label, host, username, nonce, cipher, pin, pin_ers, saved_ms, project_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![new_id, r.kind, r.label, r.host, r.username, r.nonce, r.cipher, r.pin, r.pin_ers, now_ms(), project],
    )
    .map_err(db_err)?;
    Ok(new_id)
}

/// Deletes a connection saved before connections were a project's. The
/// copies projects made of it stay theirs.
#[tauri::command(async)]
pub fn manager_connection_delete_before(
    state: State<'_, AppState>,
    project_id: String,
    id: String,
) -> CmdResult<()> {
    delete_before(&state, &project_id, &id)
}

fn delete_before(state: &AppState, project_id: &str, id: &str) -> CmdResult<()> {
    project_of(state, project_id)?;
    let conn = state.db.lock().map_err(db_err)?;
    table(&conn).map_err(db_err)?;
    conn.execute(
        "DELETE FROM manager_connections WHERE id = ?1 AND project_id = ''",
        params![id],
    )
    .map_err(db_err)?;
    Ok(())
}

/// Saves a connection, its secret sealed under the vault's key. A changed
/// connection given no secret keeps the one it had; a changed host
/// forgets the certificate seen for the old one.
#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
pub fn manager_connection_save(
    state: State<'_, AppState>,
    project_id: String,
    id: Option<String>,
    kind: String,
    label: String,
    host: String,
    username: String,
    secret: Option<String>,
) -> CmdResult<String> {
    save(
        &state,
        &project_id,
        id,
        Fields {
            kind,
            label,
            host,
            username,
            secret,
        },
    )
}

/// A connection as the page sends it.
struct Fields {
    kind: String,
    label: String,
    host: String,
    username: String,
    secret: Option<String>,
}

fn save(state: &AppState, project_id: &str, id: Option<String>, f: Fields) -> CmdResult<String> {
    let project = project_of(state, project_id)?;
    let Fields {
        kind,
        label,
        host,
        username,
        secret,
    } = f;
    if !KINDS.contains(&kind.as_str()) {
        return Err(format!("{kind} is not a kind of connection Corelens has."));
    }
    let host = checked_host(&kind, &host)?;
    let label = label.trim().chars().take(80).collect::<String>();
    if label.is_empty() {
        return Err("Give the connection a name.".into());
    }
    let username = if kind == "cdfmc" {
        String::new()
    } else {
        let u = username.trim().to_string();
        if u.is_empty() || u.len() > 128 {
            return Err("Give the user name the connection signs in with.".into());
        }
        u
    };
    let guard = state.vault_key.lock().map_err(db_err)?;
    let key = guard
        .as_ref()
        .ok_or_else(|| vault::VaultError::Locked.to_string())?;
    let conn = state.db.lock().map_err(db_err)?;
    table(&conn).map_err(db_err)?;
    // Only one of this project's own connections is changed: an id of
    // another project's, or of one saved before, makes a new one here.
    let was: Option<(String, String)> = match &id {
        Some(i) => conn
            .query_row(
                "SELECT host, kind FROM manager_connections WHERE id = ?1 AND project_id = ?2",
                params![i, project],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(db_err)?,
        None => None,
    };
    let id = match (&id, &was) {
        (Some(i), Some(_)) => i.clone(),
        _ => uuid::Uuid::new_v4().to_string(),
    };
    let secret = secret.filter(|s| !s.is_empty());
    match (secret, &was) {
        (Some(s), _) => {
            if s.chars().any(|c| c.is_control()) || s.len() > 4096 {
                return Err("The password or token is not one line.".into());
            }
            let sealed = vault::seal(key, &s).map_err(|e| e.to_string())?;
            conn.execute(
                "INSERT INTO manager_connections (id, kind, label, host, username, nonce, cipher, pin, pin_ers, saved_ms, project_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, NULL, ?8, ?9)
                 ON CONFLICT(id) DO UPDATE SET kind = ?2, label = ?3, host = ?4, username = ?5, nonce = ?6, cipher = ?7, saved_ms = ?8
                 WHERE manager_connections.project_id = ?9",
                params![id, kind, label, host, username, sealed.nonce, sealed.ciphertext, now_ms(), project],
            )
            .map_err(db_err)?;
        }
        (None, Some(_)) => {
            conn.execute(
                "UPDATE manager_connections SET kind = ?2, label = ?3, host = ?4, username = ?5, saved_ms = ?6 WHERE id = ?1 AND project_id = ?7",
                params![id, kind, label, host, username, now_ms(), project],
            )
            .map_err(db_err)?;
        }
        (None, None) => return Err("Give the password or API token.".into()),
    }
    if let Some((old_host, old_kind)) = was {
        if old_host != host || old_kind != kind {
            conn.execute(
                "UPDATE manager_connections SET pin = NULL, pin_ers = NULL WHERE id = ?1 AND project_id = ?2",
                params![id, project],
            )
            .map_err(db_err)?;
        }
    }
    Ok(id)
}

/// Removes one of the open project's connections.
#[tauri::command(async)]
pub fn manager_connection_delete(
    state: State<'_, AppState>,
    project_id: String,
    id: String,
) -> CmdResult<()> {
    delete(&state, &project_id, &id)
}

fn delete(state: &AppState, project_id: &str, id: &str) -> CmdResult<()> {
    let project = project_of(state, project_id)?;
    let conn = state.db.lock().map_err(db_err)?;
    table(&conn).map_err(db_err)?;
    conn.execute(
        "DELETE FROM manager_connections WHERE id = ?1 AND project_id = ?2",
        params![id, project],
    )
    .map_err(db_err)?;
    Ok(())
}

/// Forgets the certificates a connection was shown, after the person has
/// checked that a new one is genuine: the next connection records it.
#[tauri::command(async)]
pub fn manager_connection_forget_pin(
    state: State<'_, AppState>,
    project_id: String,
    id: String,
) -> CmdResult<()> {
    forget_pin(&state, &project_id, &id)
}

fn forget_pin(state: &AppState, project_id: &str, id: &str) -> CmdResult<()> {
    let project = project_of(state, project_id)?;
    let conn = state.db.lock().map_err(db_err)?;
    table(&conn).map_err(db_err)?;
    conn.execute(
        "UPDATE manager_connections SET pin = NULL, pin_ers = NULL WHERE id = ?1 AND project_id = ?2",
        params![id, project],
    )
    .map_err(db_err)?;
    Ok(())
}

// ------------------------------------------------------------ opening

/// A connection with its secret, for the length of one read.
pub struct Opened {
    pub id: String,
    /// The project it belongs to.
    project: String,
    pub kind: String,
    pub label: String,
    pub host: String,
    pub username: String,
    secret: Zeroizing<String>,
    pin: Option<String>,
    pin_ers: Option<String>,
}

/// The connection of `project` of one of `kinds` named `name` (its name or
/// host), or the only one it has. No other project's is ever opened.
pub fn open(
    state: &AppState,
    project: &str,
    kinds: &[&str],
    name: Option<&str>,
) -> Result<Opened, String> {
    let project = project.trim();
    if project.is_empty() {
        return Err(
            "No project is open, and an FMC or ISE connection belongs to one project.".into(),
        );
    }
    let guard = state.vault_key.lock().map_err(db_err)?;
    let key = guard
        .as_ref()
        .ok_or_else(|| crate::mcp::vault_closed(state, "no FMC or ISE login can be used", "."))?;
    let all: Vec<Row> = {
        let conn = state.db.lock().map_err(db_err)?;
        rows(&conn, project).map_err(db_err)?
    }
    .into_iter()
    .filter(|r| kinds.contains(&r.kind.as_str()))
    .collect();
    let what = if kinds.contains(&"ise") { "ISE" } else { "FMC" };
    let saved = all
        .iter()
        .map(|r| format!("{} ({})", r.label, r.host))
        .collect::<Vec<_>>()
        .join(", ");
    let names = || saved.clone();
    let chosen = match name.map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => all.into_iter().find(|r| {
            r.label.eq_ignore_ascii_case(n) || r.host.eq_ignore_ascii_case(n) || r.id == n
        }),
        None if all.len() == 1 => all.into_iter().next(),
        None if all.is_empty() => None,
        None => {
            return Err(format!(
                "More than one {what} connection is saved: name one of {}.",
                names()
            ))
        }
    };
    let Some(r) = chosen else {
        return Err(format!(
            "No such {what} connection is saved in this project. The engineer adds one in the project's Settings > FMC and ISE.{}",
            if names().is_empty() { String::new() } else { format!(" Saved: {}.", names()) }
        ));
    };
    let secret = vault::open(
        key,
        &SealedSecret {
            nonce: r.nonce.clone(),
            ciphertext: r.cipher.clone(),
        },
    )
    .map_err(|e| e.to_string())?;
    crate::applog::remember_secret(&secret);
    Ok(Opened {
        id: r.id,
        project: project.to_string(),
        kind: r.kind,
        label: r.label,
        host: r.host,
        username: r.username,
        secret: Zeroizing::new(secret),
        pin: r.pin,
        pin_ers: r.pin_ers,
    })
}

/// First contact: nothing is sent until the person has approved the
/// certificate, which only Test connection, in the window, lets them do.
fn not_approved(label: &str, now: &str) -> String {
    format!("{label}: its certificate has not been approved yet (SHA-256 {now}), so the login was not sent. The engineer checks that fingerprint and approves it with Test connection in the project's Settings > FMC and ISE.")
}

fn api_error(label: &str, e: ApiError) -> String {
    match e {
        ApiError::PinMismatch { was, now } => format!("{label}: the certificate changed (it was {was}, it is now {now}), so the login was not sent and the new certificate was not kept. The engineer compares the two with Test connection in the project's Settings > FMC and ISE, and trusts the new one there only if the change is expected."),
        ApiError::NotApproved { now } => not_approved(label, &now),
        ApiError::Auth(why) => format!("{label} refused the login or token ({why})."),
        other => format!("{label}: {other}"),
    }
}

/// Signs in to the project's FMC connection named (or its only one).
pub async fn sign_in_fmc(
    state: &AppState,
    project: &str,
    name: Option<&str>,
) -> Result<(Fmc, Opened), String> {
    let c = open(state, project, &["fmc", "cdfmc"], name)?;
    sign_in_opened(c).await
}

/// Signs in to an FMC connection already opened.
async fn sign_in_opened(c: Opened) -> Result<(Fmc, Opened), String> {
    match sign_in_raw(&c).await {
        Ok(fmc) => Ok((fmc, c)),
        Err(e) => Err(api_error(&c.label, e)),
    }
}

/// The sign-in itself. A cloud-delivered FMC is a public site, and its
/// certificate is checked as one; a fingerprint an earlier version kept for
/// it is not looked at. An on-premises FMC's certificate has to be the one
/// kept: another, or one met for the first time, fails the handshake before
/// the login is sent, and only Test connection, with the person's
/// acceptance, keeps one.
async fn sign_in_raw(c: &Opened) -> Result<Fmc, ApiError> {
    if c.kind == "cdfmc" {
        return Fmc::cloud(&c.host, &c.secret).await;
    }
    let policy = c
        .pin
        .clone()
        .map(PinPolicy::Pinned)
        .unwrap_or(PinPolicy::Unapproved);
    Fmc::on_prem(&c.host, &c.username, &c.secret, policy).await
}

fn ise_pin(p: &Option<String>) -> corelens_ise::Pin {
    p.clone()
        .map(corelens_ise::Pin::Known)
        .unwrap_or(corelens_ise::Pin::Unapproved)
}

/// The ISE connection named (or the only one), at its own port, and the
/// same node at the ERS port. Where no certificate was approved for the ERS
/// port apart, it has to show the one approved for the node.
fn ise_clients(
    state: &AppState,
    project: &str,
    name: Option<&str>,
) -> Result<(corelens_ise::Ise, corelens_ise::Ise, Opened), String> {
    let c = open(state, project, &["ise"], name)?;
    let (host, port) = match c.host.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') => (h.to_string(), p.parse::<u16>().ok()),
        _ => (c.host.clone(), None),
    };
    let mnt = corelens_ise::Ise::new(&host, port, &c.username, &c.secret, ise_pin(&c.pin))
        .map_err(|e| e.to_string())?;
    let ers = corelens_ise::Ise::new(
        &host,
        Some(corelens_ise::ERS_PORT),
        &c.username,
        &c.secret,
        ise_pin(&c.pin_ers.clone().or_else(|| c.pin.clone())),
    )
    .map_err(|e| e.to_string())?;
    Ok((mnt, ers, c))
}

fn ise_error(label: &str, e: corelens_ise::IseError) -> String {
    match e {
        corelens_ise::IseError::NotApproved { now } => not_approved(label, &now),
        corelens_ise::IseError::PinMismatch { was, now } => format!("{label}: the certificate changed (it was {was}, it is now {now}), so the login was not sent and the new certificate was not kept. The engineer compares the two with Test connection in the project's Settings > FMC and ISE, and trusts the new one there only if the change is expected."),
        other => format!("{label}: {other}"),
    }
}

// --------------------------------------------------------------- tools

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FmcArgs {
    fmc: Option<String>,
    ftd: Option<String>,
    source: Option<String>,
    destination: Option<String>,
    port: Option<u16>,
    protocol: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IseArgs {
    ise: Option<String>,
    mac: Option<String>,
    user: Option<String>,
    hours: Option<u32>,
}

fn text(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

/// One line per row: `column value` pairs, empty ones left out.
fn lines(rows: &[Value], cols: &[&str]) -> String {
    rows.iter()
        .map(|r| {
            cols.iter()
                .filter_map(|c| {
                    let v = text(r, c);
                    (!v.is_empty()).then(|| format!("{c}={v}"))
                })
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

async fn device_of(fmc: &Fmc, want: Option<&str>) -> Result<(String, String, Vec<Value>), String> {
    let devices = fmc.devices().await.map_err(|e| api_error(fmc.host(), e))?;
    let Some(want) = want.map(str::trim).filter(|w| !w.is_empty()) else {
        return Err("Name the FTD (ftd), as fmc_device_health lists it.".into());
    };
    let found = devices.iter().find(|d| {
        ["name", "host"]
            .iter()
            .any(|k| text(d, k).eq_ignore_ascii_case(want))
    });
    match found {
        Some(d) => Ok((text(d, "id"), text(d, "name"), devices.clone())),
        None => Err(format!(
            "The FMC manages no device named {want}. It manages: {}.",
            devices
                .iter()
                .map(|d| text(d, "name"))
                .take(40)
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

fn ipv4(v: Option<&str>) -> Option<Ipv4Addr> {
    v.and_then(|s| s.trim().parse().ok())
}

fn flow_of(a: &FmcArgs) -> Option<Flow> {
    let (src, dst) = (ipv4(a.source.as_deref()), ipv4(a.destination.as_deref()));
    if src.is_none() && dst.is_none() {
        return None;
    }
    Some(Flow {
        src: src.unwrap_or(Ipv4Addr::UNSPECIFIED),
        dst: dst.unwrap_or(Ipv4Addr::UNSPECIFIED),
        proto: a
            .protocol
            .clone()
            .unwrap_or_else(|| "tcp".into())
            .to_ascii_lowercase(),
        port: a.port,
    })
}

/// Marks the first rule that takes the flow, and every one before an
/// earlier rule that may.
fn mark_decider(rows: &mut [Value]) {
    let mut unsure = false;
    for r in rows.iter_mut() {
        match r.get("path_match").and_then(Value::as_str) {
            Some("yes") => {
                r["decides"] = Value::String(if unsure { "maybe" } else { "yes" }.into());
                break;
            }
            Some("unknown") => unsure = true,
            _ => {}
        }
    }
}

/// One of the manager tools, by name.
pub async fn tool(host: &Host<'_>, project: &str, name: &str, arguments: &Value) -> Raw {
    let state = host.state;
    let raw =
        |result: Result<String, String>, device: String, address: String, command: &str| Raw {
            result,
            device,
            address,
            command: command.into(),
        };
    if name.starts_with("ise_") {
        let a: IseArgs = match crate::mcp::tools::args(name, arguments) {
            Ok(a) => a,
            Err(e) => return raw(Err(e), String::new(), String::new(), name),
        };
        // An endpoint's MAC address and its user's name are personal
        // identifiers: the same setting that opens connected devices to
        // the AI opens these.
        let refused = state
            .db
            .lock()
            .ok()
            .and_then(|c| crate::connected::ai_refused(&c));
        if let Some(why) = refused {
            return raw(Err(why), String::new(), String::new(), name);
        }
        let (mnt, ers, c) = match ise_clients(state, project, a.ise.as_deref()) {
            Ok(x) => x,
            Err(e) => return raw(Err(e), String::new(), String::new(), name),
        };
        let result = match name {
            "ise_auth_failures" => ise_failures(&mnt, &ers, &c, &a).await,
            _ => ise_sessions(&mnt, &c, &a).await,
        };
        return raw(result, c.label.clone(), c.host.clone(), name);
    }
    let a: FmcArgs = match crate::mcp::tools::args(name, arguments) {
        Ok(a) => a,
        Err(e) => return raw(Err(e), String::new(), String::new(), name),
    };
    let (fmc, c) = match sign_in_fmc(state, project, a.fmc.as_deref()).await {
        Ok(x) => x,
        Err(e) => return raw(Err(e), String::new(), String::new(), name),
    };
    let head = format!(
        "{} {} ({}), read live:\n",
        if c.kind == "cdfmc" {
            "Cloud-delivered FMC"
        } else {
            "FMC"
        },
        c.label,
        c.host
    );
    let result = fmc_tool(&fmc, name, &a).await.map(|t| format!("{head}{t}"));
    raw(
        result,
        a.ftd.clone().unwrap_or_else(|| c.label.clone()),
        c.host.clone(),
        name,
    )
}

async fn fmc_tool(fmc: &Fmc, name: &str, a: &FmcArgs) -> Result<String, String> {
    let e = |x: ApiError| api_error(fmc.host(), x);
    match name {
        "fmc_device_health" => {
            let devices = fmc.devices().await.map_err(e)?;
            let mut devices: Vec<Value> =
                match a.ftd.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
                    Some(w) => devices
                        .into_iter()
                        .filter(|d| {
                            text(d, "name").eq_ignore_ascii_case(w)
                                || text(d, "host").eq_ignore_ascii_case(w)
                        })
                        .collect(),
                    None => devices,
                };
            devices.truncate(200);
            let names: BTreeMap<String, String> = devices
                .iter()
                .map(|d| (text(d, "id"), text(d, "name")))
                .collect();
            let alerts: Vec<Value> = fmc
                .alerts(None)
                .await
                .map_err(e)?
                .into_iter()
                .filter(|al| {
                    !matches!(
                        text(al, "status").as_str(),
                        "GREEN" | "RECOVERED" | "DISABLED"
                    )
                })
                .filter(|al| a.ftd.is_none() || names.contains_key(&text(al, "device_id")))
                .map(|mut al| {
                    let n = names
                        .get(&text(&al, "device_id"))
                        .cloned()
                        .unwrap_or_else(|| "the FMC".into());
                    al["device"] = Value::String(n);
                    al
                })
                .take(100)
                .collect();
            Ok(format!(
                "Devices ({}):\n{}\n\nHealth alerts not green ({}):\n{}",
                devices.len(),
                lines(
                    &devices,
                    &["name", "host", "model", "version", "health", "deploy", "mode"]
                ),
                alerts.len(),
                if alerts.is_empty() {
                    "none".into()
                } else {
                    lines(
                        &alerts,
                        &["device", "module", "status", "name", "description", "at"],
                    )
                }
            ))
        }
        "fmc_interfaces" => {
            let (id, dev, _) = device_of(fmc, a.ftd.as_deref()).await?;
            let rows = fmc.interfaces(&id).await.map_err(e)?;
            let alerts: Vec<Value> = fmc
                .alerts(Some(&id))
                .await
                .unwrap_or_default()
                .into_iter()
                .filter(|al| {
                    text(al, "module")
                        .to_ascii_lowercase()
                        .contains("interface")
                })
                .collect();
            Ok(format!(
                "{dev}: {} interfaces as configured (the FMC's configuration does not hold link state or counters; interface health alerts below do):\n{}\n\nInterface health alerts:\n{}",
                rows.len(),
                lines(&rows, &["name", "kind", "ifname", "enabled", "zone", "ip", "mode", "vlan", "members", "mtu", "description"]),
                if alerts.is_empty() { "none".into() } else { lines(&alerts, &["status", "name", "description", "at"]) }
            ))
        }
        "fmc_deployment_state" => {
            let rows = fmc.deployable().await.map_err(e)?;
            let audit = fmc.audit(15).await.unwrap_or_default();
            Ok(format!(
                "Devices with changes not deployed ({}):\n{}\n\nNewest audit records (who is left out):\n{}",
                rows.len(),
                if rows.is_empty() { "none: every device runs what the FMC has".into() } else { lines(&rows, &["device", "up_to_date", "pending", "interruption", "can_deploy", "message"]) },
                if audit.is_empty() { "none read".into() } else { lines(&audit, &["time", "subsystem", "message", "source"]) }
            ))
        }
        "fmc_access_rules" => {
            let (id, dev, _) = device_of(fmc, a.ftd.as_deref()).await?;
            let objects = fmc.objects().await.map_err(e)?;
            let flow = flow_of(a);
            let Some((_, policy, mut rows)) = fmc
                .access_rules(&id, &objects, flow.as_ref())
                .await
                .map_err(e)?
            else {
                return Ok(format!("{dev} has no access policy assigned in the FMC."));
            };
            mark_decider(&mut rows);
            let wanted = |r: &Value| -> bool {
                if flow.is_some() {
                    return text(r, "path_match") != "no";
                }
                let has = |field: &str, want: &Option<String>| match want {
                    Some(w) => {
                        text(r, field)
                            .to_ascii_lowercase()
                            .contains(&w.trim().to_ascii_lowercase())
                            || text(r, field).is_empty()
                    }
                    None => true,
                };
                has("sources", &a.source)
                    && has("destinations", &a.destination)
                    && a.port
                        .map(|p| {
                            text(r, "ports").contains(&p.to_string()) || text(r, "ports").is_empty()
                        })
                        .unwrap_or(true)
            };
            let shown: Vec<Value> = rows
                .iter()
                .filter(|r| wanted(r))
                .take(300)
                .cloned()
                .collect();
            Ok(format!(
                "{dev}, access policy {policy}: {} rules, {} shown{}. hits is this device's hit count; decides=yes marks the first rule that takes the flow.\n{}",
                rows.len(),
                shown.len(),
                if flow.is_some() { " (those that may take the flow, in order)" } else { "" },
                lines(&shown, &["index", "name", "action", "enabled", "src_zones", "dst_zones", "sources", "destinations", "ports", "source_ports", "hits", "last_hit", "path_match", "decides"])
            ))
        }
        "fmc_nat" => {
            let (id, dev, _) = device_of(fmc, a.ftd.as_deref()).await?;
            let objects = fmc.objects().await.map_err(e)?;
            let flow = flow_of(a);
            let Some((_, policy, rows)) = fmc.nat(&id, &objects, flow.as_ref()).await.map_err(e)?
            else {
                return Ok(format!("{dev} has no NAT policy assigned in the FMC."));
            };
            let shown: Vec<Value> = rows
                .iter()
                .filter(|r| flow.is_none() || text(r, "path_match") != "no")
                .take(300)
                .cloned()
                .collect();
            Ok(format!(
                "{dev}, NAT policy {policy}: {} rules, {} shown.\n{}",
                rows.len(),
                shown.len(),
                lines(
                    &shown,
                    &[
                        "kind",
                        "section",
                        "nat_type",
                        "enabled",
                        "src_if",
                        "dst_if",
                        "orig_src",
                        "orig_dst",
                        "trans_src",
                        "trans_dst",
                        "orig_port",
                        "trans_port",
                        "path_match"
                    ]
                )
            ))
        }
        "fmc_routes" => {
            let (id, dev, _) = device_of(fmc, a.ftd.as_deref()).await?;
            let objects = fmc.objects().await.map_err(e)?;
            let flow = ipv4(a.destination.as_deref()).map(|dst| Flow {
                src: Ipv4Addr::UNSPECIFIED,
                dst,
                proto: "tcp".into(),
                port: None,
            });
            let rows = fmc
                .static_routes(&id, &objects, flow.as_ref())
                .await
                .map_err(e)?;
            Ok(format!(
                "{dev}: {} IPv4 static routes (routes learnt by OSPF or BGP are not in the FMC's configuration).\n{}",
                rows.len(),
                lines(&rows, &["interface", "networks", "gateway", "metric", "tunneled", "covers_dst"])
            ))
        }
        "fmc_vpn_status" => {
            let rows = fmc.vpn().await.map_err(e)?;
            Ok(format!(
                "Site-to-site VPN tunnels ({}):\n{}",
                rows.len(),
                lines(
                    &rows,
                    &[
                        "topology",
                        "topology_type",
                        "route_based",
                        "ike_v1",
                        "ike_v2",
                        "peer_a",
                        "peer_a_ip",
                        "peer_b",
                        "peer_b_ip",
                        "state",
                        "message",
                        "last_change"
                    ]
                )
            ))
        }
        "fmc_ha_state" => {
            let rows = fmc.ha_pairs().await.map_err(e)?;
            Ok(format!(
                "FTD HA pairs ({}):\n{}",
                rows.len(),
                if rows.is_empty() {
                    "none".into()
                } else {
                    lines(
                        &rows,
                        &[
                            "name",
                            "primary",
                            "primary_status",
                            "secondary",
                            "secondary_status",
                        ],
                    )
                }
            ))
        }
        other => Err(format!(
            "{other} is not a tool this version of Corelens has."
        )),
    }
}

async fn macs_for(
    mnt: &corelens_ise::Ise,
    a: &IseArgs,
) -> Result<Vec<String>, corelens_ise::IseError> {
    if let Some(m) = a.mac.as_deref().filter(|m| !m.trim().is_empty()) {
        return Ok(vec![m.trim().to_string()]);
    }
    if let Some(u) = a.user.as_deref().filter(|u| !u.trim().is_empty()) {
        let mut macs: Vec<String> = mnt
            .sessions_by_user(u)
            .await?
            .into_iter()
            .map(|s| s.mac)
            .filter(|m| corelens_ise::mac_colons(m).is_some())
            .collect();
        macs.sort();
        macs.dedup();
        macs.truncate(10);
        return Ok(macs);
    }
    Err(corelens_ise::IseError::Input(
        "Give a MAC address or a user name.".into(),
    ))
}

/// A user name as the model is given it: a tag, the same for the same
/// name, since user names are never given to the AI. A device that signed
/// in by its MAC address has that address for a name, and it stays.
fn user_shown(user: &str) -> String {
    if corelens_ise::mac_colons(user).is_some() {
        user.to_string()
    } else {
        crate::mcp::meraki_tools::Mask.user(user)
    }
}

/// One refused authentication, in a line.
fn failure_line(r: &corelens_ise::AuthRecord) -> String {
    format!(
        "  {} | user={} | reason={} | authentication rule={} | authorization rule={} | profile={} | method={} {} | network device={} ({}) | what to change: {}",
        r.at, user_shown(&r.user), r.failure_reason, r.authentication_rule, r.authorization_rule, r.profile, r.method, r.protocol, r.network_device, r.nas_ip, r.hint
    )
}

/// One session, in a line.
fn session_line(s: &corelens_ise::Session) -> String {
    [
        ("user", user_shown(&s.user).as_str()),
        ("mac", s.mac.as_str()),
        ("ip", s.ip.as_str()),
        ("network device", s.nas_ip.as_str()),
        ("server", s.server.as_str()),
        ("profile", s.profile.as_str()),
        ("posture", s.posture.as_str()),
    ]
    .iter()
    .filter(|(_, v)| !v.is_empty())
    .map(|(k, v)| format!("{k}={v}"))
    .collect::<Vec<_>>()
    .join(" | ")
}

async fn ise_failures(
    mnt: &corelens_ise::Ise,
    ers: &corelens_ise::Ise,
    c: &Opened,
    a: &IseArgs,
) -> Result<String, String> {
    let macs = macs_for(mnt, a).await.map_err(|e| ise_error(&c.label, e))?;
    if macs.is_empty() {
        return Ok("ISE has no session for that user name, so no MAC address to ask about. Ask again with the endpoint's MAC address.".into());
    }
    let seconds = a.hours.unwrap_or(24).clamp(1, 120) * 3600;
    let mut out = Vec::new();
    for mac in &macs {
        let records = mnt
            .auth_status(mac, seconds, 25)
            .await
            .map_err(|e| ise_error(&c.label, e))?;
        let failed: Vec<&corelens_ise::AuthRecord> = records.iter().filter(|r| !r.passed).collect();
        let endpoint = match ers.endpoint(mac).await {
            Ok(Some(ep)) => format!(
                "ISE knows the endpoint (identity group {}{}).",
                if ep.group.is_empty() {
                    "not read"
                } else {
                    &ep.group
                },
                if ep.static_group {
                    ", assigned by hand"
                } else {
                    ""
                }
            ),
            Ok(None) => "ISE has no endpoint record for it.".into(),
            Err(e) => format!("The endpoint record could not be read over ERS ({e})."),
        };
        out.push(format!(
            "{mac}: {} authentications in the last {} hours, {} refused. {endpoint}",
            records.len(),
            seconds / 3600,
            failed.len()
        ));
        for r in failed.iter().take(10) {
            out.push(failure_line(r));
        }
        if let Some(ok) = records.iter().find(|r| r.passed) {
            out.push(format!(
                "  newest accepted: {} | authorization rule={} | profile={}",
                ok.at, ok.authorization_rule, ok.profile
            ));
        }
    }
    if let Ok(sets) = mnt.policy_sets().await {
        if !sets.is_empty() {
            out.push(format!("Network access policy sets: {}.", sets.join(", ")));
        }
    }
    Ok(format!(
        "ISE {} ({}), read live:\n{}",
        c.label,
        c.host,
        out.join("\n")
    ))
}

async fn ise_sessions(mnt: &corelens_ise::Ise, c: &Opened, a: &IseArgs) -> Result<String, String> {
    let e = |x| ise_error(&c.label, x);
    let sessions = if let Some(m) = a.mac.as_deref().filter(|m| !m.trim().is_empty()) {
        mnt.sessions_by_mac(m).await.map_err(e)?
    } else if let Some(u) = a.user.as_deref().filter(|u| !u.trim().is_empty()) {
        mnt.sessions_by_user(u).await.map_err(e)?
    } else {
        mnt.active_sessions().await.map_err(e)?
    };
    let shown: Vec<String> = sessions.iter().take(300).map(session_line).collect();
    Ok(format!(
        "ISE {} ({}), read live: {} sessions, user names masked.\n{}",
        c.label,
        c.host,
        sessions.len(),
        shown.join("\n")
    ))
}

// ------------------------------------------------------------ Diagnose

/// Each Diagnose command's fields, in the order its playbook's pattern
/// reads them (`resources/diagnose/cisco_fmc.yaml`, `cisco_ise.yaml`).
const FIELDS: &[(&str, &str, &[&str])] = &[
    (
        "fmc",
        "devices",
        &[
            "manager",
            "domain",
            "device_id",
            "ftd",
            "health",
            "model",
            "version",
            "deploy",
        ],
    ),
    (
        "fmc",
        "alerts",
        &[
            "manager",
            "domain",
            "device_id",
            "ftd",
            "module",
            "status",
            "name",
            "description",
        ],
    ),
    (
        "fmc",
        "interfaces",
        &[
            "manager",
            "domain",
            "device_id",
            "ftd",
            "iface_id",
            "kind",
            "path_seg",
            "port",
            "ifname",
            "enabled",
            "zone",
            "ip",
        ],
    ),
    (
        "fmc",
        "deploy",
        &[
            "manager",
            "domain",
            "device_id",
            "ftd",
            "up_to_date",
            "can_deploy",
            "version",
            "interruption",
            "pending",
        ],
    ),
    (
        "fmc",
        "ha",
        &[
            "manager",
            "domain",
            "pair_id",
            "pair",
            "primary",
            "secondary",
            "primary_status",
            "secondary_status",
        ],
    ),
    (
        "fmc",
        "vpn",
        &[
            "manager",
            "domain",
            "topology_id",
            "topology",
            "peer_a",
            "peer_b",
            "state",
            "message",
            "ike_v1",
            "ike_v2",
            "route_based",
        ],
    ),
    (
        "fmc",
        "rules",
        &[
            "manager",
            "domain",
            "device_id",
            "ftd",
            "policy_id",
            "policy",
            "rule_id",
            "index",
            "rule",
            "action",
            "enabled",
            "hits",
            "path_match",
            "decides",
            "src",
            "dst",
            "port",
        ],
    ),
    (
        "fmc",
        "nat",
        &[
            "manager",
            "domain",
            "device_id",
            "ftd",
            "policy_id",
            "rule_id",
            "kind",
            "sub",
            "nat_type",
            "enabled",
            "orig_src",
            "orig_dst",
            "trans_src",
            "trans_dst",
            "path_match",
        ],
    ),
    (
        "fmc",
        "nat_path",
        &[
            "manager",
            "domain",
            "device_id",
            "ftd",
            "policy_id",
            "src",
            "dst",
            "covered",
            "rules",
        ],
    ),
    (
        "fmc",
        "route_path",
        &[
            "manager",
            "domain",
            "device_id",
            "ftd",
            "dst",
            "covered",
            "routes",
        ],
    ),
    (
        "ise",
        "auth",
        &[
            "mac",
            "user",
            "passed",
            "reason",
            "category",
            "authz_rule",
            "authn_rule",
            "profile",
            "network_device",
            "at",
            "hint",
        ],
    ),
    ("ise", "endpoint", &["mac", "known", "group"]),
];

fn clean(v: &str) -> String {
    v.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// Rows as the lines a playbook's pattern reads.
fn as_lines(command: &str, rows: &[Value]) -> String {
    let Some((_, _, fields)) = FIELDS.iter().find(|(_, c, _)| *c == command) else {
        return String::new();
    };
    rows.iter()
        .map(|r| {
            let mut line = command.to_string();
            for f in *fields {
                line.push('\t');
                line.push_str(f);
                line.push('=');
                line.push_str(&clean(&text(r, f)));
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn output(command: &str, label: &str, got: Result<Vec<Value>, String>) -> Output {
    let (text_, error) = match got {
        Ok(rows) => (Some(as_lines(command, &rows)), None),
        Err(e) => (None, Some(e)),
    };
    Output {
        command_id: command.into(),
        command: label.into(),
        text: text_,
        error,
        at_ms: now_ms(),
    }
}

fn with(mut v: Value, extra: &[(&str, &str)]) -> Value {
    if let Value::Object(m) = &mut v {
        for (k, x) in extra {
            m.insert((*k).into(), Value::String((*x).into()));
        }
    }
    v
}

fn rename(mut v: Value, from: &str, to: &str) -> Value {
    if let Value::Object(m) = &mut v {
        if let Some(x) = m.remove(from) {
            m.insert(to.into(), x);
        }
    }
    v
}

/// What a path asks of the managers: its two addresses, port and protocol.
pub struct PathAsk {
    pub src: String,
    pub dst: String,
    pub port: String,
    pub proto: String,
}

/// The managers' part of a Diagnose run: for each FMC connection that
/// manages one of `targets` (by name or address), a device of its own
/// with what the FMC says about those FTDs; and, when `client` names an
/// endpoint (a MAC address or a user name), each ISE's word on it. A run
/// the assistant started (`by_assistant`) asks ISE only while connected
/// devices are open to the AI.
#[cfg(test)]
pub async fn diagnose_inputs(
    state: &AppState,
    project_id: &str,
    targets: &[(String, String)],
    path: Option<&PathAsk>,
    client: Option<&str>,
    by_assistant: bool,
) -> Vec<DeviceInput> {
    diagnose_inputs_covering(state, project_id, targets, path, client, by_assistant)
        .await
        .0
}

/// [`diagnose_inputs`], and which of `targets` (by the name given) each
/// FMC's device covers, by that device's name in the run: what a device
/// with no login of its own was read through.
pub async fn diagnose_inputs_covering(
    state: &AppState,
    project_id: &str,
    targets: &[(String, String)],
    path: Option<&PathAsk>,
    client: Option<&str>,
    by_assistant: bool,
) -> (Vec<DeviceInput>, BTreeMap<String, String>) {
    let mut covered: BTreeMap<String, String> = BTreeMap::new();
    let mut out = Vec::new();
    let conns: Vec<(String, String)> = state
        .db
        .lock()
        .ok()
        .and_then(|c| rows(&c, project_id).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|r| (r.id, r.kind))
        .collect();
    if project_id.trim().is_empty()
        || conns.is_empty()
        || state.vault_key.lock().map(|k| k.is_none()).unwrap_or(true)
    {
        return (out, covered);
    }
    let wanted: Vec<String> = targets
        .iter()
        .flat_map(|(n, a)| [n.to_ascii_lowercase(), a.to_ascii_lowercase()])
        .filter(|s| !s.is_empty())
        .collect();
    for (id, kind) in conns.iter().filter(|(_, k)| k != "ise") {
        // Which FMC manages the run's devices is known only after signing
        // in, so every sign-in is recorded before its login is sent.
        let Ok(opened) = open(state, project_id, &["fmc", "cdfmc"], Some(id)) else {
            continue;
        };
        note_use(
            state,
            Some(project_id),
            &opened,
            "Diagnose: FMC reads",
            "Diagnose",
        );
        let fmc = match sign_in_raw(&opened).await {
            Ok(f) => f,
            // A certificate that changed, was never approved or is not valid
            // for a cloud host is said in the run rather than passed
            // over: whether this FMC manages the run's devices cannot be
            // known without signing in, and only the person can decide to
            // trust the new certificate.
            Err(
                e
                @ (ApiError::PinMismatch { .. } | ApiError::NotApproved { .. } | ApiError::Tls(_)),
            ) => {
                out.push(DeviceInput {
                    name: format!(
                        "{} ({})",
                        opened.label,
                        if opened.kind == "cdfmc" {
                            "cloud-delivered FMC"
                        } else {
                            "FMC"
                        }
                    ),
                    address: opened.host.clone(),
                    platform: "cisco_fmc".into(),
                    outputs: vec![output(
                        "devices",
                        "FMC devices",
                        Err(api_error(&opened.label, e)),
                    )],
                    class: "firewall".into(),
                    ..Default::default()
                });
                continue;
            }
            Err(_) => continue,
        };
        let c = opened;
        let Ok(devices) = fmc.devices().await else {
            continue;
        };
        let ftds: Vec<&Value> = devices
            .iter()
            .filter(|d| {
                let name = text(d, "name").to_ascii_lowercase();
                let host = text(d, "host").to_ascii_lowercase();
                wanted.iter().any(|w| *w == name || *w == host)
            })
            .collect();
        if ftds.is_empty() {
            continue;
        }
        let device_name = format!(
            "{} ({})",
            c.label,
            if kind == "cdfmc" {
                "cloud-delivered FMC"
            } else {
                "FMC"
            }
        );
        for (n, a) in targets {
            let named = ftds.iter().any(|d| {
                let name = text(d, "name");
                let host = text(d, "host");
                name.eq_ignore_ascii_case(n)
                    || (!a.is_empty()
                        && (host.eq_ignore_ascii_case(a) || name.eq_ignore_ascii_case(a)))
            });
            if named {
                covered
                    .entry(n.clone())
                    .or_insert_with(|| device_name.clone());
            }
        }
        let base = [
            ("manager", fmct::Manager::word(fmc.manager)),
            ("domain", fmc.domain.as_str()),
        ];
        let tag = |v: Value, d: &Value| {
            with(
                v,
                &[
                    base[0],
                    base[1],
                    ("device_id", &text(d, "id")),
                    ("ftd", &text(d, "name")),
                ],
            )
        };
        let mut outputs = Vec::new();
        outputs.push(output(
            "devices",
            "FMC device records",
            Ok(ftds
                .iter()
                .map(|d| rename(tag((*d).clone(), d), "id", "device_id"))
                .collect()),
        ));
        let mut alerts = Ok(Vec::new());
        let mut ifaces = Ok(Vec::new());
        for d in &ftds {
            let dev = text(d, "id");
            match fmc.alerts(Some(&dev)).await {
                Ok(rows) => {
                    if let Ok(all) = alerts.as_mut() {
                        all.extend(rows.into_iter().map(|r| tag(r, d)));
                    }
                }
                Err(e) => alerts = Err(api_error(&c.label, e)),
            }
            match fmc.interfaces(&dev).await {
                Ok(rows) => {
                    if let Ok(all) = ifaces.as_mut() {
                        all.extend(rows.into_iter().map(|r| {
                            let seg = match text(&r, "kind").as_str() {
                                "subinterface" => "subinterfaces",
                                "etherchannel" => "etherchannelinterfaces",
                                _ => "physicalinterfaces",
                            };
                            let r = rename(rename(r, "id", "iface_id"), "name", "port");
                            with(tag(r, d), &[("path_seg", seg)])
                        }));
                    }
                }
                Err(e) => ifaces = Err(api_error(&c.label, e)),
            }
        }
        outputs.push(output("alerts", "FMC health alerts", alerts));
        outputs.push(output("interfaces", "FMC device interfaces", ifaces));
        let ids: Vec<String> = ftds.iter().map(|d| text(d, "id")).collect();
        outputs.push(output(
            "deploy",
            "FMC devices with changes not deployed",
            fmc.deployable()
                .await
                .map(|rows| {
                    rows.into_iter()
                        .filter(|r| ids.contains(&text(r, "device_id")))
                        .map(|r| with(rename(r, "device", "ftd"), &base))
                        .collect()
                })
                .map_err(|e| api_error(&c.label, e)),
        ));
        let names: Vec<String> = ftds.iter().map(|d| text(d, "name")).collect();
        outputs.push(output(
            "ha",
            "FMC FTD HA pairs",
            fmc.ha_pairs()
                .await
                .map(|rows| {
                    rows.into_iter()
                        .filter(|r| {
                            names.contains(&text(r, "primary"))
                                || names.contains(&text(r, "secondary"))
                        })
                        .map(|r| with(rename(r, "name", "pair"), &base))
                        .collect()
                })
                .map_err(|e| api_error(&c.label, e)),
        ));
        outputs.push(output(
            "vpn",
            "FMC site-to-site VPN tunnel status",
            fmc.vpn()
                .await
                .map(|rows| {
                    rows.into_iter()
                        .filter(|r| {
                            names.contains(&text(r, "peer_a")) || names.contains(&text(r, "peer_b"))
                        })
                        .map(|r| with(r, &base))
                        .collect()
                })
                .map_err(|e| api_error(&c.label, e)),
        ));
        if let Some(p) = path {
            if let (Some(src), Some(dst)) = (ipv4(Some(&p.src)), ipv4(Some(&p.dst))) {
                let proto = match p.proto.as_str() {
                    "17" => "udp",
                    "1" => "icmp",
                    _ => "tcp",
                };
                let flow = Flow {
                    src,
                    dst,
                    proto: proto.into(),
                    port: p.port.parse().ok(),
                };
                let objects = fmc.objects().await.unwrap_or_else(|_| Objects::default());
                let (mut rules_all, mut nat_all, mut nat_sum, mut route_sum) =
                    (Vec::new(), Vec::new(), Vec::new(), Vec::new());
                let mut failed: Option<String> = None;
                for d in &ftds {
                    let dev = text(d, "id");
                    let flow_fields = [
                        ("src", p.src.as_str()),
                        ("dst", p.dst.as_str()),
                        ("port", p.port.as_str()),
                    ];
                    match fmc.access_rules(&dev, &objects, Some(&flow)).await {
                        Ok(Some((_, _, mut rows))) => {
                            mark_decider(&mut rows);
                            rules_all
                                .extend(rows.into_iter().map(|r| {
                                    with(tag(rename(r, "name", "rule"), d), &flow_fields)
                                }));
                        }
                        Ok(None) => {}
                        Err(e) => failed = Some(api_error(&c.label, e)),
                    }
                    match fmc.nat(&dev, &objects, Some(&flow)).await {
                        Ok(Some((policy_id, _, rows))) => {
                            let covered = if rows.iter().any(|r| text(r, "path_match") == "yes") {
                                "yes"
                            } else if rows.iter().any(|r| text(r, "path_match") == "unknown") {
                                "unknown"
                            } else {
                                "no"
                            };
                            let n = rows.len().to_string();
                            nat_sum.push(with(
                                tag(Value::Object(Default::default()), d),
                                &[
                                    ("policy_id", &policy_id),
                                    ("src", &p.src),
                                    ("dst", &p.dst),
                                    ("covered", covered),
                                    ("rules", &n),
                                ],
                            ));
                            nat_all.extend(rows.into_iter().map(|r| tag(r, d)));
                        }
                        Ok(None) => {}
                        Err(e) => failed = Some(api_error(&c.label, e)),
                    }
                    match fmc.static_routes(&dev, &objects, Some(&flow)).await {
                        Ok(rows) => {
                            let covered = if rows.iter().any(|r| text(r, "covers_dst") == "yes") {
                                "yes"
                            } else if rows.iter().any(|r| text(r, "covers_dst") == "unknown") {
                                "unknown"
                            } else {
                                "no"
                            };
                            let n = rows.len().to_string();
                            route_sum.push(with(
                                tag(Value::Object(Default::default()), d),
                                &[("dst", &p.dst), ("covered", covered), ("routes", &n)],
                            ));
                        }
                        Err(e) => failed = Some(api_error(&c.label, e)),
                    }
                }
                let res = |rows: Vec<Value>| match (&failed, rows.is_empty()) {
                    (Some(e), true) => Err(e.clone()),
                    _ => Ok(rows),
                };
                outputs.push(output(
                    "rules",
                    "FMC access rules with hit counts",
                    res(rules_all),
                ));
                outputs.push(output("nat", "FMC NAT rules", res(nat_all)));
                outputs.push(output(
                    "nat_path",
                    "FMC NAT rules that cover the path",
                    res(nat_sum),
                ));
                outputs.push(output(
                    "route_path",
                    "FMC static routes that cover the destination",
                    res(route_sum),
                ));
            }
        }
        out.push(DeviceInput {
            name: device_name,
            address: c.host.clone(),
            platform: "cisco_fmc".into(),
            outputs,
            class: "firewall".into(),
            ..Default::default()
        });
    }
    let client = client.map(str::trim).filter(|c| !c.is_empty());
    // An endpoint's MAC address and its user's name are personal
    // identifiers, and ISE's answers quote both into the findings the
    // model reads. A run the assistant started asks ISE only where the
    // assistant's own ISE tools may, and otherwise says why it did not.
    let refused = if by_assistant && client.is_some() && conns.iter().any(|(_, k)| k == "ise") {
        state
            .db
            .lock()
            .ok()
            .and_then(|c| crate::connected::ai_refused(&c))
    } else {
        None
    };
    if let Some(why) = refused {
        out.push(DeviceInput {
            name: "ISE".into(),
            platform: "cisco_ise".into(),
            outputs: vec![output("auth", "ISE authentication status", Err(why))],
            ..Default::default()
        });
    } else if let Some(client) = client {
        for (id, _) in conns.iter().filter(|(_, k)| k == "ise") {
            let Ok((mnt, ers, c)) = ise_clients(state, project_id, Some(id)) else {
                continue;
            };
            note_use(
                state,
                Some(project_id),
                &c,
                "Diagnose: ISE reads",
                "Diagnose",
            );
            let args = if corelens_ise::mac_colons(client).is_some() {
                IseArgs {
                    ise: None,
                    mac: Some(client.into()),
                    user: None,
                    hours: None,
                }
            } else {
                IseArgs {
                    ise: None,
                    mac: None,
                    user: Some(client.into()),
                    hours: None,
                }
            };
            let mut outputs = Vec::new();
            match macs_for(&mnt, &args).await {
                Ok(macs) => {
                    let mut auth = Vec::new();
                    let mut endpoints = Vec::new();
                    let mut failed = None;
                    for mac in &macs {
                        match mnt.auth_status(mac, 86_400, 25).await {
                            Ok(records) => auth.extend(records.into_iter().map(|r| {
                                serde_json::json!({
                                    "mac": r.mac, "user": r.user, "passed": r.passed.to_string(), "reason": r.failure_reason,
                                    "category": r.category, "authz_rule": r.authorization_rule, "authn_rule": r.authentication_rule,
                                    "profile": r.profile, "network_device": r.network_device, "at": r.at, "hint": r.hint,
                                })
                            })),
                            Err(e) => failed = Some(ise_error(&c.label, e)),
                        }
                        if let Ok(ep) = ers.endpoint(mac).await {
                            endpoints.push(serde_json::json!({
                                "mac": corelens_ise::mac_colons(mac).unwrap_or_default(),
                                "known": if ep.is_some() { "yes" } else { "no" },
                                "group": ep.map(|e| e.group).unwrap_or_default(),
                            }));
                        }
                    }
                    outputs.push(output(
                        "auth",
                        "ISE authentication status",
                        match failed {
                            Some(e) if auth.is_empty() => Err(e),
                            _ => Ok(auth),
                        },
                    ));
                    outputs.push(output("endpoint", "ISE endpoint record", Ok(endpoints)));
                }
                Err(e) => outputs.push(output(
                    "auth",
                    "ISE authentication status",
                    Err(ise_error(&c.label, e)),
                )),
            }
            out.push(DeviceInput {
                name: format!("{} (ISE)", c.label),
                address: c.host.clone(),
                platform: "cisco_ise".into(),
                outputs,
                ..Default::default()
            });
        }
    }
    (out, covered)
}

/// Records in the ledger that a connection's login was used, and for what:
/// in a project's chain, or in the application's where no project asked.
fn note_use(state: &AppState, project_id: Option<&str>, c: &Opened, purpose: &str, actor: &str) {
    crate::mcp::ledger::note_logged(
        state,
        &crate::mcp::redact::Secrets::default(),
        project_id,
        crate::device_ledger::CREDENTIAL_USED,
        actor,
        serde_json::json!({ "connection": c.label, "kind": c.kind, "host": c.host, "purpose": purpose }),
    );
}

// ----------------------------------------------------- connection test

/// What a connection test found, and when. It never holds the login.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionTest {
    pub id: String,
    #[serde(flatten)]
    pub report: conntest::TestReport,
    pub tested_ms: i64,
    /// Whether a certificate is kept for the connection after the test.
    pub pinned: bool,
}

/// Tests one saved connection from Settings: reaches it, shows its
/// certificate, and signs in once, only with a certificate that is kept or
/// that the person has just accepted (`trust`, the fingerprint shown to
/// them). Settings are never refused by the licence, and this test, like
/// the vault and the other settings, reaches nothing the person did not
/// press for.
#[tauri::command(async)]
pub async fn manager_connection_test(
    state: State<'_, AppState>,
    project_id: String,
    id: String,
    trust: Option<String>,
) -> CmdResult<ConnectionTest> {
    let project = project_of(state.inner(), &project_id)?;
    test_connection(state.inner(), &project, &id, trust.as_deref()).await
}

/// A fingerprint as the page may send it: 64 hexadecimal digits.
fn fingerprint_ok(f: &str) -> bool {
    f.len() == 64 && f.chars().all(|c| c.is_ascii_hexdigit())
}

pub(crate) async fn test_connection(
    state: &AppState,
    project: &str,
    id: &str,
    trust: Option<&str>,
) -> CmdResult<ConnectionTest> {
    let trust = match trust.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) if fingerprint_ok(t) => Some(t.to_ascii_lowercase()),
        Some(_) => return Err("That is not a certificate fingerprint.".into()),
        None => None,
    };
    let known = {
        let conn = state.db.lock().map_err(db_err)?;
        rows(&conn, project)
            .map_err(db_err)?
            .iter()
            .any(|r| r.id == id)
    };
    if !known {
        return Err("No such FMC or ISE connection is saved in this project.".into());
    }
    let c = open(state, project, &KINDS, Some(id))?;
    let gate = if c.kind == "cdfmc" {
        conntest::gate_public(&c.host, conntest::REACH_TIMEOUT).await
    } else {
        conntest::gate(
            &c.host,
            c.pin.as_deref(),
            trust.as_deref(),
            conntest::REACH_TIMEOUT,
        )
        .await
    };
    let (report, pin) = match gate {
        conntest::Gate::Stop(report) => return Ok(finished(state, &c, report)),
        conntest::Gate::Go { report, pin } => (report, pin),
    };
    if report.certificate_state.as_deref() == Some("trusted") {
        keep_trusted(state, &c, &pin);
    }
    // Recorded before the login is sent, as every other use is.
    note_use(
        state,
        Some(&c.project),
        &c,
        "Settings: test connection",
        "Settings",
    );
    let report = if c.kind == "ise" {
        let report = ise_after_gate(report, &c, &pin).await;
        ers_certificate(state, report, &c, &pin, trust.as_deref()).await
    } else {
        conntest::fmc_after_gate(
            report,
            &c.host,
            c.kind == "cdfmc",
            &c.username,
            &c.secret,
            &pin,
        )
        .await
    };
    Ok(finished(state, &c, report))
}

/// The report as the page is given it, with the secret taken out of any
/// sentence a server's answer may have put it in.
fn finished(state: &AppState, c: &Opened, mut r: conntest::TestReport) -> ConnectionTest {
    let secret: &str = &c.secret;
    let clean = |t: &mut String| {
        if !secret.is_empty() && t.contains(secret) {
            *t = t.replace(secret, "[hidden]");
        }
    };
    for t in [
        r.reach_message.as_mut(),
        r.sign_in_message.as_mut(),
        r.version.as_mut(),
        r.node.as_mut(),
    ]
    .into_iter()
    .flatten()
    {
        clean(t);
    }
    r.notes.iter_mut().for_each(clean);
    r.domains.iter_mut().for_each(clean);
    let pinned = state
        .db
        .lock()
        .ok()
        .and_then(|conn| {
            conn.query_row(
                "SELECT pin IS NOT NULL FROM manager_connections WHERE id = ?1 AND project_id = ?2",
                params![c.id, c.project],
                |row| row.get::<_, bool>(0),
            )
            .ok()
        })
        .unwrap_or(false);
    ConnectionTest {
        id: c.id.clone(),
        report: r,
        tested_ms: now_ms(),
        pinned,
    }
}

/// Keeps the certificate the person accepted in place of the one kept. An
/// ISE node that showed the same certificate on its ERS port keeps the new
/// one there too; a different one there is left as it was.
fn keep_trusted(state: &AppState, c: &Opened, fingerprint: &str) {
    if let Ok(conn) = state.db.lock() {
        let _ = conn.execute(
            "UPDATE manager_connections SET pin = ?2 WHERE id = ?1 AND project_id = ?3",
            params![c.id, fingerprint, c.project],
        );
        if c.kind == "ise" && c.pin.is_some() && c.pin == c.pin_ers {
            let _ = conn.execute(
                "UPDATE manager_connections SET pin_ers = ?2 WHERE id = ?1 AND project_id = ?3",
                params![c.id, fingerprint, c.project],
            );
        }
    }
}

/// The ERS port of an ISE node, which can show a certificate of its own. It
/// is reached and nothing is sent. The certificate approved for the node is
/// kept for the port too; another one waits for the person as the first did.
async fn ers_certificate(
    state: &AppState,
    mut report: conntest::TestReport,
    c: &Opened,
    pin: &str,
    trust: Option<&str>,
) -> conntest::TestReport {
    let port = corelens_ise::ERS_PORT;
    let (host, _) = conntest::split_authority(&c.host);
    let authority = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let kept = c.pin_ers.as_deref().unwrap_or(pin);
    match conntest::gate(&authority, Some(kept), trust.or(Some(pin)), ERS_REACH).await {
        conntest::Gate::Go { pin, .. } => {
            if let Ok(conn) = state.db.lock() {
                let _ = conn.execute(
                    "UPDATE manager_connections SET pin_ers = ?2 WHERE id = ?1 AND project_id = ?3",
                    params![c.id, pin, c.project],
                );
            }
        }
        conntest::Gate::Stop(ers) if ers.needs_trust => {
            report.certificate = ers.certificate;
            report.certificate_state = ers.certificate_state;
            report.kept_fingerprint = ers.kept_fingerprint;
            report.needs_trust = true;
            report.notes.push(format!("Port {port} (ERS), which endpoint records are read from, shows another certificate than the node's own: it is the one shown here, and nothing is sent to that port until it is approved."));
        }
        conntest::Gate::Stop(_) => report.notes.push(format!(
            "Port {port} (ERS) was not reached, so endpoint records cannot be read from this node; turn ERS on in ISE if they are wanted."
        )),
    }
    report
}

/// How long the ERS port is waited for: it is closed on many nodes.
const ERS_REACH: std::time::Duration = std::time::Duration::from_secs(4);

/// The second step for ISE: one read of the node's Version, pinned.
async fn ise_after_gate(
    mut report: conntest::TestReport,
    c: &Opened,
    pin: &str,
) -> conntest::TestReport {
    let (host, port) = conntest::split_authority(&c.host);
    let ise = match corelens_ise::Ise::new(
        &host,
        Some(port),
        &c.username,
        &c.secret,
        corelens_ise::Pin::Known(pin.to_string()),
    ) {
        Ok(i) => i,
        Err(e) => {
            report.sign_in_message = Some(format!("The login was not sent: {e}."));
            return report;
        }
    };
    match ise.version().await {
        Ok(v) => {
            report.signed_in = Some(true);
            report.sign_in_message = Some("ISE accepted the login.".into());
            report.version = Some(v.version.clone()).filter(|x| !x.is_empty());
            report.node = Some(format!(
                "{} answers as {}.",
                if v.product.is_empty() {
                    "ISE"
                } else {
                    v.product.as_str()
                },
                v.role()
            ));
        }
        Err(corelens_ise::IseError::Auth(why)) => {
            report.signed_in = Some(false);
            report.sign_in_message = Some(if why.contains("403") {
                format!("ISE refused this user ({why}): the Monitoring REST API needs an administrator in Super Admin, System Admin or MnT Admin. It was sent once and not again.")
            } else {
                format!("ISE refused the login ({why}): the user name or password is not accepted, or the account is from an external identity store, which the Monitoring REST API does not take. It was sent once and not again, so this test cannot lock the account out.")
            });
        }
        Err(corelens_ise::IseError::PinMismatch { was, now }) => {
            report.sign_in_message = Some(format!("The certificate changed between the check and the sign-in (it was {was}, it is now {now}), so the login was not sent."));
        }
        Err(corelens_ise::IseError::NotApproved { .. }) => {
            report.sign_in_message =
                Some("The certificate has not been approved, so the login was not sent.".into());
        }
        Err(corelens_ise::IseError::Status(code, _)) => {
            report.sign_in_message = Some(format!("ISE answered the Version call with HTTP {code}: this may not be the node with the Monitoring persona."));
        }
        Err(e) => {
            report.sign_in_message = Some(format!("The Version call did not complete: {e}."));
        }
    }
    report
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// An application with an unlocked vault, project `p1` open, and one
    /// connection of `kind` saved in that project at a local port nothing
    /// listens on, so a sign-in fails at once without leaving the machine.
    fn state(kind: &str) -> AppState {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&conn);
        let (header, key) = vault::create("fixture vault passphrase").unwrap();
        crate::db::create_vault(&conn, &header.salt, &header.verifier, 1).unwrap();
        table(&conn).unwrap();
        let sealed = vault::seal(&key, "not-a-real-password").unwrap();
        conn.execute(
            "INSERT INTO manager_connections (id, kind, label, host, username, nonce, cipher, pin, pin_ers, saved_ms, project_id)
             VALUES ('m1', ?1, 'Lab manager', '127.0.0.1:1', 'reader', ?2, ?3, NULL, NULL, 1, 'p1')",
            params![kind, sealed.nonce, sealed.ciphertext],
        )
        .unwrap();
        let (engine, _rx) = corelens_probe::Engine::new(4);
        AppState {
            engine,
            db: Mutex::new(conn),
            session_id: Mutex::new(None),
            project_id: Mutex::new(None),
            jobs: Arc::new(crate::jobs::Jobs::default()),
            vault_key: Mutex::new(Some(key)),
            limiter: crate::ratelimit::RateLimiter::default(),
            sessions: Arc::new(crate::terminal::Sessions::default()),
            export_targets: crate::commands::ExportTargets::default(),
            open_project: Mutex::new(Some("p1".into())),
            open_workspace: Mutex::new(None),
            ledger_keys: crate::mcp::ledger_sign::SigningKeys::in_memory(),
            licence: Arc::new(crate::licence::Licensing::permitting()),
            drafts: Default::default(),
        }
    }

    fn uses(state: &AppState) -> Vec<Value> {
        let conn = state.db.lock().unwrap();
        crate::mcp::ledger::records(&conn, &crate::mcp::ledger::project_chain("p1"))
            .unwrap()
            .into_iter()
            .filter(|(_, kind, _, _)| kind == crate::device_ledger::CREDENTIAL_USED)
            .map(|(_, _, _, body)| body)
            .collect()
    }

    fn run<T>(f: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(f)
    }

    /// Every FMC login Diagnose sends is in the record of where logins
    /// were used, whether or not the FMC turns out to manage the run's
    /// devices, and whether or not the sign-in succeeds.
    #[test]
    fn every_fmc_sign_in_of_a_diagnosis_is_recorded() {
        let state = state("fmc");
        let targets = vec![("edge-fw".to_string(), "192.0.2.1".to_string())];
        let out = run(diagnose_inputs(&state, "p1", &targets, None, None, false));
        assert!(out.is_empty());
        // Another project's diagnosis signs in to none of p1's.
        run(diagnose_inputs(&state, "p2", &targets, None, None, false));
        let used = uses(&state);
        assert_eq!(used.len(), 1, "{used:?}");
        assert_eq!(used[0]["connection"], "Lab manager");
        assert_eq!(used[0]["host"], "127.0.0.1:1");
    }

    /// A diagnosis the assistant started does not ask ISE about a client
    /// while connected devices are closed to the AI: a MAC address and a
    /// user name would reach the model in the findings.
    #[test]
    fn an_assistants_diagnosis_does_not_ask_ise_while_connected_devices_are_closed_to_it() {
        let state = state("ise");
        let client = Some("aa:bb:cc:00:11:22");
        let out = run(diagnose_inputs(&state, "p1", &[], None, client, true));
        assert!(uses(&state).is_empty(), "no ISE login was used");
        let said: Vec<String> = out
            .iter()
            .flat_map(|d| d.outputs.iter())
            .filter_map(|o| o.error.clone())
            .collect();
        assert!(
            said.iter()
                .any(|e| e.contains("Let the AI use connected devices")),
            "{said:?}"
        );
        // Opened to the AI, the same run asks ISE, and the login's use is
        // recorded.
        crate::db::set_setting(
            &state.db.lock().unwrap(),
            crate::connected::AI_TOOLS_KEY,
            Some("1"),
        )
        .unwrap();
        run(diagnose_inputs(&state, "p1", &[], None, client, true));
        assert_eq!(uses(&state).len(), 1);
        // The person's own run asks ISE whatever the setting.
        crate::db::set_setting(
            &state.db.lock().unwrap(),
            crate::connected::AI_TOOLS_KEY,
            None,
        )
        .unwrap();
        run(diagnose_inputs(&state, "p1", &[], None, client, false));
        assert_eq!(uses(&state).len(), 2);
    }

    // ------------------------------------------------- connection test

    /// HTTP Basic for `reader` and the fixture's obviously fake password.
    const BASIC: &str = "Basic cmVhZGVyOm5vdC1hLXJlYWwtcGFzc3dvcmQ=";
    const TOKEN: &str = "fake-token-not-a-secret";
    const DOMAIN: &str = "0000aaaa-1111-2222-3333-444455556666";

    /// A manager on a local port over TLS, with a throwaway certificate
    /// made here: an FMC's token request, version and domains, and an ISE
    /// node's Version. Every request's path is recorded.
    pub(crate) struct Fake {
        pub(crate) host: String,
        pub(crate) fingerprint: String,
        pub(crate) asked: Arc<Mutex<Vec<String>>>,
    }

    fn answer(path: &str, auth: &str, token: &str, records: &str) -> (u16, String, String) {
        let config = format!("/api/fmc_config/v1/domain/{DOMAIN}/");
        match path {
            "/api/fmc_platform/v1/auth/generatetoken" if auth == BASIC => (
                204,
                format!("X-auth-access-token: {TOKEN}\r\nDOMAIN_UUID: {DOMAIN}\r\n"),
                String::new(),
            ),
            "/admin/API/mnt/Version" if auth == BASIC => (
                200,
                String::new(),
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?><product name=\"Cisco Identity Services Engine\"><version>3.2.0.542</version><type_of_node>1</type_of_node></product>".into(),
            ),
            _ if token != TOKEN => (401, String::new(), String::new()),
            "/api/fmc_platform/v1/info/serverversion" => (
                200,
                String::new(),
                r#"{"items":[{"serverVersion":"7.7.0 (build 91)","type":"ServerVersion"}]}"#.into(),
            ),
            "/api/fmc_platform/v1/info/domain" => (
                200,
                String::new(),
                format!(r#"{{"items":[{{"uuid":"{DOMAIN}","name":"Global","type":"Domain"}}]}}"#),
            ),
            p if !records.is_empty()
                && p.starts_with(&format!("{config}devices/devicerecords?")) =>
            {
                (200, String::new(), format!(r#"{{"items":{records}}}"#))
            }
            p if !records.is_empty() && p.starts_with(&config) => {
                (200, String::new(), r#"{"items":[]}"#.into())
            }
            _ => (404, String::new(), String::new()),
        }
    }

    fn fake() -> Fake {
        fake_serving("")
    }

    /// An FMC that also lists these device records (a JSON array, as the
    /// FMC's `items`) and answers every other listing with none.
    pub(crate) fn fake_serving(records: &'static str) -> Fake {
        use std::io::{Read, Write};
        let key = rcgen::KeyPair::generate().unwrap();
        let cert = rcgen::CertificateParams::new(vec!["manager-test.invalid".to_string()])
            .unwrap()
            .self_signed(&key)
            .unwrap();
        let fingerprint = corelens_collect::api::CertPin::fingerprint(cert.der());
        let der = rustls_pki_types::CertificateDer::from(cert.der().to_vec());
        let key = rustls_pki_types::PrivateKeyDer::try_from(key.serialize_der()).unwrap();
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = Arc::new(
            rustls::ServerConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(vec![der], key)
                .unwrap(),
        );
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let log = Arc::clone(&asked);
        std::thread::spawn(move || {
            for tcp in listener.incoming().flatten() {
                let config = Arc::clone(&config);
                let log = Arc::clone(&log);
                std::thread::spawn(move || {
                    let conn = rustls::ServerConnection::new(config).unwrap();
                    let mut tls = rustls::StreamOwned::new(conn, tcp);
                    let mut buf = Vec::new();
                    loop {
                        let mut chunk = [0u8; 4096];
                        let n = match tls.read(&mut chunk) {
                            Ok(0) | Err(_) => return,
                            Ok(n) => n,
                        };
                        buf.extend_from_slice(&chunk[..n]);
                        while let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&buf[..end]).to_string();
                            buf.drain(..end + 4);
                            let path = head
                                .lines()
                                .next()
                                .and_then(|l| l.split_whitespace().nth(1))
                                .unwrap_or("")
                                .to_string();
                            let header = |name: &str| {
                                head.lines()
                                    .filter_map(|l| l.split_once(':'))
                                    .find(|(k, _)| k.trim().eq_ignore_ascii_case(name))
                                    .map(|(_, v)| v.trim().to_string())
                                    .unwrap_or_default()
                            };
                            log.lock().unwrap().push(path.clone());
                            let (status, extra, body) = answer(
                                &path,
                                &header("authorization"),
                                &header("x-auth-access-token"),
                                records,
                            );
                            let out = format!(
                                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n{extra}\r\n{body}",
                                body.len()
                            );
                            if tls.write_all(out.as_bytes()).is_err() {
                                return;
                            }
                        }
                    }
                });
            }
        });
        Fake {
            host,
            fingerprint,
            asked,
        }
    }

    /// An FMC connection saved in `state` as `m1` for project `p1`, named
    /// `label`, at `host` with its certificate's fingerprint `pin` kept,
    /// for the fixture's user and password.
    pub(crate) fn save_fmc(state: &AppState, label: &str, host: &str, pin: &str) {
        let conn = state.db.lock().unwrap();
        table(&conn).unwrap();
        let key = state.vault_key.lock().unwrap();
        let sealed = vault::seal(key.as_ref().unwrap(), "not-a-real-password").unwrap();
        conn.execute(
            "INSERT INTO manager_connections (id, kind, label, host, username, nonce, cipher, pin, pin_ers, saved_ms, project_id)
             VALUES ('m1', 'fmc', ?1, ?2, 'reader', ?3, ?4, ?5, ?5, 1, 'p1')",
            params![label, host, sealed.nonce, sealed.ciphertext, pin],
        )
        .unwrap();
    }

    /// The saved connection `m1` pointed at `host`, with `pin` kept.
    fn point_at(state: &AppState, host: &str, pin: Option<&str>) {
        state
            .db
            .lock()
            .unwrap()
            .execute(
                "UPDATE manager_connections SET host = ?1, pin = ?2, pin_ers = ?2 WHERE id = 'm1'",
                params![host, pin],
            )
            .unwrap();
    }

    fn kept_pin(state: &AppState) -> Option<String> {
        state
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT pin FROM manager_connections WHERE id = 'm1'",
                [],
                |r| r.get(0),
            )
            .unwrap()
    }

    /// The uses of a login the application's own chain records.
    fn app_uses(state: &AppState) -> Vec<Value> {
        let conn = state.db.lock().unwrap();
        crate::mcp::ledger::records(&conn, crate::mcp::ledger::APP_CHAIN)
            .unwrap()
            .into_iter()
            .filter(|(_, kind, _, _)| kind == crate::device_ledger::CREDENTIAL_USED)
            .map(|(_, _, _, body)| body)
            .collect()
    }

    /// Saves a connection through the page's command for `project`.
    fn save_in(state: &AppState, project: &str, label: &str, host: &str, secret: &str) -> String {
        save(
            state,
            project,
            None,
            Fields {
                kind: "fmc".into(),
                label: label.into(),
                host: host.into(),
                username: "reader".into(),
                secret: Some(secret.into()),
            },
        )
        .unwrap()
    }

    fn open_project(state: &AppState, project: &str) {
        *state.open_project.lock().unwrap() = Some(project.into());
    }

    fn ids(list: &[ConnectionSummary]) -> Vec<String> {
        list.iter().map(|c| c.id.clone()).collect()
    }

    /// Discarding the vault takes every project's connections, so the
    /// question before it can say how many there are.
    #[test]
    fn the_connections_a_discarded_vault_takes_are_counted() {
        let state = state("fmc");
        open_project(&state, "p1");
        save_in(&state, "p1", "FMC one", "192.0.2.50", "not-a-real-password");
        open_project(&state, "p2");
        save_in(&state, "p2", "FMC two", "192.0.2.51", "not-a-real-password");
        let conn = state.db.lock().unwrap();
        let there = count(&conn).unwrap();
        assert!(there >= 2, "{there}");
        assert_eq!(discard(&conn).unwrap(), there);
        assert_eq!(count(&conn).unwrap(), 0);
    }

    /// One project's connections are its own: another project open sees,
    /// opens, tests, changes and deletes none of them, Diagnose and the
    /// reach of devices name none of them, and a page naming a project
    /// other than the one open is refused.
    #[test]
    fn a_project_never_reaches_another_projects_connections() {
        let state = state("fmc");
        let a = save_in(
            &state,
            "p1",
            "Customer A FMC",
            "127.0.0.1:2",
            "fake-secret-of-a",
        );
        open_project(&state, "p2");
        let b = save_in(
            &state,
            "p2",
            "Customer B FMC",
            "127.0.0.1:3",
            "fake-secret-of-b",
        );

        // p2 is open: its list holds its own only, and p1's is refused.
        assert_eq!(ids(&list(&state, "p2").unwrap()), std::slice::from_ref(&b));
        assert!(list(&state, "p1").is_err(), "another project's list");
        assert!(list(&state, "").is_err(), "no project, no connections");
        assert!(save(
            &state,
            "p1",
            None,
            Fields {
                kind: "fmc".into(),
                label: "x".into(),
                host: "192.0.2.99".into(),
                username: "reader".into(),
                secret: Some("fake".into()),
            },
        )
        .is_err());
        assert!(delete(&state, "p1", &a).is_err());
        assert!(forget_pin(&state, "p1", &a).is_err());
        assert!(adopt(&state, "p1", "m1").is_err());

        // Named by p2, p1's connection does not exist: not opened, not
        // tested, not changed, not deleted.
        let opened = open(&state, "p2", &["fmc"], None).unwrap();
        assert_eq!(opened.id, b);
        assert_eq!(&*opened.secret, "fake-secret-of-b");
        for name in [a.as_str(), "Customer A FMC", "127.0.0.1:2"] {
            let Err(e) = open(&state, "p2", &["fmc"], Some(name)) else {
                panic!("p2 opened p1's connection by {name}");
            };
            assert!(
                !e.contains("Customer A") && !e.contains("127.0.0.1:2"),
                "{e}"
            );
        }
        assert!(run(test_connection(&state, "p2", &a, None)).is_err());
        delete(&state, "p2", &a).unwrap();
        forget_pin(&state, "p2", &a).unwrap();
        let changed = save(
            &state,
            "p2",
            Some(a.clone()),
            Fields {
                kind: "fmc".into(),
                label: "Taken over".into(),
                host: "203.0.113.5".into(),
                username: "reader".into(),
                secret: Some("fake-other".into()),
            },
        )
        .unwrap();
        assert_ne!(changed, a, "another project's id makes a new connection");
        delete(&state, "p2", &changed).unwrap();
        {
            let conn = state.db.lock().unwrap();
            let kept: Vec<String> = rows(&conn, "p1")
                .unwrap()
                .into_iter()
                .map(|r| format!("{} {}", r.label, r.host))
                .collect();
            assert!(
                kept.contains(&"Customer A FMC 127.0.0.1:2".to_string()),
                "{kept:?}"
            );
            assert_eq!(fmc_names(&conn, "p2"), ["Customer B FMC"]);
            assert!(!fmc_names(&conn, "p1").contains(&"Customer B FMC".to_string()));
            assert!(fmc_names(&conn, "").is_empty());
        }
        // Diagnose in p2 signs in to p2's FMC only: one use, of B.
        let targets = vec![("edge-fw".to_string(), "192.0.2.1".to_string())];
        run(diagnose_inputs(&state, "p2", &targets, None, None, false));
        let conn = state.db.lock().unwrap();
        let used: Vec<Value> =
            crate::mcp::ledger::records(&conn, &crate::mcp::ledger::project_chain("p2"))
                .unwrap()
                .into_iter()
                .filter(|(_, kind, _, _)| kind == crate::device_ledger::CREDENTIAL_USED)
                .map(|(_, _, _, body)| body)
                .collect();
        assert_eq!(used.len(), 1, "{used:?}");
        assert_eq!(used[0]["connection"], "Customer B FMC");
    }

    /// The table as it was before connections were a project's, with one
    /// connection and its kept certificates: what an upgraded install has.
    fn state_before_projects() -> AppState {
        let state = state("fmc");
        let conn = state.db.lock().unwrap();
        let key = state.vault_key.lock().unwrap();
        let sealed = vault::seal(key.as_ref().unwrap(), "fake-old-token").unwrap();
        conn.execute_batch(
            "DROP TABLE manager_connections;
             CREATE TABLE manager_connections (
                id TEXT PRIMARY KEY, kind TEXT NOT NULL, label TEXT NOT NULL,
                host TEXT NOT NULL, username TEXT NOT NULL, nonce BLOB NOT NULL,
                cipher BLOB NOT NULL, pin TEXT, pin_ers TEXT, saved_ms INTEGER NOT NULL
             );",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO manager_connections (id, kind, label, host, username, nonce, cipher, pin, pin_ers, saved_ms)
             VALUES ('old1', 'ise', 'Old ISE', '192.0.2.20', 'reader', ?1, ?2, ?3, ?4, 1)",
            params![sealed.nonce, sealed.ciphertext, "aa".repeat(32), "bb".repeat(32)],
        )
        .unwrap();
        drop(conn);
        drop(key);
        state
    }

    /// After the upgrade, a connection saved for the whole application is
    /// lost by none and given to none: each project lists it among those
    /// saved before, copies it in (secret and kept certificates with it)
    /// or deletes it; the copies stay their projects'.
    #[test]
    fn connections_saved_before_are_offered_to_each_project_and_given_to_none() {
        let state = state_before_projects();
        assert!(list(&state, "p1").unwrap().is_empty(), "nothing assigned");
        assert!(
            open(&state, "p1", &["ise"], None).is_err(),
            "nothing read through it"
        );
        let was = before(&state, "p1").unwrap();
        assert_eq!(ids(&was), ["old1"]);
        assert!(was[0].pinned && was[0].label == "Old ISE");

        let copy = adopt(&state, "p1", "old1").unwrap();
        assert_ne!(copy, "old1");
        let mine = list(&state, "p1").unwrap();
        assert_eq!(ids(&mine), std::slice::from_ref(&copy));
        assert!(mine[0].pinned, "the kept certificate came with it");
        let opened = open(&state, "p1", &["ise"], None).unwrap();
        assert_eq!(&*opened.secret, "fake-old-token");
        assert_eq!(opened.pin, Some("aa".repeat(32)));
        assert_eq!(opened.pin_ers, Some("bb".repeat(32)));
        assert!(adopt(&state, "p1", "old1").is_err(), "already here");
        assert_eq!(
            ids(&before(&state, "p1").unwrap()),
            ["old1"],
            "still offered"
        );

        // Another project still sees it offered, not as its own.
        open_project(&state, "p2");
        assert!(list(&state, "p2").unwrap().is_empty());
        assert_eq!(ids(&before(&state, "p2").unwrap()), ["old1"]);
        assert!(!ids(&before(&state, "p2").unwrap()).contains(&copy));
        // A project's own delete does not reach the one saved before.
        delete(&state, "p2", "old1").unwrap();
        assert_eq!(ids(&before(&state, "p2").unwrap()), ["old1"]);
        delete_before(&state, "p2", "old1").unwrap();
        assert!(before(&state, "p2").unwrap().is_empty());
        // Delete before removes only one saved before, never a project's.
        delete_before(&state, "p2", &copy).unwrap();
        open_project(&state, "p1");
        assert_eq!(ids(&list(&state, "p1").unwrap()), [copy]);
    }

    /// A deleted project takes its connections; another project's and the
    /// ones saved before stay.
    #[test]
    fn deleting_a_project_takes_its_connections() {
        let state = state_before_projects();
        save_in(&state, "p1", "Gone with p1", "192.0.2.30", "fake-a");
        open_project(&state, "p2");
        save_in(&state, "p2", "Kept with p2", "192.0.2.31", "fake-b");
        let conn = state.db.lock().unwrap();
        crate::db::delete_project(&conn, "p1").unwrap();
        assert!(rows(&conn, "p1").unwrap().is_empty());
        assert_eq!(rows(&conn, "p2").unwrap().len(), 1);
        assert_eq!(rows(&conn, BEFORE).unwrap().len(), 1);
    }

    /// A certificate not seen before is shown and the login waits; once the
    /// person trusts that fingerprint it is kept, the use of the login is
    /// recorded, and one sign-in says the FMC's version.
    #[test]
    fn a_test_signs_in_only_after_the_certificate_is_trusted_and_records_the_login() {
        let state = state("fmc");
        let server = fake();
        point_at(&state, &server.host, None);
        let t = run(test_connection(&state, "p1", "m1", None)).unwrap();
        assert!(
            t.report.needs_trust && t.report.signed_in.is_none(),
            "{t:?}"
        );
        assert_eq!(t.report.certificate_state.as_deref(), Some("new"));
        assert_eq!(
            t.report.certificate.as_ref().unwrap().fingerprint,
            server.fingerprint
        );
        assert!(server.asked.lock().unwrap().is_empty(), "nothing was sent");
        assert!(uses(&state).is_empty(), "no login used");
        assert_eq!(kept_pin(&state), None);
        assert!(!t.pinned);

        let t = run(test_connection(
            &state,
            "p1",
            "m1",
            Some(&server.fingerprint),
        ))
        .unwrap();
        assert_eq!(t.report.signed_in, Some(true), "{t:?}");
        assert_eq!(t.report.certificate_state.as_deref(), Some("trusted"));
        assert_eq!(t.report.version.as_deref(), Some("7.7.0 (build 91)"));
        assert_eq!(t.report.domains, ["Global"]);
        assert!(t.pinned && t.tested_ms > 0);
        assert_eq!(
            kept_pin(&state).as_deref(),
            Some(server.fingerprint.as_str())
        );
        let used = uses(&state);
        assert_eq!(used.len(), 1, "{used:?}");
        assert_eq!(used[0]["purpose"], "Settings: test connection");
        assert!(
            app_uses(&state).is_empty(),
            "recorded in the project's chain"
        );
        assert_eq!(
            server
                .asked
                .lock()
                .unwrap()
                .iter()
                .filter(|p| p.ends_with("/generatetoken"))
                .count(),
            1
        );
        let page = serde_json::to_string(&t).unwrap();
        assert!(
            !page.contains("not-a-real-password") && !page.contains(TOKEN),
            "{page}"
        );
        assert!(
            page.contains("\"signedIn\":true") && page.contains("\"testedMs\""),
            "{page}"
        );

        // Kept now: the next test signs in without asking again.
        let t = run(test_connection(&state, "p1", "m1", None)).unwrap();
        assert_eq!(t.report.certificate_state.as_deref(), Some("kept"));
        assert_eq!(t.report.signed_in, Some(true));
        // Something other than a fingerprint is refused before anything.
        assert!(run(test_connection(&state, "p1", "m1", Some("yes"))).is_err());
        assert!(run(test_connection(&state, "p1", "nope", None)).is_err());
    }

    /// A certificate nobody has approved yet: the assistant's reads and
    /// Diagnose send no login to it, keep nothing and say where it is
    /// approved. ISE's reads are held to the same.
    #[test]
    fn a_read_sends_no_login_to_a_certificate_nobody_has_approved() {
        let state = state("fmc");
        let server = fake();
        point_at(&state, &server.host, None);
        let Err(said) = run(sign_in_fmc(&state, "p1", None)) else {
            panic!("a read signed in through a certificate nobody approved");
        };
        assert!(
            said.contains("not been approved")
                && said.contains(&server.fingerprint)
                && said.contains("Test connection"),
            "{said}"
        );
        let targets = vec![("edge-fw".to_string(), "192.0.2.1".to_string())];
        let out = run(diagnose_inputs(&state, "p1", &targets, None, None, false));
        assert!(
            out.iter()
                .flat_map(|d| d.outputs.iter())
                .filter_map(|o| o.error.as_deref())
                .any(|e| e.contains("not been approved")),
            "{out:?}"
        );
        assert!(server.asked.lock().unwrap().is_empty(), "no login was sent");
        assert_eq!(kept_pin(&state), None, "nothing kept by a read");

        let ise = corelens_ise::Ise::new(
            "127.0.0.1",
            server.host.rsplit(':').next().and_then(|p| p.parse().ok()),
            "reader",
            "not-a-real-password",
            ise_pin(&None),
        )
        .unwrap();
        let said = run(ise.version()).unwrap_err();
        assert!(
            matches!(said, corelens_ise::IseError::NotApproved { .. }),
            "{said:?}"
        );
        assert!(server.asked.lock().unwrap().is_empty(), "no login was sent");
    }

    /// A certificate other than the one kept: the assistant's reads and
    /// Diagnose refuse and say to use Test connection, keeping the old
    /// fingerprint; the test shows both and sends nothing until trusted.
    #[test]
    fn a_changed_certificate_is_refused_by_reads_and_diagnose_until_trusted_in_the_test() {
        let state = state("fmc");
        let server = fake();
        let was = "ab".repeat(32);
        point_at(&state, &server.host, Some(&was));
        let Err(said) = run(sign_in_fmc(&state, "p1", None)) else {
            panic!("a read signed in through a changed certificate");
        };
        assert!(
            said.contains("certificate changed") && said.contains("Test connection"),
            "{said}"
        );
        assert_eq!(
            kept_pin(&state).as_deref(),
            Some(was.as_str()),
            "not re-pinned"
        );

        let targets = vec![("edge-fw".to_string(), "192.0.2.1".to_string())];
        let out = run(diagnose_inputs(&state, "p1", &targets, None, None, false));
        let errors: Vec<String> = out
            .iter()
            .flat_map(|d| d.outputs.iter())
            .filter_map(|o| o.error.clone())
            .collect();
        assert!(
            errors.iter().any(|e| e.contains("Test connection")),
            "Diagnose says why it did not read the FMC: {errors:?}"
        );
        assert_eq!(kept_pin(&state).as_deref(), Some(was.as_str()));
        assert!(server.asked.lock().unwrap().is_empty(), "no login was sent");

        let t = run(test_connection(&state, "p1", "m1", None)).unwrap();
        assert_eq!(t.report.certificate_state.as_deref(), Some("changed"));
        assert_eq!(t.report.kept_fingerprint.as_deref(), Some(was.as_str()));
        assert_eq!(
            t.report.certificate.as_ref().unwrap().fingerprint,
            server.fingerprint
        );
        assert!(t.report.needs_trust && t.report.signed_in.is_none());
        assert!(server.asked.lock().unwrap().is_empty());

        let t = run(test_connection(
            &state,
            "p1",
            "m1",
            Some(&server.fingerprint),
        ))
        .unwrap();
        assert_eq!(t.report.signed_in, Some(true), "{t:?}");
        assert_eq!(
            kept_pin(&state).as_deref(),
            Some(server.fingerprint.as_str())
        );
        assert!(
            run(sign_in_fmc(&state, "p1", None)).is_ok(),
            "reads go on with the new one"
        );
    }

    /// What the assistant's ISE tools answer names no person, also when one
    /// endpoint is asked about; a MAC address given as the name stays.
    #[test]
    fn the_ise_tools_give_the_model_no_user_name() {
        let session = corelens_ise::Session {
            user: "fixture.person".into(),
            mac: "00:00:5E:00:53:01".into(),
            ..Default::default()
        };
        let refused = corelens_ise::AuthRecord {
            user: "EXAMPLE\\fixture.person".into(),
            failure_reason: "fixture reason".into(),
            ..Default::default()
        };
        for line in [session_line(&session), failure_line(&refused)] {
            assert!(!line.contains("fixture.person"), "{line}");
            assert!(line.contains("user=user-"), "{line}");
        }
        assert_eq!(session_line(&session), session_line(&session));
        assert!(session_line(&session).contains("00:00:5E:00:53:01"));
        let by_mac = corelens_ise::Session {
            user: "00-00-5E-00-53-01".into(),
            ..Default::default()
        };
        assert!(session_line(&by_mac).contains("user=00-00-5E-00-53-01"));
    }

    /// ISE: one read of the node's Version, and a refused login sent once.
    #[test]
    fn an_ise_test_reads_the_node_s_version_and_a_refusal_is_sent_once() {
        let state = state("ise");
        let server = fake();
        point_at(&state, &server.host, Some(&server.fingerprint));
        let t = run(test_connection(&state, "p1", "m1", None)).unwrap();
        assert_eq!(t.report.signed_in, Some(true), "{t:?}");
        assert_eq!(t.report.version.as_deref(), Some("3.2.0.542"));
        assert!(
            t.report
                .node
                .as_deref()
                .is_some_and(|n| n.contains("the active Monitoring node")),
            "{t:?}"
        );
        assert_eq!(
            *server.asked.lock().unwrap(),
            ["/admin/API/mnt/Version".to_string()]
        );
        assert_eq!(uses(&state).len(), 1);

        let sealed = vault::seal(
            state.vault_key.lock().unwrap().as_ref().unwrap(),
            "wrong-fake-password",
        )
        .unwrap();
        state
            .db
            .lock()
            .unwrap()
            .execute(
                "UPDATE manager_connections SET nonce = ?1, cipher = ?2 WHERE id = 'm1'",
                params![sealed.nonce, sealed.ciphertext],
            )
            .unwrap();
        server.asked.lock().unwrap().clear();
        let t = run(test_connection(&state, "p1", "m1", None)).unwrap();
        assert_eq!(t.report.signed_in, Some(false), "{t:?}");
        assert!(
            t.report
                .sign_in_message
                .as_deref()
                .is_some_and(|m| m.contains("refused the login") && m.contains("once")),
            "{t:?}"
        );
        assert_eq!(server.asked.lock().unwrap().len(), 1, "sent once");
    }
}
