//! The in-app AI chat and the providers it runs on.
//!
//! **Off by default.** Until *AI chat in Corelens* is switched on and a
//! provider is configured, nothing here makes a single network call: no
//! model list is fetched, no connection is tested, no turn is sent. Every
//! request goes out from Rust ([`provider::send`]); the page sends text and
//! receives text, never a key or a request.
//!
//! One tool layer: a chat turn calls the same `mcp::execute` an MCP
//! client reaches, so the project scope, the allowlists, redaction, the
//! audit record and the tier-2 approval are exactly the ones MCP has.

pub mod anthropic;
pub mod chat;
pub mod copilot;
pub mod export;
pub mod grounded;
pub mod grounding;
pub mod job;
pub mod keys;
pub mod ollama;
pub mod openai;
pub mod pricing;
pub mod provider;
pub mod snowflake;
#[cfg(test)]
pub(crate) mod tests;
pub mod toolset;
pub mod transcript;
pub mod tried;
pub mod window;

use std::collections::HashMap;
use std::sync::Mutex;

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, State};

use self::provider::{Provider, ProviderError};
use crate::commands::{open_project, AppState};
use crate::db;
use crate::vault_commands::db_err;

type CmdResult<T> = Result<T, String>;

pub const EVENT: &str = "corelens://ai-chat";

pub const PROVIDERS: &[&str] = &["anthropic", "openai", "ollama", "snowflake", "local"];

/// The providers local only accepts, while their address is this computer:
/// Ollama, and any server that speaks OpenAI's Chat Completions (LM Studio,
/// llama.cpp, mlx_lm and the like), told apart by address, not by make.
pub const LOCAL_PROVIDERS: &[&str] = &["ollama", "local"];

/// Where a local server is looked for until another address is typed.
pub const LOCAL_DEFAULT_BASE: &str = "http://localhost:1234/v1";

/// The providers that take a key (Snowflake's is a programmatic access token;
/// a local server's is optional).
pub const KEYED: &[&str] = &["anthropic", "openai", "snowflake", "local"];

/// The settings the page may change, and only these.
pub(crate) const KEYS: &[&str] = &[
    "aiChatEnabled",
    "aiLocalOnly",
    HOLD_PERSONAL,
    "aiChatAgreed",
    "aiProvider",
    "aiModel.anthropic",
    "aiModel.openai",
    "aiModel.ollama",
    "aiModel.snowflake",
    "aiModel.local",
    "aiSnowflakeAccount",
    "aiAnthropicWorkspace",
    "aiOpenAiBaseUrl",
    "aiOpenAiStyle",
    "aiOllamaBaseUrl",
    "aiLocalBaseUrl",
    "aiContext.ollama",
    "aiContext.local",
    crate::connected::AI_TOOLS_KEY,
    crate::mcp::discovery::AI_TOOLS_KEY,
    crate::mcp::diagram::MCP_TOOLS_KEY,
    transcript::RETENTION_SETTING,
    crate::mcp::audit::RETENTION_SETTING,
    crate::mcp::changes::TIMEOUT_SETTING,
    "aiMayChange.anthropic",
    "aiMayChange.openai",
    "aiMayChange.ollama",
    "aiMayChange.snowflake",
    "aiMayChange.local",
];

/// The context length a local model is run with, one setting per local
/// provider: `aiContext.ollama` is asked of Ollama with every request;
/// `aiContext.local` is what a local server was loaded with, used where
/// the server does not say.
pub const CONTEXT_PREFIX: &str = "aiContext.";

/// After a local provider's address setting: the address it had elsewhere
/// before local only was turned on.
const SET_ASIDE: &str = ".beforeLocalOnly";

/// The context length kept for `provider`, or the default.
pub(crate) fn context_in(s: &HashMap<String, String>, provider: &str) -> u32 {
    s.get(&format!("{CONTEXT_PREFIX}{provider}"))
        .and_then(|v| v.trim().parse::<u32>().ok())
        .filter(|n| (ollama::MIN_NUM_CTX..=ollama::MAX_NUM_CTX).contains(n))
        .unwrap_or(match provider {
            // What Corelens asks Ollama for with every request.
            "ollama" => ollama::DEFAULT_NUM_CTX,
            // What another server was loaded with, where nothing says: no
            // more than is likely.
            _ => 32_768,
        })
}

/// Whether personal identifiers (the user names 802.1X and RADIUS print,
/// clients' host names, e-mail addresses, the user a MAC is bound to) are
/// held back from a provider off this computer and from an assistant
/// connected over the bridge, each replaced by a placeholder that is the
/// same for the same person. Off unless the engineer ticks it: the names
/// are often what a question is about. A question that stays on this
/// computer (local only, or a local provider) is not held to it, since
/// nothing of it leaves.
pub const HOLD_PERSONAL: &str = "aiHoldPersonal";

/// Whether [`HOLD_PERSONAL`] is on. A setting that cannot be read counts
/// as off, as it is until ticked.
pub(crate) fn holds_personal(state: &AppState) -> bool {
    state
        .db
        .lock()
        .ok()
        .and_then(|c| db::all_settings(&c).ok())
        .is_some_and(|s| s.get(HOLD_PERSONAL).map(String::as_str) == Some("1"))
}

/// The vault's secrets as they are taken out of anything sent to
/// `provider`, with personal identifiers held back as well where
/// [`HOLD_PERSONAL`] is on and the provider's address is not this
/// computer. Every request to a model is gated with this one set, the
/// chat's and a summary's alike, so the setting holds for both.
pub(crate) fn outbound_secrets(
    state: &AppState,
    provider: &dyn provider::Provider,
) -> crate::mcp::redact::Secrets {
    let away = !provider::is_this_computer(
        &provider
            .request(&provider::Turn {
                system: String::new(),
                messages: Vec::new(),
                tools: Vec::new(),
                max_tokens: 1,
            })
            .url,
    );
    crate::mcp::vault_secrets(state).holding_personal(away && holds_personal(state))
}

/// Whether the AI using a provider may propose changes, one setting per
/// provider: `aiMayChange.<provider>`, `1` or `0` once the person has
/// chosen, nothing kept until then ([`may_change_by_default`]). Changed
/// only from the window (`ai_setting_set`); no tool reaches it.
pub const MAY_CHANGE_PREFIX: &str = "aiMayChange.";

/// What a change tool answers, and what the chat is told, while the AI
/// using its provider may not propose changes.
pub const DIAGNOSE_ONLY: &str =
    "This AI is set to diagnose only: changes are off for it in Settings → AI.";

/// Whether an address is this computer: [`on_this_computer`], a name under
/// `.localhost`, the computer's own name, or one of its own addresses on
/// its networks. What a model's default is judged by, which errs towards
/// diagnose only; local only holds to [`on_this_computer`].
pub fn on_this_machine(url: &str) -> bool {
    if on_this_computer(url) {
        return true;
    }
    let Some(host) = host_of(url) else {
        return false;
    };
    let lower = host.to_ascii_lowercase();
    if lower.ends_with(".localhost") {
        return true;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>().map(|ip| ip.to_canonical()) {
        return corelens_probe::localnet::local_networks()
            .interfaces
            .iter()
            .any(|i| i.address.parse::<std::net::IpAddr>().ok() == Some(ip));
    }
    let Some(name) = machine_name() else {
        return false;
    };
    host.eq_ignore_ascii_case(&name) || host.eq_ignore_ascii_case(&format!("{name}.local"))
}

/// This computer's own name, as the system gives it.
pub(crate) fn machine_name() -> Option<String> {
    #[cfg(unix)]
    let name = {
        let mut buf = [0u8; 256];
        // SAFETY: the buffer is writable for its whole length, which is
        // what is passed, and is read only up to the first NUL.
        let ok = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } == 0;
        ok.then(|| {
            let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
            String::from_utf8_lossy(&buf[..end]).to_string()
        })
    };
    #[cfg(not(unix))]
    let name = std::env::var("COMPUTERNAME").ok();
    name.map(|n| n.trim().trim_end_matches('.').to_string())
        .filter(|n| !n.is_empty())
}

/// What a provider's AI may do until the person chooses: diagnose only for
/// a model run by the person's own server (Ollama and the local AI server
/// entry, wherever their address points, and a server that speaks OpenAI's
/// API at an address of this computer), changes for the others.
pub(crate) fn may_change_by_default(s: &HashMap<String, String>, provider: &str) -> bool {
    let address = |key: &str, default: &str| {
        s.get(key)
            .filter(|u| !u.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| default.to_string())
    };
    match provider {
        "anthropic" | "snowflake" => true,
        "openai" => !on_this_machine(&address("aiOpenAiBaseUrl", openai::API)),
        _ => false,
    }
}

/// Whether the AI using `provider` may propose changes, as `s` holds it:
/// the person's choice, or the provider's default.
pub(crate) fn may_change_in(s: &HashMap<String, String>, provider: &str) -> bool {
    match s
        .get(&format!("{MAY_CHANGE_PREFIX}{provider}"))
        .map(String::as_str)
    {
        Some("1") => true,
        Some("0") => false,
        _ => may_change_by_default(s, provider),
    }
}

/// Whether the AI using `provider` may propose changes now. A database
/// that cannot be read counts as no.
pub fn may_change(state: &AppState, provider: &str) -> bool {
    state
        .db
        .lock()
        .ok()
        .and_then(|c| db::all_settings(&c).ok())
        .is_some_and(|s| may_change_in(&s, provider))
}

/// What the window holds for the chat: the turn running per project, so
/// Stop can end it. The last call to each provider is kept by
/// `provider::record`.
#[derive(Default)]
pub struct AiState {
    running: Mutex<HashMap<String, tauri::async_runtime::JoinHandle<()>>>,
    /// The projects whose turn is to end as soon as the change it is
    /// carrying out has finished.
    stopping: Mutex<std::collections::HashSet<String>>,
    /// What the panel has been shown of each project's running turn that
    /// the conversation does not hold yet, so a panel opened (or a window
    /// loaded again) in the middle of an answer shows all of it.
    live: Mutex<HashMap<String, Live>>,
}

/// The part of a running turn that is on the panel and not yet kept.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Live {
    /// The text of the reply being written.
    pub text: String,
    /// The line that says what the turn is waiting for, if it is waiting.
    pub waiting: Option<String>,
}

impl AiState {
    /// Follows a turn's events: text is added to, and everything that
    /// ends a reply (a tool call, a notice, the end of the turn) starts
    /// it afresh, since the reply is then kept with the conversation.
    pub(crate) fn follow(&self, project: &str, e: &chat::ChatEvent) {
        let Ok(mut live) = self.live.lock() else {
            return;
        };
        match e {
            chat::ChatEvent::Text { text } => {
                let l = live.entry(project.to_string()).or_default();
                l.text.push_str(text);
                l.waiting = None;
            }
            chat::ChatEvent::Waiting {
                message, discard, ..
            } => {
                let l = live.entry(project.to_string()).or_default();
                if *discard {
                    l.text.clear();
                }
                l.waiting = Some(message.clone());
            }
            chat::ChatEvent::Done { .. } | chat::ChatEvent::Error { .. } => {
                live.remove(project);
            }
            chat::ChatEvent::Grounding { .. } | chat::ChatEvent::Suggestions { .. } => {}
            _ => {
                live.insert(project.to_string(), Live::default());
            }
        }
    }

    /// Forgets what was followed of `project`'s turn: it has ended.
    pub(crate) fn unfollow(&self, project: &str) {
        if let Ok(mut live) = self.live.lock() {
            live.remove(project);
        }
    }

    pub(crate) fn live(&self, project: &str) -> Live {
        self.live
            .lock()
            .ok()
            .and_then(|l| l.get(project).cloned())
            .unwrap_or_default()
    }

    /// Ends `project`'s turn, unless it is carrying out an approved change:
    /// then it is left to finish that, and `false` comes back. `None` when
    /// no turn of the project is being answered.
    ///
    /// A turn was ended wherever it stood. One in the middle of a push had
    /// sent some of its lines: they stayed on the device, nothing was
    /// verified or rolled back, and the change's record said it was still
    /// running.
    pub(crate) fn end_now(
        &self,
        hub: Option<&crate::mcp::changes::ChangeHub>,
        project: &str,
    ) -> Option<bool> {
        let mut running = self.running.lock().ok()?;
        if running.get(project).is_none_or(|h| h.inner().is_finished()) {
            running.remove(project);
            return None;
        }
        if hub.is_some_and(|hub| hub.is_pushing(project)) {
            return Some(false);
        }
        running.remove(project).map(|h| {
            h.abort();
            true
        })
    }

    /// Ends `project`'s turn once no approved change of it is on its way to
    /// a device.
    pub(crate) async fn end_after_the_push(
        &self,
        hub: &crate::mcp::changes::ChangeHub,
        project: &str,
    ) {
        hub.pushed(project).await;
        if let Some(h) = self.running.lock().ok().and_then(|mut r| r.remove(project)) {
            h.abort();
        }
    }

    /// The projects with a turn still being answered.
    pub(crate) fn answering(&self) -> Vec<String> {
        let Ok(running) = self.running.lock() else {
            return Vec::new();
        };
        let mut projects: Vec<String> = running
            .iter()
            .filter(|(_, h)| !h.inner().is_finished())
            .map(|(p, _)| p.clone())
            .collect();
        projects.sort();
        projects
    }
}

/// Ends the turn of `project`: at once, or, when it is carrying out an
/// approved change, as soon as that has finished (`Some(false)`), with the
/// page told when it has. `None` when there was no turn to end.
pub fn end_turn(app: &AppHandle, project: &str) -> Option<bool> {
    let ai = app.try_state::<AiState>()?;
    let hub = app.try_state::<crate::mcp::changes::ChangeHub>();
    let ended = ai.end_now(hub.as_ref().map(|h| h.inner()), project)?;
    if !ended
        && ai
            .stopping
            .lock()
            .map(|mut s| s.insert(project.to_string()))
            .unwrap_or(false)
    {
        let (app, project) = (app.clone(), project.to_string());
        tauri::async_runtime::spawn(async move {
            let ai = app.state::<AiState>();
            if let Some(hub) = app.try_state::<crate::mcp::changes::ChangeHub>() {
                ai.end_after_the_push(hub.inner(), &project).await;
            }
            if let Ok(mut s) = ai.stopping.lock() {
                s.remove(&project);
            }
            stopped(&app, &project);
            let _ = app.emit(
                EVENT,
                serde_json::json!({ "projectId": project, "kind": "stopped" }),
            );
        });
    }
    Some(ended)
}

/// What is kept when the engineer stops a turn: the panel says so when it
/// is opened again, where it would otherwise show an answer that ends in
/// the middle with no reason given.
pub const STOPPED: &str = "Stopped.";

fn stopped(app: &AppHandle, project: &str) {
    if let Some(ai) = app.try_state::<AiState>() {
        ai.unfollow(project);
    }
    if let Some(state) = app.try_state::<AppState>() {
        chat::keep_note(state.inner(), project, "stopped", STOPPED);
    }
}

/// Runs `turn` so that a failure inside it is reported: a panic there
/// ended the task without a word, and the panel stayed on "Working" until
/// Stop was pressed. Stopping this stops the turn.
pub(crate) async fn guarded<F>(turn: F) -> Result<(), String>
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    struct EndsWith(tokio::task::AbortHandle);
    impl Drop for EndsWith {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let task = tokio::spawn(turn);
    let _ends = EndsWith(task.abort_handle());
    match task.await {
        Err(e) if e.is_panic() => Err("The answer stopped because of a fault inside Corelens, not the provider or a device. What was done up to there is kept; press Try again to carry on, and send Help → Report a problem if it happens again.".into()),
        _ => Ok(()),
    }
}

/// Ends every turn still being answered, for a change of project, and
/// says which projects' turns ended there and then. Nothing is written
/// here: this runs while the open project is being changed, and the note
/// of why ([`note_left`]) is kept once that is done.
pub fn stop_all(app: &AppHandle) -> Vec<String> {
    let Some(ai) = app.try_state::<AiState>() else {
        return Vec::new();
    };
    ai.answering()
        .into_iter()
        .filter(|project| end_turn(app, project) == Some(true))
        .collect()
}

/// Why a turn ended when another project was opened.
pub const LEFT: &str = "The project this question was asked in is no longer open, so the answer stopped here. Nothing more was sent.";

/// Keeps, in each project whose turn ended because another was opened, the
/// reason it ended: the conversation says why it stops where it does, and
/// can be carried on from there when the project is opened again.
pub(crate) fn note_left(state: &AppState, ai: Option<&AiState>, projects: &[String]) {
    for project in projects {
        if let Some(ai) = ai {
            ai.unfollow(project);
        }
        chat::keep_note(state, project, "error", LEFT);
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSettings {
    pub chat_enabled: bool,
    /// The AI may read connected devices and write their workbook; off
    /// unless the engineer ticks it.
    pub connected_tools: bool,
    /// An assistant over the bridge may propose discovery runs, each
    /// approved by the engineer; off unless the engineer ticks it. The
    /// application's own chat starts one without it.
    pub discovery_tools: bool,
    /// An assistant over the bridge may change the diagram; off unless the
    /// engineer ticks it. The application's own chat does without it.
    pub diagram_tools: bool,
    /// Local only: questions go to a model on this computer and nowhere
    /// else, whatever else is set. On while this computer's switch or the
    /// open project's workspace's is.
    pub local_only: bool,
    /// This computer's own local-only switch, which holds in every
    /// workspace.
    pub local_only_app: bool,
    /// The local-only switch of the open project's workspace; off on the
    /// start screen.
    pub local_only_workspace: bool,
    pub provider: String,
    pub models: HashMap<String, String>,
    pub openai_base_url: String,
    pub openai_style: String,
    pub ollama_base_url: String,
    /// The address of an OpenAI-compatible server, for the `local` provider.
    pub local_base_url: String,
    /// The Snowflake account identifier as typed; empty until one is.
    pub snowflake_account: String,
    /// The Anthropic workspace a key scoped to the organization names;
    /// empty for a key scoped to one workspace.
    pub anthropic_workspace: String,
    pub max_tool_calls: usize,
    pub tool_output_chars: usize,
    pub chat_retention_days: i64,
    pub audit_retention_days: i64,
    pub proposal_timeout_minutes: i64,
    /// Whether a key is kept for each provider that takes one; a provider
    /// the keychain could not be read for is absent. Never the key.
    pub keys: HashMap<String, bool>,
    /// Whether the person has agreed to questions going to the provider and
    /// the address chosen now. Asked when the chat is turned on, and again
    /// when either changes: an agreement to one is not one to the next.
    pub agreed: bool,
    /// Whether the AI using each provider may propose changes; off is
    /// diagnose only.
    pub may_change: HashMap<String, bool>,
    /// The context length, in tokens, for each local provider (`ollama`,
    /// `local`).
    pub context_tokens: HashMap<String, u32>,
    /// While local only is on: the provider chosen, where the chat runs on
    /// another for now. It is used again once local only is off.
    pub provider_after: Option<String>,
    /// Whether personal identifiers are held back from a provider off this
    /// computer ([`HOLD_PERSONAL`]).
    pub hold_personal: bool,
}

/// The name a person knows a provider by.
pub(crate) fn provider_name(id: &str) -> &'static str {
    match id {
        "anthropic" => "Anthropic",
        "openai" => "OpenAI",
        "ollama" => "Ollama",
        "snowflake" => "Snowflake Cortex",
        "local" => "the local AI server",
        _ => "that provider",
    }
}

/// What an agreement is kept as: the provider and where its requests go.
/// It is kept as it was when the person agreed, so a provider or an
/// address chosen later is one nobody has agreed to yet.
pub(crate) fn agreement(s: &AiSettings) -> String {
    match s.provider.as_str() {
        "openai" => format!("openai {}", s.openai_base_url),
        "ollama" => format!("ollama {}", s.ollama_base_url),
        "local" => format!("local {}", s.local_base_url),
        "snowflake" => format!("snowflake {}", s.snowflake_account.trim()),
        other => other.to_string(),
    }
}

/// Where an agreement is kept. Inside a workspace that is local only the
/// chat runs on Ollama on this computer whatever provider is chosen, and
/// agreeing there is agreeing to that; it is kept apart so it never
/// replaces what was agreed for the provider chosen for the rest of the
/// application.
pub(crate) const AGREED_LOCAL_ONLY: &str = "aiChatAgreedLocalOnly";

fn agreed_key(s: &AiSettings) -> &'static str {
    if s.local_only_workspace && !s.local_only_app {
        AGREED_LOCAL_ONLY
    } else {
        "aiChatAgreed"
    }
}

/// What is kept when the person agrees: what the question named, and only
/// while that is still what is chosen. The question is drawn from what the
/// page last read; an address saved or a provider chosen between that and
/// the answer is not what the person agreed to, and nothing is kept.
pub(crate) fn agreed_to(named: &str, chosen: &AiSettings) -> Result<String, String> {
    let now = agreement(chosen);
    if named != now {
        return Err("The provider or its address changed while the question was open, so nothing was agreed. Turn the chat on again to be asked about what is chosen now.".into());
    }
    Ok(now)
}

/// Whether a question may go to the provider chosen now: the chat is on,
/// and the person agreed to that provider at that address. The page asks
/// before it sends; this is what holds when it did not.
pub(crate) fn may_send(s: &AiSettings) -> Result<(), String> {
    crate::policy::permit_provider(&s.provider)?;
    if !s.chat_enabled {
        return Err("AI chat in Corelens is off. Switch it on in Settings → AI first.".into());
    }
    if !s.agreed {
        return Err(format!(
            "You have not agreed yet to questions being sent to {}. Corelens asks when you send one from the chat; nothing was sent.",
            provider_name(&s.provider)
        ));
    }
    Ok(())
}

fn settings_map(state: &AppState) -> HashMap<String, String> {
    state
        .db
        .lock()
        .ok()
        .and_then(|c| db::all_settings(&c).ok())
        .unwrap_or_default()
}

/// Whether local only is on, and whose switch has it on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LocalOnly {
    /// This computer's switch: every workspace.
    pub app: bool,
    /// The open project's workspace's switch.
    pub workspace: bool,
}

impl LocalOnly {
    /// On while either switch is.
    pub fn on(self) -> bool {
        self.app || self.workspace
    }
}

/// Local only as `conn` holds it while a project of `workspace` is open,
/// or with none (`None`, the start screen, where only this computer's
/// switch counts). A switch that cannot be read counts as on: a question
/// is never sent off this computer for want of reading one.
pub(crate) fn local_only_in(conn: &rusqlite::Connection, workspace: Option<&str>) -> LocalOnly {
    let app = crate::policy::ai_local_only()
        || db::all_settings(conn).map_or(true, |s| {
            s.get("aiLocalOnly").map(String::as_str) == Some("1")
        });
    let workspace = workspace.is_some_and(|w| {
        crate::workspace_settings::is_on(conn, w, crate::workspace_settings::LOCAL_ONLY)
            .unwrap_or(true)
    });
    LocalOnly { app, workspace }
}

/// Local only for the project open now.
pub fn local_only_now(state: &AppState) -> LocalOnly {
    crate::mcp::Scope::now(state).local_only
}

/// Where the switch that has local only on is, for a sentence that says
/// how to turn it off.
fn where_local_only(s: &AiSettings) -> &'static str {
    if s.local_only_app {
        "in Settings → AI"
    } else {
        "for the workspace of the project open"
    }
}

/// How to have another provider again.
fn how_to_turn_local_only_off(s: &AiSettings) -> &'static str {
    if s.local_only_app {
        "Turn local only off first."
    } else {
        "Turn local only off for the workspace first (the project's Settings → AI → This workspace), or open a project of a workspace that is not local only."
    }
}

#[cfg(test)]
pub(crate) fn settings_from(
    s: &HashMap<String, String>,
    keys_present: HashMap<String, bool>,
) -> AiSettings {
    let local_only = LocalOnly {
        app: s.get("aiLocalOnly").map(String::as_str) == Some("1"),
        workspace: false,
    };
    settings_with(s, keys_present, local_only)
}

/// The settings as they hold now: this computer's, with local only as it
/// is for the open project. While local only is on, the chat runs on
/// Ollama whatever provider is chosen; a workspace's switch never writes
/// that choice, so it is made here, as the settings are read.
fn settings_with(
    s: &HashMap<String, String>,
    keys_present: HashMap<String, bool>,
    local_only: LocalOnly,
) -> AiSettings {
    let days = |k: &str, d: i64| {
        s.get(k)
            .and_then(|v| v.parse::<i64>().ok())
            .filter(|v| [30, 90, 365].contains(v))
            .unwrap_or(d)
    };
    let mut out = AiSettings {
        chat_enabled: s.get("aiChatEnabled").map(String::as_str) == Some("1"),
        connected_tools: s.get(crate::connected::AI_TOOLS_KEY).map(String::as_str) == Some("1"),
        discovery_tools: s
            .get(crate::mcp::discovery::AI_TOOLS_KEY)
            .map(String::as_str)
            == Some("1"),
        diagram_tools: s
            .get(crate::mcp::diagram::MCP_TOOLS_KEY)
            .map(String::as_str)
            == Some("1"),
        local_only: local_only.on(),
        local_only_app: local_only.app,
        local_only_workspace: local_only.workspace,
        provider: if local_only.on() {
            // A local server chosen stays chosen; anything else runs on
            // Ollama. Whether its address is this computer is `not_local`'s.
            if s.get("aiProvider").map(String::as_str) == Some("local") {
                "local".into()
            } else {
                "ollama".into()
            }
        } else {
            s.get("aiProvider")
                .cloned()
                .filter(|p| PROVIDERS.contains(&p.as_str()))
                .unwrap_or_else(|| "anthropic".into())
        },
        models: PROVIDERS
            .iter()
            .map(|p| {
                let default = match *p {
                    "anthropic" => "claude-opus-5-5",
                    "openai" => "gpt-6-astra",
                    "snowflake" => snowflake::DEFAULT_MODEL,
                    "local" => "",
                    _ => "qwen3",
                };
                (
                    p.to_string(),
                    s.get(&format!("aiModel.{p}"))
                        .cloned()
                        .filter(|m| !m.trim().is_empty())
                        .unwrap_or_else(|| default.into()),
                )
            })
            .collect(),
        openai_base_url: s
            .get("aiOpenAiBaseUrl")
            .cloned()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or_else(|| openai::API.into()),
        openai_style: s
            .get("aiOpenAiStyle")
            .cloned()
            .filter(|v| v == "chat")
            .unwrap_or_else(|| "responses".into()),
        ollama_base_url: s
            .get("aiOllamaBaseUrl")
            .cloned()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or_else(|| ollama::DEFAULT_BASE.into()),
        local_base_url: s
            .get("aiLocalBaseUrl")
            .cloned()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or_else(|| LOCAL_DEFAULT_BASE.into()),
        snowflake_account: s.get("aiSnowflakeAccount").cloned().unwrap_or_default(),
        anthropic_workspace: s.get("aiAnthropicWorkspace").cloned().unwrap_or_default(),
        // Fixed: no setting changes them, and one stored is not read.
        max_tool_calls: chat::DEFAULT_MAX_TOOL_CALLS,
        tool_output_chars: chat::DEFAULT_TOOL_OUTPUT_CHARS,
        chat_retention_days: days(
            transcript::RETENTION_SETTING,
            transcript::DEFAULT_RETENTION_DAYS,
        ),
        audit_retention_days: days(
            crate::mcp::audit::RETENTION_SETTING,
            crate::mcp::audit::DEFAULT_RETENTION_DAYS,
        ),
        proposal_timeout_minutes: s
            .get(crate::mcp::changes::TIMEOUT_SETTING)
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(crate::mcp::changes::DEFAULT_TIMEOUT_MIN)
            .clamp(1, crate::mcp::changes::MAX_TIMEOUT_MIN),
        keys: keys_present,
        agreed: false,
        may_change: PROVIDERS
            .iter()
            .map(|p| (p.to_string(), may_change_in(s, p)))
            .collect(),
        context_tokens: LOCAL_PROVIDERS
            .iter()
            .map(|p| (p.to_string(), context_in(s, p)))
            .collect(),
        hold_personal: s.get(HOLD_PERSONAL).map(String::as_str) == Some("1"),
        provider_after: None,
    };
    if out.local_only {
        let chosen = s
            .get("aiProvider")
            .map(String::as_str)
            .filter(|p| PROVIDERS.contains(p))
            .unwrap_or("anthropic");
        out.provider_after = (chosen != out.provider).then(|| chosen.to_string());
    }
    out.agreed = s
        .get(agreed_key(&out))
        .is_some_and(|kept| *kept == agreement(&out));
    out
}

/// Whether a key is kept, for each provider the keychain could be asked
/// about. One it could not be read for is left out: "not known" is not "no
/// key kept", and the page holds a question back only for the second.
pub(crate) fn kept_keys(kept: impl Fn(&str) -> Result<bool, String>) -> HashMap<String, bool> {
    KEYED
        .iter()
        .filter_map(|p| kept(p).ok().map(|k| (p.to_string(), k)))
        .collect()
}

pub(crate) fn current(state: &AppState) -> AiSettings {
    let present = kept_keys(keys::kept);
    let local_only = local_only_now(state);
    settings_with(&settings_map(state), present, local_only)
}

/// The settings as they hold for `project`'s own workspace, whatever is
/// open: what a question carrying that project's facts is held to. A
/// database that cannot be read counts as local only.
pub(crate) fn current_for(state: &AppState, project: &str) -> AiSettings {
    let present = kept_keys(keys::kept);
    let local_only = match state.db.lock() {
        Ok(conn) => {
            let workspace = crate::workspaces::workspace_of(&conn, project)
                .ok()
                .flatten();
            local_only_in(&conn, workspace.as_deref())
        }
        Err(_) => LocalOnly {
            app: true,
            workspace: true,
        },
    };
    settings_with(&settings_map(state), present, local_only)
}

/// A base URL the engineer typed: http or https, no credentials in it.
fn check_url(url: &str) -> Result<String, String> {
    let u = url.trim().trim_end_matches('/');
    if !(u.starts_with("https://") || u.starts_with("http://")) {
        return Err(
            "A base URL starts with https:// (or http:// for a server on this network).".into(),
        );
    }
    if u.split("://")
        .nth(1)
        .unwrap_or("")
        .split('/')
        .next()
        .unwrap_or("")
        .contains('@')
    {
        return Err(
            "A base URL must not carry a user name or password; the key is kept in the keychain."
                .into(),
        );
    }
    Ok(u.to_string())
}

/// A context length typed in Settings: a whole number of tokens within
/// what the setting accepts.
pub(crate) fn check_context(v: &str) -> Result<u32, String> {
    v.trim()
        .replace([',', '_', ' '], "")
        .parse::<u32>()
        .ok()
        .filter(|n| (ollama::MIN_NUM_CTX..=ollama::MAX_NUM_CTX).contains(n))
        .ok_or_else(|| {
            format!(
                "A context length is a whole number of tokens from {} to {}, such as {}.",
                ollama::MIN_NUM_CTX,
                ollama::MAX_NUM_CTX,
                ollama::DEFAULT_NUM_CTX
            )
        })
}

/// An Anthropic workspace ID as the Console shows it: `wrkspc_` and letters
/// and digits. It goes into a header, so nothing else is let through.
pub(crate) fn check_workspace(v: &str) -> Result<String, String> {
    let v = v.trim();
    let rest = v.strip_prefix("wrkspc_").unwrap_or("");
    if rest.is_empty() || rest.len() > 64 || !rest.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("A workspace ID starts wrkspc_ followed by letters and digits, as in the ID column at platform.claude.com/settings/workspaces.".into());
    }
    Ok(v.to_string())
}

/// The address a local provider's requests go to; `None` for the others.
pub fn local_address<'a>(settings: &'a AiSettings, which: &str) -> Option<&'a str> {
    match which {
        "ollama" => Some(&settings.ollama_base_url),
        "local" => Some(&settings.local_base_url),
        _ => None,
    }
}

/// Why this provider may not be asked while local only is on: anything but
/// Ollama or a local AI server, and either at an address that is not this
/// computer.
pub fn not_local(settings: &AiSettings, which: &str) -> Option<String> {
    if !settings.local_only {
        return None;
    }
    let place = where_local_only(settings);
    let Some(address) = local_address(settings, which) else {
        return Some(format!("Local only is on {place}, so nothing is sent to {}; questions go only to Ollama or a local AI server on this computer. Nothing was sent.", provider_name(which)));
    };
    if !on_this_computer(address) {
        let off = if settings.local_only_app {
            "turn local only off"
        } else {
            "turn local only off for the workspace"
        };
        let (name, here) = if which == "ollama" {
            ("Ollama's", ollama::DEFAULT_BASE)
        } else {
            ("the local AI server's", LOCAL_DEFAULT_BASE)
        };
        return Some(format!("Local only is on {place}, and {} address ({address}) is not this computer. Set it in Settings → AI to an address on this computer, such as {here}, or {off}. Nothing was sent.", name));
    }
    let model = settings.models.get(which).map(String::as_str).unwrap_or("");
    if which == "ollama" && ollama::is_cloud_model(model) {
        return Some(cloud_model_refused(place, model));
    }
    None
}

/// Why an Ollama cloud model is refused while local only is on.
fn cloud_model_refused(place: &str, model: &str) -> String {
    format!("Local only is on {place}, and {model} runs in Ollama's cloud, not on this computer, though Ollama here passes it on. Choose a model that runs on this computer under Model in Settings → AI → AI chat in Corelens. {} Nothing was sent.", ollama::CLOUD_OFF)
}

/// Whether a turn that has begun may send its next request: the project it
/// was asked in is still the one open, and, while local only is on, the
/// request goes to Ollama on this computer. Asked before every request of
/// a turn, so a switch turned or a project opened while it runs holds
/// from the next request on, whatever the turn was started with.
pub(crate) fn may_still_send(
    state: &AppState,
    project_id: &str,
    provider: &str,
    url: &str,
) -> Result<(), String> {
    let scope = crate::mcp::Scope::now(state);
    if scope.project.as_deref() != Some(project_id) {
        return Err(LEFT.into());
    }
    if scope.local_only.on() && !(LOCAL_PROVIDERS.contains(&provider) && on_this_computer(url)) {
        let place = if scope.local_only.app {
            "in Settings → AI"
        } else {
            "for the workspace of the project open"
        };
        return Err(format!("Local only is on {place}, so the answer stopped here: nothing more is sent to {}. Ask again to have Ollama or a local AI server on this computer answer.", provider_name(provider)));
    }
    Ok(())
}

/// The host of an address, without the brackets of an IPv6 address or the
/// dot that ends a fully written name.
fn host_of(url: &str) -> Option<String> {
    let u = tauri::Url::parse(url.trim()).ok()?;
    let host = u.host_str()?;
    Some(
        host.trim_start_matches('[')
            .trim_end_matches(']')
            .trim_end_matches('.')
            .to_string(),
    )
}

/// Whether an address's host is this computer however it is written:
/// localhost (`localhost.` too), a loopback address (127.x.x.x, ::1, and
/// 127.0.0.1 written as an IPv6 address), or the unspecified address
/// (0.0.0.0, ::), which a connection reaches this computer by.
pub fn on_this_computer(url: &str) -> bool {
    let Some(host) = host_of(url) else {
        return false;
    };
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .map(|ip| ip.to_canonical())
            .is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified())
}

/// The provider a turn runs on, built from the settings and the keychain.
/// Refused while the chat is off: nothing reaches a provider then.
pub fn build(settings: &AiSettings, which: &str) -> Result<Box<dyn Provider>, String> {
    if !settings.chat_enabled {
        return Err("AI chat in Corelens is off. Switch it on in Settings → AI first.".into());
    }
    if let Some(why) = not_local(settings, which) {
        return Err(why);
    }
    let model = settings.models.get(which).cloned().unwrap_or_default();
    match which {
        "anthropic" => {
            let key = keys::read("anthropic")?.ok_or("No Anthropic API key is kept yet: copy one and press Paste key from the clipboard under Settings → AI → AI providers.")?;
            Ok(Box::new(
                anthropic::Anthropic::new(key, model).in_workspace(&settings.anthropic_workspace),
            ))
        }
        "openai" => {
            let key = keys::read("openai")?.ok_or("No OpenAI API key is kept yet: copy one and press Paste key from the clipboard under Settings → AI → AI providers.")?;
            let style = if settings.openai_style == "chat" {
                openai::Style::Chat
            } else {
                openai::Style::Responses
            };
            Ok(Box::new(openai::OpenAi {
                id: "openai",
                key,
                model,
                base: settings.openai_base_url.clone(),
                style,
            }))
        }
        "ollama" => Ok(Box::new(ollama::Ollama {
            model,
            base: settings.ollama_base_url.clone(),
            num_ctx: settings
                .context_tokens
                .get("ollama")
                .copied()
                .unwrap_or(ollama::DEFAULT_NUM_CTX),
        })),
        "local" => Ok(Box::new(openai::OpenAi {
            id: "local",
            key: keys::read("local")?.unwrap_or_default(),
            model,
            base: settings.local_base_url.clone(),
            style: openai::Style::Chat,
        })),
        "snowflake" => {
            if settings.snowflake_account.trim().is_empty() {
                return Err("No Snowflake account is set yet: type it in Settings → AI → AI providers → Snowflake Cortex.".into());
            }
            let host = snowflake::host_for(&settings.snowflake_account)?;
            let token = keys::read("snowflake")?.ok_or("No Snowflake access token is kept yet: copy a programmatic access token and press Paste key from the clipboard under Settings → AI → AI providers.")?;
            Ok(Box::new(snowflake::Snowflake::new(token, model, &host)))
        }
        _ => Err(format!("{which} is not a provider Corelens knows.")),
    }
}

#[tauri::command(async)]
pub fn ai_settings(state: State<'_, AppState>) -> CmdResult<AiSettings> {
    Ok(current(state.inner()))
}

/// Changes one setting; `None` clears it back to its default.
#[tauri::command(async)]
pub fn ai_setting_set(
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    value: Option<String>,
) -> CmdResult<AiSettings> {
    let _switching = crate::mcp::local_only_switching();
    let before = crate::mcp::Scope::now(state.inner());
    let out = crate::mcp::forward::saving_local_only(|| set_setting(state.inner(), key, value))?;
    let after = crate::mcp::Scope::now(state.inner());
    crate::mcp::local_only_followed(&app, crate::mcp::Cause::App, &before, &after);
    Ok(out)
}

pub(crate) fn set_setting(
    state: &AppState,
    key: String,
    value: Option<String>,
) -> CmdResult<AiSettings> {
    if !KEYS.contains(&key.as_str()) {
        return Err(format!("{key} is not an AI setting."));
    }
    crate::policy::permit_setting(&key, value.as_deref())?;
    let value = match (key.as_str(), value) {
        (_, None) => None,
        ("aiProvider", Some(v))
            if !LOCAL_PROVIDERS.contains(&v.as_str()) && current(state).local_only =>
        {
            let s = current(state);
            return Err(format!(
                "Local only is on {}, so the chat can use only Ollama or a local AI server on this computer, not {}. {}",
                where_local_only(&s),
                provider_name(&v),
                how_to_turn_local_only_off(&s)
            ));
        }
        ("aiOllamaBaseUrl" | "aiLocalBaseUrl", Some(v))
            if current(state).local_only && !on_this_computer(&v) =>
        {
            let whose = if key == "aiOllamaBaseUrl" {
                "Ollama's"
            } else {
                "the local AI server's"
            };
            return Err(format!("Local only is on {}, so {whose} address must be this computer (localhost, 127.0.0.1 or ::1).", where_local_only(&current(state))));
        }
        ("aiModel.ollama", Some(v)) if current(state).local_only && ollama::is_cloud_model(&v) => {
            return Err(cloud_model_refused(
                where_local_only(&current(state)),
                v.trim(),
            ));
        }
        (k, Some(v)) if k.starts_with(CONTEXT_PREFIX) && v.trim().is_empty() => None,
        (k, Some(v)) if k.starts_with(CONTEXT_PREFIX) => Some(check_context(&v)?.to_string()),
        ("aiOpenAiBaseUrl" | "aiOllamaBaseUrl" | "aiLocalBaseUrl", Some(v))
            if v.trim().is_empty() =>
        {
            None
        }
        ("aiOpenAiBaseUrl" | "aiOllamaBaseUrl" | "aiLocalBaseUrl", Some(v)) => Some(check_url(&v)?),
        ("aiSnowflakeAccount", Some(v)) if v.trim().is_empty() => None,
        ("aiSnowflakeAccount", Some(v)) => {
            snowflake::host_for(&v)?;
            Some(v.trim().to_string())
        }
        ("aiAnthropicWorkspace", Some(v)) if v.trim().is_empty() => None,
        ("aiAnthropicWorkspace", Some(v)) => Some(check_workspace(&v)?),
        ("aiLocalOnly" | HOLD_PERSONAL, Some(v)) => (v == "1").then(|| "1".to_string()),
        ("aiProvider", Some(v)) if PROVIDERS.contains(&v.as_str()) => Some(v),
        ("aiProvider", Some(v)) => return Err(format!("{v} is not a provider Corelens knows.")),
        ("aiChatEnabled", Some(v)) => (v == "1").then(|| "1".to_string()),
        (k, Some(v)) if k.starts_with(MAY_CHANGE_PREFIX) => {
            Some(if v == "1" { "1" } else { "0" }.to_string())
        }
        ("aiConnectedTools" | "aiDiscoveryTools", Some(v)) => (v == "1").then(|| "1".to_string()),
        // The page says what its question named; that is kept only while
        // it is what is chosen here.
        ("aiChatAgreed", Some(named)) => Some(agreed_to(&named, &current(state))?),
        (_, Some(v)) => Some(v.trim().chars().take(200).collect()),
    };
    // An agreement is kept where it holds: inside a local-only workspace it
    // is the agreement to Ollama on this computer, kept apart.
    let stored_key = if key == "aiChatAgreed" {
        agreed_key(&current(state))
    } else {
        key.as_str()
    };
    {
        let conn = state.db.lock().map_err(db_err)?;
        db::set_setting(&conn, stored_key, value.as_deref()).map_err(db_err)?;
        // Turned off: turning it on again asks again.
        if key == "aiChatEnabled" && value.is_none() {
            db::set_setting(&conn, "aiChatAgreed", None).map_err(db_err)?;
            db::set_setting(&conn, AGREED_LOCAL_ONLY, None).map_err(db_err)?;
        }
        // Local only turned on: the provider chosen is left as chosen, and
        // `settings_with` runs the chat on this computer while it is on. A
        // local provider's address elsewhere is set aside, so the address
        // on this computer is used, and comes back when local only goes
        // off, unless another was typed meanwhile.
        if key == "aiLocalOnly" {
            let kept = db::all_settings(&conn).map_err(db_err)?;
            for k in ["aiOllamaBaseUrl", "aiLocalBaseUrl"] {
                let aside = format!("{k}{SET_ASIDE}");
                if value.is_some() {
                    if let Some(u) = kept.get(k).filter(|u| !on_this_computer(u)) {
                        db::set_setting(&conn, &aside, Some(u)).map_err(db_err)?;
                        db::set_setting(&conn, k, None).map_err(db_err)?;
                    }
                } else {
                    if let (Some(u), None) = (kept.get(&aside), kept.get(k)) {
                        db::set_setting(&conn, k, Some(u)).map_err(db_err)?;
                    }
                    db::set_setting(&conn, &aside, None).map_err(db_err)?;
                }
            }
        }
    }
    crate::applog::info("ai", &format!("setting {key} changed"));
    if let Some(provider) = key.strip_prefix(MAY_CHANGE_PREFIX) {
        let now = current(state);
        crate::mcp::ledger::note_logged(
            state,
            &crate::mcp::redact::Secrets::default(),
            None,
            "ai.may_change",
            crate::mcp::ledger::ENGINEER,
            serde_json::json!({
                "provider": provider,
                "mayChange": now.may_change.get(provider).copied().unwrap_or(false),
                "chosen": value.is_some(),
            }),
        );
        return Ok(now);
    }
    Ok(current(state))
}

/// Reads the provider's key from the clipboard into the keychain.
#[tauri::command(async)]
pub fn ai_key_import(state: State<'_, AppState>, provider: String) -> CmdResult<AiSettings> {
    keys::import_from_clipboard(&provider)?;
    Ok(current(state.inner()))
}

#[tauri::command(async)]
pub fn ai_key_forget(state: State<'_, AppState>, provider: String) -> CmdResult<AiSettings> {
    keys::forget(&provider)?;
    Ok(current(state.inner()))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub id: String,
    pub label: String,
    /// Whether it calls tools, where the provider says (Ollama).
    pub tools: Option<bool>,
    /// Whether its name marks a model Ollama runs in its own cloud.
    pub cloud: bool,
    /// The most context it can hold, in tokens, where the provider says
    /// (Ollama).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_context: Option<u64>,
}

async fn list_models(settings: &AiSettings, which: &str) -> Result<Vec<ModelInfo>, String> {
    // The model chosen does not stand in the way of a list to choose
    // another from (an Ollama cloud model under local only).
    let mut unchosen = settings.clone();
    unchosen.models.insert(which.to_string(), String::new());
    let p = build(&unchosen, which)?;
    match which {
        "anthropic" => {
            let key = keys::read("anthropic")?.unwrap_or_default();
            let v = provider::get(
                p.as_ref(),
                &anthropic::models_url(anthropic::API),
                &anthropic::Anthropic::new(key, String::new())
                    .in_workspace(&settings.anthropic_workspace)
                    .headers(),
            )
            .await
            .map_err(|e| e.to_string())?;
            // The list also says how much each model reads and writes.
            window::learn_from_anthropic(&v);
            Ok(anthropic::models_from(&v)
                .into_iter()
                .map(|(id, label)| ModelInfo {
                    id,
                    label,
                    tools: Some(true),
                    cloud: false,
                    max_context: None,
                })
                .collect())
        }
        "openai" | "local" => {
            let base = if which == "local" {
                &settings.local_base_url
            } else {
                &settings.openai_base_url
            };
            let o = openai::OpenAi {
                id: if which == "local" { "local" } else { "openai" },
                key: keys::read(which)?.unwrap_or_default(),
                model: String::new(),
                base: base.clone(),
                style: openai::Style::Responses,
            };
            let v = provider::get(
                p.as_ref(),
                &format!("{}/models", base.trim_end_matches('/')),
                &o.headers(),
            )
            .await
            .map_err(|e| e.to_string())?;
            Ok(openai::models_from(&v)
                .into_iter()
                .map(|(id, label)| ModelInfo {
                    id,
                    label,
                    tools: None,
                    cloud: false,
                    max_context: None,
                })
                .collect())
        }
        "snowflake" => {
            let host = snowflake::host_for(&settings.snowflake_account)?;
            let sf = snowflake::Snowflake::new(
                keys::read("snowflake")?.unwrap_or_default(),
                String::new(),
                &host,
            );
            let v = provider::get(p.as_ref(), &snowflake::models_url(&host), &sf.headers())
                .await
                .map_err(|e| e.to_string())?;
            let listed = snowflake::models_from(&v);
            // Nothing read from the list: the models Snowflake documents.
            let ids = if listed.is_empty() {
                snowflake::TOOL_MODELS
                    .iter()
                    .map(|s| s.to_string())
                    .collect()
            } else {
                listed
            };
            Ok(ids
                .into_iter()
                .map(|id| ModelInfo {
                    tools: Some(snowflake::calls_tools(&id)),
                    cloud: false,
                    max_context: None,
                    label: String::new(),
                    id,
                })
                .collect())
        }
        _ => {
            let o = ollama::Ollama {
                model: String::new(),
                base: settings.ollama_base_url.clone(),
                num_ctx: ollama::DEFAULT_NUM_CTX,
            };
            let v = provider::get(p.as_ref(), &o.tags_url(), &[])
                .await
                .map_err(|e| e.to_string())?;
            let mut out = Vec::new();
            for (id, size) in ollama::models_from(&v) {
                let show = provider::post_json(
                    p.as_ref(),
                    &o.show_url(),
                    &[],
                    &serde_json::json!({ "model": id }),
                )
                .await
                .ok();
                out.push(ModelInfo {
                    tools: show.as_ref().and_then(ollama::calls_tools),
                    max_context: show.as_ref().and_then(ollama::most_context),
                    cloud: ollama::is_cloud_model(&id),
                    label: size,
                    id,
                });
            }
            Ok(out)
        }
    }
}

/// What LM Studio says the local AI server's chosen model is loaded with,
/// and the most it can hold, read from its own model list. `(None, None)`
/// where the server does not say (a server that is not LM Studio, or a
/// model not loaded).
pub(crate) async fn local_context(
    settings: &AiSettings,
) -> Result<(Option<u64>, Option<u64>), String> {
    local_context_with(settings, keys::read("local")?.unwrap_or_default()).await
}

/// [`local_context`] with the server's key given. Held to what a turn is:
/// the chat on, and local only's address rule.
pub(crate) async fn local_context_with(
    settings: &AiSettings,
    key: zeroize::Zeroizing<String>,
) -> Result<(Option<u64>, Option<u64>), String> {
    if !settings.chat_enabled {
        return Err("AI chat in Corelens is off. Switch it on in Settings → AI first.".into());
    }
    if let Some(why) = not_local(settings, "local") {
        return Err(why);
    }
    let model = settings.models.get("local").cloned().unwrap_or_default();
    let Some(url) = openai::lmstudio_models_url(&settings.local_base_url) else {
        return Ok((None, None));
    };
    let o = openai::OpenAi {
        id: "local",
        key,
        model: String::new(),
        base: settings.local_base_url.clone(),
        style: openai::Style::Chat,
    };
    Ok(match provider::get(&o, &url, &o.headers()).await {
        Ok(v) => openai::lmstudio_context(&v, &model),
        Err(_) => (None, None),
    })
}

/// The fix for a local AI server whose model was loaded with too little
/// context.
fn reload_fix(model: &str) -> String {
    let model = if model.trim().is_empty() {
        "<model>"
    } else {
        model.trim()
    };
    format!("Reload the model with a larger context, for example lms load {model} --context-length {}, or clear this conversation and ask again.", ollama::DEFAULT_NUM_CTX)
}

/// How much the model a turn on `which` runs on can hold, and what to do
/// when a request does not fit: Ollama's from its setting, which every
/// request asks for; a local AI server's as LM Studio reports it (`loaded`),
/// or else as its setting says it was loaded. `None` for the others.
pub(crate) fn context_limit(
    settings: &AiSettings,
    which: &str,
    loaded: Option<u64>,
) -> Option<chat::ContextLimit> {
    let setting = u64::from(
        settings
            .context_tokens
            .get(which)
            .copied()
            .unwrap_or(ollama::DEFAULT_NUM_CTX),
    );
    let model = settings.models.get(which).cloned().unwrap_or_default();
    match which {
        "ollama" => Some(chat::ContextLimit {
            tokens: setting,
            fix: format!("Raise Context length (tokens) for Ollama in Settings → AI → AI providers, to {} or more, or clear this conversation and ask again.", ollama::DEFAULT_NUM_CTX),
        }),
        "local" => Some(match loaded {
            Some(tokens) => chat::ContextLimit {
                tokens,
                fix: reload_fix(&model),
            },
            None => chat::ContextLimit {
                tokens: setting,
                fix: format!("If the server was loaded with more, set Context length (tokens) for the local AI server in Settings → AI to that. Otherwise: {}", reload_fix(&model)),
            },
        }),
        _ => None,
    }
}

/// What Settings → AI shows of a local provider's context: what it is set
/// to, what the server says it was loaded with, and what a chat with the
/// whole tool list needs.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextCheck {
    pub setting: u32,
    /// What LM Studio says the model is loaded with; read only when asked.
    pub loaded: Option<u64>,
    /// The most the model can hold, as LM Studio says.
    pub max: Option<u64>,
    /// The estimated context a chat with the whole tool list needs.
    pub needed: u64,
    pub model: String,
    /// What to do when the context is below `needed`; empty when it is not.
    pub fix: String,
}

pub(crate) fn context_check(
    settings: &AiSettings,
    which: &str,
    loaded: Option<u64>,
    max: Option<u64>,
) -> Result<ContextCheck, String> {
    if !LOCAL_PROVIDERS.contains(&which) {
        return Err(format!(
            "{} takes no context length setting.",
            provider_name(which)
        ));
    }
    let model = settings.models.get(which).cloned().unwrap_or_default();
    // The size as this provider sends it; nothing is sent to build it.
    let shape: Box<dyn Provider> = if which == "ollama" {
        Box::new(ollama::Ollama {
            model: model.clone(),
            base: settings.ollama_base_url.clone(),
            num_ctx: ollama::DEFAULT_NUM_CTX,
        })
    } else {
        Box::new(openai::OpenAi {
            id: "local",
            key: Default::default(),
            model: model.clone(),
            base: settings.local_base_url.clone(),
            style: openai::Style::Chat,
        })
    };
    let needed = chat::tokens_needed(
        shape.as_ref(),
        settings.may_change.get(which).copied().unwrap_or(false),
    );
    let limit = context_limit(settings, which, loaded);
    let fix = match &limit {
        Some(l) if l.tokens < needed => l.fix.clone(),
        _ => String::new(),
    };
    Ok(ContextCheck {
        setting: settings
            .context_tokens
            .get(which)
            .copied()
            .unwrap_or(ollama::DEFAULT_NUM_CTX),
        loaded,
        max,
        needed,
        model,
        fix,
    })
}

/// A local provider's context, for Settings → AI. With `read`, and only
/// then, the local AI server is asked what its model is loaded with (a
/// model list, no question): when the engineer presses Refresh models.
#[tauri::command]
pub async fn ai_context_check(
    state: State<'_, AppState>,
    provider: String,
    read: bool,
) -> CmdResult<ContextCheck> {
    if read {
        crate::policy::permit_provider(&provider)?;
    }
    let settings = current(state.inner());
    let (loaded, max) = if read && provider == "local" {
        local_context(&settings).await?
    } else {
        (None, None)
    };
    context_check(&settings, &provider, loaded, max)
}

/// How long LM Studio may take to load a model: tens of gigabytes from a
/// disk.
const LOADING: std::time::Duration = std::time::Duration::from_secs(600);

/// Has LM Studio load the local AI server's chosen model with the context
/// length set here, in place of the copy it has loaded, when the engineer
/// presses Load. Answers with what it is then loaded with.
#[tauri::command]
pub async fn ai_context_load(state: State<'_, AppState>) -> CmdResult<ContextCheck> {
    crate::policy::permit_provider("local")?;
    let settings = current(state.inner());
    let key = keys::read("local")?.unwrap_or_default();
    let (loaded, max) = load_with_context(&settings, key).await?;
    context_check(&settings, "local", loaded, max)
}

/// [`ai_context_load`] with the server's key given.
pub(crate) async fn load_with_context(
    settings: &AiSettings,
    key: zeroize::Zeroizing<String>,
) -> Result<(Option<u64>, Option<u64>), String> {
    if !settings.chat_enabled {
        return Err("AI chat in Corelens is off. Switch it on in Settings → AI first.".into());
    }
    if let Some(why) = not_local(settings, "local") {
        return Err(why);
    }
    let model = settings.models.get("local").cloned().unwrap_or_default();
    if model.trim().is_empty() {
        return Err("Choose the model first, beside the chat's provider.".into());
    }
    let wanted = u64::from(
        settings
            .context_tokens
            .get("local")
            .copied()
            .unwrap_or(ollama::DEFAULT_NUM_CTX),
    );
    let not_lm = || {
        "This server does not load models when asked, which LM Studio 0.4.0 and later does. Load the model with that context in the server itself.".to_string()
    };
    let list_url = openai::lmstudio_models_url(&settings.local_base_url).ok_or_else(not_lm)?;
    let (load, unload) = openai::lmstudio_load_urls(&settings.local_base_url).ok_or_else(not_lm)?;
    let o = openai::OpenAi {
        id: "local",
        key,
        model: String::new(),
        base: settings.local_base_url.clone(),
        style: openai::Style::Chat,
    };
    let headers = o.headers();
    let list = provider::get(&o, &list_url, &headers)
        .await
        .map_err(|_| not_lm())?;
    let key = openai::lmstudio_key(&list, &model)
        .ok_or_else(|| format!("LM Studio does not list a model called {model}."))?;
    let (_, max) = openai::lmstudio_context(&list, &model);
    if let Some(max) = max.filter(|m| wanted > *m) {
        return Err(format!(
            "{model} holds at most {max} tokens. Set {max} or less."
        ));
    }
    let had = openai::lmstudio_instances(&list, &model);
    if had.len() == 1 && had[0].1 == Some(wanted) {
        return Ok((Some(wanted), max));
    }
    // The copy loaded now makes room for the new one: two of them rarely
    // fit in the memory of one graphics card.
    for (id, _) in &had {
        provider::post_json(
            &o,
            &unload,
            &headers,
            &serde_json::json!({ "instance_id": id }),
        )
        .await
        .map_err(|e| format!("LM Studio did not unload {id}: {e}"))?;
    }
    let ask = |context: u64| serde_json::json!({ "model": key, "context_length": context, "echo_load_config": true });
    match provider::post_json_within(&o, &load, &headers, &ask(wanted), LOADING).await {
        Ok(v) => Ok((
            v["load_config"]["context_length"].as_u64().or(Some(wanted)),
            max,
        )),
        Err(e) => {
            // As it was, so that the chat still has its model.
            let back = match had.first().and_then(|(_, c)| *c) {
                None => String::new(),
                Some(before) => {
                    match provider::post_json_within(&o, &load, &headers, &ask(before), LOADING)
                        .await
                    {
                        Ok(_) => format!(" It is loaded with {before} tokens again."),
                        Err(_) => " It is not loaded now: load it in LM Studio.".into(),
                    }
                }
            };
            Err(format!("LM Studio did not load {model} with {wanted} tokens, most often for want of memory: {e}.{back}"))
        }
    }
}

/// The provider's models, asked for when the engineer presses Refresh.
#[tauri::command]
pub async fn ai_models(state: State<'_, AppState>, provider: String) -> CmdResult<Vec<ModelInfo>> {
    models_in(state.inner(), &provider).await
}

/// [`ai_models`].
pub(crate) async fn models_in(state: &AppState, provider: &str) -> CmdResult<Vec<ModelInfo>> {
    crate::policy::permit_provider(provider)?;
    let settings = current(state);
    list_models(&settings, provider).await
}

/// Asks the provider one small thing and says what came back.
#[tauri::command]
pub async fn ai_test_connection(state: State<'_, AppState>, provider: String) -> CmdResult<String> {
    test_connection_in(state.inner(), provider).await
}

/// [`ai_test_connection`].
pub(crate) async fn test_connection_in(state: &AppState, provider: String) -> CmdResult<String> {
    crate::policy::permit_provider(&provider)?;
    let settings = current(state);
    let model = settings.models.get(&provider).cloned().unwrap_or_default();
    let models = list_models(&settings, &provider).await?;
    let found = models.iter().find(|m| m.id == model);
    let mut said = connected(&settings, &provider, &model, &models, found);
    if provider == "local" {
        if let Ok((Some(loaded), max)) = local_context(&settings).await {
            let check = context_check(&settings, "local", Some(loaded), max)?;
            said.push_str(&format!("\nLoaded with {loaded} tokens of context."));
            if !check.fix.is_empty() {
                said.push_str(&format!(
                    " A chat with the whole tool list needs about {} tokens. {}",
                    check.needed, check.fix
                ));
            }
        }
    }
    Ok(said)
}

fn connected(
    settings: &AiSettings,
    provider: &str,
    model: &str,
    models: &[ModelInfo],
    found: Option<&ModelInfo>,
) -> String {
    match (provider, found) {
        ("ollama", Some(m)) if m.tools == Some(false) => ProviderError::NoTools(format!("Connected, but the Ollama model {model} cannot call tools, which the chat needs. Pull a model that can — {} — and choose it.", ollama::TOOL_MODELS)).to_string(),
        ("snowflake", Some(m)) if m.tools == Some(false) => ProviderError::NoTools(format!("Connected, but Snowflake does not offer tool calls on {model}, which the chat needs. Choose a Claude or OpenAI model.")).to_string(),
        (_, Some(_)) => format!("Connected: {} models available, {model} among them.", models.len()),
        ("snowflake", None) => format!("Connected: {} models listed; {model} is not among them. Cross-region inference may still serve it, and the first question will say if not.", models.len()),
        ("local", None) if model.trim().is_empty() => format!("Connected: {} models listed. Choose one of them as the model.", models.len()),
        ("local", None) => format!("Connected: {} models listed; {model} is not among them. Press Refresh models on the local AI server's card under AI providers, then choose one the server has under Model in AI chat in Corelens.", models.len()),
        ("openai", None) if settings.openai_base_url != openai::API => format!("Connected: {} models listed; {model} is not among them, which an OpenAI-compatible server may still accept.", models.len()),
        (_, None) => format!("Connected, but {model} is not among the {} models this account can use. Choose one of them.", models.len()),
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct History {
    pub rows: Vec<transcript::Row>,
    pub session: provider::Usage,
    pub running: bool,
    /// What ended or interrupted a turn, each among the rows by its id.
    pub notes: Vec<transcript::Note>,
    /// The reply a running turn is writing, as far as it has come: it is
    /// in no row yet.
    pub streaming: String,
    /// What a running turn is waiting for, if it is waiting.
    pub waiting: Option<String>,
}

/// The open project's conversation.
#[tauri::command(async)]
pub fn ai_chat_history(
    state: State<'_, AppState>,
    ai: State<'_, AiState>,
    limit: Option<i64>,
) -> CmdResult<History> {
    let Some(project) = open_project(&state) else {
        return Ok(History {
            rows: Vec::new(),
            session: Default::default(),
            running: false,
            notes: Vec::new(),
            streaming: String::new(),
            waiting: None,
        });
    };
    let conn = chat::db(&state);
    let rows =
        transcript::list(&conn, &project, limit.unwrap_or(500).clamp(1, 5000)).map_err(db_err)?;
    let notes =
        transcript::notes(&conn, &project, rows.first().map_or(0, |r| r.id)).map_err(db_err)?;
    let session = transcript::totals(&conn, &project).map_err(db_err)?;
    let running = ai
        .running
        .lock()
        .map(|r| r.get(&project).is_some_and(|h| !h.inner().is_finished()))
        .unwrap_or(false);
    let live = if running {
        ai.live(&project)
    } else {
        Live::default()
    };
    Ok(shown(rows, notes, session, running, live))
}

/// The conversation as the panel is handed it. A reply is followed as it
/// is written and kept when it is whole; in the moment between the two it
/// is in both, and is handed over once, as the row.
pub(crate) fn shown(
    rows: Vec<transcript::Row>,
    notes: Vec<transcript::Note>,
    session: provider::Usage,
    running: bool,
    live: Live,
) -> History {
    let kept_already = matches!(
        rows.last().map(|r| &r.message),
        Some(provider::Message::Assistant { text, .. }) if !live.text.is_empty() && *text == live.text
    );
    History {
        rows,
        session,
        running,
        notes,
        streaming: if kept_already {
            String::new()
        } else {
            live.text
        },
        waiting: live.waiting,
    }
}

/// The open project's conversation as Markdown, or, given one, the text of
/// an answer the panel shows. Read-only, and every part passes the gate
/// with the secrets the vault holds now (see [`export`]). Readable whatever
/// the licence, as every export is.
#[tauri::command(async)]
pub fn ai_chat_export(state: State<'_, AppState>, answer: Option<String>) -> CmdResult<String> {
    crate::licence::permit(&state, crate::licence::Action::Export)?;
    let project =
        open_project(&state).ok_or("Open the project whose conversation you want first.")?;
    let secrets = crate::mcp::vault_secrets(&state);
    let conn = state.db.lock().map_err(db_err)?;
    let name = db::load_project(&conn, &project)
        .map_err(db_err)?
        .map(|p| p.meta.name)
        .unwrap_or_default();
    let now = crate::mcp::now_ms();
    Ok(match answer {
        Some(text) => export::answer(&name, &text, &secrets, now),
        None => {
            let rows = transcript::list(&conn, &project, i64::MAX).map_err(db_err)?;
            export::conversation(&name, &rows, &secrets, now)
        }
    })
}

/// Clears the open project's conversation, or every project's.
#[tauri::command(async)]
pub fn ai_chat_clear(state: State<'_, AppState>, all_projects: bool) -> CmdResult<usize> {
    let project = if all_projects {
        None
    } else {
        Some(open_project(&state).ok_or("Open a project first.")?)
    };
    let conn = state.db.lock().map_err(db_err)?;
    // The state of the job goes with the conversation it was kept for.
    match &project {
        Some(p) => job::clear(&conn, p).map_err(db_err)?,
        None => {
            conn.execute("DELETE FROM job_state", []).map_err(db_err)?;
        }
    }
    transcript::clear(&conn, project.as_deref()).map_err(db_err)
}

/// A turn that may begin: the settings it runs on, its provider, and the
/// terminal lines a copilot question carries.
pub(crate) struct Ready {
    pub project: String,
    pub settings: AiSettings,
    pub which: String,
    pub provider: Box<dyn Provider>,
    pub copilot: Option<copilot::Copilot>,
}

/// Everything a turn is held to before anything is sent: the licence, a
/// project open, the chat on and agreed to, local only, a question typed.
/// Only then are a copilot question's lines read from the session; a
/// refusal before that touches no session.
pub(crate) fn ready(
    state: &AppState,
    text: &str,
    attachment: Option<&copilot::Attachment>,
) -> Result<Ready, String> {
    crate::licence::permit(state, crate::licence::Action::AiChat)?;
    let project = open_project(state)
        .ok_or("Open a project first: the chat works on the project open in Corelens.")?;
    let settings = current(state);
    let which = settings.provider.clone();
    may_send(&settings)?;
    // Built here so a missing key or a chat that is off is said at once.
    let provider = build(&settings, &which)?;
    if which == "local"
        && settings
            .models
            .get("local")
            .is_none_or(|m| m.trim().is_empty())
    {
        return Err("No model is chosen for the local AI server yet: press Refresh models on its card in Settings → AI → AI providers, then choose one under Model in AI chat in Corelens.".into());
    }
    if text.trim().is_empty() {
        return Err("Type a question first.".into());
    }
    let copilot = attachment
        .map(|a| copilot::prepare(state, &project, a))
        .transpose()?;
    Ok(Ready {
        project,
        settings,
        which,
        provider,
        copilot,
    })
}

/// The most of a question's context that is sent.
const ABOUT_CHARS: usize = 500;

/// The engineer's message as it is sent: the context it is about, if any,
/// in front of the question.
///
/// The context goes through the gate whole and is cut after: a secret
/// across the place it is cut would otherwise be cut in two, and its first
/// part would no longer be what the gate knows it by. A context the gate
/// cannot make safe is sent as the mark alone. The whole message goes
/// through the gate again as the turn sends it.
pub(crate) fn question(
    text: &str,
    context: Option<&str>,
    drafted: bool,
    secrets: &crate::mcp::redact::Secrets,
) -> String {
    use crate::mcp::redact;
    // One Corelens wrote says so, and nobody else's is taken for one.
    let text = if drafted {
        format!("{}{}", chat::DRAFTED, text.trim())
    } else {
        text.trim().to_string()
    };
    let about =
        context
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .map(|c| match redact::gate(c, secrets) {
                Ok(clean) => redact::cut(&clean, ABOUT_CHARS).trim_end().to_string(),
                Err(redact::Withheld) => redact::MARK.to_string(),
            });
    match about.filter(|c| !c.is_empty()) {
        // On one line: a name holding a line break would otherwise put the
        // rest of itself among the engineer's own words.
        Some(c) => format!(
            "[About: {}]\n{text}",
            c.split_whitespace().collect::<Vec<_>>().join(" ")
        ),
        None => text,
    }
}

/// The log's line for a turn that ended with an error, the error cut
/// short: scrubbed whole first, since a secret cut in two is no longer what
/// the log's scrub knows it by.
fn turn_failed(which: &str, error: &str) -> String {
    format!(
        "a turn on {which} ended with an error: {}",
        crate::mcp::redact::cut(&crate::applog::scrub(error), 200)
    )
}

/// Sends the engineer's message and runs the turn; what happens arrives on
/// [`EVENT`]. `context` names what the question is about (a device, a
/// link, a finding), put in front of the message. `attachment` names lines
/// of an open terminal session by their numbers, which Rust reads from the
/// session itself and sends with this question only.
#[tauri::command]
pub async fn ai_chat_send(
    app: AppHandle,
    text: String,
    context: Option<String>,
    attachment: Option<copilot::Attachment>,
    drafted: Option<bool>,
) -> CmdResult<()> {
    let state = app.state::<AppState>();
    let ready = ready(state.inner(), &text, attachment.as_ref())?;
    begin(
        app.clone(),
        ready,
        text,
        context,
        // Not said is not known to be the engineer's own.
        drafted.unwrap_or(true),
        false,
    )
    .await
}

/// Goes on with the open project's conversation from where its last turn
/// stopped: after an error (the provider could not be reached, the limit
/// of tries was used up) or a Stop. Nothing is added as a question; what
/// the tools returned up to there is kept and is not asked for again.
#[tauri::command]
pub async fn ai_chat_resume(app: AppHandle) -> CmdResult<()> {
    let state = app.state::<AppState>();
    let ready = ready(state.inner(), RESUME, None)?;
    begin(app.clone(), ready, RESUME.into(), None, false, true).await
}

/// What stands for the question when a turn is carried on; never sent.
const RESUME: &str = "(carry on)";

/// Starts the turn a command was found ready for: a question, or the
/// conversation carried on.
async fn begin(
    app: AppHandle,
    ready: Ready,
    text: String,
    context: Option<String>,
    drafted: bool,
    resume: bool,
) -> CmdResult<()> {
    let state = app.state::<AppState>();
    let Ready {
        project,
        settings,
        which,
        provider,
        copilot,
    } = ready;
    // What the model can hold: a local AI server is asked what it was loaded
    // with (its model list, nothing of the question).
    let loaded = if which == "local" {
        local_context(&settings).await.ok().and_then(|(l, _)| l)
    } else {
        None
    };
    let limit = context_limit(&settings, &which, loaded);
    let message = question(
        &text,
        context.as_deref(),
        drafted,
        &crate::mcp::vault_secrets(state.inner()),
    );
    // Asked and answered under one lock, held until the new turn is in
    // its place: two questions sent at the same moment both found no turn
    // running, and both ran. Nothing below waits.
    let ai = app.state::<AiState>();
    let mut running = ai.running.lock().unwrap_or_else(|e| e.into_inner());
    if running
        .get(&project)
        .is_some_and(|h| !h.inner().is_finished())
    {
        return Err("A question is still being answered; wait for it, or press Stop.".into());
    }
    ai.unfollow(&project);
    let app2 = app.clone();
    let pid = project.clone();
    let handle = tauri::async_runtime::spawn(async move {
        let app3 = app2.clone();
        let project = pid.clone();
        let failed = guarded(async move {
            let state = app2.state::<AppState>();
            let hub = app2.state::<crate::mcp::changes::ChangeHub>();
            let emit_activity = |a: &crate::mcp::Activity| {
                let _ = app2.emit("corelens://mcp-activity", a);
            };
            let emit_change = |c: &crate::mcp::changes::Change| {
                let _ = app2.emit(crate::mcp::changes::EVENT, c);
            };
            let host = crate::mcp::Host {
                state: state.inner(),
                templates: crate::collection::templates_dir(&app2).ok(),
                ssh_port: 22,
                emit: &emit_activity,
                changes: Some(hub.inner()),
                emit_change: &emit_change,
                source: crate::mcp::Source::Chat {
                    provider: which.clone(),
                    model: provider.model().to_string(),
                },
                app: Some(app2.clone()),
            };
            let emit = |e: chat::ChatEvent| {
                app2.state::<AiState>().follow(&pid, &e);
                let _ = app2.emit(EVENT, chat::event_json(&pid, &e));
            };
            // Every call is recorded in `provider::record`, this one too.
            let keep_body = |_: &Value| {};
            let cfg = chat::ChatConfig {
                provider: provider.as_ref(),
                max_tool_calls: settings.max_tool_calls,
                tool_output_chars: settings.tool_output_chars,
                copilot,
                context: limit,
                resume,
            };
            if let Err(e) = chat::run_turn(&host, &pid, &cfg, &message, &emit, &keep_body).await {
                crate::applog::warn("chat", &turn_failed(&which, &e));
                emit(chat::ChatEvent::Error { message: e });
            }
        })
        .await;
        if let Err(message) = failed {
            crate::applog::warn("chat", "a turn ended on a fault inside the application");
            if let Some(state) = app3.try_state::<AppState>() {
                chat::keep_note(state.inner(), &project, "error", &message);
            }
            let e = chat::ChatEvent::Error { message };
            app3.state::<AiState>().follow(&project, &e);
            let _ = app3.emit(EVENT, chat::event_json(&project, &e));
        }
    });
    running.insert(project, handle);
    Ok(())
}

/// Stops the open project's running turn. A proposal it was waiting on is
/// withdrawn; a change it is carrying out is finished first.
#[tauri::command]
pub async fn ai_chat_stop(app: AppHandle) -> CmdResult<bool> {
    let state = app.state::<AppState>();
    let Some(project) = open_project(&state) else {
        return Ok(false);
    };
    match end_turn(&app, &project) {
        None => Ok(false),
        Some(true) => {
            stopped(&app, &project);
            let _ = app.emit(
                EVENT,
                serde_json::json!({ "projectId": project, "kind": "stopped" }),
            );
            Ok(true)
        }
        // Heard, and said: the answer goes on for as long as the change
        // does, and the panel is told so (`stopping`), since the turn is
        // still running and its Stop button has to stay.
        Some(false) => {
            let _ = app.emit(EVENT, serde_json::json!({ "projectId": project, "kind": "stopping", "message": "An approved change is being carried out on a device. This stops as soon as it has finished, so that the device is not left with half of it." }));
            Ok(true)
        }
    }
}

/// The last call to a provider — a turn, the model list or a connection
/// test: method, URL, headers with the key redacted, the body (after the
/// redaction gate), the status and what came back.
#[tauri::command(async)]
pub fn ai_last_request(provider: String) -> CmdResult<String> {
    let body = provider::last_exchange(&provider);
    Ok(match body {
        Some(b) => {
            let text = serde_json::to_string_pretty(&b).unwrap_or_default();
            if text.len() > 400_000 {
                format!(
                    "{}\n… (cut at 400 000 characters)",
                    &text[..text
                        .char_indices()
                        .take_while(|(i, _)| *i < 400_000)
                        .last()
                        .map(|(i, _)| i)
                        .unwrap_or(0)]
                )
            } else {
                text
            }
        }
        None => format!("Nothing has been sent to {provider} since Corelens started."),
    })
}
