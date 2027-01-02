//! One approval for a whole job over several devices.
//!
//! The assistant writes the plan from the engineer's own document: every
//! device, step, exact line, check and way back, and where in the document
//! each comes from ([`model`]). The engineer sees all of it on one card and
//! approves it once; the steps then run in order without asking again
//! ([`run`]), each with the state before it, its output and its check kept
//! ([`store`]). What must never be on such a card is refused before it is
//! shown, and what the assistant writes after the approval, to put a failed
//! step right, is held to what was approved ([`rules`]).
//!
//! The job is run in parts of a few steps, each checked before the next,
//! with a document of where it stands ([`parts`]); the engineer chooses on
//! the card whether each part waits for a review.

pub mod certificate;
pub mod fill;
pub mod line;
pub mod model;
pub mod parts;
pub mod rules;
pub mod run;
pub mod store;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::{oneshot, Notify};
use zeroize::Zeroizing;

use self::model::{Plan, PlanStatus, Proposal, Step, StepKind, StepRecord, StepStatus};
use self::run::{as_plan, Typed};
use crate::commands::{open_project, AppState};
use crate::mcp::changes::{platform::Platform, risk, ChangeHub};
use crate::mcp::{self, ledger, redact, tools, Host, Raw, Source};
use crate::vault_commands::db_err;

type CmdResult<T> = Result<T, String>;

pub const EVENT: &str = "corelens://plan";

/// The tools here.
pub const TOOLS: &[&str] = &["propose_plan", "repair_plan", "get_plan"];

/// The engineer's decision on a plan.
pub enum Answer {
    Approve(Typed),
    Deny,
}

/// What a plan needs while it is open and no longer: who waits for its
/// decision, the secrets typed for it, whether it was stopped, the parts
/// that were reviewed. Never written anywhere.
#[derive(Default)]
pub struct PlanHub {
    waiting: Mutex<HashMap<String, oneshot::Sender<Answer>>>,
    typed: Mutex<HashMap<String, Typed>>,
    stop: Mutex<HashSet<String>>,
    reviewed: Mutex<HashMap<String, usize>>,
    busy: Mutex<HashSet<String>>,
    moved: Notify,
}

impl PlanHub {
    /// How many plans are being carried out or taken back at this moment.
    pub fn busy_now(&self) -> usize {
        self.busy.lock().map(|b| b.len()).unwrap_or(0)
    }

    pub fn is_waiting(&self, id: &str) -> bool {
        self.waiting.lock().is_ok_and(|w| w.contains_key(id))
    }

    fn typed(&self, id: &str) -> Typed {
        self.typed
            .lock()
            .ok()
            .and_then(|t| t.get(id).cloned())
            .unwrap_or_default()
    }

    /// Keeps secrets typed for a plan beside those typed for it before.
    fn hold(&self, id: &str, typed: Typed) {
        if let Ok(mut t) = self.typed.lock() {
            t.entry(id.to_string()).or_default().extend(typed);
        }
    }

    /// Drops the secrets typed for a plan that needs them no more.
    fn forget(&self, id: &str) {
        if let Ok(mut t) = self.typed.lock() {
            t.remove(id);
        }
    }

    fn stopped(&self, id: &str) -> bool {
        self.stop.lock().is_ok_and(|mut s| s.remove(id))
    }

    /// Whether a stop is asked for that nothing has acted on yet.
    fn stopping(&self, id: &str) -> bool {
        self.stop.lock().is_ok_and(|s| s.contains(id))
    }

    fn reviewed(&self, id: &str, part: usize) -> bool {
        self.reviewed
            .lock()
            .is_ok_and(|r| r.get(id).is_some_and(|p| *p >= part))
    }

    /// Takes a plan for one caller alone, until what comes back is dropped.
    fn take(&self, id: &str) -> Result<Busy<'_>, String> {
        let mut b = self.busy.lock().map_err(|_| "busy")?;
        // One at a time in the whole application: two plans can be for the
        // same firewall.
        if !b.is_empty() {
            return Err("A plan is being carried out. Wait for it, or stop it, first.".into());
        }
        b.insert(id.to_string());
        Ok(Busy {
            hub: self,
            id: id.to_string(),
        })
    }
}

struct Busy<'a> {
    hub: &'a PlanHub,
    id: String,
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        if let Ok(mut b) = self.hub.busy.lock() {
            b.remove(&self.id);
        }
        self.hub.moved.notify_waiters();
    }
}

/// Stores a plan, tells the page, and keeps where the job stands for the
/// chat to read first.
fn keep(host: &Host<'_>, hub: &PlanHub, p: &Plan) {
    if let Ok(conn) = host.state.db.lock() {
        if let Err(e) = store::put(&conn, p) {
            crate::applog::warn("plan", &format!("plan {} not kept: {e}", p.id));
        }
        if !matches!(p.status, PlanStatus::Pending | PlanStatus::Denied) {
            crate::ai::job::from_plan(&conn, p, mcp::now_ms());
        }
    }
    if let Some(app) = &host.app {
        let _ = app.emit(EVENT, p);
    }
    hub.moved.notify_waiters();
}

fn load(state: &AppState, id: &str) -> CmdResult<Plan> {
    let conn = state.db.lock().map_err(db_err)?;
    let p = store::get(&conn, id)
        .map_err(db_err)?
        .ok_or("There is no such plan.")?;
    drop(conn);
    if open_project(state).as_deref() != Some(p.project_id.as_str()) {
        return Err("That plan belongs to a project other than the one that is open.".into());
    }
    Ok(p)
}

/// What kind of device the project says this is, as far as warning of a
/// line that can cut it off goes. A guess: the change itself asks the
/// device, and is not made where it finds more than the card showed.
fn platform_of(d: &mcp::project::Device) -> Option<Platform> {
    let said = ["vendor", "osVersion", "model", "os"]
        .map(|k| d.field(k).to_ascii_lowercase())
        .join(" ");
    let has = |w: &str| said.contains(w);
    Some(if has("palo") || has("pan-os") {
        Platform::PanOs
    } else if has("forti") {
        Platform::FortiOs
    } else if has("juniper") || has("junos") {
        Platform::Junos
    } else if has("arista") {
        Platform::AristaEos
    } else if has("aruba") || has("aos-cx") {
        Platform::ArubaOsCx
    } else if has("nx-os") || has("nexus") {
        Platform::CiscoNxOs
    } else if has("cisco") && d.field("deviceType") == "firewall" {
        Platform::CiscoAsa
    } else if has("cisco") {
        Platform::CiscoIos
    } else {
        return None;
    })
}

/// The steps as the record holds them, each device found and each line fit
/// to be shown whole.
fn records(
    host: &Host<'_>,
    project_id: &str,
    steps: &[Step],
    earlier: &[Step],
) -> Result<Vec<StepRecord>, String> {
    rules::check(steps, earlier)?;
    let secrets = mcp::vault_secrets(host.state);
    let numbers = parts::parts(steps);
    let all: Vec<&Step> = steps.iter().collect();
    let mut out = Vec::with_capacity(steps.len());
    let mut wrong = Vec::new();
    let mut one = |n: usize, s: &Step| -> Result<(), String> {
        let at = |why: String| format!("step {} ({}): {why}", n + 1, s.title.trim());
        let (device, address) = mcp::device_for(host.state, project_id, &s.device).map_err(at)?;
        // How the server a step goes to is reached, where it goes to one.
        let mut way = None;
        let server = || {
            let server = crate::windows::server_for(
                host,
                project_id,
                &s.device,
                Some(s.login.trim()).filter(|l| !l.is_empty()),
            )?;
            crate::windows::approved_for_a_plan(host.state, &server)?;
            Ok::<_, String>(server)
        };
        if s.kind == StepKind::Windows {
            way = Some(server().map_err(at)?.way());
        }
        // A check is read after the change is made, which is late to learn
        // that Corelens does not send it.
        let mut to_server = s.kind == StepKind::Windows;
        for c in &s.check {
            let powershell = run::reads_powershell(&all, &s.device, c);
            // A read only a Windows server takes is never typed into a
            // network device. It goes to the device as a Windows server,
            // which needs a login saved for one: without it the plan is
            // refused here and not at the check.
            if powershell && !to_server {
                way = Some(
                    server()
                        .map_err(|why| {
                            at(format!(
                                "`{}` is for a Windows server, and {} cannot be read as one: {why}",
                                c.trim(),
                                s.device.trim()
                            ))
                        })?
                        .way(),
                );
            }
            to_server |= powershell;
            let refused = if powershell {
                crate::windows::reads::check(c)
                    .and_then(|()| crate::windows::only_project_servers(host.state, project_id, c))
                    .err()
            } else {
                mcp::show::chat::precheck(&mcp::show::chat::written_out(c)).err()
            };
            if let Some(why) = refused {
                return Err(at(format!(
                    "the check `{}` is not one Corelens reads with: {why}",
                    c.trim()
                )));
            }
        }
        // The card says how a step reaches a Windows server.
        let transport = way
            .filter(|_| to_server)
            .map_or_else(String::new, |w| w.over.name().to_string());
        let ssh_port = way.map_or(0, |w| w.port);
        let lines: Vec<&String> = s.commands.iter().chain(&s.undo).chain(&s.check).collect();
        let shown = redact::gate_lines(&lines, &secrets);
        if let Some((line, _)) = lines
            .iter()
            .zip(&shown)
            .find(|(l, s)| s.as_ref().ok() != Some(**l))
        {
            let first: Vec<&str> = line.split_whitespace().take(4).collect();
            return Err(at(format!("a line (`{} …`) holds a password, a key or a mark Corelens left where it took one out. Write <secret-typed-at-approval:NAME> where the value goes; the engineer types it on the card", first.join(" "))));
        }
        let warnings = match (s.kind, platform_of(&device)) {
            (StepKind::Config, Some(platform)) => {
                risk::assess(
                    platform,
                    &s.commands,
                    &risk::ManagementPath {
                        address: address.clone(),
                        ..Default::default()
                    },
                )
                .hard_blocks
            }
            _ => Vec::new(),
        };
        out.push(StepRecord {
            step: s.clone(),
            status: StepStatus::Pending,
            part_no: numbers[n],
            warnings,
            transport,
            ssh_port,
            recheck: false,
            sent: false,
            repair: false,
            before: String::new(),
            output: String::new(),
            message: String::new(),
            change_id: String::new(),
            started_ms: None,
            ended_ms: None,
        });
        Ok(())
    };
    for (n, s) in steps.iter().enumerate() {
        if let Err(why) = one(n, s) {
            wrong.push(why);
        }
    }
    rules::told_together(wrong)?;
    Ok(out)
}

/// What a call about a plan answers: where it stands and what to do next.
fn told(p: &Plan) -> String {
    let next = match p.status {
        PlanStatus::Done => "Every step ran and passed its check. Give the engineer a short report: each step, pass or fail, and what proved it.",
        PlanStatus::Review => "A part is done and checked. Give the engineer a short summary of it and end your turn: the plan goes on by itself when they press Continue on its card. Do not do its next steps another way.",
        PlanStatus::Stopped => "A step failed and the plan stopped there; nothing after it was sent. Where several failed together they were one change, and none of it may be on the device: the repair then holds the lines of all of them. Find the cause: read the device, and the document's table of what does not work. Then call repair_plan with the steps that put it right. A step of the plan sent again line for line runs at once; one with any other line waits on the plan's card for the engineer, so give all of it in one call. Give only what puts the failed step right: its own check is then read again, and the steps after it run as they stand, so never repeat them. Where the failed step or a later one could no longer pass as it is written (another name, another value), a repair does not do: say what is wrong with the plan and propose a new one for what is left. Where the engineer turned a repair down, do not give the same one again: say what you found and stop.",
        PlanStatus::TakenBack => "The engineer took it back. Do nothing more of it unless they ask.",
        PlanStatus::Denied | PlanStatus::TimedOut => "Nothing was sent. Do not propose the same plan again unless the engineer asks.",
        _ => "Call get_plan to see how far it is.",
    };
    let mut out = parts::state(p);
    for (n, s) in p.steps.iter().enumerate() {
        if s.status == StepStatus::Failed && !s.output.trim().is_empty() {
            out.push_str(&format!(
                "\n## What step {} printed\n{}\n",
                n + 1,
                redact::cut(s.output.trim(), 3_000)
            ));
        }
    }
    format!("{out}\n{next}")
}

pub async fn tool(host: &Host<'_>, project_id: &str, tool: &str, arguments: &Value) -> Raw {
    let result = match host.app.as_ref() {
        Some(app) => {
            let hub = app.state::<PlanHub>();
            answer(host, hub.inner(), project_id, tool, arguments).await
        }
        None => Err("Plans are decided in the Corelens window, which is not open here.".into()),
    };
    Raw {
        result,
        device: String::new(),
        address: String::new(),
        command: String::new(),
    }
}

/// [`tool`], with the hub given.
pub(crate) async fn answer(
    host: &Host<'_>,
    hub: &PlanHub,
    project_id: &str,
    tool: &str,
    arguments: &Value,
) -> Result<String, String> {
    match tool {
        "propose_plan" => Box::pin(propose(host, hub, project_id, arguments)).await,
        "repair_plan" => Box::pin(repair(host, hub, project_id, arguments)).await,
        _ => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Which {
                #[serde(default)]
                plan_id: Option<String>,
            }
            let w: Which = tools::args("get_plan", arguments)?;
            let id = match w.plan_id {
                Some(id) => id,
                None => {
                    let conn = host.state.db.lock().map_err(db_err)?;
                    store::list(&conn, project_id, 1)
                        .map_err(db_err)?
                        .first()
                        .map(|p| p.id.clone())
                        .ok_or("No plan was proposed in this project.")?
                }
            };
            Ok(told(&load(host.state, &id)?))
        }
    }
}

async fn propose(
    host: &Host<'_>,
    hub: &PlanHub,
    project_id: &str,
    arguments: &Value,
) -> Result<String, String> {
    crate::policy::permit_changes()?;
    if !mcp::from_chat(&host.source) {
        return Err(
            "A plan is proposed from the chat in Corelens. Over the bridge, propose each change with propose_config_change."
                .into(),
        );
    }
    let asked: Proposal = tools::args("propose_plan", arguments)?;
    if asked.title.trim().is_empty() || asked.reason.trim().is_empty() {
        return Err("propose_plan: give a title and why.".into());
    }
    let given: Vec<&Step> = asked.steps.iter().collect();
    let steps = records(host, project_id, &asked.steps, &[])
        .and_then(|made| certificate::in_one_go(&given).map(|()| made))
        .map_err(|e| {
            format!("propose_plan: {e}. Nothing was proposed: correct it and call again.")
        })?;
    let minutes = mcp::changes::timeout_minutes(host.state);
    let now = mcp::now_ms();
    let mut p = Plan {
        id: format!("plan-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
        project_id: project_id.to_string(),
        proposer: host.source.describe(),
        title: asked.title.trim().to_string(),
        reason: asked.reason.trim().to_string(),
        status: PlanStatus::Pending,
        created_ms: now,
        // A whole plan takes longer to read than one change.
        deadline_ms: now + minutes.max(30) * 60_000,
        decided_ms: None,
        decided_by: String::new(),
        slots: run::slots(&given),
        steps,
        constraints: asked.constraints,
        decisions: Vec::new(),
        pause: false,
        certificates: BTreeMap::new(),
        note: String::new(),
    };
    note(
        host,
        &p,
        "plan.proposed",
        &host.source.describe(),
        json!({ "title": p.title, "reason": p.reason, "steps": asked.steps }),
    )?;
    let answer = decided(host, hub, &mut p).await?;
    // The decision was recorded where it was made ([`plan_decide`]).
    p = load(host.state, &p.id)?;
    let Some(Answer::Approve(typed)) = answer else {
        return Ok(told(&p));
    };
    hub.hold(&p.id, typed);
    go(host, hub, &p.id).await?;
    Ok(told(&load(host.state, &p.id)?))
}

/// Puts `p` on its card and waits for the engineer. `None` where nobody
/// decided in time.
async fn decided(host: &Host<'_>, hub: &PlanHub, p: &mut Plan) -> Result<Option<Answer>, String> {
    let (tx, rx) = oneshot::channel();
    hub.waiting
        .lock()
        .map_err(|_| "busy")?
        .insert(p.id.clone(), tx);
    // The call can be given up on while it waits: nobody is left to decide
    // for then.
    let mut gone = Withdraw {
        host,
        hub,
        id: Some(p.id.clone()),
    };
    keep(host, hub, p);
    let left = Duration::from_millis((p.deadline_ms - mcp::now_ms()).max(0) as u64);
    let answer = tokio::time::timeout(left, rx).await;
    gone.id = None;
    drop(gone);
    if let Ok(Ok(a)) = answer {
        return Ok(Some(a));
    }
    if let Ok(mut w) = hub.waiting.lock() {
        w.remove(&p.id);
    }
    turned_down(
        p,
        PlanStatus::TimedOut,
        "timeout",
        "It was not decided in time.",
    );
    keep(host, hub, p);
    note(
        host,
        p,
        "plan.decided",
        "Corelens",
        json!({ "decision": "timed out" }),
    )?;
    Ok(None)
}

/// A plan, or a repair of one, that is not carried out: `status` for a plan,
/// while one whose repair was turned down stays stopped where it was.
fn turned_down(p: &mut Plan, status: PlanStatus, by: &str, why: &str) {
    if p.status == PlanStatus::Repair {
        p.status = PlanStatus::Stopped;
        for s in &mut p.steps {
            if s.repair && s.status == StepStatus::Pending {
                s.status = StepStatus::NotRun;
                s.message = "not approved".into();
            }
        }
        p.decisions
            .push(format!("The repair was not approved. {why}"));
    } else {
        p.status = status;
        p.decided_by = by.into();
        p.decided_ms = Some(mcp::now_ms());
    }
    p.note = why.into();
}

/// Marks a plan withdrawn when the call that proposed it is dropped.
struct Withdraw<'a, 'b> {
    host: &'a Host<'b>,
    hub: &'a PlanHub,
    id: Option<String>,
}

impl Drop for Withdraw<'_, '_> {
    fn drop(&mut self) {
        let Some(id) = self.id.take() else { return };
        if let Ok(mut w) = self.hub.waiting.lock() {
            w.remove(&id);
        }
        let found = self
            .host
            .state
            .db
            .lock()
            .ok()
            .and_then(|c| store::get(&c, &id).ok().flatten());
        let waits = |p: &Plan| matches!(p.status, PlanStatus::Pending | PlanStatus::Repair);
        if let Some(mut p) = found.filter(waits) {
            turned_down(
                &mut p,
                PlanStatus::Denied,
                "withdrawn",
                "The request was stopped before a decision.",
            );
            keep(self.host, self.hub, &p);
        }
    }
}

fn note(host: &Host<'_>, p: &Plan, kind: &str, actor: &str, mut body: Value) -> Result<(), String> {
    body["plan"] = json!(p.id);
    ledger::note(
        host.state,
        &mcp::vault_secrets(host.state),
        Some(&p.project_id),
        kind,
        actor,
        body,
    )
    .map(|_| ())
    .map_err(|e| format!("Nothing was sent: it could not be recorded ({e})."))
}

/// Carries a plan on and waits for it. In the window it runs in a task of
/// its own, so a chat that is stopped does not cut a step in half.
async fn go(host: &Host<'_>, hub: &PlanHub, id: &str) -> Result<(), String> {
    let Some(app) = host.app.clone() else {
        let _busy = hub.take(id)?;
        let mut p = load(host.state, id)?;
        Box::pin(run::carry_on(&as_plan(host, id), hub, &mut p)).await;
        return Ok(());
    };
    start(&app, id)?;
    while hub.busy.lock().is_ok_and(|b| b.contains(id)) {
        let _ = tokio::time::timeout(Duration::from_millis(500), hub.moved.notified()).await;
    }
    Ok(())
}

/// What a task of a plan's own does with it.
enum Do {
    CarryOn,
    Undo,
}

fn start(app: &AppHandle, id: &str) -> Result<(), String> {
    spawn(app, id, Do::CarryOn)
}

fn spawn(app: &AppHandle, id: &str, what: Do) -> Result<(), String> {
    let mut p = load(app.state::<AppState>().inner(), id)?;
    // Taken before this returns, so whoever waits for it sees it taken.
    std::mem::forget(app.state::<PlanHub>().inner().take(id)?);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let hub = app.state::<PlanHub>();
        let _busy = Busy {
            hub: hub.inner(),
            id: p.id.clone(),
        };
        let state = app.state::<AppState>();
        let changes = app.state::<ChangeHub>();
        let emit = |c: &mcp::changes::Change| {
            let _ = app.emit(mcp::changes::EVENT, c);
        };
        let quiet = |_: &mcp::Activity| {};
        let host = Host {
            state: state.inner(),
            templates: crate::collection::templates_dir(&app).ok(),
            ssh_port: 22,
            emit: &quiet,
            changes: Some(changes.inner()),
            emit_change: &emit,
            source: Source::Plan { id: p.id.clone() },
            app: Some(app.clone()),
        };
        match what {
            Do::CarryOn => run::carry_on(&host, hub.inner(), &mut p).await,
            Do::Undo => {
                run::undo(&host, hub.inner(), &mut p).await;
                p.decisions.push("The engineer took the plan back.".into());
                hub.forget(&p.id);
                keep(&host, hub.inner(), &p);
            }
        }
    });
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RepairArgs {
    plan_id: String,
    why: String,
    steps: Vec<Step>,
}

/// `repair_plan`: steps the assistant writes to put a failed one right. They
/// run under the approval already given only where they are steps of the
/// plan line for line; any other waits on the card for the engineer. Then
/// the failed step's check is read again, and the plan goes on.
async fn repair(
    host: &Host<'_>,
    hub: &PlanHub,
    project_id: &str,
    arguments: &Value,
) -> Result<String, String> {
    crate::policy::permit_changes()?;
    if !mcp::from_chat(&host.source) {
        return Err("A plan is repaired from the chat in Corelens.".into());
    }
    let a: RepairArgs = tools::args("repair_plan", arguments)?;
    let mut p = load(host.state, &a.plan_id)?;
    if p.status != PlanStatus::Stopped {
        return Err("That plan is not stopped at a failed step.".into());
    }
    let Some(failed) = p.steps.iter().position(|s| s.status == StepStatus::Failed) else {
        return Err("No step of that plan failed.".into());
    };
    if a.why.trim().is_empty() {
        return Err("repair_plan: say what the cause is in why.".into());
    }
    if a.steps.is_empty() {
        return Err("repair_plan: give the steps.".into());
    }
    // Only what has had its turn: a later step sent now would run out of
    // order, and past the review of the part before it.
    let reached: Vec<Step> = p
        .steps
        .iter()
        .filter(|s| !s.repair && !matches!(s.status, StepStatus::Pending | StepStatus::NotRun))
        .map(|s| s.step.clone())
        .collect();
    let covered = a.steps.iter().all(|s| rules::covered(&reached, s));
    let done = p
        .steps
        .iter()
        .filter(|s| s.repair && s.status != StepStatus::NotRun)
        .count();
    if done + a.steps.len() > rules::MOST_REPAIRS {
        return Err(format!("A plan is repaired with at most {} steps, and this one would have more. Tell the engineer what was tried and what each device said, and stop.", rules::MOST_REPAIRS));
    }
    let earlier: Vec<Step> = p.steps[..failed]
        .iter()
        .filter(|s| s.status == StepStatus::Done)
        .map(|s| s.step.clone())
        .collect();
    let left = p.steps[failed..].iter().map(|s| &s.step);
    let whole: Vec<&Step> = earlier.iter().chain(&a.steps).chain(left).collect();
    let mut made = records(host, project_id, &a.steps, &earlier)
        .and_then(|made| certificate::in_one_go(&whole).map(|()| made))
        .and_then(|made| rules::puts_right(&p.steps[failed].step, &a.steps).map(|()| made))
        .map_err(|e| format!("repair_plan: {e}."))?;
    for s in &mut made {
        s.repair = true;
        s.part_no = p.steps[failed].part_no;
    }
    note(
        host,
        &p,
        "plan.repair",
        &host.source.describe(),
        json!({ "failed": failed + 1, "why": a.why, "steps": a.steps, "covered": covered }),
    )?;
    p.decisions.push(format!(
        "Step {} failed ({}). A repair was given: {}",
        failed + 1,
        p.steps[failed].message.trim(),
        a.why.trim()
    ));
    // Run before the failed step, whose check is then read again.
    let n = made.len();
    p.steps.splice(failed..failed, made);
    if covered {
        p.decisions.push(
            "The repair is of steps already approved, line for line, so it ran without asking."
                .into(),
        );
    } else {
        let held = hub.typed(&p.id);
        // Not those of a repair that was turned down.
        let given: Vec<&Step> = p
            .steps
            .iter()
            .filter(|s| s.status != StepStatus::NotRun)
            .map(|s| &s.step)
            .collect();
        p.slots = run::slots(&given);
        p.slots.retain(|s| !held.contains_key(&s.name));
        p.status = PlanStatus::Repair;
        p.deadline_ms = mcp::now_ms() + mcp::changes::timeout_minutes(host.state).max(30) * 60_000;
        let answer = decided(host, hub, &mut p).await?;
        p = load(host.state, &p.id)?;
        let Some(Answer::Approve(typed)) = answer else {
            return Ok(told(&p));
        };
        hub.hold(&p.id, typed);
    }
    // Every step that failed with it, as one change: each is done only once
    // its own check says so.
    for s in p
        .steps
        .iter_mut()
        .skip(failed + n)
        .filter(|s| s.status == StepStatus::Failed)
    {
        s.output.clear();
        s.message = "put right by the repair before it".into();
        if s.step.check.is_empty() {
            // Nothing to read again: the repair holds the step itself.
            s.status = StepStatus::Done;
        } else {
            s.status = StepStatus::Pending;
            s.recheck = true;
        }
    }
    keep(host, hub, &p);
    go(host, hub, &p.id).await?;
    Ok(told(&load(host.state, &p.id)?))
}

/// The open project's plans, newest first.
#[tauri::command(async)]
pub fn plan_list(state: State<'_, AppState>, limit: Option<i64>) -> CmdResult<Vec<Plan>> {
    let Some(project) = open_project(&state) else {
        return Ok(Vec::new());
    };
    let conn = state.db.lock().map_err(db_err)?;
    store::list(&conn, &project, limit.unwrap_or(50).clamp(1, 500)).map_err(db_err)
}

/// A secret typed on the card, by the name of its slot.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypedSecret {
    pub name: String,
    pub value: String,
}

/// The engineer's decision on a plan, from the card and from nowhere else.
#[allow(clippy::too_many_arguments)]
#[tauri::command(async)]
pub fn plan_decide(
    app: AppHandle,
    id: String,
    approve: bool,
    typed: Vec<String>,
    values: Vec<TypedSecret>,
    pause: bool,
    note: Option<String>,
    approver: Option<String>,
) -> CmdResult<Plan> {
    let p = decide(
        app.state::<AppState>().inner(),
        app.state::<PlanHub>().inner(),
        &id,
        approve,
        &typed,
        values,
        pause,
        note,
        approver,
    )?;
    let _ = app.emit(EVENT, &p);
    Ok(p)
}

/// The devices whose names are typed to approve a plan: each with a line
/// that can cut it off.
pub fn names_to_type(p: &Plan) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let asked = |s: &&StepRecord| {
        !s.warnings.is_empty()
            && (p.status != PlanStatus::Repair || (s.repair && s.status == StepStatus::Pending))
    };
    for s in p.steps.iter().filter(asked) {
        if !out.iter().any(|d| d.eq_ignore_ascii_case(&s.step.device)) {
            out.push(s.step.device.clone());
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn decide(
    state: &AppState,
    hub: &PlanHub,
    id: &str,
    approve: bool,
    typed: &[String],
    values: Vec<TypedSecret>,
    pause: bool,
    note: Option<String>,
    approver: Option<String>,
) -> CmdResult<Plan> {
    let mut p = load(state, id)?;
    let repair = p.status == PlanStatus::Repair;
    if !(repair || p.status == PlanStatus::Pending) || !hub.is_waiting(id) {
        return Err("That plan is no longer waiting for a decision.".into());
    }
    let mut held = Typed::new();
    let mut second = None;
    if approve {
        // Approved only from the project it was proposed in, whose devices
        // and logins it uses.
        if crate::commands::open_project(state).as_deref() != Some(p.project_id.as_str()) {
            return Err("That plan belongs to a project other than the one that is open.".into());
        }
        crate::policy::permit_changes()?;
        crate::licence::permit(state, crate::licence::Action::Change)?;
        if hub.busy_now() > 0 {
            return Err(
                "Another plan is being carried out. Approve this one when it has ended.".into(),
            );
        }
        if let Some(d) = names_to_type(&p)
            .iter()
            .find(|d| !typed.iter().any(|t| t.trim() == d.as_str()))
        {
            return Err(format!(
                "{d} has lines that can cut it off: type its name, {d}, to approve the plan."
            ));
        }
        for v in values {
            held.insert(v.name, Zeroizing::new(v.value));
        }
        for s in &p.slots {
            let Some(v) = held.get(&s.name) else {
                return Err(format!("Type the secret {} to approve the plan.", s.name));
            };
            if let Some(why) = mcp::changes::secret_lines::value_refused(v) {
                return Err(format!(
                    "The value typed for {} {why}; type another.",
                    s.name
                ));
            }
        }
        held.retain(|name, _| p.slots.iter().any(|s| s.name == *name));
        second = crate::policy::second_approver(id, approver.as_deref(), &ledger::os_account())?;
        crate::policy::take_approver(id);
    }
    ledger::note(
        state,
        &mcp::vault_secrets(state),
        Some(&p.project_id),
        "plan.decided",
        ledger::ENGINEER,
        json!({
            "plan": p.id,
            "decision": if approve { "approved" } else { "denied" },
            "repair": repair,
            "pauseAfterEachPart": pause,
            "secretsTypedFor": p.slots.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            "note": note.clone().unwrap_or_default(),
            "secondApprover": second,
            "osAccount": ledger::os_account(),
        }),
    )
    .map_err(|e| format!("Nothing was sent: the decision could not be recorded ({e})."))?;
    for v in held.values() {
        crate::applog::remember_secret(v);
    }
    if !approve {
        turned_down(
            &mut p,
            PlanStatus::Denied,
            "operator",
            note.as_deref().unwrap_or("The engineer said no."),
        );
    } else if repair {
        p.status = PlanStatus::Running;
        p.decisions.push("The engineer approved the repair.".into());
    } else {
        p.status = PlanStatus::Running;
        p.decided_ms = Some(mcp::now_ms());
        p.decided_by = "operator".into();
        p.pause = pause;
        p.note = note.unwrap_or_default();
        p.decisions.push(if pause {
            "The engineer approved the whole plan, with a review after each part.".into()
        } else {
            "The engineer approved the whole plan, to run without asking again.".into()
        });
    }
    {
        let conn = state.db.lock().map_err(db_err)?;
        store::put(&conn, &p).map_err(db_err)?;
    }
    let tx = hub
        .waiting
        .lock()
        .map_err(|_| "busy")?
        .remove(id)
        .ok_or("That plan is no longer waiting for a decision.")?;
    let answer = if approve {
        Answer::Approve(held)
    } else {
        Answer::Deny
    };
    tx.send(answer)
        .map_err(|_| "That plan is no longer waiting for a decision.".to_string())?;
    Ok(p)
}

/// Continue, pressed on a plan that waits for the review of a part.
#[tauri::command(async)]
pub fn plan_continue(app: AppHandle, id: String, note: Option<String>) -> CmdResult<()> {
    let state = app.state::<AppState>();
    let hub = app.state::<PlanHub>();
    crate::policy::permit_changes()?;
    crate::licence::permit(&state, crate::licence::Action::Change)?;
    review(&state, &hub, &id, note)?;
    start(&app, &id)
}

/// Records the engineer's review of the part that ended.
pub(crate) fn review(
    state: &AppState,
    hub: &PlanHub,
    id: &str,
    note: Option<String>,
) -> CmdResult<()> {
    let mut p = load(state, id)?;
    if p.status != PlanStatus::Review {
        return Err("That plan is not waiting for a review.".into());
    }
    let part = p
        .steps
        .iter()
        .find(|s| s.status == StepStatus::Pending)
        .map(|s| s.part_no)
        .ok_or("That plan has nothing left to run.")?;
    let said = note.unwrap_or_default();
    ledger::note(
        state,
        &mcp::vault_secrets(state),
        Some(&p.project_id),
        "plan.reviewed",
        ledger::ENGINEER,
        json!({ "plan": p.id, "part": part, "note": said }),
    )
    .map_err(|e| format!("Nothing was sent: the review could not be recorded ({e})."))?;
    p.decisions.push(if said.trim().is_empty() {
        format!("The engineer reviewed part {part} and continued.")
    } else {
        format!(
            "The engineer reviewed part {part} and continued: {}",
            said.trim()
        )
    });
    {
        let conn = state.db.lock().map_err(db_err)?;
        store::put(&conn, &p).map_err(db_err)?;
    }
    hub.reviewed
        .lock()
        .map_err(|_| "busy")?
        .insert(id.to_string(), part);
    Ok(())
}

/// Stops a plan before its next step. The one under way is let end: cut
/// off, it would leave some of its lines on the device.
#[tauri::command(async)]
pub fn plan_stop(app: AppHandle, id: String) -> CmdResult<()> {
    let state = app.state::<AppState>();
    let hub = app.state::<PlanHub>();
    let mut p = load(&state, &id)?;
    if hub.busy.lock().is_ok_and(|b| b.contains(&id)) {
        hub.stop.lock().map_err(|_| "busy")?.insert(id);
        return Ok(());
    }
    if p.status != PlanStatus::Review {
        return Err("That plan is not running.".into());
    }
    p.status = PlanStatus::Stopped;
    p.note = "Stopped by the engineer at a review.".into();
    let conn = state.db.lock().map_err(db_err)?;
    store::put(&conn, &p).map_err(db_err)?;
    drop(conn);
    hub.forget(&p.id);
    let _ = app.emit(EVENT, &p);
    Ok(())
}

/// Takes a plan back, pressed on its card: its Windows steps by their
/// undo, its network steps by the rollback of their change. Never refused
/// for the licence: it puts back what was applied.
#[tauri::command(async)]
pub fn plan_undo(app: AppHandle, id: String) -> CmdResult<()> {
    let state = app.state::<AppState>();
    let p = load(&state, &id)?;
    if matches!(
        p.status,
        PlanStatus::Pending | PlanStatus::Denied | PlanStatus::TimedOut
    ) {
        return Err("Nothing of that plan was sent.".into());
    }
    ledger::note(
        &state,
        &mcp::vault_secrets(&state),
        Some(&p.project_id),
        "plan.undo",
        ledger::ENGINEER,
        json!({ "plan": p.id, "osAccount": ledger::os_account() }),
    )
    .map_err(|e| format!("Nothing was sent: it could not be recorded ({e})."))?;
    spawn(&app, &id, Do::Undo)
}
