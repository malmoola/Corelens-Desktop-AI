//! Claude — or any MCP client — using Corelens, from the app's side.
//!
//! The client starts `corelens-desktop-ai --mcp`, which speaks MCP and
//! forwards each tool call over a local, authenticated bridge
//! (`corelens_mcp::bridge`) to this window. Here the call is checked
//! against the open project, run, redacted, written to the audit log and
//! answered. Off by default: nothing listens until Settings → AI turns it
//! on, and turning it off removes the endpoint and its key.

pub mod audit;
pub mod bell;
pub mod changes;
pub mod diagram;
pub mod discovery;
#[cfg(test)]
pub mod fake_device;
pub mod filter;
pub mod forward;
pub mod investigation_cost;
pub mod investigations;
pub mod known;
pub mod ledger;
pub mod ledger_bundle;
pub mod ledger_file;
pub mod ledger_sign;
pub mod ledger_view;
#[cfg(test)]
pub(crate) mod local_only_tests;
pub mod meraki_tools;
pub mod openwrt;
#[cfg(test)]
mod phase6_tests;
pub mod project;
pub mod redact;
#[cfg(test)]
pub(crate) mod roundtrip;
pub mod show;
pub mod tools;

use corelens_diagnose::report::counted;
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
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Every secret the unlocked vault holds — every project's, every
/// workspace's and every left-over one's — so a result can be cleaned of
/// them by value. A workspace's login is opened with its workspace's key,
/// unwrapped with the vault's, so every workspace's logins are known here
/// whichever project is open. Nothing when locked: a locked vault opens no
/// session either, so no device output can carry one of its secrets.
pub(crate) fn vault_secrets(state: &AppState) -> redact::Secrets {
    let Ok(guard) = state.vault_key.lock() else {
        return redact::Secrets::default();
    };
    let Some(vault_key) = guard.as_ref() else {
        return redact::Secrets::default();
    };
    let Ok(conn) = state.db.lock() else {
        return redact::Secrets::default();
    };
    let every = db::every_credential_for_redaction(&conn).unwrap_or_default();
    let mut values = crate::managers::secrets(&conn, vault_key);
    values.extend(crate::applog::remembered_secrets());
    for stored in every {
        let Ok(key) = crate::vault_commands::login_key(&conn, vault_key, &stored) else {
            continue;
        };
        let key = &key;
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

/// The tools that hand on what a device or a document said, in its own
/// words. A saved password can stand there without a keyword beside it, and
/// then only its value tells it apart.
const READS_KEPT_TEXT: &[&str] = &[
    "get_config",
    "search",
    "history",
    "get_evidence",
    "get_diagnosis",
    "search_library",
    "read_document",
    "get_runbook",
    "run_show_command",
    "run_windows_read",
    "run_diagnostic",
];

/// Why `tool` hands nothing on while the vault is locked: the saved
/// passwords cannot be known, so they could not be taken out of the text.
/// `None` where no vault was made, which has none to look for.
fn unmaskable(state: &AppState, tool: &str) -> Option<String> {
    if !READS_KEPT_TEXT.contains(&tool)
        || state.vault_key.lock().map(|k| k.is_some()).unwrap_or(false)
    {
        return None;
    }
    let made = state
        .db
        .lock()
        .ok()
        .and_then(|conn| db::vault_header(&conn).ok())
        .is_none_or(|header| header.is_some());
    made.then(|| {
        vault_closed(
            state,
            "this text is not read: a saved password in it could not be masked",
            ", then ask again.",
        )
    })
}

/// The secrets a tool's result is cleaned of on its way to `source`.
/// Tagged, so the model can tell one removed value from another. An
/// assistant connected over the bridge runs wherever its client sends
/// it, so personal identifiers are held back from it when the setting
/// says so; the chat holds them back on its way to the provider.
pub(crate) fn result_secrets(state: &AppState, source: &Source) -> redact::Secrets {
    vault_secrets(state)
        .tagged()
        .holding_personal(matches!(source, Source::Mcp { .. }) && crate::ai::holds_personal(state))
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

/// The device a call reaches: the address to dial, the port on it, and the
/// logins to try, in order.
pub(crate) struct Prepared {
    pub(crate) device: project::Device,
    pub(crate) address: String,
    /// Its SSH port, by the one rule ([`crate::device_port`]).
    pub(crate) port: u16,
    /// Whether that is a port the device keeps itself in the project,
    /// rather than what a run or the protocol says of it.
    pub(crate) port_kept: bool,
    pub(crate) chain: Vec<(String, corelens_discover::ssh::Credentials)>,
}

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
    Mcp {
        client: Option<String>,
    },
    Chat {
        provider: String,
        model: String,
    },
    Operator,
    /// A diagnosis's fix plan, proposing its steps.
    Diagnose {
        run: String,
    },
    /// A plan the engineer approved, carrying out its steps.
    Plan {
        id: String,
    },
}

impl Source {
    pub fn kind(&self) -> &'static str {
        match self {
            Source::Mcp { .. } => "mcp",
            Source::Chat { .. } => "chat",
            Source::Operator => "operator",
            Source::Diagnose { .. } => "diagnose",
            Source::Plan { .. } => "plan",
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
            Source::Plan { id } => format!("The approved plan {id}"),
        }
    }
}

/// What a call needs from the window: its state, where the parser
/// templates are, the port SSH sessions dial for a device nothing says
/// another port of, where to say a call has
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

/// The hostnames discovery found per address in a project, newest first,
/// each with the port it was found on: what a collection run's prompts
/// showed, and what a crawl named each device it reached. A drawing may
/// never have been given them.
pub(crate) fn discovered_names(conn: &rusqlite::Connection, project_id: &str) -> Vec<project::Met> {
    let mut out: Vec<project::Met> = Vec::new();
    // Nought is a device whose port the run did not know (reached through a
    // neighbour, read over an API); a run from before the port was kept
    // says what the whole of it was pointed at.
    if let Ok(mut st) = conn.prepare(
        "SELECT d.host, d.prompt,
                CASE WHEN d.login_port IS NOT NULL THEN d.login_port
                     WHEN r.source != 'live' OR r.scope IS NULL THEN 0
                     WHEN COALESCE(json_extract(r.scope, '$.transport'), 'ssh') = 'telnet' AND COALESCE(json_extract(r.scope, '$.port'), 22) = 22 THEN 23
                     ELSE COALESCE(json_extract(r.scope, '$.port'), 22) END
         FROM collection_devices d JOIN collection_runs r ON r.id = d.run_id WHERE r.project_id = ?1 ORDER BY d.collected_at DESC LIMIT 5000",
    ) {
        if let Ok(rows) = st.query_map([project_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
        }) {
            out.extend(rows.flatten().map(|(address, prompt, port)| project::Met {
                address,
                name: project::hostname_from_prompt(&prompt),
                port: u16::try_from(port).ok().filter(|p| *p != 0),
            }));
        }
    }
    if let Ok(mut st) = conn.prepare(
        "SELECT c.device FROM crawl_run_devices c JOIN crawl_runs r ON r.id = c.run_id WHERE r.project_id = ?1 ORDER BY r.taken_at DESC LIMIT 5000",
    ) {
        if let Ok(rows) = st.query_map([project_id], |r| r.get::<_, String>(0)) {
            for json in rows.flatten() {
                let v: serde_json::Value = serde_json::from_str(&json).unwrap_or_default();
                let port = ["sshPort", "telnetPort"]
                    .iter()
                    .find_map(|k| v[*k].as_u64())
                    .and_then(|p| u16::try_from(p).ok())
                    .filter(|p| *p != 0);
                out.push(project::Met {
                    address: v["address"].as_str().unwrap_or("").to_string(),
                    name: v["hostname"].as_str().unwrap_or("").to_string(),
                    port,
                });
            }
        }
    }
    out.retain(|m| !m.address.trim().is_empty() && !m.name.trim().is_empty());
    out
}

/// What discovery met in a project, for telling what a session asked for
/// by a name would reach before one is opened: by the same rules as
/// [`login_for`], so an approval and the record of what was done under it
/// name one device alike.
pub(crate) struct Discovered<'a> {
    conn: &'a rusqlite::Connection,
    project_id: &'a str,
    all: &'a [project::Device],
    names: Vec<project::Met>,
    usual: u16,
}

impl<'a> Discovered<'a> {
    /// `usual`: the port of a device nothing says another of.
    pub(crate) fn of(
        conn: &'a rusqlite::Connection,
        project_id: &'a str,
        all: &'a [project::Device],
        usual: u16,
    ) -> Discovered<'a> {
        Discovered {
            conn,
            project_id,
            all,
            names: discovered_names(conn, project_id),
            usual,
        }
    }

    /// What the device a session asked for as `asked` reaches is called,
    /// where it is another one than `device`'s entry is managed as; none
    /// where it is that one; the reason where which one is not known.
    pub(crate) fn listed(
        &self,
        device: &project::Device,
        asked: &str,
    ) -> Result<Option<String>, String> {
        let Some(address) = project::session_address(device, asked, &self.names)
            .filter(|a| !device.target().is_some_and(|t| t.eq_ignore_ascii_case(a)))
        else {
            return Ok(None);
        };
        let port = crate::device_port::of_device(
            self.conn,
            self.project_id,
            self.all,
            device,
            &address,
            self.usual,
        );
        let mut there = device.clone();
        there.aliases = project::named_at(self.all, device, (&address, port), &self.names, asked)?;
        Ok(Some(project::called(&there, &address)))
    }
}

/// The project's devices with the hostnames discovery found at their
/// addresses: what every tool that takes a device by name resolves it
/// against, so a name one of them accepts is a name all of them accept.
pub(crate) fn devices_named(
    conn: &rusqlite::Connection,
    project_id: &str,
    document: &Value,
) -> Vec<project::Device> {
    let mut all = project::devices(document);
    project::with_discovered_names(&mut all, &discovered_names(conn, project_id));
    all
}

/// Why no saved login can be used while the vault's key is not in memory,
/// in words for an assistant to pass on: the vault is locked, or none was
/// ever made, which is nothing to unlock. `so` is what follows for the call
/// being refused and `then` how the sentence ends. Called only after the
/// vault was found closed and its lock let go; it reads the database alone.
pub(crate) fn vault_closed(state: &AppState, so: &str, then: &str) -> String {
    // Where the database cannot say, "locked" stands, as it always did.
    let made = state
        .db
        .lock()
        .ok()
        .and_then(|conn| db::vault_header(&conn).ok())
        .is_none_or(|header| header.is_some());
    if made {
        format!("The vault in Corelens is locked, so {so}. The engineer unlocks it in the Corelens window{then}")
    } else {
        format!("No vault has been made in Corelens yet, so {so}: no login was ever saved on this computer, and there is nothing to unlock. The engineer saves a login in the Corelens window{then}")
    }
}

/// The device a call names, the address and port to dial, and the logins to
/// try: the device's own first, then the project's. `usual` is the port of
/// a device nothing says another of ([`Host::ssh_port`]).
pub(crate) fn login_for(
    state: &AppState,
    project_id: &str,
    target: &str,
    usual: u16,
) -> Result<Prepared, String> {
    prepare(state, project_id, Wanted::Named(target), usual)
}

/// [`login_for`] for the device at one address and port, whatever it is
/// called now: what a change was made on. Two boxes can answer on one
/// address at two ports, and only the one on that port is given back; where
/// none is, the reason says where the device is now.
///
/// `kept` is whether the device kept that port itself in the project then.
/// Where it did not and keeps none now, the port it was read on stands,
/// whatever a run has met at the address since: nobody has said it moved,
/// and where it was read is better known than what a run was pointed at.
/// Not where another device of the project keeps that port by now.
pub(crate) fn login_at(
    state: &AppState,
    project_id: &str,
    device: &str,
    address: &str,
    (port, kept): (u16, bool),
    usual: u16,
) -> Result<Prepared, String> {
    prepare(
        state,
        project_id,
        Wanted::At {
            device,
            address,
            port,
            kept,
        },
        usual,
    )
}

/// The device a login is prepared for.
enum Wanted<'a> {
    /// By a name, an address or an id.
    Named(&'a str),
    /// By the address and port it was read at under the name `device`.
    At {
        device: &'a str,
        address: &'a str,
        port: u16,
        kept: bool,
    },
}

/// A device of the open project found by its name, where it is dialled and
/// what the project's devices are; no login chosen yet.
struct Found {
    device: project::Device,
    address: String,
    port: u16,
    port_kept: bool,
    all: Vec<project::Device>,
}

/// The device `target` names and where it is dialled, held to every rule a
/// login is held to ([`login_for`]) but for the login itself: for a server
/// whose login is not one of the network devices'.
pub(crate) fn device_for(
    state: &AppState,
    project_id: &str,
    target: &str,
) -> Result<(project::Device, String), String> {
    let f = find(state, project_id, Wanted::Named(target), 22)?;
    Ok((f.device, f.address))
}

fn find(
    state: &AppState,
    project_id: &str,
    wanted: Wanted<'_>,
    usual: u16,
) -> Result<Found, String> {
    // The logins below are the open project's; a device of any other is
    // given none of them.
    if open_project(state).as_deref() != Some(project_id) {
        return Err("That belongs to a project other than the one that is open.".into());
    }
    let (all, names, document) = {
        let conn = state.db.lock().map_err(db_err)?;
        let package = db::load_project(&conn, project_id)
            .map_err(db_err)?
            .ok_or("The project open in Corelens could not be read.")?;
        let names = discovered_names(&conn, project_id);
        let mut all = project::devices(&package.document);
        project::with_discovered_names(&mut all, &names);
        (all, names, package.document)
    };
    let dialled = |d: &project::Device, address: &str| {
        let conn = state.db.lock().map_err(db_err)?;
        Ok::<u16, String>(crate::device_port::of_device(
            &conn, project_id, &all, d, address, usual,
        ))
    };
    // The port a change was read on, where it is dialled again although the
    // project would say another.
    let mut as_read: Option<u16> = None;
    // What a device asked for by its address was read as.
    let read_as = match &wanted {
        Wanted::At { device, .. } => Some(*device),
        Wanted::Named(_) => None,
    };
    let (target, device) = match wanted {
        Wanted::Named(name) => (name, project::resolve(&all, name)?),
        Wanted::At {
            device,
            address,
            port,
            kept,
        } => {
            // The devices that list the address: one, as a rule, resolved
            // as any address is; the one on that port where several do.
            let mut there: Vec<(&project::Device, u16)> = Vec::new();
            for d in project::distinct(&all) {
                if d.answers_at(address) {
                    there.push((d, dialled(d, address)?));
                }
            }
            let on_port: Vec<&project::Device> = there
                .iter()
                .filter(|(_, p)| *p == port)
                .map(|(d, _)| *d)
                .collect();
            // The one it was read as, if it is still there: on that port, or,
            // moved, on whatever port. Two can have the one name.
            let named = |p: Option<u16>| {
                there
                    .iter()
                    .find(|(d, on)| d.label() == device && p.is_none_or(|p| *on == p))
            };
            let same_name = named(Some(port)).or_else(|| named(None));
            // Whether the port it was read on still stands for `d`.
            let stands = |d: &project::Device| {
                !kept
                    && crate::device_port::kept(&all, d, address).is_none()
                    && !crate::device_port::kept_by_another(&all, d, address, port)
            };
            let found = match (on_port.as_slice(), same_name) {
                (_, Some((d, p))) if *p == port => d,
                (_, Some((d, _))) if stands(d) => {
                    as_read = Some(port);
                    d
                }
                (_, Some((_, p))) => return Err(moved_port(device, address, *p, port)),
                ([one], None) => one,
                ([], None) => match there.as_slice() {
                    [] => project::resolve(&all, address)?,
                    [(d, _)] if stands(d) => {
                        as_read = Some(port);
                        d
                    }
                    [(_, p), ..] => return Err(moved_port(device, address, *p, port)),
                },
                (_, None) => project::resolve(&all, address)?,
            };
            (address, found)
        }
    };
    let mut device = device.clone();
    // Where it is managed, or, asked for by another device's management
    // address that this entry lists, that address.
    let address = project::session_address(&device, target, &names).ok_or_else(|| {
        format!(
            "{} has no address in the project, so Corelens cannot reach it.",
            device.label()
        )
    })?;
    let port = match as_read {
        Some(port) => port,
        None => dialled(&device, &address)?,
    };
    let port_kept = crate::device_port::kept(&all, &device, &address).is_some();
    // A device the assistant drew carries an address the assistant wrote,
    // and one drawn from a neighbour's report an address that neighbour
    // advertised. The project's logins go to it only once something else
    // vouches for that address.
    if device.hearsay() {
        let standing = {
            let conn = state.db.lock().map_err(db_err)?;
            known::Known::of(&conn, project_id, &document).standing(&address)
        };
        if standing == known::Standing::Unknown {
            return Err(format!(
                "{} {}, and nothing else in the project vouches for its address {address}: no run or sweep has reached it, it is in no subnet of the address register or of a device the project keeps, and the engineer did not write it in the chat. Corelens offers a saved login only to an address the project knows. The engineer can give the device a login of its own in its inspector, or name the address in the chat; propose_discovery for it asks them first.",
                device.label(),
                if device.field("discoveredVia") == "Assistant" {
                    "was added to the drawing by the assistant"
                } else {
                    "is in the drawing only because another device reported it"
                }
            ));
        }
    }
    // What discovery found at the address and port dialled, and nothing
    // found at the entry's other addresses: `called` names the device by it.
    device.aliases = match project::named_at(&all, &device, (&address, port), &names, target) {
        Ok(names) => names,
        // Where it was read, under the name it was read as.
        Err(why) => match read_as {
            Some(name) => vec![name.to_string()],
            None => return Err(why),
        },
    };
    if state.vault_key.lock().map(|k| k.is_none()).unwrap_or(true) {
        return Err(vault_closed(
            state,
            "no login can be used",
            ", then ask again.",
        ));
    }
    Ok(Found {
        device,
        address,
        port,
        port_kept,
        all,
    })
}

fn prepare(
    state: &AppState,
    project_id: &str,
    wanted: Wanted<'_>,
    usual: u16,
) -> Result<Prepared, String> {
    let Found {
        device,
        address,
        port,
        port_kept,
        all,
    } = find(state, project_id, wanted, usual)?;
    // The device's own login stays first. With none, the project's logins
    // are offered in their order, the one this device accepted last time,
    // in any job, ahead of the others.
    let own = Some(device.field("sshCredentialId").to_string())
        .filter(|c| !c.is_empty() && crate::vault_commands::credential_exists(state, c));
    let picked = own.is_some();
    let first = own
        .or_else(|| {
            crate::vault_commands::project_login_order(state, &[], None)
                .into_iter()
                .find(|id| crate::vault_commands::credential_exists(state, id))
        })
        .or_else(|| {
            crate::vault_commands::login_accepted_at(state, project_id, (&address, port))
        })
        .ok_or_else(|| {
            let other = state
                .db
                .lock()
                .ok()
                .map(|conn| crate::diagnose::reach::of_named(&conn, project_id, &all, &device))
                .filter(|r| !r.ways.is_empty())
                .map(|r| format!(" run_diagnostic reads it without one, through {}.", r.line()))
                .unwrap_or_default();
            format!(
                "No login is saved for {}, and none of the project's may be tried on it (Settings > Credentials, Only where chosen), so Corelens cannot log in to it. The engineer chooses its login in the inspector.{other}",
                device.label()
            )
        })?;
    let chain = crate::vault_commands::ssh_login_chain_for(
        state,
        Some(project_id),
        &first,
        picked,
        (&address, port),
    )?
    .logins;
    Ok(Prepared {
        device,
        address,
        port,
        port_kept,
        chain,
    })
}

/// Why a device is not dialled on the port it was read on, and where that
/// is put right: the project says another one now.
fn moved_port(device: &str, address: &str, now: u16, then: u16) -> String {
    format!("{device} ({address}) is logged in to on port {now} in the project now, not on port {then}, so Corelens did not dial it. If port {then} is still this device's, set it as its SSH port in the inspector, on the Identity tab")
}

/// The host keys a read, a diagnosis or a proposal is held to, whoever
/// started it: it signs in only where the key is kept already. Its devices
/// come from the drawing or from an assistant, so an address in it may be
/// any machine, and a login sent to one that only looks like the device is
/// a login given away. A key not kept waits for the person.
pub(crate) fn approved_host_keys(state: &AppState) -> Result<HostKeys, String> {
    let store = crate::discovery::load_host_keys(state)?;
    {
        let mut s = store
            .lock()
            .map_err(|_| "the remembered host keys could not be read".to_string())?;
        s.only_approved();
        #[cfg(test)]
        fake_keys::add_to(&mut s);
    }
    Ok(store)
}

type HostKeys = Arc<std::sync::Mutex<corelens_discover::hostkeys::HostKeyStore>>;

/// The keys of the fake devices of a test, which stand for devices whose
/// key the person has approved. One a test means to be met for the first
/// time is taken out with `forget`.
#[cfg(test)]
pub(crate) mod fake_keys {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    static KEYS: Mutex<BTreeMap<(String, u16), String>> = Mutex::new(BTreeMap::new());

    pub(crate) fn approve(address: &str, port: u16, key: &russh::keys::PrivateKey) {
        let shown = key
            .public_key()
            .fingerprint(russh::keys::HashAlg::Sha256)
            .to_string();
        KEYS.lock()
            .unwrap()
            .insert((address.to_string(), port), shown);
    }

    pub(crate) fn approve_all(sim: &corelens_sim::Simulator) {
        for (at, key) in sim.host_keys() {
            approve(&at.ip().to_string(), at.port(), &key);
        }
    }

    pub(crate) fn forget(address: &str, port: u16) -> String {
        KEYS.lock()
            .unwrap()
            .remove(&(address.to_string(), port))
            .expect("the fake device's key")
    }

    /// What answers on `port` is the fake device on `of`, through a relay.
    pub(crate) fn also_on(port: u16, of: u16) {
        let mut keys = KEYS.lock().unwrap();
        let key = keys[&("127.0.0.1".to_string(), of)].clone();
        keys.insert(("127.0.0.1".to_string(), port), key);
    }

    pub(super) fn add_to(store: &mut corelens_discover::hostkeys::HostKeyStore) {
        for ((address, port), key) in KEYS.lock().unwrap().iter() {
            store.vouch(address, *port, key);
        }
    }
}

/// The keys the session refused because nobody has approved them: each waits
/// in the window for the person, and the ledger says so.
pub(crate) fn first_contact(state: &AppState, project_id: &str, actor: &str, store: &HostKeys) {
    let refused = store
        .lock()
        .map(|mut s| s.take_unapproved())
        .unwrap_or_default();
    for (at, port, fingerprint) in refused {
        crate::api_certificates::wait_for_device(state, project_id, &at, port, &fingerprint);
        ledger::note_logged(
            state,
            &vault_secrets(state),
            Some(project_id),
            "host_key.waiting",
            actor,
            json!({ "address": crate::device_port::place(&at, port), "fingerprint": fingerprint }),
        );
    }
}

/// One read of a device. A vendor's list of releases comes back as what it
/// says about the device: see [`crate::releases`].
pub(crate) async fn run_show(host: &Host<'_>, project_id: &str, arguments: &Value) -> Raw {
    let raw = run_show_once(host, project_id, arguments).await;
    Box::pin(crate::releases::compared(host, project_id, arguments, raw)).await
}

pub(crate) async fn run_show_once(host: &Host<'_>, project_id: &str, arguments: &Value) -> Raw {
    let mut raw = Raw {
        result: Err(String::new()),
        device: String::new(),
        address: String::new(),
        command: String::new(),
    };
    let mut args: ShowArgs = match tools::args("run_show_command", arguments) {
        Ok(a) => a,
        Err(e) => {
            raw.result = Err(e);
            return raw;
        }
    };
    // The chat runs whatever reads or measures; an assistant over the
    // bridge is held to the lists.
    let in_chat = from_chat(&host.source);
    if in_chat {
        args.command = show::chat::written_out(&args.command);
    }
    let precheck = if in_chat {
        show::chat::precheck
    } else {
        show::precheck
    };
    raw.command = args.command.trim().to_string();
    let state = host.state;
    // Paging off or a wider terminal, asked for in the chat: answered, and
    // nothing is dialled. Over the bridge it is refused as it always was.
    if in_chat && show::sets_paging(&args.command) {
        raw.result = Ok(show::PAGING_NOT_NEEDED.into());
        return raw;
    }
    if let Err(why) = precheck(&args.command) {
        let body = json!({ "tool": "run_show_command", "target": args.target, "command": raw.command, "why": why });
        ledger::note_logged(
            state,
            &vault_secrets(state),
            Some(project_id),
            "refused",
            &host.source.describe(),
            body,
        );
    }
    let prepared = precheck(&args.command)
        .and_then(|_| login_for(state, project_id, &args.target, host.ssh_port));
    let Prepared {
        device,
        address,
        port,
        chain,
        ..
    } = match prepared {
        Ok(p) => p,
        Err(e) => {
            raw.result = Err(e);
            return raw;
        }
    };
    // The device the command reaches, which is not the entry's own name
    // where the entry lists another device's management address.
    raw.device = project::called(&device, &address);
    // With its port where that is not SSH's own: two boxes can answer on
    // one address, and the record says which of them was read.
    raw.address = crate::device_port::place(&address, port);
    let store = match approved_host_keys(state) {
        Ok(s) => s,
        Err(e) => {
            raw.result = Err(e);
            return raw;
        }
    };
    let logins: Vec<_> = chain.iter().map(|(_, c)| c.clone()).collect();
    for (id, _) in chain.iter().take(1) {
        crate::vault_commands::note_use(
            state,
            Some(project_id),
            id,
            "Claude: read-only show command",
            &raw.address,
        );
    }
    let ran = show::run_by(
        if in_chat {
            show::Reader::Chat
        } else {
            show::Reader::Listed
        },
        &raw.device,
        &address,
        port,
        &logins,
        &args.command,
        Arc::clone(&store),
        host.templates.as_deref(),
        // A filter on the command is applied to the output as the client
        // will get it, cleaned of the same secrets.
        &result_secrets(state, &host.source),
    )
    .await;
    crate::discovery::persist_host_keys_to(state, &store);
    first_contact(state, project_id, &host.source.describe(), &store);
    raw.result = ran.map(|r| r.text);
    raw
}

/// The states whose read found the vault held and is about to wait for it:
/// a test holding the vault waits on it for the call to be waiting there,
/// rather than guessing how long that takes.
#[cfg(test)]
mod vault_wait {
    use std::collections::BTreeSet;
    use std::sync::Mutex;

    /// By the state's address, which a state dropped may leave to another.
    static REACHED: Mutex<BTreeSet<usize>> = Mutex::new(BTreeSet::new());

    fn key(state: &crate::commands::AppState) -> usize {
        state as *const _ as usize
    }

    pub(super) fn reached(state: &crate::commands::AppState) {
        REACHED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key(state));
    }

    /// Forgets a state dropped before this one was made at its address.
    pub(super) fn forget(state: &crate::commands::AppState) {
        REACHED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&key(state));
    }

    pub(super) fn has_reached(state: &crate::commands::AppState) -> bool {
        REACHED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&key(state))
    }
}

fn run_read(state: &AppState, project_id: &str, tool: &str, arguments: &Value) -> Raw {
    let device = arguments
        .get("target")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    // Said only once the vault is found held, just before waiting for
    // it: whatever this read holds then, it holds while it waits.
    #[cfg(test)]
    if matches!(
        state.vault_key.try_lock(),
        Err(std::sync::TryLockError::WouldBlock)
    ) {
        vault_wait::reached(state);
    }
    let secrets = vault_secrets(state);
    let result = (|| -> Result<String, String> {
        // The vault before the database, as everywhere else, or two calls
        // at once can each hold the lock the other is waiting for.
        let vault_unlocked = state.vault_key.lock().map(|k| k.is_some()).unwrap_or(false);
        let conn = state.db.lock().map_err(db_err)?;
        let package = db::load_project(&conn, project_id)
            .map_err(db_err)?
            .ok_or("The project open in Corelens could not be read.")?;
        let backup_root = db::project_settings(&conn, project_id)
            .map_err(db_err)?
            .get("backupFolder")
            .cloned()
            .map(std::path::PathBuf::from);
        // A vault that was never made is neither locked nor unlocked.
        let vault = if vault_unlocked {
            tools::Vault::Unlocked
        } else if db::vault_header(&conn).map_err(db_err)?.is_some() {
            tools::Vault::Locked
        } else {
            tools::Vault::None
        };
        let ctx = tools::Ctx {
            conn: &conn,
            project: &package,
            backup_root,
            vault,
            secrets: &secrets,
        };
        tools::run(&ctx, tool, arguments)
    })();
    Raw {
        result,
        device,
        address: String::new(),
        command: String::new(),
    }
}

/// Whether a call reaches devices only inside an investigation the
/// engineer approved: an assistant's over the bridge. The in-app chat reads
/// devices without one (a read-only command or a diagnosis changes
/// nothing, and what does change a device waits for the change approval),
/// and so do the engineer's own work and a diagnosis's fix plan.
pub(crate) fn needs_investigation(source: &Source) -> bool {
    matches!(source, Source::Mcp { .. })
}

/// Whether a call is the in-app chat's: its reads of a device run at once,
/// and an investigation it names is a record of the work, not a permission.
pub(crate) fn from_chat(source: &Source) -> bool {
    matches!(source, Source::Chat { .. } | Source::Plan { .. })
}

/// The investigation a call from the chat names, where it names one that
/// is open and has budget left: what its commands are counted under. A
/// call that names none, or one that is closed, spent or of other devices,
/// runs all the same and is counted under none.
/// Where it names one it is not counted under, the second is what the
/// chat is told of that with the call's result.
fn recorded_under<'h>(
    host: &Host<'h>,
    project_id: &str,
    arguments: &Value,
    diagnosis: bool,
) -> (Option<investigations::Ticket<'h>>, Option<String>) {
    let Some(id) = arguments
        .get("investigation_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return (None, None);
    };
    match investigated(host, project_id, arguments, diagnosis) {
        Ok(ticket) => (Some(ticket), None),
        Err(refusal) => (
            None,
            Some(investigations::not_counted_under(
                host.state, project_id, id, &refusal,
            )),
        ),
    }
}

/// A call's result with what the chat is told about the investigation it
/// named and was not counted under.
fn told_not_counted(mut raw: Raw, note: Option<String>) -> Raw {
    if let Some(note) = note {
        raw.result = match raw.result {
            Ok(text) => Ok(format!("{text}\n\n{note}")),
            Err(text) => Err(format!("{text}\n\n{note}")),
        };
    }
    raw
}

/// The investigation a device-touching call names, admitted for the devices
/// it would touch.
fn investigated<'h>(
    host: &Host<'h>,
    project_id: &str,
    arguments: &Value,
    diagnosis: bool,
) -> Result<investigations::Ticket<'h>, String> {
    let names: Vec<String> = if diagnosis {
        arguments
            .get("targets")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    } else {
        arguments
            .get("target")
            .and_then(Value::as_str)
            .map(|t| vec![t.to_string()])
            .unwrap_or_default()
    };
    // By the same names every other tool takes, and as the devices they
    // are: an investigation covers devices, not whatever shares a name.
    let wanted = {
        let conn = host.state.db.lock().map_err(db_err)?;
        let package = db::load_project(&conn, project_id)
            .map_err(db_err)?
            .ok_or("The project open in Corelens could not be read.")?;
        let all = devices_named(&conn, project_id, &package.document);
        // A command goes to the address its target leads to, which for an
        // entry that lists two devices may be the second: that one is
        // admitted only where the investigation names it. A diagnosis
        // reads the entry where it is managed.
        let found = (!diagnosis).then(|| Discovered::of(&conn, project_id, &all, host.ssh_port));
        names
            .iter()
            .map(|n| {
                let d = project::resolve(&all, n)?;
                investigations::Wanted::reached(d, n, found.as_ref())
            })
            .collect::<Result<Vec<_>, String>>()?
    };
    investigations::admit_devices(host, project_id, arguments, &wanted)
}

/// A call's arguments without the investigation, for the tool behind it.
fn without_investigation(arguments: &Value) -> Value {
    let mut a = arguments.clone();
    if let Some(o) = a.as_object_mut() {
        o.remove("investigation_id");
    }
    a
}

/// The investigation a read of a firewall manager is made in. An FTD it
/// names is a device of the project inside that investigation; a read of
/// the whole manager needs the investigation alone.
fn investigated_ftd<'h>(
    host: &Host<'h>,
    project_id: &str,
    arguments: &Value,
) -> Result<investigations::Ticket<'h>, String> {
    let mut asked = arguments.clone();
    if let Some(o) = asked.as_object_mut() {
        o.remove("target");
        if let Some(ftd) = o
            .remove("ftd")
            .filter(|f| f.as_str().is_some_and(|s| !s.trim().is_empty()))
        {
            o.insert("target".into(), ftd);
        }
    }
    investigated(host, project_id, &asked, false)
}

/// A diagnosis inside an investigation: its devices (all of them when none
/// are named), each held to an equal share of the budget left.
fn diagnosis_inside(
    ticket: &investigations::Ticket<'_>,
    arguments: &Value,
) -> Result<Value, String> {
    let scope = arguments
        .get("scope")
        .and_then(Value::as_str)
        .unwrap_or("devices");
    if !matches!(scope, "devices" | "device") {
        return Err(format!("Inside an investigation a diagnosis covers its devices: use scope devices (with targets among {}, or none for all of them).", ticket.devices.join(", ")));
    }
    let mut args = without_investigation(arguments);
    let targets: Vec<String> = args
        .get("targets")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .filter(|t: &Vec<String>| !t.is_empty())
        // By id where the investigation keeps them: a name two devices
        // share would not say which of them it covers.
        .unwrap_or_else(|| {
            if ticket.ids.is_empty() {
                ticket.devices.clone()
            } else {
                ticket.ids.clone()
            }
        });
    let share = ticket.left as usize / targets.len().max(1);
    if share < crate::diagnose::MIN_BUDGET {
        return Err(format!(
            "The investigation has {} left, under {} per device for {}. Its budget cannot grow: name fewer devices, or propose a new investigation.",
            counted(ticket.left as usize, "command", "commands"),
            crate::diagnose::MIN_BUDGET,
            counted(targets.len(), "device", "devices")
        ));
    }
    let asked = args
        .get("budget")
        .and_then(Value::as_u64)
        .map(|b| b as usize)
        .unwrap_or(usize::MAX);
    args["scope"] = json!("devices");
    args["targets"] = json!(targets);
    args["budget"] = json!(asked.min(share));
    // The report names the investigation it was admitted under, and only
    // here: a call admitted under none carries none.
    args["investigation_id"] = json!(ticket.id);
    Ok(args)
}

/// One call, start to finish, against what is open when it arrives.
#[cfg(test)]
pub async fn execute(host: &Host<'_>, tool: &str, arguments: Value) -> Outcome {
    execute_traced(host, tool, arguments, &|_| {}).await.0
}

/// [`execute`], telling `recorded` the id of the investigation the call
/// proposes as soon as it is recorded, before the engineer decides, and
/// returning it as well (whatever the engineer then decided).
///
/// What is open is read once, as a [`Scope`]: the project, its workspace,
/// local only for them and whether that workspace lets assistants use
/// Corelens. A call over the bridge is refused before any tool runs, in
/// this order: while local only is on; then while the open project's
/// workspace does not let assistants in, or no project is open, when
/// `corelens_status` alone is answered, saying why. The in-app chat is
/// held by local only through its provider, not by the bridge's switch.
/// The call then runs against that project, and its answer is handed back
/// only if the scope still holds when it is done ([`Scope::holds_for`]).
pub async fn execute_traced(
    host: &Host<'_>,
    tool: &str,
    arguments: Value,
    recorded: &(dyn Fn(&str) + Sync),
) -> (Outcome, Option<String>) {
    let scope = Scope::now(host.state);
    if let Source::Chat { provider, .. } = &host.source {
        if crate::ai::chat::is_change_tool(tool) && !crate::ai::may_change(host.state, provider) {
            return (refuse_diagnose_only(host, tool), None);
        }
    }
    if matches!(host.source, Source::Mcp { .. }) {
        if let Some(refused) = refused_in(host.state, tool, &scope) {
            return (refused, None);
        }
        if !scope.mcp_allowed {
            return (not_allowed(host.state, &scope, tool), None);
        }
    }
    execute_in(host, &scope, tool, arguments, recorded).await
}

/// Refuses a change tool to the in-app AI whose provider is set to
/// diagnose only, whether or not it was offered, and records the refusal
/// in the activity list and the ledger. The setting is read when the call
/// arrives, so a switch turned while a turn runs holds from its next call.
pub(crate) fn refuse_diagnose_only(host: &Host<'_>, tool: &str) -> Outcome {
    let state = host.state;
    let open = Scope::now(state);
    let text = crate::ai::DIAGNOSE_ONLY;
    if let Ok(conn) = state.db.lock() {
        let _ = audit::record(
            &conn,
            &audit::Entry {
                at_ms: now_ms(),
                tool: tool.into(),
                outcome: "refused".into(),
                result: text.into(),
                bytes: text.len() as i64,
                project_id: open.project.clone(),
                ..Default::default()
            },
        );
    }
    ledger::note_logged(
        state,
        &redact::Secrets::default(),
        open.project.as_deref(),
        "refused",
        &host.source.describe(),
        json!({ "tool": tool, "why": "this AI is set to diagnose only", "workspace": open.workspace }),
    );
    Outcome::error(text)
}

/// The most bytes of arguments one call may have.
const MOST_ARGUMENTS: usize = 512 * 1024;

/// [`execute_traced`] against `scope`, taken when the call arrived, rather
/// than whatever is open by the time it is read.
/// Why a call is refused for the length of a name or a question in it:
/// neither is ever long, and a long one is a list of guesses.
fn too_long(arguments: &Value) -> Option<String> {
    if arguments.to_string().len() > MOST_ARGUMENTS {
        return Some(format!(
            "The arguments are longer than the {} KB a call may have: split them over several calls.",
            MOST_ARGUMENTS / 1024
        ));
    }
    [("target", 300), ("query", 300), ("command", 4000)]
        .into_iter()
        .find(|(k, most)| {
            arguments
                .get(*k)
                .and_then(Value::as_str)
                .is_some_and(|s| s.chars().count() > *most)
        })
        .map(|(k, most)| format!("`{k}` is longer than the {most} characters it may have."))
}

/// A result through the gate, but for what the caller itself wrote.
///
/// A refusal quotes the name or the command it is about. Passed through
/// the gate, a word of it equal to a saved password would come back as the
/// mark, and a value after a keyword with the tag of the secret it equals:
/// either answers a guess. So what the caller gave, where the result
/// quotes it back, is set aside and put back as it was given. An error is
/// Corelens's own text throughout; of a result only the first line may be,
/// and a name in quotes there with its value after it is not.
fn gate_but_asked(
    text: &str,
    arguments: &Value,
    secrets: &redact::Secrets,
    whole: bool,
) -> Result<String, redact::Withheld> {
    const OPEN: char = '\u{E000}';
    const CLOSE: char = '\u{E001}';
    fn strings<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
        match v {
            Value::String(s) => {
                out.push(s);
                out.push(s.trim());
            }
            Value::Array(a) => a.iter().for_each(|v| strings(v, out)),
            Value::Object(m) => m.values().for_each(|v| strings(v, out)),
            _ => {}
        }
    }
    let mut asked = Vec::new();
    strings(arguments, &mut asked);
    asked.retain(|s| !s.is_empty());
    asked.sort_by_key(|s| std::cmp::Reverse(s.len()));
    asked.dedup();
    if text.contains([OPEN, CLOSE]) {
        asked.clear();
    }
    let mut out = text.to_string();
    for (i, a) in asked.iter().enumerate() {
        for q in ['`', '"'] {
            let (quoted, held) = (format!("{q}{a}{q}"), format!("{q}{OPEN}{i}{CLOSE}{q}"));
            out = if whole {
                out.replace(&quoted, &held)
            } else {
                let first = out.find('\n').unwrap_or(out.len());
                match out[..first].find(&quoted) {
                    Some(at)
                        if !out[at + quoted.len()..]
                            .trim_start()
                            .starts_with([':', '=', ',']) =>
                    {
                        out.replacen(&quoted, &held, 1)
                    }
                    _ => out,
                }
            };
        }
    }
    let mut clean = redact::gate(&out, secrets)?;
    for (i, a) in asked.iter().enumerate() {
        clean = clean.replace(&format!("{OPEN}{i}{CLOSE}"), a);
    }
    Ok(clean)
}

pub(crate) async fn execute_in(
    host: &Host<'_>,
    scope: &Scope,
    tool: &str,
    arguments: Value,
    recorded: &(dyn Fn(&str) + Sync),
) -> (Outcome, Option<String>) {
    let started = now_ms();
    let mut proposed = None;
    let state = host.state;
    let project_id = scope.project.clone();
    let device_arg = arguments
        .get("target")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    (host.emit)(&Activity {
        tool: tool.into(),
        device: device_arg.clone(),
        running: true,
        outcome: String::new(),
    });
    // A tool that reaches a device or proposes something is refused while
    // the application is read-only; the ones that only read are not.
    let read_only = if crate::licence::DEVICE_TOOLS.contains(&tool) {
        crate::licence::permit(state, crate::licence::Action::AiTool).err()
    } else {
        None
    };
    // The investigation the call was part of, for its audit row: the one
    // it proposes, the one it closes, or the one it was admitted under.
    let mut investigation = None;
    let too_long = too_long(&arguments);
    let locked = unmaskable(state, tool);
    let raw = match &project_id {
        _ if too_long.is_some() => Raw { result: Err(too_long.clone().unwrap_or_default()), device: String::new(), address: String::new(), command: String::new() },
        _ if read_only.is_some() => Raw { result: Err(read_only.clone().unwrap_or_default()), device: device_arg.clone(), address: String::new(), command: String::new() },
        None => Raw { result: Err("No project is open in Corelens. The engineer opens the customer's project in the Corelens window; then ask again.".into()), device: device_arg, address: String::new(), command: String::new() },
        // Said before an investigation is asked for: nothing is read either way.
        Some(_) if locked.is_some() => Raw { result: Err(locked.clone().unwrap_or_default()), device: device_arg, address: String::new(), command: String::new() },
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
                    // What this diagnosis itself sent, and nothing for one
                    // that ended before any device was asked.
                    let (raw, sent) = crate::diagnose::tool_counted(host, p, &args).await;
                    if sent > 0 {
                        investigations::spend(host, &ticket.id, sent);
                    }
                    raw
                }
                Err(e) => Raw { result: Err(e), device: String::new(), address: String::new(), command: String::new() },
            },
            Err(e) => Raw { result: Err(e), device: String::new(), address: String::new(), command: String::new() },
        },
        // The chat reads a device at once. An investigation it names is
        // where the command is counted, when it is open; it holds nothing
        // back.
        Some(p) if tool == "run_show_command" && from_chat(&host.source) => {
            let (ticket, note) = recorded_under(host, p, &arguments, false);
            investigation = ticket.as_ref().map(|t| t.id.clone());
            let raw = run_show(host, p, &without_investigation(&arguments)).await;
            // Counted when a command was sent: an answer that dialled
            // nothing has no address.
            if let (Some(t), true) = (&ticket, raw.result.is_ok() && !raw.address.is_empty()) {
                investigations::spend(host, &t.id, 1);
            }
            told_not_counted(raw, note)
        }
        Some(p) if tool == "run_diagnostic" && from_chat(&host.source) => {
            let (ticket, note) = recorded_under(host, p, &arguments, true);
            investigation = ticket.as_ref().map(|t| t.id.clone());
            let mut args = without_investigation(&arguments);
            if let Some(t) = &ticket {
                args["investigation_id"] = json!(t.id);
            }
            let (raw, sent) = crate::diagnose::tool_counted(host, p, &args).await;
            if let (Some(t), true) = (&ticket, sent > 0) {
                investigations::spend(host, &t.id, sent);
            }
            told_not_counted(raw, note)
        }
        Some(p) if tool == "run_show_command" => run_show(host, p, &arguments).await,
        Some(p) if tool == "run_windows_read" => Box::pin(crate::windows::read(host, p, &arguments)).await,
        Some(p) if tool == "propose_config_change" => changes::propose(host, p, &arguments).await,
        Some(p) if tool == "propose_save_config" => changes::propose_save(host, p, &arguments).await,
        Some(p) if tool == "propose_device_command" => changes::propose_command(host, p, &arguments).await,
        // What it keeps is sent with the chat's every question: the chat
        // and a plan write it, never an assistant over the bridge.
        Some(_) if tool == crate::ai::job::TOOL && needs_investigation(&host.source) => Raw { result: Err("update_job_state keeps the state of a job in the window's own chat. Keep your own job's state yourself.".into()), device: String::new(), address: String::new(), command: String::new() },
        Some(p) if tool == crate::ai::job::TOOL => Raw { result: crate::ai::job::update(state, p, &arguments), device: String::new(), address: String::new(), command: String::new() },
        Some(p) if crate::plan::TOOLS.contains(&tool) => Box::pin(crate::plan::tool(host, p, tool, &arguments)).await,
        Some(p) if tool == "propose_api_change" => changes::api::tool(host, p, &arguments).await,
        Some(p) if tool == "get_change_status" => changes::status(host, p, &arguments).await,
        Some(p) if tool == "run_diagnostic" => crate::diagnose::tool(host, p, &without_investigation(&arguments)).await,
        Some(p) if tool == "get_diagnosis" => crate::diagnose::get_tool(host, p, &arguments),
        Some(p) if tool == "get_evidence" => Raw { result: crate::ai::grounding::evidence_tool(state, p, &arguments), device: String::new(), address: String::new(), command: String::new() },
        Some(p) if tool == "write_report" => Raw { result: crate::asbuilt::report_tool(host, p, &arguments), device: String::new(), address: String::new(), command: String::new() },
        Some(p) if tool == "trace_path" => Raw { result: crate::collection::path_tool(state, p, &arguments), device: String::new(), address: String::new(), command: String::new() },
        Some(p) if tool == "intents" => Raw { result: crate::intent::intents_tool(host, p, &arguments), device: String::new(), address: String::new(), command: String::new() },
        Some(p) if tool == "history" => Raw { result: crate::timetravel::history_tool(state, host.app.as_ref(), p, &arguments), device: String::new(), address: String::new(), command: String::new() },
        Some(p) if tool == "ask_network" => Raw { result: crate::query::ask_tool(state, host.app.as_ref(), p, &arguments), device: String::new(), address: String::new(), command: String::new() },
        Some(p) if tool == "what_if" => Raw { result: crate::whatif::what_if_tool(state, p, &arguments), device: String::new(), address: String::new(), command: String::new() },
        Some(p) if crate::library::TOOLS.contains(&tool) => crate::library::tool(host, p, tool, &arguments),
        Some(p) if tool == "list_connected_devices" => Raw { result: crate::connected::list_tool(&state.db, p, &arguments).await, device: String::new(), address: String::new(), command: String::new() },
        Some(p) if tool == "export_connected_devices" => Raw { result: crate::connected::export_tool(&state.db, p, &arguments).await, device: String::new(), address: String::new(), command: String::new() },
        // A firewall manager is read over the bridge as a device is: inside
        // an investigation the engineer approved, and counted in it.
        Some(p) if tool.starts_with("fmc_") && needs_investigation(&host.source) => match investigated_ftd(host, p, &arguments) {
            Ok(ticket) => {
                investigation = Some(ticket.id.clone());
                let raw = crate::managers::tool(host, p, tool, &without_investigation(&arguments)).await;
                if raw.result.is_ok() {
                    investigations::spend(host, &ticket.id, 1);
                }
                raw
            }
            Err(e) => Raw { result: Err(e), device: device_arg.clone(), address: String::new(), command: String::new() },
        },
        Some(p) if crate::managers::TOOLS.contains(&tool) => crate::managers::tool(host, p, tool, &without_investigation(&arguments)).await,
        Some(p) if tool == "propose_discovery" => discovery::propose(host, p, &arguments).await,
        Some(p) if tool == "get_discovery_status" => discovery::status(host, p, &arguments).await,
        Some(p) if diagram::TOOLS.contains(&tool) => diagram::tool(host, p, tool, &arguments).await,
        Some(p) if meraki_tools::TOOLS.contains(&tool) => meraki_tools::tool(host, p, tool, &arguments).await,
        Some(p) => run_read(state, p, tool, &arguments),
    };
    // Another project opened, the project moved, local only turned on or
    // off, or (over the bridge) its workspace's switch turned, while the
    // call ran: what it found is not handed on. It came from a project, or
    // under a setting, that no longer holds, and goes nowhere but the
    // record that it was refused.
    let mut dropped = false;
    let raw = match Scope::now(state) {
        now if now.holds_for(scope, &host.source) => raw,
        now => {
            let (text, why) = dropped_because(&host.source, scope, &now);
            let body = json!({ "tool": tool, "why": why, "workspace": scope.workspace });
            ledger::note_logged(
                state,
                &redact::Secrets::default(),
                scope.project.as_deref(),
                "refused",
                &host.source.describe(),
                body,
            );
            dropped = true;
            Raw {
                result: Err(text.into()),
                device: raw.device,
                address: raw.address,
                command: raw.command,
            }
        }
    };
    // Tagged, so the model can tell one removed value from another. An
    // assistant connected over the bridge runs wherever its client sends
    // it, so personal identifiers are held back from it when the setting
    // says so; the chat holds them back on its way to the provider.
    let secrets = result_secrets(state, &host.source);
    // Locked while the call ran: what it read can no longer be cleaned.
    let raw = match unmaskable(state, tool) {
        Some(why) if raw.result.is_ok() => Raw {
            result: Err(why),
            ..raw
        },
        _ => raw,
    };
    let (outcome, kind) = match raw.result {
        // A dropped answer is a refusal, not a failure of the tool.
        Err(text) if dropped => (Outcome::error(text), "refused"),
        Ok(text) => match if crate::library::TOOLS.contains(&tool) {
            // A document's own text throughout.
            redact::gate(&text, &secrets)
        } else {
            gate_but_asked(&text, &arguments, &secrets, false)
        } {
            // The chat reads a long result in parts, so it is handed the
            // result whole (up to a far higher limit); a client over the
            // bridge is handed what its own limit takes.
            Ok(clean) => (
                Outcome::ok(match &host.source {
                    Source::Chat { .. } => corelens_mcp::tools::cap_at(
                        clean,
                        corelens_mcp::tools::MAX_CHAT_RESULT_CHARS,
                    ),
                    _ => corelens_mcp::tools::cap(clean),
                }),
                "ok",
            ),
            Err(redact::Withheld) => (Outcome::error(redact::WITHHELD), "withheld"),
        },
        Err(message) => match gate_but_asked(&message, &arguments, &secrets, true) {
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
        arguments: redact::gate(
            &ledger::gated(arguments.clone(), &secrets).to_string(),
            &secrets,
        )
        .unwrap_or_else(|_| "{withheld}".into()),
        device: gated_or_withheld(&raw.device, &secrets),
        address: gated_or_withheld(&raw.address, &secrets),
        command: gated_or_withheld(&raw.command, &secrets),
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
            "tool": redact::cut(tool, 200),
            "source": host.source.kind(),
            "outcome": kind,
            "device": redact::cut(&entry.device, 1_000),
            "address": redact::cut(&entry.address, 1_000),
            "command": redact::cut(&entry.command, 16_000),
            "arguments": ledger::digest(&entry.arguments),
            "result": ledger::digest(&entry.result),
            "durationMs": entry.duration_ms,
        }),
    );
    crate::applog::verbose_with("mcp", || {
        format!(
            "{tool} via {}: {kind}, {} bytes, {} ms",
            host.source.kind(),
            entry.bytes,
            entry.duration_ms
        )
    });
    (host.emit)(&Activity {
        tool: tool.into(),
        device: raw.device,
        running: false,
        outcome: kind.into(),
    });
    (outcome, proposed)
}

struct AppBackend {
    app: AppHandle,
}

/// What answers the bridge's calls in the running application.
pub(crate) fn app_backend(app: &AppHandle) -> Arc<dyn Backend> {
    Arc::new(AppBackend { app: app.clone() })
}

impl Backend for AppBackend {
    fn call<'a>(
        &'a self,
        tool: &'a str,
        arguments: Value,
        client: Option<&'a str>,
    ) -> BoxFuture<'a, Outcome> {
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
                source: Source::Mcp {
                    client: client.map(str::to_string),
                },
                app: Some(self.app.clone()),
            };
            bridge_call(&host, tool, arguments).await
        })
    }
}

/// One call from an assistant over the bridge: [`execute_traced`], which
/// refuses it while local only is on and while the open project's
/// workspace does not let assistants use Corelens, and drops its answer
/// where what is open changed while it ran. The app's own switch decides
/// only whether anything listens.
pub(crate) async fn bridge_call(host: &Host<'_>, tool: &str, arguments: Value) -> Outcome {
    execute_traced(host, tool, arguments, &|_| {}).await.0
}

/// The answer to a bridge call made while the open project's workspace
/// does not let assistants in, or with no project open, written down.
fn not_allowed(state: &AppState, open: &Scope, tool: &str) -> Outcome {
    let nothing_open = open.project.is_none();
    if tool == STATUS_TOOL {
        let text = if nothing_open {
            corelens_mcp::bridge::STATUS_NOTHING_OPEN
        } else {
            corelens_mcp::bridge::STATUS_NOT_ALLOWED
        };
        if let Ok(conn) = state.db.lock() {
            let _ = audit::record(
                &conn,
                &audit::Entry {
                    at_ms: now_ms(),
                    tool: tool.into(),
                    outcome: "ok".into(),
                    result: text.into(),
                    bytes: text.len() as i64,
                    project_id: open.project.clone(),
                    ..Default::default()
                },
            );
        }
        return Outcome::ok(text);
    }
    let (text, why) = if nothing_open {
        (corelens_mcp::bridge::NOTHING_OPEN, "no project is open")
    } else {
        (
            corelens_mcp::bridge::NOT_ALLOWED,
            "the workspace does not let assistants use Corelens",
        )
    };
    if let Ok(conn) = state.db.lock() {
        let _ = audit::record(
            &conn,
            &audit::Entry {
                at_ms: now_ms(),
                tool: tool.into(),
                outcome: "refused".into(),
                result: text.into(),
                bytes: text.len() as i64,
                project_id: open.project.clone(),
                ..Default::default()
            },
        );
    }
    let body = json!({ "tool": tool, "why": why, "workspace": open.workspace });
    ledger::note_logged(
        state,
        &redact::Secrets::default(),
        open.project.as_deref(),
        "refused",
        "an MCP client",
        body,
    );
    Outcome::error(text)
}

/// The one tool answered whatever is open, so an assistant can learn why
/// the rest are refused.
const STATUS_TOOL: &str = "corelens_status";

/// Takes the refusals `--mcp` proxies gave on their own while local only
/// was on, which never reached this window, into the application's chain:
/// one `refused` record each, with the time the proxy gave it, and a record
/// of how many lines of a file could not be read. A file is deleted once
/// everything in it is recorded. How many files were taken.
pub(crate) fn take_proxy_refusals(state: &AppState, data_dir: &std::path::Path) -> usize {
    let dir = corelens_mcp::bridge::endpoint(data_dir).refusals_dir;
    let secrets = vault_secrets(state);
    let name = |v: &Value| {
        v.as_str().map(|s| {
            s.chars()
                .filter(|c| !c.is_control())
                .take(corelens_mcp::refusals::MAX_NAME)
                .collect::<String>()
        })
    };
    let taken = corelens_mcp::refusals::take(&dir, |file| {
        for r in &file.refusals {
            let why = if r["why"].as_str() == Some(corelens_mcp::refusals::LOCAL_ONLY) {
                corelens_mcp::refusals::LOCAL_ONLY
            } else {
                "not given"
            };
            let mut body = json!({
                "tool": name(&r["tool"]).unwrap_or_default(),
                "why": why,
                "client": name(&r["client"]),
                "refusedAtMs": r["atMs"].as_u64(),
                "by": "the --mcp proxy",
            });
            if let Some(n) = r["droppedBefore"].as_u64() {
                body["droppedBefore"] = json!(n);
            }
            if let Err(e) = ledger::note(state, &secrets, None, "refused", "an MCP client", body) {
                crate::applog::warn("ledger", &e);
                return false;
            }
        }
        if file.skipped > 0 {
            let body =
                json!({ "file": file.file, "unreadLines": file.skipped, "by": "the --mcp proxy" });
            if let Err(e) = ledger::note(
                state,
                &secrets,
                None,
                "refused.unread",
                ledger::CORELENS,
                body,
            ) {
                crate::applog::warn("ledger", &e);
                return false;
            }
        }
        true
    });
    match taken {
        Ok(n) => n,
        Err(e) => {
            crate::applog::warn(
                "mcp",
                &format!("the proxies' refusals could not be read: {e}"),
            );
            0
        }
    }
}

async fn start(app: &AppHandle) -> Result<(), String> {
    crate::policy::permit_bridge()?;
    take_proxy_refusals(&app.state::<AppState>(), &db::data_dir());
    let mcp = app.state::<McpState>();
    let mut slot = mcp.listening.lock().await;
    if slot.is_some() {
        return Ok(());
    }
    let endpoint = corelens_mcp::bridge::endpoint(&db::data_dir());
    let backend: Arc<dyn Backend> = Arc::new(AppBackend { app: app.clone() });
    let result = corelens_mcp::bridge::listen(endpoint, backend)
        .await
        .map_err(|e| format!("The AI bridge could not start: {e}"));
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

/// What a call is made under: the project open, its workspace, local only
/// as it is for them, and whether that workspace lets assistants use
/// Corelens over the bridge. Taken once at the start of a call and compared
/// at its end.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Scope {
    pub project: Option<String>,
    pub workspace: Option<String>,
    pub local_only: crate::ai::LocalOnly,
    /// The open project's workspace lets assistants use Corelens; never
    /// with no project open, nor where nothing is stored for the switch.
    pub mcp_allowed: bool,
}

impl Scope {
    /// As it is now. The workspace is the open project's as the database
    /// holds it, read by the project, so the two always belong to each
    /// other, a move made a moment ago included.
    pub fn now(state: &AppState) -> Scope {
        let project = state
            .open_project
            .lock()
            .ok()
            .and_then(|p| p.clone())
            .filter(|p| !p.trim().is_empty());
        let Ok(conn) = state.db.lock() else {
            // An unreadable database counts as local only and keeps
            // assistants out: nothing goes out for want of reading a switch.
            return Scope {
                project,
                workspace: None,
                local_only: crate::ai::LocalOnly {
                    app: true,
                    workspace: true,
                },
                mcp_allowed: false,
            };
        };
        let workspace = project
            .as_deref()
            .and_then(|p| crate::workspaces::workspace_of(&conn, p).ok().flatten());
        let local_only = crate::ai::local_only_in(&conn, workspace.as_deref());
        let mcp_allowed = workspace.as_deref().is_some_and(|w| {
            crate::workspace_settings::is_on(&conn, w, crate::workspace_settings::MCP_ALLOWED)
                .unwrap_or(false)
        });
        Scope {
            project,
            workspace,
            local_only,
            mcp_allowed,
        }
    }

    /// Whether a call begun under `then` may hand back what it found now:
    /// the same project in the same workspace, and local only neither
    /// turned on nor off; over the bridge, the workspace still letting
    /// assistants in as well. The chat is not held by that switch.
    pub fn holds_for(&self, then: &Scope, source: &Source) -> bool {
        let same = self.project == then.project
            && self.workspace == then.workspace
            && self.local_only.on() == then.local_only.on();
        match source {
            Source::Mcp { .. } => same && self.mcp_allowed == then.mcp_allowed,
            _ => same,
        }
    }
}

/// Why a call's result was dropped at its end: what the caller is told,
/// and the reason the ledger keeps.
fn dropped_because(source: &Source, then: &Scope, now: &Scope) -> (&'static str, &'static str) {
    let bridge = matches!(source, Source::Mcp { .. });
    let moved = now.project != then.project || now.workspace != then.workspace;
    if moved && bridge {
        (
            corelens_mcp::bridge::OPEN_CHANGED,
            "what is open changed during the call",
        )
    } else if now.project != then.project {
        ("Refused: the project open in Corelens changed while this call ran, so its result was dropped. Ask again in the project open now.", "what is open changed during the call")
    } else if now.workspace != then.workspace {
        ("Refused: the open project moved to another workspace while this call ran, so its result was dropped. Ask again.", "what is open changed during the call")
    } else if now.local_only.on() && bridge {
        (corelens_mcp::bridge::LOCAL_ONLY, "local only is on")
    } else if now.local_only.on() {
        ("Refused: local only was turned on while this call ran, so its result was dropped. Turn local only off in Settings → AI and ask again.", "local only was turned on during the call")
    } else if then.local_only.on() {
        ("Refused: local only was turned off while this call ran, so its result was dropped. Ask again.", "local only was turned off during the call")
    } else if bridge {
        (
            corelens_mcp::bridge::OPEN_CHANGED,
            "what is open changed during the call",
        )
    } else {
        ("Refused: what is open in Corelens changed while this call ran, so its result was dropped. Ask again.", "what is open changed during the call")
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
        let _ = audit::record(
            &conn,
            &audit::Entry {
                at_ms: now_ms(),
                tool: tool.into(),
                outcome: "refused".into(),
                result: corelens_mcp::bridge::LOCAL_ONLY.into(),
                project_id: scope.project.clone(),
                ..Default::default()
            },
        );
    }
    let body = json!({ "tool": tool, "why": "local only is on" });
    ledger::note_logged(
        state,
        &redact::Secrets::default(),
        scope.project.as_deref(),
        "refused",
        "an MCP client",
        body,
    );
    Some(Outcome::error(corelens_mcp::bridge::LOCAL_ONLY))
}

/// Held while local only is changed and followed — a switch turned, a
/// project opened, a project moved — so two changes never interleave and
/// each is measured against the one before it.
static LOCAL_ONLY_SWITCHING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Taken first, before any other lock, by everything that may change
/// local only for the open project.
pub(crate) fn local_only_switching() -> std::sync::MutexGuard<'static, ()> {
    LOCAL_ONLY_SWITCHING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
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
    let _ = if on {
        std::fs::write(&file, b"local only\n")
    } else {
        std::fs::remove_file(&file).or(Ok(()))
    };
    on
}

fn workspace_name(conn: &rusqlite::Connection, id: &str) -> String {
    conn.query_row("SELECT name FROM workspaces WHERE id = ?1", [id], |r| {
        r.get::<_, String>(0)
    })
    .unwrap_or_else(|_| "that has been removed".into())
}

/// The row a change of local only is written down as, if it is one.
///
/// This computer's switch is a row of its own each time it is turned, as
/// is the open workspace's. Opening a project, or moving the open one, is
/// a row only where it turns local only on or off, and then one: it names
/// the workspace, and is kept with that project, so a workspace's name is
/// never listed in another's activity.
fn local_only_row(
    conn: &rusqlite::Connection,
    cause: Cause,
    before: &Scope,
    after: &Scope,
) -> Option<audit::Entry> {
    let on = after.local_only.on();
    let effect = if on {
        "the chat uses Ollama or a local AI server on this computer only, and the AI bridge is off and refuses every call."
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
                (false, true) => "Local only turned off for every workspace; the open project's workspace keeps it on, so the chat still uses Ollama or a local AI server on this computer only and the AI bridge stays off.".to_string(),
            };
            (None, turned, result)
        }
        Cause::Workspace
            if before.local_only.workspace != after.local_only.workspace
                && after.project.is_some() =>
        {
            let name = named(&after.workspace).unwrap_or_default();
            let turned = if after.local_only.workspace {
                "on"
            } else {
                "off"
            };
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
                (Some(_), Cause::Moved) => format!(
                    "The open project moved to workspace {}, so local only is {turned}: {effect}",
                    named(&after.workspace).unwrap_or_default()
                ),
                (Some(_), _) => format!(
                    "A project of workspace {} opened, so local only is {turned}: {effect}",
                    named(&after.workspace).unwrap_or_default()
                ),
                (None, _) => format!(
                    "A project of workspace {} closed, so local only is {turned}: {effect}",
                    named(&before.workspace).unwrap_or_default()
                ),
            };
            (
                after.project.clone().or_else(|| before.project.clone()),
                turned,
                result,
            )
        }
        _ => return None,
    };
    Some(audit::Entry {
        at_ms: now_ms(),
        project_id,
        tool: audit::LOCAL_ONLY_TOOL.into(),
        arguments: arguments.into(),
        outcome: "ok".into(),
        result,
        ..Default::default()
    })
}

/// What follows at once from a change that may have turned local only on
/// or off: the proxy's marker rewritten, and the change written to the
/// audit log and the ledger. Says whether local only itself went on or off,
/// which is when the listener has to follow.
pub(crate) fn local_only_noted(
    state: &AppState,
    data_dir: &std::path::Path,
    cause: Cause,
    before: &Scope,
    after: &Scope,
) -> bool {
    mark_local_only(state, data_dir);
    let row = state.db.lock().ok().and_then(|c| {
        let row = local_only_row(&c, cause, before, after)?;
        let _ = audit::record(&c, &row);
        Some(row)
    });
    if let Some(row) = row {
        let body = json!({ "on": after.local_only.on(), "app": after.local_only.app, "workspace": after.workspace, "workspaceOn": after.local_only.workspace, "cause": format!("{cause:?}").to_lowercase(), "osAccount": ledger::os_account() });
        ledger::note_logged(
            state,
            &redact::Secrets::default(),
            row.project_id.as_deref(),
            "local_only",
            "the engineer",
            body,
        );
    }
    before.local_only.on() != after.local_only.on()
}

/// A change that may have turned local only on or off, followed: the
/// marker, the audit row, and the listener stopped or started again.
pub fn local_only_followed(app: &AppHandle, cause: Cause, before: &Scope, after: &Scope) {
    // Forwarding of any project local only now holds for is turned off at
    // once, the open one or not, so nothing written from now on waits to be
    // sent once local only is turned off again.
    forward::follow_local_only(&app.state::<AppState>());
    if local_only_noted(
        &app.state::<AppState>(),
        &db::data_dir(),
        cause,
        before,
        after,
    ) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let backend: Arc<dyn Backend> = Arc::new(AppBackend { app: app.clone() });
            follow_settings(
                &app.state::<McpState>(),
                &app.state::<AppState>(),
                corelens_mcp::bridge::endpoint(&db::data_dir()),
                backend,
            )
            .await;
        });
    }
}

/// Brings the listener into line with the settings as they are when it
/// runs, not as they were when it was asked to: off while local only is
/// on, whatever else is; listening where its own switch is on and local
/// only is off. Done under the listener's lock, so however several of
/// these are interleaved, the last leaves what holds now.
pub(crate) async fn follow_settings(
    mcp: &McpState,
    state: &AppState,
    endpoint: corelens_mcp::bridge::Endpoint,
    backend: Arc<dyn Backend>,
) {
    let mut slot = mcp.listening.lock().await;
    if local_only(state) || crate::policy::permit_bridge().is_err() {
        if let Some(l) = slot.take() {
            l.stop().await;
        }
        return;
    }
    if slot.is_none() && enabled(state) {
        let result = corelens_mcp::bridge::listen(endpoint, backend)
            .await
            .map_err(|e| format!("The AI bridge could not start: {e}"));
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
    state
        .db
        .lock()
        .ok()
        .and_then(|c| db::all_settings(&c).ok())
        .and_then(|s| s.get(SETTING).cloned())
        .as_deref()
        == Some("1")
}

/// Starts the bridge at launch when it was left on. No project is open
/// yet, so local only is this computer's switch.
pub fn on_startup(app: &AppHandle) {
    take_proxy_refusals(&app.state::<AppState>(), &db::data_dir());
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
    /// After an upgrade that kept every workspace letting assistants in,
    /// the workspaces that still do, until the notice is dismissed; empty
    /// otherwise.
    pub allowed_notice: Vec<crate::workspaces::Workspace>,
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
    let quoted = if exe.contains(' ') {
        format!("\"{exe}\"")
    } else {
        exe.to_string()
    };
    let pretty = |v: Value| serde_json::to_string_pretty(&v).unwrap_or_default();
    // The common `mcpServers` shape (Claude Desktop, Cursor, Windsurf, Gemini CLI).
    let mcp_servers =
        pretty(json!({ "mcpServers": { "corelens": { "command": exe, "args": ["--mcp"] } } }));
    // VS Code, Visual Studio and JetBrains read `servers` with a type.
    let servers = pretty(
        json!({ "servers": { "corelens": { "type": "stdio", "command": exe, "args": ["--mcp"] } } }),
    );
    // VS Code's chat on the Copilot CLI agent reads Copilot's own file
    // (`~/.copilot/mcp-config.json`), not the editor's: `mcpServers`, each
    // entry with a type and the tools it may offer.
    let copilot_file = pretty(
        json!({ "mcpServers": { "corelens": { "type": "stdio", "command": exe, "args": ["--mcp"], "tools": ["*"] } } }),
    );
    // A JSON string is a valid TOML basic string: the same escapes.
    let toml_exe = serde_json::to_string(exe).unwrap_or_default();
    let setups = [
        (
            "claudeCode",
            format!("claude mcp add --transport stdio --scope user corelens -- {quoted} --mcp"),
        ),
        ("claudeDesktop", mcp_servers.clone()),
        ("vscode", servers.clone()),
        ("vscodeCli", copilot_file),
        (
            "copilotCli",
            format!("copilot mcp add corelens -- {quoted} --mcp"),
        ),
        ("visualStudio", servers),
        (
            "codex",
            format!("[mcp_servers.corelens]\ncommand = {toml_exe}\nargs = [\"--mcp\"]"),
        ),
        ("cursor", mcp_servers.clone()),
        ("windsurf", mcp_servers.clone()),
        ("gemini", mcp_servers),
        ("other", format!("{quoted} --mcp")),
    ];
    setups
        .into_iter()
        .map(|(client, text)| ClientSetup { client, text })
        .collect()
}

async fn status_of(app: &AppHandle) -> McpStatus {
    let state = app.state::<AppState>();
    let mcp = app.state::<McpState>();
    let listening = mcp.listening.lock().await.is_some();
    let executable = std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let setups = setup_text(&executable);
    let local = local_only(&state);
    let allowed_notice = allowed_notice(&state);
    McpStatus {
        enabled: enabled(&state) && !local,
        local_only: local,
        listening: listening && !local,
        error: mcp.error.lock().ok().and_then(|e| e.clone()),
        executable,
        setups,
        allowed_notice,
    }
}

/// The workspaces the notice after an upgrade names: those that let
/// assistants in, while the notice has not been dismissed.
fn allowed_notice(state: &AppState) -> Vec<crate::workspaces::Workspace> {
    let Ok(conn) = state.db.lock() else {
        return Vec::new();
    };
    let pending = db::all_settings(&conn)
        .ok()
        .and_then(|s| s.get(crate::workspace_settings::ALLOWED_NOTICE).cloned())
        .as_deref()
        == Some("1");
    if !pending {
        return Vec::new();
    }
    crate::workspace_settings::allowing(&conn).unwrap_or_default()
}

/// The notice after an upgrade, read: it is not shown again. Whether each
/// workspace lets assistants in is left as it is.
fn dismiss_allowed_notice(state: &AppState) -> CmdResult<()> {
    let conn = state.db.lock().map_err(db_err)?;
    db::set_setting(&conn, crate::workspace_settings::ALLOWED_NOTICE, None).map_err(db_err)
}

#[tauri::command]
pub async fn mcp_allowed_notice_dismiss(app: AppHandle) -> CmdResult<McpStatus> {
    dismiss_allowed_notice(&app.state::<AppState>())?;
    Ok(status_of(&app).await)
}

#[tauri::command]
pub async fn mcp_status(app: AppHandle) -> CmdResult<McpStatus> {
    Ok(status_of(&app).await)
}

/// Turns the bridge on or off, and remembers which.
#[tauri::command]
pub async fn mcp_set_enabled(app: AppHandle, enabled: bool) -> CmdResult<McpStatus> {
    if enabled {
        crate::policy::permit_bridge()?;
        let local_only = Scope::now(&app.state::<AppState>()).local_only;
        if local_only.app {
            return Err("Local only is on, so the AI bridge stays off. Turn Local only off in Settings → AI to use it.".into());
        }
        if local_only.workspace {
            return Err("Local only is on for the workspace of the project open, so the AI bridge stays off. Turn it off for the workspace in the project's Settings → AI → This workspace, or open a project of another workspace.".into());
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

fn investigations_view(
    state: &AppState,
    hub: &changes::ChangeHub,
) -> CmdResult<InvestigationsView> {
    let Some(project) = open_project(state) else {
        return Ok(InvestigationsView {
            items: Vec::new(),
            live: None,
            waiting: Vec::new(),
            summaries: Default::default(),
            chat_total: None,
        });
    };
    let live =
        investigations::live_now(state, &hub.investigations).filter(|l| l.project_id == project);
    let (items, summaries, total) = {
        let conn = state.db.lock().map_err(db_err)?;
        let items = investigations::list(&conn, &project, 50).map_err(db_err)?;
        let summaries = items
            .iter()
            .map(|i| investigation_cost::summary(&conn, i).map(|s| (i.id.clone(), s)))
            .collect::<rusqlite::Result<_>>()
            .map_err(db_err)?;
        (
            items,
            summaries,
            investigation_cost::project_total(&conn, &project).map_err(db_err)?,
        )
    };
    let waiting = items
        .iter()
        .filter(|i| {
            i.state == investigations::State::Proposed && hub.investigations.is_waiting(&i.id)
        })
        .map(|i| i.id.clone())
        .collect();
    Ok(InvestigationsView {
        items,
        live,
        waiting,
        summaries,
        chat_total: (total.answers > 0).then_some(total),
    })
}

#[tauri::command(async)]
pub fn investigation_list(
    state: State<'_, AppState>,
    hub: State<'_, changes::ChangeHub>,
) -> CmdResult<InvestigationsView> {
    investigations_view(&state, &hub)
}

/// The engineer's decision on a proposed investigation.
#[tauri::command(async)]
pub fn investigation_decide(
    state: State<'_, AppState>,
    hub: State<'_, changes::ChangeHub>,
    id: String,
    approve: bool,
    note: Option<String>,
) -> CmdResult<InvestigationsView> {
    if approve {
        crate::licence::permit(&state, crate::licence::Action::Investigation)?;
    }
    hub.investigations
        .decide(&id, approve, note.as_deref().unwrap_or("").trim())?;
    investigations_view(&state, &hub)
}

#[tauri::command(async)]
pub fn investigation_close(
    state: State<'_, AppState>,
    hub: State<'_, changes::ChangeHub>,
    id: String,
) -> CmdResult<InvestigationsView> {
    let project = open_project(&state).ok_or("Open a project first.")?;
    investigations::close(
        &state,
        Some(&hub.investigations),
        &project,
        &id,
        "the engineer",
    )?;
    investigations_view(&state, &hub)
}

/// Starts a live session for the open project: only from the window.
#[tauri::command(async)]
pub fn live_session_start(
    state: State<'_, AppState>,
    hub: State<'_, changes::ChangeHub>,
    devices: Vec<String>,
    minutes: Option<i64>,
) -> CmdResult<InvestigationsView> {
    crate::licence::permit(&state, crate::licence::Action::LiveSession)?;
    let project = open_project(&state).ok_or("Open a project first.")?;
    investigations::start_live(&state, &hub.investigations, &project, &devices, minutes)?;
    investigations_view(&state, &hub)
}

#[tauri::command(async)]
pub fn live_session_stop(
    state: State<'_, AppState>,
    hub: State<'_, changes::ChangeHub>,
) -> CmdResult<InvestigationsView> {
    investigations::stop_live(&state, &hub.investigations, "stopped by the engineer");
    investigations_view(&state, &hub)
}

/// The open project's audit log, newest first. Another project's is never
/// listed: what an assistant ran names that customer's devices.
/// `all_projects` is refused; clearing every project's stays possible.
#[tauri::command(async)]
pub fn mcp_activity(
    state: State<'_, AppState>,
    all_projects: bool,
    limit: Option<i64>,
) -> CmdResult<Vec<audit::Entry>> {
    if all_projects {
        return Err("Only the open project's activity is shown.".into());
    }
    let Some(project) = open_project(&state) else {
        return Ok(Vec::new());
    };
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
    let project = if all_projects {
        None
    } else {
        open_project(state)
    };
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
    let name = db::load_project(&conn, &project)
        .map_err(db_err)?
        .map(|p| p.meta.name)
        .unwrap_or_default();
    let mut entries = audit::list(&conn, Some(&project), 100_000).map_err(db_err)?;
    // The secrets are read from the same database.
    drop(conn);
    clean_entries(&state, &mut entries);
    Ok(audit::change_record(&name, &entries))
}

/// The open project's audit log for a program to read: `jsonl`, one JSON
/// object a line, or `csv`. Only the open project's rows, and the local-only
/// changes that belong to none, as the activity list shows them.
#[tauri::command(async)]
pub fn mcp_activity_export(state: State<'_, AppState>, format: String) -> CmdResult<String> {
    crate::licence::permit(&state, crate::licence::Action::Export)?;
    activity_export(&state, &format)
}

/// What [`mcp_activity_export`] returns. Each row was cleaned when it was
/// written; its text passes the gate again on the way out, with the
/// secrets the vault holds now, so a row written before a rule or a login
/// existed carries neither out. Text the gate would withhold is replaced.
fn activity_export(state: &AppState, format: &str) -> CmdResult<String> {
    if !matches!(format, "jsonl" | "csv") {
        return Err(format!(
            "The activity exports as jsonl or csv, not {format:?}."
        ));
    }
    let project = open_project(state).ok_or("Open the project whose activity you want first.")?;
    let mut entries = {
        let conn = state.db.lock().map_err(db_err)?;
        audit::list(&conn, Some(&project), 100_000).map_err(db_err)?
    };
    clean_entries(state, &mut entries);
    Ok(if format == "csv" {
        audit::export_csv(&entries)
    } else {
        audit::export_jsonl(&entries)
    })
}

/// Every text of `entries` through the gate, with the secrets known now.
fn clean_entries(state: &AppState, entries: &mut [audit::Entry]) {
    let secrets = vault_secrets(state);
    for e in entries {
        for field in [
            &mut e.arguments,
            &mut e.device,
            &mut e.address,
            &mut e.command,
            &mut e.result,
        ] {
            *field = gated_or_withheld(field, &secrets);
        }
    }
}

/// `text` through the gate, or the word that it was withheld.
fn gated_or_withheld(text: &str, secrets: &redact::Secrets) -> String {
    if text.is_empty() {
        return String::new();
    }
    redact::gate(text, secrets).unwrap_or_else(|_| "{withheld}".into())
}

/// The chains Settings checks and exports: the open project's, if one is
/// open, and the application's.
fn ledger_chains(state: &AppState) -> Vec<String> {
    open_project(state)
        .map(|p| ledger::project_chain(&p))
        .into_iter()
        .chain([ledger::APP_CHAIN.to_string()])
        .collect()
}

/// The chains of a scope the Audit page names: the application's; a
/// project's and the application's; a workspace's projects' and the
/// application's. With none named, the open project's, if one is open, and
/// the application's.
fn scope_chains(
    state: &AppState,
    scope: Option<&str>,
    id: Option<String>,
) -> CmdResult<Vec<String>> {
    let Some(kind) = scope else {
        return Ok(ledger_chains(state));
    };
    let scope = ledger_view::Scope::named(
        kind,
        id,
        open_project(state),
        crate::commands::open_workspace(state),
    )?;
    let conn = state.db.lock().map_err(db_err)?;
    Ok(match scope {
        ledger_view::Scope::App => vec![ledger::APP_CHAIN.to_string()],
        ledger_view::Scope::Project(p) => {
            if db::load_project(&conn, &p).map_err(db_err)?.is_none() {
                return Err("That project no longer exists.".into());
            }
            vec![ledger::project_chain(&p), ledger::APP_CHAIN.to_string()]
        }
        ledger_view::Scope::Workspace(w) => ledger_bundle::scope(&conn, &w)?.chains(),
    })
}

/// The chains Verify checks and signs at a scope: those of [`scope_chains`],
/// and, at the application's, each deleted project's chain that is missing
/// signatures. No other scope holds such a chain, and it is neither signed
/// nor shortened by age until a person has decided about it.
fn verified_chains(
    state: &AppState,
    scope: Option<&str>,
    id: Option<String>,
) -> CmdResult<Vec<String>> {
    let mut chains = scope_chains(state, scope, id)?;
    if scope == Some("app") {
        chains.extend(ledger_sign::missing_of_deleted_projects(state)?);
    }
    Ok(chains)
}

/// Checks the chains of a scope (see [`verified_chains`]) against the
/// fingerprint the person typed, or, with none, against the key this
/// computer signs with now.
#[tauri::command(async)]
pub fn audit_verify(
    state: State<'_, AppState>,
    key: Option<String>,
    scope: Option<String>,
    id: Option<String>,
) -> CmdResult<ledger_file::AuditCheck> {
    let chains = verified_chains(&state, scope.as_deref(), id)?;
    ledger_file::check_own(&state, &chains, key.as_deref())
}

/// Signs the chains of a scope that are whole and that no checkpoint has
/// signed yet, and checks the scope again. It writes a checkpoint and no
/// record, as opening the vault does for every chain.
#[tauri::command(async)]
pub fn audit_sign(
    state: State<'_, AppState>,
    scope: Option<String>,
    id: Option<String>,
) -> CmdResult<ledger_file::AuditCheck> {
    let chains = verified_chains(&state, scope.as_deref(), id)?;
    ledger_file::sign_unsigned(&state, &chains)
}

/// Signs the chains of a scope that are missing signatures this computer
/// made, from here on, because the person decided to: each gets a record that
/// says signatures before it were missing. Checks the scope again.
#[tauri::command(async)]
pub fn audit_sign_from_here(
    state: State<'_, AppState>,
    scope: Option<String>,
    id: Option<String>,
) -> CmdResult<ledger_file::AuditCheck> {
    let chains = verified_chains(&state, scope.as_deref(), id)?;
    ledger_file::sign_from_here(&state, &chains)
}

/// The ledger as JSON lines, for the page to save through the native
/// dialog: the open project's chain and the application's, each signed
/// first where it can be. With `project_id`, that project's chain instead
/// of the open one's: what deleting a project offers to save first, since
/// deleting it erases the content of its records. With `scope` `app`, the
/// application's chain alone.
#[tauri::command(async)]
pub fn audit_export(
    state: State<'_, AppState>,
    project_id: Option<String>,
    scope: Option<String>,
) -> CmdResult<String> {
    crate::licence::permit(&state, crate::licence::Action::Export)?;
    let chains = match (scope.as_deref(), project_id) {
        (Some("app"), _) => vec![ledger::APP_CHAIN.to_string()],
        (Some(other), _) if other != "project" => return Err(format!("The ledger exports a project or the application here, not {other:?}; a workspace has its own export.")),
        (_, id) => match id.or_else(|| open_project(&state)) {
            Some(id) => {
                export_chains_of(&state, &id)?;
                return ledger_bundle::export_project_signed(&state, &id, now_ms());
            }
            None => ledger_chains(&state),
        },
    };
    ledger_file::export_signed(&state, &chains, now_ms())
}

/// The records of the ledger at a scope (`app`, `workspace` or `project`,
/// with its id or what is open), filtered by kind, device and time, newest
/// first: what the Audit page lists. A workspace's are shown as its export
/// shows them, nothing of another workspace in them.
#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
pub fn audit_records(
    state: State<'_, AppState>,
    scope: String,
    id: Option<String>,
    kind: Option<String>,
    device: Option<String>,
    from_ms: Option<i64>,
    to_ms: Option<i64>,
    limit: Option<i64>,
) -> CmdResult<ledger_view::Listing> {
    let scope = ledger_view::Scope::named(
        &scope,
        id,
        open_project(&state),
        crate::commands::open_workspace(&state),
    )?;
    let filter = ledger_view::Filter {
        kind,
        device,
        from_ms,
        to_ms,
    };
    let conn = state.db.lock().map_err(db_err)?;
    ledger_view::list(
        &conn,
        &scope,
        &filter,
        limit.unwrap_or(500).clamp(1, 5000) as usize,
    )
}

/// The same records, every one that matches, oldest first, as CSV.
#[tauri::command(async)]
pub fn audit_records_csv(
    state: State<'_, AppState>,
    scope: String,
    id: Option<String>,
    kind: Option<String>,
    device: Option<String>,
    from_ms: Option<i64>,
    to_ms: Option<i64>,
) -> CmdResult<String> {
    crate::licence::permit(&state, crate::licence::Action::Export)?;
    let scope = ledger_view::Scope::named(
        &scope,
        id,
        open_project(&state),
        crate::commands::open_workspace(&state),
    )?;
    let filter = ledger_view::Filter {
        kind,
        device,
        from_ms,
        to_ms,
    };
    let conn = state.db.lock().map_err(db_err)?;
    ledger_view::csv(&conn, &scope, &filter)
}

/// One workspace's ledger as JSON lines, for the page to save through the
/// native dialog: every project's chain in the workspace and the
/// application's records that name them, other workspaces' names replaced
/// and the rest of the application's records without their content, the
/// header signed where it can be. What deleting a workspace offers to save
/// first, and the Audit page's export of a workspace.
#[tauri::command(async)]
pub fn audit_export_workspace(
    state: State<'_, AppState>,
    workspace_id: String,
) -> CmdResult<String> {
    crate::licence::permit(&state, crate::licence::Action::Export)?;
    ledger_bundle::export_signed(&state, &workspace_id, now_ms())
}

/// A project's chain and the application's, for a project that exists.
fn export_chains_of(state: &AppState, id: &str) -> CmdResult<Vec<String>> {
    let conn = state.db.lock().map_err(db_err)?;
    if db::load_project(&conn, id).map_err(db_err)?.is_none() {
        return Err("That project no longer exists.".into());
    }
    Ok(vec![
        ledger::project_chain(id),
        ledger::APP_CHAIN.to_string(),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A login cannot be used while the vault is locked, and cannot be used
    /// where no vault was ever made; the second is not called the first,
    /// since there is nothing for the engineer to unlock.
    #[test]
    fn a_vault_never_made_is_not_called_locked_when_a_login_is_refused() {
        let state = super::roundtrip::app_state_as("SW1", false);
        let locked = login_for(&state, "p1", "SW1", 22).map(|_| ()).unwrap_err();
        assert_eq!(locked, "The vault in Corelens is locked, so no login can be used. The engineer unlocks it in the Corelens window, then ask again.");
        {
            let conn = state.db.lock().unwrap();
            conn.execute_batch("DELETE FROM credentials; DELETE FROM vault_header;")
                .unwrap();
        }
        let none = login_for(&state, "p1", "SW1", 22).map(|_| ()).unwrap_err();
        assert!(
            none.starts_with("No vault has been made in Corelens yet")
                && none.contains("no login can be used")
                && !none.contains("locked")
                && !none.contains("unlocks"),
            "{none}"
        );
        // Each refusal that names the vault says the same of it.
        assert_eq!(
            vault_closed(&state, "nothing can be proposed", ", then ask again."),
            "No vault has been made in Corelens yet, so nothing can be proposed: no login was ever saved on this computer, and there is nothing to unlock. The engineer saves a login in the Corelens window, then ask again."
        );
    }

    /// The activity export holds the open project's rows only, and no
    /// secret: not one the vault holds, nor one a configuration names, even
    /// in a row written before it was cleaned.
    #[test]
    fn the_activity_export_holds_only_the_open_projects_rows_and_no_secret() {
        let state = super::roundtrip::app_state();
        {
            let conn = state.db.lock().unwrap();
            let rows = [
                (
                    "p1",
                    "show running-config",
                    format!(
                        "hostname SW1\nenable secret 9 $9$abcdefghijklmnop\nbanner motd ^{}^\n",
                        super::fake_device::PASSWORD
                    ),
                ),
                (
                    "p1",
                    "show version",
                    "Cisco IOS XE, uptime 3 weeks".to_string(),
                ),
                ("p2", "show version", "OTHER-CUSTOMER".to_string()),
            ];
            for (i, (project, command, result)) in rows.iter().enumerate() {
                audit::record(
                    &conn,
                    &audit::Entry {
                        at_ms: 1_000 + i as i64,
                        project_id: Some(project.to_string()),
                        tool: "run_show_command".into(),
                        command: command.to_string(),
                        outcome: "ok".into(),
                        result: result.clone(),
                        ..Default::default()
                    },
                )
                .unwrap();
            }
        }
        for format in ["jsonl", "csv"] {
            let text = activity_export(&state, format).unwrap();
            assert!(
                !text.contains("OTHER-CUSTOMER"),
                "another project's row in {format}: {text}"
            );
            assert!(
                !text.contains(super::fake_device::PASSWORD) && !text.contains("$9$abc"),
                "a secret in {format}: {text}"
            );
            assert!(
                text.contains("hostname SW1") && text.contains("Cisco IOS XE, uptime 3 weeks"),
                "{format}: {text}"
            );
        }
        assert!(activity_export(&state, "xml").is_err());
        *state.open_project.lock().unwrap() = None;
        assert!(
            activity_export(&state, "csv").is_err(),
            "no project open, nothing to export"
        );
    }

    /// Clear empties the activity list and nothing else: the ledger's
    /// records of those calls stay, and their chain still verifies.
    #[test]
    fn clear_empties_the_activity_list_and_leaves_the_ledger() {
        let state = super::roundtrip::app_state();
        let secrets = redact::Secrets::default();
        for i in 0..3 {
            let result = format!("output {i}");
            audit::record(
                &state.db.lock().unwrap(),
                &audit::Entry {
                    at_ms: now_ms(),
                    project_id: Some("p1".into()),
                    tool: "run_show_command".into(),
                    outcome: "ok".into(),
                    result: result.clone(),
                    ..Default::default()
                },
            )
            .unwrap();
            ledger::note(
                &state,
                &secrets,
                Some("p1"),
                "tool.call",
                "an MCP client",
                json!({ "tool": "run_show_command", "result": ledger::digest(&result) }),
            )
            .unwrap();
        }
        let chain = ledger::project_chain("p1");
        let before = ledger::records(&state.db.lock().unwrap(), &chain).unwrap();
        assert_eq!(clear_activity(&state, false).unwrap(), 3);
        let conn = state.db.lock().unwrap();
        assert!(
            audit::list(&conn, Some("p1"), 100).unwrap().is_empty(),
            "the list is empty"
        );
        assert_eq!(
            ledger::records(&conn, &chain).unwrap(),
            before,
            "the ledger is as it was"
        );
        assert!(ledger::verify(&conn, &chain).unwrap().ok());
        drop(conn);
        // Clearing every project's does the same.
        ledger::note(
            &state,
            &secrets,
            Some("p1"),
            "tool.call",
            "an MCP client",
            json!({ "tool": "run_show_command" }),
        )
        .unwrap();
        audit::record(
            &state.db.lock().unwrap(),
            &audit::Entry {
                at_ms: now_ms(),
                project_id: Some("p1".into()),
                tool: "run_show_command".into(),
                outcome: "ok".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(clear_activity(&state, true).unwrap(), 1);
        assert_eq!(
            ledger::records(&state.db.lock().unwrap(), &chain)
                .unwrap()
                .len(),
            before.len() + 1
        );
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
        let kinds = [
            "change.proposed",
            "change.shown",
            "change.decision",
            "change.push_started",
            "change.sent",
            "change.check",
            "change.confirm",
            "change.rollback",
            "change.save",
        ];
        {
            let conn = state.db.lock().unwrap();
            for k in kinds {
                ledger::append(
                    &conn,
                    &chain,
                    &ledger::Record {
                        at_ms: now - 86_400_000,
                        kind: k.into(),
                        project_id: Some("p1".into()),
                        actor: ledger::CORELENS.into(),
                        body: json!({ "device": "SW1" }),
                    },
                )
                .unwrap();
            }
            // Then 10,000 calls, each with a large reply, as the bridge
            // records them: a row in the list, then pruned; a record in the
            // ledger.
            let big = "x".repeat(8 * 1024);
            for i in 0..10_000i64 {
                audit::record(
                    &conn,
                    &audit::Entry {
                        at_ms: now - 10_000 + i,
                        project_id: Some("p1".into()),
                        tool: "run_show_command".into(),
                        outcome: "ok".into(),
                        result: big.clone(),
                        ..Default::default()
                    },
                )
                .unwrap();
                if i % 1_000 == 0 {
                    audit::prune(&conn, now).unwrap();
                }
                ledger::append(
                    &conn,
                    &chain,
                    &ledger::Record {
                        at_ms: now - 10_000 + i,
                        kind: "tool.call".into(),
                        project_id: Some("p1".into()),
                        actor: "an MCP client".into(),
                        body: json!({ "result": ledger::digest(&big) }),
                    },
                )
                .unwrap();
            }
            audit::prune(&conn, now).unwrap();
            let listed: i64 = conn
                .query_row("SELECT count(*) FROM mcp_audit", [], |r| r.get(0))
                .unwrap();
            assert!(
                listed < 10_000,
                "the activity list was cut to its size: {listed}"
            );
        }
        assert_eq!(
            ledger_sign::prune(&state, now).unwrap(),
            ledger_sign::Pruning::Done(vec![]),
            "nothing is older than the retention"
        );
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
        ledger::note(
            &state,
            &redact::Secrets::default(),
            Some("p1"),
            "note",
            "test",
            json!({ "n": 1 }),
        )
        .unwrap();
        assert_eq!(
            export_chains_of(&state, "p1").unwrap(),
            ["project:p1", "app"]
        );
        let text =
            ledger_file::export_signed(&state, &export_chains_of(&state, "p1").unwrap(), now_ms())
                .unwrap();
        assert!(
            text.lines().any(|l| l.contains("\"chain\":\"project:p1\"")),
            "{text}"
        );
        assert!(export_chains_of(&state, "gone")
            .unwrap_err()
            .contains("no longer exists"));
    }

    /// The Audit page's scopes: the application's chain alone; a project's
    /// with the application's; a workspace's projects' with the
    /// application's; and, named by nothing, what is open.
    #[test]
    fn the_audit_pages_scopes_name_their_chains() {
        let state = super::roundtrip::app_state();
        let ws = {
            let conn = state.db.lock().unwrap();
            let ws = crate::workspaces::create(&conn, "Example Corp A")
                .unwrap()
                .id;
            crate::workspaces::move_project(&conn, "p1", &ws).unwrap();
            ws
        };
        *state.open_workspace.lock().unwrap() = Some(ws.clone());
        assert_eq!(scope_chains(&state, Some("app"), None).unwrap(), ["app"]);
        assert_eq!(
            scope_chains(&state, Some("project"), None).unwrap(),
            ["project:p1", "app"]
        );
        assert_eq!(
            scope_chains(&state, Some("workspace"), Some(ws.clone())).unwrap(),
            ["project:p1", "app"]
        );
        assert_eq!(
            scope_chains(&state, Some("workspace"), None).unwrap(),
            ["project:p1", "app"],
            "the open project's workspace"
        );
        assert_eq!(
            scope_chains(
                &state,
                Some("workspace"),
                Some(crate::workspaces::UNASSIGNED.into())
            )
            .unwrap(),
            ["app"],
            "Unassigned holds no project now"
        );
        assert_eq!(
            scope_chains(&state, None, None).unwrap(),
            ["project:p1", "app"]
        );
        assert!(scope_chains(&state, Some("project"), Some("gone".into()))
            .unwrap_err()
            .contains("no longer exists"));
        assert!(scope_chains(&state, Some("everything"), None).is_err());
        *state.open_project.lock().unwrap() = None;
        assert!(scope_chains(&state, Some("project"), None)
            .unwrap_err()
            .contains("Open the project"));
    }

    /// A deleted project's chain that is missing signatures is in no
    /// project's scope and no workspace's: the application's says so, and
    /// is where it is signed from here on. Until then it is not pruned;
    /// after it, it is as any other and is listed no more.
    #[test]
    fn a_deleted_projects_chain_missing_signatures_is_decided_with_the_applications() {
        let state = super::roundtrip::app_state();
        let gone = ledger::project_chain("gone");
        let old = now_ms() - 400 * 86_400_000;
        let live = ledger::project_chain("p1");
        {
            let conn = state.db.lock().unwrap();
            for (chain, id) in [(&gone, "gone"), (&live, "p1")] {
                for n in 0..3 {
                    ledger::append(
                        &conn,
                        chain,
                        &ledger::Record {
                            at_ms: old + n,
                            kind: "note".into(),
                            project_id: Some(id.into()),
                            actor: "test".into(),
                            body: json!({ "n": n }),
                        },
                    )
                    .unwrap();
                }
            }
            ledger::forget_project(&conn, "gone", old + 5).unwrap();
        }
        ledger_sign::checkpoint_all(&state, "test");
        let app = || verified_chains(&state, Some("app"), None).unwrap();
        assert_eq!(app(), ["app"], "nothing is missing of it");
        state
            .db
            .lock()
            .unwrap()
            .execute_batch("DROP TRIGGER ledger_checkpoint_no_delete; DELETE FROM ledger_checkpoint WHERE chain <> 'app';")
            .unwrap();
        assert_eq!(
            app(),
            ["app", "project:gone"],
            "and the project that is here is said in its own scope"
        );
        assert_eq!(
            verified_chains(&state, Some("project"), None).unwrap(),
            ["project:p1", "app"]
        );
        let check = ledger_file::check_own(&state, &app(), None).unwrap();
        assert_eq!(
            check.chains[1].unsigned,
            Some(ledger_file::Unsigned::Missing)
        );
        let pruned = || match ledger_sign::prune(&state, now_ms()).unwrap() {
            ledger_sign::Pruning::Done(d) => d.into_iter().any(|(c, _)| c == gone),
            other => panic!("the vault is open: {other:?}"),
        };
        assert!(!pruned());

        let after = ledger_file::sign_from_here(&state, &app()).unwrap();
        assert!(after.ok(), "{after:?}");
        assert!(after.chains[1].signed_from.is_some());
        assert_eq!(app(), ["app"]);
        assert!(pruned());
    }

    /// A login is used only for the project open in the window. A task
    /// that outlives its project — the check after a commit's confirm
    /// timer, a run still finishing — names that project's device; the
    /// logins it would be offered are the open project's, another
    /// customer's, and none of them is sent.
    #[test]
    fn a_device_of_a_project_that_is_not_open_is_offered_no_login() {
        let state = super::roundtrip::app_state();
        assert!(
            login_for(&state, "p1", "SW1", 22).is_ok(),
            "the open project's device has its login"
        );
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
        let Err(err) = login_for(&state, "p1", "SW1", 22) else {
            panic!("no login for a project that is not open")
        };
        assert!(err.contains("other than the one that is open"), "{err}");
    }

    /// A device with no login of its own is tried with every login the
    /// project keeps, so the assistant reads and changes it without the
    /// engineer being asked for one.
    #[test]
    fn a_device_with_no_login_of_its_own_is_tried_with_every_project_login() {
        let state = super::roundtrip::app_state();
        {
            let conn = state.db.lock().unwrap();
            let mut package = db::load_project(&conn, "p1").unwrap().unwrap();
            package.document["pages"][0]["nodes"][0]["data"]["sshCredentialId"] = json!("");
            db::upsert_project(&conn, &package).unwrap();
            let mut second = db::credential(&conn, "p1", "cred-1").unwrap().unwrap();
            second.id = "cred-3".into();
            second.label = "second reader".into();
            db::save_credential(&conn, "p1", &second, 2).unwrap();
        }
        let chain = login_for(&state, "p1", "SW1", 22).unwrap().chain;
        let mut ids: Vec<&str> = chain.iter().map(|(id, _)| id.as_str()).collect();
        ids.sort();
        assert_eq!(ids, ["cred-1", "cred-3"]);
    }

    /// A device the assistant drew carries an address the assistant wrote,
    /// which it may have read from a neighbour's description or a banner.
    /// The project's logins are not offered there until something other
    /// than the assistant vouches for the address: the engineer's word in
    /// the chat, a login of the device's own, or the project itself.
    #[test]
    fn a_device_the_assistant_drew_is_offered_no_login_at_an_address_nobody_named() {
        let state = super::roundtrip::app_state();
        let draw = |address: &str, own: &str| {
            let conn = state.db.lock().unwrap();
            let mut package = db::load_project(&conn, "p1").unwrap().unwrap();
            let nodes = package.document["pages"][0]["nodes"]
                .as_array_mut()
                .unwrap();
            nodes.retain(|n| n["id"] != "drawn");
            nodes.push(json!({ "id": "drawn", "type": "device", "data": {
                "label": "EDGE-X", "discoveredVia": "Assistant", "sshCredentialId": own,
                "addresses": [{ "id": "x1", "label": "", "address": address, "isPrimary": true }]
            } }));
            db::upsert_project(&conn, &package).unwrap();
        };
        draw("203.0.113.50", "");
        let Err(why) = login_for(&state, "p1", "EDGE-X", 22) else {
            panic!("the project's logins were offered to an address only the assistant named")
        };
        assert!(
            why.contains("added to the drawing by the assistant") && why.contains("203.0.113.50"),
            "{why}"
        );
        // By its address too: the address resolves to the same drawing.
        assert!(login_for(&state, "p1", "203.0.113.50", 22).is_err());
        // A device the engineer drew is unchanged by this.
        assert!(login_for(&state, "p1", "SW1", 22).is_ok());
        // A login of its own is the engineer's choice for it.
        draw("203.0.113.50", "cred-1");
        let Prepared { address, chain, .. } = login_for(&state, "p1", "EDGE-X", 22).unwrap();
        assert_eq!(address, "203.0.113.50");
        assert_eq!(chain[0].0, "cred-1");
        // So is the address written in the chat.
        draw("203.0.113.50", "");
        crate::ai::transcript::add(
            &state.db.lock().unwrap(),
            "p1",
            1,
            "ollama",
            "m",
            Default::default(),
            &crate::ai::provider::Message::User {
                text: "Add the edge router at 203.0.113.50 and read its version.".into(),
            },
        )
        .unwrap();
        assert!(login_for(&state, "p1", "EDGE-X", 22).is_ok());
        // And an address a run of this project reached.
        draw("10.90.0.7", "");
        assert!(login_for(&state, "p1", "EDGE-X", 22).is_err());
        {
            let conn = state.db.lock().unwrap();
            crate::collection_db::open_run(&conn, "col-k", "p1", "10.90.0.7", false, None, "live")
                .unwrap();
        }
        assert!(login_for(&state, "p1", "EDGE-X", 22).is_ok());
    }

    /// A project drawn while the two switches of a redundant pair were
    /// taken for one device: the first switch's entry lists the second's
    /// management address among its own, and a collection logged in at
    /// both. A command addressed to the second switch, by that address or
    /// by its name, is sent there and not to the first.
    #[test]
    fn a_command_for_the_second_switch_of_a_pair_drawn_as_one_goes_to_its_own_address() {
        let state = super::roundtrip::app_state();
        {
            let conn = state.db.lock().unwrap();
            let mut package = db::load_project(&conn, "p1").unwrap().unwrap();
            let data = &mut package.document["pages"][0]["nodes"][0]["data"];
            data["label"] = json!("CORE-A");
            data["hostname"] = json!("CORE-A");
            data["addresses"] = json!([
                { "id": "a1", "label": "mgmt0", "address": "192.0.2.11", "isPrimary": true },
                { "id": "a2", "label": "mgmt0", "address": "192.0.2.12", "isPrimary": false },
                { "id": "a3", "label": "Vlan10", "address": "10.10.10.3", "isPrimary": false }
            ]);
            db::upsert_project(&conn, &package).unwrap();
            crate::collection_db::open_run(&conn, "col-1", "p1", "192.0.2.11", false, None, "live")
                .unwrap();
            for (host, prompt) in [("192.0.2.11", "CORE-A#"), ("192.0.2.12", "CORE-B#")] {
                crate::collection_db::write_device(
                    &conn,
                    "col-1",
                    host,
                    host,
                    None,
                    None,
                    &[],
                    "",
                    prompt,
                    None,
                    &[],
                    None,
                    &[],
                    None,
                )
                .unwrap();
            }
            crate::collection_db::finish_run(&conn, "col-1", "finished").unwrap();
        }
        for (asked, dialled, called) in [
            (
                "192.0.2.12",
                "192.0.2.12",
                "CORE-B (listed under CORE-A in the project)",
            ),
            (
                "CORE-B",
                "192.0.2.12",
                "CORE-B (listed under CORE-A in the project)",
            ),
            ("CORE-A", "192.0.2.11", "CORE-A"),
            ("192.0.2.11", "192.0.2.11", "CORE-A"),
            ("10.10.10.3", "192.0.2.11", "CORE-A"),
        ] {
            let Prepared {
                device, address, ..
            } = login_for(&state, "p1", asked, 22).unwrap();
            assert_eq!(address, dialled, "{asked}");
            assert_eq!(project::called(&device, &address), called, "{asked}");
            assert_eq!(
                device.label(),
                "CORE-A",
                "{asked}: the entry it is listed under"
            );
        }
    }

    /// Several boxes answer on another address an entry lists, each on a
    /// port of its own. One a session would not reach is never named by the
    /// entry, which is another device: the session is refused, for a
    /// command and for the investigation that would cover it alike. Where
    /// the port dialled is one a box was met on, both name that box.
    #[test]
    fn a_box_behind_an_entrys_other_address_is_never_called_by_the_entrys_name() {
        let state = super::roundtrip::app_state();
        {
            let conn = state.db.lock().unwrap();
            let mut package = db::load_project(&conn, "p1").unwrap().unwrap();
            let data = &mut package.document["pages"][0]["nodes"][0]["data"];
            data["label"] = json!("CORE-A");
            data["hostname"] = json!("CORE-A");
            data["addresses"] = json!([
                { "id": "a1", "label": "mgmt0", "address": "192.0.2.11", "isPrimary": true },
                { "id": "a2", "label": "mgmt0", "address": "192.0.2.12", "isPrimary": false }
            ]);
            db::upsert_project(&conn, &package).unwrap();
            crate::collection_db::open_run(&conn, "col-1", "p1", "192.0.2.11", false, None, "live")
                .unwrap();
        }
        let met = |host: &str, prompt: &str, port: u16| {
            let conn = state.db.lock().unwrap();
            let id = format!("{host}-{port}");
            crate::collection_db::write_device(
                &conn,
                "col-1",
                &id,
                host,
                None,
                None,
                &[],
                "",
                prompt,
                None,
                &[],
                None,
                &[],
                None,
            )
            .unwrap();
            crate::collection_db::set_login_port(&conn, "col-1", &id, port, false).unwrap();
        };
        // What the investigation would name, and what the command reaches.
        let both = |asked: &str| {
            let covered = {
                let conn = state.db.lock().unwrap();
                let package = db::load_project(&conn, "p1").unwrap().unwrap();
                let all = devices_named(&conn, "p1", &package.document);
                let found = Discovered::of(&conn, "p1", &all, 22);
                let device = project::resolve(&all, asked).unwrap();
                investigations::Wanted::reached(device, asked, Some(&found)).map(|w| w.label)
            };
            let reached = login_for(&state, "p1", asked, 22).map(|p| {
                assert_eq!(p.address, "192.0.2.12", "{asked}");
                (
                    project::called(&p.device, &p.address),
                    project::name_at(&p.device, &p.address),
                    p.port,
                )
            });
            (covered, reached)
        };
        met("192.0.2.11", "CORE-A#", 22);
        met("192.0.2.12", "CORE-B#", 2202);
        // One box there: dialled where it was met.
        for asked in ["192.0.2.12", "CORE-B"] {
            let (covered, reached) = both(asked);
            let called = "CORE-B (listed under CORE-A in the project)".to_string();
            assert_eq!(covered, Ok(called.clone()), "{asked}");
            assert_eq!(reached, Ok((called, "CORE-B".into(), 2202)), "{asked}");
        }
        met("192.0.2.12", "EDGE-C#", 2203);
        let (covered, reached) = both("192.0.2.12");
        let why = reached.unwrap_err();
        assert_eq!(covered, Err(why.clone()));
        assert!(
            why.contains("192.0.2.12 is listed under CORE-A")
                && why.contains("CORE-B on port 2202")
                && why.contains("EDGE-C on port 2203")
                && why.contains("Nothing was dialled"),
            "{why}"
        );
        // Nor by a name: neither is the entry's.
        for asked in ["CORE-B", "EDGE-C"] {
            assert!(login_for(&state, "p1", asked, 22).is_err(), "{asked}");
        }
        // One of them on the port that is dialled is the one named; one
        // asked for by its name is not taken for it.
        met("192.0.2.12", "DIST-D#", 22);
        let (covered, reached) = both("192.0.2.12");
        let called = "DIST-D (listed under CORE-A in the project)".to_string();
        assert_eq!(covered, Ok(called.clone()));
        assert_eq!(reached, Ok((called, "DIST-D".into(), 22)));
        assert!(login_for(&state, "p1", "CORE-B", 22).is_err());
        // The entry itself, as it always was.
        let own = login_for(&state, "p1", "CORE-A", 22).unwrap();
        assert_eq!(
            (
                own.address.as_str(),
                project::name_at(&own.device, &own.address)
            ),
            ("192.0.2.11", "CORE-A".to_string())
        );
        // A change made on the one on 2202 is taken back there, under the
        // name it was read as.
        let again = login_at(&state, "p1", "CORE-B", "192.0.2.12", (2202, false), 22).unwrap();
        assert_eq!(
            (again.port, project::name_at(&again.device, &again.address)),
            (2202, "CORE-B".to_string())
        );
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
            let login = db::StoredCredential {
                id: "cred-shared".into(),
                label: "shared".into(),
                kind: "ssh".into(),
                username: "reader".into(),
                secret: (sealed.nonce, sealed.ciphertext),
                extra: None,
                detail: String::new(),
                workspace_key: None,
            };
            db::save_credential_of(&conn, &db::LoginOwner::Workspace(w), &login, 1).unwrap();
        }
        assert!(
            vault_secrets(&state).values().any(|v| v == SHARED),
            "the workspace's login is among the secrets"
        );

        let emit = |_: &Activity| {};
        let emit_change = |_: &changes::Change| {};
        let host = Host {
            state: &state,
            templates: None,
            ssh_port: 22,
            emit: &emit,
            changes: None,
            emit_change: &emit_change,
            source: Source::Operator,
            app: None,
        };
        let outcome = tauri::async_runtime::block_on(execute(&host, "list_devices", json!({})));
        assert!(!outcome.text.contains(SHARED), "{}", outcome.text);
        assert!(
            outcome.text.contains("SW1"),
            "the tool still answers: {}",
            outcome.text
        );
    }

    /// The app state with p1 in workspace A, which lets assistants in, and
    /// p2 in workspace B, which has never said: (A's id, B's id).
    fn two_workspaces(state: &AppState) -> (String, String) {
        let conn = state.db.lock().unwrap();
        let a = crate::workspaces::create(&conn, "Example Corp").unwrap().id;
        let b = crate::workspaces::create(&conn, "Other Org").unwrap().id;
        crate::workspace_settings::set(
            &conn,
            &a,
            crate::workspace_settings::MCP_ALLOWED,
            Some("1"),
        )
        .unwrap();
        crate::workspaces::move_project(&conn, "p1", &a).unwrap();
        let mut other = db::load_project(&conn, "p1").unwrap().unwrap();
        other.meta.id = "p2".into();
        other.meta.name = "Second fixture project".into();
        db::save_project_into(&conn, &other, None, Some(&b)).unwrap();
        (a, b)
    }

    fn open(state: &AppState, project: Option<&str>) {
        *state.open_project.lock().unwrap() = project.map(Into::into);
    }

    fn over_bridge(state: &AppState, tool: &str) -> Outcome {
        let emit = |_: &Activity| {};
        let emit_change = |_: &changes::Change| {};
        let host = Host {
            state,
            templates: None,
            ssh_port: 22,
            emit: &emit,
            changes: None,
            emit_change: &emit_change,
            source: Source::Mcp {
                client: Some("test".into()),
            },
            app: None,
        };
        tauri::async_runtime::block_on(bridge_call(&host, tool, json!({})))
    }

    /// The newest row of the activity list.
    fn last_row(state: &AppState) -> audit::Entry {
        audit::list(&state.db.lock().unwrap(), None, 1)
            .unwrap()
            .remove(0)
    }

    /// An assistant set up while a project of A is open is refused once a
    /// project of B is, whose workspace has never let assistants in, and
    /// answered again back in A. Each refusal is a row in the activity list
    /// and a record in the ledger; the status answers throughout, naming
    /// nothing of B's project.
    #[test]
    fn a_workspace_that_does_not_allow_assistants_refuses_every_call_but_the_status() {
        let state = super::roundtrip::app_state();
        let (_, b) = two_workspaces(&state);

        open(&state, Some("p1"));
        let devices = over_bridge(&state, "list_devices");
        assert!(
            !devices.is_error && devices.text.contains("SW1"),
            "{}",
            devices.text
        );

        open(&state, Some("p2"));
        for tool in [
            "list_devices",
            "get_device",
            "get_topology",
            "search",
            "run_show_command",
            "propose_config_change",
            "propose_investigation",
        ] {
            let out = over_bridge(&state, tool);
            assert_eq!(
                out,
                Outcome::error(corelens_mcp::bridge::NOT_ALLOWED),
                "{tool}"
            );
            let row = last_row(&state);
            assert_eq!(
                (
                    row.tool.as_str(),
                    row.project_id.as_deref(),
                    row.outcome.as_str(),
                    row.result.as_str()
                ),
                (
                    tool,
                    Some("p2"),
                    "refused",
                    corelens_mcp::bridge::NOT_ALLOWED
                )
            );
        }
        let status = over_bridge(&state, "corelens_status");
        assert_eq!(
            status,
            Outcome::ok(corelens_mcp::bridge::STATUS_NOT_ALLOWED)
        );
        assert!(
            !status.text.contains("Second fixture project")
                && !status.text.contains("Other Org")
                && !status.text.contains("SW1"),
            "{}",
            status.text
        );
        assert_eq!(
            last_row(&state).tool,
            "corelens_status",
            "the status is written down as well"
        );
        let refusals: Vec<Value> =
            ledger::records(&state.db.lock().unwrap(), &ledger::project_chain("p2"))
                .unwrap()
                .into_iter()
                .filter(|r| r.1 == "refused")
                .map(|r| r.3)
                .collect();
        assert_eq!(refusals.len(), 7, "{refusals:?}");
        assert_eq!(refusals[0]["workspace"], json!(b));
        assert_eq!(refusals[0]["tool"], "list_devices");

        open(&state, Some("p1"));
        let again = over_bridge(&state, "list_devices");
        assert!(
            !again.is_error && again.text.contains("SW1"),
            "allowed again in A: {}",
            again.text
        );
        let status = over_bridge(&state, "corelens_status");
        assert!(
            !status.is_error && status.text.contains("Example project"),
            "A's status is A's: {}",
            status.text
        );
    }

    /// On the start screen no workspace is open, so nothing is allowed:
    /// every call is refused but the status, which says why.
    #[test]
    fn a_start_screen_call_is_refused_except_the_status() {
        let state = super::roundtrip::app_state();
        open(&state, None);
        let out = over_bridge(&state, "list_devices");
        assert_eq!(out, Outcome::error(corelens_mcp::bridge::NOTHING_OPEN));
        let row = last_row(&state);
        assert_eq!((row.project_id, row.outcome.as_str()), (None, "refused"));
        assert_eq!(
            over_bridge(&state, "corelens_status"),
            Outcome::ok(corelens_mcp::bridge::STATUS_NOTHING_OPEN)
        );
        let refused = ledger::records(&state.db.lock().unwrap(), ledger::APP_CHAIN)
            .unwrap()
            .into_iter()
            .filter(|r| r.1 == "refused")
            .count();
        assert_eq!(
            refused, 1,
            "the start screen's refusal is in the application's chain"
        );
    }

    /// A workspace with nothing stored for the switch does not let
    /// assistants in: Unassigned of a database this version created, and a
    /// workspace whose switch was turned off.
    #[test]
    fn a_workspace_with_nothing_stored_does_not_allow_assistants() {
        let state = super::roundtrip::app_state();
        {
            let conn = state.db.lock().unwrap();
            crate::workspace_settings::set(
                &conn,
                crate::workspaces::UNASSIGNED,
                crate::workspace_settings::MCP_ALLOWED,
                None,
            )
            .unwrap();
            assert!(
                crate::workspace_settings::settings_of(&conn, crate::workspaces::UNASSIGNED)
                    .unwrap()
                    .is_empty()
            );
        }
        assert_eq!(
            over_bridge(&state, "list_devices"),
            Outcome::error(corelens_mcp::bridge::NOT_ALLOWED)
        );
        crate::workspace_settings::set(
            &state.db.lock().unwrap(),
            crate::workspaces::UNASSIGNED,
            crate::workspace_settings::MCP_ALLOWED,
            Some("1"),
        )
        .unwrap();
        assert!(!over_bridge(&state, "list_devices").is_error);
    }

    /// The in-app chat is not the bridge: a workspace that keeps assistants
    /// out does not stop the chat's own tools.
    #[test]
    fn the_chat_is_not_held_by_the_bridge_switch() {
        let state = super::roundtrip::app_state();
        two_workspaces(&state);
        open(&state, Some("p2"));
        let emit = |_: &Activity| {};
        let emit_change = |_: &changes::Change| {};
        let chat = Host {
            state: &state,
            templates: None,
            ssh_port: 22,
            emit: &emit,
            changes: None,
            emit_change: &emit_change,
            source: Source::Chat {
                provider: "ollama".into(),
                model: "m".into(),
            },
            app: None,
        };
        let out = tauri::async_runtime::block_on(execute(&chat, "list_devices", json!({})));
        assert!(!out.is_error && out.text.contains("SW1"), "{}", out.text);
    }

    /// A bridge call takes what is open once, and its answer is sent only
    /// if that is still what is open when it is done. Here each call is a
    /// proposed investigation the engineer approves after the switch: with
    /// the workspace's switch turned off meanwhile, with another project
    /// opened, and with the open project moved to a workspace that keeps
    /// assistants out, the approval stands but the answer never leaves.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_switch_during_a_call_drops_its_answer() {
        let state = super::roundtrip::app_state();
        let (a, b) = two_workspaces(&state);
        let hub = changes::ChangeHub::default();
        let emit = |_: &Activity| {};
        let emit_change = |_: &changes::Change| {};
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
        let allow = |on: bool| {
            crate::workspace_settings::set(
                &state.db.lock().unwrap(),
                &a,
                crate::workspace_settings::MCP_ALLOWED,
                on.then_some("1"),
            )
            .unwrap()
        };
        let proposed = || {
            bridge_call(
                &host,
                "propose_investigation",
                json!({ "symptom": "s", "devices": ["SW1"], "budget": 3 }),
            )
        };

        // Nothing changes: the answer is sent.
        open(&state, Some("p1"));
        let asking = proposed();
        tokio::pin!(asking);
        let id = crate::test_wait::while_running(&mut asking, "the proposal to wait", || {
            hub.investigations.waiting_ids().first().cloned()
        })
        .await;
        hub.investigations.decide(&id, true, "").unwrap();
        let out = asking.await;
        assert!(!out.is_error, "{}", out.text);

        type Switch<'s> = Box<dyn Fn() + 's>;
        let switches: [(&str, Switch, Switch); 3] = [
            (
                "the switch turned off",
                Box::new(|| allow(false)),
                Box::new(|| allow(true)),
            ),
            (
                "another project opened",
                Box::new(|| open(&state, Some("p2"))),
                Box::new(|| open(&state, Some("p1"))),
            ),
            (
                "the project moved",
                Box::new(|| {
                    crate::workspaces::move_project(&state.db.lock().unwrap(), "p1", &b).unwrap()
                }),
                Box::new(|| {
                    crate::workspaces::move_project(&state.db.lock().unwrap(), "p1", &a).unwrap()
                }),
            ),
        ];
        for (what, switch, back) in &switches {
            let asking = proposed();
            tokio::pin!(asking);
            let id = crate::test_wait::while_running(&mut asking, "the proposal to wait", || {
                hub.investigations.waiting_ids().first().cloned()
            })
            .await;
            switch();
            hub.investigations.decide(&id, true, "").unwrap();
            let out = asking.await;
            assert_eq!(
                out,
                Outcome::error(corelens_mcp::bridge::OPEN_CHANGED),
                "{what}"
            );
            // The call's own row says its answer was refused; it is dated
            // when the call began, so the approval's row comes after it.
            let row = audit::list(&state.db.lock().unwrap(), None, 50)
                .unwrap()
                .into_iter()
                .find(|e| e.tool == "propose_investigation")
                .unwrap();
            assert_eq!(
                (
                    row.project_id.as_deref(),
                    row.outcome.as_str(),
                    row.result.as_str()
                ),
                (Some("p1"), "refused", corelens_mcp::bridge::OPEN_CHANGED),
                "{what}"
            );
            let state_of = investigations::get(&state.db.lock().unwrap(), &id)
                .unwrap()
                .unwrap()
                .state;
            assert_eq!(
                state_of,
                investigations::State::Approved,
                "{what}: the engineer's decision stands"
            );
            let why = ledger::records(&state.db.lock().unwrap(), &ledger::project_chain("p1"))
                .unwrap()
                .into_iter()
                .rev()
                .find(|r| r.1 == "refused")
                .map(|r| r.3["why"].clone());
            assert_eq!(
                why,
                Some(json!("what is open changed during the call")),
                "{what}"
            );
            back();
        }
    }

    /// After an upgrade the status names the workspaces that kept letting
    /// assistants in, until the notice is dismissed; one kept out leaves the
    /// list at once.
    #[test]
    fn the_notice_after_an_upgrade_names_the_workspaces_that_allow_assistants() {
        let state = super::roundtrip::app_state();
        let (a, _) = two_workspaces(&state);
        let names = |state: &AppState| {
            allowed_notice(state)
                .into_iter()
                .map(|w| w.name)
                .collect::<Vec<_>>()
        };
        assert!(
            names(&state).is_empty(),
            "no notice without the upgrade's mark"
        );
        {
            let conn = state.db.lock().unwrap();
            crate::workspace_settings::schema_28(&conn).unwrap();
        }
        assert_eq!(names(&state), ["Unassigned", "Example Corp"]);
        crate::workspace_settings::set(
            &state.db.lock().unwrap(),
            &a,
            crate::workspace_settings::MCP_ALLOWED,
            None,
        )
        .unwrap();
        assert_eq!(names(&state), ["Unassigned"]);
        dismiss_allowed_notice(&state).unwrap();
        assert!(names(&state).is_empty());
        assert!(
            crate::workspace_settings::is_on(
                &state.db.lock().unwrap(),
                crate::workspaces::UNASSIGNED,
                crate::workspace_settings::MCP_ALLOWED
            )
            .unwrap(),
            "dismissing changes no workspace"
        );
    }

    #[test]
    fn the_setup_text_starts_this_executable_with_mcp() {
        const EXE: &str = r"C:\Program Files\Corelens Desktop AI\corelens-desktop-ai.exe";
        let all = setup_text(EXE);
        let of = |c: &str| {
            all.iter()
                .find(|x| x.client == c)
                .unwrap_or_else(|| panic!("no setup for {c}"))
                .text
                .clone()
        };
        let ids: Vec<_> = all.iter().map(|x| x.client).collect();
        assert_eq!(
            ids,
            [
                "claudeCode",
                "claudeDesktop",
                "vscode",
                "vscodeCli",
                "copilotCli",
                "visualStudio",
                "codex",
                "cursor",
                "windsurf",
                "gemini",
                "other"
            ]
        );

        assert_eq!(
            of("claudeCode"),
            r#"claude mcp add --transport stdio --scope user corelens -- "C:\Program Files\Corelens Desktop AI\corelens-desktop-ai.exe" --mcp"#
        );
        assert_eq!(
            of("copilotCli"),
            r#"copilot mcp add corelens -- "C:\Program Files\Corelens Desktop AI\corelens-desktop-ai.exe" --mcp"#
        );
        assert_eq!(
            of("other"),
            r#""C:\Program Files\Corelens Desktop AI\corelens-desktop-ai.exe" --mcp"#
        );
        for c in ["claudeDesktop", "cursor", "windsurf", "gemini"] {
            let v: Value = serde_json::from_str(&of(c)).unwrap();
            assert_eq!(v["mcpServers"]["corelens"]["command"], EXE, "{c}");
            assert_eq!(v["mcpServers"]["corelens"]["args"], json!(["--mcp"]), "{c}");
        }
        // VS Code's chat on the Copilot CLI agent reads Copilot's own file,
        // which is a different shape from the editor's: `mcpServers`, a
        // type, and the tools the server may offer.
        let v: Value = serde_json::from_str(&of("vscodeCli")).unwrap();
        assert_eq!(
            v["mcpServers"]["corelens"],
            json!({ "type": "stdio", "command": EXE, "args": ["--mcp"], "tools": ["*"] })
        );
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
        vault_wait::forget(&state);
        let held = state.vault_key.lock().unwrap();
        let call = {
            let state = Arc::clone(&state);
            std::thread::spawn(move || {
                let emit = |_: &Activity| {};
                let emit_change = |_: &changes::Change| {};
                let host = Host {
                    state: &state,
                    templates: None,
                    ssh_port: 22,
                    emit: &emit,
                    changes: None,
                    emit_change: &emit_change,
                    source: Source::Operator,
                    app: None,
                };
                tauri::async_runtime::block_on(execute(
                    &host,
                    "get_device",
                    json!({ "target": "SW1" }),
                ))
            })
        };
        // Once the call is at the vault, which is held, it waits there.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
        while !vault_wait::has_reached(&state) {
            assert!(
                !call.is_finished(),
                "the call ended without reaching the vault"
            );
            assert!(
                std::time::Instant::now() < deadline,
                "the call never reached the vault"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let free = state.db.try_lock().is_ok();
        drop(held);
        let outcome = call.join().unwrap();
        assert!(
            free,
            "the call took the database and then waited for the vault"
        );
        assert!(!outcome.is_error, "{}", outcome.text);
    }

    /// What the bridge, the document tools and the chat answer with counts
    /// in words that agree with the number: never `device(s)`.
    #[test]
    fn no_answer_leaves_a_noun_s_number_open() {
        let open = regex::Regex::new(r"[A-Za-z]{2}\((?:s|es|ies)\)").unwrap();
        // A string of one line, or its start where it goes on.
        let string = regex::Regex::new(r#""(?:[^"\\]|\\.)*(?:"|$)"#).unwrap();
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files: Vec<std::path::PathBuf> = ["mcp", "library"]
            .iter()
            .flat_map(|d| std::fs::read_dir(src.join(d)).unwrap().flatten())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "rs"))
            .collect();
        files.extend(
            ["query.rs", "ai/chat.rs", "diagbundle.rs", "shapeconv.rs"].map(|f| src.join(f)),
        );
        assert!(files.len() > 25, "{files:?}");
        let mut found = Vec::new();
        for file in files {
            let whole = crate::source_scan::read(&file);
            // What a test writes is not an answer.
            let code = whole.split("#[cfg(test)]\nmod tests {").next().unwrap();
            for line in code.lines().filter(|l| !l.trim_start().starts_with("//")) {
                // A quote in a character literal opens no string.
                let line = line.replace("'\"'", "' '").replace("'\\\"'", "' '");
                if string.find_iter(&line).any(|m| open.is_match(m.as_str())) {
                    found.push(format!("{}: {line}", crate::source_scan::path(&file)));
                }
            }
        }
        assert!(found.is_empty(), "\n{}", found.join("\n"));
    }

    #[test]
    fn a_refusal_quotes_what_was_asked_whether_or_not_it_is_a_secret() {
        let held = redact::Secrets::new(vec!["fixture-guess-0001".into()]).tagged();
        for word in ["fixture-guess-0001", "fixture-guess-0002"] {
            let said = gate_but_asked(
                &format!("No device matches \"{word}\". `{word}` was refused."),
                &json!({ "target": word }),
                &held,
                true,
            )
            .unwrap();
            assert_eq!(
                said,
                format!("No device matches \"{word}\". `{word}` was refused.")
            );
        }
        // What a device said is still cleaned.
        let said = gate_but_asked(
            "`show x` gave: fixture-guess-0001",
            &json!({ "command": "show x" }),
            &held,
            false,
        )
        .unwrap();
        assert!(!said.contains("fixture-guess-0001"), "{said}");
        // Nor does naming a key's label, or a guess, free what follows it.
        for (text, asked) in [
            ("head\n\"api_key\": \"fixture-value-0009\"", "api_key"),
            ("{\"api_key\": \"fixture-value-0009\"}", "api_key"),
            ("head\nnote \"fixture-guess-0001\"", "fixture-guess-0001"),
        ] {
            let said = gate_but_asked(text, &json!({ "query": asked }), &held, false).unwrap();
            assert!(
                !said.contains("fixture-value-0009") && !said.contains("fixture-guess-0001"),
                "{said}"
            );
        }
        assert!(too_long(&json!({ "target": "x".repeat(301) })).is_some());
        assert!(too_long(&json!({ "target": "SW1" })).is_none());
    }
}
