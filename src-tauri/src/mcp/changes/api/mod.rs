//! Changes made through a vendor's API rather than a command line: the
//! Meraki Dashboard, an FMC, a cloud-delivered FMC.
//!
//! A proposal ([`model::Proposal`]) comes from the assistant
//! (`propose_api_change`) or from Diagnose network's fix plan
//! ([`propose_api`]). It waits in the window for the engineer, who can do
//! one of three things with it:
//!
//! - **Download** it ([`proposal_download`]): a Markdown or PDF document an
//!   administrator carries out by hand. Corelens sends nothing; the ledger
//!   records that it was downloaded and not applied, and the proposal stays
//!   open.
//! - **Approve** it ([`api_change_decide`]), with the name of what it
//!   touches typed. Once the decision is in the ledger, Corelens reads the
//!   state of each object the change touches and keeps it, sends the steps
//!   in order through the write module of that API (which takes only the
//!   approval made here), deploys to the affected devices on an FMC and
//!   follows the deployment to its end, then reads the state again and
//!   compares it with what was expected. A step refused, a deployment that
//!   fails, or a read-back that does not match puts the state read before
//!   back (and deploys again on an FMC). Nothing is ever sent twice.
//! - **Deny** it.
//!
//! A change that went through can be rolled back by the engineer
//! ([`api_change_rollback`]), again with the name typed.
//!
//! The bodies as given and the state read before are kept in memory for
//! the apply and a rollback; the record, the ledger and the document hold
//! them through the gate, so no key, token or password is written down.

pub mod document;
pub mod model;
pub mod store;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};

use self::model::*;
use crate::commands::{open_project, AppState};
use crate::mcp::{ledger, redact, tools, Host, Raw, Source};
use crate::vault_commands::db_err;

type CmdResult<T> = Result<T, String>;

/// Where the page hears of an API change.
pub const EVENT: &str = "corelens://api-change";
/// Every API change's id starts with this, so it is never mistaken for a
/// command-line change's.
pub const ID_PREFIX: &str = "api-";
/// How long an FMC deployment is followed before the record says it is
/// still running.
const DEPLOY_WAIT: Duration = Duration::from_secs(20 * 60);
const MAX_STEPS: usize = 50;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// What is kept in memory only: the bodies as proposed and the state read
/// before, unredacted, for the apply and a rollback.
#[derive(Default)]
pub struct ApiHub {
    proposed: Mutex<HashMap<String, Vec<ApiStep>>>,
    before: Mutex<HashMap<String, Vec<(usize, Value)>>>,
    /// Changes being applied or rolled back now.
    busy: Mutex<HashSet<String>>,
}

impl ApiHub {
    fn take_busy(&self, id: &str) -> Result<(), String> {
        let mut b = self.busy.lock().map_err(db_err)?;
        if !b.insert(id.to_string()) {
            return Err("That change is already being applied or rolled back.".into());
        }
        Ok(())
    }

    fn done(&self, id: &str) {
        if let Ok(mut b) = self.busy.lock() {
            b.remove(id);
        }
    }
}

pub(crate) fn emit(app: &AppHandle, c: &ApiChange) {
    let _ = app.emit(EVENT, c);
}

fn gate_line(text: &str, secrets: &redact::Secrets) -> String {
    redact::gate(text, secrets).unwrap_or_else(|_| redact::MARK.to_string())
}

fn gated_steps(steps: &[ApiStep], secrets: &redact::Secrets) -> Vec<ApiStep> {
    steps
        .iter()
        .map(|s| ApiStep {
            method: s.method,
            path: gate_line(&s.path, secrets),
            body: s.body.clone().map(|b| ledger::gated(b, secrets)),
            read: s.read.as_deref().map(|r| gate_line(r, secrets)),
            what: gate_line(&s.what, secrets),
        })
        .collect()
}

/// A path a step may name: under the API's base, nothing that could name
/// another host or climb out of it.
fn path_ok(path: &str) -> bool {
    path.starts_with('/')
        && path.len() <= 512
        && !path.contains("://")
        && !path.contains("..")
        && !path.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn check(p: &Proposal) -> Result<(), String> {
    if p.title.trim().is_empty() || p.why.trim().is_empty() {
        return Err("An API change needs a title and why.".into());
    }
    if p.credential_id.trim().is_empty() {
        return Err("An API change names the saved login it is made with (credential_id).".into());
    }
    if p.target.deploys() && p.host.as_deref().is_none_or(|h| h.trim().is_empty()) {
        return Err("An FMC change names the FMC's host.".into());
    }
    if p.steps.is_empty() || p.steps.len() > MAX_STEPS {
        return Err(format!("An API change has 1 to {MAX_STEPS} steps."));
    }
    for s in &p.steps {
        if !path_ok(&s.path) || s.read.as_deref().is_some_and(|r| !path_ok(r)) {
            return Err(format!(
                "{} is not a path under the API this change may use.",
                s.path
            ));
        }
        if s.method != Method::Delete && s.body.is_none() {
            return Err(format!("{} {} needs a body.", s.method.as_str(), s.path));
        }
    }
    for e in &p.expect {
        if !path_ok(&e.path) {
            return Err(format!("{} is not a path to read back.", e.path));
        }
    }
    Ok(())
}

/// Keeps a proposal and tells the ledger. Called by the assistant's tool
/// and by a fix plan; it reaches nothing outside this computer.
pub fn propose_api(
    state: &AppState,
    hub: &ApiHub,
    project_id: &str,
    source: &Source,
    proposal: Proposal,
) -> Result<ApiChange, String> {
    crate::licence::permit(state, crate::licence::Action::Proposal)?;
    check(&proposal)?;
    let secrets = crate::mcp::vault_secrets(state);
    let steps = gated_steps(&proposal.steps, &secrets);
    let touches_secret = steps != proposal.steps;
    let g = |s: &str| gate_line(s, &secrets);
    let kept = Proposal {
        steps,
        title: g(&proposal.title),
        why: g(&proposal.why),
        evidence: proposal.evidence.iter().map(|e| g(e)).collect(),
        settings: proposal
            .settings
            .iter()
            .map(|s| Setting {
                name: g(&s.name),
                before: g(&s.before),
                after: g(&s.after),
            })
            .collect(),
        expect: proposal
            .expect
            .iter()
            .map(|e| Expect {
                path: g(&e.path),
                pointer: g(&e.pointer),
                value: ledger::gated(e.value.clone(), &secrets),
            })
            .collect(),
        risk: g(&proposal.risk),
        blast_radius: g(&proposal.blast_radius),
        manual_steps: proposal.manual_steps.iter().map(|m| g(m)).collect(),
        undo_steps: proposal.undo_steps.iter().map(|m| g(m)).collect(),
        ..proposal.clone()
    };
    let now = now_ms();
    let c = ApiChange {
        id: format!(
            "{ID_PREFIX}{}",
            &uuid::Uuid::new_v4().simple().to_string()[..8]
        ),
        project_id: Some(project_id.to_string()),
        source: source.kind().to_string(),
        proposer: source.describe(),
        created_ms: now,
        proposal: kept,
        touches_secret,
        status: ApiStatus::Pending,
        decided_ms: None,
        decided_by: String::new(),
        note: String::new(),
        downloads: Vec::new(),
        before: Vec::new(),
        before_touches_secret: false,
        after: Vec::new(),
        created: Vec::new(),
        applied: 0,
        exchanges: Vec::new(),
        deployment: None,
        verification: Vec::new(),
        rollback_deployment: None,
        updated_ms: now,
    };
    ledger::note(
        state,
        &secrets,
        Some(project_id),
        "api_change_proposed",
        &c.proposer,
        json!({
            "id": c.id,
            "target": c.proposal.target,
            "touches": c.proposal.touches,
            "title": c.proposal.title,
            "steps": c.proposal.steps.iter().map(|s| json!({ "method": s.method.as_str(), "path": s.path })).collect::<Vec<_>>(),
            "deployTo": c.proposal.deploy_to,
        }),
    )
    .map_err(|e| format!("The proposal was not kept: {e}"))?;
    {
        let conn = state.db.lock().map_err(db_err)?;
        store::put(&conn, &c).map_err(db_err)?;
    }
    if let Ok(mut m) = hub.proposed.lock() {
        m.insert(c.id.clone(), proposal.steps);
    }
    Ok(c)
}

/// `propose_api_change`, for an MCP client or the chat. Returns at once:
/// the engineer approves, downloads or denies it in the window.
pub async fn tool(host: &Host<'_>, project_id: &str, arguments: &Value) -> Raw {
    let mut raw = Raw {
        result: Err(String::new()),
        device: String::new(),
        address: String::new(),
        command: String::new(),
    };
    raw.result = async {
        let app = host
            .app
            .as_ref()
            .ok_or("API changes are decided in the Corelens window, which is not open here.")?;
        let proposal: Proposal = tools::args("propose_api_change", arguments)?;
        // A Meraki change is held to the project's Meraki scope before it
        // is kept, so one outside it never waits for a decision.
        if proposal.target == ApiTarget::Meraki {
            crate::meraki_scope::check_api_change_for(host.state, Some(project_id), &proposal)
                .await?;
        }
        let hub = app.state::<ApiHub>();
        let c = propose_api(host.state, hub.inner(), project_id, &host.source, proposal)?;
        emit(app, &c);
        Ok(format!(
            "Proposed as {} ({} on {}). It waits in Corelens: the engineer approves it (typing {}), downloads it as a document to carry out by hand, or denies it. Nothing has been sent.",
            c.id,
            c.proposal.title,
            c.proposal.target.label(),
            c.confirm_name()
        ))
    }
    .await;
    raw.device = arguments
        .pointer("/touches/name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    raw
}

fn load(state: &AppState, id: &str) -> CmdResult<ApiChange> {
    let conn = state.db.lock().map_err(db_err)?;
    store::get(&conn, id)
        .map_err(db_err)?
        .ok_or_else(|| "That API change is no longer kept.".to_string())
}

fn keep(state: &AppState, app: &AppHandle, c: &mut ApiChange) {
    c.updated_ms = now_ms();
    if let Ok(conn) = state.db.lock() {
        if let Err(e) = store::put(&conn, c) {
            crate::applog::warn("change", &format!("API change {} not kept: {e}", c.id));
        }
    }
    emit(app, c);
}

fn of_open_project(state: &AppState, c: &ApiChange) -> CmdResult<String> {
    let project = open_project(state).ok_or("Open the project the change belongs to first.")?;
    if c.project_id.as_deref() != Some(project.as_str()) {
        return Err("That change is not one of the open project's.".into());
    }
    Ok(project)
}

/// The open project's API changes, newest first.
#[tauri::command(async)]
pub fn api_change_list(
    state: State<'_, AppState>,
    limit: Option<i64>,
) -> CmdResult<Vec<ApiChange>> {
    let Some(project) = open_project(&state) else {
        return Ok(Vec::new());
    };
    let conn = state.db.lock().map_err(db_err)?;
    store::list(&conn, Some(&project), limit.unwrap_or(200).clamp(1, 2000)).map_err(db_err)
}

/// A proposal as a document to carry out by hand, `md` or `pdf`: an API
/// change's, or a command-line change's. Sends nothing; the ledger records
/// that it was downloaded and not applied, and the proposal stays open.
#[tauri::command(async)]
pub fn proposal_download(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    format: String,
) -> CmdResult<Vec<u8>> {
    if format != "md" && format != "pdf" {
        return Err("The format is md or pdf.".into());
    }
    let project = open_project(&state).ok_or("Open the project the proposal belongs to first.")?;
    let secrets = crate::mcp::vault_secrets(&state);
    let name = {
        let conn = state.db.lock().map_err(db_err)?;
        crate::db::load_project(&conn, &project)
            .map_err(db_err)?
            .map(|p| p.meta.name)
            .unwrap_or_default()
    };
    let md = if id.starts_with(ID_PREFIX) {
        let mut c = load(&state, &id)?;
        of_open_project(&state, &c)?;
        let md = document::markdown(&name, &c, &secrets);
        c.downloads.push(Download {
            at_ms: now_ms(),
            format: format.clone(),
        });
        record_download(&state, &secrets, &project, &id, &format)?;
        keep(&state, &app, &mut c);
        md
    } else {
        let c = {
            let conn = state.db.lock().map_err(db_err)?;
            super::store::get(&conn, &id)
                .map_err(db_err)?
                .ok_or("That proposal is no longer kept.")?
        };
        if c.project_id.as_deref() != Some(project.as_str()) {
            return Err("That proposal is not one of the open project's.".into());
        }
        let c = super::record::for_export(c, &secrets);
        let mut md = super::record::export_md(&name, std::slice::from_ref(&c));
        md.push_str("\n---\n\nThis proposal was not applied by Corelens when it was downloaded; it remains open in Corelens until it is approved there or denied.\n");
        record_download(&state, &secrets, &project, &id, &format)?;
        md
    };
    match format.as_str() {
        "pdf" => crate::diagnose::pdf::report_pdf(&md, None),
        _ => Ok(md.into_bytes()),
    }
}

fn record_download(
    state: &AppState,
    secrets: &redact::Secrets,
    project: &str,
    id: &str,
    format: &str,
) -> CmdResult<()> {
    ledger::note(
        state,
        secrets,
        Some(project),
        "proposal_downloaded",
        ledger::ENGINEER,
        json!({ "id": id, "format": format, "note": "proposal downloaded, not applied" }),
    )
    .map(|_| ())
    .map_err(|e| format!("The download was not recorded, so it is not given: {e}"))
}

/// The engineer's decision on an API change: approve, with the name of what
/// it touches typed exactly as shown, or deny.
#[tauri::command(async)]
pub fn api_change_decide(
    app: AppHandle,
    id: String,
    approve: bool,
    typed: Option<String>,
    note: Option<String>,
) -> CmdResult<ApiChange> {
    let state = app.state::<AppState>();
    let hub = app.state::<ApiHub>();
    let mut c = load(&state, &id)?;
    let project = of_open_project(&state, &c)?;
    if c.status != ApiStatus::Pending {
        return Err("That change was already decided.".into());
    }
    let secrets = crate::mcp::vault_secrets(&state);
    if !approve {
        ledger::note(
            &state,
            &secrets,
            Some(&project),
            "api_change_decided",
            ledger::ENGINEER,
            json!({ "id": c.id, "decision": "denied", "note": note.clone().unwrap_or_default() }),
        )?;
        c.status = ApiStatus::Denied;
        c.decided_ms = Some(now_ms());
        c.decided_by = "operator".into();
        c.note = note.unwrap_or_default();
        hub.proposed.lock().map_err(db_err)?.remove(&c.id);
        keep(&state, &app, &mut c);
        return Ok(c);
    }
    crate::licence::permit(&state, crate::licence::Action::Change)?;
    let expected = c.confirm_name();
    let typed = typed.unwrap_or_default();
    if typed.trim() != expected {
        return Err(format!("Type {expected} to approve this change."));
    }
    let steps = match hub.proposed.lock().map_err(db_err)?.get(&c.id).cloned() {
        Some(s) => s,
        None if !c.touches_secret => c.proposal.steps.clone(),
        None => return Err("This proposal held a secret, which Corelens keeps in memory only, and Corelens has restarted since. Download it to carry it out by hand, or ask for it again.".into()),
    };
    hub.take_busy(&c.id)?;
    if let Err(e) = ledger::note(
        &state,
        &secrets,
        Some(&project),
        "api_change_decided",
        ledger::ENGINEER,
        json!({ "id": c.id, "decision": "approved", "nameTyped": true }),
    ) {
        hub.done(&c.id);
        return Err(format!(
            "Nothing was sent: the approval could not be recorded ({e})."
        ));
    }
    c.status = ApiStatus::Running;
    c.decided_ms = Some(now_ms());
    c.decided_by = "operator".into();
    keep(&state, &app, &mut c);
    let shown = c.clone();
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        apply(&app2, c, steps, typed, expected).await;
        app2.state::<ApiHub>().done(&id);
    });
    Ok(shown)
}

/// Puts back the state read before a change that went through, on the
/// engineer's word, with the name typed again.
#[tauri::command(async)]
pub fn api_change_rollback(app: AppHandle, id: String, typed: String) -> CmdResult<ApiChange> {
    let state = app.state::<AppState>();
    let hub = app.state::<ApiHub>();
    let mut c = load(&state, &id)?;
    let project = of_open_project(&state, &c)?;
    if !c.may_roll_back() {
        return Err("That change has nothing Corelens can put back.".into());
    }
    let expected = c.confirm_name();
    if typed.trim() != expected {
        return Err(format!("Type {expected} to roll this change back."));
    }
    let before = match hub.before.lock().map_err(db_err)?.get(&c.id).cloned() {
        Some(b) => b,
        None if !c.before_touches_secret => {
            c.before.iter().map(|s| (s.step, s.body.clone())).collect()
        }
        None => return Err("The state read before this change held a secret, which Corelens keeps in memory only, and Corelens has restarted since. Undo it by hand, as its document says.".into()),
    };
    let steps = hub
        .proposed
        .lock()
        .map_err(db_err)?
        .get(&c.id)
        .cloned()
        .unwrap_or_else(|| c.proposal.steps.clone());
    let secrets = crate::mcp::vault_secrets(&state);
    hub.take_busy(&c.id)?;
    if let Err(e) = ledger::note(
        &state,
        &secrets,
        Some(&project),
        "api_change_rollback_approved",
        ledger::ENGINEER,
        json!({ "id": c.id, "nameTyped": true }),
    ) {
        hub.done(&c.id);
        return Err(format!(
            "Nothing was sent: the rollback could not be recorded ({e})."
        ));
    }
    c.status = ApiStatus::Running;
    keep(&state, &app, &mut c);
    let shown = c.clone();
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app2.state::<AppState>();
        match Session::open(&state, &c, &steps).await {
            Err(e) => {
                c.status = ApiStatus::RollbackFailed;
                c.note = format!("Nothing was sent: {e}");
            }
            Ok(session) => match approval(&c, &typed, &expected) {
                None => {
                    c.status = ApiStatus::RollbackFailed;
                    c.note = "Nothing was sent: the approval did not match.".into();
                }
                Some(ok) => {
                    let upto = c.applied;
                    match put_back(&state, &session, &ok, &mut c, &steps, &before, upto).await {
                        Ok(()) => {
                            c.status = ApiStatus::RolledBack;
                            c.note = "Rolled back: the state read before the change was put back."
                                .into();
                        }
                        Err(e) => {
                            c.status = ApiStatus::RollbackFailed;
                            c.note = format!("The rollback did not complete: {e}. Undo the rest by hand, as the change's document says.");
                        }
                    }
                }
            },
        }
        note_outcome(&state, &c, "api_change_rolled_back");
        keep(&state, &app2, &mut c);
        app2.state::<ApiHub>().done(&id);
    });
    Ok(shown)
}

// ------------------------------------------------------------------ apply

/// A signed-in API.
enum Session {
    Meraki(corelens_meraki::Client),
    Fmc {
        client: corelens_collect::api::ApiClient,
        auth: corelens_collect::api::fmc_write::Auth,
    },
}

/// The approval the write module of the change's API takes.
enum Approval {
    Meraki(corelens_meraki::write::Approved),
    Fmc(corelens_collect::api::fmc_write::Approved),
}

/// Made here, after the decision is recorded, and nowhere else.
fn approval(c: &ApiChange, typed: &str, expected: &str) -> Option<Approval> {
    match c.proposal.target {
        ApiTarget::Meraki => {
            corelens_meraki::write::Approved::after_approval(&c.id, typed, expected)
                .map(Approval::Meraki)
        }
        ApiTarget::Fmc | ApiTarget::Cdfmc => {
            corelens_collect::api::fmc_write::Approved::after_approval(&c.id, typed, expected)
                .map(Approval::Fmc)
        }
    }
}

impl Session {
    /// Signs in for a change whose calls are `steps`. A Meraki change is
    /// held to its project's Meraki scope here, with the calls about to be
    /// sent, before anything is.
    async fn open(state: &AppState, c: &ApiChange, steps: &[ApiStep]) -> Result<Session, String> {
        let project = c.project_id.as_deref();
        let cred = c.proposal.credential_id.as_str();
        match c.proposal.target {
            ApiTarget::Meraki => {
                let sent = Proposal {
                    steps: steps.to_vec(),
                    ..c.proposal.clone()
                };
                crate::meraki_scope::check_api_change_for(state, project, &sent).await?;
                let key = crate::meraki::key_of(state, cred)?;
                crate::vault_commands::note_use(
                    state,
                    project,
                    cred,
                    "API change",
                    corelens_meraki::BASE,
                );
                Ok(Session::Meraki(corelens_meraki::Client::new(key)))
            }
            ApiTarget::Fmc | ApiTarget::Cdfmc => {
                use corelens_collect::api::{
                    api_host_for, fmc, fmc_write, pin_id, ApiClient, PinPolicy,
                };
                let host = c
                    .proposal
                    .host
                    .as_deref()
                    .ok_or("The change names no FMC.")?;
                let login = crate::vault_commands::api_credentials(state, cred)?;
                let api_host = api_host_for(host, login.port);
                let (pin_host, pin_port) = pin_id(&api_host);
                let known = crate::discovery::load_host_keys(state)?
                    .lock()
                    .ok()
                    .and_then(|k| k.known(&pin_host, pin_port));
                let Some(fingerprint) = known else {
                    return Err(format!("{api_host}'s certificate is not pinned yet: Corelens changes only an FMC it has read before. Read it once (a collection through it), then approve again."));
                };
                let client = ApiClient::new(&api_host, PinPolicy::Pinned(fingerprint), 60)
                    .map_err(|e| e.to_string())?;
                crate::vault_commands::note_use(state, project, cred, "API change", &api_host);
                let auth = if c.proposal.target == ApiTarget::Fmc {
                    fmc_write::Auth::Token(
                        fmc::login(&client, &login.username, &login.secret)
                            .await
                            .map_err(|e| e.to_string())?,
                    )
                } else {
                    fmc_write::cloud_auth(&client, &login.secret)
                        .await
                        .map_err(|e| e.to_string())?
                };
                Ok(Session::Fmc { client, auth })
            }
        }
    }

    async fn read(&self, path: &str) -> Result<Value, String> {
        match self {
            Session::Meraki(c) => c.get::<Value>(path, &[]).await.map_err(|e| e.to_string()),
            Session::Fmc { client, auth } => {
                corelens_collect::api::fmc_write::read(client, auth, path)
                    .await
                    .map_err(|e| e.to_string())
            }
        }
    }

    async fn send(
        &self,
        ok: &Approval,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, String> {
        match (self, ok) {
            (Session::Meraki(c), Approval::Meraki(a)) => {
                use corelens_meraki::write::{send, Method as M};
                let m = match method {
                    Method::Put => M::Put,
                    Method::Post => M::Post,
                    Method::Delete => M::Delete,
                };
                send(c, a, m, path, body).await.map_err(|e| e.to_string())
            }
            (Session::Fmc { client, auth }, Approval::Fmc(a)) => {
                use corelens_collect::api::fmc_write::{send, Method as M};
                let m = match method {
                    Method::Put => M::Put,
                    Method::Post => M::Post,
                    Method::Delete => M::Delete,
                };
                send(client, auth, a, m, path, body)
                    .await
                    .map_err(|e| e.to_string())
            }
            _ => Err("the approval is not for this API".into()),
        }
    }

    async fn deploy(&self, ok: &Approval, devices: &[String]) -> Result<Deployment, String> {
        match (self, ok) {
            (Session::Fmc { client, auth }, Approval::Fmc(a)) => {
                corelens_collect::api::fmc_write::deploy(client, auth, a, devices, DEPLOY_WAIT)
                    .await
                    .map(|d| Deployment {
                        task: d.task,
                        status: d.status,
                        ok: d.ok,
                        said: d.said,
                    })
                    .map_err(|e| e.to_string())
            }
            _ => Err("nothing deploys through this API".into()),
        }
    }

    fn is_fmc(&self) -> bool {
        matches!(self, Session::Fmc { .. })
    }
}

fn exchange(c: &mut ApiChange, phase: &str, method: &str, path: &str, ok: bool, said: &str) {
    c.exchanges.push(Exchange {
        at_ms: now_ms(),
        phase: phase.into(),
        method: method.into(),
        path: path.into(),
        ok,
        said: said.chars().take(500).collect(),
    });
}

fn note_outcome(state: &AppState, c: &ApiChange, kind: &str) {
    let secrets = crate::mcp::vault_secrets(state);
    ledger::note_logged(
        state,
        &secrets,
        c.project_id.as_deref(),
        kind,
        ledger::CORELENS,
        json!({
            "id": c.id,
            "status": c.status.as_str(),
            "note": c.note,
            "applied": c.applied,
            "exchanges": c.exchanges,
            "deployment": c.deployment,
            "verification": c.verification,
            "rollbackDeployment": c.rollback_deployment,
        }),
    );
}

/// A read state made fit to send back: what an FMC writes into its own
/// answers (`links`, `metadata`) is taken out, and on a POST the old id too.
fn restorable(session: &Session, body: &Value, recreate: bool) -> Value {
    let mut v = body.clone();
    if let (true, Some(m)) = (session.is_fmc(), v.as_object_mut()) {
        m.remove("links");
        m.remove("metadata");
        if recreate {
            m.remove("id");
        }
    }
    v
}

/// The collection a path's object is in: `/a/b/{id}` -> `/a/b`.
fn parent(path: &str) -> String {
    let p = path.split('?').next().unwrap_or(path).trim_end_matches('/');
    p.rsplit_once('/')
        .map(|(a, _)| a.to_string())
        .unwrap_or_default()
}

/// Undoes the first `upto` steps, last first, then deploys again where
/// the API deploys. Stops at the first refusal and says which.
async fn put_back(
    state: &AppState,
    session: &Session,
    ok: &Approval,
    c: &mut ApiChange,
    steps: &[ApiStep],
    before: &[(usize, Value)],
    upto: usize,
) -> Result<(), String> {
    let secrets = crate::mcp::vault_secrets(state);
    for i in (0..upto.min(steps.len())).rev() {
        let st = &steps[i];
        let kept = before.iter().find(|(s, _)| *s == i).map(|(_, v)| v);
        let (method, path, body) = match st.method {
            Method::Put => {
                let b = kept.ok_or_else(|| format!("no state was read before step {}", i + 1))?;
                (
                    Method::Put,
                    st.path.clone(),
                    Some(restorable(session, b, false)),
                )
            }
            Method::Post => {
                let id = c
                    .created
                    .iter()
                    .find(|(s, _)| *s == i)
                    .map(|(_, id)| id.clone())
                    .ok_or_else(|| format!("step {} did not say what it created", i + 1))?;
                (
                    Method::Delete,
                    format!(
                        "{}/{}",
                        st.path
                            .split('?')
                            .next()
                            .unwrap_or(&st.path)
                            .trim_end_matches('/'),
                        id
                    ),
                    None,
                )
            }
            Method::Delete => {
                let b = kept.ok_or_else(|| format!("no state was read before step {}", i + 1))?;
                (
                    Method::Post,
                    parent(&st.path),
                    Some(restorable(session, b, true)),
                )
            }
        };
        let answer = session.send(ok, method, &path, body.as_ref()).await;
        let (good, said) = match &answer {
            Ok(_) => (true, "put back".to_string()),
            Err(e) => (false, e.clone()),
        };
        exchange(
            c,
            "rollback",
            method.as_str(),
            &gate_line(&path, &secrets),
            good,
            &said,
        );
        if let Err(e) = answer {
            return Err(format!("{} {} was refused: {e}", method.as_str(), path));
        }
    }
    if c.proposal.target.deploys() {
        let ids: Vec<String> = c.proposal.deploy_to.iter().map(|d| d.id.clone()).collect();
        let d = session.deploy(ok, &ids).await;
        exchange(
            c,
            "rollback",
            "POST",
            "/deployment/deploymentrequests",
            d.as_ref().is_ok_and(|d| d.ok),
            &match &d {
                Ok(d) => d.said.clone(),
                Err(e) => e.clone(),
            },
        );
        match d {
            Ok(d) if d.ok => c.rollback_deployment = Some(d),
            Ok(d) => {
                let said = d.said.clone();
                c.rollback_deployment = Some(d);
                return Err(format!(
                    "the state was put back but its deployment did not end well: {said}"
                ));
            }
            Err(e) => {
                return Err(format!(
                    "the state was put back but could not be deployed: {e}"
                ))
            }
        }
    }
    Ok(())
}

/// What the read-back must show: the proposal's expectations, or, where it
/// gave none, each field a PUT set, read again from its object. A field
/// whose value the gate would remove is not compared, so no secret is kept
/// in the record's comparison.
fn expectations(c: &ApiChange, steps: &[ApiStep], secrets: &redact::Secrets) -> Vec<Expect> {
    if !c.proposal.expect.is_empty() {
        return c.proposal.expect.clone();
    }
    let mut out = Vec::new();
    for st in steps.iter().filter(|s| s.method == Method::Put) {
        let Some(Value::Object(m)) = &st.body else {
            continue;
        };
        let path = st.read_path().unwrap_or(&st.path).to_string();
        for (k, v) in m {
            if ledger::gated(v.clone(), secrets) != *v {
                continue;
            }
            out.push(Expect {
                path: path.clone(),
                pointer: format!("/{}", k.replace('~', "~0").replace('/', "~1")),
                value: v.clone(),
            });
        }
    }
    out
}

async fn apply(
    app: &AppHandle,
    mut c: ApiChange,
    steps: Vec<ApiStep>,
    typed: String,
    expected: String,
) {
    let state = app.state::<AppState>();
    let hub = app.state::<ApiHub>();
    let fail = |c: &mut ApiChange, status: ApiStatus, note: String| {
        c.status = status;
        c.note = note;
    };

    let session = match Session::open(&state, &c, &steps).await {
        Ok(s) => s,
        Err(e) => {
            fail(&mut c, ApiStatus::Failed, format!("Nothing was sent: {e}"));
            note_outcome(&state, &c, "api_change_failed");
            keep(&state, app, &mut c);
            return;
        }
    };
    let Some(ok) = approval(&c, &typed, &expected) else {
        fail(
            &mut c,
            ApiStatus::Failed,
            "Nothing was sent: the approval did not match.".into(),
        );
        keep(&state, app, &mut c);
        return;
    };

    let keep_here = |c: &mut ApiChange| keep(&state, app, c);
    carry_out(&state, hub.inner(), &session, &ok, c, &steps, &keep_here).await;
}

/// An approved change once signed in: the state before read and kept, the
/// steps sent in order and each once, the deployment on an FMC, the
/// read-back, and on a refusal or a mismatch the state before put back.
/// `keep` is told the record each time it changes. Returns the record as
/// it ended.
async fn carry_out(
    state: &AppState,
    hub: &ApiHub,
    session: &Session,
    ok: &Approval,
    mut c: ApiChange,
    steps: &[ApiStep],
    keep: &(dyn Fn(&mut ApiChange) + Sync),
) -> ApiChange {
    let secrets = crate::mcp::vault_secrets(state);
    let fail = |c: &mut ApiChange, status: ApiStatus, note: String| {
        c.status = status;
        c.note = note;
    };

    // The state before, read and kept: what a rollback puts back.
    let mut before: Vec<(usize, Value)> = Vec::new();
    for (i, st) in steps.iter().enumerate() {
        let Some(path) = st.read_path() else { continue };
        match session.read(path).await {
            Ok(v) => {
                let g = ledger::gated(v.clone(), &secrets);
                c.before_touches_secret |= g != v;
                c.before.push(Snapshot {
                    step: i,
                    path: gate_line(path, &secrets),
                    body: g,
                });
                exchange(
                    &mut c,
                    "before",
                    "GET",
                    &gate_line(path, &secrets),
                    true,
                    "read",
                );
                before.push((i, v));
            }
            Err(e) => {
                exchange(
                    &mut c,
                    "before",
                    "GET",
                    &gate_line(path, &secrets),
                    false,
                    &e,
                );
                fail(
                    &mut c,
                    ApiStatus::Failed,
                    format!(
                        "Nothing was sent: the state before could not be read at {path} ({e})."
                    ),
                );
                note_outcome(state, &c, "api_change_failed");
                keep(&mut c);
                return c;
            }
        }
    }
    if let Ok(mut m) = hub.before.lock() {
        m.insert(c.id.clone(), before.clone());
    }
    if let Err(e) = ledger::note(
        state,
        &secrets,
        c.project_id.as_deref(),
        "api_change_push_started",
        ledger::CORELENS,
        json!({ "id": c.id, "before": c.before }),
    ) {
        fail(
            &mut c,
            ApiStatus::Failed,
            format!("Nothing was sent: the start could not be recorded ({e})."),
        );
        keep(&mut c);
        return c;
    }
    keep(&mut c);

    // The steps, in order, each once.
    let mut refused: Option<String> = None;
    for (i, st) in steps.iter().enumerate() {
        let answer = session
            .send(ok, st.method, &st.path, st.body.as_ref())
            .await;
        let shown = gate_line(&st.path, &secrets);
        match answer {
            Ok(v) => {
                c.applied = i + 1;
                if st.method == Method::Post {
                    if let Some(id) = v.get("id").and_then(|x| {
                        x.as_str()
                            .map(str::to_string)
                            .or_else(|| x.as_u64().map(|n| n.to_string()))
                    }) {
                        c.created.push((i, id));
                    }
                }
                exchange(&mut c, "apply", st.method.as_str(), &shown, true, "done");
            }
            Err(e) => {
                exchange(&mut c, "apply", st.method.as_str(), &shown, false, &e);
                refused = Some(format!(
                    "step {} ({} {shown}) was refused: {e}",
                    i + 1,
                    st.method.as_str()
                ));
                break;
            }
        }
        keep(&mut c);
    }

    let mut why = refused;

    // The deployment, on an FMC.
    if why.is_none() && c.proposal.target.deploys() {
        let ids: Vec<String> = c.proposal.deploy_to.iter().map(|d| d.id.clone()).collect();
        match session.deploy(ok, &ids).await {
            Ok(d) => {
                exchange(
                    &mut c,
                    "deploy",
                    "POST",
                    "/deployment/deploymentrequests",
                    d.ok,
                    &d.said,
                );
                if !d.ok {
                    why = Some(format!("the deployment did not end well: {}", d.said));
                }
                c.deployment = Some(d);
            }
            Err(e) => {
                exchange(
                    &mut c,
                    "deploy",
                    "POST",
                    "/deployment/deploymentrequests",
                    false,
                    &e,
                );
                why = Some(format!("the deployment could not be requested: {e}"));
            }
        }
        keep(&mut c);
    }

    // The read-back.
    if why.is_none() {
        let mut read: HashMap<String, Result<Value, String>> = HashMap::new();
        for e in expectations(&c, steps, &secrets) {
            if !read.contains_key(&e.path) {
                let got = session.read(&e.path).await;
                if let Ok(v) = &got {
                    c.after.push(Snapshot {
                        step: 0,
                        path: gate_line(&e.path, &secrets),
                        body: ledger::gated(v.clone(), &secrets),
                    });
                }
                exchange(
                    &mut c,
                    "verify",
                    "GET",
                    &gate_line(&e.path, &secrets),
                    got.is_ok(),
                    got.as_ref().err().map(String::as_str).unwrap_or("read"),
                );
                read.insert(e.path.clone(), got);
            }
            let found = match read.get(&e.path) {
                Some(Ok(v)) if e.pointer.is_empty() => v.clone(),
                Some(Ok(v)) => v.pointer(&e.pointer).cloned().unwrap_or(Value::Null),
                _ => Value::Null,
            };
            let good = found == e.value;
            c.verification.push(Verified {
                path: gate_line(&e.path, &secrets),
                pointer: e.pointer.clone(),
                expected: ledger::gated(e.value.clone(), &secrets),
                found: ledger::gated(found, &secrets),
                ok: good,
            });
        }
        if let Some(bad) = c.verification.iter().find(|v| !v.ok) {
            why = Some(format!(
                "the read-back did not match at {}{}",
                bad.path, bad.pointer
            ));
        }
    }

    match why {
        None => {
            c.status = ApiStatus::Verified;
            c.note = if c.proposal.target.deploys() {
                "Made, deployed, and read back as expected.".into()
            } else {
                "Made and read back as expected.".into()
            };
            note_outcome(state, &c, "api_change_verified");
        }
        Some(why) if c.applied == 0 => {
            fail(
                &mut c,
                ApiStatus::Failed,
                format!("Nothing was changed: {why}."),
            );
            note_outcome(state, &c, "api_change_failed");
        }
        Some(why) => {
            let upto = c.applied;
            match put_back(state, session, ok, &mut c, steps, &before, upto).await {
                Ok(()) => fail(&mut c, ApiStatus::Failed, format!("{why}; the state read before was put back.")),
                Err(e) => fail(&mut c, ApiStatus::RollbackFailed, format!("{why}; putting the state back did not complete: {e}. Undo the rest by hand, as the change's document says.")),
            }
            note_outcome(state, &c, "api_change_failed");
        }
    }
    keep(&mut c);
    c
}

/// Proposes one step of a diagnosis's fix plan as an API change, and marks
/// the step with it: the fix plan's review then offers it beside the
/// command-line proposals, to approve, download or deny.
pub fn propose_for_plan_step(
    state: &AppState,
    hub: &ApiHub,
    project_id: &str,
    run_id: &str,
    step: &mut corelens_diagnose::model::PlanStep,
    proposal: Proposal,
) -> Result<ApiChange, String> {
    let source = Source::Diagnose {
        run: run_id.to_string(),
    };
    let c = propose_api(state, hub, project_id, &source, proposal)?;
    step.api_proposal_id = Some(c.id.clone());
    step.status = corelens_diagnose::model::StepStatus::Proposed;
    Ok(c)
}
