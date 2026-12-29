//! Tier 2: configuration changes, proposed by a model and decided by the
//! engineer in this window.
//!
//! **Only a model's tool call creates a proposal, and only a click here
//! approves one.** `propose_config_change` and `propose_save_config` are
//! tools like the rest — the same layer serves an MCP client and the
//! in-app chat — and the call waits for a decision made through
//! [`change_decide`], a command the page sends and no tool can reach.
//! Nothing a device prints can start or approve a change: device output is
//! data that goes back to the model, and the model can only ask.
//!
//! A proposal reads each device's running configuration first, so the
//! dialog shows the exact commands, a diff against what is running, the
//! risk, and the rollback the platform offers, and beside them the blast
//! radius over the project's newest collection run ([`impact_source`]):
//! what the change reaches, cited, and the devices it reaches that will be
//! read before and after it, each at the diagram's own address for it. A
//! high-risk device, which includes one with lines that can cut it off
//! (`risk::HardBlock`), one whose change reaches another device, an
//! adjacency, an FHRP peer or a flow, and one with a line whose reach
//! cannot be assessed, needs its name typed as well. A decision
//! not made in time (10 minutes unless Settings says otherwise) is a
//! denial. An approved change runs device by device, in order: snapshot,
//! the baseline of its planned checks ([`checks`]) on the device and on
//! each device it reaches, read-only and in logins of their own, the platform's
//! checkpoint, the push, a check that every line took effect, the checks
//! read again and compared fact by fact with the baseline, the confirm.
//! It is confirmed only when every planned check was compared and only
//! the facts it was expected to move moved, and, on a device that runs a
//! confirm timer, only once a read of that timer shows the one this push
//! started still waiting, before the deadline frozen at proposal less a
//! margin ([`safety`]); otherwise it is held, unconfirmed, or recorded as
//! the device rolled back by itself where that is what the reads show. The
//! timer is sized at proposal from the planned checks and shown before
//! approval, and the push types that number. The first failure stops
//! the batch. A refused line takes out only what that session typed
//! before it, as the dialog says before approval. A device held by its
//! checks is rolled back, or kept, only on a proposal of its own the
//! engineer approves ([`rollback`]), which names one mechanism and never
//! falls through to another; until then the device's own timer, where it
//! has one, decides. Saving is never part
//! of a change: it is its own proposal and its own approval, and it writes
//! only the running configuration its proposal showed. A device whose
//! change still waits on its confirm timer, or on the engineer after it,
//! takes no other change or save until that is settled. A command that acts
//! on a device without being configuration (`clear`, `debug`, `reload`) is a
//! proposal of its own as well ([`command`]).
//!
//! Every step is a record in the project's ledger: the proposal, what it
//! read, what was shown, the decision, each command sent ([`wire`]), each
//! check, the confirm, a read-back, a rollback, a save. Nothing is written
//! to a device until its decision and the start of its push (or rollback,
//! or save) are recorded; where either cannot be, nothing is sent and the
//! change says why. The lines as typed are kept in memory for the push
//! alone; the record, the ledger and the exports hold them through the
//! gate.

pub mod api;
pub mod checks;
pub mod command;
pub mod decide;
pub mod diff;
pub mod forti_undo;
pub mod impact_source;
#[cfg(test)]
mod live;
#[cfg(test)]
mod live_tests;
pub mod model;
pub mod objects;
pub mod platform;
pub mod propose;
pub mod record;
pub mod risk;
pub mod rollback;
pub mod run;
pub mod safety;
pub mod save;
pub mod secret_lines;
#[cfg(test)]
mod sim_tests;
pub mod ssh_server;
pub mod store;
pub mod verify;
pub mod wire;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use corelens_diagnose::report::counted;
use corelens_discover::dialect::Family;
use corelens_discover::ssh::{connect_first_accepted, SshError, SshOptions};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::{oneshot, Notify};

pub use self::command::{propose_command, propose_command_as};
#[cfg(test)]
pub(crate) use self::decide::decide_as_operator;
pub use self::model::{
    Change, ChangeStatus, Check, Decision, Kind, SlotValue, Target, TargetStatus, TimerFound, Undo,
};
pub use self::propose::{fresh_id, propose, propose_as};
pub use self::save::{propose_save, propose_save_as};

use self::decide::*;
use self::diff::DiffLine;
use self::platform::{Checkpoint, Cli, Exchange, Platform};
use self::propose::*;
use self::record::*;
use self::risk::Assessment;
use self::rollback::{as_it_was, read_back_as, read_back_when_due, rollback_hint, When};
#[cfg(test)]
use self::rollback::{read_back, still_pending_deadline, Reading};
use self::run::*;
use self::wire::{Trail, Wire};
use super::{ledger, redact, show, tools, Host, Raw};
use crate::commands::{open_project, AppState};
use crate::db;
use crate::vault_commands::db_err;

type CmdResult<T> = Result<T, String>;

/// The app setting for how long a proposal waits, in minutes.
pub const TIMEOUT_SETTING: &str = "aiProposalTimeoutMinutes";
pub const DEFAULT_TIMEOUT_MIN: i64 = 10;
pub const MAX_TIMEOUT_MIN: i64 = 60;
/// How long one of a change's commands may take. The whole configuration of
/// an overloaded firewall takes minutes; under a device's timer its own
/// allowances are shorter.
const COMMAND: Duration = Duration::from_secs(600);
const CONNECT: Duration = Duration::from_secs(10);
/// A login outside a device's timer, to its first prompt. Under the timer
/// it is [`safety::LOGIN_MS`], which the timer is sized for.
const SIGN_IN: Duration = Duration::from_secs(300);

pub const EVENT: &str = "corelens://change";

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// What a device that is still waiting is refused with.
const HELD: &str = "waiting for its timer or for your decision";

/// Refuses `address` while a change of another id has a device there that
/// is still waiting ([`Target::waiting`]). Read from the record, so it
/// holds after Corelens is opened again. A device waiting there on another
/// port holds it as well: the two can be one box that answers on both, and
/// whether they are cannot be told from here, so the sentence says which
/// port the other is on.
fn not_held(
    state: &AppState,
    device: &str,
    address: &str,
    port: u16,
    except: Option<&str>,
) -> Result<(), String> {
    let waiting = {
        let conn = state.db.lock().map_err(db_err)?;
        store::waiting_at(&conn, address).map_err(db_err)?
    };
    match waiting.iter().find(|c| Some(c.id.as_str()) != except) {
        None => Ok(()),
        Some(c) => {
            let at = crate::device_port::place(address, port);
            let there: Vec<u16> = c
                .targets
                .iter()
                .filter(|t| t.address == address && t.waiting())
                .map(|t| t.port)
                .collect();
            let on = match there.first() {
                Some(p) if !there.contains(&port) => {
                    format!("at the same address on port {p}, which may be the same device,")
                }
                _ => "on it".to_string(),
            };
            Err(format!("{device} ({at}) takes no other change or save yet: change {} {on} is {HELD}. Nothing was sent to the device. Read it now, or a rollback planned on that change and approved, settles it; then ask again.", c.id))
        }
    }
}

/// Reads the platform's confirm-timer status in the session about to write.
/// Where a change is waiting on that timer, says so: a commit or a confirm
/// sent now would confirm it, and a save would write it to the
/// configuration the device starts with. Read only; nothing where the
/// platform has no such read or the answer says neither.
async fn confirm_waiting(cli: &mut Cli<'_, '_>, platform: Platform) -> Option<String> {
    // An IOS XR trial commit belongs to the configuration session that made
    // it, and its commit list does not say one waits: a session open
    // beside the push, or a list that cannot be read, is taken as one.
    if platform == Platform::CiscoIosXr {
        let listed = cli
            .run(platform::XR_SESSIONS)
            .await
            .map_err(|e| format!("`{}` could not be read ({e})", platform::XR_SESSIONS))
            .and_then(|out| platform::xr_sessions(&out));
        return match listed {
            Ok(0) => None,
            Ok(n) => Some(format!("`{}` lists {} open on the device, and a trial commit made in one waits until that session confirms it or leaves", platform::XR_SESSIONS, counted(n, "configuration session", "configuration sessions"))),
            Err(why) => Some(format!("whether a trial commit waits in another configuration session could not be told: {why}")),
        };
    }
    let command = platform.timer_status_command()?;
    let out = cli.run(command).await.ok()?;
    (platform::timer_pending(platform, &out) == Some(true)).then(|| format!("`{command}` shows a change waiting on the device's confirm timer that no change in Corelens's record is waiting on"))
}

/// Whether the running configuration read now (`now`) differs from the one
/// read for the proposal. Asked of that read, secrets and all, while this
/// run still holds it: a secret changed by someone else since is a change
/// too, and the record's copy cannot show one. Without it, of the record's
/// copy, and a copy that was withheld whole can show nothing.
fn moved_since_proposal(
    host: &Host<'_>,
    id: &str,
    t: &Target,
    now: &str,
    secrets: &redact::Secrets,
) -> bool {
    match host.changes.and_then(|h| h.before(id, t.seq)) {
        Some(read) => !diff::line_diff(&read, now).is_empty(),
        None => {
            t.snapshot == redact::WITHHELD
                || !diff::line_diff(&t.snapshot, &gate(now, secrets)).is_empty()
        }
    }
}

/// The proposals waiting for a decision, and a lock per device so two
/// changes never reach the same device at once.
#[derive(Default)]
pub struct ChangeHub {
    /// The investigations waiting for the engineer's approval.
    pub investigations: super::investigations::Waits,
    /// The discovery runs the AI proposed, waiting for the engineer.
    pub discoveries: super::discovery::Waits,
    /// The Meraki live-tool runs the AI asked for, waiting for the engineer.
    pub meraki_live: super::meraki_tools::Waits,
    /// What an assistant asked the window to draw, until the window says
    /// what it drew.
    pub diagrams: super::diagram::Waits,
    waiting: Mutex<HashMap<String, oneshot::Sender<Decision>>>,
    devices: tokio::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Woken whenever a change moves, for `get_change_status`.
    moved: Notify,
    /// How many approved changes of each project are being carried out on
    /// their devices at this moment.
    pushing: Mutex<HashMap<String, usize>>,
    /// The running configuration read for each device of a proposal, whole,
    /// newest last. The record keeps it with its secrets taken out, and two
    /// configurations that differ only in a secret are the same text there:
    /// "has it moved since the proposal?" and "is it back?" are asked of
    /// this instead. It is never written anywhere and is gone when the
    /// application closes; without it those questions are answered from the
    /// record, which says when it cannot tell.
    before: Mutex<Vec<((String, u32), String)>>,
    /// What the engineer set or confirmed in the dialog for the ticket,
    /// class and window of a change, taken by the proposal when it is
    /// approved. They are read by nothing that approves.
    requests: Mutex<HashMap<String, record::Edit>>,
    /// The devices a timer read-back was asked for, by change and `seq`,
    /// newest last: what a test asks of the branches that ask for one.
    #[cfg(test)]
    read_backs: Mutex<Vec<(String, u32)>>,
    /// The saves offered after a rollback, by device and reason: what a
    /// test asks of a rollback of a change that had been saved.
    #[cfg(test)]
    pub(crate) saves_offered: Mutex<Vec<(String, String)>>,
}

/// How many devices' configurations are kept in memory at once.
const KEPT_BEFORE: usize = 64;

/// Held from a change's approval to the end of its last device: while it
/// is, whoever asked for the change is not to be cut short. A push ended in
/// the middle leaves some of its lines on the device, with no verification,
/// no rollback and a record that says it is still running.
pub struct Pushing<'a> {
    hub: &'a ChangeHub,
    project: String,
}

impl Drop for Pushing<'_> {
    fn drop(&mut self) {
        if let Ok(mut pushing) = self.hub.pushing.lock() {
            match pushing.get_mut(&self.project) {
                Some(n) if *n > 1 => *n -= 1,
                _ => {
                    pushing.remove(&self.project);
                }
            }
        }
        self.hub.moved.notify_waiters();
    }
}

impl ChangeHub {
    fn edit_request(&self, id: &str, edit: record::Edit) {
        if let Ok(mut r) = self.requests.lock() {
            r.insert(id.to_string(), edit);
        }
    }

    fn take_request(&self, id: &str) -> Option<record::Edit> {
        self.requests.lock().ok().and_then(|mut r| r.remove(id))
    }

    fn keep_before(&self, id: &str, seq: u32, running: String) {
        if let Ok(mut kept) = self.before.lock() {
            kept.retain(|(k, _)| !(k.0 == id && k.1 == seq));
            if kept.len() >= KEPT_BEFORE {
                kept.remove(0);
            }
            kept.push(((id.to_string(), seq), running));
        }
    }

    /// The configuration read for a device's proposal, with its secrets,
    /// while this run of the application still holds it.
    fn before(&self, id: &str, seq: u32) -> Option<String> {
        self.before
            .lock()
            .ok()?
            .iter()
            .find(|(k, _)| k.0 == id && k.1 == seq)
            .map(|(_, r)| r.clone())
    }

    /// Whether a timer read-back was asked for this device of a change.
    /// Asking is all it shows: [`read_back_when_due`] is what then runs.
    #[cfg(test)]
    pub(crate) fn read_back_scheduled(&self, id: &str, seq: u32) -> bool {
        self.read_backs
            .lock()
            .map(|due| due.iter().any(|(i, s)| i == id && *s == seq))
            .unwrap_or(false)
    }

    async fn device_lock(&self, address: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut map = self.devices.lock().await;
        Arc::clone(map.entry(address.to_string()).or_default())
    }

    /// Hands a decision to the call waiting for it.
    pub fn decide(&self, id: &str, decision: Decision) -> Result<(), String> {
        let tx = self
            .waiting
            .lock()
            .map_err(|_| "busy")?
            .remove(id)
            .ok_or("That proposal is no longer waiting for a decision.")?;
        tx.send(decision)
            .map_err(|_| "That proposal is no longer waiting for a decision.".to_string())
    }

    /// Whether a proposal waits for a decision.
    pub fn is_waiting(&self, id: &str) -> bool {
        self.waiting
            .lock()
            .map(|w| w.contains_key(id))
            .unwrap_or(false)
    }

    /// Says an approved change of `project` is being carried out, for as
    /// long as what comes back is kept.
    pub fn pushing(&self, project: &str) -> Pushing<'_> {
        if let Ok(mut pushing) = self.pushing.lock() {
            *pushing.entry(project.to_string()).or_default() += 1;
        }
        Pushing {
            hub: self,
            project: project.to_string(),
        }
    }

    /// Whether an approved change of `project` is on its way to a device.
    pub fn is_pushing(&self, project: &str) -> bool {
        self.pushing
            .lock()
            .map(|p| p.contains_key(project))
            .unwrap_or(false)
    }

    /// How many approved changes, of any project, are being carried out
    /// on their devices at this moment.
    pub fn pushing_now(&self) -> usize {
        self.pushing.lock().map(|p| p.values().sum()).unwrap_or(0)
    }

    /// Comes back once no approved change of `project` is being carried out.
    pub async fn pushed(&self, project: &str) {
        while self.is_pushing(project) {
            // Looked at again every quarter of a second as well: a wake-up
            // between the look and the wait is not waited for.
            let _ = tokio::time::timeout(Duration::from_millis(250), self.moved.notified()).await;
        }
    }
}

/// Withdraws a proposal whose call went away before a decision (the
/// chat's Stop): it is closed and the dialog for it disappears.
struct Waiting<'a, 'h> {
    hub: &'a ChangeHub,
    id: String,
    armed: bool,
    host: &'a Host<'h>,
}

impl Drop for Waiting<'_, '_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        if let Ok(mut w) = self.hub.waiting.lock() {
            w.remove(&self.id);
        }
        let state = self.host.state;
        let loaded = state
            .db
            .lock()
            .ok()
            .and_then(|c| store::get(&c, &self.id).ok().flatten());
        if let Some(mut c) = loaded {
            if c.status == ChangeStatus::Pending {
                c.status = ChangeStatus::Withdrawn;
                c.decided_by = "withdrawn".into();
                c.decided_ms = Some(now_ms());
                c.note = "The request was stopped before a decision.".into();
                for t in &mut c.targets {
                    t.status = TargetStatus::Denied;
                }
                record(self.host, &c);
                let secrets = super::vault_secrets(self.host.state);
                note_decision_logged(self.host, &c, &[], &[], &secrets);
            }
        }
    }
}

/// Whether a device's change is held only because nothing of Corelens's own
/// could be planned or compared for it: every line took effect, no check
/// failed and no timer of the device takes it back.
pub(crate) fn held_unchecked(t: &Target) -> bool {
    run::held_unchecked(t)
}

/// Stores a change and tells the page.
fn record(host: &Host<'_>, c: &Change) {
    if let Ok(conn) = host.state.db.lock() {
        let _ = store::put(&conn, c);
    }
    (host.emit_change)(c);
    if let Some(hub) = host.changes {
        hub.moved.notify_waiters();
    }
}

fn gate(text: &str, secrets: &redact::Secrets) -> String {
    redact::gate(text, secrets).unwrap_or_else(|_| redact::WITHHELD.to_string())
}

/// Exchanges with a device, their commands gated together as lines typed
/// one at a time, so a key typed across them is found in each, and each
/// reply without its command where the gate took something out of it.
fn gate_exchanges(ex: Vec<Exchange>, secrets: &redact::Secrets) -> Vec<Exchange> {
    let commands: Vec<&str> = ex.iter().map(|e| e.command.as_str()).collect();
    let shown = gate_lines(&commands, secrets);
    ex.into_iter()
        .zip(shown)
        .map(|(e, command)| Exchange {
            output: gate(
                &wire::without_typed(&e.output, &e.command, &command),
                secrets,
            ),
            command,
        })
        .collect()
}

/// One configuration line through the gate; a line that cannot be made
/// safe is the mark alone, not the withheld notice.
fn gate_line(line: &str, secrets: &redact::Secrets) -> String {
    redact::gate(line, secrets).unwrap_or_else(|_| redact::MARK.to_string())
}

/// Lines typed one at a time through the gate together
/// ([`redact::gate_lines`]); a line that cannot be made safe is the mark
/// alone.
fn gate_lines<S: AsRef<str>>(lines: &[S], secrets: &redact::Secrets) -> Vec<String> {
    redact::gate_lines(lines, secrets)
        .into_iter()
        .map(|l| l.unwrap_or_else(|_| redact::MARK.to_string()))
        .collect()
}

/// A line of a change as its record shows it: the shown line in the same
/// place where it is one of the change's lines as typed.
fn shown_line(typed: &[String], shown: &[String], line: &str, secrets: &redact::Secrets) -> String {
    match typed.iter().position(|c| c == line) {
        Some(k) if typed.len() == shown.len() => shown[k].clone(),
        _ => gate_line(line, secrets),
    }
}

/// Appends a record of change `c` to its project's chain. An error means
/// nothing was appended.
fn note(
    host: &Host<'_>,
    c: &Change,
    kind: &str,
    actor: &str,
    mut body: Value,
    secrets: &redact::Secrets,
) -> Result<(), String> {
    body["change"] = json!(c.id);
    ledger::note(
        host.state,
        secrets,
        c.project_id.as_deref(),
        kind,
        actor,
        body,
    )
    .map(|_| ())
}

/// [`note`] where a failure stops nothing; it is written to the log.
fn note_logged(
    host: &Host<'_>,
    c: &Change,
    kind: &str,
    actor: &str,
    body: Value,
    secrets: &redact::Secrets,
) {
    if let Err(e) = note(host, c, kind, actor, body, secrets) {
        crate::applog::warn("ledger", &format!("change {}: {e}", c.id));
    }
}

/// The decision on a change as it stands in `c`: who made it, and for the
/// engineer the account this computer is signed in to and the devices
/// approved with their name typed.
fn note_decision(
    host: &Host<'_>,
    c: &Change,
    approved: &[u32],
    typed: &[u32],
    secrets: &redact::Secrets,
) -> Result<(), String> {
    let denied: Vec<u32> = c
        .targets
        .iter()
        .map(|t| t.seq)
        .filter(|s| !approved.contains(s))
        .collect();
    let mut body = json!({ "decidedBy": c.decided_by, "approved": approved, "denied": denied, "typed": typed, "note": c.note, "request": c.request });
    if !approved.is_empty() {
        if let Some(name) = crate::policy::take_approver(&c.id) {
            body["secondApprover"] = json!(name);
        }
    }
    let actor = if c.decided_by == "operator" {
        body["osAccount"] = json!(ledger::os_account());
        ledger::ENGINEER
    } else {
        ledger::CORELENS
    };
    note(host, c, "change.decision", actor, body, secrets)?;
    sign_ledger(host, c, "decision");
    Ok(())
}

/// A signed checkpoint of the change's ledger chain (not of a device). A
/// failure stops nothing: it is logged, and while the vault is locked the
/// chain says it is owed.
fn sign_ledger(host: &Host<'_>, c: &Change, reason: &str) {
    if let Some(project) = c.project_id.as_deref() {
        super::ledger_sign::checkpoint_logged(host.state, &ledger::project_chain(project), reason);
    }
}

fn note_decision_logged(
    host: &Host<'_>,
    c: &Change,
    approved: &[u32],
    typed: &[u32],
    secrets: &redact::Secrets,
) {
    if let Err(e) = note_decision(host, c, approved, typed, secrets) {
        crate::applog::warn("ledger", &format!("change {}: {e}", c.id));
    }
}

/// What the dialog shows the engineer for a change, as the ledger keeps it.
fn shown(c: &Change) -> Value {
    let targets: Vec<Value> = c
        .targets
        .iter()
        .map(|t| {
            json!({
                "seq": t.seq,
                "device": t.device,
                "address": t.address,
                "port": t.port,
                "platform": t.platform_name,
                "commands": t.commands,
                "touchesSecret": t.touches_secret,
                "verifyCommands": t.verify_commands,
                "risk": format!("{:?}", t.assessment.class),
                "summary": t.assessment.summary,
                "hardBlocks": t.assessment.hard_blocks.iter().map(|h| json!({ "command": h.command, "risk": h.risk })).collect::<Vec<_>>(),
                "predicted": diff::render(&t.predicted),
                "predictedIsModel": t.predicted_is_model,
                "rollbackPlan": t.rollback_plan,
                "timer": t.timer,
                "mechanism": t.mechanism,
                "alsoUndoes": diff::render(&t.also_undoes),
                "blastRadius": t.blast_radius,
                "undo": t.undo,
                "secretSlots": t.secret_slots,
                "configBeforeSha256": record::read_sha256(&t.snapshot),
            })
        })
        .collect();
    json!({ "kind": c.kind, "parent": c.parent, "reason": c.reason, "deadlineMs": c.deadline_ms, "request": c.request, "targets": targets })
}

/// Where one device of a change ended, as the ledger keeps it.
fn note_device(host: &Host<'_>, c: &Change, i: usize, kind: &str, secrets: &redact::Secrets) {
    let t = &c.targets[i];
    note_logged(
        host,
        c,
        kind,
        ledger::CORELENS,
        json!({ "seq": t.seq, "device": t.device, "address": t.address, "port": t.port, "status": t.status, "message": t.message }),
        secrets,
    );
}

fn say_unrecorded(t: &mut Target, failures: &[String]) {
    if let Some(first) = failures.first() {
        t.message = format!("{} The ledger could not record {} with the device ({first}); what was under way went on, since stopping half way would leave the device worse off.", t.message, counted(failures.len(), "exchange", "exchanges"));
    }
}

pub(crate) fn timeout_minutes(state: &AppState) -> i64 {
    state
        .db
        .lock()
        .ok()
        .and_then(|c| db::all_settings(&c).ok())
        .and_then(|s| s.get(TIMEOUT_SETTING).and_then(|v| v.parse::<i64>().ok()))
        .unwrap_or(DEFAULT_TIMEOUT_MIN)
        .clamp(1, MAX_TIMEOUT_MIN)
}

/// How long a proposal waits, in milliseconds. A test can make it short.
fn timeout_ms(state: &AppState) -> i64 {
    #[cfg(test)]
    if let Some(ms) = state
        .db
        .lock()
        .ok()
        .and_then(|c| db::all_settings(&c).ok())
        .and_then(|s| {
            s.get("testProposalTimeoutMs")
                .and_then(|v| v.parse::<i64>().ok())
        })
    {
        return ms;
    }
    timeout_minutes(state) * 60_000
}

fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_string()
}

/// A decision that could not be recorded: the change is closed with
/// nothing sent, and says why.
fn refuse_unrecorded(host: &Host<'_>, change: &mut Change, approved: &[u32], why: &str) {
    change.status = ChangeStatus::Failed;
    change.note = format!("Approved, but nothing was sent: {why}. Nothing is written to a device before its decision is recorded.");
    for t in &mut change.targets {
        if approved.contains(&t.seq) {
            t.status = TargetStatus::PushFailed;
            t.message = "Nothing was changed: the decision could not be recorded.".into();
        } else {
            t.status = TargetStatus::Denied;
        }
    }
    record(host, change);
    crate::applog::warn(
        "change",
        &format!(
            "change {}: approved, not run: the decision could not be recorded",
            change.id
        ),
    );
}

/// Where a change ended, as the ledger keeps it.
fn note_finished(host: &Host<'_>, c: &Change, secrets: &redact::Secrets) {
    let targets: Vec<Value> = c
        .targets
        .iter()
        .map(|t| json!({ "seq": t.seq, "device": t.device, "status": t.status, "message": t.message, "actualDiff": diff::render(&t.actual), "configAfterSha256": record::read_sha256(&t.after), "confirmByMs": t.confirm_by_ms }))
        .collect();
    note_logged(
        host,
        c,
        "change.finished",
        ledger::CORELENS,
        json!({ "status": c.status.as_str(), "note": c.note, "targets": targets }),
        secrets,
    );
    sign_ledger(host, c, "final state");
}

/// How long after a device's confirm timer is due it is read back, so
/// that the device has finished rolling back by then.
const READ_BACK_GRACE_MS: i64 = safety::READ_BACK_GRACE_MS;

/// What the credential-use log says a login was for.
const CHANGE_USE: &str = "AI change (approved in Corelens)";
const READ_BACK_USE: &str = "AI change: read back after its confirm timer";

/// `get_change_status`, of a change of `project_id` only: an id kept from
/// another project, whose workspace may keep assistants out or be local
/// only, finds nothing here.
pub async fn status(host: &Host<'_>, project_id: &str, arguments: &Value) -> Raw {
    let mut raw = Raw {
        result: Err(String::new()),
        device: String::new(),
        address: String::new(),
        command: String::new(),
    };
    let args: StatusArgs = match tools::args("get_change_status", arguments) {
        Ok(a) => a,
        Err(e) => {
            raw.result = Err(e);
            return raw;
        }
    };
    let load = || {
        host.state
            .db
            .lock()
            .ok()
            .and_then(|c| store::get(&c, &args.change_id).ok().flatten())
            .filter(|c| c.project_id.as_deref() == Some(project_id))
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(50);
    loop {
        let Some(c) = load() else {
            raw.result = Err(format!(
                "There is no change {} in this project.",
                args.change_id
            ));
            return raw;
        };
        let open = c.status.open();
        if !open || tokio::time::Instant::now() >= deadline {
            raw.device = c
                .targets
                .iter()
                .map(|t| t.device.clone())
                .collect::<Vec<_>>()
                .join(", ");
            raw.result = Ok(summary(&c));
            return raw;
        }
        match host.changes {
            Some(hub) => {
                let _ = tokio::time::timeout_at(deadline, hub.moved.notified()).await;
            }
            None => tokio::time::sleep(Duration::from_secs(1)).await,
        }
    }
}

// --- The commands the page sends. None of them is a tool. ---

/// The open project's changes, newest first.
#[tauri::command(async)]
pub fn change_list(state: State<'_, AppState>, limit: Option<i64>) -> CmdResult<Vec<Change>> {
    let Some(project) = open_project(&state) else {
        return Ok(Vec::new());
    };
    let conn = state.db.lock().map_err(db_err)?;
    store::list(&conn, Some(&project), limit.unwrap_or(200).clamp(1, 2000)).map_err(db_err)
}

/// [`decide_as_operator`] with the ticket, class and window the engineer
/// set or confirmed. They are checked for their form and kept with the
/// decision; nothing about the approval, the names typed or the devices
/// depends on them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn decide_with_request(
    state: &AppState,
    hub: &ChangeHub,
    id: &str,
    approve: Vec<u32>,
    typed: &[String],
    note: Option<String>,
    request: Option<record::Edit>,
    extras: decide::Extras,
) -> CmdResult<()> {
    if let Some(r) = &request {
        r.check()?;
    }
    if approve.is_empty() {
        return hub.decide(id, Decision::Deny(note.unwrap_or_default()));
    }
    let found = {
        let conn = state.db.lock().map_err(db_err)?;
        store::get(&conn, id).map_err(db_err)?
    };
    // A denial is always taken; an approval applies a change, except a
    // rollback, which puts back one already applied.
    if found.as_ref().map(|c| c.kind) != Some(Kind::Rollback) {
        crate::licence::permit(state, crate::licence::Action::Change)?;
    }
    let change = found.ok_or("There is no such proposal.")?;
    // Approved only from the project it was proposed in.
    if change.project_id.is_none() || change.project_id != open_project(state) {
        return Err("That proposal belongs to a project other than the one that is open.".into());
    }
    if change.status != ChangeStatus::Pending || !hub.is_waiting(id) {
        return Err("That proposal is no longer waiting for a decision.".into());
    }
    check_confirmations(&change, &approve, typed)?;
    check_extras(&change, &approve, &extras)?;
    // A second person's name, where an administrator's policy asks for
    // one; kept for the decision's record.
    crate::policy::second_approver(
        id,
        request.as_ref().map(|r| r.approver.as_str()),
        &ledger::os_account(),
    )?;
    let named: Vec<u32> = approve
        .iter()
        .enumerate()
        .filter(|(n, seq)| {
            change
                .targets
                .iter()
                .find(|t| t.seq == **seq)
                .is_some_and(|t| typed.get(*n).map(|s| s.trim()) == Some(t.device.as_str()))
        })
        .map(|(_, seq)| *seq)
        .collect();
    if let Some(r) = request {
        hub.edit_request(id, r);
    }
    let decided = hub.decide(
        id,
        Decision::Approve {
            seqs: approve,
            typed: named,
            values: extras.values,
            accepted: extras.accepted,
        },
    );
    if decided.is_err() {
        hub.take_request(id);
        crate::policy::take_approver(id);
    }
    decided
}

/// Plan rollback, clicked on one device of a change: plans a rollback of
/// it and returns that proposal, which waits for the engineer's decision
/// like any other and is carried out only once approved. It reads nothing
/// and sends nothing. Never refused for the licence, nor is approving it:
/// it puts back a change already applied.
#[tauri::command]
pub async fn change_plan_rollback(app: AppHandle, id: String, seq: u32) -> CmdResult<Change> {
    let state = app.state::<AppState>();
    let hub = app.state::<ChangeHub>();
    let emit = |c: &Change| {
        let _ = app.emit(EVENT, c);
    };
    let noop = |_: &super::Activity| {};
    let host = Host {
        state: state.inner(),
        templates: None,
        ssh_port: 22,
        emit: &noop,
        changes: Some(hub.inner()),
        emit_change: &emit,
        source: super::Source::Operator,
        app: Some(app.clone()),
    };
    plan_rollback_as_operator(&host, &id, seq)
}

/// The engineer's Plan rollback, checked as [`decide_as_operator`] checks
/// a decision: planned only from the project the change was made in, so a
/// rollback is never planned for a change the window is not showing.
pub(crate) fn plan_rollback_as_operator(host: &Host<'_>, id: &str, seq: u32) -> CmdResult<Change> {
    let parent = {
        let conn = host.state.db.lock().map_err(db_err)?;
        store::get(&conn, id)
            .map_err(db_err)?
            .ok_or("There is no such change.")?
    };
    if parent.project_id.is_none() || parent.project_id != open_project(host.state) {
        return Err("That change belongs to a project other than the one that is open.".into());
    }
    rollback::raise(host, rollback::Ask::clicked(id, seq))
}

/// The open project's change record, as Markdown or CSV.
#[tauri::command(async)]
pub fn change_export(
    state: State<'_, AppState>,
    format: String,
    id: Option<String>,
) -> CmdResult<String> {
    crate::licence::permit(&state, crate::licence::Action::Export)?;
    let project = open_project(&state).ok_or("Open the project whose changes you want first.")?;
    super::ledger_sign::checkpoint_logged(&state, &ledger::project_chain(&project), "export");
    let secrets = super::vault_secrets(&state);
    let conn = state.db.lock().map_err(db_err)?;
    let name = db::load_project(&conn, &project)
        .map_err(db_err)?
        .map(|p| p.meta.name)
        .unwrap_or_default();
    let mut all = store::list(&conn, Some(&project), 100_000).map_err(db_err)?;
    if let Some(id) = id {
        all.retain(|c| c.id == id);
    }
    all.reverse();
    let all: Vec<Change> = all.into_iter().map(|c| for_export(c, &secrets)).collect();
    match format.as_str() {
        "md" => Ok(export_md(&name, &all)),
        "csv" => Ok(export_csv(&all)),
        _ => Err("The format is md or csv.".into()),
    }
}

fn when(ms: i64) -> String {
    super::audit_time(ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_inside_a_change_is_refused_with_where_to_ask() {
        for line in [
            "write memory",
            "wr",
            "copy running-config startup-config",
            "copy run start",
        ] {
            let e = normalise(Platform::CiscoIos, &[line.to_string()]).unwrap_err();
            assert!(e.contains("propose_save_config"), "{line}: {e}");
        }
        assert!(normalise(Platform::CiscoIos, &["do show run".into()]).is_err());
        assert!(normalise(Platform::CiscoIos, &["do\tshow run".into()]).is_err());
        assert!(normalise(Platform::CiscoIos, &["  do   reload".into()]).is_err());
    }

    /// Removing a key asks the device to confirm before it goes, a question
    /// Corelens never answers: such a line is refused at proposal, before
    /// anything is dialled, rather than left waiting on the device.
    #[test]
    fn a_line_that_removes_a_key_is_refused_at_proposal() {
        for platform in [Platform::CiscoIos, Platform::CiscoAsa, Platform::CiscoNxOs] {
            for line in [
                "crypto key zeroize rsa LAB-SSH-KEY",
                "crypto key zeroize",
                "crypto key zer rsa LAB-SSH-KEY",
                "cry key zeroi",
                "crypto  KEY  zer",
            ] {
                let e = normalise(platform, &[line.to_string()]).unwrap_err();
                assert!(
                    e.contains("asks") && e.contains("by hand"),
                    "{platform:?} {line}: {e}"
                );
            }
        }
        assert!(normalise(
            Platform::CiscoIos,
            &["crypto key generate rsa general-keys label LAB-SSH-KEY modulus 2048".into()]
        )
        .is_ok());
    }

    /// IOS XR takes a command by any prefix only it begins with, so an
    /// abbreviated commit, abort, run or rollback is refused at proposal
    /// and never typed; configuration words that merely begin alike are not.
    #[test]
    fn an_abbreviated_ios_xr_command_that_is_no_configuration_is_refused() {
        for line in [
            "commi",
            "commi best-effort",
            "ab",
            "abo",
            "ru ls",
            "confi",
            "rol configuration last 1",
            "sav configuration disk0:/x",
            "del /noprompt disk0:x",
            "relo",
        ] {
            let e = normalise(
                Platform::CiscoIosXr,
                &["interface Gi0/0/0/1".into(), line.to_string()],
            )
            .unwrap_err();
            assert!(e.contains("not a configuration line"), "{line}: {e}");
        }
        // A `?` is help to the line editor, which then runs what is left.
        for platform in [
            Platform::CiscoIosXr,
            Platform::CiscoIos,
            Platform::Junos,
            Platform::AristaEos,
            Platform::FortiOs,
            Platform::PanOs,
        ] {
            for line in ["commi?", "ab?", "ru? ls", "description why?"] {
                let e = normalise(platform, &[line.to_string()]).unwrap_err();
                assert!(e.contains("help"), "{platform:?} {line}: {e}");
            }
        }
        for line in [
            "end-policy",
            "community-set LAB",
            "router ospf 1",
            "logging 192.0.2.10",
            "domain name example.net",
        ] {
            assert!(
                normalise(Platform::CiscoIosXr, &[line.to_string()]).is_ok(),
                "{line}"
            );
        }
    }

    // A device types each line through its line editor: a carriage return
    // inside a line ends it there, Ctrl-U clears what came before it, a
    // backspace takes back a letter. The checks and the dialog judged the
    // text, and the device would enter what was left after editing it.
    #[test]
    fn a_line_the_device_would_split_or_edit_is_refused() {
        let erased = format!(
            " description LAB{}shutdown",
            "\u{8}".repeat(" description LAB".len())
        );
        for line in [
            " description LAB-PORT\rdo write memory",
            " description LAB-PORT\u{15}do write memory",
            erased.as_str(),
            "\tdescription LAB-PORT",
            // Two bytes, the second Ctrl-U where a line keeps seven bits.
            " description \u{d5}do write memory",
        ] {
            let e = normalise(
                Platform::CiscoIos,
                &["interface Gi1/0/24".into(), line.into()],
            )
            .expect_err(&format!("{line:?}"));
            assert!(
                e.contains("was refused") && e.contains("printable ASCII"),
                "{line:?}: {e}"
            );
            assert!(
                e.chars().all(|c| (' '..='~').contains(&c)),
                "the refusal names the character rather than carrying it: {e:?}"
            );
        }
        // Lines parted by a newline, with or without a carriage return before it, are still lines.
        let out = normalise(
            Platform::CiscoIos,
            &["interface Gi1/0/24\r\n description X\r\n".into()],
        )
        .unwrap();
        assert_eq!(out, ["interface Gi1/0/24", " description X"]);
    }

    #[test]
    fn the_framing_is_left_out_and_a_multi_line_entry_is_split() {
        let out = normalise(
            Platform::CiscoIos,
            &[
                "configure terminal".into(),
                "interface Gi1/0/24\n description X".into(),
                "end".into(),
            ],
        )
        .unwrap();
        assert_eq!(out, ["interface Gi1/0/24", " description X"]);
        assert!(normalise(Platform::CiscoIos, &["conf t".into(), "end".into()]).is_err());
    }

    // ASA prints a key it keeps as `*****`. A line copied from its
    // running configuration would set the key to those five asterisks, the
    // dialog shows the value redacted, and the read afterwards matches the
    // mask, so the line has to be refused before it is proposed.
    #[test]
    fn an_asa_line_holding_the_mask_is_refused() {
        for line in [
            " ikev1 pre-shared-key *****",
            "aaa-server LAB (inside) host 192.0.2.5\n key *****",
            "no snmp-server host inside 192.0.2.9 community *****",
        ] {
            let e = normalise(
                Platform::CiscoAsa,
                &[
                    "tunnel-group 198.51.100.7 ipsec-attributes".into(),
                    line.into(),
                ],
            )
            .expect_err(line);
            assert!(
                e.contains("*****") && e.contains("was refused"),
                "{line}: {e}"
            );
        }
        assert!(normalise(
            Platform::CiscoAsa,
            &[
                "tunnel-group 198.51.100.7 ipsec-attributes".into(),
                " ikev1 pre-shared-key fixture-not-a-key".into()
            ]
        )
        .is_ok());
    }

    // ASA, EOS and NX-OS run privileged commands from configuration mode
    // as they are: a save, a merge of another configuration, a copy over
    // a file or a reload typed as a configuration line would get past the
    // separate approval a save needs and every check of what a change
    // writes.
    #[test]
    fn an_exec_command_typed_in_configuration_mode_is_refused() {
        let exec = [
            "copy /noconfirm running-config startup-config",
            "copy running-config disk0:/x.cfg",
            "cop run start",
            "wr memory",
            "wri mem",
            "write net",
            "configure memory",
            "configure net tftp://192.0.2.9/x.cfg",
            "conf replace flash:x",
            "delete /noconfirm disk0:/corelens-x.cfg",
            "erase flash:",
            "format disk0:",
            "rename disk0:/a disk0:/b",
            "reload in 5",
            "more system:running-config",
            "failover exec mate write memory",
            "cluster exec copy run start",
        ];
        for p in [Platform::CiscoAsa, Platform::AristaEos, Platform::CiscoNxOs] {
            for line in exec {
                let e = normalise(p, &[line.to_string()]).expect_err(&format!("{p:?} {line}"));
                assert!(
                    e.contains("is not a configuration line")
                        || e.contains("propose_save_config")
                        || e.contains("not proposed on Arista EOS"),
                    "{p:?} {line}: {e}"
                );
            }
            for line in [
                "interface Ethernet5",
                " description copy of the uplink",
                " delay 10",
                "failover lan unit primary",
                "snmp-server location write-protected room",
            ] {
                assert!(normalise(p, &[line.to_string()]).is_ok(), "{p:?} {line}");
            }
        }
    }

    #[test]
    fn a_csv_cell_never_reads_as_a_formula() {
        assert_eq!(csv_field("=HYPERLINK(\"x\")"), "\"'=HYPERLINK(\"\"x\"\")\"");
    }

    /// The change export writes its cells as every other export does: a
    /// cell that begins with a tab is guarded too, and no carriage return
    /// is left inside a cell to split its row.
    #[test]
    fn a_change_export_cell_is_guarded_as_every_other_export_is() {
        assert_eq!(csv_field("\tshow run"), "'\tshow run");
        assert_eq!(csv_field("-1"), "'-1");
        assert_eq!(csv_field("line one\r\nline two"), "line one line two");
        assert_eq!(csv_field("a\rb\nc"), "a b c");
        assert_eq!(csv_field("a, b"), "\"a, b\"");
        assert_eq!(csv_field("plain"), "plain");
        for cell in [csv_field("x\ry"), csv_field("\r=1+1")] {
            assert!(!cell.contains('\r'), "{cell:?}");
        }
    }

    // Each device a change reaches is logged into and read after the push
    // and before the confirm, under the device's own timer, so the timer
    // frozen at proposal is sized with those logins and reads as well.
    #[test]
    fn a_change_that_reaches_other_devices_gets_a_longer_frozen_timer() {
        let secrets = redact::Secrets::default();
        let running = "hostname R1\narchive\n path flash:corelens-\ninterface GigabitEthernet0/1\n description uplink\n";
        let commands = vec![
            "interface GigabitEthernet0/1".to_string(),
            " shutdown".to_string(),
        ];
        let plan = || {
            checks::plan(
                Platform::CiscoIos,
                "R1",
                "192.0.2.1",
                running,
                &commands,
                &[],
                None,
                &secrets,
            )
        };
        let mut alone = plan();
        let by_itself = size_timer(
            Platform::CiscoIos,
            running,
            commands.len(),
            &mut alone,
            &[],
            &mut [],
        )
        .unwrap()
        .expect("an archive path gives IOS a timer");
        let neighbour = |n: u32| impact_source::Neighbour {
            port: 22,
            id: format!("n{n}"),
            label: format!("R{n}"),
            address: format!("192.0.2.{n}"),
            platform: Platform::CiscoIos,
            planned: checks::plan(
                Platform::CiscoIos,
                &format!("R{n}"),
                &format!("192.0.2.{n}"),
                "hostname R\n",
                &[],
                &[],
                None,
                &secrets,
            ),
        };
        let mut reached = vec![neighbour(2), neighbour(3)];
        let reads: i64 = reached
            .iter_mut()
            .map(|n| n.planned.rate(&[]).iter().sum::<i64>())
            .sum();
        assert!(reads > 0, "each device reached has reads planned");
        let mut with = plan();
        let longer = size_timer(
            Platform::CiscoIos,
            running,
            commands.len(),
            &mut with,
            &[],
            &mut reached,
        )
        .unwrap()
        .expect("a timer");
        assert_eq!(
            longer.estimate_ms,
            by_itself.estimate_ms + 2 * safety::LOGIN_MS + reads,
            "two logins and their reads"
        );
        assert!(
            longer.minutes > by_itself.minutes,
            "{} minutes against {}",
            longer.minutes,
            by_itself.minutes
        );
        assert_eq!(
            with.plan.steps.len(),
            alone.plan.steps.len(),
            "no check of the device itself is given up for them"
        );
        // The record and the dialog read the same frozen number.
        assert_eq!(
            longer.command,
            format!("configure terminal revert timer {}", longer.minutes)
        );
    }

    /// A count and its noun agree in what the dialog and the record say.
    #[test]
    fn every_count_has_its_noun_in_the_form_it_asks_for() {
        for (typed, elsewhere, said) in [
            (
                1,
                0,
                "The 1 configuration line is in the running configuration.",
            ),
            (
                3,
                0,
                "All 3 configuration lines are in the running configuration.",
            ),
            (
                3,
                1,
                "2 of 3 configuration lines are in the running configuration.",
            ),
            (
                3,
                2,
                "1 of 3 configuration lines is in the running configuration.",
            ),
            (
                1,
                1,
                "0 of 1 configuration line are in the running configuration.",
            ),
        ] {
            assert_eq!(run::lines_there(typed, elsewhere), said);
        }
        let path = risk::ManagementPath {
            address: "192.0.2.10".into(),
            ..Default::default()
        };
        let lines = |n: usize| vec!["reload".to_string(); n];
        assert_eq!(
            risk::assess(Platform::CiscoIos, &lines(1), &path).summary,
            "1 line can cut the device off or restart it; type the device's name to approve."
        );
        assert_eq!(
            risk::assess(Platform::CiscoIos, &lines(2), &path).summary,
            "2 lines can cut the device off or restart it; type the device's name to approve."
        );
        let checks = |moved: usize, not_compared: usize| checks::Checks {
            rows: Vec::new(),
            regressions: moved,
            not_compared,
            verdict: checks::Verdict::Regressed,
        };
        for (c, said) in [
            (checks(1, 1), "1 fact moved that this change was not expected to move, and 1 planned check could not be compared fact by fact"),
            (checks(2, 3), "2 facts moved that this change was not expected to move, and 3 planned checks could not be compared fact by fact"),
        ] {
            assert!(checks::held_because(&c).starts_with(said), "{}", checks::held_because(&c));
        }
    }

    /// `minute(s)`, `line(s)`: a noun left open in anything this pipeline
    /// writes, whatever the count.
    #[test]
    fn no_text_of_the_change_pipeline_leaves_a_noun_s_number_open() {
        fn sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                if e.path().is_dir() {
                    sources(&e.path(), out);
                } else if e.path().extension().is_some_and(|x| x == "rs") {
                    out.push(e.path());
                }
            }
        }
        let open = regex::Regex::new(r#"[ }][a-z]+\((?:s|es)\)[ .,:;"]"#).unwrap();
        assert!(open.is_match("a timer of {} minute(s): unless"));
        let mut files = Vec::new();
        sources(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/mcp/changes"),
            &mut files,
        );
        assert!(files.len() > 20);
        let mut found = Vec::new();
        for f in files {
            let text = std::fs::read_to_string(&f).unwrap();
            for (n, line) in text.lines().enumerate() {
                let code = line.trim_start();
                if !code.starts_with("//")
                    && !code.contains("open.is_match(")
                    && open.is_match(line)
                {
                    found.push(format!("{}:{}: {code}", f.display(), n + 1));
                }
            }
        }
        assert!(found.is_empty(), "{}", found.join("\n"));
    }
}
