//! Investigations: the only way an assistant reaches a device.
//!
//! An assistant (over the bridge or in the in-app chat) proposes one: the
//! complaint, the exact devices and a command budget. Nothing is sent to a
//! device until the engineer approves it in the Corelens window, which
//! shows who is asking and those three things. Every show command and every
//! diagnosis an assistant then asks for names the investigation, is held to
//! its devices, and counts against its budget; neither can grow except by a
//! new proposal. An investigation ends when it is closed or has gone unused
//! for [`IDLE_MS`]. Proposals, decisions, expiries and refusals are all in
//! the audit log. The engineer's own work in the window needs none of this.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::oneshot;

use super::{audit, project, Host, Raw, Source};
use crate::commands::AppState;
use crate::vault_commands::db_err;

/// How long an approved investigation may go unused before it expires.
pub const IDLE_MS: i64 = 30 * 60 * 1000;
/// The largest budget one proposal may ask for.
pub const MAX_BUDGET: u32 = 2000;
/// The most devices one proposal may name.
pub const MAX_DEVICES: usize = 300;
pub const EVENT: &str = "corelens://investigation";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Proposed,
    Approved,
    Denied,
    TimedOut,
    Closed,
    Expired,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Investigation {
    pub id: String,
    pub project_id: String,
    /// Who is asking, as the dialog names them.
    pub proposer: String,
    pub source: String,
    pub symptom: String,
    /// The devices in scope, by their names on the diagram.
    pub devices: Vec<String>,
    pub budget: u32,
    pub used: u32,
    pub state: State,
    pub created_ms: i64,
    pub deadline_ms: i64,
    pub decided_ms: Option<i64>,
    pub last_used_ms: i64,
    pub note: String,
    /// The live session that approved it without a dialog, by its start
    /// time; it ends with that session.
    #[serde(default)]
    pub live: Option<i64>,
}

/// A live session: for a set time and a set scope, the engineer lets
/// investigations inside that scope start without a dialog. Started only
/// from the window, held in memory only, so a restart ends it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Live {
    pub project_id: String,
    pub devices: Vec<String>,
    pub started_ms: i64,
    pub until_ms: i64,
}

pub const LIVE_DEFAULT_MIN: i64 = 60;
pub const LIVE_MAX_MIN: i64 = 8 * 60;

impl Investigation {
    pub fn left(&self) -> u32 {
        self.budget.saturating_sub(self.used)
    }
}

/// Schema 17.
pub fn tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS investigations (
            id TEXT PRIMARY KEY,
            project_id TEXT NOT NULL,
            created_ms INTEGER NOT NULL,
            body TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS investigations_project ON investigations (project_id, created_ms DESC);",
    )
}

pub fn put(conn: &Connection, i: &Investigation) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO investigations (id, project_id, created_ms, body) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(id) DO UPDATE SET body = excluded.body",
        params![i.id, i.project_id, i.created_ms, serde_json::to_string(i).unwrap_or_default()],
    )?;
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> rusqlite::Result<Option<Investigation>> {
    let body: Option<String> = conn.query_row("SELECT body FROM investigations WHERE id = ?1", params![id], |r| r.get(0)).optional()?;
    Ok(body.and_then(|b| serde_json::from_str(&b).ok()))
}

pub fn list(conn: &Connection, project_id: &str, limit: i64) -> rusqlite::Result<Vec<Investigation>> {
    let mut stmt = conn.prepare("SELECT body FROM investigations WHERE project_id = ?1 ORDER BY created_ms DESC LIMIT ?2")?;
    let rows = stmt.query_map(params![project_id, limit], |r| r.get::<_, String>(0))?;
    Ok(rows.filter_map(Result::ok).filter_map(|b| serde_json::from_str(&b).ok()).collect())
}

pub fn purge_orphans(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute("DELETE FROM investigations WHERE project_id NOT IN (SELECT id FROM projects)", [])
}

/// The proposals waiting for the engineer, and the live session if one is on.
#[derive(Default)]
pub struct Waits {
    waiting: Mutex<HashMap<String, oneshot::Sender<(bool, String)>>>,
    live: Mutex<Option<Live>>,
}

impl Waits {
    /// The live session now, if one is on and has not run out.
    pub fn live(&self) -> Option<Live> {
        self.live.lock().ok().and_then(|l| l.clone()).filter(|l| now_ms() < l.until_ms)
    }

    fn set_live(&self, live: Option<Live>) -> Option<Live> {
        self.live.lock().ok().and_then(|mut l| std::mem::replace(&mut *l, live))
    }

    fn wait(&self, id: &str) -> oneshot::Receiver<(bool, String)> {
        let (tx, rx) = oneshot::channel();
        if let Ok(mut w) = self.waiting.lock() {
            w.insert(id.to_string(), tx);
        }
        rx
    }

    /// The engineer's decision on a waiting proposal.
    pub fn decide(&self, id: &str, approve: bool, note: &str) -> Result<(), String> {
        if !self.waiting.lock().map(|w| w.contains_key(id)).unwrap_or(false) {
            return Err("That investigation is no longer waiting for a decision.".into());
        }
        let tx = self.waiting.lock().map_err(|_| "busy")?.remove(id).ok_or("That investigation is no longer waiting for a decision.")?;
        tx.send((approve, note.to_string())).map_err(|_| "That investigation is no longer waiting for a decision.".to_string())
    }

    /// The proposals waiting now.
    #[cfg(test)]
    pub fn waiting_ids(&self) -> Vec<String> {
        self.waiting.lock().map(|w| w.keys().cloned().collect()).unwrap_or_default()
    }

    pub fn is_waiting(&self, id: &str) -> bool {
        self.waiting.lock().map(|w| w.contains_key(id)).unwrap_or(false)
    }

    fn forget(&self, id: &str) {
        if let Ok(mut w) = self.waiting.lock() {
            w.remove(id);
        }
    }
}

fn now_ms() -> i64 {
    super::now_ms()
}

/// A row in the audit log for something the engineer or the clock did to
/// an investigation (the assistant's own calls are logged as tool calls).
fn note(state: &AppState, i: &Investigation, what: &str, result: String) {
    if let Ok(conn) = state.db.lock() {
        let _ = audit::record(&conn, &audit::Entry { at_ms: now_ms(), project_id: Some(i.project_id.clone()), tool: format!("investigation_{what}"), arguments: i.id.clone(), outcome: "ok".into(), result, ..Default::default() });
    }
}

fn who(source: &Source) -> String {
    match source {
        Source::Mcp { client } => format!("An assistant over the AI bridge ({})", client.as_deref().unwrap_or("client not named")),
        Source::Chat { provider, model } => format!("The chat in Corelens ({provider}, {model})"),
        Source::Operator => "The engineer".into(),
        Source::Diagnose { run } => format!("Diagnosis {run}"),
    }
}

/// `propose_investigation`: records the proposal, shows it in the window
/// and waits for the engineer. Nothing reaches a device here.
pub async fn propose(host: &Host<'_>, project_id: &str, arguments: &Value) -> Raw {
    let mut raw = Raw { result: Err(String::new()), device: String::new(), address: String::new(), command: String::new() };
    let inv = match proposal(host, project_id, arguments) {
        Ok(i) => i,
        Err(e) => {
            raw.result = Err(e);
            return raw;
        }
    };
    let Some(hub) = host.changes else {
        raw.result = Err("Investigations are approved in the Corelens window, and none is open to ask.".into());
        return raw;
    };
    // Inside the engineer's live session: started at once, no dialog.
    if let Some(live) = hub.investigations.live().filter(|l| l.project_id == project_id && inv.devices.iter().all(|d| l.devices.iter().any(|x| x.eq_ignore_ascii_case(d)))) {
        let mut inv = inv;
        inv.state = State::Approved;
        inv.decided_ms = Some(now_ms());
        inv.last_used_ms = now_ms();
        inv.live = Some(live.started_ms);
        inv.note = "started inside the live session".into();
        if let Ok(conn) = host.state.db.lock() {
            if let Err(e) = put(&conn, &inv) {
                raw.result = Err(db_err(e));
                return raw;
            }
        }
        note(host.state, &inv, "approved_live", format!("started inside the live session (until {}): {} device(s), {} commands", live.until_ms, inv.devices.len(), inv.budget));
        if let Some(app) = &host.app {
            use tauri::Emitter;
            let _ = app.emit(EVENT, &inv);
        }
        raw.result = Ok(format!(
            "Approved inside the engineer's live session: investigation {} ({} device(s): {}; a budget of {} commands). Pass investigation_id \"{}\" to run_show_command and run_diagnostic. It ends when the live session ends ({} minutes from now at most), when closed, or after {} minutes unused.",
            inv.id,
            inv.devices.len(),
            inv.devices.join(", "),
            inv.budget,
            inv.id,
            ((live.until_ms - now_ms()) / 60_000).max(0),
            IDLE_MS / 60_000
        ));
        return raw;
    }
    let rx = hub.investigations.wait(&inv.id);
    {
        let conn = match host.state.db.lock() {
            Ok(c) => c,
            Err(_) => {
                raw.result = Err("busy".into());
                return raw;
            }
        };
        if let Err(e) = put(&conn, &inv) {
            raw.result = Err(db_err(e));
            return raw;
        }
    }
    if let Some(app) = &host.app {
        use tauri::Emitter;
        let _ = app.emit(EVENT, &inv);
    }
    let wait = Duration::from_millis((inv.deadline_ms - now_ms()).max(0) as u64);
    let decided = tokio::time::timeout(wait, rx).await;
    hub.investigations.forget(&inv.id);
    let mut inv = inv;
    inv.decided_ms = Some(now_ms());
    let text = match decided {
        Ok(Ok((true, n))) => {
            inv.state = State::Approved;
            inv.last_used_ms = now_ms();
            inv.note = n;
            note(host.state, &inv, "approved", format!("approved: {} device(s), {} commands", inv.devices.len(), inv.budget));
            Ok(format!(
                "Approved: investigation {} ({} device(s): {}; a budget of {} commands). Pass investigation_id \"{}\" to run_show_command and run_diagnostic. Neither the devices nor the budget can grow: ask again with propose_investigation for more. It expires when closed or after {} minutes unused.",
                inv.id,
                inv.devices.len(),
                inv.devices.join(", "),
                inv.budget,
                inv.id,
                IDLE_MS / 60_000
            ))
        }
        Ok(Ok((false, n))) => {
            inv.state = State::Denied;
            inv.note = n.clone();
            note(host.state, &inv, "denied", format!("denied{}", if n.is_empty() { String::new() } else { format!(": {n}") }));
            Err(format!("The engineer did not approve investigation {}{}. No device was contacted.", inv.id, if n.is_empty() { String::new() } else { format!(" ({n})") }))
        }
        _ => {
            inv.state = State::TimedOut;
            note(host.state, &inv, "timed_out", "not decided in time".into());
            Err(format!("Investigation {} was not decided in time, so it lapsed. No device was contacted.", inv.id))
        }
    };
    if let Ok(conn) = host.state.db.lock() {
        let _ = put(&conn, &inv);
    }
    if let Some(app) = &host.app {
        use tauri::Emitter;
        let _ = app.emit(EVENT, &inv);
    }
    raw.result = text;
    raw
}

/// The proposal a call describes, checked: a complaint, devices that are
/// all on the project's diagram, a budget within bounds.
fn proposal(host: &Host<'_>, project_id: &str, arguments: &Value) -> Result<Investigation, String> {
    let symptom = arguments.get("symptom").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).ok_or("propose_investigation needs symptom: what is wrong, in the engineer's words.")?;
    let asked: Vec<String> = arguments.get("devices").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    if asked.is_empty() || asked.len() > MAX_DEVICES {
        return Err(format!("propose_investigation needs devices: 1 to {MAX_DEVICES} devices by name, exactly those to be contacted."));
    }
    let budget = arguments.get("budget").and_then(Value::as_u64).filter(|b| (1..=MAX_BUDGET as u64).contains(b)).ok_or(format!("propose_investigation needs budget: the most commands to send, 1 to {MAX_BUDGET}."))? as u32;
    let all = {
        let conn = host.state.db.lock().map_err(db_err)?;
        let package = crate::db::load_project(&conn, project_id).map_err(db_err)?.ok_or("The project open in Corelens could not be read.")?;
        project::devices(&package.document)
    };
    let mut devices: Vec<String> = Vec::new();
    for name in &asked {
        let d = project::resolve(&all, name)?;
        if !devices.iter().any(|x| x == d.label()) {
            devices.push(d.label().to_string());
        }
    }
    let minutes = super::changes::timeout_minutes(host.state);
    let now = now_ms();
    Ok(Investigation {
        id: format!("i{}", &uuid::Uuid::new_v4().simple().to_string()[..7]),
        project_id: project_id.into(),
        proposer: who(&host.source),
        source: host.source.kind().into(),
        symptom: symptom.chars().take(500).collect(),
        devices,
        budget,
        used: 0,
        state: State::Proposed,
        created_ms: now,
        deadline_ms: now + minutes * 60_000,
        decided_ms: None,
        last_used_ms: now,
        note: String::new(),
        live: None,
    })
}

/// What a device-touching call may do inside its investigation: the devices
/// it may touch and how many commands are left.
pub struct Ticket {
    pub id: String,
    pub devices: Vec<String>,
    pub left: u32,
}

/// Whether a call from an assistant may contact these devices: an approved,
/// open, recently used investigation of this project, naming every one of
/// them, with budget left. An idle one expires here.
pub fn admit(host: &Host<'_>, project_id: &str, arguments: &Value, devices: &[String]) -> Result<Ticket, String> {
    let id = arguments.get("investigation_id").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).ok_or(
        "No device is contacted outside an investigation the engineer approved. Call propose_investigation with the complaint, the exact devices and a command budget, then pass the investigation_id it returns.",
    )?;
    let conn = host.state.db.lock().map_err(db_err)?;
    let mut inv = get(&conn, id).map_err(db_err)?.filter(|i| i.project_id == project_id).ok_or(format!("{id} is not an investigation of the open project."))?;
    match inv.state {
        State::Approved => {}
        State::Proposed => return Err(format!("Investigation {id} is still waiting for the engineer's approval.")),
        other => return Err(format!("Investigation {id} is {} and contacts no device; propose a new one.", describe(other))),
    }
    if let Some(started) = inv.live {
        let current = host.changes.and_then(|h| h.investigations.live()).filter(|l| l.started_ms == started);
        if current.is_none() {
            inv.state = State::Expired;
            let _ = put(&conn, &inv);
            drop(conn);
            note(host.state, &inv, "expired", "its live session ended".into());
            return Err(format!("Investigation {id} was started inside a live session that has ended; propose a new one."));
        }
    }
    if now_ms() - inv.last_used_ms > IDLE_MS {
        inv.state = State::Expired;
        let _ = put(&conn, &inv);
        drop(conn);
        note(host.state, &inv, "expired", format!("unused for more than {} minutes", IDLE_MS / 60_000));
        return Err(format!("Investigation {id} went unused for more than {} minutes and has expired; propose a new one.", IDLE_MS / 60_000));
    }
    let outside: Vec<&String> = devices.iter().filter(|d| !inv.devices.iter().any(|x| x.eq_ignore_ascii_case(d))).collect();
    if !outside.is_empty() {
        return Err(format!(
            "Investigation {id} covers {}; {} is not in it. Its devices cannot grow: propose a new investigation that names them.",
            inv.devices.join(", "),
            outside.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
        ));
    }
    if inv.left() == 0 {
        return Err(format!("Investigation {id} has used its whole budget of {} commands. Its budget cannot grow: propose a new investigation.", inv.budget));
    }
    let left = inv.left();
    Ok(Ticket { id: inv.id, devices: inv.devices, left })
}

/// Counts what a call sent against its investigation.
pub fn spend(state: &AppState, id: &str, commands: u32) {
    if let Ok(conn) = state.db.lock() {
        if let Ok(Some(mut inv)) = get(&conn, id) {
            inv.used = inv.used.saturating_add(commands).min(inv.budget);
            inv.last_used_ms = now_ms();
            let _ = put(&conn, &inv);
        }
    }
}

fn describe(s: State) -> &'static str {
    match s {
        State::Proposed => "waiting for approval",
        State::Approved => "open",
        State::Denied => "denied",
        State::TimedOut => "lapsed before a decision",
        State::Closed => "closed",
        State::Expired => "expired",
    }
}

/// Closes an investigation: from the assistant (`close_investigation`) or
/// the engineer. Nothing more is contacted in it.
pub fn close(state: &AppState, project_id: &str, id: &str, by: &str) -> Result<Investigation, String> {
    let mut inv = {
        let conn = state.db.lock().map_err(db_err)?;
        let mut inv = get(&conn, id).map_err(db_err)?.filter(|i| i.project_id == project_id).ok_or(format!("{id} is not an investigation of the open project."))?;
        if matches!(inv.state, State::Approved | State::Proposed) {
            inv.state = State::Closed;
            put(&conn, &inv).map_err(db_err)?;
        }
        inv
    };
    inv.note = by.into();
    note(state, &inv, "closed", format!("closed by {by}"));
    Ok(inv)
}

/// `close_investigation`.
pub fn close_tool(host: &Host<'_>, project_id: &str, arguments: &Value) -> Raw {
    let id = arguments.get("investigation_id").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let result = close(host.state, project_id, &id, &who(&host.source)).map(|i| format!("Investigation {} is closed after {} of {} commands. No device is contacted in it any more.", i.id, i.used, i.budget));
    Raw { result, device: String::new(), address: String::new(), command: String::new() }
}

/// Starts a live session from the window: the scope's devices must all be
/// on the diagram; the time is 1 to [`LIVE_MAX_MIN`] minutes.
pub fn start_live(state: &AppState, waits: &Waits, project_id: &str, devices: &[String], minutes: Option<i64>) -> Result<Live, String> {
    let minutes = minutes.unwrap_or(LIVE_DEFAULT_MIN);
    if !(1..=LIVE_MAX_MIN).contains(&minutes) {
        return Err(format!("A live session lasts 1 to {LIVE_MAX_MIN} minutes."));
    }
    if devices.is_empty() {
        return Err("A live session needs its devices: the ones investigations may start on without asking.".into());
    }
    let all = {
        let conn = state.db.lock().map_err(db_err)?;
        let package = crate::db::load_project(&conn, project_id).map_err(db_err)?.ok_or("The project open in Corelens could not be read.")?;
        project::devices(&package.document)
    };
    let mut scope: Vec<String> = Vec::new();
    for name in devices {
        let d = project::resolve(&all, name)?;
        if !scope.iter().any(|x| x == d.label()) {
            scope.push(d.label().to_string());
        }
    }
    let now = now_ms();
    let live = Live { project_id: project_id.into(), devices: scope, started_ms: now, until_ms: now + minutes * 60_000 };
    waits.set_live(Some(live.clone()));
    live_note(state, &live, "live_started", format!("live session on for {minutes} minutes: {}", live.devices.join(", ")));
    Ok(live)
}

/// Stops the live session; the investigations it started end with it.
pub fn stop_live(state: &AppState, waits: &Waits, why: &str) -> Option<Live> {
    let was = waits.set_live(None)?;
    live_note(state, &was, "live_stopped", why.into());
    Some(was)
}

/// The live session now; one that ran out is ended here, and said so.
pub fn live_now(state: &AppState, waits: &Waits) -> Option<Live> {
    let held = waits.live.lock().ok().and_then(|l| l.clone());
    match held {
        Some(l) if now_ms() >= l.until_ms => {
            stop_live(state, waits, "its time ran out");
            None
        }
        other => other,
    }
}

fn live_note(state: &AppState, live: &Live, what: &str, result: String) {
    if let Ok(conn) = state.db.lock() {
        let _ = audit::record(&conn, &audit::Entry { at_ms: now_ms(), project_id: Some(live.project_id.clone()), tool: what.into(), arguments: live.devices.join(", "), outcome: "ok".into(), result, ..Default::default() });
    }
}

/// The id of the investigation the shared test fixture's engineer approved.
#[cfg(test)]
pub const TEST_ID: &str = "i-approved";

/// An investigation the engineer approved over every device of a project,
/// as the shared test fixture has it.
#[cfg(test)]
pub fn seed_approved(conn: &Connection, project_id: &str) {
    let package = crate::db::load_project(conn, project_id).unwrap().unwrap();
    let devices = project::devices(&package.document).iter().map(|d| d.label().to_string()).collect();
    let now = now_ms();
    put(
        conn,
        &Investigation {
            id: TEST_ID.into(),
            project_id: project_id.into(),
            proposer: "An assistant over the AI bridge (test)".into(),
            source: "mcp".into(),
            symptom: "the fixture's question".into(),
            devices,
            budget: MAX_BUDGET,
            used: 0,
            state: State::Approved,
            created_ms: now,
            deadline_ms: now,
            decided_ms: Some(now),
            last_used_ms: now,
            note: String::new(),
            live: None,
        },
    )
    .unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inv(state: State, last_used_ms: i64) -> Investigation {
        Investigation {
            id: "i1".into(),
            project_id: "p1".into(),
            proposer: "x".into(),
            source: "mcp".into(),
            symptom: "s".into(),
            devices: vec!["SW1".into()],
            budget: 3,
            used: 0,
            state,
            created_ms: 1,
            deadline_ms: 2,
            decided_ms: None,
            last_used_ms,
            note: String::new(),
            live: None,
        }
    }

    #[test]
    fn an_investigation_reads_back_as_written() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        put(&c, &inv(State::Approved, 5)).unwrap();
        let back = get(&c, "i1").unwrap().unwrap();
        assert_eq!((back.state, back.left(), back.devices.clone()), (State::Approved, 3, vec!["SW1".to_string()]));
        assert_eq!(list(&c, "p1", 10).unwrap().len(), 1);
        assert!(list(&c, "p2", 10).unwrap().is_empty());
    }
}
