//! Claude — or any MCP client — using Corelens, from the app's side.
//!
//! The client starts `corelens-desktop-ai --mcp`, which speaks MCP and
//! forwards each tool call over a local, authenticated bridge
//! (`corelens_mcp::bridge`) to this window. Here the call is checked
//! against the open project, run, redacted, written to the audit log and
//! answered. Off by default: nothing listens until Settings → AI turns it
//! on, and turning it off removes the endpoint and its key.

pub mod audit;
pub mod changes;
pub mod investigation_cost;
pub mod investigations;
pub mod ledger;
pub mod ledger_file;
pub mod ledger_sign;
#[cfg(test)]
pub mod fake_device;
pub mod openwrt;
pub mod project;
pub mod redact;
#[cfg(test)]
pub(crate) mod local_only_tests;
#[cfg(test)]
pub(crate) mod roundtrip;
pub mod show;
pub mod tools;

use std::sync::Arc;

use corelens_mcp::{Backend, BoxFuture, Outcome};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::commands::{open_project, AppState};
use crate::db;
use crate::vault_commands::db_err;

type CmdResult<T> = Result<T, String>;

/// The app setting that keeps the bridge on across restarts.
const SETTING: &str = "mcpEnabled";

pub use audit::when as audit_time;

/// The bridge's state in the window.
#[derive(Default)]
pub struct McpState {
    listening: tokio::sync::Mutex<Option<corelens_mcp::bridge::Listening>>,
    error: std::sync::Mutex<Option<String>>,
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Every secret the unlocked vault holds — every project's, every
/// workspace's and every left-over one's — so a result can be cleaned of
/// them by value. Nothing when locked: a locked vault opens no session
/// either, so no device output can carry one of its secrets.
pub(crate) fn vault_secrets(state: &AppState) -> redact::Secrets {
    let Ok(guard) = state.vault_key.lock() else { return redact::Secrets::default() };
    let Some(key) = guard.as_ref() else { return redact::Secrets::default() };
    let Ok(conn) = state.db.lock() else { return redact::Secrets::default() };
    let every = db::every_credential_for_redaction(&conn).unwrap_or_default();
    let mut values = Vec::new();
    for stored in every {
        if let Ok(s) = crate::vault_commands::open_secret(key, &stored.secret) {
            values.push(s);
        }
        if let Some(extra) = &stored.extra {
            if let Ok(s) = crate::vault_commands::open_secret(key, extra) {
                values.push(s);
            }
        }
    }
    redact::Secrets::new(values)
}

/// What the window's status strip shows while a call runs.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    tool: String,
    device: String,
    pub(crate) running: bool,
    outcome: String,
}

/// A tool's raw result and what it touched, before the gate.
pub(crate) struct Raw {
    pub(crate) result: Result<String, String>,
    pub(crate) device: String,
    pub(crate) address: String,
    pub(crate) command: String,
}

/// The device, the address to dial, and the logins to try, in order.
type Prepared = (project::Device, String, Vec<(String, corelens_discover::ssh::Credentials)>);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShowArgs {
    target: String,
    command: String,
}

/// Who is asking: an MCP client (by the name it gave), the in-app chat
/// (its provider and model), or the engineer in this window.
#[derive(Debug, Clone)]
pub enum Source {
    Mcp { client: Option<String> },
    Chat { provider: String, model: String },
    Operator,
    /// A diagnosis's fix plan, proposing its steps.
    Diagnose { run: String },
}

impl Source {
    pub fn kind(&self) -> &'static str {
        match self {
            Source::Mcp { .. } => "mcp",
            Source::Chat { .. } => "chat",
            Source::Operator => "operator",
            Source::Diagnose { .. } => "diagnose",
        }
    }

    /// As the change record names the proposer.
    pub fn describe(&self) -> String {
        match self {
            Source::Mcp { client: Some(c) } => format!("{c} (MCP)"),
            Source::Mcp { client: None } => "an MCP client".into(),
            Source::Chat { provider, model } => format!("Corelens chat ({provider}, {model})"),
            Source::Operator => "the engineer".into(),
            Source::Diagnose { run } => format!("Corelens Diagnose (fix plan of run {run})"),
        }
    }
}

/// What a call needs from the window: its state, where the parser
/// templates are, the port SSH sessions dial, where to say a call has
/// started or ended (the status strip), and — for a change — the hub its
/// decision comes through, where to tell the page about it, and who asked.
pub struct Host<'a> {
    pub state: &'a AppState,
    pub templates: Option<std::path::PathBuf>,
    pub ssh_port: u16,
    pub emit: &'a (dyn Fn(&Activity) + Send + Sync),
    /// `None` where changes cannot be decided (no window).
    pub changes: Option<&'a changes::ChangeHub>,
    pub emit_change: &'a (dyn Fn(&changes::Change) + Send + Sync),
    pub source: Source,
    /// For work that outlives the call (a commit's timer).
    pub app: Option<AppHandle>,
}

/// The hostnames discovery found per address in a project, newest first:
/// what a collection run's prompts showed, and what a crawl named each
/// device it reached. A drawing may never have been given them.
pub(crate) fn discovered_names(conn: &rusqlite::Connection, project_id: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Ok(mut st) = conn.prepare(
        "SELECT d.host, d.prompt FROM collection_devices d JOIN collection_runs r ON r.id = d.run_id WHERE r.project_id = ?1 ORDER BY d.collected_at DESC LIMIT 5000",
    ) {
        if let Ok(rows) = st.query_map([project_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
            out.extend(rows.flatten().map(|(host, prompt)| (host, project::hostname_from_prompt(&prompt))));
        }
    }
    if let Ok(mut st) = conn.prepare(
        "SELECT c.device FROM crawl_run_devices c JOIN crawl_runs r ON r.id = c.run_id WHERE r.project_id = ?1 ORDER BY r.taken_at DESC LIMIT 5000",
    ) {
        if let Ok(rows) = st.query_map([project_id], |r| r.get::<_, String>(0)) {
            for json in rows.flatten() {
                let v: serde_json::Value = serde_json::from_str(&json).unwrap_or_default();
                let (host, name) = (v["address"].as_str().unwrap_or(""), v["hostname"].as_str().unwrap_or(""));
                out.push((host.to_string(), name.to_string()));
            }
        }
    }
    out.retain(|(h, n)| !h.trim().is_empty() && !n.trim().is_empty());
    out
}

/// The device a call names, the address to dial, and the logins to try:
/// the device's own first, then the project's.
pub(crate) fn login_for(state: &AppState, project_id: &str, target: &str) -> Result<Prepared, String> {
    // The logins below are the open project's; a device of any other is
    // given none of them.
    if open_project(state).as_deref() != Some(project_id) {
        return Err("That belongs to a project other than the one that is open.".into());
    }
    let (package, names) = {
        let conn = state.db.lock().map_err(db_err)?;
        let package = db::load_project(&conn, project_id).map_err(db_err)?.ok_or("The project open in Corelens could not be read.")?;
        (package, discovered_names(&conn, project_id))
    };
    let mut all = project::devices(&package.document);
    project::with_discovered_names(&mut all, &names);
    let device = project::resolve(&all, target)?.clone();
    let address = device.target().ok_or_else(|| format!("{} has no address in the project, so Corelens cannot reach it.", device.label()))?;
    if state.vault_key.lock().map(|k| k.is_none()).unwrap_or(true) {
        return Err("The vault in Corelens is locked, so no login can be used. The engineer unlocks it in the Corelens window, then ask again.".into());
    }
    let first = Some(device.field("sshCredentialId").to_string())
        .filter(|c| !c.is_empty() && crate::vault_commands::credential_exists(state, c))
        .or_else(|| crate::vault_commands::project_login_order(state, &[], None).into_iter().find(|id| crate::vault_commands::credential_exists(state, id)))
        .ok_or_else(|| format!("No login is saved for {} or for the project, so Corelens cannot log in to it.", device.label()))?;
    let chain = crate::vault_commands::ssh_login_chain(state, &first)?;
    Ok((device, address, chain))
}

async fn run_show(host: &Host<'_>, project_id: &str, arguments: &Value) -> Raw {
    let mut raw = Raw { result: Err(String::new()), device: String::new(), address: String::new(), command: String::new() };
    let args: ShowArgs = match tools::args("run_show_command", arguments) {
        Ok(a) => a,
        Err(e) => {
            raw.result = Err(e);
            return raw;
        }
    };
    raw.command = args.command.trim().to_string();
    let state = host.state;
    if let Err(why) = show::precheck(&args.command) {
        let body = json!({ "tool": "run_show_command", "target": args.target, "command": raw.command, "why": why });
        ledger::note_logged(state, &vault_secrets(state), Some(project_id), "refused", &host.source.describe(), body);
    }
    let prepared = show::precheck(&args.command).and_then(|_| login_for(state, project_id, &args.target));
    let (device, address, chain) = match prepared {
        Ok(p) => p,
        Err(e) => {
            raw.result = Err(e);
            return raw;
        }
    };
    raw.device = device.label().to_string();
    raw.address = address.clone();
    let store = match crate::discovery::load_host_keys(state) {
        Ok(s) => s,
        Err(e) => {
            raw.result = Err(e);
            return raw;
        }
    };
    let logins: Vec<_> = chain.iter().map(|(_, c)| c.clone()).collect();
    for (id, _) in chain.iter().take(1) {
        crate::vault_commands::note_use(state, id, "Claude: read-only show command", &address);
    }
    let ran = show::run(device.label(), &address, host.ssh_port, &logins, &args.command, Arc::clone(&store), host.templates.as_deref()).await;
    crate::discovery::persist_host_keys_to(state, &store);
    raw.result = ran.map(|r| r.text);
    raw
}

fn run_read(state: &AppState, project_id: &str, tool: &str, arguments: &Value) -> Raw {
    let device = arguments.get("target").and_then(Value::as_str).unwrap_or("").to_string();
    let result = (|| -> Result<String, String> {
        // The vault before the database, as everywhere else, or two calls
        // at once can each hold the lock the other is waiting for.
        let vault_unlocked = state.vault_key.lock().map(|k| k.is_some()).unwrap_or(false);
        let conn = state.db.lock().map_err(db_err)?;
        let package = db::load_project(&conn, project_id).map_err(db_err)?.ok_or("The project open in Corelens could not be read.")?;
        let backup_root = db::project_settings(&conn, project_id).map_err(db_err)?.get("backupFolder").cloned().map(std::path::PathBuf::from);
        let ctx = tools::Ctx { conn: &conn, project: &package, backup_root, vault_unlocked };
        tools::run(&ctx, tool, arguments)
    })();
    Raw { result, device, address: String::new(), command: String::new() }
}

/// Whether a call reaches devices only inside an approved investigation:
/// an assistant's, over the bridge or in the chat. The engineer's own work
/// and a diagnosis's fix plan do not.
fn needs_investigation(source: &Source) -> bool {
    matches!(source, Source::Mcp { .. } | Source::Chat { .. })
}

/// The investigation a device-touching call names, admitted for the devices
/// it would touch.
fn investigated<'h>(host: &Host<'h>, project_id: &str, arguments: &Value, diagnosis: bool) -> Result<investigations::Ticket<'h>, String> {
    let names: Vec<String> = if diagnosis {
        arguments.get("targets").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
    } else {
        arguments.get("target").and_then(Value::as_str).map(|t| vec![t.to_string()]).unwrap_or_default()
    };
    let labels = {
        let conn = host.state.db.lock().map_err(db_err)?;
        let package = db::load_project(&conn, project_id).map_err(db_err)?.ok_or("The project open in Corelens could not be read.")?;
        let all = project::devices(&package.document);
        names.iter().map(|n| project::resolve(&all, n).map(|d| d.label().to_string())).collect::<Result<Vec<_>, _>>()?
    };
    investigations::admit(host, project_id, arguments, &labels)
}

/// A call's arguments without the investigation, for the tool behind it.
fn without_investigation(arguments: &Value) -> Value {
    let mut a = arguments.clone();
    if let Some(o) = a.as_object_mut() {
        o.remove("investigation_id");
    }
    a
}

/// A diagnosis inside an investigation: its devices (all of them when none
/// are named), each held to an equal share of the budget left.
fn diagnosis_inside(ticket: &investigations::Ticket<'_>, arguments: &Value) -> Result<Value, String> {
    let scope = arguments.get("scope").and_then(Value::as_str).unwrap_or("devices");
    if !matches!(scope, "devices" | "device") {
        return Err(format!("Inside an investigation a diagnosis covers its devices: use scope devices (with targets among {}, or none for all of them).", ticket.devices.join(", ")));
    }
    let mut args = without_investigation(arguments);
    let targets: Vec<String> = args.get("targets").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).filter(|t: &Vec<String>| !t.is_empty()).unwrap_or_else(|| ticket.devices.clone());
    let share = ticket.left as usize / targets.len().max(1);
    if share < crate::diagnose::MIN_BUDGET {
        return Err(format!(
            "The investigation has {} commands left, under {} per device for {} device(s). Its budget cannot grow: name fewer devices, or propose a new investigation.",
            ticket.left,
            crate::diagnose::MIN_BUDGET,
            targets.len()
        ));
    }
    let asked = args.get("budget").and_then(Value::as_u64).map(|b| b as usize).unwrap_or(usize::MAX);
    args["scope"] = json!("devices");
    args["targets"] = json!(targets);
    args["budget"] = json!(asked.min(share));
    Ok(args)
}

/// The commands the project's newest diagnosis sent.
fn commands_of_latest(state: &AppState, project_id: &str) -> u32 {
    state.db.lock().ok().and_then(|c| crate::diagnose::store::latest_project(&c, project_id).ok().flatten()).map(|r| r.devices.iter().map(|d| d.commands_run as u32).sum()).unwrap_or(0)
}

/// One call from a client, start to finish.
pub async fn execute(host: &Host<'_>, tool: &str, arguments: Value) -> Outcome {
    execute_traced(host, tool, arguments, &|_| {}).await.0
}

/// [`execute`], telling `recorded` the id of the investigation the call
/// proposes as soon as it is recorded, before the engineer decides, and
/// returning it as well (whatever the engineer then decided).
pub async fn execute_traced(host: &Host<'_>, tool: &str, arguments: Value, recorded: &(dyn Fn(&str) + Sync)) -> (Outcome, Option<String>) {
    let started = now_ms();
    let mut proposed = None;
    let state = host.state;
    // Taken once: the bridge's refusal and the tool both go by it, and the
    // result is handed back only if it still holds when the call ends.
    let scope = Scope::now(state);
    if matches!(host.source, Source::Mcp { .. }) {
        if let Some(refused) = refused_in(state, tool, &scope) {
            return (refused, None);
        }
    }
    let project_id = scope.project.clone();
    let device_arg = arguments.get("target").and_then(Value::as_str).unwrap_or("").to_string();
    (host.emit)(&Activity { tool: tool.into(), device: device_arg.clone(), running: true, outcome: String::new() });
    // A tool that reaches a device or proposes something is refused while
    // the application is read-only; the ones that only read are not.
    let read_only = if crate::licence::DEVICE_TOOLS.contains(&tool) { crate::licence::permit(state, crate::licence::Action::AiTool).err() } else { None };
    // The investigation the call was part of, for its audit row: the one
    // it proposes, the one it closes, or the one it was admitted under.
    let mut investigation = None;
    let raw = match &project_id {
        _ if read_only.is_some() => Raw { result: Err(read_only.clone().unwrap_or_default()), device: device_arg.clone(), address: String::new(), command: String::new() },
        None => Raw { result: Err("No project is open in Corelens. The engineer opens the customer's project in the Corelens window; then ask again.".into()), device: device_arg, address: String::new(), command: String::new() },
        Some(p) if tool == "propose_investigation" => {
            let (raw, id) = investigations::propose(host, p, &arguments, recorded).await;
            proposed = id;
            investigation.clone_from(&proposed);
            raw
        }
        Some(p) if tool == "close_investigation" => {
            let raw = investigations::close_tool(host, p, &arguments);
            if raw.result.is_ok() {
                investigation = arguments.get("investigation_id").and_then(Value::as_str).map(|s| s.trim().to_string());
            }
            raw
        }
        Some(p) if tool == "run_show_command" && needs_investigation(&host.source) => match investigated(host, p, &arguments, false) {
            Ok(ticket) => {
                investigation = Some(ticket.id.clone());
                let raw = run_show(host, p, &without_investigation(&arguments)).await;
                if raw.result.is_ok() {
                    investigations::spend(host, &ticket.id, 1);
                }
                raw
            }
            Err(e) => Raw { result: Err(e), device: device_arg.clone(), address: String::new(), command: String::new() },
        },
        Some(p) if tool == "run_diagnostic" && needs_investigation(&host.source) => match investigated(host, p, &arguments, true) {
            Ok(ticket) => match diagnosis_inside(&ticket, &arguments) {
                Ok(args) => {
                    investigation = Some(ticket.id.clone());
                    let raw = crate::diagnose::tool(host, p, &args).await;
                    investigations::spend(host, &ticket.id, commands_of_latest(state, p));
                    raw
                }
                Err(e) => Raw { result: Err(e), device: String::new(), address: String::new(), command: String::new() },
            },
            Err(e) => Raw { result: Err(e), device: String::new(), address: String::new(), command: String::new() },
        },
        Some(p) if tool == "run_show_command" => run_show(host, p, &arguments).await,
        Some(p) if tool == "propose_config_change" => changes::propose(host, p, &arguments).await,
        Some(p) if tool == "propose_save_config" => changes::propose_save(host, p, &arguments).await,
        Some(_) if tool == "get_change_status" => changes::status(host, &arguments).await,
        Some(p) if tool == "run_diagnostic" => crate::diagnose::tool(host, p, &arguments).await,
        Some(p) if tool == "get_diagnosis" => crate::diagnose::get_tool(host, p, &arguments),
        Some(p) if tool == "get_evidence" => Raw { result: crate::ai::grounding::evidence_tool(state, p, &arguments), device: String::new(), address: String::new(), command: String::new() },
        Some(p) if tool == "write_report" => Raw { result: crate::asbuilt::report_tool(host, p, &arguments), device: String::new(), address: String::new(), command: String::new() },
        Some(p) if tool == "trace_path" => Raw { result: crate::collection::path_tool(state, p, &arguments), device: String::new(), address: String::new(), command: String::new() },
        Some(p) if tool == "history" => Raw { result: crate::timetravel::history_tool(state, host.app.as_ref(), p, &arguments), device: String::new(), address: String::new(), command: String::new() },
        Some(p) if crate::library::TOOLS.contains(&tool) => crate::library::tool(host, p, tool, &arguments),
        Some(p) => run_read(state, p, tool, &arguments),
    };
    // Another project opened, or local only turned on or off, while the
    // call ran: what it found is not handed on. It came from a project, or
    // under a setting, that no longer holds, and goes nowhere but the
    // record that it was refused.
    let raw = match Scope::now(state) {
        now if now.reaches_as(&scope) => raw,
        now => Raw { result: Err(dropped_because(&scope, &now).into()), device: raw.device, address: raw.address, command: raw.command },
    };
    let secrets = vault_secrets(state);
    let (outcome, kind) = match raw.result {
        Ok(text) => match redact::gate(&text, &secrets) {
            Ok(clean) => (Outcome::ok(corelens_mcp::tools::cap(clean)), "ok"),
            Err(redact::Withheld) => (Outcome::error(redact::WITHHELD), "withheld"),
        },
        Err(message) => match redact::gate(&message, &secrets) {
            Ok(clean) => (Outcome::error(clean), "error"),
            Err(redact::Withheld) => (Outcome::error(redact::WITHHELD), "withheld"),
        },
    };
    let entry = audit::Entry {
        at_ms: started,
        project_id: project_id.clone(),
        tool: tool.into(),
        // Each value through the gate on its own first: the rules that know a
        // secret by its keyword begin at the start of a line, which a value
        // inside one line of JSON never is.
        arguments: redact::gate(&ledger::gated(arguments.clone(), &secrets).to_string(), &secrets).unwrap_or_else(|_| "{withheld}".into()),
        device: raw.device.clone(),
        address: raw.address,
        command: raw.command,
        outcome: kind.into(),
        result: outcome.text.clone(),
        bytes: outcome.text.len() as i64,
        duration_ms: now_ms() - started,
        investigation_id: investigation,
        ..Default::default()
    };
    if let Ok(conn) = state.db.lock() {
        let _ = audit::record(&conn, &entry);
        let _ = audit::prune(&conn, now_ms());
    }
    // The ledger keeps that the call was made and what it came to; the
    // text itself stays in the activity list, which is pruned.
    ledger::note_logged(
        state,
        &secrets,
        project_id.as_deref(),
        "tool.call",
        &host.source.describe(),
        json!({
            "tool": tool,
            "source": host.source.kind(),
            "outcome": kind,
            "device": entry.device,
            "address": entry.address,
            "command": entry.command,
            "arguments": ledger::digest(&entry.arguments),
            "result": ledger::digest(&entry.result),
            "durationMs": entry.duration_ms,
        }),
    );
    crate::applog::verbose_with("mcp", || format!("{tool} via {}: {kind}, {} bytes, {} ms", host.source.kind(), entry.bytes, entry.duration_ms));
    (host.emit)(&Activity { tool: tool.into(), device: raw.device, running: false, outcome: kind.into() });
    (outcome, proposed)
}

struct AppBackend {
    app: AppHandle,
}

impl Backend for AppBackend {
    fn call<'a>(&'a self, tool: &'a str, arguments: Value, client: Option<&'a str>) -> BoxFuture<'a, Outcome> {
        Box::pin(async move {
            let state = self.app.state::<AppState>();
            // The listener is stopped while local only is on; a call that
            // still arrives is refused by `execute_traced` as well, and
            // written down.
            let hub = self.app.state::<changes::ChangeHub>();
            let emit = |a: &Activity| {
                let _ = self.app.emit("corelens://mcp-activity", a);
            };
            let emit_change = |c: &changes::Change| {
                let _ = self.app.emit(changes::EVENT, c);
            };
            let host = Host {
                state: state.inner(),
                templates: crate::collection::templates_dir(&self.app).ok(),
                ssh_port: 22,
                emit: &emit,
                changes: Some(hub.inner()),
                emit_change: &emit_change,
                source: Source::Mcp { client: client.map(str::to_string) },
                app: Some(self.app.clone()),
            };
            execute(&host, tool, arguments).await
        })
    }
}

async fn start(app: &AppHandle) -> Result<(), String> {
    let mcp = app.state::<McpState>();
    let mut slot = mcp.listening.lock().await;
    if slot.is_some() {
        return Ok(());
    }
    let endpoint = corelens_mcp::bridge::endpoint(&db::data_dir());
    let backend: Arc<dyn Backend> = Arc::new(AppBackend { app: app.clone() });
    let result = corelens_mcp::bridge::listen(endpoint, backend).await.map_err(|e| format!("The AI bridge could not start: {e}"));
    let error = result.as_ref().err().cloned();
    if let Ok(l) = result {
        *slot = Some(l);
    }
    if let Ok(mut e) = mcp.error.lock() {
        e.clone_from(&error);
    }
    error.map_or(Ok(()), Err)
}

async fn stop(app: &AppHandle) {
    let mcp = app.state::<McpState>();
    let taken = mcp.listening.lock().await.take();
    if let Some(l) = taken {
        l.stop().await;
    }
}

/// What a call is made under: the project open, its workspace, and local
/// only as it is for them. Taken once at the start of a call and compared
/// at its end.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Scope {
    pub project: Option<String>,
    pub workspace: Option<String>,
    pub local_only: crate::ai::LocalOnly,
}

impl Scope {
    /// As it is now. The project and its workspace are read together, in
    /// the order `set_open_project` writes them, so the two always belong
    /// to each other.
    pub fn now(state: &AppState) -> Scope {
        let (project, workspace) = {
            let project = state.open_project.lock().ok().and_then(|p| p.clone()).filter(|p| !p.trim().is_empty());
            let workspace = state.open_workspace.lock().ok().and_then(|w| w.clone());
            (project, workspace)
        };
        let workspace = workspace.filter(|_| project.is_some());
        // An unreadable database counts as local only: nothing goes out
        // for want of reading the switch.
        let local_only = state.db.lock().map(|c| crate::ai::local_only_in(&c, workspace.as_deref())).unwrap_or(crate::ai::LocalOnly { app: true, workspace: true });
        Scope { project, workspace, local_only }
    }

    /// Whether a call begun under `then` may hand back what it found now:
    /// the same project, and local only neither turned on nor off.
    pub fn reaches_as(&self, then: &Scope) -> bool {
        self.project == then.project && self.local_only.on() == then.local_only.on()
    }
}

/// Why a call's result was dropped at its end.
fn dropped_because(then: &Scope, now: &Scope) -> &'static str {
    if now.project != then.project {
        "Refused: the project open in Corelens changed while this call ran, so its result was dropped. Ask again in the project open now."
    } else if now.local_only.on() {
        corelens_mcp::bridge::LOCAL_ONLY
    } else {
        "Refused: local only was turned off while this call ran, so its result was dropped. Ask again."
    }
}

/// Whether local only is on for the open project: the bridge is then off.
pub(crate) fn local_only(state: &AppState) -> bool {
    Scope::now(state).local_only.on()
}

/// A bridge call refused because local only is on, written down; none
/// while it is off.
#[cfg(test)]
pub(crate) fn refusal(state: &AppState, tool: &str) -> Option<Outcome> {
    refused_in(state, tool, &Scope::now(state))
}

/// The same, under a scope already taken.
fn refused_in(state: &AppState, tool: &str, scope: &Scope) -> Option<Outcome> {
    if !scope.local_only.on() {
        return None;
    }
    if let Ok(conn) = state.db.lock() {
        let _ = audit::record(&conn, &audit::Entry { at_ms: now_ms(), tool: tool.into(), outcome: "error".into(), result: corelens_mcp::bridge::LOCAL_ONLY.into(), project_id: scope.project.clone(), ..Default::default() });
    }
    let body = json!({ "tool": tool, "why": "local only is on" });
    ledger::note_logged(state, &redact::Secrets::default(), scope.project.as_deref(), "refused", "an MCP client", body);
    Some(Outcome::error(corelens_mcp::bridge::LOCAL_ONLY))
}

/// Held while local only is changed and followed — a switch turned, a
/// project opened, a project moved — so two changes never interleave and
/// each is measured against the one before it.
static LOCAL_ONLY_SWITCHING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Taken first, before any other lock, by everything that may change
/// local only for the open project.
pub(crate) fn local_only_switching() -> std::sync::MutexGuard<'static, ()> {
    LOCAL_ONLY_SWITCHING.lock().unwrap_or_else(|e| e.into_inner())
}

/// What changed local only, or may have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// This computer's switch, in Settings → AI.
    App,
    /// The switch of the open project's workspace.
    Workspace,
    /// Another project opened, or the start screen.
    Opened,
    /// The open project moved to another workspace.
    Moved,
}

/// The marker the `--mcp` proxy reads, as local only now is: present
/// exactly while it is on. Read and written under one lock, so the last
/// writer writes what holds now.
fn mark_local_only(state: &AppState, data_dir: &std::path::Path) -> bool {
    static MARKING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _marking = MARKING.lock().unwrap_or_else(|e| e.into_inner());
    let on = local_only(state);
    let file = corelens_mcp::bridge::endpoint(data_dir).local_only_file;
    let _ = if on { std::fs::write(&file, b"local only\n") } else { std::fs::remove_file(&file).or(Ok(())) };
    on
}

fn workspace_name(conn: &rusqlite::Connection, id: &str) -> String {
    conn.query_row("SELECT name FROM workspaces WHERE id = ?1", [id], |r| r.get::<_, String>(0)).unwrap_or_else(|_| "that has been removed".into())
}

/// The row a change of local only is written down as, if it is one.
///
/// This computer's switch is a row of its own each time it is turned, as
/// is the open workspace's. Opening a project, or moving the open one, is
/// a row only where it turns local only on or off, and then one: it names
/// the workspace, and is kept with that project, so a workspace's name is
/// never listed in another's activity.
fn local_only_row(conn: &rusqlite::Connection, cause: Cause, before: &Scope, after: &Scope) -> Option<audit::Entry> {
    let on = after.local_only.on();
    let effect = if on {
        "the chat uses Ollama on this computer only, and the AI bridge is off and refuses every call."
    } else {
        "the chat may use the provider chosen, and the AI bridge follows its own switch again."
    };
    let named = |w: &Option<String>| w.as_deref().map(|w| workspace_name(conn, w));
    let (project_id, arguments, result) = match cause {
        Cause::App if before.local_only.app != after.local_only.app => {
            let turned = if after.local_only.app { "on" } else { "off" };
            let result = match (after.local_only.app, on) {
                (true, _) => format!("Local only turned on for every workspace: {effect}"),
                (false, false) => format!("Local only turned off for every workspace: {effect}"),
                (false, true) => "Local only turned off for every workspace; the open project's workspace keeps it on, so the chat still uses Ollama on this computer only and the AI bridge stays off.".to_string(),
            };
            (None, turned, result)
        }
        Cause::Workspace if before.local_only.workspace != after.local_only.workspace && after.project.is_some() => {
            let name = named(&after.workspace).unwrap_or_default();
            let turned = if after.local_only.workspace { "on" } else { "off" };
            let result = match (after.local_only.workspace, on) {
                (true, _) => format!("Local only turned on for workspace {name}: {effect}"),
                (false, false) => format!("Local only turned off for workspace {name}: {effect}"),
                (false, true) => format!("Local only turned off for workspace {name}; it stays on for every workspace in Settings → AI."),
            };
            (after.project.clone(), turned, result)
        }
        Cause::Opened | Cause::Moved if before.local_only.on() != on => {
            let turned = if on { "on" } else { "off" };
            let result = match (&after.project, cause) {
                (Some(_), Cause::Moved) => format!("The open project moved to workspace {}, so local only is {turned}: {effect}", named(&after.workspace).unwrap_or_default()),
                (Some(_), _) => format!("A project of workspace {} opened, so local only is {turned}: {effect}", named(&after.workspace).unwrap_or_default()),
                (None, _) => format!("A project of workspace {} closed, so local only is {turned}: {effect}", named(&before.workspace).unwrap_or_default()),
            };
            (after.project.clone().or_else(|| before.project.clone()), turned, result)
        }
        _ => return None,
    };
    Some(audit::Entry { at_ms: now_ms(), project_id, tool: audit::LOCAL_ONLY_TOOL.into(), arguments: arguments.into(), outcome: "ok".into(), result, ..Default::default() })
}

/// What follows at once from a change that may have turned local only on
/// or off: the proxy's marker rewritten, and the change written to the
/// audit log and the ledger. Says whether local only itself went on or off,
/// which is when the listener has to follow.
pub(crate) fn local_only_noted(state: &AppState, data_dir: &std::path::Path, cause: Cause, before: &Scope, after: &Scope) -> bool {
    mark_local_only(state, data_dir);
    let row = state.db.lock().ok().and_then(|c| {
        let row = local_only_row(&c, cause, before, after)?;
        let _ = audit::record(&c, &row);
        Some(row)
    });
    if let Some(row) = row {
        let body = json!({ "on": after.local_only.on(), "app": after.local_only.app, "workspace": after.workspace, "workspaceOn": after.local_only.workspace, "cause": format!("{cause:?}").to_lowercase(), "osAccount": ledger::os_account() });
        ledger::note_logged(state, &redact::Secrets::default(), row.project_id.as_deref(), "local_only", "the engineer", body);
    }
    before.local_only.on() != after.local_only.on()
}

/// A change that may have turned local only on or off, followed: the
/// marker, the audit row, and the listener stopped or started again.
pub fn local_only_followed(app: &AppHandle, cause: Cause, before: &Scope, after: &Scope) {
    if local_only_noted(&app.state::<AppState>(), &db::data_dir(), cause, before, after) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let backend: Arc<dyn Backend> = Arc::new(AppBackend { app: app.clone() });
            follow_settings(&app.state::<McpState>(), &app.state::<AppState>(), corelens_mcp::bridge::endpoint(&db::data_dir()), backend).await;
        });
    }
}

/// Brings the listener into line with the settings as they are when it
/// runs, not as they were when it was asked to: off while local only is
/// on, whatever else is; listening where its own switch is on and local
/// only is off. Done under the listener's lock, so however several of
/// these are interleaved, the last leaves what holds now.
pub(crate) async fn follow_settings(mcp: &McpState, state: &AppState, endpoint: corelens_mcp::bridge::Endpoint, backend: Arc<dyn Backend>) {
    let mut slot = mcp.listening.lock().await;
    if local_only(state) {
        if let Some(l) = slot.take() {
            l.stop().await;
        }
        return;
    }
    if slot.is_none() && enabled(state) {
        let result = corelens_mcp::bridge::listen(endpoint, backend).await.map_err(|e| format!("The AI bridge could not start: {e}"));
        let error = result.as_ref().err().cloned();
        if let Ok(l) = result {
            *slot = Some(l);
        }
        if let Ok(mut e) = mcp.error.lock() {
            e.clone_from(&error);
        }
    }
}

fn enabled(state: &AppState) -> bool {
    state.db.lock().ok().and_then(|c| db::all_settings(&c).ok()).and_then(|s| s.get(SETTING).cloned()).as_deref() == Some("1")
}

/// Starts the bridge at launch when it was left on. No project is open
/// yet, so local only is this computer's switch.
pub fn on_startup(app: &AppHandle) {
    let local = mark_local_only(&app.state::<AppState>(), &db::data_dir());
    if enabled(&app.state::<AppState>()) && !local {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let _ = start(&app).await;
        });
    }
}

/// What Settings → AI shows.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpStatus {
    pub enabled: bool,
    /// Local only is on: the bridge is off and cannot be switched on.
    pub local_only: bool,
    pub listening: bool,
    pub error: Option<String>,
    /// This installation's executable, as a client must be told to start it.
    pub executable: String,
    /// What each MCP client needs to start this executable, ready to paste.
    pub setups: Vec<ClientSetup>,
}

/// One client's setup: a command to run once or the entry for its
/// configuration file. The label and the instructions around it are the
/// front end's, by `client`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientSetup {
    pub client: &'static str,
    pub text: String,
}

/// The setup text for an executable at `exe`, one per client, in the
/// order the dropdown lists them. Every client is told the same thing —
/// start `exe` with `--mcp` over stdio — in its own file format.
pub fn setup_text(exe: &str) -> Vec<ClientSetup> {
    let quoted = if exe.contains(' ') { format!("\"{exe}\"") } else { exe.to_string() };
    let pretty = |v: Value| serde_json::to_string_pretty(&v).unwrap_or_default();
    // The common `mcpServers` shape (Claude Desktop, Cursor, Windsurf, Gemini CLI).
    let mcp_servers = pretty(json!({ "mcpServers": { "corelens": { "command": exe, "args": ["--mcp"] } } }));
    // VS Code, Visual Studio and JetBrains read `servers` with a type.
    let servers = pretty(json!({ "servers": { "corelens": { "type": "stdio", "command": exe, "args": ["--mcp"] } } }));
    // VS Code's chat on the Copilot CLI agent reads Copilot's own file
    // (`~/.copilot/mcp-config.json`), not the editor's: `mcpServers`, each
    // entry with a type and the tools it may offer.
    let copilot_file = pretty(json!({ "mcpServers": { "corelens": { "type": "stdio", "command": exe, "args": ["--mcp"], "tools": ["*"] } } }));
    // A JSON string is a valid TOML basic string: the same escapes.
    let toml_exe = serde_json::to_string(exe).unwrap_or_default();
    let setups = [
        ("claudeCode", format!("claude mcp add --transport stdio --scope user corelens -- {quoted} --mcp")),
        ("claudeDesktop", mcp_servers.clone()),
        ("vscode", servers.clone()),
        ("vscodeCli", copilot_file),
        ("copilotCli", format!("copilot mcp add corelens -- {quoted} --mcp")),
        ("visualStudio", servers),
        ("codex", format!("[mcp_servers.corelens]\ncommand = {toml_exe}\nargs = [\"--mcp\"]")),
        ("cursor", mcp_servers.clone()),
        ("windsurf", mcp_servers.clone()),
        ("gemini", mcp_servers),
        ("other", format!("{quoted} --mcp")),
    ];
    setups.into_iter().map(|(client, text)| ClientSetup { client, text }).collect()
}

async fn status_of(app: &AppHandle) -> McpStatus {
    let state = app.state::<AppState>();
    let mcp = app.state::<McpState>();
    let listening = mcp.listening.lock().await.is_some();
    let executable = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let setups = setup_text(&executable);
    let local = local_only(&state);
    McpStatus { enabled: enabled(&state) && !local, local_only: local, listening: listening && !local, error: mcp.error.lock().ok().and_then(|e| e.clone()), executable, setups }
}

#[tauri::command]
pub async fn mcp_status(app: AppHandle) -> CmdResult<McpStatus> {
    Ok(status_of(&app).await)
}

/// Turns the bridge on or off, and remembers which.
#[tauri::command]
pub async fn mcp_set_enabled(app: AppHandle, enabled: bool) -> CmdResult<McpStatus> {
    if enabled {
        let local_only = Scope::now(&app.state::<AppState>()).local_only;
        if local_only.app {
            return Err("Local only is on, so the AI bridge stays off. Turn Local only off in Settings → AI to use it.".into());
        }
        if local_only.workspace {
            return Err("Local only is on for the workspace of the project open, so the AI bridge stays off. Turn it off for the workspace, or open a project of another workspace.".into());
        }
    }
    {
        let state = app.state::<AppState>();
        let conn = state.db.lock().map_err(db_err)?;
        db::set_setting(&conn, SETTING, if enabled { Some("1") } else { None }).map_err(db_err)?;
    }
    if enabled {
        // A failure to listen is reported in the status, not as an error:
        // the switch stays on, and the reason is shown beside it.
        let _ = start(&app).await;
    } else {
        stop(&app).await;
        if let Ok(mut e) = app.state::<McpState>().error.lock() {
            *e = None;
        }
    }
    Ok(status_of(&app).await)
}

/// The open project's investigations, newest first, and the live session.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InvestigationsView {
    pub items: Vec<investigations::Investigation>,
    pub live: Option<investigations::Live>,
    /// Whether each proposed one is still waiting for a decision.
    pub waiting: Vec<String>,
    /// What each listed investigation has used, by its id.
    pub summaries: std::collections::HashMap<String, investigation_cost::Summary>,
    /// The chat's answers over every investigation of the project, each
    /// counted once however many investigations it worked on.
    pub chat_total: Option<investigation_cost::ChatCost>,
}

fn investigations_view(state: &AppState, hub: &changes::ChangeHub) -> CmdResult<InvestigationsView> {
    let Some(project) = open_project(state) else { return Ok(InvestigationsView { items: Vec::new(), live: None, waiting: Vec::new(), summaries: Default::default(), chat_total: None }) };
    let live = investigations::live_now(state, &hub.investigations).filter(|l| l.project_id == project);
    let (items, summaries, total) = {
        let conn = state.db.lock().map_err(db_err)?;
        let items = investigations::list(&conn, &project, 50).map_err(db_err)?;
        let summaries = items.iter().map(|i| investigation_cost::summary(&conn, i).map(|s| (i.id.clone(), s))).collect::<rusqlite::Result<_>>().map_err(db_err)?;
        (items, summaries, investigation_cost::project_total(&conn, &project).map_err(db_err)?)
    };
    let waiting = items.iter().filter(|i| i.state == investigations::State::Proposed && hub.investigations.is_waiting(&i.id)).map(|i| i.id.clone()).collect();
    Ok(InvestigationsView { items, live, waiting, summaries, chat_total: (total.answers > 0).then_some(total) })
}

#[tauri::command(async)]
pub fn investigation_list(state: State<'_, AppState>, hub: State<'_, changes::ChangeHub>) -> CmdResult<InvestigationsView> {
    investigations_view(&state, &hub)
}

/// The engineer's decision on a proposed investigation.
#[tauri::command(async)]
pub fn investigation_decide(state: State<'_, AppState>, hub: State<'_, changes::ChangeHub>, id: String, approve: bool, note: Option<String>) -> CmdResult<InvestigationsView> {
    if approve {
        crate::licence::permit(&state, crate::licence::Action::Investigation)?;
    }
    hub.investigations.decide(&id, approve, note.as_deref().unwrap_or("").trim())?;
    investigations_view(&state, &hub)
}

#[tauri::command(async)]
pub fn investigation_close(state: State<'_, AppState>, hub: State<'_, changes::ChangeHub>, id: String) -> CmdResult<InvestigationsView> {
    let project = open_project(&state).ok_or("Open a project first.")?;
    investigations::close(&state, Some(&hub.investigations), &project, &id, "the engineer")?;
    investigations_view(&state, &hub)
}

/// Starts a live session for the open project: only from the window.
#[tauri::command(async)]
pub fn live_session_start(state: State<'_, AppState>, hub: State<'_, changes::ChangeHub>, devices: Vec<String>, minutes: Option<i64>) -> CmdResult<InvestigationsView> {
    crate::licence::permit(&state, crate::licence::Action::LiveSession)?;
    let project = open_project(&state).ok_or("Open a project first.")?;
    investigations::start_live(&state, &hub.investigations, &project, &devices, minutes)?;
    investigations_view(&state, &hub)
}

#[tauri::command(async)]
pub fn live_session_stop(state: State<'_, AppState>, hub: State<'_, changes::ChangeHub>) -> CmdResult<InvestigationsView> {
    investigations::stop_live(&state, &hub.investigations, "stopped by the engineer");
    investigations_view(&state, &hub)
}

/// The open project's audit log, newest first. Another project's is never
/// listed: what an assistant ran names that customer's devices.
/// `all_projects` is refused; clearing every project's stays possible.
#[tauri::command(async)]
pub fn mcp_activity(state: State<'_, AppState>, all_projects: bool, limit: Option<i64>) -> CmdResult<Vec<audit::Entry>> {
    if all_projects {
        return Err("Only the open project's activity is shown.".into());
    }
    let Some(project) = open_project(&state) else { return Ok(Vec::new()) };
    let conn = state.db.lock().map_err(db_err)?;
    audit::list(&conn, Some(&project), limit.unwrap_or(200).clamp(1, 5000)).map_err(db_err)
}

/// Clears the open project's activity list, or every project's. Only the
/// list: the ledger's records of those calls stay, kept by age alone.
#[tauri::command(async)]
pub fn mcp_clear_activity(state: State<'_, AppState>, all_projects: bool) -> CmdResult<usize> {
    clear_activity(&state, all_projects)
}

fn clear_activity(state: &AppState, all_projects: bool) -> CmdResult<usize> {
    let project = if all_projects { None } else { open_project(state) };
    if !all_projects && project.is_none() {
        return Ok(0);
    }
    let conn = state.db.lock().map_err(db_err)?;
    audit::clear(&conn, project.as_deref()).map_err(db_err)
}

/// The open project's audit log as a change record (Markdown), for the
/// page to save through the native dialog.
#[tauri::command(async)]
pub fn mcp_change_record(state: State<'_, AppState>) -> CmdResult<String> {
    let project = open_project(&state).ok_or("Open the project whose record you want first.")?;
    ledger_sign::checkpoint_logged(&state, &ledger::project_chain(&project), "export");
    let conn = state.db.lock().map_err(db_err)?;
    let name = db::load_project(&conn, &project).map_err(db_err)?.map(|p| p.meta.name).unwrap_or_default();
    let entries = audit::list(&conn, Some(&project), 100_000).map_err(db_err)?;
    Ok(audit::change_record(&name, &entries))
}

/// The open project's audit log for a program to read: `jsonl`, one JSON
/// object a line, or `csv`. Only the open project's rows, and the local-only
/// changes that belong to none, as the activity list shows them.
#[tauri::command(async)]
pub fn mcp_activity_export(state: State<'_, AppState>, format: String) -> CmdResult<String> {
    activity_export(&state, &format)
}

/// What [`mcp_activity_export`] returns. Each row was cleaned when it was
/// written; its text passes the gate again on the way out, with the
/// secrets the vault holds now, so a row written before a rule or a login
/// existed carries neither out. Text the gate would withhold is replaced.
fn activity_export(state: &AppState, format: &str) -> CmdResult<String> {
    if !matches!(format, "jsonl" | "csv") {
        return Err(format!("The activity exports as jsonl or csv, not {format:?}."));
    }
    let project = open_project(state).ok_or("Open the project whose activity you want first.")?;
    let secrets = vault_secrets(state);
    let mut entries = {
        let conn = state.db.lock().map_err(db_err)?;
        audit::list(&conn, Some(&project), 100_000).map_err(db_err)?
    };
    let clean = |text: &mut String| {
        if !text.is_empty() {
            *text = redact::gate(text, &secrets).unwrap_or_else(|_| "{withheld}".into());
        }
    };
    for e in &mut entries {
        for field in [&mut e.arguments, &mut e.device, &mut e.address, &mut e.command, &mut e.result] {
            clean(field);
        }
    }
    Ok(if format == "csv" { audit::export_csv(&entries) } else { audit::export_jsonl(&entries) })
}

/// The chains Settings checks and exports: the open project's, if one is
/// open, and the application's.
fn ledger_chains(state: &AppState) -> Vec<String> {
    open_project(state).map(|p| ledger::project_chain(&p)).into_iter().chain([ledger::APP_CHAIN.to_string()]).collect()
}

/// Checks the open project's chain of the ledger and the application's,
/// against the fingerprint the person typed, or, with none, against the key
/// this computer signs with now.
#[tauri::command(async)]
pub fn audit_verify(state: State<'_, AppState>, key: Option<String>) -> CmdResult<ledger_file::AuditCheck> {
    let chains = ledger_chains(&state);
    let conn = state.db.lock().map_err(db_err)?;
    ledger_file::check(&conn, &chains, key.as_deref())
}

/// The ledger as JSON lines, for the page to save through the native
/// dialog: the open project's chain and the application's, each signed
/// first where it can be. With `project_id`, that project's chain instead
/// of the open one's: what deleting a project offers to save first, since
/// deleting it erases the content of its records.
#[tauri::command(async)]
pub fn audit_export(state: State<'_, AppState>, project_id: Option<String>) -> CmdResult<String> {
    let chains = match project_id {
        Some(id) => export_chains_of(&state, &id)?,
        None => ledger_chains(&state),
    };
    ledger_file::export_signed(&state, &chains, now_ms())
}

/// A project's chain and the application's, for a project that exists.
fn export_chains_of(state: &AppState, id: &str) -> CmdResult<Vec<String>> {
    let conn = state.db.lock().map_err(db_err)?;
    if db::load_project(&conn, id).map_err(db_err)?.is_none() {
        return Err("That project no longer exists.".into());
    }
    Ok(vec![ledger::project_chain(id), ledger::APP_CHAIN.to_string()])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The activity export holds the open project's rows only, and no
    /// secret: not one the vault holds, nor one a configuration names, even
    /// in a row written before it was cleaned.
    #[test]
    fn the_activity_export_holds_only_the_open_projects_rows_and_no_secret() {
        let state = super::roundtrip::app_state();
        {
            let conn = state.db.lock().unwrap();
            let rows = [
                ("p1", "show running-config", format!("hostname SW1\nenable secret 9 $9$abcdefghijklmnop\nbanner motd ^{}^\n", super::fake_device::PASSWORD)),
                ("p1", "show version", "Cisco IOS XE, uptime 3 weeks".to_string()),
                ("p2", "show version", "OTHER-CUSTOMER".to_string()),
            ];
            for (i, (project, command, result)) in rows.iter().enumerate() {
                audit::record(&conn, &audit::Entry { at_ms: 1_000 + i as i64, project_id: Some(project.to_string()), tool: "run_show_command".into(), command: command.to_string(), outcome: "ok".into(), result: result.clone(), ..Default::default() }).unwrap();
            }
        }
        for format in ["jsonl", "csv"] {
            let text = activity_export(&state, format).unwrap();
            assert!(!text.contains("OTHER-CUSTOMER"), "another project's row in {format}: {text}");
            assert!(!text.contains(super::fake_device::PASSWORD) && !text.contains("$9$abc"), "a secret in {format}: {text}");
            assert!(text.contains("hostname SW1") && text.contains("Cisco IOS XE, uptime 3 weeks"), "{format}: {text}");
        }
        assert!(activity_export(&state, "xml").is_err());
        *state.open_project.lock().unwrap() = None;
        assert!(activity_export(&state, "csv").is_err(), "no project open, nothing to export");
    }

    /// Clear empties the activity list and nothing else: the ledger's
    /// records of those calls stay, and their chain still verifies.
    #[test]
    fn clear_empties_the_activity_list_and_leaves_the_ledger() {
        let state = super::roundtrip::app_state();
        let secrets = redact::Secrets::default();
        for i in 0..3 {
            let result = format!("output {i}");
            audit::record(&state.db.lock().unwrap(), &audit::Entry { at_ms: now_ms(), project_id: Some("p1".into()), tool: "run_show_command".into(), outcome: "ok".into(), result: result.clone(), ..Default::default() }).unwrap();
            ledger::note(&state, &secrets, Some("p1"), "tool.call", "an MCP client", json!({ "tool": "run_show_command", "result": ledger::digest(&result) })).unwrap();
        }
        let chain = ledger::project_chain("p1");
        let before = ledger::records(&state.db.lock().unwrap(), &chain).unwrap();
        assert_eq!(clear_activity(&state, false).unwrap(), 3);
        let conn = state.db.lock().unwrap();
        assert!(audit::list(&conn, Some("p1"), 100).unwrap().is_empty(), "the list is empty");
        assert_eq!(ledger::records(&conn, &chain).unwrap(), before, "the ledger is as it was");
        assert!(ledger::verify(&conn, &chain).unwrap().ok());
        drop(conn);
        // Clearing every project's does the same.
        ledger::note(&state, &secrets, Some("p1"), "tool.call", "an MCP client", json!({ "tool": "run_show_command" })).unwrap();
        audit::record(&state.db.lock().unwrap(), &audit::Entry { at_ms: now_ms(), project_id: Some("p1".into()), tool: "run_show_command".into(), outcome: "ok".into(), ..Default::default() }).unwrap();
        assert_eq!(clear_activity(&state, true).unwrap(), 1);
        assert_eq!(ledger::records(&state.db.lock().unwrap(), &chain).unwrap().len(), before.len() + 1);
    }

    /// A flood of tool calls large enough to push the activity list past
    /// its size cap removes no record of a change from the ledger: the list
    /// is cut to fit, the ledger is pruned by age alone.
    #[test]
    fn a_flood_of_tool_calls_does_not_remove_a_changes_records() {
        let state = super::roundtrip::app_state();
        let chain = ledger::project_chain("p1");
        let now = now_ms();
        // A change, a day ago.
        let kinds = ["change.proposed", "change.shown", "change.decision", "change.push_started", "change.sent", "change.check", "change.confirm", "change.rollback", "change.save"];
        {
            let conn = state.db.lock().unwrap();
            for k in kinds {
                ledger::append(&conn, &chain, &ledger::Record { at_ms: now - 86_400_000, kind: k.into(), project_id: Some("p1".into()), actor: ledger::CORELENS.into(), body: json!({ "device": "SW1" }) }).unwrap();
            }
            // Then 10,000 calls, each with a large reply, as the bridge
            // records them: a row in the list, then pruned; a record in the
            // ledger.
            let big = "x".repeat(8 * 1024);
            for i in 0..10_000i64 {
                audit::record(&conn, &audit::Entry { at_ms: now - 10_000 + i, project_id: Some("p1".into()), tool: "run_show_command".into(), outcome: "ok".into(), result: big.clone(), ..Default::default() }).unwrap();
                if i % 1_000 == 0 {
                    audit::prune(&conn, now).unwrap();
                }
                ledger::append(&conn, &chain, &ledger::Record { at_ms: now - 10_000 + i, kind: "tool.call".into(), project_id: Some("p1".into()), actor: "an MCP client".into(), body: json!({ "result": ledger::digest(&big) }) }).unwrap();
            }
            audit::prune(&conn, now).unwrap();
            let listed: i64 = conn.query_row("SELECT count(*) FROM mcp_audit", [], |r| r.get(0)).unwrap();
            assert!(listed < 10_000, "the activity list was cut to its size: {listed}");
        }
        assert_eq!(ledger_sign::prune(&state, now).unwrap(), ledger_sign::Pruning::Done(vec![]), "nothing is older than the retention");
        let conn = state.db.lock().unwrap();
        let recs = ledger::records(&conn, &chain).unwrap();
        assert_eq!(recs.len(), kinds.len() + 10_000);
        for k in kinds {
            assert!(recs.iter().any(|r| r.1 == k), "{k} is kept");
        }
        assert!(ledger::verify(&conn, &chain).unwrap().ok());
    }

    #[test]
    fn a_projects_ledger_is_exported_by_its_id_only_while_it_exists() {
        let state = super::roundtrip::app_state();
        *state.open_project.lock().unwrap() = None;
        ledger::note(&state, &redact::Secrets::default(), Some("p1"), "note", "test", json!({ "n": 1 })).unwrap();
        assert_eq!(export_chains_of(&state, "p1").unwrap(), ["project:p1", "app"]);
        let text = ledger_file::export_signed(&state, &export_chains_of(&state, "p1").unwrap(), now_ms()).unwrap();
        assert!(text.lines().any(|l| l.contains("\"chain\":\"project:p1\"")), "{text}");
        assert!(export_chains_of(&state, "gone").unwrap_err().contains("no longer exists"));
    }

    /// A login is used only for the project open in the window. A task
    /// that outlives its project — the check after a commit's confirm
    /// timer, a run still finishing — names that project's device; the
    /// logins it would be offered are the open project's, another
    /// customer's, and none of them is sent.
    #[test]
    fn a_device_of_a_project_that_is_not_open_is_offered_no_login() {
        let state = super::roundtrip::app_state();
        assert!(login_for(&state, "p1", "SW1").is_ok(), "the open project's device has its login");
        {
            let conn = state.db.lock().unwrap();
            let mut other = db::load_project(&conn, "p1").unwrap().unwrap();
            other.meta.id = "p2".into();
            db::upsert_project(&conn, &other).unwrap();
            // The other customer's own login, the one that must not be sent.
            let mut theirs = db::credential(&conn, "p1", "cred-1").unwrap().unwrap();
            theirs.id = "cred-2".into();
            db::save_credential(&conn, "p2", &theirs, 1).unwrap();
        }
        *state.open_project.lock().unwrap() = Some("p2".into());
        let Err(err) = login_for(&state, "p1", "SW1") else { panic!("no login for a project that is not open") };
        assert!(err.contains("other than the one that is open"), "{err}");
    }

    /// A login kept for every project of a workspace is known to the gate
    /// as a project's own is, so what a tool hands an assistant never
    /// carries it, even where the project's own data repeats it.
    #[test]
    fn a_workspace_login_is_redacted_from_tool_results() {
        const SHARED: &str = "fixture-workspace-secret-0005";
        let state = super::roundtrip::app_state_as(&format!("SW1 {SHARED}"), true);
        let sealed = {
            let guard = state.vault_key.lock().unwrap();
            corelens_discover::vault::seal(guard.as_ref().unwrap(), SHARED).unwrap()
        };
        {
            let conn = state.db.lock().unwrap();
            let w = crate::workspaces::create(&conn, "Example Co").unwrap().id;
            crate::workspaces::move_project(&conn, "p1", &w).unwrap();
            let login = db::StoredCredential { id: "cred-shared".into(), label: "shared".into(), kind: "ssh".into(), username: "reader".into(), secret: (sealed.nonce, sealed.ciphertext), extra: None, detail: String::new() };
            db::save_credential_of(&conn, &db::LoginOwner::Workspace(w), &login, 1).unwrap();
        }
        assert!(vault_secrets(&state).values().any(|v| v == SHARED), "the workspace's login is among the secrets");

        let emit = |_: &Activity| {};
        let emit_change = |_: &changes::Change| {};
        let host = Host { state: &state, templates: None, ssh_port: 22, emit: &emit, changes: None, emit_change: &emit_change, source: Source::Operator, app: None };
        let outcome = tauri::async_runtime::block_on(execute(&host, "list_devices", json!({})));
        assert!(!outcome.text.contains(SHARED), "{}", outcome.text);
        assert!(outcome.text.contains("SW1"), "the tool still answers: {}", outcome.text);
    }

    #[test]
    fn the_setup_text_starts_this_executable_with_mcp() {
        const EXE: &str = r"C:\Program Files\Corelens Desktop AI\corelens-desktop-ai.exe";
        let all = setup_text(EXE);
        let of = |c: &str| all.iter().find(|x| x.client == c).unwrap_or_else(|| panic!("no setup for {c}")).text.clone();
        let ids: Vec<_> = all.iter().map(|x| x.client).collect();
        assert_eq!(ids, ["claudeCode", "claudeDesktop", "vscode", "vscodeCli", "copilotCli", "visualStudio", "codex", "cursor", "windsurf", "gemini", "other"]);

        assert_eq!(of("claudeCode"), r#"claude mcp add --transport stdio --scope user corelens -- "C:\Program Files\Corelens Desktop AI\corelens-desktop-ai.exe" --mcp"#);
        assert_eq!(of("copilotCli"), r#"copilot mcp add corelens -- "C:\Program Files\Corelens Desktop AI\corelens-desktop-ai.exe" --mcp"#);
        assert_eq!(of("other"), r#""C:\Program Files\Corelens Desktop AI\corelens-desktop-ai.exe" --mcp"#);
        for c in ["claudeDesktop", "cursor", "windsurf", "gemini"] {
            let v: Value = serde_json::from_str(&of(c)).unwrap();
            assert_eq!(v["mcpServers"]["corelens"]["command"], EXE, "{c}");
            assert_eq!(v["mcpServers"]["corelens"]["args"], json!(["--mcp"]), "{c}");
        }
        // VS Code's chat on the Copilot CLI agent reads Copilot's own file,
        // which is a different shape from the editor's: `mcpServers`, a
        // type, and the tools the server may offer.
        let v: Value = serde_json::from_str(&of("vscodeCli")).unwrap();
        assert_eq!(v["mcpServers"]["corelens"], json!({ "type": "stdio", "command": EXE, "args": ["--mcp"], "tools": ["*"] }));
        assert!(v.get("servers").is_none());
        for c in ["vscode", "visualStudio"] {
            let v: Value = serde_json::from_str(&of(c)).unwrap();
            assert_eq!(v["servers"]["corelens"]["type"], "stdio", "{c}");
            assert_eq!(v["servers"]["corelens"]["command"], EXE, "{c}");
            assert_eq!(v["servers"]["corelens"]["args"], json!(["--mcp"]), "{c}");
        }
        // TOML: the backslashes escaped, as a basic string needs.
        assert_eq!(of("codex"), "[mcp_servers.corelens]\ncommand = \"C:\\\\Program Files\\\\Corelens Desktop AI\\\\corelens-desktop-ai.exe\"\nargs = [\"--mcp\"]");

        let unix = setup_text("/usr/bin/corelens-desktop-ai");
        assert_eq!(unix[0].text, "claude mcp add --transport stdio --scope user corelens -- /usr/bin/corelens-desktop-ai --mcp");
        assert_eq!(unix.iter().find(|x| x.client == "codex").unwrap().text, "[mcp_servers.corelens]\ncommand = \"/usr/bin/corelens-desktop-ai\"\nargs = [\"--mcp\"]");
    }

    /// Calls run side by side, and each takes the vault and the database.
    /// Taken in opposite orders, two calls each hold what the other waits
    /// for and the database is never let go. The order is the vault, then
    /// the database: a call waiting for the vault must not be sitting on
    /// the database meanwhile.
    #[test]
    fn a_call_waiting_for_the_vault_is_not_holding_the_database() {
        let state = Arc::new(super::roundtrip::app_state());
        let held = state.vault_key.lock().unwrap();
        let call = {
            let state = Arc::clone(&state);
            std::thread::spawn(move || {
                let emit = |_: &Activity| {};
                let emit_change = |_: &changes::Change| {};
                let host = Host { state: &state, templates: None, ssh_port: 22, emit: &emit, changes: None, emit_change: &emit_change, source: Source::Operator, app: None };
                tauri::async_runtime::block_on(execute(&host, "get_device", json!({ "target": "SW1" })))
            })
        };
        std::thread::sleep(std::time::Duration::from_millis(300));
        let free = state.db.try_lock().is_ok();
        drop(held);
        let outcome = call.join().unwrap();
        assert!(free, "the call took the database and then waited for the vault");
        assert!(!outcome.is_error, "{}", outcome.text);
    }
}
