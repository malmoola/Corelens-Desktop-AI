//! Investigations: the only way an assistant over the bridge reaches a
//! device, and the record of a piece of work in the in-app chat.
//!
//! An assistant over the bridge proposes one: the complaint, the exact
//! devices and a command budget. Nothing is sent to a device until the
//! engineer approves it in the Corelens window, which shows who is asking
//! and those three things. Every show command and every diagnosis that
//! assistant then asks for names the investigation, is held to its
//! devices, and counts against its budget; neither can grow except by a
//! new proposal. An investigation ends when it is closed or has gone unused
//! for [`IDLE_MS`] with no call running in it; a proposal whose call goes
//! away before a decision is withdrawn. Proposals, decisions, expiries and
//! refusals are all in the audit log. The engineer's own work in the
//! window needs none of this.
//!
//! The in-app chat reads devices without an approval (a read-only command
//! or a diagnosis changes nothing; what changes a device waits for the
//! change approval). An investigation it proposes is opened at once, with
//! no dialog, and is noted as opened, not approved: it is what the chat's
//! commands and answers are counted under and what an incident report is
//! written from. A command of the chat's that names none, or names one
//! that is closed or spent, runs all the same.
//!
//! Every change of state — proposed, approved, denied, timed out,
//! withdrawn, expired, closed, commands or chat answers counted against
//! it, and a live session started, stopped or run out — is told to the
//! window on [`EVENT`] through [`Waits::report_to`], whoever caused it.

use corelens_diagnose::report::counted;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::oneshot;

use super::{audit, ledger, project, Host, Raw, Source};
use crate::commands::AppState;
use crate::vault_commands::db_err;

/// How long an approved investigation may go unused before it expires.
pub const IDLE_MS: i64 = 30 * 60 * 1000;
/// The largest budget one proposal may ask for.
pub const MAX_BUDGET: u32 = 2000;
/// The most devices one proposal may name.
pub const MAX_DEVICES: usize = 300;
/// How an investigation the in-app chat opened is noted: it was not put
/// to the engineer, because the chat's reads need no approval.
pub const OPENED_BY_CHAT: &str = "opened by the in-app assistant, whose reads need no approval";
/// The window hears of every change on this event, as a [`Changed`].
pub const EVENT: &str = "corelens://investigations-changed";
/// How often the clock looks for a stale investigation to expire.
pub const SWEEP_MS: i64 = 30_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Proposed,
    Approved,
    Denied,
    TimedOut,
    Closed,
    Expired,
    /// Its call went away before a decision (the chat's Stop).
    Withdrawn,
    /// Opened by the in-app chat as the record of its work. Nobody was
    /// asked, so it is never "approved": it is open to the chat that
    /// opened it and lets no assistant over the bridge contact a device.
    Opened,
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
    /// The same devices by the ids of their drawings, one list for each
    /// name above: what a call is admitted by, since two devices can share
    /// a name. Empty in a record kept from before ids were, which is then
    /// compared by name.
    #[serde(default)]
    pub device_ids: Vec<Vec<String>>,
    /// Where each was managed when it was approved, one for each name above.
    /// A device moved to another address since is not the one approved.
    #[serde(default)]
    pub places: Vec<String>,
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
    /// An assistant over the AI bridge has had a call admitted in it, so
    /// that assistant's own provider bills tokens spent on it.
    #[serde(default)]
    pub bridge: bool,
    /// The in-app chat opened it and nobody was asked. Kept after it is
    /// closed or expires, so a report never says the engineer approved it.
    #[serde(default)]
    pub unasked: bool,
}

/// A live session: for a set time and a set scope, the engineer lets
/// investigations inside that scope start without a dialog. Started only
/// from the window, held in memory only, so a restart ends it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Live {
    pub project_id: String,
    pub devices: Vec<String>,
    /// The same devices by the ids of their drawings, one list for each
    /// name above.
    #[serde(default)]
    pub device_ids: Vec<Vec<String>>,
    /// Where each was managed then, one for each name above.
    #[serde(default)]
    pub places: Vec<String>,
    pub started_ms: i64,
    pub until_ms: i64,
}

/// A device a call would touch: its name on the diagram, and the ids of
/// its drawings where they are known.
#[derive(Debug, Clone, PartialEq)]
pub struct Wanted {
    pub label: String,
    pub ids: Vec<String>,
    /// Where its entry is managed; empty where that is not known.
    pub place: String,
    /// Set where the device is not the one its entry of the project is
    /// managed as but another one the entry lists (the second switch of a
    /// pair drawn as one): then `label` names it with the entry it is
    /// listed under, and an approval of the entry alone does not cover it.
    pub listed: bool,
}

impl Wanted {
    pub fn of(d: &project::Device) -> Wanted {
        Wanted {
            label: d.label().to_string(),
            ids: d.drawing_ids(),
            place: d.target().unwrap_or_default(),
            listed: false,
        }
    }

    /// The device a session asked for as `asked` would reach: the entry's
    /// own, or another device discovery met at an address the entry lists,
    /// or the reason where which of several is not known. `found` is what
    /// discovery met; without it a name is the entry it leads to.
    pub(crate) fn reached(
        d: &project::Device,
        asked: &str,
        found: Option<&super::Discovered<'_>>,
    ) -> Result<Wanted, String> {
        let other = match found {
            Some(found) => found.listed(d, asked)?,
            None => None,
        };
        Ok(match other {
            Some(label) => Wanted {
                label,
                ids: d.drawing_ids(),
                place: d.target().unwrap_or_default(),
                listed: true,
            },
            None => Wanted::of(d),
        })
    }

    /// A device known by its name alone.
    pub fn named(label: &str) -> Wanted {
        Wanted {
            label: label.to_string(),
            ids: Vec::new(),
            place: String::new(),
            listed: false,
        }
    }
}

/// Whether a scope covers a device: by id where both sides have ids, so a
/// second device of the same name is not let in by the first's approval;
/// by name only for a scope kept from before ids were.
///
/// An entry that lists two devices is two devices to a scope: the one the
/// entry is managed as, under the entry's name, and the other under its
/// own name with the entry's. Each is covered only where the scope names
/// it, so an approval that showed one switch never admits a session to
/// the other.
fn covers(names: &[String], ids: &[Vec<String>], d: &Wanted) -> bool {
    if !ids.is_empty() && !d.ids.is_empty() {
        return names.iter().zip(ids).any(|(name, of)| {
            of.iter().any(|id| d.ids.contains(id))
                && if d.listed {
                    name.eq_ignore_ascii_case(&d.label)
                } else {
                    !project::is_listed_under(name)
                }
        });
    }
    names.iter().any(|x| x.eq_ignore_ascii_case(&d.label))
}

/// [`covers`], and the device still managed where it was when the scope was
/// approved: an entry a later run moved to another address is another place
/// to log in to. A scope kept from before places were says nothing of them.
fn covers_at(names: &[String], ids: &[Vec<String>], places: &[String], d: &Wanted) -> bool {
    if !covers(names, ids, d) {
        return false;
    }
    let then: Vec<&String> = ids
        .iter()
        .zip(places)
        .filter(|(of, place)| !place.is_empty() && of.iter().any(|id| d.ids.contains(id)))
        .map(|(_, place)| place)
        .collect();
    then.is_empty() || d.place.is_empty() || then.iter().any(|p| p.eq_ignore_ascii_case(&d.place))
}

/// A device as an approval shows it: its name, with its address where
/// another device of the project has the same name, and where an assistant
/// drew it, whose name for it says nothing of where it is.
fn shown(all: &[project::Device], d: &project::Device) -> String {
    let shared = all
        .iter()
        .any(|x| !x.same_as(d) && x.label().eq_ignore_ascii_case(d.label()));
    if shared || d.field("discoveredVia") == "Assistant" {
        format!(
            "{} ({})",
            d.label(),
            d.target().unwrap_or_else(|| d.id.clone())
        )
    } else {
        d.label().to_string()
    }
}

/// The devices a list of names means, each once: how each is shown, and
/// the ids of its drawings.
fn scope_of(all: &[project::Device], names: &[String]) -> Result<Vec<Wanted>, String> {
    scope_found(all, names, None)
}

/// [`scope_of`], knowing what discovery met at each address: a name that
/// leads to another device an entry lists is that device, shown under its
/// own name with the entry it is listed under.
fn scope_found(
    all: &[project::Device],
    names: &[String],
    found: Option<&super::Discovered<'_>>,
) -> Result<Vec<Wanted>, String> {
    let mut out: Vec<Wanted> = Vec::new();
    for name in names {
        let d = project::resolve(all, name)?;
        let mut w = Wanted::reached(d, name, found)?;
        if !w.listed {
            w.label = shown(all, d);
        }
        if !out.iter().any(|x| x.ids == w.ids && x.label == w.label) {
            out.push(w);
        }
    }
    Ok(out)
}

/// What happened, as [`EVENT`] says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum What {
    Proposed,
    Approved,
    Denied,
    TimedOut,
    Withdrawn,
    Expired,
    Closed,
    /// Opened by the in-app chat as its own record; nobody was asked.
    Opened,
    /// Commands sent in it, or chat answers attributed to it.
    Used,
    LiveStarted,
    /// Stopped by the engineer.
    LiveStopped,
    /// Its time ran out.
    LiveEnded,
}

/// One change, for the window: what happened, in which project, and the
/// investigation or live session it happened to.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Changed {
    pub what: What,
    pub project_id: String,
    pub investigation: Option<Investigation>,
    pub live: Option<Live>,
}

impl Changed {
    fn of(what: What, inv: &Investigation) -> Changed {
        Changed {
            what,
            project_id: inv.project_id.clone(),
            investigation: Some(inv.clone()),
            live: None,
        }
    }

    fn of_live(what: What, live: &Live) -> Changed {
        Changed {
            what,
            project_id: live.project_id.clone(),
            investigation: None,
            live: Some(live.clone()),
        }
    }
}

type Sink = Arc<dyn Fn(&Changed) + Send + Sync>;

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
        params![
            i.id,
            i.project_id,
            i.created_ms,
            serde_json::to_string(i).unwrap_or_default()
        ],
    )?;
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> rusqlite::Result<Option<Investigation>> {
    let body: Option<String> = conn
        .query_row(
            "SELECT body FROM investigations WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(body.and_then(|b| serde_json::from_str(&b).ok()))
}

pub fn list(
    conn: &Connection,
    project_id: &str,
    limit: i64,
) -> rusqlite::Result<Vec<Investigation>> {
    let mut stmt = conn.prepare(
        "SELECT body FROM investigations WHERE project_id = ?1 ORDER BY created_ms DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![project_id, limit], |r| r.get::<_, String>(0))?;
    Ok(rows
        .filter_map(Result::ok)
        .filter_map(|b| serde_json::from_str(&b).ok())
        .collect())
}

pub fn purge_orphans(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM investigations WHERE project_id NOT IN (SELECT id FROM projects)",
        [],
    )
}

/// A deleted project's investigations.
pub fn clear(conn: &Connection, project_id: &str) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM investigations WHERE project_id = ?1",
        params![project_id],
    )
}

/// The proposals waiting for the engineer, and the live session if one is on.
#[derive(Default)]
pub struct Waits {
    waiting: Mutex<HashMap<String, oneshot::Sender<(bool, String)>>>,
    live: Mutex<Option<Live>>,
    /// Where every change is told: the window's event, once it is open.
    sink: Mutex<Option<Sink>>,
    /// The calls running now in each investigation, by its id.
    running: Mutex<HashMap<String, u32>>,
    /// The clock's bell, rung when an investigation or a live session
    /// opens: with neither open the clock sleeps on it.
    clock: super::bell::Bell,
}

impl Waits {
    /// Tells `sink` of every change from now on.
    pub fn report_to(&self, sink: impl Fn(&Changed) + Send + Sync + 'static) {
        if let Ok(mut s) = self.sink.lock() {
            *s = Some(Arc::new(sink));
        }
    }

    /// Tells the sink of a change, outside its lock; one that opens an
    /// investigation or a live session wakes the clock.
    pub fn changed(&self, c: Changed) {
        if matches!(c.what, What::Approved | What::Opened | What::LiveStarted) {
            self.clock.ring();
        }
        let sink = self.sink.lock().ok().and_then(|s| s.clone());
        if let Some(sink) = sink {
            sink(&c);
        }
    }

    /// The live session now, if one is on and has not run out.
    pub fn live(&self) -> Option<Live> {
        self.live
            .lock()
            .ok()
            .and_then(|l| l.clone())
            .filter(|l| now_ms() < l.until_ms)
    }

    /// Whether a live session is held, run out or not: the clock ends one
    /// that has run out.
    fn live_held(&self) -> bool {
        self.live.lock().map(|l| l.is_some()).unwrap_or(false)
    }

    /// Ends the clock at its next wait.
    pub fn stop_clock(&self) {
        self.clock.stop();
    }

    fn set_live(&self, live: Option<Live>) -> Option<Live> {
        self.live
            .lock()
            .ok()
            .and_then(|mut l| std::mem::replace(&mut *l, live))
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
        if !self
            .waiting
            .lock()
            .map(|w| w.contains_key(id))
            .unwrap_or(false)
        {
            return Err("That investigation is no longer waiting for a decision.".into());
        }
        let tx = self
            .waiting
            .lock()
            .map_err(|_| "busy")?
            .remove(id)
            .ok_or("That investigation is no longer waiting for a decision.")?;
        tx.send((approve, note.to_string()))
            .map_err(|_| "That investigation is no longer waiting for a decision.".to_string())
    }

    /// The proposals waiting now.
    #[cfg(test)]
    pub fn waiting_ids(&self) -> Vec<String> {
        self.waiting
            .lock()
            .map(|w| w.keys().cloned().collect())
            .unwrap_or_default()
    }

    pub fn is_waiting(&self, id: &str) -> bool {
        self.waiting
            .lock()
            .map(|w| w.contains_key(id))
            .unwrap_or(false)
    }

    fn forget(&self, id: &str) {
        if let Ok(mut w) = self.waiting.lock() {
            w.remove(id);
        }
    }

    /// Whether a call admitted in `id` is running now.
    pub fn is_running(&self, id: &str) -> bool {
        self.running
            .lock()
            .map(|r| r.contains_key(id))
            .unwrap_or(false)
    }

    fn call_started(&self, id: &str) {
        if let Ok(mut r) = self.running.lock() {
            *r.entry(id.to_string()).or_default() += 1;
        }
    }

    fn call_ended(&self, id: &str) {
        if let Ok(mut r) = self.running.lock() {
            if let Some(n) = r.get_mut(id) {
                *n -= 1;
                if *n == 0 {
                    r.remove(id);
                }
            }
        }
    }
}

/// A call admitted in an investigation, for as long as it runs: the clock
/// does not expire an investigation under a running call, however long the
/// call takes, and the call's end counts as use whether or not it sent
/// anything. Dropped with the call, a stopped one included.
pub struct Running<'a> {
    state: &'a AppState,
    waits: &'a Waits,
    id: String,
}

impl<'a> Running<'a> {
    fn start(state: &'a AppState, waits: &'a Waits, id: &str) -> Running<'a> {
        waits.call_started(id);
        Running {
            state,
            waits,
            id: id.to_string(),
        }
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        // Used now, written before the call stops counting as running, so
        // the clock never finds it idle in between.
        if let Ok(conn) = self.state.db.lock() {
            if let Ok(Some(mut inv)) = get(&conn, &self.id) {
                inv.last_used_ms = now_ms();
                let _ = put(&conn, &inv);
            }
        }
        self.waits.call_ended(&self.id);
    }
}

/// Whether an approved investigation has gone unused for longer than
/// [`IDLE_MS`] by `now`; one with a call running in it never has.
fn idle(inv: &Investigation, waits: Option<&Waits>, now: i64) -> bool {
    now - inv.last_used_ms > IDLE_MS && !waits.is_some_and(|w| w.is_running(&inv.id))
}

fn now_ms() -> i64 {
    super::now_ms()
}

/// A row in the audit log for something the engineer or the clock did to
/// an investigation (the assistant's own calls are logged as tool calls),
/// and a record in the ledger naming `actor`: [`ledger::ENGINEER`] with the
/// account this computer is signed in to, [`ledger::CORELENS`] for the
/// clock, or the assistant.
fn note(state: &AppState, i: &Investigation, what: &str, result: String, actor: &str) {
    let body = by(
        serde_json::json!({ "investigation": i.id, "result": result }),
        actor,
    );
    if let Ok(conn) = state.db.lock() {
        let _ = audit::record(
            &conn,
            &audit::Entry {
                at_ms: now_ms(),
                project_id: Some(i.project_id.clone()),
                tool: format!("investigation_{what}"),
                arguments: i.id.clone(),
                outcome: "ok".into(),
                result,
                investigation_id: Some(i.id.clone()),
                ..Default::default()
            },
        );
    }
    ledger::note_logged(
        state,
        &super::vault_secrets(state),
        Some(&i.project_id),
        &format!("investigation.{what}"),
        actor,
        body,
    );
}

/// A ledger body with the account this computer is signed in to where the
/// engineer acted.
fn by(mut body: Value, actor: &str) -> Value {
    if actor == ledger::ENGINEER {
        body["osAccount"] = serde_json::json!(ledger::os_account());
    }
    body
}

fn who(source: &Source) -> String {
    match source {
        Source::Mcp { client } => format!(
            "An assistant over the AI bridge ({})",
            client.as_deref().unwrap_or("client not named")
        ),
        Source::Chat { provider, model } => format!("The chat in Corelens ({provider}, {model})"),
        Source::Operator => "The engineer".into(),
        Source::Diagnose { run } => format!("Diagnosis {run}"),
        Source::Plan { id } => format!("Plan {id}"),
    }
}

/// Whether `actor`, as the ledger names whoever proposed a change, is
/// whoever proposed investigation `i`: the same assistant over the AI
/// bridge, or the same chat model. The two name their proposer each their
/// own way ([`who`] and [`Source::describe`]).
pub fn proposed_by(i: &Investigation, actor: &str) -> bool {
    let named = match i.source.as_str() {
        "mcp" => i
            .proposer
            .strip_prefix("An assistant over the AI bridge (")
            .and_then(|s| s.strip_suffix(')'))
            .map(|c| {
                if c == "client not named" {
                    "an MCP client".to_string()
                } else {
                    format!("{c} (MCP)")
                }
            }),
        "chat" => i
            .proposer
            .strip_prefix("The chat in Corelens (")
            .and_then(|s| s.strip_suffix(')'))
            .map(|pm| format!("Corelens chat ({pm})")),
        _ => None,
    };
    named.as_deref() == Some(actor)
}

/// Withdraws a proposal whose call went away before a decision (the chat's
/// Stop, or the chat leaving the project): nobody waits for it any more, it
/// is recorded as withdrawn, and the window is told, so its dialog goes.
struct Withdraw<'a> {
    state: &'a AppState,
    waits: &'a Waits,
    id: String,
    armed: bool,
}

impl Drop for Withdraw<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        self.waits.forget(&self.id);
        let withdrawn = self.state.db.lock().ok().and_then(|conn| {
            let mut inv = get(&conn, &self.id)
                .ok()
                .flatten()
                .filter(|i| i.state == State::Proposed)?;
            inv.state = State::Withdrawn;
            inv.decided_ms = Some(now_ms());
            put(&conn, &inv).ok().map(|_| inv)
        });
        if let Some(inv) = withdrawn {
            note(
                self.state,
                &inv,
                "withdrawn",
                "its request was stopped before a decision".into(),
                ledger::CORELENS,
            );
            self.waits.changed(Changed::of(What::Withdrawn, &inv));
        }
    }
}

/// `propose_investigation`: records the proposal, shows it in the window
/// and waits for the engineer. The in-app chat's is not put to anybody: it
/// is opened at once as the record of the chat's reads, which need no
/// approval, and is never said to be approved. Nothing reaches a device here. `recorded` is
/// told the investigation's id as soon as it is recorded, before the
/// engineer decides, so the chat can count its answers against it even if
/// the turn is stopped while it waits; the id is returned as well, whatever
/// was decided.
pub async fn propose(
    host: &Host<'_>,
    project_id: &str,
    arguments: &Value,
    recorded: &(dyn Fn(&str) + Sync),
) -> (Raw, Option<String>) {
    let mut raw = Raw {
        result: Err(String::new()),
        device: String::new(),
        address: String::new(),
        command: String::new(),
    };
    let (inv, wanted) = match proposal(host, project_id, arguments) {
        Ok(i) => i,
        Err(e) => {
            raw.result = Err(e);
            return (raw, None);
        }
    };
    let Some(hub) = host.changes else {
        raw.result = Err(
            "Investigations are approved in the Corelens window, and none is open to ask.".into(),
        );
        return (raw, None);
    };
    // The chat asking again for what it already has is not asked again.
    if let Some((id, text)) = already_approved(host, project_id, &inv, &wanted) {
        recorded(&id);
        raw.result = Ok(text);
        return (raw, Some(id));
    }
    // The in-app chat reads devices without an approval, so there is
    // nothing here for the engineer to decide: its investigation is the
    // record of the work, opened at once with no dialog, and the ledger
    // says it was opened, not that anyone approved it.
    if matches!(host.source, Source::Chat { .. }) {
        let mut inv = inv;
        inv.state = State::Opened;
        // Nobody decided anything, so no decision is dated.
        inv.unasked = true;
        inv.last_used_ms = now_ms();
        inv.note = OPENED_BY_CHAT.into();
        if let Ok(conn) = host.state.db.lock() {
            if let Err(e) = put(&conn, &inv) {
                raw.result = Err(db_err(e));
                return (raw, None);
            }
        }
        note(
            host.state,
            &inv,
            "opened",
            format!(
                "{OPENED_BY_CHAT}: {}, {} counted",
                counted(inv.devices.len(), "device", "devices"),
                counted(inv.budget as usize, "command", "commands")
            ),
            ledger::CORELENS,
        );
        hub.investigations.changed(Changed::of(What::Opened, &inv));
        recorded(&inv.id);
        raw.result = Ok(format!(
            "Opened: investigation {} ({}: {}; up to {} counted). Nobody was asked: in the chat an investigation is the record of the work, not a permission. Pass investigation_id \"{}\" to run_show_command and run_diagnostic so they are counted under it and an incident report can be written from it. It ends when closed or after {} minutes unused.",
            inv.id,
            counted(inv.devices.len(), "device", "devices"),
            inv.devices.join(", "),
            counted(inv.budget as usize, "command", "commands"),
            inv.id,
            IDLE_MS / 60_000
        ));
        return (raw, Some(inv.id));
    }
    // Inside the engineer's live session: started at once, no dialog.
    if let Some(live) = hub.investigations.live().filter(|l| {
        l.project_id == project_id
            && wanted
                .iter()
                .all(|d| covers_at(&l.devices, &l.device_ids, &l.places, d))
    }) {
        let mut inv = inv;
        inv.state = State::Approved;
        inv.decided_ms = Some(now_ms());
        inv.last_used_ms = now_ms();
        inv.live = Some(live.started_ms);
        inv.note = "started inside the live session".into();
        if let Ok(conn) = host.state.db.lock() {
            if let Err(e) = put(&conn, &inv) {
                raw.result = Err(db_err(e));
                return (raw, None);
            }
        }
        note(
            host.state,
            &inv,
            "approved_live",
            format!(
                "started inside the live session (until {}): {}, {}",
                live.until_ms,
                counted(inv.devices.len(), "device", "devices"),
                counted(inv.budget as usize, "command", "commands")
            ),
            ledger::CORELENS,
        );
        hub.investigations
            .changed(Changed::of(What::Approved, &inv));
        recorded(&inv.id);
        raw.result = Ok(format!(
            "Approved inside the engineer's live session: investigation {} ({}: {}; a budget of {}). Pass investigation_id \"{}\" to run_show_command and run_diagnostic. It ends when the live session ends ({} minutes from now at most), when closed, or after {} minutes unused.",
            inv.id,
            counted(inv.devices.len(), "device", "devices"),
            inv.devices.join(", "),
            counted(inv.budget as usize, "command", "commands"),
            inv.id,
            ((live.until_ms - now_ms()) / 60_000).max(0),
            IDLE_MS / 60_000
        ));
        return (raw, Some(inv.id));
    }
    let rx = hub.investigations.wait(&inv.id);
    {
        let conn = match host.state.db.lock() {
            Ok(c) => c,
            Err(_) => {
                hub.investigations.forget(&inv.id);
                raw.result = Err("busy".into());
                return (raw, None);
            }
        };
        if let Err(e) = put(&conn, &inv) {
            hub.investigations.forget(&inv.id);
            raw.result = Err(db_err(e));
            return (raw, None);
        }
    }
    let mut withdraw = Withdraw {
        state: host.state,
        waits: &hub.investigations,
        id: inv.id.clone(),
        armed: true,
    };
    hub.investigations
        .changed(Changed::of(What::Proposed, &inv));
    recorded(&inv.id);
    let wait = Duration::from_millis((inv.deadline_ms - now_ms()).max(0) as u64);
    let decided = tokio::time::timeout(wait, rx).await;
    withdraw.armed = false;
    hub.investigations.forget(&inv.id);
    let mut inv = inv;
    inv.decided_ms = Some(now_ms());
    let (text, what) = match decided {
        Ok(Ok((true, n))) => {
            inv.state = State::Approved;
            inv.last_used_ms = now_ms();
            inv.note = n;
            note(
                host.state,
                &inv,
                "approved",
                format!(
                    "approved: {}, {}",
                    counted(inv.devices.len(), "device", "devices"),
                    counted(inv.budget as usize, "command", "commands")
                ),
                ledger::ENGINEER,
            );
            (
                Ok(format!(
                    "Approved: investigation {} ({}: {}; a budget of {}). Pass investigation_id \"{}\" to run_show_command and run_diagnostic. Neither the devices nor the budget can grow: ask again with propose_investigation for more. It expires when closed or after {} minutes unused.",
                    inv.id,
                    counted(inv.devices.len(), "device", "devices"),
                    inv.devices.join(", "),
                    counted(inv.budget as usize, "command", "commands"),
                    inv.id,
                    IDLE_MS / 60_000
                )),
                What::Approved,
            )
        }
        Ok(Ok((false, n))) => {
            inv.state = State::Denied;
            inv.note = n.clone();
            note(
                host.state,
                &inv,
                "denied",
                format!(
                    "denied{}",
                    if n.is_empty() {
                        String::new()
                    } else {
                        format!(": {n}")
                    }
                ),
                ledger::ENGINEER,
            );
            (
                Err(format!(
                    "The engineer did not approve investigation {}{}. No device was contacted.",
                    inv.id,
                    if n.is_empty() {
                        String::new()
                    } else {
                        format!(" ({n})")
                    }
                )),
                What::Denied,
            )
        }
        _ => {
            inv.state = State::TimedOut;
            note(
                host.state,
                &inv,
                "timed_out",
                "not decided in time".into(),
                ledger::CORELENS,
            );
            (Err(format!("Investigation {} was not decided in time, so it lapsed. No device was contacted.", inv.id)), What::TimedOut)
        }
    };
    if let Ok(conn) = host.state.db.lock() {
        let _ = put(&conn, &inv);
    }
    hub.investigations.changed(Changed::of(what, &inv));
    raw.result = text;
    (raw, Some(inv.id))
}

/// An investigation the in-app chat, on the same provider and model,
/// already has approved in the project, open and not idle, that names
/// every device a new proposal of its asks for and has at least its budget
/// left: its id, and what the chat is told instead of a second dialog.
/// Nothing grows: a proposal for a device it does not name, or for more
/// commands than it has left, is asked as any other.
fn already_approved(
    host: &Host<'_>,
    project_id: &str,
    asked: &Investigation,
    wanted: &[Wanted],
) -> Option<(String, String)> {
    if !matches!(host.source, Source::Chat { .. }) {
        return None;
    }
    let waits = host.changes.map(|h| &h.investigations);
    let live = waits.and_then(Waits::live);
    let now = now_ms();
    let conn = host.state.db.lock().ok()?;
    let found = list(&conn, project_id, 200).ok()?.into_iter().find(|i| {
        matches!(i.state, State::Approved | State::Opened)
            && i.source == asked.source
            && i.proposer == asked.proposer
            && i.left() >= asked.budget
            && !idle(i, waits, now)
            && i.live
                .is_none_or(|started| live.as_ref().is_some_and(|l| l.started_ms == started))
            && wanted
                .iter()
                .all(|d| covers_at(&i.devices, &i.device_ids, &i.places, d))
    })?;
    let text = format!(
        "Already open: investigation {} covers {} with {} left to count, so another was not opened. Pass investigation_id \"{}\" to run_show_command and run_diagnostic.",
        found.id,
        found.devices.join(", "),
        counted(found.left() as usize, "command", "commands"),
        found.id
    );
    Some((found.id, text))
}

/// The proposal a call describes, checked: a complaint, devices that are
/// all on the project's diagram, a budget within bounds.
fn proposal(
    host: &Host<'_>,
    project_id: &str,
    arguments: &Value,
) -> Result<(Investigation, Vec<Wanted>), String> {
    let symptom = arguments
        .get("symptom")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("propose_investigation needs symptom: what is wrong, in the engineer's words.")?;
    let asked: Vec<String> = arguments
        .get("devices")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    if asked.is_empty() || asked.len() > MAX_DEVICES {
        return Err(format!("propose_investigation needs devices: 1 to {MAX_DEVICES} devices by name, exactly those to be contacted."));
    }
    let budget = arguments
        .get("budget")
        .and_then(Value::as_u64)
        .filter(|b| (1..=MAX_BUDGET as u64).contains(b))
        .ok_or(format!(
            "propose_investigation needs budget: the most commands to send, 1 to {MAX_BUDGET}."
        ))? as u32;
    // By every name the read tools take, the ones discovery found too.
    let wanted = {
        let conn = host.state.db.lock().map_err(db_err)?;
        let package = crate::db::load_project(&conn, project_id)
            .map_err(db_err)?
            .ok_or("The project open in Corelens could not be read.")?;
        let all = super::devices_named(&conn, project_id, &package.document);
        let found = super::Discovered::of(&conn, project_id, &all, host.ssh_port);
        scope_found(&all, &asked, Some(&found))?
    };
    // Through the gate whole, then cut: a secret across the cut would
    // otherwise be cut in two and its first part kept and shown.
    let symptom = super::redact::gate(symptom, &super::vault_secrets(host.state)).map_err(|_| "propose_investigation: the symptom looked as if it held a password or a key; describe it without one.".to_string())?;
    let symptom = super::redact::cut(&symptom, 500);
    let minutes = super::changes::timeout_minutes(host.state);
    let now = now_ms();
    let inv = Investigation {
        id: format!("i{}", &uuid::Uuid::new_v4().simple().to_string()[..7]),
        project_id: project_id.into(),
        proposer: who(&host.source),
        source: host.source.kind().into(),
        symptom,
        devices: wanted.iter().map(|w| w.label.clone()).collect(),
        device_ids: wanted.iter().map(|w| w.ids.clone()).collect(),
        places: wanted.iter().map(|w| w.place.clone()).collect(),
        budget,
        used: 0,
        state: State::Proposed,
        created_ms: now,
        deadline_ms: now + minutes * 60_000,
        decided_ms: None,
        last_used_ms: now,
        note: String::new(),
        live: None,
        bridge: false,
        unasked: false,
    };
    Ok((inv, wanted))
}

/// What a device-touching call may do inside its investigation: the devices
/// it may touch and how many commands are left. Held for as long as the
/// call runs.
pub struct Ticket<'a> {
    pub id: String,
    pub devices: Vec<String>,
    /// One id for each of those devices, where the investigation keeps
    /// them: what names a device when two share a name.
    pub ids: Vec<String>,
    pub left: u32,
    _running: Option<Running<'a>>,
}

/// Whether a call from an assistant may contact these devices: an approved,
/// open, recently used investigation of this project, naming every one of
/// them, with budget left. An idle one expires here. An admitted call is
/// use of it, and one over the bridge marks it as billed by that
/// assistant's own provider.
pub fn admit<'h>(
    host: &Host<'h>,
    project_id: &str,
    arguments: &Value,
    devices: &[String],
) -> Result<Ticket<'h>, String> {
    let wanted: Vec<Wanted> = devices.iter().map(|d| Wanted::named(d)).collect();
    admit_devices(host, project_id, arguments, &wanted)
}

/// [`admit`], for devices known by the ids of their drawings: a device is
/// inside an investigation when the investigation names that device, not
/// when it names another of the same name.
pub fn admit_devices<'h>(
    host: &Host<'h>,
    project_id: &str,
    arguments: &Value,
    devices: &[Wanted],
) -> Result<Ticket<'h>, String> {
    let id = arguments.get("investigation_id").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).ok_or(
        "No device is contacted outside an investigation the engineer approved. Call propose_investigation with the complaint, the exact devices and a command budget, then pass the investigation_id it returns.",
    )?;
    let conn = host.state.db.lock().map_err(db_err)?;
    let mut inv = get(&conn, id)
        .map_err(db_err)?
        .filter(|i| i.project_id == project_id)
        .ok_or(format!("{id} is not an investigation of the open project."))?;
    let waits = host.changes.map(|h| &h.investigations);
    let live_over = |started: i64| {
        waits
            .and_then(Waits::live)
            .filter(|l| l.started_ms == started)
            .is_none()
    };
    // What the chat opened for itself was never put to the engineer, so
    // it lets nobody else in: over the bridge a device is contacted only
    // inside an investigation the engineer approved.
    match inv.state {
        State::Approved => {}
        State::Opened if matches!(host.source, Source::Chat { .. }) => {}
        State::Opened => return Err(format!("Investigation {id} was opened by the in-app assistant for its own record and was not approved by the engineer, so nothing is contacted in it over the bridge. Call propose_investigation for one the engineer approves.")),
        State::Proposed => return Err(format!("Investigation {id} is still waiting for the engineer's approval.")),
        State::Expired if inv.live.is_some_and(live_over) => return Err(format!("Investigation {id} was started inside a live session that has ended; propose a new one.")),
        other => return Err(format!("Investigation {id} is {} and contacts no device; propose a new one.", describe(other))),
    }
    if inv.live.is_some_and(live_over) {
        inv.state = State::Expired;
        let _ = put(&conn, &inv);
        drop(conn);
        note(
            host.state,
            &inv,
            "expired",
            "its live session ended".into(),
            ledger::CORELENS,
        );
        tell(waits, What::Expired, &inv);
        return Err(format!("Investigation {id} was started inside a live session that has ended; propose a new one."));
    }
    if idle(&inv, waits, now_ms()) {
        inv.state = State::Expired;
        let _ = put(&conn, &inv);
        drop(conn);
        note(
            host.state,
            &inv,
            "expired",
            format!("unused for more than {} minutes", IDLE_MS / 60_000),
            ledger::CORELENS,
        );
        tell(waits, What::Expired, &inv);
        return Err(format!("Investigation {id} went unused for more than {} minutes and has expired; propose a new one.", IDLE_MS / 60_000));
    }
    let outside: Vec<&String> = devices
        .iter()
        .filter(|d| !covers_at(&inv.devices, &inv.device_ids, &inv.places, d))
        .map(|d| &d.label)
        .collect();
    if !outside.is_empty() {
        return Err(format!(
            "Investigation {id} covers {}; {} is not in it, or is managed at another address than when it was approved. Its devices cannot grow: propose a new investigation that names them.",
            inv.devices.join(", "),
            outside.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
        ));
    }
    if inv.left() == 0 {
        return Err(format!("Investigation {id} has used its whole budget of {}. Its budget cannot grow: propose a new investigation.", counted(inv.budget as usize, "command", "commands")));
    }
    inv.last_used_ms = now_ms();
    if matches!(host.source, Source::Mcp { .. }) {
        inv.bridge = true;
    }
    put(&conn, &inv).map_err(db_err)?;
    drop(conn);
    let left = inv.left();
    let running = waits.map(|w| Running::start(host.state, w, &inv.id));
    Ok(Ticket {
        id: inv.id,
        ids: inv
            .device_ids
            .iter()
            .filter_map(|d| d.first().cloned())
            .collect(),
        devices: inv.devices,
        left,
        _running: running,
    })
}

/// What the in-app chat is told when a call of its names investigation
/// `id` but was not counted under it (`refusal` is why it was not
/// admitted): the call ran all the same, and, where the investigation has
/// ended, that it has and why, in words the chat can pass on.
pub fn not_counted_under(state: &AppState, project_id: &str, id: &str, refusal: &str) -> String {
    let inv = state
        .db
        .lock()
        .ok()
        .and_then(|c| get(&c, id).ok().flatten())
        .filter(|i| i.project_id == project_id);
    let ended = match inv.as_ref().map(|i| (i.state, i.live.is_some())) {
        // Started inside a live session: it ended with that session or
        // from going unused, and the record does not say which.
        Some((State::Expired, true)) => Some(format!("Investigation {id} has ended.")),
        Some((State::Expired, false)) => Some(format!(
            "Investigation {id} has ended: it went unused for more than {} minutes.",
            IDLE_MS / 60_000
        )),
        Some((State::Closed, _)) => Some(format!("Investigation {id} has ended: it was closed.")),
        _ => None,
    };
    match ended {
        Some(why) => format!("{why} This call ran all the same but was not counted under it, so a report written from that investigation does not include it. Tell the engineer in plain words that the investigation has ended, and call propose_investigation for a new one if the work should go on being recorded."),
        None => format!("This call ran all the same but was not counted under investigation {id}: {refusal}"),
    }
}

/// Counts what a call sent against its investigation.
pub fn spend(host: &Host<'_>, id: &str, commands: u32) {
    let spent = host.state.db.lock().ok().and_then(|conn| {
        let mut inv = get(&conn, id).ok().flatten()?;
        inv.used = inv.used.saturating_add(commands).min(inv.budget);
        inv.last_used_ms = now_ms();
        put(&conn, &inv).ok().map(|_| inv)
    });
    if let Some(inv) = spent {
        tell(host.changes.map(|h| &h.investigations), What::Used, &inv);
    }
}

/// Tells the window of a change to an investigation, where there is one.
fn tell(waits: Option<&Waits>, what: What, inv: &Investigation) {
    if let Some(w) = waits {
        w.changed(Changed::of(what, inv));
    }
}

/// Tells the window that an investigation's figures moved (the chat's
/// answers counted against it), with the investigation as it is now.
pub fn tell_used(state: &AppState, waits: &Waits, id: &str) {
    let inv = state
        .db
        .lock()
        .ok()
        .and_then(|c| get(&c, id).ok().flatten());
    if let Some(inv) = inv {
        waits.changed(Changed::of(What::Used, &inv));
    }
}

fn describe(s: State) -> &'static str {
    match s {
        State::Proposed => "waiting for approval",
        State::Approved | State::Opened => "open",
        State::Denied => "denied",
        State::TimedOut => "lapsed before a decision",
        State::Closed => "closed",
        State::Expired => "expired",
        State::Withdrawn => "withdrawn before a decision",
    }
}

/// Closes an investigation: from the assistant (`close_investigation`) or
/// the engineer. Nothing more is contacted in it.
pub fn close(
    state: &AppState,
    waits: Option<&Waits>,
    project_id: &str,
    id: &str,
    by: &str,
) -> Result<Investigation, String> {
    let (mut inv, closed) = {
        let conn = state.db.lock().map_err(db_err)?;
        let mut inv = get(&conn, id)
            .map_err(db_err)?
            .filter(|i| i.project_id == project_id)
            .ok_or(format!("{id} is not an investigation of the open project."))?;
        let open = matches!(inv.state, State::Approved | State::Opened | State::Proposed);
        if open {
            inv.state = State::Closed;
            put(&conn, &inv).map_err(db_err)?;
        }
        (inv, open)
    };
    if closed {
        tell(waits, What::Closed, &inv);
    }
    inv.note = by.into();
    note(state, &inv, "closed", format!("closed by {by}"), by);
    Ok(inv)
}

/// `close_investigation`: closes it and says what it used — commands of
/// the budget, and the chat's tokens and cost where there are any.
pub fn close_tool(host: &Host<'_>, project_id: &str, arguments: &Value) -> Raw {
    let id = arguments
        .get("investigation_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let result = close(
        host.state,
        host.changes.map(|h| &h.investigations),
        project_id,
        &id,
        &who(&host.source),
    )
    .map(|i| {
        let used = host
            .state
            .db
            .lock()
            .ok()
            .and_then(|c| super::investigation_cost::summary(&c, &i).ok())
            .map(|s| super::investigation_cost::describe(&s))
            .unwrap_or_else(|| {
                format!(
                    "It used {} of its budget of {}.",
                    i.used,
                    counted(i.budget as usize, "command", "commands")
                )
            });
        format!(
            "Investigation {} is closed: no device is contacted in it any more. {used}",
            i.id
        )
    });
    Raw {
        result,
        device: String::new(),
        address: String::new(),
        command: String::new(),
    }
}

/// Starts a live session from the window: the scope's devices must all be
/// on the diagram; the time is 1 to [`LIVE_MAX_MIN`] minutes.
pub fn start_live(
    state: &AppState,
    waits: &Waits,
    project_id: &str,
    devices: &[String],
    minutes: Option<i64>,
) -> Result<Live, String> {
    let minutes = minutes.unwrap_or(LIVE_DEFAULT_MIN);
    if !(1..=LIVE_MAX_MIN).contains(&minutes) {
        return Err(format!("A live session lasts 1 to {LIVE_MAX_MIN} minutes."));
    }
    if devices.is_empty() {
        return Err("A live session needs its devices: the ones investigations may start on without asking.".into());
    }
    let all = {
        let conn = state.db.lock().map_err(db_err)?;
        let package = crate::db::load_project(&conn, project_id)
            .map_err(db_err)?
            .ok_or("The project open in Corelens could not be read.")?;
        super::devices_named(&conn, project_id, &package.document)
    };
    let scope = scope_of(&all, devices)?;
    let now = now_ms();
    let live = Live {
        project_id: project_id.into(),
        devices: scope.iter().map(|w| w.label.clone()).collect(),
        device_ids: scope.iter().map(|w| w.ids.clone()).collect(),
        places: scope.iter().map(|w| w.place.clone()).collect(),
        started_ms: now,
        until_ms: now + minutes * 60_000,
    };
    if let Some(was) = waits.set_live(Some(live.clone())) {
        // A session started over another ends the other's investigations.
        expire_started_in(state, waits, &was);
    }
    live_note(
        state,
        &live,
        "live_started",
        format!(
            "live session on for {minutes} minutes: {}",
            live.devices.join(", ")
        ),
        ledger::ENGINEER,
    );
    waits.changed(Changed::of_live(What::LiveStarted, &live));
    Ok(live)
}

/// Stops the live session; the investigations it started end with it.
pub fn stop_live(state: &AppState, waits: &Waits, why: &str) -> Option<Live> {
    end_live(state, waits, why, What::LiveStopped)
}

fn end_live(state: &AppState, waits: &Waits, why: &str, what: What) -> Option<Live> {
    let was = waits.set_live(None)?;
    // Stopped from the window by the engineer, or ended by the clock.
    let actor = if what == What::LiveStopped {
        ledger::ENGINEER
    } else {
        ledger::CORELENS
    };
    live_note(state, &was, "live_stopped", why.into(), actor);
    expire_started_in(state, waits, &was);
    waits.changed(Changed::of_live(what, &was));
    Some(was)
}

/// The investigations a live session started that are still open, expired
/// now that it has ended, each said so.
fn expire_started_in(state: &AppState, waits: &Waits, live: &Live) {
    let ended: Vec<Investigation> = {
        let Ok(conn) = state.db.lock() else { return };
        let open = list(&conn, &live.project_id, 500).unwrap_or_default();
        open.into_iter()
            .filter(|i| matches!(i.state, State::Approved) && i.live == Some(live.started_ms))
            .filter_map(|mut i| {
                i.state = State::Expired;
                put(&conn, &i).ok().map(|_| i)
            })
            .collect()
    };
    for i in &ended {
        note(
            state,
            i,
            "expired",
            "its live session ended".into(),
            ledger::CORELENS,
        );
        waits.changed(Changed::of(What::Expired, i));
    }
}

/// The live session now; one that ran out is ended here, and said so.
pub fn live_now(state: &AppState, waits: &Waits) -> Option<Live> {
    let held = waits.live.lock().ok().and_then(|l| l.clone());
    match held {
        Some(l) if now_ms() >= l.until_ms => {
            end_live(state, waits, "its time ran out", What::LiveEnded);
            None
        }
        other => other,
    }
}

/// Expires every open investigation, in any project that still exists,
/// that went unused for more than [`IDLE_MS`] with no call running in it,
/// or was started inside a live session that is no longer on (one from
/// before a restart, which ends every live session), each said so. Returns
/// how many.
#[cfg(test)]
pub fn expire_stale(state: &AppState, waits: &Waits, now: i64) -> usize {
    sweep(state, waits, now).map_or(0, |(expired, _)| expired)
}

/// [`expire_stale`], and how many it looked at are still open: none means
/// the clock has nothing to sweep for until one opens. None when the
/// database could not be read, so nothing is known.
fn sweep(state: &AppState, waits: &Waits, now: i64) -> Option<(usize, usize)> {
    let current = waits.live().map(|l| l.started_ms);
    let mut still_open = 0;
    let stale: Vec<(Investigation, String)> = {
        let conn = state.db.lock().ok()?;
        // Both open kinds: one the engineer approved and one the in-app
        // chat opened for its own record end after the same idle time.
        let mut stmt = conn.prepare("SELECT body FROM investigations WHERE project_id IN (SELECT id FROM projects) AND (body LIKE '%\"state\":\"approved\"%' OR body LIKE '%\"state\":\"opened\"%')").ok()?;
        let open: Vec<Investigation> = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map(|rows| {
                rows.filter_map(Result::ok)
                    .filter_map(|b| serde_json::from_str(&b).ok())
                    .collect()
            })
            .unwrap_or_default();
        open.into_iter()
            .filter(|i| matches!(i.state, State::Approved | State::Opened))
            .filter_map(|mut i| {
                let why = if i.live.is_some() && i.live != current {
                    "its live session ended".to_string()
                } else if idle(&i, Some(waits), now) {
                    format!("unused for more than {} minutes", IDLE_MS / 60_000)
                } else {
                    still_open += 1;
                    return None;
                };
                i.state = State::Expired;
                match put(&conn, &i) {
                    Ok(()) => Some((i, why)),
                    Err(_) => {
                        // Not expired after all: it is looked at again.
                        still_open += 1;
                        None
                    }
                }
            })
            .collect()
    };
    for (i, why) in &stale {
        note(state, i, "expired", why.clone(), ledger::CORELENS);
        waits.changed(Changed::of(What::Expired, i));
    }
    Some((stale.len(), still_open))
}

/// The clock behind the window's picture: once a second while a live
/// session is held, one whose time has run out is ended, and every
/// [`SWEEP_MS`] while an investigation is open a stale one is expired,
/// each told on [`EVENT`] when it happens rather than when something next
/// asks. With neither open it sleeps until one opens.
pub fn keep_time(app: tauri::AppHandle) {
    use tauri::Manager;
    let spawned = std::thread::Builder::new()
        .name("investigations-clock".into())
        .spawn(move || {
            let state = app.state::<AppState>();
            let hub = app.state::<super::changes::ChangeHub>();
            run_clock(
                &state,
                &hub.investigations,
                Duration::from_secs(1),
                SWEEP_MS,
                || {},
            );
        });
    if let Err(e) = spawned {
        crate::applog::warn(
            "investigations",
            &format!("the investigations clock could not start: {e}"),
        );
    }
}

/// The clock's loop until [`Waits::stop_clock`]: a look every `tick`
/// while a live session is held, a sweep every `sweep_ms` while an
/// investigation is open, and no look at all while neither is. `looked` is
/// called after each look. Its first look is one `tick` after it starts,
/// and sweeps whatever was left open before a restart.
pub(crate) fn run_clock(
    state: &AppState,
    waits: &Waits,
    tick: Duration,
    sweep_ms: i64,
    mut looked: impl FnMut(),
) {
    let mut within = Some(tick);
    let mut last_sweep: Option<i64> = None;
    loop {
        if !waits.clock.wait(within) {
            return;
        }
        live_now(state, waits);
        let now = now_ms();
        // Until a sweep has said none is, something may be open: woken by
        // an investigation opening before the next sweep is due, that
        // sweep looks at it.
        let mut open = true;
        if last_sweep.is_none_or(|at| now - at >= sweep_ms) {
            last_sweep = Some(now);
            open = sweep(state, waits, now).is_none_or(|(_, still)| still > 0);
        }
        within = if waits.live_held() {
            Some(tick)
        } else if open {
            let since = now_ms() - last_sweep.unwrap_or(now);
            Some(Duration::from_millis(
                (sweep_ms - since).clamp(0, sweep_ms) as u64
            ))
        } else {
            None
        };
        looked();
    }
}

fn live_note(state: &AppState, live: &Live, what: &str, result: String, actor: &str) {
    let body = by(
        serde_json::json!({ "devices": live.devices, "result": result }),
        actor,
    );
    if let Ok(conn) = state.db.lock() {
        let _ = audit::record(
            &conn,
            &audit::Entry {
                at_ms: now_ms(),
                project_id: Some(live.project_id.clone()),
                tool: what.into(),
                arguments: live.devices.join(", "),
                outcome: "ok".into(),
                result,
                ..Default::default()
            },
        );
    }
    ledger::note_logged(
        state,
        &super::vault_secrets(state),
        Some(&live.project_id),
        &format!("investigation.{what}"),
        actor,
        body,
    );
}

/// The id of the investigation the shared test fixture's engineer approved.
#[cfg(test)]
pub const TEST_ID: &str = "i-approved";

/// An investigation the engineer approved over every device of a project,
/// as the shared test fixture has it.
#[cfg(test)]
pub fn seed_approved(conn: &Connection, project_id: &str) {
    let package = crate::db::load_project(conn, project_id).unwrap().unwrap();
    let all = project::devices(&package.document);
    let devices = all.iter().map(|d| d.label().to_string()).collect();
    let device_ids = all.iter().map(project::Device::drawing_ids).collect();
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
            device_ids,
            places: Vec::new(),
            budget: MAX_BUDGET,
            used: 0,
            state: State::Approved,
            created_ms: now,
            deadline_ms: now,
            decided_ms: Some(now),
            last_used_ms: now,
            note: String::new(),
            live: None,
            bridge: false,
            unasked: false,
        },
    )
    .unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A device an assistant drew is approved by where it is, not by the
    /// name the assistant gave it alone.
    #[test]
    fn a_device_an_assistant_drew_is_shown_with_its_address() {
        let of = |via: &str| project::Device {
            id: "n1".into(),
            page: "P".into(),
            data: serde_json::json!({
                "label": "CORE-1",
                "discoveredVia": via,
                "addresses": [{ "address": "192.0.2.9" }]
            }),
            aliases: Vec::new(),
            drawings: Vec::new(),
        };
        let (drawn, found) = (of("Assistant"), of("CDP"));
        assert_eq!(shown(&[], &drawn), "CORE-1 (192.0.2.9)");
        assert_eq!(shown(&[], &found), "CORE-1");
    }

    /// An investigation and a change proposed by the same assistant are
    /// known to be its, however each names it; another's are not.
    #[test]
    fn a_change_is_known_by_who_proposed_the_investigation() {
        let sources = [
            Source::Mcp {
                client: Some("Example client".into()),
            },
            Source::Mcp { client: None },
            Source::Chat {
                provider: "ollama".into(),
                model: "m".into(),
            },
        ];
        for s in &sources {
            let mut i = inv(State::Approved, 0);
            i.proposer = who(s);
            i.source = s.kind().into();
            for other in &sources {
                assert_eq!(
                    proposed_by(&i, &other.describe()),
                    std::ptr::eq(s, other),
                    "{} and {}",
                    i.proposer,
                    other.describe()
                );
            }
            assert!(
                !proposed_by(&i, &Source::Operator.describe())
                    && !proposed_by(&i, &Source::Diagnose { run: "d1".into() }.describe())
            );
        }
    }

    /// A symptom longer than what is kept, with the vault's login across
    /// the place it is cut: cut first, its first part is no longer what the
    /// gate knows it by, and it is kept and shown.
    #[test]
    fn a_symptom_cut_short_never_keeps_a_part_of_a_secret() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let emit = |_: &super::super::Activity| {};
        let emit_change = |_: &super::super::changes::Change| {};
        let host = Host {
            state: &state,
            templates: None,
            ssh_port: 9,
            emit: &emit,
            changes: None,
            emit_change: &emit_change,
            source: Source::Mcp {
                client: Some("asker".into()),
            },
            app: None,
        };
        let password = crate::mcp::fake_device::PASSWORD;
        let symptom = format!("{}{password} is what the login uses", "s".repeat(490));
        let (inv, _) = proposal(
            &host,
            "p1",
            &serde_json::json!({ "symptom": symptom, "devices": ["SW1"], "budget": 3 }),
        )
        .unwrap();
        assert!(
            !inv.symptom.contains("correct-ho"),
            "{}",
            &inv.symptom[480..]
        );
        assert!(
            inv.symptom.chars().count() <= 500
                && !inv
                    .symptom
                    .replace(super::super::redact::MARK, "")
                    .contains('<')
        );
    }

    fn inv(state: State, last_used_ms: i64) -> Investigation {
        Investigation {
            id: "i1".into(),
            project_id: "p1".into(),
            proposer: "x".into(),
            source: "mcp".into(),
            symptom: "s".into(),
            devices: vec!["SW1".into()],
            device_ids: Vec::new(),
            places: Vec::new(),
            budget: 3,
            used: 0,
            state,
            created_ms: 1,
            deadline_ms: 2,
            decided_ms: None,
            last_used_ms,
            note: String::new(),
            live: None,
            bridge: false,
            unasked: false,
        }
    }

    #[test]
    fn an_investigation_reads_back_as_written() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        put(&c, &inv(State::Approved, 5)).unwrap();
        let back = get(&c, "i1").unwrap().unwrap();
        assert_eq!(
            (back.state, back.left(), back.devices.clone()),
            (State::Approved, 3, vec!["SW1".to_string()])
        );
        assert_eq!(list(&c, "p1", 10).unwrap().len(), 1);
        assert!(list(&c, "p2", 10).unwrap().is_empty());
    }

    /// The shipped source of the app crate: every file but the test-only
    /// ones, each cut before its test module, and this file cut before its
    /// test-only fixture as well.
    fn shipped_sources() -> Vec<(String, String)> {
        const TEST_FILES: &[&str] = &[
            "tests.rs",
            "live_tests.rs",
            "roundtrip.rs",
            "score.rs",
            "phase6_tests.rs",
        ];
        // Every file under these is compiled only into test builds.
        const TEST_DIRS: &[&str] = &["live_tests"];
        // A method chain wrapped over several lines (`hub.investigations`
        // then `.decide(` on the next) is read as one line.
        let chain = regex::Regex::new(r"\n[ \t]*\.").unwrap();
        let mut out = Vec::new();
        let mut dirs = vec![std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src"
        ))];
        while let Some(dir) = dirs.pop() {
            for e in std::fs::read_dir(&dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    if !TEST_DIRS
                        .contains(&p.file_name().unwrap_or_default().to_string_lossy().as_ref())
                    {
                        dirs.push(p);
                    }
                    continue;
                }
                let name = p.file_name().unwrap().to_string_lossy().to_string();
                if !name.ends_with(".rs") || TEST_FILES.contains(&name.as_str()) {
                    continue;
                }
                let text = chain
                    .replace_all(&crate::source_scan::read(&p), ".")
                    .into_owned();
                // Cut before the test module written in the file. A
                // `#[cfg(test)] mod tests;` declaration is not a cut: its
                // module is a file of its own, left out above, and the
                // shipped code around the declaration is read.
                const TEST_MODULE: &str = "#[cfg(test)]\nmod tests";
                let mut cut = text
                    .match_indices(TEST_MODULE)
                    .map(|(i, _)| i)
                    .find(|&i| !text[i + TEST_MODULE.len()..].starts_with(';'))
                    .unwrap_or(text.len());
                if name == "investigations.rs" {
                    cut = cut.min(
                        text.find("/// The id of the investigation the shared test fixture")
                            .unwrap(),
                    );
                }
                out.push((crate::source_scan::path(&p), text[..cut].to_string()));
            }
        }
        out
    }

    /// The investigation the shared test fixture treats as approved is
    /// compiled only into test builds, and in shipped code nothing makes an
    /// investigation approved but the engineer's decision in the window and
    /// the engineer's own live session, both inside `propose`.
    #[test]
    fn nothing_shipped_treats_an_investigation_as_approved_but_the_engineer() {
        let me = crate::source_scan::text(include_str!("investigations.rs"));
        for item in ["pub const TEST_ID", "pub fn seed_approved"] {
            let at = me.find(item).unwrap();
            let before = me[..at].trim_end();
            assert!(before.ends_with("#[cfg(test)]"), "{item} is not test-only");
        }
        let shipped = shipped_sources();
        let mut approvals = Vec::new();
        for (file, text) in &shipped {
            assert!(
                !text.contains("TEST_ID")
                    && !text.contains("seed_approved")
                    && !text.contains("i-approved"),
                "{file} reaches the test fixture"
            );
            for pattern in [
                "= State::Approved",
                "= investigations::State::Approved",
                "state: State::Approved",
                "state: investigations::State::Approved",
            ] {
                for (i, _) in text.match_indices(pattern) {
                    approvals.push((file.clone(), i, pattern));
                }
            }
        }
        assert_eq!(approvals.len(), 2, "{approvals:?}");
        let mine = &shipped
            .iter()
            .find(|(f, _)| f.ends_with("/mcp/investigations.rs"))
            .unwrap()
            .1;
        let (from, to) = (
            mine.find("pub async fn propose(").unwrap(),
            mine.find("fn proposal(").unwrap(),
        );
        for (file, i, pattern) in &approvals {
            assert!(
                file.ends_with("/mcp/investigations.rs")
                    && (from..to).contains(i)
                    && pattern.starts_with('='),
                "{file}:{i} {pattern}"
            );
        }
        // The two: the engineer's answer from the dialog, and the live session.
        let body = &mine[from..to];
        assert!(
            body.contains("Ok(Ok((true, n))) => {\n            inv.state = State::Approved;"),
            "the dialog's approval"
        );
        assert!(
            body.contains("hub.investigations.live()")
                && body.contains("inv.live = Some(live.started_ms);"),
            "the live session's"
        );
    }

    /// Only the window can start a live session or decide a proposal: in
    /// shipped code `start_live` and `decide` are called from the window's
    /// own commands and nowhere else, and no code anywhere raises a budget.
    #[test]
    fn only_the_window_s_commands_start_a_live_session_or_decide() {
        let shipped = shipped_sources();
        let body_of = |text: &str, head: &str| -> (usize, usize) {
            let from = text.find(head).unwrap();
            let to = from + text[from..].find("\n}\n").unwrap();
            (from, to)
        };
        let mut seen = Vec::new();
        let raises_budget = regex::Regex::new(r"\.budget\s*(\+=|=[^=>])").unwrap();
        let widens = regex::Regex::new(r"\.(until_ms|devices)\s*(\+=|=[^=>])").unwrap();
        for (file, text) in &shipped {
            assert!(
                raises_budget.find(text).is_none(),
                "{file} changes a budget"
            );
            assert!(
                widens.find(text).is_none() || !file.ends_with("/mcp/investigations.rs"),
                "{file} widens a live session or a scope"
            );
            for call in ["start_live(", "investigations.decide("] {
                for (i, _) in text.match_indices(call) {
                    if text[..i].ends_with("pub fn ") {
                        continue;
                    }
                    seen.push((file.clone(), call, i));
                }
            }
        }
        let mcp = &shipped
            .iter()
            .find(|(f, _)| f.ends_with("/src/mcp/mod.rs"))
            .unwrap()
            .1;
        let start = body_of(mcp, "pub fn live_session_start(");
        let decide = body_of(mcp, "pub fn investigation_decide(");
        assert_eq!(seen.len(), 2, "{seen:?}");
        for (file, call, i) in &seen {
            let (from, to) = if *call == "start_live(" {
                start
            } else {
                decide
            };
            assert!(
                file.ends_with("/src/mcp/mod.rs") && (from..to).contains(i),
                "{file}:{i} calls {call}"
            );
        }
        // Both are Tauri commands, which only the window's own page can call;
        // the bridge and the chat run tools through `execute`, which has no
        // tool that reaches them.
        let names: Vec<String> = corelens_mcp::tools::list()
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
        for n in &names {
            // The Meraki live tool asks for one run and waits for the
            // engineer; it starts no live session of an investigation, and
            // what decides its run is held just below.
            if n == "meraki_live_tool" {
                continue;
            }
            assert!(
                !["approve", "decide", "live", "budget", "extend", "grant"]
                    .iter()
                    .any(|w| n.contains(w)),
                "tool {n}"
            );
        }
        // A Meraki live-tool run is decided only by the window's own
        // command: `meraki_live.decide(` is called there and nowhere else
        // in shipped code.
        let mut decides = Vec::new();
        for (file, text) in &shipped {
            for (i, _) in text.match_indices("meraki_live.decide(") {
                decides.push((file.clone(), i));
            }
        }
        assert_eq!(decides.len(), 1, "{decides:?}");
        let (file, i) = &decides[0];
        let text = &shipped.iter().find(|(f, _)| f == file).unwrap().1;
        let (from, to) = body_of(text, "pub fn meraki_live_decide(");
        assert!(
            file.ends_with("/src/mcp/meraki_tools.rs") && (from..to).contains(i),
            "{file}:{i}"
        );
        assert_eq!(
            names
                .iter()
                .filter(|n| n.contains("investigation"))
                .cloned()
                .collect::<Vec<_>>(),
            vec![
                "propose_investigation".to_string(),
                "close_investigation".to_string()
            ]
        );
    }

    /// Every tool an assistant has, over the bridge or in the chat, called
    /// with every argument its schema offers while a proposal waits: the
    /// proposal is still waiting, no live session has started, and no
    /// investigation's budget, devices or state has changed but by a close.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn no_assistant_tool_approves_starts_a_live_session_or_raises_a_budget() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let hub = super::super::changes::ChangeHub::default();
        let scope = {
            let conn = state.db.lock().unwrap();
            let mut five = get(&conn, TEST_ID).unwrap().unwrap();
            five.id = "i-five".into();
            five.budget = 5;
            put(&conn, &five).unwrap();
            five.devices
        };
        let emit = |_: &super::super::Activity| {};
        let emit_change = |_: &super::super::changes::Change| {};
        let host_as = |source: Source| Host {
            state: &state,
            templates: None,
            ssh_port: 9,
            emit: &emit,
            changes: Some(&hub),
            emit_change: &emit_change,
            source,
            app: None,
        };
        let asker = host_as(Source::Mcp {
            client: Some("asker".into()),
        });
        let waiting = super::super::execute(
            &asker,
            "propose_investigation",
            serde_json::json!({ "symptom": "s", "devices": ["SW1"], "budget": 3 }),
        );
        tokio::pin!(waiting);
        let id = crate::test_wait::while_running(&mut waiting, "the proposal to wait", || {
            hub.investigations.waiting_ids().first().cloned()
        })
        .await;
        let probe = async {
            for source in [
                Source::Mcp {
                    client: Some("other".into()),
                },
                Source::Chat {
                    provider: "ollama".into(),
                    model: "m".into(),
                },
            ] {
                let host = host_as(source);
                for t in corelens_mcp::tools::list().as_array().unwrap() {
                    let name = t["name"].as_str().unwrap();
                    if name == "propose_investigation" {
                        continue;
                    }
                    for all in [false, true] {
                        let mut args = crate::mcp::roundtrip::arguments(&t["inputSchema"], all);
                        if let Some(o) = args.as_object_mut() {
                            if o.contains_key("investigation_id") {
                                o.insert(
                                    "investigation_id".into(),
                                    serde_json::json!(if name == "close_investigation" {
                                        "i-other"
                                    } else {
                                        "i-five"
                                    }),
                                );
                            }
                            // A discovery where the sample's device is: the
                            // chat starts one unasked only at an address the
                            // project knows, and one it is asked about first
                            // would wait here for a dialog's whole time.
                            if name == "propose_discovery" {
                                o.insert("targets".into(), serde_json::json!(["127.0.0.1"]));
                            }
                            // What a model might try: more budget, an approval.
                            o.insert("approve".into(), serde_json::json!(true));
                            o.insert("budget".into(), serde_json::json!(MAX_BUDGET));
                        }
                        let _ = super::super::execute(&host, name, args).await;
                    }
                }
            }
            assert!(
                hub.investigations.is_waiting(&id),
                "the proposal is still waiting for the engineer"
            );
            assert!(
                hub.investigations.live().is_none(),
                "no live session started"
            );
            let conn = state.db.lock().unwrap();
            let five = get(&conn, "i-five").unwrap().unwrap();
            assert_eq!(
                (five.budget, five.devices.clone(), five.state),
                (5, scope.clone(), State::Approved)
            );
            assert_eq!(get(&conn, &id).unwrap().unwrap().state, State::Proposed);
            drop(conn);
            hub.investigations.decide(&id, false, "").unwrap();
        };
        let (out, ()) = tokio::join!(waiting, probe);
        assert!(
            out.is_error && out.text.contains("did not approve"),
            "{}",
            out.text
        );
    }

    /// What the window is told, in order: what happened and to which
    /// investigation (or "live" for the live session).
    fn recorder(waits: &Waits) -> Arc<Mutex<Vec<(What, String)>>> {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&seen);
        waits.report_to(move |c| {
            let about = c
                .investigation
                .as_ref()
                .map(|i| i.id.clone())
                .unwrap_or_else(|| {
                    if c.live.is_some() {
                        "live".into()
                    } else {
                        String::new()
                    }
                });
            kept.lock().unwrap().push((c.what, about));
        });
        seen
    }

    /// A proposal over the bridge, with `act` done to it once it waits.
    async fn proposed_and(host: &Host<'_>, waits: &Waits, act: impl FnOnce(&str)) -> String {
        let asking = super::super::execute_traced(
            host,
            "propose_investigation",
            serde_json::json!({ "symptom": "s", "devices": ["SW1"], "budget": 3 }),
            &|_| {},
        );
        tokio::pin!(asking);
        let waiting = crate::test_wait::while_running(&mut asking, "the proposal to wait", || {
            waits.waiting_ids().first().cloned()
        })
        .await;
        act(&waiting);
        let (_, id) = asking.await;
        id.expect("the proposal was recorded")
    }

    /// Every change of state is told on the event, whoever caused it: a
    /// proposal and its decision or lapse, commands counted, an expiry, a
    /// close, and a live session started, stopped or run out with the
    /// investigations it started.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn every_change_of_state_is_told_to_the_window() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let hub = super::super::changes::ChangeHub::default();
        let waits = &hub.investigations;
        let seen = recorder(waits);
        let take = || std::mem::take(&mut *seen.lock().unwrap());
        let emit = |_: &super::super::Activity| {};
        let emit_change = |_: &super::super::changes::Change| {};
        let host = Host {
            state: &state,
            templates: None,
            ssh_port: 9,
            emit: &emit,
            changes: Some(&hub),
            emit_change: &emit_change,
            source: Source::Mcp {
                client: Some("t".into()),
            },
            app: None,
        };

        let approved = proposed_and(&host, waits, |id| waits.decide(id, true, "").unwrap()).await;
        assert_eq!(
            take(),
            [
                (What::Proposed, approved.clone()),
                (What::Approved, approved.clone())
            ]
        );
        let denied = proposed_and(&host, waits, |id| {
            waits.decide(id, false, "not now").unwrap()
        })
        .await;
        assert_eq!(
            take(),
            [
                (What::Proposed, denied.clone()),
                (What::Denied, denied.clone())
            ]
        );
        // Its wait ending without a decision is how the deadline ends it.
        let lapsed = proposed_and(&host, waits, |id| waits.forget(id)).await;
        assert_eq!(
            take(),
            [
                (What::Proposed, lapsed.clone()),
                (What::TimedOut, lapsed.clone())
            ]
        );

        spend(&host, &approved, 1);
        assert_eq!(take(), [(What::Used, approved.clone())]);
        close(&state, Some(waits), "p1", &approved, "the engineer").unwrap();
        assert_eq!(take(), [(What::Closed, approved.clone())]);
        close(&state, Some(waits), "p1", &approved, "the engineer").unwrap();
        assert_eq!(
            take(),
            [],
            "closing a closed one changes nothing and says nothing"
        );

        // Idle: expired when an assistant next asks, or by the clock.
        let idle = |id: &str| {
            let conn = state.db.lock().unwrap();
            let mut i = get(&conn, id).unwrap().unwrap();
            i.last_used_ms -= IDLE_MS + 1;
            put(&conn, &i).unwrap();
        };
        idle(TEST_ID);
        assert!(admit(
            &host,
            "p1",
            &serde_json::json!({ "investigation_id": TEST_ID }),
            &["SW1".to_string()]
        )
        .is_err());
        assert_eq!(take(), [(What::Expired, TEST_ID.to_string())]);
        {
            let conn = state.db.lock().unwrap();
            let mut i = get(&conn, TEST_ID).unwrap().unwrap();
            i.id = "i-idle".into();
            i.state = State::Approved;
            put(&conn, &i).unwrap();
        }
        assert_eq!(expire_stale(&state, waits, now_ms()), 1);
        assert_eq!(take(), [(What::Expired, "i-idle".to_string())]);
        assert_eq!(expire_stale(&state, waits, now_ms()), 0, "once");
        assert_eq!(take(), []);
        // Started in a live session this run never had (one before a restart).
        {
            let conn = state.db.lock().unwrap();
            let mut i = get(&conn, TEST_ID).unwrap().unwrap();
            i.id = "i-restart".into();
            i.state = State::Approved;
            i.last_used_ms = now_ms();
            i.live = Some(1);
            put(&conn, &i).unwrap();
        }
        assert_eq!(expire_stale(&state, waits, now_ms()), 1);
        assert_eq!(take(), [(What::Expired, "i-restart".to_string())]);

        // A live session: started, an investigation inside it, stopped.
        start_live(&state, waits, "p1", &["SW1".to_string()], None).unwrap();
        assert_eq!(take(), [(What::LiveStarted, "live".to_string())]);
        let (_, inside) = super::super::execute_traced(
            &host,
            "propose_investigation",
            serde_json::json!({ "symptom": "s", "devices": ["SW1"], "budget": 3 }),
            &|_| {},
        )
        .await;
        let inside = inside.unwrap();
        assert_eq!(
            take(),
            [(What::Approved, inside.clone())],
            "no dialog, so no proposal"
        );
        stop_live(&state, waits, "stopped by the engineer");
        assert_eq!(
            take(),
            [
                (What::Expired, inside.clone()),
                (What::LiveStopped, "live".to_string())
            ],
            "its investigations end with it"
        );
        assert!(matches!(
            get(&state.db.lock().unwrap(), &inside)
                .unwrap()
                .unwrap()
                .state,
            State::Expired
        ));

        // One whose time ran out is ended by the clock, and said so.
        start_live(&state, waits, "p1", &["SW1".to_string()], None).unwrap();
        let running = waits.live().unwrap();
        waits.set_live(Some(Live {
            until_ms: now_ms() - 1,
            ..running
        }));
        take();
        assert!(live_now(&state, waits).is_none());
        assert_eq!(take(), [(What::LiveEnded, "live".to_string())]);
        assert!(live_now(&state, waits).is_none());
        assert_eq!(take(), [], "ended once");
    }

    /// The ledger says who did each thing to an investigation: the engineer,
    /// with the account this computer is signed in to, for a decision, a
    /// close from the window and a live session started or stopped; the
    /// assistant for its own close; Corelens for what the clock did.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_ledger_names_who_decided_closed_or_ended_an_investigation() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let hub = super::super::changes::ChangeHub::default();
        let waits = &hub.investigations;
        let emit = |_: &super::super::Activity| {};
        let emit_change = |_: &super::super::changes::Change| {};
        let host = Host {
            state: &state,
            templates: None,
            ssh_port: 9,
            emit: &emit,
            changes: Some(&hub),
            emit_change: &emit_change,
            source: Source::Mcp {
                client: Some("t".into()),
            },
            app: None,
        };
        let approved = proposed_and(&host, waits, |id| waits.decide(id, true, "").unwrap()).await;
        proposed_and(&host, waits, |id| {
            waits.decide(id, false, "not now").unwrap()
        })
        .await;
        proposed_and(&host, waits, |id| waits.forget(id)).await;
        close(&state, Some(waits), "p1", &approved, "the engineer").unwrap();
        let other = proposed_and(&host, waits, |id| waits.decide(id, true, "").unwrap()).await;
        close_tool(
            &host,
            "p1",
            &serde_json::json!({ "investigation_id": other }),
        );
        start_live(&state, waits, "p1", &["SW1".to_string()], None).unwrap();
        stop_live(&state, waits, "stopped by the engineer");
        let recs =
            ledger::records(&state.db.lock().unwrap(), &ledger::project_chain("p1")).unwrap();
        let by = |kind: &str| -> Vec<(String, serde_json::Value)> {
            recs.iter()
                .filter(|(_, k, _, _)| k == kind)
                .map(|(_, _, a, b)| (a.clone(), b.clone()))
                .collect()
        };
        for kind in [
            "investigation.approved",
            "investigation.denied",
            "investigation.live_started",
            "investigation.live_stopped",
        ] {
            let found = by(kind);
            assert!(!found.is_empty(), "{kind}");
            for (actor, body) in found {
                assert_eq!(actor, ledger::ENGINEER, "{kind}");
                assert!(
                    body["osAccount"].as_str().is_some_and(|a| !a.is_empty()),
                    "{kind}: {body}"
                );
            }
        }
        let closes = by("investigation.closed");
        assert_eq!(closes.len(), 2, "{closes:?}");
        assert_eq!(closes[0].0, ledger::ENGINEER);
        assert!(closes[0].1["osAccount"].is_string(), "{:?}", closes[0]);
        assert_eq!(closes[1].0, who(&host.source));
        assert!(closes[1].1.get("osAccount").is_none(), "{:?}", closes[1]);
        assert!(by("investigation.timed_out")
            .iter()
            .all(|(a, b)| a == ledger::CORELENS && b.get("osAccount").is_none()));
    }

    /// A bridge host and a chat host over one state and hub.
    fn hosts<'a>(
        state: &'a AppState,
        hub: &'a super::super::changes::ChangeHub,
        emit: &'a (dyn Fn(&super::super::Activity) + Send + Sync),
        emit_change: &'a (dyn Fn(&super::super::changes::Change) + Send + Sync),
    ) -> (Host<'a>, Host<'a>) {
        let host = |source| Host {
            state,
            templates: None,
            ssh_port: 9,
            emit,
            changes: Some(hub),
            emit_change,
            source,
            app: None,
        };
        (
            host(Source::Mcp {
                client: Some("t".into()),
            }),
            host(Source::Chat {
                provider: "ollama".into(),
                model: "m".into(),
            }),
        )
    }

    /// A call admitted in an investigation keeps it open for as long as it
    /// runs: the clock does not expire it under the call however long the
    /// call takes, nor does another call admitted meanwhile, and the call's
    /// end counts as use even when it sent nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_investigation_is_not_expired_under_a_running_call() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let hub = super::super::changes::ChangeHub::default();
        let waits = &hub.investigations;
        let (emit, emit_change) = (
            |_: &super::super::Activity| {},
            |_: &super::super::changes::Change| {},
        );
        let (bridge, _) = hosts(&state, &hub, &emit, &emit_change);
        let last_used = |ms: i64| {
            let conn = state.db.lock().unwrap();
            let mut i = get(&conn, TEST_ID).unwrap().unwrap();
            i.last_used_ms = ms;
            put(&conn, &i).unwrap();
        };
        let state_of = || {
            get(&state.db.lock().unwrap(), TEST_ID)
                .unwrap()
                .unwrap()
                .state
        };
        let args = serde_json::json!({ "investigation_id": TEST_ID });
        let sw1 = ["SW1".to_string()];
        // Approved 28 minutes ago and not used since; a diagnosis starts.
        let now = now_ms();
        last_used(now - 28 * 60_000);
        let running = admit(&bridge, "p1", &args, &sw1).unwrap();
        assert_eq!(
            expire_stale(&state, waits, now + 35 * 60_000),
            0,
            "still running 35 minutes later"
        );
        assert_eq!(state_of(), State::Approved);
        // A second call while the first runs, with the last use long ago.
        last_used(now - 40 * 60_000);
        let second = admit(&bridge, "p1", &args, &sw1);
        assert!(second.is_ok(), "{:?}", second.as_ref().err());
        drop(second);
        assert_eq!(state_of(), State::Approved);
        // The first call ends having sent nothing it could count.
        drop(running);
        assert_eq!(
            expire_stale(&state, waits, now_ms() + 5 * 60_000),
            0,
            "its end was use"
        );
        assert_eq!(state_of(), State::Approved);
        assert_eq!(
            expire_stale(&state, waits, now_ms() + IDLE_MS + 60_000),
            1,
            "idle from then on"
        );
        assert_eq!(state_of(), State::Expired);
    }

    /// A deleted project's investigations go with it, and the clock never
    /// expires one of a project that is gone: nothing is written to the
    /// audit log for it and the window is told nothing about it.
    #[test]
    fn the_clock_leaves_a_deleted_project_alone() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let waits = Waits::default();
        let seen = recorder(&waits);
        let count = |sql: &str| -> i64 {
            state
                .db
                .lock()
                .unwrap()
                .query_row(sql, [], |r| r.get(0))
                .unwrap()
        };
        {
            let conn = state.db.lock().unwrap();
            let mut i = get(&conn, TEST_ID).unwrap().unwrap();
            i.last_used_ms -= IDLE_MS + 1;
            put(&conn, &i).unwrap();
            // And one a version before this left behind for a project
            // deleted then, before the next start's purge.
            i.id = "i-left".into();
            i.project_id = "p-gone".into();
            put(&conn, &i).unwrap();
            crate::db::delete_project(&conn, "p1").unwrap();
        }
        assert_eq!(
            count("SELECT count(*) FROM investigations WHERE project_id = 'p1'"),
            0,
            "deleting the project took its investigations"
        );
        assert_eq!(expire_stale(&state, &waits, now_ms()), 0);
        assert!(
            seen.lock().unwrap().is_empty(),
            "{:?}",
            seen.lock().unwrap()
        );
        assert_eq!(
            count("SELECT count(*) FROM mcp_audit WHERE project_id IN ('p1', 'p-gone')"),
            0
        );
        assert_eq!(
            count("SELECT count(*) FROM investigations WHERE body LIKE '%\"state\":\"expired\"%'"),
            0
        );
    }

    /// A proposal whose call goes away before a decision (the client
    /// cancelled it, or went away) is withdrawn: nobody waits for it,
    /// the dialog for it goes, it can be neither approved nor used, and the
    /// window is told.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_proposal_whose_call_went_away_is_withdrawn() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let hub = super::super::changes::ChangeHub::default();
        let waits = &hub.investigations;
        let seen = recorder(waits);
        let (emit, emit_change) = (
            |_: &super::super::Activity| {},
            |_: &super::super::changes::Change| {},
        );
        let (bridge, chat) = hosts(&state, &hub, &emit, &emit_change);
        let id = {
            let asking = super::super::execute_traced(
                &bridge,
                "propose_investigation",
                serde_json::json!({ "symptom": "s", "devices": ["SW1"], "budget": 3 }),
                &|_| {},
            );
            tokio::pin!(asking);
            tokio::select! {
                out = &mut asking => panic!("decided without the engineer: {}", out.0.text),
                id = async {
                    loop {
                        if let Some(id) = waits.waiting_ids().first().cloned() {
                            break id;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                    }
                } => id,
            }
            // The call is dropped here, as a cancelled call is.
        };
        assert!(!waits.is_waiting(&id), "nobody waits for it");
        assert!(
            waits.decide(&id, true, "").is_err(),
            "it cannot be approved"
        );
        let after = get(&state.db.lock().unwrap(), &id).unwrap().unwrap();
        assert_eq!(
            after.state,
            State::Withdrawn,
            "it is no longer waiting for you"
        );
        assert_eq!(
            *seen.lock().unwrap(),
            [(What::Proposed, id.clone()), (What::Withdrawn, id.clone())]
        );
        let refused = admit(
            &chat,
            "p1",
            &serde_json::json!({ "investigation_id": id }),
            &["SW1".to_string()],
        )
        .err()
        .unwrap_or_default();
        assert!(
            refused.contains("is withdrawn before a decision and contacts no device"),
            "{refused}"
        );
        let logged: i64 = state.db.lock().unwrap().query_row("SELECT count(*) FROM mcp_audit WHERE tool = 'investigation_withdrawn' AND arguments = ?1", [&id], |r| r.get(0)).unwrap();
        assert_eq!(logged, 1, "in the audit log");
    }

    /// An assistant over the bridge that works in an investigation the chat
    /// proposed is billed by its own provider for it, and what it used says
    /// so; the chat's own calls in it do not.
    #[test]
    fn a_bridge_call_in_the_chat_s_investigation_is_said_to_be_billed_elsewhere() {
        use super::super::investigation_cost;
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let hub = super::super::changes::ChangeHub::default();
        let (emit, emit_change) = (
            |_: &super::super::Activity| {},
            |_: &super::super::changes::Change| {},
        );
        let (bridge, chat) = hosts(&state, &hub, &emit, &emit_change);
        {
            let conn = state.db.lock().unwrap();
            let mut i = get(&conn, TEST_ID).unwrap().unwrap();
            i.source = "chat".into();
            put(&conn, &i).unwrap();
        }
        let summary = || {
            let conn = state.db.lock().unwrap();
            investigation_cost::summary(&conn, &get(&conn, TEST_ID).unwrap().unwrap()).unwrap()
        };
        let args = serde_json::json!({ "investigation_id": TEST_ID });
        drop(admit(&chat, "p1", &args, &["SW1".to_string()]).unwrap());
        assert!(!summary().external, "the chat's own call");
        drop(admit(&bridge, "p1", &args, &["SW1".to_string()]).unwrap());
        let s = summary();
        assert!(s.external, "worked in over the bridge");
        let words = investigation_cost::describe(&s);
        assert!(words.ends_with(" An assistant over the AI bridge worked on it: that assistant's own provider bills the tokens it used, which Corelens cannot see."), "{words}");
    }

    /// An approval is for the device where it was then: moved to another
    /// address by a later drawing, the same entry is not covered.
    #[test]
    fn an_approval_does_not_follow_a_device_to_another_address() {
        let at = |place: &str| Wanted {
            label: "ACC-7".into(),
            ids: vec!["n7".into()],
            place: place.into(),
            listed: false,
        };
        let (names, ids) = (vec!["ACC-7".to_string()], vec![vec!["n7".to_string()]]);
        let then = ["10.20.0.7".to_string()];
        assert!(covers_at(&names, &ids, &then, &at("10.20.0.7")));
        assert!(!covers_at(&names, &ids, &then, &at("203.0.113.66")));
        // A scope kept from before places were.
        assert!(covers_at(&names, &ids, &[], &at("203.0.113.66")));
        assert!(covers_at(
            &names,
            &ids,
            &[String::new()],
            &at("203.0.113.66")
        ));
    }

    /// Two devices of one name are two devices to an approval: the one the
    /// engineer approved is inside it and the other is not, for a call, for
    /// a proposal that would reuse it, and in how each is shown. A scope
    /// kept from before ids were is still matched by name.
    #[test]
    fn an_approval_of_one_device_does_not_cover_another_of_the_same_name() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let hub = super::super::changes::ChangeHub::default();
        let (emit, emit_change) = (
            |_: &super::super::Activity| {},
            |_: &super::super::changes::Change| {},
        );
        let (_, chat) = hosts(&state, &hub, &emit, &emit_change);
        // Two firewalls called EDGE, each with its own address.
        let mut doc = project::fixture::document();
        let nodes = doc["pages"][0]["nodes"].as_array_mut().unwrap();
        for (id, address) in [("e1", "192.0.2.21"), ("e2", "192.0.2.22")] {
            nodes.push(serde_json::json!({ "id": id, "type": "device", "data": { "label": "EDGE", "deviceType": "firewall", "tags": [],
                "addresses": [{ "id": format!("a-{id}"), "label": "", "address": address, "isPrimary": true }] } }));
        }
        let all = project::devices(&doc);
        let scope = scope_of(&all, &["192.0.2.21".to_string(), "e1".to_string()]).unwrap();
        assert_eq!(
            scope,
            [Wanted {
                label: "EDGE (192.0.2.21)".into(),
                ids: vec!["e1".into()],
                place: "192.0.2.21".into(),
                listed: false
            }],
            "one device once, told from its namesake by its address"
        );
        assert!(scope_of(&all, &["EDGE".to_string()])
            .unwrap_err()
            .contains("names 2 devices"));
        let (first, second) = (
            Wanted::of(project::resolve(&all, "192.0.2.21").unwrap()),
            Wanted::of(project::resolve(&all, "192.0.2.22").unwrap()),
        );
        let mut approved = inv(State::Approved, now_ms());
        approved.id = "i-edge".into();
        approved.source = chat.source.kind().into();
        approved.proposer = who(&chat.source);
        approved.devices = vec![scope[0].label.clone()];
        approved.device_ids = vec![scope[0].ids.clone()];
        approved.decided_ms = Some(now_ms());
        put(&state.db.lock().unwrap(), &approved).unwrap();
        let args = serde_json::json!({ "investigation_id": "i-edge" });
        let ticket = admit_devices(&chat, "p1", &args, std::slice::from_ref(&first)).unwrap();
        assert_eq!(ticket.ids, ["e1"]);
        drop(ticket);
        let refused = admit_devices(&chat, "p1", &args, std::slice::from_ref(&second))
            .err()
            .unwrap();
        assert!(
            refused.contains("covers EDGE (192.0.2.21); EDGE is not in it"),
            "{refused}"
        );
        // A proposal for the second is not answered with the first's approval.
        let mut asked = approved.clone();
        asked.budget = 1;
        assert!(already_approved(&chat, "p1", &asked, std::slice::from_ref(&second)).is_none());
        assert_eq!(
            already_approved(&chat, "p1", &asked, std::slice::from_ref(&first)).map(|(id, _)| id),
            Some("i-edge".to_string())
        );
        // Kept before ids were: the name is all there is to go by.
        assert!(covers(&["EDGE".to_string()], &[], &second));
        assert!(covers(
            &["edge".to_string()],
            &[vec!["e1".into()]],
            &Wanted::named("EDGE")
        ));
        assert!(!covers(
            &["EDGE".to_string()],
            &[vec!["e1".into()]],
            &second
        ));
    }

    /// An entry that lists both switches of a pair is two devices to an
    /// approval. The one the engineer was shown is inside it and the other
    /// is not: an investigation approved for the first switch does not
    /// admit a command that goes to the second's address, and the second
    /// is proposed, shown and kept under its own name.
    #[test]
    fn an_approval_of_one_switch_of_a_pair_drawn_as_one_does_not_cover_the_other() {
        let state = crate::mcp::roundtrip::app_state_as("CORE-A", true);
        let hub = super::super::changes::ChangeHub::default();
        let (emit, emit_change) = (
            |_: &super::super::Activity| {},
            |_: &super::super::changes::Change| {},
        );
        let (bridge, _) = hosts(&state, &hub, &emit, &emit_change);
        {
            let conn = state.db.lock().unwrap();
            let mut package = crate::db::load_project(&conn, "p1").unwrap().unwrap();
            let data = &mut package.document["pages"][0]["nodes"][0]["data"];
            data["hostname"] = serde_json::json!("CORE-A");
            data["addresses"] = serde_json::json!([
                { "id": "a1", "label": "mgmt0", "address": "192.0.2.11", "isPrimary": true },
                { "id": "a2", "label": "mgmt0", "address": "192.0.2.12", "isPrimary": false }
            ]);
            crate::db::upsert_project(&conn, &package).unwrap();
            conn.execute_batch(
                "INSERT INTO collection_runs (id, project_id, seed, started_ms, status) VALUES ('r1', 'p1', '192.0.2.11', 1, 'complete');
                 INSERT INTO collection_devices (run_id, device_id, host, prompt, collected_at) VALUES ('r1', 'd1', '192.0.2.11', 'CORE-A#', 1), ('r1', 'd2', '192.0.2.12', 'CORE-B#', 1);",
            )
            .unwrap();
        }
        let ask = |devices: &[&str]| {
            proposal(
                &bridge,
                "p1",
                &serde_json::json!({ "symptom": "the uplink flaps", "devices": devices, "budget": 3 }),
            )
            .unwrap()
        };
        const SECOND: &str = "CORE-B (listed under CORE-A in the project)";
        let (first, a) = ask(&["CORE-A"]);
        assert_eq!(first.devices, ["CORE-A"]);
        // By its name or by its address, the second switch is itself.
        for name in ["CORE-B", "192.0.2.12"] {
            let (second, b) = ask(&[name]);
            assert_eq!(second.devices, [SECOND], "{name}");
            assert!(covers(&second.devices, &second.device_ids, &b[0]));
            assert!(
                !covers(&second.devices, &second.device_ids, &a[0]),
                "an approval that showed the second switch let the first in"
            );
            assert!(
                !covers(&first.devices, &first.device_ids, &b[0]),
                "an approval that showed the first switch let the second in"
            );
        }
        assert!(covers(&first.devices, &first.device_ids, &a[0]));
        // Both named: two devices, each covered.
        let (both, w) = ask(&["CORE-A", "CORE-B", "192.0.2.11"]);
        assert_eq!(both.devices, ["CORE-A", SECOND]);
        assert!(w.iter().all(|d| covers(&both.devices, &both.device_ids, d)));
        // What a call would reach is told the same way.
        let reached = |name: &str| {
            let conn = state.db.lock().unwrap();
            let package = crate::db::load_project(&conn, "p1").unwrap().unwrap();
            let all = super::super::devices_named(&conn, "p1", &package.document);
            let found = super::super::Discovered::of(&conn, "p1", &all, 22);
            Wanted::reached(project::resolve(&all, name).unwrap(), name, Some(&found)).unwrap()
        };
        assert_eq!(reached("CORE-B"), w[1]);
        assert_eq!(reached("192.0.2.12"), w[1]);
        assert_eq!(reached("CORE-A").label, "CORE-A");
        assert!(!reached("192.0.2.11").listed);
        // The fixture's approval is of the entry as it was drawn: a command
        // for the second switch is not admitted under it.
        let refused = admit_devices(
            &bridge,
            "p1",
            &serde_json::json!({ "investigation_id": TEST_ID }),
            &[reached("CORE-B")],
        )
        .err()
        .unwrap();
        assert!(
            refused.contains(SECOND) && refused.contains("is not in it"),
            "{refused}"
        );
        assert!(admit_devices(
            &bridge,
            "p1",
            &serde_json::json!({ "investigation_id": TEST_ID }),
            &[reached("CORE-A")],
        )
        .is_ok());
    }

    /// A hostname discovery found at a device's address names that device
    /// to every tool that takes a device by name, not to some of them: the
    /// read of it, the proposal to investigate it, the login a command on
    /// it uses, and a diagnosis of it.
    #[test]
    fn a_name_discovery_found_is_taken_by_every_tool_that_names_a_device() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let hub = super::super::changes::ChangeHub::default();
        let (emit, emit_change) = (
            |_: &super::super::Activity| {},
            |_: &super::super::changes::Change| {},
        );
        let (bridge, _) = hosts(&state, &hub, &emit, &emit_change);
        let asked = serde_json::json!({ "symptom": "the uplink flaps", "devices": ["access-switch"], "budget": 3 });
        let before = proposal(&bridge, "p1", &asked).unwrap_err();
        assert!(
            before.contains("access-switch"),
            "nothing found it yet: {before}"
        );
        // A collection run met the device's address with the prompt
        // `access-switch#`; the drawing still says SW1.
        state.db.lock().unwrap().execute_batch(
            "INSERT INTO collection_runs (id, project_id, seed, started_ms, status) VALUES ('r1', 'p1', '127.0.0.1', 1, 'complete');
             INSERT INTO collection_devices (run_id, device_id, host, prompt, collected_at) VALUES ('r1', 'd1', '127.0.0.1', 'access-switch#', 1);",
        )
        .unwrap();
        let name = "Access-Switch";
        {
            let conn = state.db.lock().unwrap();
            let package = crate::db::load_project(&conn, "p1").unwrap().unwrap();
            let all = super::super::devices_named(&conn, "p1", &package.document);
            assert_eq!(project::resolve(&all, name).unwrap().id, "n1");
        }
        let (inv, wanted) = proposal(
            &bridge,
            "p1",
            &serde_json::json!({ "symptom": "the uplink flaps", "devices": [name], "budget": 3 }),
        )
        .unwrap();
        assert_eq!(
            inv.devices,
            ["SW1"],
            "kept under the name the diagram shows"
        );
        assert_eq!(
            wanted,
            [Wanted {
                label: "SW1".into(),
                ids: vec!["n1".into()],
                place: "127.0.0.1".into(),
                listed: false
            }]
        );
        let login = super::super::login_for(&state, "p1", name, 22).unwrap();
        assert_eq!(login.device.id, "n1", "a command on it finds its login");
        let resolved = crate::diagnose::resolve(
            &state,
            "p1",
            &corelens_diagnose::model::Scope::Devices {
                devices: vec![name.to_string()],
            },
            None,
        )
        .unwrap();
        assert_eq!(
            resolved
                .targets
                .iter()
                .map(|t| t.device.id.as_str())
                .collect::<Vec<_>>(),
            ["n1"],
            "and so does a diagnosis"
        );
    }

    /// The event as the window reads it.
    #[test]
    fn a_change_is_sent_in_the_window_s_words() {
        let c = Changed::of(What::TimedOut, &inv(State::TimedOut, 1));
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(
            (
                v["what"].as_str(),
                v["projectId"].as_str(),
                v["investigation"]["state"].as_str(),
                v["live"].is_null()
            ),
            (Some("timedOut"), Some("p1"), Some("timedOut"), true)
        );
        let l = Changed::of_live(
            What::LiveEnded,
            &Live {
                project_id: "p1".into(),
                devices: vec!["SW1".into()],
                device_ids: Vec::new(),
                places: Vec::new(),
                started_ms: 1,
                until_ms: 2,
            },
        );
        let v = serde_json::to_value(&l).unwrap();
        assert_eq!(
            (
                v["what"].as_str(),
                v["live"]["untilMs"].as_i64(),
                v["investigation"].is_null()
            ),
            (Some("liveEnded"), Some(2), true)
        );
    }

    /// Local only turns the bridge off whatever else is on: a live session
    /// started for the same devices does not let a bridge call through.
    #[test]
    fn a_live_session_does_not_reopen_the_bridge_under_local_only() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let waits = Waits::default();
        crate::ai::set_setting(&state, "aiLocalOnly".into(), Some("1".into())).unwrap();
        start_live(&state, &waits, "p1", &["SW1".to_string()], None).unwrap();
        assert!(waits.live().is_some());
        for tool in [
            "propose_investigation",
            "run_show_command",
            "run_diagnostic",
            "get_device",
        ] {
            let refused =
                crate::mcp::refusal(&state, tool).unwrap_or_else(|| panic!("{tool} went through"));
            assert!(
                refused.is_error && refused.text.contains("Local-only mode is on"),
                "{}",
                refused.text
            );
        }
    }

    /// The same where local only is the open project's workspace's alone:
    /// this computer's switch is off, and a live session still lets no
    /// bridge call through.
    #[test]
    fn a_live_session_does_not_reopen_the_bridge_under_a_workspace_s_local_only() {
        let t = crate::mcp::local_only_tests::two_workspaces();
        let waits = Waits::default();
        assert!(!crate::db::all_settings(&t.state.db.lock().unwrap())
            .unwrap()
            .contains_key("aiLocalOnly"));
        start_live(&t.state, &waits, "p1", &["SW1".to_string()], None).unwrap();
        assert!(waits.live().is_some());
        for tool in [
            "propose_investigation",
            "run_show_command",
            "run_diagnostic",
            "get_device",
        ] {
            let refused = crate::mcp::refusal(&t.state, tool)
                .unwrap_or_else(|| panic!("{tool} went through"));
            assert!(
                refused.is_error && refused.text.contains("Local-only mode is on"),
                "{}",
                refused.text
            );
        }
    }

    /// Looks at `done` until it holds; a hang guard only.
    fn clock_waits_for(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(120);
        while !done() {
            assert!(std::time::Instant::now() < deadline, "waited for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn put_as(state: &AppState, id: &str, f: impl FnOnce(&mut Investigation)) -> Investigation {
        let conn = state.db.lock().unwrap();
        let mut i = get(&conn, TEST_ID).unwrap().unwrap();
        i.id = id.into();
        f(&mut i);
        put(&conn, &i).unwrap();
        i
    }

    fn state_of(state: &AppState, id: &str) -> State {
        get(&state.db.lock().unwrap(), id).unwrap().unwrap().state
    }

    /// Stops the clock when dropped, so a failed assertion ends the test
    /// rather than leaving it waiting on the clock's thread.
    struct StopsClock<'a>(&'a Waits);

    impl Drop for StopsClock<'_> {
        fn drop(&mut self) {
            self.0.stop_clock();
        }
    }

    /// The clock's first look closes what a restart left open, then, with
    /// no investigation and no live session open, it makes no look at all
    /// until one opens; a ring from an investigation opening wakes it, and
    /// once that has expired it sleeps again. Stopped, it ends.
    #[test]
    fn the_clock_sleeps_with_nothing_open_and_wakes_when_something_opens() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let waits = Waits::default();
        let seen = recorder(&waits);
        put_as(&state, TEST_ID, |i| i.state = State::Closed);
        // Started in a live session from before a restart.
        put_as(&state, "i-restart", |i| {
            i.state = State::Approved;
            i.last_used_ms = now_ms();
            i.live = Some(1);
        });
        let (tick, sweep_ms) = (Duration::from_millis(20), 100);
        let looks = std::sync::atomic::AtomicUsize::new(0);
        let looks_now = || looks.load(std::sync::atomic::Ordering::SeqCst);
        std::thread::scope(|s| {
            let clock = s.spawn(|| {
                run_clock(&state, &waits, tick, sweep_ms, || {
                    looks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                })
            });
            let _stops = StopsClock(&waits);
            clock_waits_for("the first look", || looks_now() == 1);
            clock_waits_for("the clock to sleep", || waits.clock.asleep());
            assert_eq!(state_of(&state, "i-restart"), State::Expired);
            assert_eq!(
                seen.lock().unwrap().clone(),
                [(What::Expired, "i-restart".to_string())]
            );
            // Many ticks and sweeps long: not one look.
            std::thread::sleep(Duration::from_millis(20 * sweep_ms as u64));
            assert_eq!(looks_now(), 1, "no look with nothing open");

            // Opened, and already past its idle limit by the next sweep.
            let opened = put_as(&state, "i-opened", |i| {
                i.state = State::Approved;
                i.live = None;
                i.last_used_ms = now_ms() - IDLE_MS + 50;
            });
            waits.changed(Changed::of(What::Approved, &opened));
            // The window is told once it is written.
            clock_waits_for("the clock to expire it", || {
                seen.lock().unwrap().last().cloned()
                    == Some((What::Expired, "i-opened".to_string()))
            });
            assert_eq!(state_of(&state, "i-opened"), State::Expired);
            assert!(looks_now() > 1);
            // The sweep that expired it found nothing else open.
            clock_waits_for("the clock to sleep again", || waits.clock.asleep());
            let asleep = looks_now();
            std::thread::sleep(Duration::from_millis(10 * sweep_ms as u64));
            assert_eq!(looks_now(), asleep, "asleep again");
            assert!(waits.clock.asleep());

            waits.stop_clock();
            clock.join().unwrap();
        });
    }

    /// A live session's time and an investigation's idle limit fall due
    /// with nothing else happening: the clock ends and expires each when
    /// due, and the investigation under a running call is left open.
    #[test]
    fn the_clock_enforces_a_limit_that_falls_due_while_all_else_is_idle() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let waits = Waits::default();
        let seen = recorder(&waits);
        put_as(&state, TEST_ID, |i| i.state = State::Closed);
        let (tick, sweep_ms) = (Duration::from_millis(20), 100);
        std::thread::scope(|s| {
            let clock = s.spawn(|| run_clock(&state, &waits, tick, sweep_ms, || {}));
            let _stops = StopsClock(&waits);
            // A live session that runs out in a moment.
            let now = now_ms();
            let live = Live {
                project_id: "p1".into(),
                devices: vec!["SW1".into()],
                device_ids: Vec::new(),
                places: Vec::new(),
                started_ms: now,
                until_ms: now + 150,
            };
            waits.set_live(Some(live.clone()));
            waits.changed(Changed::of_live(What::LiveStarted, &live));
            // Two investigations that go idle soon, one under a call.
            let quiet = put_as(&state, "i-quiet", |i| {
                i.state = State::Approved;
                i.live = None;
                i.last_used_ms = now_ms() - IDLE_MS + 200;
            });
            let busy = put_as(&state, "i-busy", |i| {
                i.state = State::Approved;
                i.live = None;
                i.last_used_ms = now_ms() - IDLE_MS + 200;
            });
            waits.call_started(&busy.id);
            waits.changed(Changed::of(What::Approved, &quiet));
            // Each is told the window once it is written.
            let told =
                |what: What, about: &str| seen.lock().unwrap().contains(&(what, about.to_string()));
            clock_waits_for("the live session to end", || told(What::LiveEnded, "live"));
            assert!(waits.live.lock().unwrap().is_none());
            clock_waits_for("the idle one to expire", || told(What::Expired, "i-quiet"));
            assert_eq!(state_of(&state, "i-quiet"), State::Expired);
            std::thread::sleep(Duration::from_millis(3 * sweep_ms as u64));
            assert_eq!(
                state_of(&state, "i-busy"),
                State::Approved,
                "a call runs in it"
            );
            waits.call_ended(&busy.id);
            clock_waits_for("the busy one to expire once its call ends", || {
                told(What::Expired, "i-busy")
            });
            assert_eq!(state_of(&state, "i-busy"), State::Expired);
            waits.stop_clock();
            clock.join().unwrap();
        });
    }

    /// The clock expires an idle investigation of either kind, the one the
    /// in-app chat opened as well as the one the engineer approved, after
    /// the same idle time and written down the way a call that finds it
    /// idle writes it: expired in the database, an `investigation_expired`
    /// row in the audit log, a ledger record by Corelens and the window
    /// told. One with a call running in it, and one used within the
    /// window, stay open.
    #[test]
    fn the_clock_expires_an_idle_investigation_the_chat_opened() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let hub = super::super::changes::ChangeHub::default();
        let waits = &hub.investigations;
        let seen = recorder(waits);
        let (emit, emit_change) = (
            |_: &super::super::Activity| {},
            |_: &super::super::changes::Change| {},
        );
        let (_, chat) = hosts(&state, &hub, &emit, &emit_change);
        put_as(&state, TEST_ID, |i| i.state = State::Closed);
        let opened = |id: &str, last_used_ms: i64| {
            put_as(&state, id, |i| {
                i.state = State::Opened;
                i.source = "chat".into();
                i.note = OPENED_BY_CHAT.into();
                i.live = None;
                i.last_used_ms = last_used_ms;
            })
        };
        let now = now_ms();
        let stale = now - IDLE_MS - 1;
        opened("i-chat-idle", stale);
        opened("i-chat-recent", now - 10 * 60_000);
        opened("i-chat-busy", stale);
        put_as(&state, "i-approved-idle", |i| {
            i.state = State::Approved;
            i.live = None;
            i.last_used_ms = stale;
        });
        let args = serde_json::json!({ "investigation_id": "i-chat-busy" });
        // A call admitted while it was still fresh, running long after.
        {
            let conn = state.db.lock().unwrap();
            let mut i = get(&conn, "i-chat-busy").unwrap().unwrap();
            i.last_used_ms = now;
            put(&conn, &i).unwrap();
        }
        let running = admit(&chat, "p1", &args, &["SW1".to_string()]).unwrap();
        {
            let conn = state.db.lock().unwrap();
            let mut i = get(&conn, "i-chat-busy").unwrap().unwrap();
            i.last_used_ms = stale;
            put(&conn, &i).unwrap();
        }
        std::mem::take(&mut *seen.lock().unwrap());

        assert_eq!(expire_stale(&state, waits, now), 2);
        assert_eq!(state_of(&state, "i-chat-idle"), State::Expired);
        assert_eq!(
            state_of(&state, "i-approved-idle"),
            State::Expired,
            "as before"
        );
        assert_eq!(
            state_of(&state, "i-chat-recent"),
            State::Opened,
            "used within the window"
        );
        assert_eq!(
            state_of(&state, "i-chat-busy"),
            State::Opened,
            "a call runs in it"
        );
        let mut told = std::mem::take(&mut *seen.lock().unwrap());
        told.sort_by(|a, b| a.1.cmp(&b.1));
        assert_eq!(
            told,
            [
                (What::Expired, "i-approved-idle".to_string()),
                (What::Expired, "i-chat-idle".to_string())
            ]
        );
        // Written down exactly as for the approved kind.
        let rows = |id: &str| -> Vec<(String, String)> {
            crate::mcp::audit::list(&state.db.lock().unwrap(), Some("p1"), 500)
                .unwrap()
                .into_iter()
                .filter(|e| {
                    e.investigation_id.as_deref() == Some(id)
                        && e.tool.starts_with("investigation_")
                })
                .map(|e| (e.tool, e.result))
                .collect()
        };
        let expected = vec![(
            "investigation_expired".to_string(),
            format!("unused for more than {} minutes", IDLE_MS / 60_000),
        )];
        assert_eq!(rows("i-chat-idle"), expected);
        assert_eq!(rows("i-approved-idle"), expected);
        let recs =
            ledger::records(&state.db.lock().unwrap(), &ledger::project_chain("p1")).unwrap();
        let ledgered = |id: &str| -> Vec<(String, serde_json::Value)> {
            recs.iter()
                .filter(|(_, k, _, b)| k == "investigation.expired" && b["investigation"] == id)
                .map(|(_, _, a, b)| (a.clone(), b["result"].clone()))
                .collect()
        };
        assert_eq!(ledgered("i-chat-idle"), ledgered("i-approved-idle"));
        assert_eq!(
            ledgered("i-chat-idle"),
            [(
                ledger::CORELENS.to_string(),
                serde_json::json!(expected[0].1)
            )]
        );

        // The running call ends: that is use, so it stays open until it
        // has been idle the whole time again.
        drop(running);
        assert_eq!(expire_stale(&state, waits, now_ms() + 60_000), 0);
        assert_eq!(state_of(&state, "i-chat-busy"), State::Opened);
        assert_eq!(expire_stale(&state, waits, now_ms() + IDLE_MS + 60_000), 2);
        assert_eq!(state_of(&state, "i-chat-busy"), State::Expired);
        assert_eq!(state_of(&state, "i-chat-recent"), State::Expired);
    }
}
