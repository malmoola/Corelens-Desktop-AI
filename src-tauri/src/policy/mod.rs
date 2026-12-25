//! An administrator's policy: settings a company's IT sets for every copy
//! on its computers, which the person using the copy cannot change.
//!
//! **Where it is read from**, machine first, then the signed-in account:
//!
//! - Windows: the registry, `HKLM\SOFTWARE\Policies\Ritaj\Corelens Desktop AI`
//!   then the same path under `HKCU`; values are `REG_SZ`, `REG_DWORD`, or
//!   `REG_MULTI_SZ` for a list.
//! - macOS: managed preferences for the domain `com.ritajit.corelens-desktop-ai`,
//!   as a configuration profile installs them:
//!   `/Library/Managed Preferences/com.ritajit.corelens-desktop-ai.plist`
//!   for the computer, then
//!   `/Library/Managed Preferences/<user>/com.ritajit.corelens-desktop-ai.plist`
//!   for the signed-in account.
//! - Linux: `/etc/corelens-desktop-ai/policy.json`, then
//!   `~/.config/corelens-desktop-ai/policy.json` (or under `XDG_CONFIG_HOME`).
//!
//! **A value from the account's layer can only make a key stricter**, never
//! looser: the machine's word stands wherever it is the stricter one. On
//! Linux the file in `/etc` is the only one an administrator alone can
//! write, so this is what keeps a person's own file from undoing it; on
//! Windows and macOS it keeps `HKCU` and the per-user profile below the
//! machine's.
//!
//! **Every key is optional.** One that is absent is the person's to decide.
//! One that is present but cannot be read is taken at its strictest (AI
//! off, no provider, changes off, and so on), and the problem is shown in
//! Settings → Support. A layer that cannot be read at all puts every key
//! at its strictest, since which keys it meant to set cannot be known.
//!
//! **Enforced where the action happens**, not only on the page: the doors
//! the licence already guards (AI, proposals, approvals) ask
//! [`permit`] too; the update check, a telnet session or crawl, the
//! assistants' bridge, the shared projects folder and each setting a key
//! governs ask the gate for that key.

mod sources;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, RwLock};

use serde::Serialize;

pub use sources::{Layer, Raw, Source, SystemSource};

/// What a key controls, by name, as an administrator writes it.
pub const KEYS: &[&str] = &[
    "aiMode",
    "aiProviders",
    "updateCheck",
    "telnet",
    "changes",
    "requireApprover",
    "auditSyslog",
    "sharedProjects",
    "mcpBridge",
];

/// The AI the policy allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AiMode {
    Off,
    LocalOnly,
    Allowed,
}

/// Where a syslog server for the ledger is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Syslog {
    pub host: String,
    pub port: u16,
    /// `udp` or `tcp`.
    pub transport: String,
}

/// One key as it holds, and where it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub key: String,
    /// The value as it holds, in words.
    pub value: String,
    /// Where it was read, or which layers when both set it.
    pub origin: String,
}

/// The policy as it holds now, every layer merged.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Policy {
    pub ai_mode: Option<AiMode>,
    /// The providers allowed; `None` is any.
    pub ai_providers: Option<Vec<String>>,
    pub update_check_off: bool,
    pub telnet_off: bool,
    pub changes_off: bool,
    pub require_approver: bool,
    pub audit_syslog: Option<Syslog>,
    pub shared_projects_off: bool,
    pub mcp_bridge_off: bool,
    /// Each key that is set, with its origin.
    pub entries: Vec<Entry>,
    /// What could not be read, and what was done instead.
    pub problems: Vec<String>,
    /// Every place looked in, whether or not anything was there.
    pub looked: Vec<String>,
}

impl Policy {
    /// Whether anything at all is managed.
    #[cfg(test)]
    pub fn managed(&self) -> bool {
        !self.entries.is_empty()
    }

    /// Whether AI is off by policy.
    pub fn ai_off(&self) -> bool {
        self.ai_mode == Some(AiMode::Off)
    }

    /// Whether AI is held to this computer by policy.
    pub fn ai_local_only(&self) -> bool {
        self.ai_mode == Some(AiMode::LocalOnly)
    }

    fn origin(&self, key: &str) -> String {
        self.entries
            .iter()
            .find(|e| e.key == key)
            .map(|e| e.origin.clone())
            .unwrap_or_default()
    }

    fn refusal(&self, key: &str, what: &str) -> String {
        format!(
            "{what} Your organisation's policy does not allow it ({key}, set in {}). Ask your IT department if you need it.",
            self.origin(key)
        )
    }
}

// ------------------------------------------------------------------ reading

/// One key read from one layer: its value at the layer's word, or what
/// failed to read.
enum Read<T> {
    Set(T),
    /// Present, but not a value the key takes: the key at its strictest.
    Malformed(String),
}

fn word(raw: &Raw) -> Option<String> {
    match raw {
        Raw::Str(s) => Some(s.trim().to_ascii_lowercase()),
        _ => None,
    }
}

/// `off`, or `on`, as words, numbers (0, 1) or booleans.
fn switch(raw: &Raw) -> Read<bool> {
    let off = match raw {
        Raw::Int(0) | Raw::Bool(false) => Some(true),
        Raw::Int(1) | Raw::Bool(true) => Some(false),
        Raw::Str(_) => match word(raw).as_deref() {
            Some("off" | "0" | "false" | "disabled") => Some(true),
            Some("on" | "1" | "true" | "allowed" | "enabled") => Some(false),
            _ => None,
        },
        _ => None,
    };
    match off {
        Some(off) => Read::Set(off),
        None => Read::Malformed(format!("{} is neither off nor on", raw.shown())),
    }
}

fn yes_no(raw: &Raw) -> Read<bool> {
    let yes = match raw {
        Raw::Int(1) | Raw::Bool(true) => Some(true),
        Raw::Int(0) | Raw::Bool(false) => Some(false),
        Raw::Str(_) => match word(raw).as_deref() {
            Some("true" | "1" | "yes" | "on") => Some(true),
            Some("false" | "0" | "no" | "off") => Some(false),
            _ => None,
        },
        _ => None,
    };
    match yes {
        Some(y) => Read::Set(y),
        None => Read::Malformed(format!("{} is neither true nor false", raw.shown())),
    }
}

fn ai_mode(raw: &Raw) -> Read<AiMode> {
    match word(raw).as_deref() {
        Some("off") => Read::Set(AiMode::Off),
        Some("local-only") => Read::Set(AiMode::LocalOnly),
        Some("allowed") => Read::Set(AiMode::Allowed),
        _ => Read::Malformed(format!("{} is not off, local-only or allowed", raw.shown())),
    }
}

fn providers(raw: &Raw) -> Read<Vec<String>> {
    let listed: Vec<String> = match raw {
        Raw::List(l) => l.iter().map(|s| s.trim().to_ascii_lowercase()).collect(),
        Raw::Str(s) => s
            .split([',', ';'])
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect(),
        _ => return Read::Malformed(format!("{} is not a list of providers", raw.shown())),
    };
    if let Some(bad) = listed
        .iter()
        .find(|p| !crate::ai::PROVIDERS.contains(&p.as_str()))
    {
        return Read::Malformed(format!(
            "{bad} is not a provider Corelens knows ({})",
            crate::ai::PROVIDERS.join(", ")
        ));
    }
    Read::Set(listed)
}

/// `host:port`, `udp://host:port` or `tcp://host:port`; `[addr]:port` for
/// IPv6. UDP unless named. `off` or empty is no forwarding.
fn syslog(raw: &Raw) -> Read<Option<Syslog>> {
    let Raw::Str(s) = raw else {
        return Read::Malformed(format!("{} is not host:port", raw.shown()));
    };
    let s = s.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("off") {
        return Read::Set(None);
    }
    let (transport, rest) = match s.split_once("://") {
        Some((t, rest)) => (t.to_ascii_lowercase(), rest),
        None => ("udp".to_string(), s),
    };
    let bad = || {
        Read::Malformed(format!(
            "{s} is not host:port, udp://host:port or tcp://host:port"
        ))
    };
    let parsed = match crate::mcp::forward::Transport::parse(&transport) {
        Ok(t @ (crate::mcp::forward::Transport::Udp | crate::mcp::forward::Transport::Tcp)) => t,
        _ => return bad(),
    };
    let (host, port) = match rest.rsplit_once(':') {
        Some((h, p)) => (h, p),
        None => return bad(),
    };
    let Ok(port) = port.parse::<u16>() else {
        return bad();
    };
    match crate::mcp::forward::Destination::checked(host, Some(port), parsed, None) {
        Ok(d) => Read::Set(Some(Syslog {
            host: d.host,
            port: d.port,
            transport,
        })),
        Err(_) => bad(),
    }
}

/// The layers merged: the machine's first, then each one after it, which
/// may only make a key stricter.
pub fn resolve(layers: &[Layer]) -> Policy {
    let mut p = Policy::default();
    let mut origins: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
    let note = |origins: &mut BTreeMap<&'static str, Vec<String>>, key: &'static str, at: &str| {
        let list = origins.entry(key).or_default();
        if !list.iter().any(|o| o == at) {
            list.push(at.to_string());
        }
    };
    for layer in layers {
        p.looked.push(layer.origin.clone());
        let values = match &layer.values {
            Ok(Some(v)) => v,
            Ok(None) => continue,
            Err(e) => {
                // Which keys it meant to set cannot be known, so each is
                // taken at its strictest.
                p.problems.push(format!(
                    "{} could not be read ({e}), so every key is at its strictest until it is fixed: AI and changes are off, and so are telnet, the update check, shared projects and the AI bridge; no AI provider is allowed and a second approver is required.",
                    layer.origin
                ));
                p.ai_mode = Some(AiMode::Off);
                p.ai_providers = Some(Vec::new());
                p.changes_off = true;
                p.telnet_off = true;
                p.update_check_off = true;
                p.shared_projects_off = true;
                p.mcp_bridge_off = true;
                p.require_approver = true;
                for key in [
                    "aiMode",
                    "aiProviders",
                    "updateCheck",
                    "telnet",
                    "changes",
                    "requireApprover",
                    "sharedProjects",
                    "mcpBridge",
                ] {
                    note(&mut origins, key, &layer.origin);
                }
                continue;
            }
        };
        for (key, raw) in values {
            let Some(key) = KEYS.iter().find(|k| k.eq_ignore_ascii_case(key)).copied() else {
                p.problems.push(format!(
                    "{}: {key} is not a policy key Corelens knows, and was ignored.",
                    layer.origin
                ));
                continue;
            };
            let mut malformed = |why: String, instead: &str| {
                p.problems
                    .push(format!("{}: {key}: {why}, so {instead}.", layer.origin));
            };
            match key {
                "aiMode" => {
                    let m = match ai_mode(raw) {
                        Read::Set(m) => m,
                        Read::Malformed(why) => {
                            malformed(why, "AI is off");
                            AiMode::Off
                        }
                    };
                    p.ai_mode = Some(p.ai_mode.map_or(m, |had| had.min(m)));
                }
                "aiProviders" => {
                    let l = match providers(raw) {
                        Read::Set(l) => l,
                        Read::Malformed(why) => {
                            malformed(why, "no provider is allowed");
                            Vec::new()
                        }
                    };
                    p.ai_providers = Some(match p.ai_providers.take() {
                        Some(had) => had.into_iter().filter(|h| l.contains(h)).collect(),
                        None => l,
                    });
                }
                "requireApprover" => match yes_no(raw) {
                    Read::Set(y) => p.require_approver |= y,
                    Read::Malformed(why) => {
                        malformed(why, "a second approver is required");
                        p.require_approver = true;
                    }
                },
                "auditSyslog" => match syslog(raw) {
                    Read::Set(s) => {
                        // The machine's server stands; an account's adds one
                        // only where the machine named none.
                        if p.audit_syslog.is_none() {
                            p.audit_syslog = s;
                        }
                    }
                    Read::Malformed(why) => {
                        malformed(why, "changes are off, since the ledger cannot be forwarded");
                        p.changes_off = true;
                        note(&mut origins, "changes", &layer.origin);
                    }
                },
                _ => {
                    let off = match switch(raw) {
                        Read::Set(off) => off,
                        Read::Malformed(why) => {
                            malformed(why, "it is off");
                            true
                        }
                    };
                    let slot = match key {
                        "updateCheck" => &mut p.update_check_off,
                        "telnet" => &mut p.telnet_off,
                        "changes" => &mut p.changes_off,
                        "sharedProjects" => &mut p.shared_projects_off,
                        _ => &mut p.mcp_bridge_off,
                    };
                    *slot |= off;
                }
            }
            note(&mut origins, key, &layer.origin);
        }
    }
    p.entries = KEYS
        .iter()
        .filter_map(|k| {
            let origin = origins.get(k)?.join(" and ");
            Some(Entry {
                key: k.to_string(),
                value: shown_value(&p, k),
                origin,
            })
        })
        .collect();
    p
}

fn shown_value(p: &Policy, key: &str) -> String {
    let off_on = |off: bool| if off { "off" } else { "on" }.to_string();
    match key {
        "aiMode" => match p.ai_mode {
            Some(AiMode::Off) => "off",
            Some(AiMode::LocalOnly) => "local-only",
            _ => "allowed",
        }
        .to_string(),
        "aiProviders" => match &p.ai_providers {
            Some(l) if l.is_empty() => "none".into(),
            Some(l) => l.join(", "),
            None => "any".into(),
        },
        "updateCheck" => off_on(p.update_check_off),
        "telnet" => off_on(p.telnet_off),
        "changes" => off_on(p.changes_off),
        "requireApprover" => p.require_approver.to_string(),
        "auditSyslog" => p
            .audit_syslog
            .as_ref()
            .map(|s| format!("{}://{}:{}", s.transport, host_shown(&s.host), s.port))
            .unwrap_or_else(|| "off".into()),
        "sharedProjects" => off_on(p.shared_projects_off),
        _ => off_on(p.mcp_bridge_off),
    }
}

fn host_shown(host: &str) -> String {
    if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_string()
    }
}

// ------------------------------------------------------------------ holding

static CURRENT: RwLock<Option<Arc<Policy>>> = RwLock::new(None);

#[cfg(test)]
thread_local! {
    /// A test's policy, on its own thread: tests run side by side and
    /// never see one another's.
    static TEST: std::cell::RefCell<Option<Arc<Policy>>> = const { std::cell::RefCell::new(None) };
}

/// The policy as it holds now; none until it is read.
pub fn current() -> Arc<Policy> {
    #[cfg(test)]
    if let Some(p) = TEST.with(|t| t.borrow().clone()) {
        return p;
    }
    CURRENT
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .clone()
        .unwrap_or_default()
}

fn install(p: Policy) -> Arc<Policy> {
    let p = Arc::new(p);
    #[cfg(test)]
    TEST.with(|t| *t.borrow_mut() = Some(Arc::clone(&p)));
    #[cfg(not(test))]
    {
        *CURRENT.write().unwrap_or_else(|p| p.into_inner()) = Some(Arc::clone(&p));
    }
    // The forwarding worker follows the policy's server, and sleeps while
    // nothing is forwarded: it looks again now.
    crate::mcp::forward::switched();
    p
}

/// A policy of one computer-wide layer of `values` (a JSON object), held
/// for the calling test's thread.
#[cfg(test)]
pub(crate) fn hold_for_test(values: serde_json::Value) -> Arc<Policy> {
    struct One(Layer);
    impl Source for One {
        fn layers(&self) -> Vec<Layer> {
            vec![self.0.clone()]
        }
    }
    load_from(&One(Layer {
        origin: "/etc/corelens-desktop-ai/policy.json".into(),
        values: Ok(Some(sources::from_json(&values.to_string()).unwrap())),
    }))
}

/// Reads the policy from `source` and holds it from now on.
pub fn load_from(source: &dyn Source) -> Arc<Policy> {
    let p = install(resolve(&source.layers()));
    for problem in &p.problems {
        crate::applog::warn("policy", problem);
    }
    p
}

/// Reads this computer's policy: at start and whenever Settings opens.
pub fn load() -> Arc<Policy> {
    load_from(&SystemSource)
}

// ------------------------------------------------------------------ gates

/// The doors the licence guards, asked of the policy too: AI (the chat,
/// the assistants' tools, investigations and live sessions) while AI is
/// off, and proposing or applying a change while changes are.
pub fn permit(action: crate::licence::Action) -> Result<(), String> {
    use crate::licence::Action;
    let p = current();
    match action {
        Action::AiChat | Action::AiTool | Action::Investigation | Action::LiveSession
            if p.ai_off() =>
        {
            Err(p.refusal("aiMode", "AI is turned off on this computer."))
        }
        Action::Proposal | Action::Change if p.changes_off => Err(p.refusal(
            "changes",
            "Changes to devices and controllers are turned off on this computer: nothing is proposed, saved or applied.",
        )),
        _ => Ok(()),
    }
}

/// Whether a question may go to `provider`.
pub fn permit_provider(provider: &str) -> Result<(), String> {
    let p = current();
    if p.ai_off() {
        return Err(p.refusal("aiMode", "AI is turned off on this computer."));
    }
    if p.ai_local_only() && !crate::ai::LOCAL_PROVIDERS.contains(&provider) {
        return Err(p.refusal(
            "aiMode",
            &format!(
                "AI may use only a model on this computer, not {}.",
                crate::ai::provider_name(provider)
            ),
        ));
    }
    if let Some(allowed) = &p.ai_providers {
        if !allowed.iter().any(|a| a == provider) {
            return Err(p.refusal(
                "aiProviders",
                &format!(
                    "{} is not an allowed AI provider.",
                    crate::ai::provider_name(provider)
                ),
            ));
        }
    }
    Ok(())
}

/// Whether AI must stay on this computer.
pub fn ai_local_only() -> bool {
    current().ai_local_only()
}

/// The update check, refused where the policy turns it off.
pub fn permit_update_check() -> Result<(), String> {
    let p = current();
    if p.update_check_off {
        return Err(p.refusal(
            "updateCheck",
            "Checking for updates is turned off on this computer.",
        ));
    }
    Ok(())
}

/// Going back to the version before asks the same address and fetches an
/// installer as an update does: where the update check is off, so is it.
pub fn permit_going_back() -> Result<(), String> {
    let p = current();
    if p.update_check_off {
        return Err(p.refusal(
            "updateCheck",
            "Going back to the previous version is turned off on this computer, as checking for updates is.",
        ));
    }
    Ok(())
}

pub fn permit_telnet() -> Result<(), String> {
    let p = current();
    if p.telnet_off {
        return Err(p.refusal("telnet", "Telnet is turned off on this computer: use SSH."));
    }
    Ok(())
}

/// A crawl's, backup's or collection's transport word: anything that
/// logs in over telnet is refused while telnet is off. The word is read
/// by the most lenient of the runs' parsers (the collection's, which trims
/// and takes `ssh_then_telnet` too), so no spelling one of them takes as
/// telnet gets past.
pub fn permit_transport(word: Option<&str>) -> Result<(), String> {
    use corelens_collect::run::Transport;
    match Transport::parse(word) {
        Transport::Telnet | Transport::SshThenTelnet => permit_telnet(),
        Transport::Ssh => Ok(()),
    }
}

pub fn permit_changes() -> Result<(), String> {
    permit(crate::licence::Action::Proposal)
}

pub fn permit_bridge() -> Result<(), String> {
    let p = current();
    if p.mcp_bridge_off {
        return Err(p.refusal(
            "mcpBridge",
            "The AI bridge for assistants is turned off on this computer.",
        ));
    }
    if p.ai_off() {
        return Err(p.refusal(
            "aiMode",
            "AI is turned off on this computer, and with it the AI bridge for assistants.",
        ));
    }
    // An assistant reaching Corelens over the bridge may send what it reads
    // to a model anywhere; with only models on this computer allowed, that
    // cannot be held to them, so the bridge stays off.
    if let Some(allowed) = &p.ai_providers {
        if !allowed
            .iter()
            .any(|a| !crate::ai::LOCAL_PROVIDERS.contains(&a.as_str()))
        {
            return Err(p.refusal(
                "aiProviders",
                "Only AI models on this computer are allowed, and an assistant using the AI bridge may send what it reads elsewhere, so the bridge is turned off.",
            ));
        }
    }
    Ok(())
}

pub fn permit_shared() -> Result<(), String> {
    let p = current();
    if p.shared_projects_off {
        return Err(p.refusal(
            "sharedProjects",
            "Keeping projects in a shared folder is turned off on this computer.",
        ));
    }
    Ok(())
}

/// The syslog server every project's ledger is forwarded to, when the
/// policy names one.
pub fn audit_destination() -> Option<crate::mcp::forward::Destination> {
    let s = current().audit_syslog.clone()?;
    let t = crate::mcp::forward::Transport::parse(&s.transport).ok()?;
    crate::mcp::forward::Destination::checked(&s.host, Some(s.port), t, None).ok()
}

/// Refuses changing ledger forwarding by hand while the policy sets it.
pub fn permit_forward_setting() -> Result<(), String> {
    let p = current();
    if p.audit_syslog.is_some() {
        return Err(p.refusal(
            "auditSyslog",
            "Forwarding the ledger is set by your organisation and cannot be changed here.",
        ));
    }
    Ok(())
}

/// A setting the page writes that a policy key governs: refused when it
/// would loosen what the policy holds.
pub fn permit_setting(key: &str, value: Option<&str>) -> Result<(), String> {
    let p = current();
    let on = value.is_some_and(|v| !v.trim().is_empty() && v != "0");
    match key {
        "updateCheckOnStart" if on && p.update_check_off => Err(p.refusal(
            "updateCheck",
            "Checking for updates is turned off on this computer.",
        )),
        "sharedProjectsFolder" if on && p.shared_projects_off => Err(p.refusal(
            "sharedProjects",
            "Keeping projects in a shared folder is turned off on this computer.",
        )),
        "scanTransport" => permit_transport(value),
        "aiChatEnabled" if on && p.ai_off() => {
            Err(p.refusal("aiMode", "AI is turned off on this computer."))
        }
        "aiLocalOnly" if value != Some("1") && p.ai_local_only() => Err(p.refusal(
            "aiMode",
            "AI is held to this computer by your organisation, so local only stays on.",
        )),
        "aiProvider" if on => permit_provider(value.unwrap_or_default().trim()),
        "aiConnectedTools" | "aiDiscoveryTools" | "aiDiagramTools" if on && p.ai_off() => {
            Err(p.refusal("aiMode", "AI is turned off on this computer."))
        }
        k if on && k.starts_with("aiMayChange.") && p.changes_off => Err(p.refusal(
            "changes",
            "Changes to devices are turned off on this computer.",
        )),
        _ => Ok(()),
    }
}

// --------------------------------------------------------- second approver

/// The longest name an approver may type.
const APPROVER_MAX: usize = 100;

/// The second approver named for each change approved and not yet
/// recorded, by change id.
static APPROVERS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// Whether `name` is the person asking: the account signed in here, with
/// or without its domain.
fn same_person(name: &str, requester: &str) -> bool {
    let bare = |s: &str| {
        s.rsplit(['\\', '/'])
            .next()
            .unwrap_or(s)
            .split('@')
            .next()
            .unwrap_or(s)
            .trim()
            .to_lowercase()
    };
    name.trim().eq_ignore_ascii_case(requester.trim()) || bare(name) == bare(requester)
}

/// While a second approver is required, the name typed for one: present,
/// one line, and not the person asking. Without the policy, `None` and no
/// check. The name is kept for `id`'s decision record.
pub fn second_approver(
    id: &str,
    typed: Option<&str>,
    requester: &str,
) -> Result<Option<String>, String> {
    let p = current();
    if !p.require_approver {
        return Ok(None);
    }
    let name = typed.map(str::trim).unwrap_or_default();
    if name.is_empty() {
        return Err(p.refusal(
            "requireApprover",
            "A change here must be approved by a second person: type the approver's name.",
        ));
    }
    if name.chars().count() > APPROVER_MAX || name.chars().any(char::is_control) {
        return Err(format!(
            "The approver's name is one line of at most {APPROVER_MAX} characters."
        ));
    }
    if same_person(name, requester) || name.eq_ignore_ascii_case("operator") {
        return Err(p.refusal(
            "requireApprover",
            "The approver must be someone other than the person asking for the change.",
        ));
    }
    let name = name.to_string();
    let mut held = APPROVERS.lock().unwrap_or_else(|e| e.into_inner());
    held.retain(|(k, _)| k != id);
    if held.len() >= 256 {
        held.remove(0);
    }
    held.push((id.to_string(), name.clone()));
    Ok(Some(name))
}

/// The second approver named for `id`, taken for its decision record.
pub fn take_approver(id: &str) -> Option<String> {
    let mut held = APPROVERS.lock().unwrap_or_else(|e| e.into_inner());
    let at = held.iter().position(|(k, _)| k == id)?;
    Some(held.remove(at).1)
}

// ------------------------------------------------------------ audit syslog

/// Forwarding as the policy sets it, for every project: on to the
/// policy's server, whatever was set by hand. Called on each pass of the
/// forwarding worker. Returns how many projects were set.
pub fn follow_audit_syslog(state: &crate::commands::AppState) -> usize {
    let Some(to) = audit_destination() else {
        return 0;
    };
    use crate::mcp::{forward, ledger};
    let projects: Vec<String> = match state.db.lock() {
        Ok(conn) => conn
            .prepare("SELECT id FROM projects")
            .and_then(|mut s| {
                s.query_map([], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .unwrap_or_default(),
        Err(_) => return 0,
    };
    let mut set = 0;
    for project in projects {
        let done = (|| -> Result<bool, String> {
            let conn = state
                .db
                .lock()
                .map_err(|_| "the database is busy".to_string())?;
            let now = forward::status(&conn, &project).map_err(|e| e.to_string())?;
            if now.enabled
                && now.host == to.host
                && now.port == to.port
                && now.transport == to.transport
            {
                return Ok(false);
            }
            if now.enabled {
                forward::turn_off(&conn, &project)?;
            }
            // From the chain's beginning: a project's records from before
            // the policy was first followed (or before this pass, for a
            // project made since the last) reach the server too.
            forward::turn_on_whole(&conn, &project, &to, crate::db::now_ms())
        })();
        match done {
            Ok(true) => {
                set += 1;
                let body = serde_json::json!({ "host": to.host, "port": to.port, "transport": to.transport, "by": "policy" });
                ledger::note_logged(
                    state,
                    &crate::mcp::redact::Secrets::default(),
                    Some(&project),
                    forward::ON_KIND,
                    ledger::CORELENS,
                    body,
                );
            }
            Ok(false) => {}
            Err(e) => crate::applog::warn("policy", &format!("forwarding for {project}: {e}")),
        }
    }
    set
}

// ------------------------------------------------------------------ command

/// The policy as Settings shows it, read again now.
#[tauri::command]
pub async fn admin_policy(app: tauri::AppHandle) -> Policy {
    use tauri::Manager;
    let backend: Arc<dyn corelens_mcp::Backend> = crate::mcp::app_backend(&app);
    let p = reread(
        &SystemSource,
        &app.state::<crate::mcp::McpState>(),
        &app.state::<crate::commands::AppState>(),
        corelens_mcp::bridge::endpoint(&crate::db::data_dir()),
        backend,
    )
    .await;
    (*p).clone()
}

/// Reads the policy from `source` again and brings what it governs that
/// is already running into line with it.
pub(crate) async fn reread(
    source: &(dyn Source + Sync),
    mcp: &crate::mcp::McpState,
    state: &crate::commands::AppState,
    endpoint: corelens_mcp::bridge::Endpoint,
    backend: Arc<dyn corelens_mcp::Backend>,
) -> Arc<Policy> {
    let p = load_from(source);
    // A bridge listening when the policy now turns it off is stopped.
    crate::mcp::follow_settings(mcp, state, endpoint, backend).await;
    p
}
