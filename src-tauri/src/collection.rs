//! IPC for the catalog-driven collection.
//!
//! The same rule as `discovery.rs`: **credentials arrive per run and are
//! never stored.** They go to the sidecar on its stdin, live for one run,
//! and come back nowhere. Raw replies are written only when the operator
//! ticked the diagnostic, redacted, under the run's own folder;
//! the database keeps rows, statuses and durations, never a reply.

use corelens_catalog::Catalog;
use corelens_collect::run::{DeviceRun, RunEvent, RunOptions, RunSink, Target};
use corelens_collect::session::StartSession;
use corelens_collect::sidecar::{Auth, SidecarLocation};
use corelens_collect::tables::normalise_all;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, State};

use crate::collection_db as cdb;
use crate::commands::AppState;
use crate::discovery::CredentialInput;

type CmdResult<T> = Result<T, String>;

/// The addresses listed for the older SSH algorithms, which are offered
/// to each on its first connection: each an address or a host name and
/// nothing else.
fn legacy_ssh_hosts(hosts: &[String]) -> Result<std::collections::BTreeSet<String>, String> {
    if hosts.len() > 1000 {
        return Err("At most 1000 devices can be listed for the older SSH algorithms.".into());
    }
    let mut out = std::collections::BTreeSet::new();
    for h in hosts.iter().map(|h| h.trim()).filter(|h| !h.is_empty()) {
        if h.len() > 255
            || h.starts_with('-')
            || !h
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '-' | '_'))
        {
            return Err(format!("{h:?} is not an address or a host name, so it cannot be listed for the older SSH algorithms."));
        }
        out.insert(h.to_string());
    }
    Ok(out)
}

fn db_err(e: impl std::fmt::Display) -> String {
    format!("Local database error: {e}")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CollectionInput {
    pub project_id: String,
    /// Addresses, hostnames or ranges up to a /20, one per line or
    /// comma-separated. A range is swept for the login port when the run
    /// starts, and the addresses that answer are collected in its place.
    pub targets: String,
    pub port: u16,
    /// A catalog `os` to skip the fingerprint, when known.
    pub os_hint: Option<String>,
    /// The operator's role override, which survives re-runs.
    pub role_override: Option<String>,
    /// Fingerprint, probe, plan — and stop. The preview before a run.
    pub plan_only: bool,
    pub light_only: bool,
    /// A saved login (must belong to the open project), else `credentials`.
    pub credential_id: Option<String>,
    /// Keep every reply, redacted, under the run's diagnostic folder.
    pub keep_diagnostic: bool,
    /// Ask every command again, even those the host refused last time.
    #[serde(default)]
    pub ask_again: bool,
    /// The kinds of device to log into, as the classic crawler's chips
    /// name them; empty means the infrastructure kinds.
    #[serde(default)]
    pub login_classes: Vec<String>,
    /// "ssh", "sshThenTelnet" or "telnet".
    #[serde(default)]
    pub transport: Option<String>,
    /// Reach each followed device by logging in to the one that found it
    /// and running that device's own `ssh`, falling back to a direct
    /// session where the hop does not land — the classic crawler's
    /// "hop through devices".
    #[serde(default)]
    pub hop_through: bool,
    pub connect_timeout_secs: Option<u64>,
    pub auth_timeout_secs: Option<u64>,
    /// A saved API login for a device's own REST API (FortiOS,
    /// AOS-CX) and for an FMC.
    pub api_credential_id: Option<String>,
    /// The FMC managing the FTDs this collection reaches.
    pub fmc_host: Option<String>,
    /// A saved SNMP login, used only for a device whose SSH session
    /// could not be opened.
    pub snmp_credential_id: Option<String>,
    /// Follow CDP/LLDP neighbours from the targets, as "Discover
    /// devices" does. Absent, only the targets are collected.
    pub follow: Option<FollowInput>,
    /// The project's other saved SSH logins, by vault id, tried in
    /// turn — each distinct one once — on a device whose first login is
    /// refused, before the typed second login. The same set the classic
    /// crawler uses.
    #[serde(default)]
    pub fallback_credential_ids: Vec<String>,
    /// The subnets whose scan box is ticked — each swept for the
    /// login port, and what answers collected after the neighbours.
    #[serde(default)]
    pub scan_subnets: Vec<String>,
    /// The devices, by address, the person named for the older SSH
    /// algorithms: each is offered them, after the newer ones, on its first
    /// connection.
    #[serde(default)]
    pub legacy_ssh_hosts: Vec<String>,
    /// Never connect a second time, with the older SSH algorithms, to a
    /// device that agreed on none of the newer ones. Absent or false, such
    /// a device is connected to once more with the older ones offered
    /// after the newer, and its log says so; a device that agrees on
    /// something newer is never offered them either way.
    #[serde(default)]
    pub forbid_older_ssh: bool,
    /// The saved-login rules: a device, a subnet or a vendor, and the
    /// saved login to offer there first. A device's own login arrives as a
    /// rule for that device. Only vault ids travel.
    #[serde(default)]
    pub bindings: Vec<crate::discovery::BindingInput>,
    /// Compare the two session engines on this run: every device collected
    /// is logged in to a second time, through the engine that did not
    /// collect it, after its first session has closed, and each reply
    /// compared. Off unless ticked for the run; never kept.
    #[serde(default)]
    pub session_shadow: bool,
    /// One session engine for every device on this run alone, the first
    /// identification included, whatever Settings chose per OS. Absent,
    /// each OS is on the engine Settings gives it. Needs the switch that
    /// lets the Rust session engine be used; never kept.
    #[serde(default)]
    pub session_engine_override: Option<RunSessionEngine>,
    /// The devices sit behind Duo or another push factor: one login is
    /// under way at a time across the run, while commands still run side by
    /// side, and each login waits at least 90 seconds for the approval.
    #[serde(default)]
    pub second_factor: bool,
    /// How many devices are collected at once; absent, four. Capped per
    /// engine (`at_once_for`).
    #[serde(default)]
    pub at_once: Option<usize>,
    /// How long one device may take, logins and commands, in seconds
    /// (30 to 1800); absent, no limit beyond each command's own.
    #[serde(default)]
    pub per_host_timeout_secs: Option<u64>,
    /// How many more times a device whose login port did not answer is
    /// dialled before its first login (at most 3); absent, none.
    #[serde(default)]
    pub retries: Option<u32>,
    /// How many more times a login that timed out, or a command that timed
    /// out, is tried before the device is failed (at most 3); absent, none.
    /// A refused login is never sent again with the same credential.
    #[serde(default)]
    pub session_retries: Option<u32>,
    /// The least time between two logins to one device, in seconds (at
    /// most 60); absent, none.
    #[serde(default)]
    pub login_gap_secs: Option<u64>,
    /// The least time between two sessions begun through one jump host,
    /// in seconds (at most 60); absent, none.
    #[serde(default)]
    pub jump_gap_secs: Option<u64>,
    /// The pause between a device's commands, in milliseconds (at most
    /// 5000); absent, none unless the device's catalog asks for one.
    #[serde(default)]
    pub command_pause_ms: Option<u64>,
    /// A jump server the devices (or those it names) are reached through,
    /// by an SSH tunnel it opens: for an estate that allows device logins
    /// only from it. Its login is a saved one of its own.
    #[serde(default)]
    pub jump_server: Option<JumpServerInput>,
}

/// A run's jump server, as the form gives it: where it is, the saved SSH
/// login that is its own (by vault id), and which devices are reached
/// through it.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct JumpServerInput {
    /// Its address or host name.
    pub host: String,
    /// Its SSH port; absent, 22.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// The saved SSH login it is logged in to with.
    pub credential_id: String,
    /// The devices reached through it: subnets, addresses and host names,
    /// separated by commas or spaces. Empty, every device of the run.
    #[serde(default)]
    pub reach: String,
}

/// A run's jump server, opened: its login read from the vault and its
/// reach parsed.
struct JumpServer {
    host: String,
    port: u16,
    login: Auth,
    reach: corelens_collect::follow::JumpReach,
}

impl JumpServer {
    /// Whether Corelens has no key for the jump server yet.
    fn key_unknown(
        &self,
        host_keys: &std::sync::Mutex<corelens_discover::hostkeys::HostKeyStore>,
    ) -> bool {
        host_keys
            .lock()
            .map(|k| k.known(&self.host, self.port).is_none())
            .unwrap_or(true)
    }

    /// What a session through it holds while its key is not known.
    fn hold_key(&self) -> String {
        jump_hold_key(&self.host, self.port)
    }

    /// The jump server as the first device a session goes through, with
    /// the key the store remembers for it now.
    fn hop(
        &self,
        host_keys: &std::sync::Mutex<corelens_discover::hostkeys::HostKeyStore>,
    ) -> corelens_collect::run::ViaHop {
        corelens_collect::run::ViaHop::jump_server(
            self.host.clone(),
            self.port,
            host_keys
                .lock()
                .ok()
                .and_then(|k| k.known(&self.host, self.port)),
            self.login.clone(),
        )
    }
}

/// A run's jump server, checked and opened before anything starts: its
/// address, its reach, and its own saved login, whose use is noted and
/// whose secrets join those redacted from what is kept. Only the Rust
/// session engine opens the tunnel, and it is the default, so no setting
/// has to allow it.
fn open_jump_server(
    state: &AppState,
    project_id: &str,
    input: &JumpServerInput,
    secrets: &mut Vec<String>,
) -> CmdResult<JumpServer> {
    let host = input.host.trim();
    if host.is_empty()
        || host.len() > 255
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
    {
        return Err("The jump server's address is not an address or a host name.".into());
    }
    let reach = corelens_collect::follow::JumpReach::parse(&input.reach)
        .map_err(|e| format!("Reached through the jump server: {e}"))?;
    let id = input.credential_id.trim();
    if id.is_empty() {
        return Err("The jump server needs a saved login of its own.".into());
    }
    let c = crate::vault_commands::ssh_credentials(state, id)?;
    crate::vault_commands::note_use(
        state,
        Some(project_id),
        id,
        "Collection (jump server)",
        host,
    );
    secrets.extend(c.secrets());
    Ok(JumpServer {
        host: host.to_string(),
        port: input.port.filter(|p| *p != 0).unwrap_or(22),
        login: auth_of(&c),
        reach,
    })
}

/// The session engine a run asked for, for every device on it.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RunSessionEngine {
    Rust,
    Sidecar,
}

impl RunSessionEngine {
    pub fn kind(self) -> corelens_collect::engine::Kind {
        match self {
            RunSessionEngine::Rust => corelens_collect::engine::Kind::Rust,
            RunSessionEngine::Sidecar => corelens_collect::engine::Kind::Sidecar,
        }
    }
}

/// How far a collection follows neighbours from its seeds.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FollowInput {
    pub max_hops: u32,
    pub max_devices: usize,
    /// `192.0.2.0/24`, several separated by commas: only neighbours inside
    /// one of them are followed.
    pub subnet_limit: Option<String>,
    /// "Discover everything": a private neighbour is followed wherever it
    /// is, and `subnet_limit` then only adds public ranges.
    #[serde(default)]
    pub follow_anywhere: bool,
}

/// What a live run was pointed at, kept with it so that it can be
/// collected again in one press: everything its input said except what
/// belongs to that one press (a preview, the diagnostic, asking every
/// command again, the session engines compared or chosen for the run).
/// The names are the input's own, so the stamp, given a project, reads
/// back as the input of the next run. Logins travel by vault id only; the
/// input holds no secret.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RunScope {
    pub targets: String,
    pub port: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os_hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role_override: Option<String>,
    pub light_only: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credential_id: Option<String>,
    pub login_classes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transport: Option<String>,
    pub hop_through: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connect_timeout_secs: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth_timeout_secs: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_credential_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fmc_host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snmp_credential_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follow: Option<FollowInput>,
    pub fallback_credential_ids: Vec<String>,
    pub scan_subnets: Vec<String>,
    pub legacy_ssh_hosts: Vec<String>,
    pub forbid_older_ssh: bool,
    pub bindings: Vec<crate::discovery::BindingInput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jump_server: Option<JumpServerInput>,
}

impl RunScope {
    pub fn of(input: &CollectionInput) -> Self {
        RunScope {
            targets: input.targets.clone(),
            port: input.port,
            os_hint: input.os_hint.clone(),
            role_override: input.role_override.clone(),
            light_only: input.light_only,
            credential_id: input.credential_id.clone(),
            login_classes: input.login_classes.clone(),
            transport: input.transport.clone(),
            hop_through: input.hop_through,
            connect_timeout_secs: input.connect_timeout_secs,
            auth_timeout_secs: input.auth_timeout_secs,
            api_credential_id: input.api_credential_id.clone(),
            fmc_host: input.fmc_host.clone(),
            snmp_credential_id: input.snmp_credential_id.clone(),
            follow: input.follow.clone(),
            fallback_credential_ids: input.fallback_credential_ids.clone(),
            scan_subnets: input.scan_subnets.clone(),
            legacy_ssh_hosts: input.legacy_ssh_hosts.clone(),
            forbid_older_ssh: input.forbid_older_ssh,
            bindings: input.bindings.clone(),
            jump_server: input.jump_server.clone(),
        }
    }
}

/// The subnets a run was held to or told to scan, from its kept scope:
/// what covers a routed network it saw.
fn scope_subnets(scope: Option<&Value>) -> Vec<String> {
    let Some(scope) = scope else {
        return Vec::new();
    };
    scope["follow"]["subnetLimit"]
        .as_str()
        .map(str::to_string)
        .into_iter()
        .chain(
            scope["scanSubnets"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| s.as_str().map(str::to_string)),
        )
        .collect()
}

/// Opens a live run and stamps it with its scope, in one place, so every
/// live run carries what it was pointed at.
pub(crate) fn open_live_run(
    conn: &rusqlite::Connection,
    run_id: &str,
    project_id: &str,
    input: &CollectionInput,
    diagnostic: Option<&str>,
) -> rusqlite::Result<()> {
    cdb::open_run(
        conn,
        run_id,
        project_id,
        &input.targets,
        input.plan_only,
        diagnostic,
        "live",
    )?;
    cdb::set_scope(conn, run_id, &RunScope::of(input))
}

/// What a run that ended without finishing tells the person.
const RUN_ENDED_EARLY: &str =
    "The collection stopped before it finished, because of a fault inside the application. What it had read by then is kept.";

/// A run from the moment its row is written until it has ended. Dropped
/// while the row still says `running` (an error on the way to starting the
/// run, or its task unwinding from a panic), it closes the run as failed
/// and says so where it has a way to: no run is left marked running that
/// nothing is running.
pub(crate) struct RunWatch<'a> {
    db: &'a std::sync::Mutex<rusqlite::Connection>,
    run_id: String,
    send: Option<SendEvent<'a>>,
    handed_over: bool,
}

impl<'a> RunWatch<'a> {
    pub(crate) fn new(
        db: &'a std::sync::Mutex<rusqlite::Connection>,
        run_id: &str,
        send: Option<SendEvent<'a>>,
    ) -> Self {
        RunWatch {
            db,
            run_id: run_id.to_string(),
            send,
            handed_over: false,
        }
    }

    /// The run is another watch's from here: its own task's.
    pub(crate) fn hand_over(mut self) {
        self.handed_over = true;
    }
}

impl Drop for RunWatch<'_> {
    fn drop(&mut self) {
        if self.handed_over {
            return;
        }
        let closed = {
            // Also after a panic that held the lock: the row is one statement.
            let conn = match self.db.lock() {
                Ok(conn) => conn,
                Err(poisoned) => poisoned.into_inner(),
            };
            cdb::fail_if_running(&conn, &self.run_id).unwrap_or(0) > 0
        };
        if let (true, Some(send)) = (closed, self.send) {
            send(CollectionEvent::Failed {
                run_id: self.run_id.clone(),
                error: RUN_ENDED_EARLY.into(),
            });
        }
    }
}

/// One event on `corelens://collection`. 5: `rename_all` names the
/// variants; `rename_all_fields` is what makes `run_id` reach the interface
/// as the `runId` it reads.
#[derive(Serialize, Clone)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum CollectionEvent {
    Started {
        run_id: String,
        targets: usize,
    },
    /// `name`: what a neighbour called the device, where one named it.
    Device {
        run_id: String,
        device_id: String,
        host: String,
        phase: String,
        name: Option<String>,
    },
    Identified {
        run_id: String,
        device_id: String,
        os: String,
        probe: String,
    },
    Probe {
        run_id: String,
        device_id: String,
        id: String,
        cmd: String,
        status: String,
        flags: Vec<String>,
    },
    Planned {
        run_id: String,
        device_id: String,
        steps: usize,
        skipped: usize,
    },
    Step {
        run_id: String,
        device_id: String,
        step_id: String,
        cmd: String,
        status: String,
        rows: usize,
        duration_ms: u64,
        context: Option<String>,
    },
    /// `name`: what the device is called, as far as its session showed:
    /// the name in its prompt, else what a neighbour called it.
    DeviceDone {
        run_id: String,
        device_id: String,
        host: String,
        os: Option<String>,
        failure: Option<String>,
        commands: usize,
        name: Option<String>,
    },
    /// `not_visited`: addresses devices named that the run did not go to;
    /// `device_limit`: the limit, when it ended the run with addresses left.
    Finished {
        run_id: String,
        devices: usize,
        failed: usize,
        cancelled: bool,
        not_visited: usize,
        device_limit: Option<usize>,
    },
    Failed {
        run_id: String,
        error: String,
    },
    /// One ticked subnet has been swept for the login port.
    Scanned {
        run_id: String,
        subnet: String,
        tried: u32,
        answered: usize,
    },
}

/// Where a run's events go: the window (`start_collection`), or a test.
type SendEvent<'a> = &'a (dyn Fn(CollectionEvent) + Sync);

struct Emit<'a> {
    send: SendEvent<'a>,
    run_id: String,
    device_id: String,
    host: String,
}

impl Emit<'_> {
    fn send(&self, ev: CollectionEvent) {
        (self.send)(ev);
    }
}

impl RunSink for Emit<'_> {
    fn event(&self, ev: RunEvent<'_>) {
        match ev {
            RunEvent::Identified(i) => self.send(CollectionEvent::Identified {
                run_id: self.run_id.clone(),
                device_id: self.device_id.clone(),
                os: i.os.clone(),
                probe: i.probe.clone(),
            }),
            RunEvent::Probe(p) => self.send(CollectionEvent::Probe {
                run_id: self.run_id.clone(),
                device_id: self.device_id.clone(),
                id: p.id.clone(),
                cmd: p.cmd.clone(),
                status: p.outcome.status.clone(),
                flags: p.flags_set.clone(),
            }),
            RunEvent::Planned(p) => self.send(CollectionEvent::Planned {
                run_id: self.run_id.clone(),
                device_id: self.device_id.clone(),
                steps: p.steps.len(),
                skipped: p.skipped.len(),
            }),
            RunEvent::Step(s) => self.send(CollectionEvent::Step {
                run_id: self.run_id.clone(),
                device_id: self.device_id.clone(),
                step_id: s.step.id.clone(),
                cmd: s.step.cmd.clone(),
                status: s.outcome.status.clone(),
                rows: s.outcome.rows.len(),
                duration_ms: s.outcome.duration_ms,
                context: s.step.context.as_ref().map(|c| c.1.clone()),
            }),
            // The login port did not answer and is dialled again.
            RunEvent::Retrying { .. } => self.send(CollectionEvent::Device {
                run_id: self.run_id.clone(),
                device_id: self.device_id.clone(),
                host: self.host.clone(),
                phase: "retrying".into(),
                name: None,
            }),
            RunEvent::Log(_) => {}
        }
    }
}

// ------------------------------------------------------------- locations

/// The repository, for a development build: the resources beside the crate.
/// A release build does not carry the build machine's path (the path
/// remapping cannot reach an environment value), so it has no repository,
/// and nothing is looked for in a folder relative to where it was started.
pub(crate) fn repo_root() -> Option<PathBuf> {
    #[cfg(any(debug_assertions, test))]
    {
        Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".."))
    }
    #[cfg(not(any(debug_assertions, test)))]
    {
        None
    }
}

fn resource(app: &AppHandle, rel: &str) -> Option<PathBuf> {
    use tauri::path::BaseDirectory;
    use tauri::Manager;
    app.path()
        .resolve(rel, BaseDirectory::Resource)
        .ok()
        .filter(|p| p.exists())
}

/// Where the catalogs are: the bundled resource, else the repository (dev).
pub fn catalog_dir(app: &AppHandle) -> CmdResult<PathBuf> {
    resource(app, "catalog")
        .or_else(|| {
            repo_root()
                .map(|r| r.join("resources/catalog"))
                .filter(|p| p.exists())
        })
        .ok_or_else(|| "The discovery catalogs are not installed.".to_string())
}

pub(crate) fn templates_dir(app: &AppHandle) -> CmdResult<PathBuf> {
    resource(app, "templates/ntc")
        .or_else(|| {
            repo_root()
                .map(|r| r.join("resources/templates/ntc"))
                .filter(|p| p.exists())
        })
        .ok_or_else(|| "The parser templates are not installed.".to_string())
}

/// Whether this build runs on an Intel Mac, where the bundled sidecar's
/// interpreter cannot: the macOS bundle carries an Apple Silicon one only,
/// since its cryptography release publishes no Intel macOS wheel.
const INTEL_MAC: bool = cfg!(all(target_os = "macos", target_arch = "x86_64"));

/// The interpreter of a bundled sidecar folder, if there is one this
/// machine can run; on an Intel Mac a bundled one is said plainly rather
/// than left to fail with "bad CPU type".
fn bundled_python(dir: &std::path::Path, intel_mac: bool) -> CmdResult<Option<PathBuf>> {
    let python = if cfg!(windows) {
        dir.join("python.exe")
    } else {
        dir.join("bin/python")
    };
    if !python.exists() {
        return Ok(None);
    }
    if intel_mac {
        return Err("The Python sidecar is built for Apple Silicon Macs only, so it cannot run on this Intel Mac. Put the OS back on the Rust session engine in Settings → Session engines, or choose the Classic crawler under Discover → Advanced → Engine.".into());
    }
    Ok(Some(python))
}

/// Where the sidecar's interpreter is. `CORELENS_SIDECAR_PYTHON` and
/// `CORELENS_SIDECAR_DIR` override for development; otherwise the bundled
/// `sidecar/` resource; otherwise the repository's venv.
pub fn sidecar_location(app: &AppHandle) -> CmdResult<SidecarLocation> {
    let templates = templates_dir(app)?;
    if let Ok(python) = std::env::var("CORELENS_SIDECAR_PYTHON") {
        let cwd = match std::env::var("CORELENS_SIDECAR_DIR") {
            Ok(dir) => PathBuf::from(dir),
            Err(_) => repo_root().map(|r| r.join("sidecar")).ok_or("CORELENS_SIDECAR_PYTHON is set without CORELENS_SIDECAR_DIR, and this build has no development checkout to run it in.")?,
        };
        return Ok(SidecarLocation {
            python: PathBuf::from(python),
            cwd,
            templates_dir: templates,
        });
    }
    // The installed sidecar: an embeddable CPython whose ._pth puts
    // Lib\site-packages — where the package is — on its path; spawned by
    // absolute path from the install directory, never from a temp folder.
    if let Some(dir) = resource(app, "sidecar") {
        if let Some(python) = bundled_python(&dir, INTEL_MAC)? {
            return Ok(SidecarLocation {
                python,
                cwd: dir,
                templates_dir: templates,
            });
        }
    }
    if let Some(dev) = repo_root().map(|r| r.join("sidecar")) {
        for candidate in [
            dev.join(".venv/bin/python"),
            dev.join(".venv/Scripts/python.exe"),
        ] {
            if candidate.exists() {
                return Ok(SidecarLocation {
                    python: candidate,
                    cwd: dev,
                    templates_dir: templates,
                });
            }
        }
    }
    Err("The collector sidecar is not installed. In development: `cd sidecar && python3 -m venv .venv && .venv/bin/pip install --require-hashes -r requirements.txt`, or set CORELENS_SIDECAR_PYTHON.".into())
}

/// Where a run's sidecar is (`found`, as [`sidecar_location`] answered),
/// held to what the run needs: a sidecar that is not there refuses the run
/// only where one of its sessions would go through it, an OS on the
/// sidecar (`engines`) or the two engines compared (`compared`). Otherwise
/// the reason is kept for a session that would still ask for it.
pub(crate) fn sidecar_for_run(
    found: CmdResult<SidecarLocation>,
    templates: impl FnOnce() -> CmdResult<PathBuf>,
    engines: &corelens_collect::engine::Choice,
    compared: bool,
) -> CmdResult<corelens_collect::engine::SidecarAt> {
    match found {
        Ok(location) => Ok(location.into()),
        Err(why) if engines.every() && !compared => {
            Ok(corelens_collect::engine::SidecarAt::Missing {
                templates_dir: templates()?,
                why,
            })
        }
        Err(why) => Err(why),
    }
}

/// The catalogs, and none of them unless every one is sound: a catalog
/// `problems()` objects to — a command outside the allowlist, a gate that
/// does not parse, a template that is not there — stops the collection
/// before it starts. Data the app ships is still checked at the
/// door, because a resource folder is a folder.
/// The Rust TextFSM engine over the same templates the sidecar reads.
pub(crate) fn rust_engine(
    app: &AppHandle,
) -> CmdResult<std::sync::Arc<corelens_catalog::textfsm::Engine>> {
    Ok(std::sync::Arc::new(corelens_catalog::textfsm::Engine::new(
        templates_dir(app)?,
    )))
}

/// the feature flag: the project setting `collectorShadow`.
fn shadow_on(state: &AppState, project_id: &str) -> bool {
    let Ok(conn) = state.db.lock() else {
        return false;
    };
    crate::db::project_settings(&conn, project_id)
        .ok()
        .and_then(|s| s.get("collectorShadow").cloned())
        .as_deref()
        == Some("true")
}

pub(crate) fn load_catalogs(app: &AppHandle) -> CmdResult<Vec<Catalog>> {
    let dir = catalog_dir(app)?;
    let catalogs = corelens_catalog::load_dir(&dir)
        .map_err(|e| format!("The discovery catalogs could not be read: {e}"))?;
    let templates = templates_dir(app).ok();
    let mut problems = Vec::new();
    for c in &catalogs {
        problems.extend(corelens_catalog::load::problems(c, templates.as_deref()));
    }
    if !problems.is_empty() {
        return Err(format!(
            "The discovery catalogs are not sound and nothing was sent: {}",
            problems.join("; ")
        ));
    }
    Ok(catalogs)
}

// --------------------------------------------------------------- persist

/// The rows a step's answer yields for the tables: TextFSM rows as they
/// are, a structured answer flattened first.
fn device_id_of(host: &str) -> String {
    format!(
        "dev-{}",
        host.chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect::<String>()
    )
}

/// SNMP stands in only when SSH could not open a session — a wrong
/// login, a timeout, a refused connection. A changed host key is not one:
/// that is a refusal to talk to the box, not a reason to talk to it another
/// way.
/// The logins to try after the first is refused, in order, with the
/// first login itself and any later duplicate (same username and password)
/// removed — the same credential is never tried twice, which is how an
/// account is locked out.
/// A saved-login rule with its login opened, and the id it was saved
/// under, which is what the record of a login's use is kept against.
pub(crate) struct Rule {
    pub credential_id: String,
    pub binding: corelens_discover::bindings::Binding,
}

pub(crate) use corelens_collect::follow::{Origin, Said};

/// One login a device is offered, and the rule's saved login it came
/// from when a rule put it there.
pub(crate) struct Offered {
    pub rule: Option<String>,
    /// The saved login it is, when it is one: the rule's, or one of the
    /// run's own. A login typed for the run has none.
    pub saved: Option<String>,
    /// A rule that names this very device put it here: it stays ahead of
    /// the login the device accepted last time.
    pub own: bool,
    pub auth: Auth,
}

pub(crate) fn auth_of(c: &corelens_discover::ssh::Credentials) -> Auth {
    let s = c.secrets();
    Auth {
        username: c.username.clone(),
        password: s.first().cloned().unwrap_or_default(),
        enable: s.get(1).cloned(),
        private_key: None,
    }
}

/// Opens each rule's saved login. A rule whose scope does not parse, or
/// whose login is not on this computer (deleted, or saved on a
/// colleague's), is passed over: a rule is "offer this one here first",
/// and one that cannot be kept must not stop the run.
fn resolve_rules(
    state: &AppState,
    inputs: &[crate::discovery::BindingInput],
) -> CmdResult<Vec<Rule>> {
    use corelens_discover::bindings::{Binding, Scope};
    let mut out = Vec::new();
    for b in inputs {
        let Some(scope) = Scope::parse(b.scope.trim(), &b.value) else {
            continue;
        };
        if !crate::vault_commands::credential_exists(state, &b.credential_id) {
            continue;
        }
        let binding =
            match crate::vault_commands::credential_kind(state, &b.credential_id)?.as_str() {
                "snmp" => Binding {
                    scope,
                    ssh: None,
                    snmp: Some(crate::vault_commands::snmp_credentials(
                        state,
                        &b.credential_id,
                    )?),
                },
                _ => Binding {
                    scope,
                    ssh: Some(crate::vault_commands::ssh_credentials(
                        state,
                        &b.credential_id,
                    )?),
                    snmp: None,
                },
            };
        out.push(Rule {
            credential_id: b.credential_id.clone(),
            binding,
        });
    }
    Ok(out)
}

/// The rules that cover a device, most specific first.
fn rules_for<'r>(rules: &'r [Rule], said: &Said, address: &str) -> Vec<&'r Rule> {
    use corelens_discover::bindings::{scope_matches, Target};
    let target = Target {
        address,
        hostname: said.name.as_deref(),
        platform: said.platform.as_deref(),
    };
    let mut found: Vec<(usize, &Rule)> = rules
        .iter()
        .enumerate()
        .filter(|(_, r)| scope_matches(&r.binding.scope, &target))
        .collect();
    found.sort_by(|(ia, a), (ib, b)| {
        b.binding
            .scope
            .rank()
            .cmp(&a.binding.scope.rank())
            .then(ia.cmp(ib))
    });
    found.into_iter().map(|(_, r)| r).collect()
}

/// The logins a device is offered, in order: those its rules name, the
/// most specific rule first, then the run's first login, then the run's
/// others. Each distinct login once: sending one account the same
/// password twice is how an account is locked.
pub(crate) fn logins_for(
    rules: &[Rule],
    said: &Said,
    address: &str,
    first: &Auth,
    more: &[Auth],
) -> Vec<Offered> {
    let mut seen: Vec<(String, String)> = Vec::new();
    let mut out = Vec::new();
    let mut offer = |rule: Option<String>, own: bool, auth: Auth| {
        let key = (auth.username.clone(), auth.password.clone());
        if !seen.contains(&key) {
            seen.push(key);
            out.push(Offered {
                saved: rule.clone(),
                rule,
                own,
                auth,
            });
        }
    };
    for rule in rules_for(rules, said, address) {
        if let Some(login) = &rule.binding.ssh {
            let own = matches!(
                rule.binding.scope,
                corelens_discover::bindings::Scope::Device(_)
            );
            offer(Some(rule.credential_id.clone()), own, auth_of(login));
        }
    }
    offer(None, false, first.clone());
    for login in more {
        offer(None, false, login.clone());
    }
    out
}

fn same_login(a: &Auth, b: &Auth) -> bool {
    a.username == b.username && a.password == b.password
}

/// `logins_for`, with the login this device accepted last time ahead of the
/// others, and where in the list it is.
///
/// `saved` is the run's own logins that are saved ones, by id, so each
/// login offered is named by the saved login it is and the one a device
/// accepts can be noted by reference. `remembered` is the id of the saved
/// login the device accepted last time. It goes behind the logins a rule
/// gives this very device, which a person put first, and ahead of every
/// other; a login that is no longer one of those the run would offer this
/// device (deleted, or bound elsewhere now) is not offered because of it.
pub(crate) fn logins_remembering(
    rules: &[Rule],
    said: &Said,
    address: &str,
    first: &Auth,
    more: &[Auth],
    saved: &[(String, Auth)],
    remembered: Option<&str>,
) -> (Vec<Offered>, Option<usize>) {
    let mut logins = logins_for(rules, said, address, first, more);
    for login in logins.iter_mut().filter(|l| l.saved.is_none()) {
        login.saved = saved
            .iter()
            .find(|(_, a)| same_login(a, &login.auth))
            .map(|(id, _)| id.clone());
    }
    // By what the remembered login is, not by its id alone: the same
    // account may be saved twice, once for a rule and once for the run.
    let last: Option<Auth> = remembered.and_then(|id| {
        saved
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, a)| a.clone())
            .or_else(|| {
                rules
                    .iter()
                    .filter(|r| r.credential_id == id)
                    .find_map(|r| r.binding.ssh.as_ref().map(auth_of))
            })
    });
    let own = logins.iter().take_while(|l| l.own).count();
    let at = last.and_then(|last| {
        corelens_discover::ssh::remembered_login_first(&mut logins, own, |l| {
            same_login(&l.auth, &last)
        })
        .then(|| {
            logins
                .iter()
                .position(|l| same_login(&l.auth, &last))
                .unwrap_or(own)
        })
    });
    (logins, at)
}

/// What a device's logins, offered in turn, say of the login it accepted
/// last time: the saved login to note in its place, or that it no longer
/// holds, or nothing to change.
///
/// `used` is the place of the last login offered and `remembered_at` that
/// of the remembered one. A device that took a saved login has that one
/// noted. One that refused the remembered login and took none, or one typed
/// for the run, has what was noted forgotten. A device that did not answer,
/// or was never offered the remembered login, leaves it as it was.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Remember<'a> {
    Login(&'a str),
    Forget,
    Keep,
}

pub(crate) fn what_to_remember<'a>(
    logins: &'a [Offered],
    used: usize,
    remembered_at: Option<usize>,
    run: &DeviceRun,
) -> Remember<'a> {
    let refused_all = !run.logged_in && run.failure.as_deref() == Some("auth");
    if run.logged_in {
        if let Some(id) = logins.get(used).and_then(|l| l.saved.as_deref()) {
            return Remember::Login(id);
        }
    }
    // Every login before the last was refused; the last too, unless it is
    // the one accepted or the device stopped answering.
    let refused = if refused_all { used + 1 } else { used };
    match remembered_at {
        Some(at) if at < refused => Remember::Forget,
        _ => Remember::Keep,
    }
}

/// Whether a device's SNMP fallback and its own API may be tried straight
/// from this machine: not for a device reached only through a jump server,
/// whose FMC (named by the person, and not the device) is still asked.
fn direct_reads(target: &Target, run: &DeviceRun, catalogs: &[Catalog]) -> (bool, bool) {
    let behind_jump = target.via.first().is_some_and(|v| v.is_jump_server());
    (
        !behind_jump,
        !behind_jump || !corelens_collect::api::calls_the_device(run, catalogs),
    )
}

fn snmp_eligible(run: &DeviceRun) -> bool {
    matches!(run.failure.as_deref(), Some("auth" | "timeout" | "error")) && run.os.is_none()
}

/// Why the SNMP login is not sent to a device whose session could not be
/// opened, if it is not. A community travels in clear text and a v3 user
/// is still a login: neither goes to a public address the person did not
/// name (a provider's router at the end of a route, or whatever answered a
/// sweep there), nor to a sweep's answer that nothing collected says is a
/// network device, which is a workstation or a server more often than not.
/// `identified`: what was collected says it is a device this run logs in
/// to (`Frontier::known_to_be_logged_into`).
fn snmp_withheld(host: &str, origin: Origin, identified: bool) -> Option<String> {
    match origin {
        Origin::Named => None,
        _ if corelens_collect::follow::is_public_address(host) => Some(format!(
            "{host} is outside the private ranges and was not named as a target"
        )),
        Origin::Swept if !identified => Some(format!(
            "{host} answered a sweep and nothing collected says it is a network device"
        )),
        _ => None,
    }
}

/// The gaps and pause a run keeps, as the form asked, each held to its
/// most: a minute between logins, five seconds between commands.
fn run_pace(input: &CollectionInput) -> corelens_collect::pace::Pace {
    use std::time::Duration;
    corelens_collect::pace::Pace::new(
        Duration::from_secs(input.login_gap_secs.unwrap_or(0).min(60)),
        Duration::from_secs(input.jump_gap_secs.unwrap_or(0).min(60)),
        Duration::from_millis(input.command_pause_ms.unwrap_or(0).min(5_000)),
    )
}

/// How many more times a device's silent login port is dialled: what the
/// run asked for, for a target the person named, a sweep's answer and a
/// device an earlier run collected; none for a neighbour that was only
/// followed, which may be an address that was never there to answer.
fn retries_for(asked: u32, origin: Origin, collected_before: bool) -> u32 {
    if origin == Origin::Followed && !collected_before {
        0
    } else {
        asked
    }
}

/// What a device's log says of the Rust session engine carrying its
/// session. `met`: the catalog records a real device for this OS's
/// session. A session that ran to its end says nothing more; one that
/// stopped early says the catalog has no such record, since the session's
/// own dialogue is then among the things to suspect.
fn rust_engine_note(met: bool, completed: bool) -> String {
    if met || completed {
        "the session went through the Rust session engine".into()
    } else {
        "the session went through the Rust session engine; the catalog does not yet record a real device for this OS's session, so the session itself may be why it stopped".into()
    }
}

/// One of the application's own lines as it is kept and shown: every
/// known secret replaced, and configuration secrets scrubbed where a line
/// quotes a device. A device's reply is also cut at any word that names a
/// secret; the application's own sentences are not, because they use those
/// words to say what to check ("check the community or v3 user").
fn own_words(text: &str, secrets: &[String]) -> String {
    corelens_discover::support::own_words(&corelens_collect::scrub::scrub(text), secrets)
        .trim_end()
        .to_string()
}

/// The SNMP tables appended to the device's run as steps, stored and
/// normalised like any other; the SSH failure stays recorded beside them.
fn apply_snmp_fallback(
    run: &mut DeviceRun,
    read: Result<
        Vec<corelens_discover::snmp_collect::SnmpTable>,
        corelens_discover::snmp::SnmpError,
    >,
    sink: &dyn RunSink,
) {
    let ssh = run.failure.clone().unwrap_or_default();
    match read {
        Ok(tables) => {
            run.os = Some("snmp".into());
            run.log.push(format!(
                "SSH could not open a session ({ssh}); the device was read over SNMP instead"
            ));
            if let Some(v) = tables
                .iter()
                .find(|t| t.id == "snmp_system")
                .and_then(|t| t.rows.first())
                .and_then(|r| r.get("version"))
                .and_then(|v| v.as_str())
            {
                run.version_text = v.to_string();
            }
            for t in tables {
                let step = corelens_catalog::Step {
                    id: t.id.into(),
                    cmd: t.mib.into(),
                    gate: "snmp fallback".into(),
                    because: vec![format!("ssh: {ssh}")],
                    parser: "snmp".into(),
                    feeds: t.feeds.iter().map(|f| f.to_string()).collect(),
                    weight: corelens_catalog::Weight::Light,
                    timeout: 5,
                    verified: corelens_catalog::Verified::Docs,
                    context: None,
                    scope: None,
                };
                let status = if t.rows.is_empty() {
                    "unsupported"
                } else {
                    "ok"
                };
                // When this table was read, not when the fallback was filed: the
                // forwarding table's time is what the builder compares.
                let finished_ms = if t.read_ms > 0 {
                    t.read_ms as _
                } else {
                    corelens_collect::run::now_ms()
                };
                let outcome = corelens_collect::run::CommandOutcome {
                    status: status.into(),
                    rows: t.rows,
                    raw: String::new(),
                    duration_ms: 0,
                    error: None,
                    shadow: None,
                    engine: Some("snmp".into()),
                    finished_ms,
                    stall: None,
                };
                let sr = corelens_collect::run::StepResult { step, outcome };
                sink.event(RunEvent::Step(&sr));
                run.results.push(sr);
            }
        }
        Err(e) => run.log.push(format!(
            "SSH could not open a session ({ssh}), and SNMP did not answer either: {e}"
        )),
    }
}

#[cfg(test)]
mod snmp_fallback_tests {
    use super::*;
    use corelens_collect::run::Quiet;
    use corelens_discover::snmp_collect::SnmpTable;
    use serde_json::json;

    /// A run given an API login reads a FortiGate's policy and objects over
    /// REST and does not ask them over SSH as well; a run without one asks
    /// them over SSH, read by the CLI reader.
    #[test]
    fn a_fortigate_s_policy_is_asked_over_ssh_only_without_an_api_login() {
        let catalogs = corelens_catalog::load_dir(
            &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../resources/catalog"),
        )
        .unwrap();
        let fortios = catalogs.iter().find(|c| c.os == "fortios").unwrap();
        let planned = |api: std::collections::BTreeSet<String>| {
            let mut facts = corelens_catalog::Facts::default().role("firewall");
            facts.api = api;
            corelens_catalog::plan(fortios, &facts)
                .steps
                .into_iter()
                .filter(|s| s.feeds.iter().any(|f| f == "fw_policy"))
                .map(|s| (s.cmd, s.parser))
                .collect::<Vec<_>>()
        };
        let token = corelens_collect::api::ApiLogin {
            username: String::new(),
            secret: "fake-token-not-a-secret".into(),
            port: None,
            kind: corelens_collect::api::ApiKind::Rest,
        };
        assert_eq!(
            read_through_api(Some(&token)),
            ["fortios".to_string()].into_iter().collect()
        );
        assert!(
            planned(read_through_api(Some(&token))).is_empty(),
            "the policy is the API's alone"
        );
        assert_eq!(
            planned(read_through_api(None)),
            vec![(
                "show firewall policy".to_string(),
                "reader:fortios_cli".to_string()
            )]
        );
    }

    /// After the first login is refused, every distinct
    /// saved login (then the typed second) is tried in order, each once —
    /// the first login and any duplicate are left out so one account is
    /// never hammered. Obviously-fake values only.
    #[test]
    fn the_logins_tried_after_a_refusal_are_the_distinct_ones_in_order() {
        let a = |u: &str, p: &str| Auth {
            username: u.into(),
            password: p.into(),
            enable: None,
            private_key: None,
        };
        let primary = a("first", "fake-1");
        // The saved fallbacks (one a duplicate of the primary, one repeated),
        // then the typed second.
        let more = vec![
            a("alpha", "fake-a"),
            a("first", "fake-1"),
            a("beta", "fake-b"),
            a("alpha", "fake-a"),
            a("second", "fake-s"),
        ];
        // With no rule covering the device, what follows the first login.
        let logins_after_first = |primary: &Auth, more: &[Auth]| -> Vec<Auth> {
            logins_for(&[], &Said::default(), "198.51.100.1", primary, more)
                .into_iter()
                .skip(1)
                .map(|o| o.auth)
                .collect()
        };
        let got = logins_after_first(&primary, &more);
        assert_eq!(
            got.iter().map(|x| x.username.clone()).collect::<Vec<_>>(),
            ["alpha", "beta", "second"],
            "the primary and duplicates are skipped"
        );
        // Nothing to try when there is no second or saved fallback.
        assert!(logins_after_first(&primary, &[]).is_empty());
        // A fallback that differs only by password is a distinct login.
        assert_eq!(
            logins_after_first(&primary, &[a("first", "fake-2")]).len(),
            1
        );
    }

    #[test]
    fn only_a_session_that_could_not_open_falls_back() {
        let r = |f: Option<&str>, os: Option<&str>| DeviceRun {
            failure: f.map(str::to_string),
            os: os.map(str::to_string),
            ..Default::default()
        };
        assert!(snmp_eligible(&r(Some("auth"), None)));
        assert!(snmp_eligible(&r(Some("timeout"), None)));
        assert!(snmp_eligible(&r(Some("error"), None)));
        assert!(
            !snmp_eligible(&r(Some("host_key"), None)),
            "a changed host key is a refusal"
        );
        assert!(!snmp_eligible(&r(None, Some("cisco_ios"))));
        assert!(!snmp_eligible(&r(Some("unrecognised"), None)), "SSH worked");
    }

    #[test]
    fn the_tables_become_steps_the_collection_stores() {
        let mut run = DeviceRun {
            host: "192.0.2.9".into(),
            failure: Some("auth".into()),
            ..Default::default()
        };
        let tables = vec![
            SnmpTable {
                id: "snmp_system",
                mib: "SNMPv2-MIB system, ENTITY-MIB",
                feeds: &["device"],
                rows: vec![json!({"hostname": "SNMP-SW", "version": "Cisco IOS Software"})],
                read_ms: 0,
            },
            SnmpTable {
                id: "snmp_cdp",
                mib: "CISCO-CDP-MIB",
                feeds: &["neighbor"],
                rows: vec![],
                read_ms: 0,
            },
        ];
        apply_snmp_fallback(&mut run, Ok(tables), &Quiet);
        assert_eq!(
            run.os.as_deref(),
            Some("snmp"),
            "so the topology builder takes the device"
        );
        assert_eq!(
            run.failure.as_deref(),
            Some("auth"),
            "the SSH failure is still said"
        );
        assert_eq!(run.version_text, "Cisco IOS Software");
        assert_eq!(run.results.len(), 2);
        assert_eq!(
            (
                run.results[0].step.feeds[0].as_str(),
                run.results[0].outcome.status.as_str()
            ),
            ("device", "ok")
        );
        assert_eq!(
            run.results[1].outcome.status, "unsupported",
            "a MIB with nothing in it is said as such"
        );
        assert!(run.log.iter().any(|l| l.contains("read over SNMP instead")));
        let mut none = DeviceRun {
            host: "192.0.2.9".into(),
            failure: Some("timeout".into()),
            ..Default::default()
        };
        apply_snmp_fallback(
            &mut none,
            Err(corelens_discover::snmp::SnmpError::NothingReturned {
                host: "192.0.2.9".into(),
            }),
            &Quiet,
        );
        assert_eq!(none.os, None);
        assert!(none
            .log
            .iter()
            .any(|l| l.contains("SNMP did not answer either")));
    }

    /// The SNMP login goes to a target the person named, wherever it is,
    /// and to a private neighbour. It does not go to a public address that
    /// was only followed (a provider's router at the end of a default
    /// route) or swept, nor to a sweep's answer that nothing collected
    /// describes as a network device. The reason is one the log can say.
    #[test]
    fn the_snmp_login_is_not_sent_to_a_followed_public_address() {
        assert_eq!(snmp_withheld("203.0.113.1", Origin::Named, false), None);
        assert_eq!(
            snmp_withheld("edge.example.test", Origin::Named, false),
            None
        );
        assert_eq!(snmp_withheld("10.0.0.9", Origin::Followed, false), None);
        assert_eq!(
            snmp_withheld("203.0.113.1", Origin::Followed, true).as_deref(),
            Some("203.0.113.1 is outside the private ranges and was not named as a target")
        );
        assert!(snmp_withheld("203.0.113.1", Origin::Swept, true).is_some());
        assert_eq!(
            snmp_withheld("10.0.0.50", Origin::Swept, false).as_deref(),
            Some("10.0.0.50 answered a sweep and nothing collected says it is a network device")
        );
        assert_eq!(snmp_withheld("10.0.0.50", Origin::Swept, true), None);
    }

    /// A neighbour that was only followed is dialled once; the retries of
    /// a silent port are kept for a target, a sweep's answer and a device
    /// an earlier run collected.
    #[test]
    fn a_followed_neighbour_whose_port_is_silent_is_dialled_once() {
        assert_eq!(retries_for(3, Origin::Followed, false), 0);
        assert_eq!(retries_for(3, Origin::Followed, true), 3);
        assert_eq!(retries_for(3, Origin::Named, false), 3);
        assert_eq!(retries_for(3, Origin::Swept, false), 3);
        assert_eq!(retries_for(0, Origin::Named, false), 0);
    }

    /// The form's gaps and pause become the run's, each held to its most,
    /// and a form that sends none keeps no pace at all.
    #[test]
    fn the_run_s_pace_is_the_form_s_held_to_its_limits() {
        use std::time::Duration;
        let input: CollectionInput = serde_json::from_value(serde_json::json!({
            "projectId": "p",
            "targets": "192.0.2.1",
            "port": 22,
            "planOnly": false,
            "lightOnly": false,
            "keepDiagnostic": false,
            "loginGapSecs": 5,
            "jumpGapSecs": 600,
            "commandPauseMs": 250,
        }))
        .unwrap();
        let pace = run_pace(&input);
        assert_eq!(pace.login_gap, Duration::from_secs(5));
        assert_eq!(pace.jump_gap, Duration::from_secs(60));
        assert_eq!(pace.command_pause, Duration::from_millis(250));
        let none: CollectionInput = serde_json::from_value(serde_json::json!({
            "projectId": "p",
            "targets": "192.0.2.1",
            "port": 22,
            "planOnly": false,
            "lightOnly": false,
            "keepDiagnostic": false,
        }))
        .unwrap();
        let pace = run_pace(&none);
        assert!(
            pace.login_gap.is_zero() && pace.jump_gap.is_zero() && pace.command_pause.is_zero()
        );
    }

    /// The OS hint and the role override are the named targets': an
    /// address that answered a sweep is hop 0 as they are, and is
    /// fingerprinted like a neighbour.
    #[test]
    fn a_scan_answer_is_fingerprinted_whatever_os_the_seed_was_given() {
        let mut frontier = corelens_collect::follow::Frontier::new(
            &["10.20.0.1".to_string()],
            corelens_collect::follow::Limits {
                max_devices: 10,
                ..Default::default()
            },
        );
        frontier.add_scanned(&["10.20.0.50".to_string()]);
        let hint = Some("fortios".to_string());
        let mut given = Vec::new();
        while let Some((host, hop)) = frontier.next_device() {
            assert_eq!(hop, 0);
            given.push((host.clone(), for_named(frontier.origin_of(&host), &hint)));
        }
        assert_eq!(
            given,
            vec![
                ("10.20.0.1".to_string(), Some("fortios".to_string())),
                ("10.20.0.50".to_string(), None),
            ]
        );
    }

    /// A session the Rust engine carried to its end says only that; the
    /// remark that the catalog records no real device for the OS's session
    /// is for a session that stopped early, where it bears on why.
    #[test]
    fn a_complete_run_is_not_told_its_session_has_met_no_device() {
        let through = "the session went through the Rust session engine";
        assert_eq!(rust_engine_note(false, true), through);
        assert_eq!(rust_engine_note(true, false), through);
        let stopped = rust_engine_note(false, false);
        assert!(stopped.starts_with(through), "{stopped}");
        assert!(
            stopped.contains("does not yet record a real device"),
            "{stopped}"
        );
    }

    /// The log kept with a run, and written beside a kept capture, says
    /// why SNMP did not answer: the application's own sentence names the
    /// community as a thing to check and is not cut there as a line of a
    /// device's configuration would be. A known secret is still removed.
    #[test]
    fn the_device_log_keeps_why_snmp_did_not_answer() {
        let mut run = DeviceRun {
            host: "192.0.2.9".into(),
            failure: Some("timeout".into()),
            ..Default::default()
        };
        apply_snmp_fallback(
            &mut run,
            Err(corelens_discover::snmp::SnmpError::Timeout {
                host: "192.0.2.9".into(),
                timeout: std::time::Duration::from_secs(5),
            }),
            &Quiet,
        );
        run.log
            .push("the device said: login obviously-fake-value refused".into());
        let secrets = vec!["obviously-fake-value".to_string()];
        let dir = tempfile::tempdir().unwrap();
        let conn = crate::db::open(&dir.path().join("log.db")).unwrap();
        conn.execute(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1','P',0,0)",
            [],
        )
        .unwrap();
        cdb::open_run(&conn, "run-1", "p1", "192.0.2.9", false, None, "live").unwrap();
        let kept = dir.path().join("capture");
        persist_device_in(&conn, "run-1", &run, Some(&kept), &secrets).unwrap();
        let file = std::fs::read_to_string(kept.join("192.0.2.9/device-log.txt")).unwrap();
        let stored: String = conn
            .query_row("SELECT log FROM collection_devices", [], |r| r.get(0))
            .unwrap();
        for kept in [&file, &stored] {
            assert!(
                kept.contains("did not answer SNMP within 5s")
                    && kept.contains("check the community or v3 user"),
                "{kept}"
            );
            assert!(!kept.contains("obviously-fake-value"), "{kept}");
            assert!(kept.contains("login [redacted] refused"), "{kept}");
        }
    }
}

/// Write one device's run: the device, its command log and its rows; raw
/// replies to the diagnostic folder when there is one, redacted.
fn persist_device(
    state: &AppState,
    run_id: &str,
    run: &DeviceRun,
    diagnostic: Option<&Path>,
    secrets: &[String],
) -> CmdResult<usize> {
    let guard = state.db.lock().map_err(db_err)?;
    // One transaction for the device: its log and every fact land together
    // or not at all, and thousands of rows are one commit, not thousands.
    let conn = guard.unchecked_transaction().map_err(db_err)?;
    let commands = persist_device_in(&conn, run_id, run, diagnostic, secrets)?;
    conn.commit().map_err(db_err)?;
    Ok(commands)
}

/// The device's own account of a run, beside its replies in a kept
/// diagnostic: whether and why it stopped, its log, and each command's
/// status, time and engine. A device that answered nothing still gets one,
/// so a diagnostic says why its folder is empty. The application's own
/// words keep their sense (`own_words`); what a device sent is redacted
/// like the replies.
fn write_device_log(dir: &Path, run: &DeviceRun, log: &[String], secrets: &[String]) {
    let clean = |t: &str| own_words(t, secrets).replace('\n', " ");
    let mut out = String::new();
    out.push_str(&format!(
        "os: {}\n",
        run.os.as_deref().unwrap_or("not identified")
    ));
    out.push_str(&format!(
        "stopped: {}\n",
        run.failure
            .as_deref()
            .map(clean)
            .unwrap_or_else(|| "no: every planned command was asked".into())
    ));
    if !run.reached_via.is_empty() {
        out.push_str(&format!(
            "reached through: {}\n",
            run.reached_via.join(" > ")
        ));
    }
    out.push_str("\nlog:\n");
    for l in log {
        out.push_str(&format!("  {l}\n"));
    }
    out.push_str("\ncommands: status, milliseconds, engine, command, error\n");
    let mut line = |cmd: &str, o: &corelens_collect::run::CommandOutcome| {
        out.push_str(&format!(
            "  {}\t{}\t{}\t{}\t{}\n",
            o.status,
            o.duration_ms,
            o.engine.as_deref().unwrap_or("-"),
            clean(cmd),
            o.error.as_deref().map(clean).unwrap_or_default()
        ));
        // Where a command that timed out was stuck, and the end of what
        // it sent, its line breaks written as `\n` so it stays one line.
        if let Some(stall) = &o.stall {
            let tail = corelens_discover::support::redact(
                &corelens_collect::scrub::scrub(&stall.tail),
                secrets,
            )
            .trim_end()
            .replace('\n', "\\n");
            out.push_str(&format!(
                "    stalled: {}\n    it ended: {tail}\n",
                clean(&stall.summary())
            ));
        }
    };
    for p in &run.probes {
        line(&p.cmd, &p.outcome);
    }
    for r in &run.results {
        line(&r.step.cmd, &r.outcome);
    }
    let host_dir = dir.join(run.host.replace(['/', '\\', ':'], "-"));
    let _ = std::fs::create_dir_all(&host_dir);
    let path = host_dir.join("device-log.txt");
    if std::fs::write(&path, out).is_ok() {
        crate::db::owner_only(&path);
    }
}

/// `persist_device` on a connection the caller holds, inside whatever
/// transaction it has open.
fn persist_device_in(
    conn: &rusqlite::Connection,
    run_id: &str,
    run: &DeviceRun,
    diagnostic: Option<&Path>,
    secrets: &[String],
) -> CmdResult<usize> {
    let device_id = device_id_of(&run.host);
    let plan = run
        .plan
        .as_ref()
        .map(|p| serde_json::to_value(p).unwrap_or(Value::Null));
    // The device's log is kept and shown, so no secret stays in it: a
    // failure's text can quote what was sent.
    let log: Vec<String> = run.log.iter().map(|l| own_words(l, secrets)).collect();
    if let Some(dir) = diagnostic {
        write_device_log(dir, run, &log, secrets);
    }
    cdb::write_device(
        conn,
        run_id,
        &device_id,
        &run.host,
        run.os.as_deref(),
        run.role.as_deref(),
        &run.caps,
        &run.version_text,
        &run.prompt,
        run.context_kind.as_deref(),
        &run.contexts,
        run.failure.as_deref(),
        &log,
        plan.as_ref(),
    )
    .map_err(db_err)?;
    let mut seq: i64 = 0;
    // Every reply is kept with the run, so the evidence a fact rests on
    // outlives its parsing; and in the diagnostic folder too when one was asked for.
    let keep = |seq: i64, cmd: &str, raw: &str| -> CmdResult<Option<String>> {
        if raw.is_empty() {
            return Ok(None);
        }
        let host = run.host.replace(['/', '\\', ':'], "-");
        let name = format!(
            "{seq:03}-{}.txt",
            cmd.chars()
                .map(|c| if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                })
                .collect::<String>()
                .trim_matches('-')
        );
        let raw_ref = format!("{host}/{name}");
        // Configuration secrets as well as the login's own: a capability probe
        // such as `show run | include ^crypto` carries a pre-shared key line.
        let safe =
            corelens_discover::support::redact(&corelens_collect::scrub::scrub(raw), secrets);
        if let Some(dir) = diagnostic {
            let host_dir = dir.join(&host);
            let _ = std::fs::create_dir_all(&host_dir);
            let path = host_dir.join(&name);
            if std::fs::write(&path, &safe).is_ok() {
                crate::db::owner_only(&path);
            }
        }
        cdb::write_raw(conn, run_id, &raw_ref, &safe).map_err(db_err)?;
        Ok(Some(raw_ref))
    };
    for p in &run.probes {
        seq += 1;
        let raw_ref = keep(seq, &p.cmd, &p.outcome.raw)?;
        let e = cdb::LogEntry {
            device_id: device_id.clone(),
            seq,
            step_id: p.id.clone(),
            cmd: p.cmd.clone(),
            kind: "probe".into(),
            context_kind: None,
            context_name: None,
            gate: String::new(),
            parser: "regex".into(),
            feeds: vec![],
            status: p.outcome.status.clone(),
            duration_ms: p.outcome.duration_ms as i64,
            rows: p.flags_set.len() as i64,
            raw_ref,
            error: p.outcome.error.clone(),
            verified: None,
            shadow: None,
            shadow_detail: None,
            engine: None,
            ran_at: (p.outcome.finished_ms > 0).then_some(p.outcome.finished_ms as i64),
        };
        cdb::write_log(conn, run_id, &device_id, seq, &e).map_err(db_err)?;
    }
    let mut commands = 0;
    // Every command's rows, kept once all have answered: what one
    // command's rows complete in another's is joined first.
    let mut stored: Vec<(cdb::Source, corelens_collect::tables::Normalised)> = Vec::new();
    for r in &run.results {
        seq += 1;
        commands += 1;
        let raw_ref = keep(seq, &r.step.cmd, &r.outcome.raw)?;
        let rows = if r.outcome.status == "ok" {
            corelens_collect::tables::rows_of(&r.step.parser, &r.outcome)
        } else {
            Vec::new()
        };
        let e = cdb::LogEntry {
            device_id: device_id.clone(),
            seq,
            step_id: r.step.id.clone(),
            cmd: r.step.cmd.clone(),
            kind: "command".into(),
            context_kind: r.step.context.as_ref().map(|c| c.0.clone()),
            context_name: r.step.context.as_ref().map(|c| c.1.clone()),
            gate: r.step.gate.clone(),
            parser: r.step.parser.clone(),
            feeds: r.step.feeds.clone(),
            status: r.outcome.status.clone(),
            duration_ms: r.outcome.duration_ms as i64,
            rows: rows.len() as i64,
            raw_ref,
            // A parse error quotes the line it stopped on, and the shadow
            // detail a value: configuration secrets are scrubbed and every
            // known secret replaced. The sentence itself is the
            // application's, and keeps its words.
            error: r.outcome.error.as_deref().map(|e| own_words(e, secrets)),
            verified: Some(format!("{:?}", r.step.verified).to_lowercase()),
            shadow: r.outcome.shadow.as_ref().map(|s| s.verdict.clone()),
            shadow_detail: r
                .outcome
                .shadow
                .as_ref()
                .and_then(|s| s.detail.as_deref().map(|d| own_words(d, secrets))),
            engine: r.outcome.engine.clone(),
            ran_at: (r.outcome.finished_ms > 0).then_some(r.outcome.finished_ms as i64),
        };
        cdb::write_log(conn, run_id, &device_id, seq, &e).map_err(db_err)?;
        let source = cdb::Source {
            step_id: &r.step.id,
            seq,
            ran_at: e.ran_at,
        };
        stored.extend(
            corelens_collect::tables::rows_for_step(&r.step, &rows)
                .into_iter()
                .map(|n| (source, n)),
        );
    }
    corelens_collect::tables::across_commands(&mut stored, |s| s.step_id);
    for (source, n) in &stored {
        cdb::write_row(conn, run_id, &device_id, *source, n).map_err(db_err)?;
    }
    Ok(commands)
}

/// A finished collection run written from device runs already in hand
/// (`corelens_collect::reply::device_run_from_replies` over a simulated
/// network's replies), the way a collection writes one: the run, each
/// device with its capabilities, its command log, its rows with the line
/// and the time each rests on, then the topology and its links. Tests that
/// need a run in the database get one with no sidecar and no device.
#[cfg(test)]
pub(crate) fn write_offline_run(
    conn: &rusqlite::Connection,
    project_id: &str,
    devices: &[DeviceRun],
) -> CmdResult<String> {
    static RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let run_id = format!(
        "col-offline-{}-{}",
        crate::db::now_ms(),
        RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let seed = devices
        .iter()
        .map(|d| d.host.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    cdb::open_run(conn, &run_id, project_id, &seed, false, None, "import").map_err(db_err)?;
    for d in devices {
        persist_device_in(conn, &run_id, d, None, &[])?;
    }
    cdb::finish_run(conn, &run_id, "finished").map_err(db_err)?;
    store_topology(conn, &run_id, None)?;
    Ok(run_id)
}

fn split_targets(text: &str) -> Vec<String> {
    let mut out: Vec<String> = text
        .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    out.dedup();
    out
}

/// The ranges among a run's targets, each once, held to what the classic
/// crawler takes as a range seed: up to a /20. One larger, or one that is
/// no range, refuses the run with the reason, before anything is dialled.
fn target_ranges(targets: &[String]) -> Result<Vec<corelens_probe::sweep::Cidr>, String> {
    use corelens_discover::seeds::{parse_seeds, Seed};
    let named: Vec<&str> = targets
        .iter()
        .map(String::as_str)
        .filter(|t| t.contains('/'))
        .collect();
    let (seeds, skipped) = parse_seeds(&named.join(" "));
    if let Some(s) = skipped.first() {
        return Err(format!("{}: {}.", s.seed, s.reason));
    }
    let mut out: Vec<corelens_probe::sweep::Cidr> = Vec::new();
    for seed in seeds {
        if let Seed::Range(c) = seed {
            if !out
                .iter()
                .any(|o| o.network() == c.network() && o.prefix() == c.prefix())
            {
                out.push(c);
            }
        }
    }
    Ok(out)
}

/// The key a range's sweep is reported under.
fn range_key(text: &str) -> Option<String> {
    corelens_probe::sweep::parse_cidr(text.trim())
        .ok()
        .map(|c| format!("{}/{}", c.network(), c.prefix()))
}

/// What a run dials from its targets: the addresses named singly, in
/// the order named, and after them what answered on the login port in the
/// ranges among them, each address once and none that is also named. The
/// answers wait until the named targets and what they lead to are done,
/// so that what those devices own and describe is known before an answer
/// is dialled.
fn seeds_and_range_answers(
    targets: &[String],
    scans: &[corelens_discover::subnetscan::SubnetScan],
) -> (Vec<String>, Vec<String>) {
    let mut named: Vec<String> = Vec::new();
    for t in targets.iter().filter(|t| !t.contains('/')) {
        if !named.contains(t) {
            named.push(t.clone());
        }
    }
    let mut answers: Vec<String> = Vec::new();
    for t in targets.iter().filter(|t| t.contains('/')) {
        let found = range_key(t)
            .and_then(|key| scans.iter().find(|s| s.subnet == key))
            .map(|s| s.answered.clone())
            .unwrap_or_default();
        for a in found {
            if !named.contains(&a) && !answers.contains(&a) {
                answers.push(a);
            }
        }
    }
    (named, answers)
}

/// The MAC this machine's own neighbour table has for each address a
/// sweep reached, as (MAC, address): the sweep's connection made the
/// entry, and it is there only for an address on this machine's segment.
/// Two answers with one MAC are one device, known before either is dialled.
async fn macs_of_swept(answered: &[String]) -> Vec<(String, String)> {
    let table = tokio::task::spawn_blocking(corelens_probe::neighbour::read_table)
        .await
        .unwrap_or_default();
    answered
        .iter()
        .filter_map(|a| {
            let ip = a.parse::<std::net::Ipv4Addr>().ok()?;
            Some((table.mac_for(&ip)?.to_string(), a.clone()))
        })
        .collect()
}

/// One sweep per login port, as one per range: what answered on any of
/// the ports, in address order, each address once.
fn merge_scans(
    each: Vec<Vec<corelens_discover::subnetscan::SubnetScan>>,
) -> Vec<corelens_discover::subnetscan::SubnetScan> {
    let mut out: Vec<corelens_discover::subnetscan::SubnetScan> = Vec::new();
    for scan in each.into_iter().flatten() {
        match out.iter_mut().find(|s| s.subnet == scan.subnet) {
            Some(s) => {
                s.tried = s.tried.max(scan.tried);
                for a in scan.answered {
                    if !s.answered.contains(&a) {
                        s.answered.push(a);
                    }
                }
            }
            None => out.push(scan),
        }
    }
    for s in &mut out {
        s.answered
            .sort_by_key(|a| a.parse::<std::net::Ipv4Addr>().map(u32::from).ok());
    }
    out
}

/// Hop 0 of a run's topology: the seeds as typed, a range standing for
/// the devices collected inside it.
fn seed_hosts(seed: &str, collected: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in split_targets(seed) {
        if !t.contains('/') {
            out.push(t);
            continue;
        }
        let Ok(c) = corelens_probe::sweep::parse_cidr(&t) else {
            continue;
        };
        for host in collected {
            if host
                .parse::<std::net::Ipv4Addr>()
                .is_ok_and(|ip| c.contains(ip))
                && !out.contains(host)
            {
                out.push(host.clone());
            }
        }
    }
    out
}

// -------------------------------------------------------------- commands

/// How many devices a collection runs at once, each on a sidecar of its own,
/// unless the run asks for another number. A crawl's devices are mostly
/// waiting on the network, so a few at once shortens a run several times
/// without loading the machine.
const COLLECT_AT_ONCE: usize = 4;

/// The most devices at once while any OS goes through the Python sidecar:
/// each device in flight is a Python process of its own.
const AT_ONCE_SIDECAR: usize = 8;

/// The most devices at once when every OS goes through the Rust session
/// engine, which starts no process: the classic crawler's own limit.
const AT_ONCE_RUST: usize = 32;

/// The devices a run collects at once: the number it asked for, or four,
/// held between one and its engines' limit. A run that compares the
/// engines (`compared`) starts a sidecar in every slot for the second
/// session, so it is held to the sidecar's limit whatever the OSes are on.
fn at_once_for(asked: Option<usize>, every_os_rust: bool, compared: bool) -> usize {
    let most = if every_os_rust && !compared {
        AT_ONCE_RUST
    } else {
        AT_ONCE_SIDECAR
    };
    asked.unwrap_or(COLLECT_AT_ONCE).clamp(1, most)
}

/// One device to collect, chosen by the coordinator with everything the
/// run knew about it then.
struct CollectJob {
    host: String,
    hop: u32,
    device_id: String,
    target: Target,
    logins: Vec<Offered>,
    /// Where among `logins` the one this device accepted last time is,
    /// when it is one of them.
    remembered_at: Option<usize>,
    known: Said,
    /// How it came into the queue: named, swept or followed.
    origin: Origin,
    /// What was collected by then says it is a device this run logs in to.
    identified: bool,
    /// The device, and the devices its session goes through, held while
    /// it is collected.
    hold: corelens_collect::follow::Hold,
}

/// A device collected, or left when the run was stopped.
struct Collected {
    job: CollectJob,
    /// `None` when Stop ended it.
    run: Option<DeviceRun>,
    /// Its sidecar could not be started again.
    lost: bool,
}

/// The one place a collection's next device is chosen and each finished one
/// is taken in: the frontier, what neighbours said, the hop chains, the
/// counts and the events, as the loop held them when it ran one device at a time.
struct Collecting<'a> {
    frontier: corelens_collect::follow::Frontier,
    found_by: std::collections::HashMap<String, String>,
    said: std::collections::HashMap<String, Said>,
    reached:
        std::collections::HashMap<String, (Vec<corelens_collect::run::ViaHop>, Option<String>)>,
    devices: usize,
    failed: usize,
    flying: usize,
    /// The devices a session is on now: none gets a second.
    in_flight: corelens_collect::follow::InFlight,
    /// How many devices are collected at once, for the progress line.
    at_once: usize,
    cancelled: bool,
    /// The sidecar could not be started again: why, and the run ends failed.
    lost: Option<String>,
    token: &'a tokio_util::sync::CancellationToken,
    progress: &'a crate::jobs::Progress,
    send: SendEvent<'a>,
    state: &'a AppState,
    run_id: &'a str,
    rules: &'a [Rule],
    auth: &'a Auth,
    more_logins: &'a [Auth],
    /// The run's own logins that are saved ones, by id.
    saved: &'a [(String, Auth)],
    /// Which saved login each host accepted last time.
    accepted: &'a crate::vault_commands::AcceptedLogins,
    host_keys: &'a std::sync::Arc<std::sync::Mutex<corelens_discover::hostkeys::HostKeyStore>>,
    /// The jump server the devices it reaches are collected through.
    jump: Option<&'a JumpServer>,
    hop_through: bool,
    following: bool,
    port: u16,
    os_hint: &'a Option<String>,
    role_override: &'a Option<String>,
    transport: corelens_collect::run::Transport,
    diagnostic: Option<&'a Path>,
    secrets: &'a [String],
}

impl corelens_collect::pool::Coordinator for Collecting<'_> {
    type Job = CollectJob;
    type Done = Collected;

    fn next(&mut self) -> corelens_collect::pool::Next<CollectJob> {
        use corelens_collect::pool::Next;
        if self.token.is_cancelled() {
            self.cancelled = true;
            return Next::Stop;
        }
        // The first device in the queue with no session on it or on a device
        // it would go through; when every one waiting has, a device in
        // flight finishing frees one.
        let (in_flight, said, found_by, reached, hop_through) = (
            &self.in_flight,
            &self.said,
            &self.found_by,
            &self.reached,
            self.hop_through,
        );
        // While the jump server's key is not known, a device that may go
        // through it waits for the one session already doing so.
        let jump_unknown = self.jump.filter(|j| j.key_unknown(self.host_keys));
        let Some((host, hop)) = self.frontier.next_device_where(|h, same_device| {
            let mut via = via_hosts(hop_through, found_by, reached, h);
            if let Some(j) = jump_unknown.filter(|j| {
                j.reach.covers(h)
                    || found_by
                        .get(h)
                        .and_then(|parent| reached.get(parent))
                        .is_some_and(|(chain, _)| chain.first().is_some_and(|v| v.is_jump_server()))
            }) {
                via.push(j.hold_key());
            }
            // Another address of a device with a session on it waits: one
            // MAC answers for both, so it is the same device.
            in_flight.is_free(
                &corelens_collect::follow::InFlight::hold_for(
                    h,
                    said.get(h).and_then(|s| s.name.as_deref()),
                    &via,
                )
                .with_addresses(same_device),
            )
        }) else {
            return Next::Wait;
        };
        let total = (self.devices + self.flying + 1 + self.frontier.waiting()) as u64;
        self.progress.set(
            format!("Collecting {host}, {} at once", self.at_once),
            self.devices as u64,
            Some(total),
        );
        let device_id = device_id_of(&host);
        (self.send)(CollectionEvent::Device {
            run_id: self.run_id.to_string(),
            device_id: device_id.clone(),
            host: host.clone(),
            phase: "connecting".into(),
            name: self.said.get(&host).and_then(|s| s.name.clone()),
        });
        let known_host_key = self
            .host_keys
            .lock()
            .ok()
            .and_then(|k| k.known(&host, self.port));
        // The logins this device is offered, in order: those its
        // saved-login rules name, the most specific first, then the
        // run's. A rule keeps a login that would be refused off a device
        // that locks an account for it. The login the device accepted
        // last time goes ahead of all but the device's own: the ones it
        // refused then are not sent to it again before the one it takes.
        // Decided here, above the session engines, so both get one order.
        let known = self.said.get(&host).cloned().unwrap_or_default();
        let remembered = self.accepted.of(&host, known.name.as_deref());
        let (logins, remembered_at) = logins_remembering(
            self.rules,
            &known,
            &host,
            self.auth,
            self.more_logins,
            self.saved,
            remembered.as_deref(),
        );
        let Some(first_login) = logins.first() else {
            return Next::Stop;
        };
        // Through the device that found it, the way that device was reached
        // plus one hop spelled for its platform; a parent with no ssh client
        // (a controller) or none known leaves it to be reached directly.
        // Built only where `via_hosts` (what the device was held by just
        // above) names a chain, so a session never goes through a device
        // that was not held for it.
        let via = if !via_hosts(self.hop_through, &self.found_by, &self.reached, &host).is_empty() {
            self.found_by
                .get(&host)
                .and_then(|parent| {
                    let (chain, os) = self.reached.get(parent)?;
                    let hop_command = corelens_collect::run::hop_command(
                        os.as_deref()?,
                        &first_login.auth.username,
                        &host,
                    )?;
                    let mut via = chain.clone();
                    via.push(corelens_collect::run::ViaHop {
                        host: parent.clone(),
                        port: self.port,
                        known_host_key: self
                            .host_keys
                            .lock()
                            .ok()
                            .and_then(|k| k.known(parent, self.port)),
                        hop_command,
                        jump_login: None,
                    });
                    Some(via)
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        // A device the jump server reaches, and not through a device
        // found from here, goes through the jump server's tunnel. A chain
        // that starts at the jump server takes the key remembered for it now.
        let mut via = match self
            .jump
            .filter(|j| via.is_empty() && j.reach.covers(&host))
        {
            Some(j) => vec![j.hop(self.host_keys)],
            None => via,
        };
        if let (Some(first), Some(j)) = (via.first_mut(), self.jump) {
            if first.is_jump_server() {
                *first = j.hop(self.host_keys);
            }
        }
        // The hint and the role override are for the targets the person
        // named: a neighbour that was followed and an address that answered
        // a sweep are identified by what they say themselves.
        let origin = self.frontier.origin_of(&host);
        let target = Target {
            host: host.clone(),
            port: self.port,
            os_hint: for_named(origin, self.os_hint),
            role_override: for_named(origin, self.role_override),
            known_host_key,
            transport: self.transport,
            via,
        };
        let hold = self.in_flight.take(
            corelens_collect::follow::InFlight::hold_for(
                &host,
                known.name.as_deref(),
                &held_via(&target.via),
            )
            .with_addresses(&self.frontier.aliases_of(&host)),
        );
        let identified = self.frontier.known_to_be_logged_into(&host);
        self.flying += 1;
        Next::Job(CollectJob {
            host,
            hop,
            device_id,
            target,
            logins,
            remembered_at,
            known,
            origin,
            identified,
            hold,
        })
    }

    fn done(&mut self, done: Collected) -> bool {
        self.flying -= 1;
        self.in_flight.release(&done.job.hold);
        let Collected { job, run, lost } = done;
        let Some(mut run) = run else {
            self.cancelled = true;
            return false;
        };
        let host = &job.host;
        if lost {
            // A sidecar that cannot be started again ends the run, not every device after it.
            self.lost = Some(
                run.log
                    .last()
                    .cloned()
                    .unwrap_or_else(|| "the sidecar could not be started".into()),
            );
            let _ = persist_device(self.state, self.run_id, &run, self.diagnostic, self.secrets);
            return false;
        }
        if let (true, Some(key)) = (run.host_key_first_seen, run.host_key.clone()) {
            if let Ok(mut k) = self.host_keys.lock() {
                k.remember(host, self.port, &key);
            }
            crate::discovery::persist_host_keys_to(self.state, self.host_keys);
            run.log.push(format!(
                "host key seen for the first time and now remembered: {key}"
            ));
        }
        if let (true, Some(key), Some(jump)) = (
            run.jump_host_key_first_seen,
            run.jump_host_key.clone(),
            job.target.via.first().filter(|v| v.is_jump_server()),
        ) {
            match remember_jump_key(self.host_keys, jump, &key) {
                Ok(true) => {
                    crate::discovery::persist_host_keys_to(self.state, self.host_keys);
                    run.log.push(format!(
                        "the jump server {}'s host key seen for the first time and now remembered: {key}",
                        jump.host
                    ));
                }
                Ok(false) => {}
                Err(remembered) => run.log.push(format!(
                    "warning: the jump server {} showed this session the host key {key}, but another session was shown {remembered}, which is the one kept",
                    jump.host
                )),
            }
        }
        let commands =
            match persist_device(self.state, self.run_id, &run, self.diagnostic, self.secrets) {
                Ok(n) => n,
                Err(e) => {
                    // A device that could not be stored is a failed device, and says so.
                    run.failure.get_or_insert_with(|| "store".into());
                    run.log.push(format!("the device could not be stored: {e}"));
                    0
                }
            };
        // What the device owns and what it says of others is heard whether
        // or not its neighbours are followed: a sweep's answers are judged
        // by it, and no device is opened again on another of its addresses.
        let found = corelens_collect::follow::found_of_run(&run);
        if !self.following {
            self.frontier.learn_known(&found);
        }
        if self.following {
            // Neighbours with no address to reach them on are listed, not dropped.
            let resolved = self.frontier.learn_found(job.hop, &found);
            for (address, what) in found
                .said
                .iter()
                .chain(resolved.iter().map(|(a, w)| (a, w)))
            {
                self.said
                    .entry(address.clone())
                    .or_insert_with(|| what.clone());
            }
            if self.hop_through && run.failure.is_none() {
                // Reached through the chain only if the hop landed; a
                // fallback to a direct session is a direct device.
                let chain = if run.reached_via.is_empty() {
                    Vec::new()
                } else {
                    job.target.via.clone()
                };
                self.reached.insert(host.clone(), (chain, run.os.clone()));
                for next in &found.next {
                    self.found_by
                        .entry(next.clone())
                        .or_insert_with(|| host.clone());
                }
            }
        }
        self.devices += 1;
        if run.failure.is_some() {
            self.failed += 1;
        }
        let name = watched_name(&run.prompt, self.said.get(host.as_str()));
        (self.send)(CollectionEvent::DeviceDone {
            run_id: self.run_id.to_string(),
            device_id: job.device_id.clone(),
            host: host.clone(),
            os: run.os.clone(),
            failure: run.failure.clone(),
            commands,
            name,
        });
        true
    }
}

/// What a device is called, for whoever watches the run: the name in its
/// own prompt where a session opened, else what a neighbour called it. The
/// run's tables may name it better once they are read; this is for the
/// meantime.
fn watched_name(prompt: &str, said: Option<&corelens_collect::follow::Said>) -> Option<String> {
    corelens_topology::identity::prompt_name(prompt).or_else(|| said.and_then(|s| s.name.clone()))
}

/// A run's OS hint or role override, for a target the person named and
/// for nothing else.
fn for_named(origin: Origin, value: &Option<String>) -> Option<String> {
    (origin == Origin::Named).then(|| value.clone()).flatten()
}

/// The devices a session to `host` would go through, as `Collecting::next`
/// builds its chain: through the device that found it, the way that device
/// was reached, where hopping is on and that device has an ssh client.
fn via_hosts(
    hop_through: bool,
    found_by: &std::collections::HashMap<String, String>,
    reached: &std::collections::HashMap<
        String,
        (Vec<corelens_collect::run::ViaHop>, Option<String>),
    >,
    host: &str,
) -> Vec<String> {
    if !hop_through {
        return Vec::new();
    }
    let Some(parent) = found_by.get(host) else {
        return Vec::new();
    };
    let Some((chain, Some(os))) = reached.get(parent) else {
        return Vec::new();
    };
    if corelens_collect::run::hop_dialect_for_os(os).is_none() {
        return Vec::new();
    }
    let mut hosts = typed_on(chain);
    hosts.push(parent.clone());
    hosts
}

/// The devices typed on in `via`, each of which takes one session at a time.
fn typed_on(via: &[corelens_collect::run::ViaHop]) -> Vec<String> {
    via.iter()
        .filter(|v| !v.is_jump_server())
        .map(|v| v.host.clone())
        .collect()
}

/// The devices a session through `via` holds while it runs: each device
/// typed on, which takes one session at a time. A jump server carries a
/// tunnel for every device behind it at once, so it is held only while
/// Corelens has no key for it: the one session that takes its key on first
/// sight runs alone, and every later one checks the jump server against it.
fn held_via(via: &[corelens_collect::run::ViaHop]) -> Vec<String> {
    let mut held = typed_on(via);
    held.extend(
        via.iter()
            .filter(|v| v.is_jump_server() && v.known_host_key.is_none())
            .map(|v| jump_hold_key(&v.host, v.port)),
    );
    held
}

/// A later login's run, `again`, keeps the jump server's key an earlier
/// login's session took on first sight as still the run's to remember:
/// the later session was given that key to check against, so it did not
/// see it for the first time itself.
fn carry_jump_key(earlier: &DeviceRun, again: &mut DeviceRun) {
    if earlier.jump_host_key_first_seen && !again.jump_host_key_first_seen {
        again.jump_host_key_first_seen = true;
        if again.jump_host_key.is_none() {
            again.jump_host_key = earlier.jump_host_key.clone();
        }
    }
}

/// What a session holds of a jump server whose key is not known yet: apart
/// from the address it holds as a device, should it be one of the run's.
fn jump_hold_key(host: &str, port: u16) -> String {
    format!("jump server {host}:{port}")
}

/// The jump server's key a session was shown when Corelens had none for
/// it, remembered: `Ok(true)` when it is new, `Ok(false)` when the store
/// already holds that key, and the key the store holds when it holds
/// another, which is kept and never overwritten.
fn remember_jump_key(
    host_keys: &std::sync::Mutex<corelens_discover::hostkeys::HostKeyStore>,
    jump: &corelens_collect::run::ViaHop,
    key: &str,
) -> Result<bool, String> {
    use corelens_discover::hostkeys::HostKeyVerdict;
    let Ok(mut k) = host_keys.lock() else {
        return Ok(false);
    };
    match k.check(&jump.host, jump.port, key) {
        HostKeyVerdict::New => {
            k.remember(&jump.host, jump.port, key);
            Ok(true)
        }
        HostKeyVerdict::Known => Ok(false),
        HostKeyVerdict::Changed { remembered } => Err(remembered),
    }
}

/// Everything a collection needs once it has been checked and its run
/// opened: what `start_collection` hands to `run_collection`.
struct RunPlan {
    targets: Vec<String>,
    limits: corelens_collect::follow::Limits,
    scan_subnets: Vec<corelens_probe::sweep::Cidr>,
    port: u16,
    os_hint: Option<String>,
    role_override: Option<String>,
    transport: corelens_collect::run::Transport,
    hop_through: bool,
    following: bool,
    rules: Vec<Rule>,
    auth: Auth,
    more_logins: Vec<Auth>,
    /// The run's own logins that are saved ones, by id: the first when it
    /// was picked and not typed, and the project's others.
    saved: Vec<(String, Auth)>,
    api_login: Option<corelens_collect::api::ApiLogin>,
    fmc_host: Option<String>,
    snmp_auth: Option<corelens_discover::snmp::SnmpAuth>,
    /// The jump server devices are reached through, if the run has one.
    jump: Option<JumpServer>,
    catalogs: Vec<Catalog>,
    options: RunOptions,
    /// How many devices at once the run asked for; `at_once_for` holds it
    /// to the engines' limit.
    at_once: Option<usize>,
    /// Where the sidecar is, or why a run that needs none goes without it.
    location: corelens_collect::engine::SidecarAt,
    /// Which engine each OS's sessions go through.
    engines: corelens_collect::engine::Choice,
    /// The one engine the run asked for, for every device, if it did.
    engine_override: Option<corelens_collect::engine::Kind>,
    /// With the two engines compared on this run, the key its locators
    /// are hashed with and what the key was made from.
    session_shadow: Option<(corelens_collect::shadow::ShadowKey, &'static str)>,
    host_keys: std::sync::Arc<std::sync::Mutex<corelens_discover::hostkeys::HostKeyStore>>,
    diagnostic: Option<PathBuf>,
    secrets: Vec<String>,
    run_id: String,
    project_id: String,
    token: tokio_util::sync::CancellationToken,
    progress: crate::jobs::Progress,
    /// The run's login as its ledger records name it.
    login: Value,
    /// The assistant's proposal this is the run of, where it is one.
    asked: Option<crate::device_ledger::Asked>,
}

/// How a run ended, for its ledger record.
struct RunEnded {
    status: &'static str,
    devices: usize,
    failed: usize,
}

/// A collection run, recorded in the ledger before its first device is
/// contacted and again when it ends. A run that cannot be recorded fails
/// before anything is dialled.
async fn run_collection(plan: RunPlan, state: &AppState, send: SendEvent<'_>) {
    let (project, run_id, typed, asked) = (
        plan.project_id.clone(),
        plan.run_id.clone(),
        plan.secrets.clone(),
        plan.asked.clone(),
    );
    let body = serde_json::json!({
        "run": run_id,
        "targets": plan.targets,
        "login": plan.login,
        "otherLogins": plan.more_logins.len(),
        "loginRules": plan.rules.len(),
        "api": plan.api_login.is_some(),
        "snmpFallback": plan.snmp_auth.is_some(),
        "following": plan.following,
        "scanSubnets": plan.scan_subnets.len(),
        // Ranges among the targets, swept for the login port first.
        "targetRanges": target_ranges(&plan.targets).map_or(0, |r| r.len()),
        "planOnly": plan.options.plan_only,
        // Every device logged in to a second time, by the other engine.
        "sessionShadow": plan.session_shadow.is_some(),
        // Whose engines the run used: Settings', or the one it asked for
        // every device; and whether any OS went through the Rust engine.
        "sessionEngines": plan.engine_override.map_or("settings", |k| k.name()),
        "anyRust": plan.engines.any_rust(),
        // How the run was paced: devices at once, one login at a time for a
        // push factor, each device's time and the retries of a silent port.
        "atOnce": at_once_for(
            plan.at_once,
            plan.engines.every(),
            plan.session_shadow.is_some(),
        ),
        "secondFactor": plan.options.login_gate.is_some(),
        "deviceBudgetSecs": plan.options.device_budget.map(|b| b.as_secs()),
        "retries": plan.options.retries,
        // Logins and commands that timed out tried again, and the gaps kept.
        "sessionRetries": plan.options.session_retries,
        "loginGapSecs": plan.options.pace.login_gap.as_secs(),
        "jumpGapSecs": plan.options.pace.jump_gap.as_secs(),
        "commandPauseMs": plan.options.pace.command_pause.as_millis() as u64,
        // The jump server devices were reached through, by address only.
        "jumpServer": plan.jump.as_ref().map(|j| format!("{}:{}", j.host, j.port)),
    });
    if let Err(e) = crate::device_ledger::started_for(
        state,
        Some(&project),
        crate::device_ledger::COLLECTION_STARTED,
        body,
        &typed,
        asked.as_ref(),
    ) {
        if let Ok(conn) = state.db.lock() {
            let _ = cdb::finish_run(&conn, &run_id, "failed");
        }
        send(CollectionEvent::Failed { run_id, error: e });
        return;
    }
    let ended = collect(plan, state, send).await;
    let body = serde_json::json!({ "run": run_id, "status": ended.status, "devices": ended.devices, "failed": ended.failed });
    crate::device_ledger::ended_for(
        state,
        Some(&project),
        crate::device_ledger::COLLECTION_ENDED,
        body,
        &typed,
        asked.as_ref(),
    );
}

/// A collection run, from its first sidecar to its last event: the
/// devices collected a few at a time, followed, persisted, and the run
/// finished. Its events go to `send`.
async fn collect(plan: RunPlan, state: &AppState, send: SendEvent<'_>) -> RunEnded {
    let RunPlan {
        targets,
        limits,
        scan_subnets,
        port,
        os_hint,
        role_override,
        transport,
        hop_through,
        following,
        rules,
        auth,
        more_logins,
        saved,
        api_login,
        fmc_host,
        snmp_auth,
        jump,
        catalogs,
        options,
        at_once,
        location,
        engines,
        engine_override: _,
        session_shadow,
        host_keys,
        diagnostic,
        secrets,
        run_id: run_id2,
        project_id: project_id2,
        token,
        progress,
        login: _,
        asked: _,
    } = plan;
    // Each OS on its engine: the sidecar, unless its catalog, a choice in
    // Settings (with the switch on), CORELENS_SESSION_ENGINE=rust or the
    // run's own engine for every device moved it.
    let location = corelens_collect::engine::EngineLocation::with_choice(location, engines);
    // Which saved login each host of the project accepted last time,
    // whichever job found it; this run notes what each accepts now.
    let accepted = crate::vault_commands::AcceptedLogins::load(state, &project_id2);
    // And which of them agreed on none of the newer SSH algorithms: each
    // is offered the older ones on its first connection, and a device this
    // run finds to need them is not refused again for its next session.
    let options = RunOptions {
        older_ssh_needed: corelens_collect::run::OlderSshNeeded::from_earlier_runs(
            accepted.older_ssh_hosts(),
        ),
        ..options
    };
    // The ranges among the targets, checked again as `start_collection`
    // checked them; a run that cannot use them dials nothing.
    let ranges = match target_ranges(&targets) {
        Ok(r) => r,
        Err(e) => {
            if let Ok(conn) = state.db.lock() {
                let _ = cdb::finish_run(&conn, &run_id2, "failed");
            }
            send(CollectionEvent::Failed {
                run_id: run_id2.clone(),
                error: e,
            });
            return RunEnded {
                status: "failed",
                devices: 0,
                failed: 0,
            };
        }
    };
    // Started here so a wrong interpreter fails the run at once;
    // after that the slot replaces a sidecar that stops answering.
    let first = match location.start().await {
        Ok(s) => s,
        Err(e) => {
            if let Ok(conn) = state.db.lock() {
                let _ = cdb::finish_run(&conn, &run_id2, "failed");
            }
            send(CollectionEvent::Failed {
                run_id: run_id2.clone(),
                error: e,
            });
            return RunEnded {
                status: "failed",
                devices: 0,
                failed: 0,
            };
        }
    };
    // A range among the targets is swept for the login port before the
    // first device is dialled. What answers is queued at hop 0 once the
    // targets named singly, and what they lead to, are done. A range is
    // named, so the subnet limit does not hold its answers back, as it
    // does not hold back an address named; what a collected device owns or
    // describes as a kind not logged in to is still not dialled.
    let (targets, range_answers) = if ranges.is_empty() {
        (targets, Vec::new())
    } else {
        // The ports its devices are logged in on: telnet's alone, for a
        // run over telnet, and SSH's and telnet's when telnet follows SSH.
        let ports = transport.login_ports(port);
        progress.set(
            format!(
                "Sweeping the targets' ranges for port {}",
                ports
                    .iter()
                    .map(u16::to_string)
                    .collect::<Vec<_>>()
                    .join(" and ")
            ),
            0,
            None,
        );
        let mut each = Vec::new();
        for p in &ports {
            each.push(
                corelens_discover::subnetscan::sweep_login_port(
                    &ranges,
                    *p,
                    corelens_discover::subnetscan::SCAN_TIMEOUT,
                    &token,
                )
                .await,
            );
        }
        let scans = merge_scans(each);
        for scan in &scans {
            send(CollectionEvent::Scanned {
                run_id: run_id2.clone(),
                subnet: scan.subnet.clone(),
                tried: scan.tried,
                answered: scan.answered.len(),
            });
        }
        seeds_and_range_answers(&targets, &scans)
    };
    let mut range_answers = (!range_answers.is_empty()).then_some(range_answers);
    let at_once = at_once_for(at_once, location.is_rust(), session_shadow.is_some());
    let mut slots = vec![corelens_collect::collector::EngineSlot::started(
        location.clone(),
        first,
    )];
    slots.extend(
        (1..at_once).map(|_| corelens_collect::collector::EngineSlot::new(location.clone())),
    );
    let mut run = Collecting {
        frontier: corelens_collect::follow::Frontier::new(&targets, limits),
        found_by: Default::default(),
        said: Default::default(),
        reached: Default::default(),
        devices: 0,
        failed: 0,
        flying: 0,
        in_flight: Default::default(),
        at_once,
        cancelled: false,
        lost: None,
        token: &token,
        progress: &progress,
        send,
        state,
        run_id: &run_id2,
        rules: &rules,
        auth: &auth,
        more_logins: &more_logins,
        saved: &saved,
        accepted: &accepted,
        host_keys: &host_keys,
        jump: jump.as_ref(),
        hop_through,
        following,
        port,
        os_hint: &os_hint,
        role_override: &role_override,
        transport,
        diagnostic: diagnostic.as_deref(),
        secrets: &secrets,
    };
    // The ticked subnets are swept while the neighbours are
    // collected; what answered is queued once the neighbours run out.
    // A public address among the answers is listed as not visited and
    // never dialled: no login goes to one that was not named as a target,
    // singly or inside a range among the targets.
    let mut sweep: Option<tokio::task::JoinHandle<Vec<corelens_discover::subnetscan::SubnetScan>>> =
        (!scan_subnets.is_empty()).then(|| {
            let token = token.clone();
            let subnets = scan_subnets.clone();
            tokio::spawn(async move {
                corelens_discover::subnetscan::sweep_login_port(
                    &subnets,
                    port,
                    corelens_discover::subnetscan::SCAN_TIMEOUT,
                    &token,
                )
                .await
            })
        });
    // One device on one sidecar: its logins tried in turn, then SNMP and
    // REST. Several run at once, each on a slot of its own.
    // Each login's use is the run's project's, whatever is open by then.
    let project = project_id2.as_str();
    let visit = |job: CollectJob, mut slot: corelens_collect::collector::EngineSlot| {
        let (
            catalogs,
            options,
            token,
            run_id2,
            rules,
            snmp_auth,
            api_login,
            fmc_host,
            host_keys,
            session_shadow,
            login_memory,
        ) = (
            &catalogs,
            &options,
            &token,
            &run_id2,
            &rules,
            &snmp_auth,
            &api_login,
            &fmc_host,
            &host_keys,
            &session_shadow,
            &accepted,
        );
        async move {
            let host = job.host.clone();
            let host = &host;
            let sink = Emit {
                send,
                run_id: run_id2.clone(),
                device_id: job.device_id.clone(),
                host: host.clone(),
            };
            // A neighbour that was only followed is dialled once: the
            // retries are for what was named, what answered a sweep and
            // what an earlier run collected.
            let asked = options;
            let own_options = RunOptions {
                retries: retries_for(
                    asked.retries,
                    job.origin,
                    asked.remembered_os.contains_key(host),
                ),
                ..asked.clone()
            };
            let options = &own_options;
            // The device's time runs from here, its logins tried in turn included.
            let started = tokio::time::Instant::now();
            let first_login = &job.logins[0];
            if let Some(id) = &first_login.rule {
                crate::vault_commands::note_use(
                    state,
                    Some(project),
                    id,
                    "Collection (saved-login rule)",
                    host,
                );
            }
            // Stop ends the device in progress at once.
            let Some(mut run) = slot
                .collect(
                    catalogs,
                    &job.target,
                    &first_login.auth,
                    options,
                    &sink,
                    token,
                )
                .await
            else {
                return (
                    slot,
                    Collected {
                        job,
                        run: None,
                        lost: false,
                    },
                );
            };
            if asked.retries > options.retries && run.failure.as_deref() == Some("timeout") {
                run.log.push(
                    "a neighbour that was followed is dialled once; a silent port is dialled again only for a target, a sweep's answer or a device collected before"
                        .into(),
                );
            }
            // The login the device accepted, by its place in the list.
            let mut used = 0usize;
            // A login the device refused is tried again with
            // the next login — its other rules', the run's, the project's
            // other saved logins, then the typed second — each distinct one
            // once, until one is accepted.
            // Only a refusal is retried: a timeout or a refused connection is
            // not a wrong password, and cycling logins at one account is how
            // an account is locked out, so an identical credential is skipped.
            if run.failure.as_deref() == Some("auth") {
                for (nth, login) in job.logins.iter().skip(1).enumerate() {
                    // What is left of the device's time; its port has
                    // answered, so it is not dialled again.
                    let left = options
                        .device_budget
                        .map(|b| b.saturating_sub(started.elapsed()));
                    if left == Some(std::time::Duration::ZERO) {
                        run.log.push(format!(
                            "out of time after {} s; the logins after this one were not tried",
                            options.device_budget.map_or(0, |b| b.as_secs())
                        ));
                        break;
                    }
                    let later = RunOptions {
                        device_budget: left,
                        retries: 0,
                        ..options.clone()
                    };
                    let phase = if nth == 0 {
                        "second login".to_string()
                    } else {
                        format!("login {}", nth + 2)
                    };
                    send(CollectionEvent::Device {
                        run_id: run_id2.clone(),
                        device_id: job.device_id.clone(),
                        host: host.clone(),
                        phase,
                        name: None,
                    });
                    if let Some(id) = &login.rule {
                        crate::vault_commands::note_use(
                            state,
                            Some(project),
                            id,
                            "Collection (saved-login rule)",
                            host,
                        );
                    }
                    // The jump server checked against the key the refused
                    // login's session was shown, not taken again on sight.
                    let target = job.target.with_jump_key(run.jump_host_key.as_deref());
                    let Some(mut again) = slot
                        .collect(catalogs, &target, &login.auth, &later, &sink, token)
                        .await
                    else {
                        return (
                            slot,
                            Collected {
                                job,
                                run: None,
                                lost: false,
                            },
                        );
                    };
                    again.log.insert(
                        0,
                        format!("the previous login was refused; this is login {}", nth + 2),
                    );
                    let taken = again.failure.as_deref() != Some("auth");
                    carry_jump_key(&run, &mut again);
                    run = again;
                    used = nth + 1;
                    if taken {
                        break;
                    }
                }
            }
            // The login it accepted is noted by reference, for the next job
            // to offer this device first; one it has stopped accepting is
            // forgotten. By its address and by the name on its prompt, so
            // the device is known on another of its addresses too.
            if job.remembered_at.is_some() {
                run.log.insert(
                    0,
                    "the login this device accepted last time was offered first".into(),
                );
            }
            let own_name = crate::mcp::project::hostname_from_prompt(&run.prompt);
            match what_to_remember(&job.logins, used, job.remembered_at, &run) {
                Remember::Login(id) => login_memory.note(
                    state,
                    host,
                    Some(own_name.as_str()).filter(|n| !n.is_empty()),
                    Some(id),
                ),
                Remember::Forget => {
                    run.log.push(
                        "the login this device accepted last time is no longer remembered for it"
                            .into(),
                    );
                    login_memory.note(
                        state,
                        host,
                        Some(own_name.as_str())
                            .filter(|n| !n.is_empty())
                            .or(job.known.name.as_deref()),
                        None,
                    );
                }
                Remember::Keep => {}
            }
            // What this device's sessions learned of its SSH, kept beside
            // the login it accepted: after that login is noted, since a
            // device with no login noted has nothing kept of it.
            if let Some(needed) = options.older_ssh_needed.take_change(host) {
                login_memory.note_older_ssh(state, host, needed);
            }
            if slot.lost() {
                return (
                    slot,
                    Collected {
                        job,
                        run: Some(run),
                        lost: true,
                    },
                );
            }
            // The Rust session engine says so in the device's log; a session
            // that stopped early also says when the catalog records no real
            // device for this OS's session.
            if let Some(os) = run.os.clone() {
                if slot.engine_for(&os, &job.target.via) == corelens_collect::engine::Kind::Rust {
                    let met = catalogs
                        .iter()
                        .find(|c| c.os == os)
                        .is_some_and(|c| c.rust_session_met_hardware());
                    run.log.push(rust_engine_note(met, run.failure.is_none()));
                }
            }
            // The two engines compared: a second session through the other
            // engine, only now that the first has closed, with the login the
            // device accepted and no other.
            if let (Some((key, keyed_by)), None, false) =
                (session_shadow, run.failure.as_ref(), options.plan_only)
            {
                send(CollectionEvent::Device {
                    run_id: run_id2.clone(),
                    device_id: job.device_id.clone(),
                    host: host.clone(),
                    phase: "comparing session engines".into(),
                    name: None,
                });
                let accepted = job.logins[used].auth.clone();
                let Some(found) = slot
                    .shadow(catalogs, &job.target, &accepted, options, &run, key, token)
                    .await
                else {
                    return (
                        slot,
                        Collected {
                            job,
                            run: None,
                            lost: false,
                        },
                    );
                };
                run.log.push(format!(
                    "session engines compared, the {} engine repeating the {}: {} of {} commands differed{}",
                    found.shadow,
                    found.primary,
                    found.mismatches.len(),
                    found.compared,
                    found.failure.as_ref().map(|f| format!("; the second session ended early ({f})")).unwrap_or_default()
                ));
                if let Ok(conn) = state.db.lock() {
                    if let Err(e) = crate::session_shadow::write(
                        &conn,
                        run_id2,
                        &job.device_id,
                        &found,
                        keyed_by,
                        crate::db::now_ms(),
                    ) {
                        run.log
                            .push(format!("the comparison could not be kept: {e}"));
                    }
                }
            }
            // Stop ends the SNMP and REST phases at once as well.
            let stopped = {
                let rest = async {
                    // A preview of the plan stops at the plan: nothing is
                    // read over SNMP in place of SSH, and no API is asked.
                    if options.plan_only {
                        return;
                    }
                    // A rule's SNMP login for this device before the run's.
                    let bound_snmp = rules_for(rules, &job.known, host)
                        .into_iter()
                        .find_map(|r| r.binding.snmp.as_ref().map(|a| (&r.credential_id, a)));
                    let snmp_here = bound_snmp.map(|(_, a)| a).or(snmp_auth.as_ref());
                    // A device reached only through a jump server is read
                    // through its tunnel or not at all: neither SNMP nor its
                    // own API is tried straight from this machine.
                    let (snmp_from_here, api_from_here) = direct_reads(&job.target, &run, catalogs);
                    if snmp_here.is_some() && snmp_eligible(&run) && !snmp_from_here {
                        run.log.push(
                            "reached only through the jump server: the SNMP fallback was not tried from this machine"
                                .into(),
                        );
                    }
                    if api_login.is_some() && !api_from_here {
                        run.log.push(
                            "reached only through the jump server: its API was not called from this machine"
                                .into(),
                        );
                    }
                    let snmp_here = snmp_here.filter(|_| snmp_from_here);
                    let api_login = api_login.as_ref().filter(|_| api_from_here);
                    // The device's log says whether SNMP was tried, and
                    // why not when it was not.
                    let withheld = snmp_withheld(host, job.origin, job.identified);
                    if snmp_eligible(&run) && snmp_from_here {
                        match (snmp_here, &withheld) {
                            (None, _) => run
                                .log
                                .push("SNMP was not tried: this run has no SNMP login".into()),
                            (Some(_), Some(why)) => {
                                run.log.push(format!("SNMP was not tried: {why}"))
                            }
                            (Some(_), None) => run.log.push(format!(
                                "no session could be opened, so the SNMP login was sent to {host}"
                            )),
                        }
                    }
                    let snmp_here = snmp_here.filter(|_| withheld.is_none());
                    if let (Some(snmp), true) = (snmp_here, snmp_eligible(&run)) {
                        if let Some((id, _)) = bound_snmp {
                            crate::vault_commands::note_use(
                                state,
                                Some(project),
                                id,
                                "Collection (SNMP fallback, saved-login rule)",
                                host,
                            );
                        }
                        let read = corelens_discover::snmp_collect::read_for_collection(
                            host,
                            161,
                            snmp,
                            std::time::Duration::from_secs(5),
                        )
                        .await;
                        apply_snmp_fallback(&mut run, read, &sink);
                    }
                    if let Some(login) = api_login {
                        // The REST side, its certificate pinned in the same store as SSH host keys.
                        let known =
                            |h: &str, p: u16| host_keys.lock().ok().and_then(|k| k.known(h, p));
                        if let Some(first) = corelens_collect::api::collect_for(
                            &mut run,
                            catalogs,
                            login,
                            fmc_host.as_deref(),
                            known,
                            &sink,
                        )
                        .await
                        {
                            if let Ok(mut k) = host_keys.lock() {
                                k.remember(&first.host, first.port, &first.fingerprint);
                            }
                            crate::discovery::persist_host_keys_to(state, host_keys);
                        }
                    }
                };
                tokio::select! {
                    _ = rest => false,
                    _ = token.cancelled() => true,
                }
            };
            if stopped {
                return (
                    slot,
                    Collected {
                        job,
                        run: None,
                        lost: false,
                    },
                );
            }
            (
                slot,
                Collected {
                    job,
                    run: Some(run),
                    lost: false,
                },
            )
        }
    };
    loop {
        slots = corelens_collect::pool::drive(&mut run, slots, &visit).await;
        if run.cancelled || run.lost.is_some() {
            break;
        }
        // The ranges' answers first, then the ticked subnets' as their
        // sweep ends; each is told apart from the others by the MAC this
        // machine has for it, where it has one.
        if let Some(answers) = range_answers.take() {
            run.frontier.learn_arp(&macs_of_swept(&answers).await);
            run.frontier.add_range_answers(&answers);
            continue;
        }
        let Some(handle) = sweep.take() else { break };
        let scans = tokio::select! {
            s = handle => s.unwrap_or_default(),
            _ = token.cancelled() => {
                run.cancelled = true;
                break;
            }
        };
        let mut added = 0;
        for scan in &scans {
            send(CollectionEvent::Scanned {
                run_id: run_id2.clone(),
                subnet: scan.subnet.clone(),
                tried: scan.tried,
                answered: scan.answered.len(),
            });
            run.frontier.learn_arp(&macs_of_swept(&scan.answered).await);
            added += run.frontier.add_scanned(&scan.answered);
        }
        if added == 0 {
            break;
        }
    }
    if let Some(reason) = run.lost.clone() {
        if let Ok(conn) = state.db.lock() {
            let _ = cdb::finish_run(&conn, &run_id2, "failed");
        }
        send(CollectionEvent::Failed {
            run_id: run_id2.clone(),
            error: reason,
        });
        for s in slots {
            s.quit().await;
        }
        return RunEnded {
            status: "failed",
            devices: run.devices,
            failed: run.failed,
        };
    }
    let (devices, failed, cancelled) = (run.devices, run.failed, run.cancelled);
    let frontier = run.frontier;
    for s in slots {
        s.quit().await;
    }
    // What the run did not visit and why: kept with the run, so it
    // can be said now and read again from a kept run.
    let left = cdb::LeftOut {
        device_limit: frontier.stopped_at_limit(),
        not_followed: frontier
            .not_followed
            .iter()
            .map(|(address, reason)| cdb::NotFollowed {
                address: address.clone(),
                reason: reason.clone(),
            })
            .collect(),
        ..Default::default()
    };
    if let Ok(conn) = state.db.lock() {
        let _ = cdb::set_left_out(&conn, &run_id2, &left);
        let _ = cdb::finish_run(
            &conn,
            &run_id2,
            if cancelled { "cancelled" } else { "finished" },
        );
        let _ = cdb::prune_raw(&conn, &project_id2, cdb::RAW_KEPT_RUNS);
    }
    progress.set("Finished", devices as u64, Some(devices as u64));
    send(CollectionEvent::Finished {
        run_id: run_id2,
        devices,
        failed,
        cancelled,
        not_visited: left.not_followed.len(),
        device_limit: left.device_limit,
    });
    RunEnded {
        status: if cancelled { "cancelled" } else { "finished" },
        devices,
        failed,
    }
}

/// How long a login may take, in seconds: what the run asked for, or 20;
/// with a push factor at least 90, since the approval waits on a person, as
/// the classic crawler waits for it.
fn auth_wait_secs(asked: Option<u64>, second_factor: bool) -> u64 {
    let asked = asked.unwrap_or(20);
    if second_factor { asked.max(90) } else { asked }.clamp(1, 300)
}

/// The OSes a run reads through their own API rather than over SSH. The
/// API login is what the FortiOS collector sends as its token, and it asks
/// a FortiGate's policy and objects with it; their `show` commands are then
/// not also sent over SSH, so those tables are filled once.
fn read_through_api(
    api_login: Option<&corelens_collect::api::ApiLogin>,
) -> std::collections::BTreeSet<String> {
    api_login
        .map(|_| "fortios".to_string())
        .into_iter()
        .collect()
}

#[tauri::command]
pub async fn start_collection(
    app: AppHandle,
    state: State<'_, AppState>,
    input: CollectionInput,
    credentials: Option<CredentialInput>,
    backup: Option<CredentialInput>,
) -> CmdResult<String> {
    crate::licence::permit(&state, crate::licence::Action::Collection)?;
    crate::policy::permit_transport(input.transport.as_deref())?;
    let epoch = crate::commands::project_epoch();
    crate::commands::not_another_project(&state, &input.project_id)?;
    state.limiter.allow(crate::ratelimit::Job::Crawl)?;
    let targets = split_targets(&input.targets);
    if targets.is_empty() {
        return Err("Name at least one device to collect from.".into());
    }
    if targets.len() > 500 {
        return Err("A collection takes at most 500 devices at a time.".into());
    }
    // A range is not dialled address by address: when the run starts it is
    // swept for the login port, and what answers takes its place among the
    // seeds. Checked here, so one too large is refused before anything starts.
    let ranges = target_ranges(&targets)?;
    let project_id = input.project_id.trim().to_string();
    if project_id.is_empty() {
        return Err("A collection belongs to a project; open one first.".into());
    }
    // Whether this is the run of an assistant's proposal, which still waits
    // to hear what came of it: its records then say who asked.
    let asked = {
        use tauri::Manager;
        app.try_state::<crate::mcp::changes::ChangeHub>()
            .and_then(|hub| hub.discoveries.asked(&project_id, "collect", &targets))
    };
    // The login: a saved one (checked against the open project) or the typed one.
    let creds = match input
        .credential_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(id) => {
            let c = crate::vault_commands::ssh_credentials(&state, id)?;
            crate::vault_commands::note_use(
                &state,
                Some(project_id.as_str()),
                id,
                "Collection",
                &input.targets,
            );
            c
        }
        None => credentials
            .filter(|c| !c.username.trim().is_empty())
            .map(Into::into)
            .ok_or("A login is needed: pick a saved one or type one.")?,
    };
    let mut secrets = creds.secrets();
    let auth = Auth {
        username: creds.username.clone(),
        password: secrets.first().cloned().unwrap_or_default(),
        enable: secrets.get(1).cloned(),
        private_key: None,
    };
    // The run's own logins that are saved ones, by id: the one a device
    // accepts is remembered for it by that reference.
    let mut saved: Vec<(String, Auth)> = input
        .credential_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|id| (id.to_string(), auth.clone()))
        .into_iter()
        .collect();
    // How devices are reached; The logins to try after
    // the first is refused — the project's other saved SSH logins, in order,
    // then the typed second login, each distinct one once (never the same
    // credential twice: the lockout rule).
    let transport = corelens_collect::run::Transport::parse(input.transport.as_deref());
    // The saved-login rules, opened. What each holds is redacted from
    // what is kept, as every other login's is.
    let rules = resolve_rules(&state, &input.bindings)?;
    for rule in &rules {
        if let Some(login) = &rule.binding.ssh {
            secrets.extend(login.secrets());
        }
        if let Some(snmp) = &rule.binding.snmp {
            secrets.extend(snmp.secrets());
        }
    }
    let mut more_logins: Vec<Auth> = Vec::new();
    // And every other SSH login the project keeps.
    for id in &crate::vault_commands::project_login_order(
        &state,
        &input.fallback_credential_ids,
        input.credential_id.as_deref(),
    ) {
        if !crate::vault_commands::credential_exists(&state, id) {
            continue;
        }
        // The jump server's own login is never offered to a device in turn.
        if input
            .jump_server
            .as_ref()
            .is_some_and(|j| j.credential_id.trim() == id.as_str())
        {
            continue;
        }
        let c = crate::vault_commands::ssh_credentials(&state, id)?;
        crate::vault_commands::note_use(
            &state,
            Some(project_id.as_str()),
            id,
            "Collection (fallback login)",
            &input.targets,
        );
        secrets.extend(c.secrets());
        saved.push((id.clone(), auth_of(&c)));
        more_logins.push(auth_of(&c));
    }
    if let Some(b) = backup.filter(|b| !b.username.trim().is_empty()) {
        secrets.push(b.password.clone());
        if let Some(e) = &b.enable_password {
            secrets.push(e.clone());
        }
        more_logins.push(Auth {
            username: b.username.trim().to_string(),
            password: b.password.clone(),
            enable: b.enable_password.clone().filter(|e| !e.is_empty()),
            private_key: None,
        });
    }
    // The REST side, when a saved API login was chosen.
    let fmc_host = input
        .fmc_host
        .as_deref()
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .map(str::to_string);
    if let Some(h) = &fmc_host {
        if h.len() > 255
            || !h
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
        {
            return Err("The FMC address is not an address or a host name.".into());
        }
    }
    let api_login = match input
        .api_credential_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(id) => {
            let l = crate::vault_commands::api_credentials(&state, id)?;
            crate::vault_commands::note_use(
                &state,
                Some(project_id.as_str()),
                id,
                "Collection (API)",
                &format!(
                    "{}{}",
                    input.targets,
                    fmc_host
                        .as_deref()
                        .map(|h| format!(" via FMC {h}"))
                        .unwrap_or_default()
                ),
            );
            secrets.push(l.secret.clone());
            Some(l)
        }
        None => None,
    };
    // The SNMP fallback's login, when one was chosen.
    let snmp_auth = match input
        .snmp_credential_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(id) => {
            let a = crate::vault_commands::snmp_credentials(&state, id)?;
            crate::vault_commands::note_use(
                &state,
                Some(project_id.as_str()),
                id,
                "Collection (SNMP fallback)",
                &input.targets,
            );
            // Its community or passwords are redacted from what is kept, as
            // the SSH login's are.
            secrets.extend(a.secrets());
            Some(a)
        }
        None => None,
    };
    let catalogs = load_catalogs(&app)?;
    // Each OS's engine: its catalog's (the Rust engine for every OS it
    // drives), or a choice made in Settings, or every OS on the Rust
    // engine where the environment says so, or every OS on the one engine
    // this run asked for.
    // A choice made in Settings, the run's own engine, and a comparison,
    // only where the switch is on (the Settings switch or the start-up
    // variable), read now so a change in Settings applies to this
    // collection; off, the default, each catalog's own. Refused here,
    // before a job or a run is opened; a preview is held to it too, since
    // it logs in to identify each device.
    let engine_override = input.session_engine_override.map(RunSessionEngine::kind);
    let (switch, engines) = {
        let conn = state.db.lock().map_err(db_err)?;
        let switch = crate::session_shadow::switch(&conn);
        let engines = crate::session_shadow::run_choice(
            switch,
            &catalogs,
            &crate::session_shadow::chosen(&conn),
            engine_override,
        )?;
        (switch, engines)
    };
    // Only for a run that will send commands, and only when ticked.
    if input.session_shadow && !input.plan_only {
        crate::session_shadow::switch_allows(switch, "Comparing the session engines")?;
    }
    // The sidecar, needed only where a session of this run goes through
    // it: a run with every OS on the Rust engine starts without it.
    let location = sidecar_for_run(
        sidecar_location(&app),
        || templates_dir(&app),
        &engines,
        input.session_shadow && !input.plan_only,
    )?;
    // The jump server: only the Rust session engine opens its tunnel,
    // whatever its devices' OS; its login is its own saved one, redacted from
    // what is kept as every other login is.
    let jump = match &input.jump_server {
        None => None,
        Some(j) => Some(open_jump_server(&state, &project_id, j, &mut secrets)?),
    };
    let session_shadow =
        (input.session_shadow && !input.plan_only).then(|| crate::session_shadow::run_key(&state));
    // The same host-key store the crawl and the terminal use.
    let host_keys = crate::discovery::load_host_keys(&state)?;
    // Everything typed that can be refused is read before the run is
    // written down, so a subnet that is not one refuses the run and leaves
    // none behind. A subnet too large to sweep is refused here as well.
    let engine = rust_engine(&app)?;
    let legacy_ssh = legacy_ssh_hosts(&input.legacy_ssh_hosts)?;
    let scan_subnets = corelens_discover::subnetscan::parse_scan_subnets(&input.scan_subnets)?;
    let subnet_limit = input
        .follow
        .as_ref()
        .and_then(|f| f.subnet_limit.as_deref())
        .unwrap_or("")
        .split([',', ';', ' ', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(corelens_collect::follow::parse_subnet)
        .collect::<Result<Vec<_>, _>>()?;
    let ticket = state.jobs.start(crate::jobs::Kind::Collect)?;
    let token = ticket.token();
    let progress = ticket.progress();
    let stamp = crate::db::now_ms();
    let run_id = format!("col-{stamp}");
    let diagnostic: Option<PathBuf> = if input.keep_diagnostic {
        Some(
            crate::db::project_dir(
                &crate::commands::open_project(&state).ok_or("Open a project first.")?,
            )
            .join("diagnostics")
            .join(format!("collection-{stamp}")),
        )
    } else {
        None
    };
    if let Some(d) = &diagnostic {
        std::fs::create_dir_all(d)
            .map_err(|e| format!("The diagnostic folder could not be made: {e}"))?;
    }
    {
        let conn = state.db.lock().map_err(db_err)?;
        open_live_run(
            &conn,
            &run_id,
            &project_id,
            &input,
            diagnostic
                .as_ref()
                .map(|d| d.to_string_lossy().to_string())
                .as_deref(),
        )
        .map_err(db_err)?;
    }
    // From here to the run's own task, an error closes the run it leaves.
    let opened = RunWatch::new(&state.db, &run_id, None);
    // What each host refused last time is not asked again, unless
    // the operator ticked "ask everything again".
    // And each host's OS, as its last run identified it, is opened as
    // that without a fingerprint session first; "ask everything again"
    // identifies every device afresh too.
    let (known_unsupported, remembered_os) = if input.ask_again {
        Default::default()
    } else {
        let conn = state.db.lock().map_err(db_err)?;
        (
            cdb::unsupported_by_host(&conn, &project_id).map_err(db_err)?,
            cdb::last_os_by_host(&conn, &project_id).map_err(db_err)?,
        )
    };
    let options = RunOptions {
        connect_ms: input.connect_timeout_secs.unwrap_or(8).clamp(1, 120) * 1000,
        auth_ms: auth_wait_secs(input.auth_timeout_secs, input.second_factor) * 1000,
        probe_ms: corelens_collect::run::PROBE_MS,
        light_only: input.light_only,
        plan_only: input.plan_only,
        engine: Some(engine),
        shadow: shadow_on(&state, &project_id),
        known_unsupported,
        remembered_os,
        api: read_through_api(api_login.as_ref()),
        legacy_ssh,
        forbid_older_ssh: input.forbid_older_ssh,
        // Filled from what earlier runs noted when the run starts.
        older_ssh_needed: Default::default(),
        // A push factor: one login waits on a person at a time.
        login_gate: input
            .second_factor
            .then(|| std::sync::Arc::new(tokio::sync::Mutex::new(()))),
        device_budget: input
            .per_host_timeout_secs
            .map(|s| std::time::Duration::from_secs(s.clamp(30, 1_800))),
        retries: input.retries.unwrap_or(0).min(3),
        dial: corelens_collect::run::dial_tcp(),
        session_retries: input.session_retries.unwrap_or(0).min(3),
        pace: run_pace(&input),
        keeps_capture: diagnostic.is_some(),
        only: None,
    };
    // Following neighbours, when asked; otherwise the targets alone.
    let following = input.follow.is_some();
    // Hopping only means something while neighbours are followed: a target
    // the operator named is always reached from here.
    let hop_through = input.hop_through && following;
    let limits = match &input.follow {
        Some(f) => corelens_collect::follow::Limits {
            login_classes: crate::discovery::parse_classes(&input.login_classes),
            max_hops: f.max_hops.min(16),
            max_devices: f.max_devices.clamp(1, 500),
            subnets: subnet_limit,
            follow_anywhere: f.follow_anywhere,
        },
        // A scan, or a range among the targets, adds devices of its own,
        // so it lifts the "targets alone" count to the panel's device limit.
        None => corelens_collect::follow::Limits {
            max_hops: 0,
            max_devices: if scan_subnets.is_empty() && ranges.is_empty() {
                targets.len()
            } else {
                500
            },
            subnets: Vec::new(),
            // What a sweep finds is logged in to under the same kinds.
            login_classes: crate::discovery::parse_classes(&input.login_classes),
            follow_anywhere: false,
        },
    };
    let port = input.port;
    let os_hint = input.os_hint.clone().filter(|s| !s.trim().is_empty());
    let role_override = input.role_override.clone().filter(|s| !s.trim().is_empty());
    let app2 = app.clone();
    crate::commands::emit_in(
        &app,
        epoch,
        "corelens://collection",
        &CollectionEvent::Started {
            run_id: run_id.clone(),
            targets: targets.len(),
        },
    );
    let plan = RunPlan {
        targets,
        limits,
        scan_subnets,
        port,
        os_hint,
        role_override,
        transport,
        hop_through,
        following,
        rules,
        auth,
        more_logins,
        saved,
        api_login,
        fmc_host,
        snmp_auth,
        jump,
        catalogs,
        options,
        at_once: input.at_once,
        location,
        engines,
        engine_override,
        session_shadow,
        host_keys,
        diagnostic,
        secrets,
        run_id: run_id.clone(),
        project_id: project_id.clone(),
        token,
        progress,
        login: crate::device_ledger::login(
            &state,
            Some(&project_id),
            input.credential_id.as_deref(),
        ),
        asked,
    };
    let (finished_project, finished_run) = (project_id.clone(), run_id.clone());
    opened.hand_over();
    tauri::async_runtime::spawn(async move {
        use tauri::Manager;
        let _ticket = ticket;
        let state = app2.state::<AppState>();
        let send = |ev: CollectionEvent| {
            crate::commands::emit_in(&app2, epoch, "corelens://collection", &ev)
        };
        // A panic anywhere in the run unwinds this task: the watch then
        // closes the run and tells the page, which would otherwise go on
        // showing a collection that nothing is doing.
        let watch = RunWatch::new(&state.db, &finished_run, Some(&send));
        run_collection(plan, &state, &send).await;
        drop(watch);
        crate::intent::run_finished(&app2, &state, epoch, &finished_project, &finished_run);
    });
    Ok(run_id)
}

#[tauri::command(async)]
pub fn cancel_collection(state: State<'_, AppState>) -> CmdResult<()> {
    state.jobs.cancel(crate::jobs::Kind::Collect);
    Ok(())
}

/// Refuses a collection run that belongs to a project other than the one
/// open. A run id is all the page sends for a run's devices, tables, raw
/// replies, path and topology, so the project is looked up here.
fn own_run(state: &AppState, run_id: &str) -> CmdResult<()> {
    let owner: Option<String> = {
        let conn = state.db.lock().map_err(db_err)?;
        conn.query_row(
            "SELECT project_id FROM collection_runs WHERE id = ?1",
            [run_id],
            |r| r.get(0),
        )
        .ok()
    };
    match owner {
        Some(project) => crate::commands::not_another_project(state, &project),
        None => Ok(()),
    }
}

#[tauri::command(async)]
pub fn list_collection_runs(
    state: State<'_, AppState>,
    project_id: String,
) -> CmdResult<Vec<cdb::RunSummary>> {
    crate::commands::not_another_project(&state, &project_id)?;
    let conn = state.db.lock().map_err(db_err)?;
    cdb::list_runs(&conn, &project_id).map_err(db_err)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunDetail {
    pub run: Option<cdb::RunSummary>,
    pub devices: Vec<cdb::DeviceSummary>,
    pub log: Vec<cdb::LogEntry>,
    pub tables: Vec<(String, i64)>,
}

#[tauri::command(async)]
pub fn collection_run(state: State<'_, AppState>, id: String) -> CmdResult<RunDetail> {
    own_run(&state, &id)?;
    let conn = state.db.lock().map_err(db_err)?;
    let project = cdb::run_project(&conn, &id)
        .map_err(db_err)?
        .ok_or("That collection run no longer exists.")?;
    let run = cdb::list_runs(&conn, &project)
        .map_err(db_err)?
        .into_iter()
        .find(|r| r.id == id);
    Ok(RunDetail {
        run,
        devices: cdb::list_devices(&conn, &id).map_err(db_err)?,
        log: cdb::list_log(&conn, &id, None).map_err(db_err)?,
        tables: cdb::table_counts(&conn, &id).map_err(db_err)?,
    })
}

/// Per (os, command), how often both parsers read a reply and how
/// often they disagreed — across every run of the project.
#[tauri::command(async)]
pub fn shadow_report(
    state: State<'_, AppState>,
    project_id: String,
) -> CmdResult<Vec<cdb::ShadowLine>> {
    crate::commands::not_another_project(&state, &project_id)?;
    let conn = state.db.lock().map_err(db_err)?;
    cdb::shadow_report(&conn, Some(&project_id)).map_err(db_err)
}

#[tauri::command(async)]
pub fn collection_table(
    state: State<'_, AppState>,
    run_id: String,
    table: String,
    device_id: Option<String>,
) -> CmdResult<Vec<Value>> {
    own_run(&state, &run_id)?;
    let conn = state.db.lock().map_err(db_err)?;
    cdb::read_table(&conn, &run_id, &table, device_id.as_deref()).map_err(db_err)
}

/// One kept reply: from the run's own copy in the database, or, for a run
/// from before replies were kept there, from its diagnostic folder.
#[tauri::command(async)]
pub fn collection_raw(
    state: State<'_, AppState>,
    run_id: String,
    raw_ref: String,
) -> CmdResult<String> {
    own_run(&state, &run_id)?;
    if !raw_ref_is_inside_the_run(&raw_ref) {
        return Err("Not a reply of this run.".into());
    }
    let dir = {
        let conn = state.db.lock().map_err(db_err)?;
        if let Some(text) = cdb::read_raw(&conn, &run_id, &raw_ref).map_err(db_err)? {
            return Ok(text);
        }
        let project = cdb::run_project(&conn, &run_id)
            .map_err(db_err)?
            .ok_or("That collection run no longer exists.")?;
        cdb::list_runs(&conn, &project)
            .map_err(db_err)?
            .into_iter()
            .find(|r| r.id == run_id)
            .and_then(|r| r.diagnostic_dir)
    };
    let Some(dir) = dir else {
        return Err("This run's replies are no longer kept: only the newest runs of a project, and those pinned, keep theirs.".into());
    };
    let path = Path::new(&dir).join(&raw_ref);
    std::fs::read_to_string(&path).map_err(|e| format!("That reply could not be read: {e}"))
}

/// A reply reference is `<host>/<NNN-command>.txt`, as
/// `persist_device` writes it; anything that could leave the run's folder
/// — `..`, a leading `/`, a backslash, a `:` (a Windows drive) — is refused.
pub(crate) fn raw_ref_is_inside_the_run(raw_ref: &str) -> bool {
    !(raw_ref.is_empty()
        || raw_ref.contains("..")
        || raw_ref.starts_with('/')
        || raw_ref.contains('\\')
        || raw_ref.contains(':'))
}

// -------------------------------------------------------- offline import

/// `<folder>/<host>/<command>.txt` — a capture per file, as the support
/// capture writes them (`NNN-show-ip-arp.txt`) or by hand
/// (`show ip arp.txt`) — through the identical pipeline with no device:
/// fingerprint from the version file, capabilities from the probe files,
/// the plan, then every step whose file exists read in Rust as a
/// capture is read (`reply::outcome_from_capture`, as the sidecar's
/// `parse` read it), with no sidecar.
/// VRF-expanded commands are found by their file names.
#[tauri::command]
pub async fn import_captures(
    app: AppHandle,
    state: State<'_, AppState>,
    project_id: String,
    folder: String,
) -> CmdResult<String> {
    crate::licence::permit(&state, crate::licence::Action::Edit)?;
    let epoch = crate::commands::project_epoch();
    crate::commands::not_another_project(&state, &project_id)?;
    if !Path::new(&folder).is_dir() {
        return Err("That folder does not exist.".into());
    }
    let catalogs = load_catalogs(&app)?;
    let options = RunOptions {
        engine: Some(rust_engine(&app)?),
        shadow: shadow_on(&state, &project_id),
        ..Default::default()
    };
    let (run_id, imported) = import_folder(&state, &project_id, &folder, &catalogs, &options)?;
    crate::commands::emit_in(
        &app,
        epoch,
        "corelens://collection",
        &CollectionEvent::Finished {
            run_id: run_id.clone(),
            devices: imported,
            failed: 0,
            cancelled: false,
            not_visited: 0,
            device_limit: None,
        },
    );
    crate::intent::run_finished(&app, &state, epoch, &project_id, &run_id);
    Ok(run_id)
}

/// The import itself: one run of the project, a device per host folder,
/// each persisted as a collection persists it. (run id, devices imported).
fn import_folder(
    state: &AppState,
    project_id: &str,
    folder: &str,
    catalogs: &[Catalog],
    options: &RunOptions,
) -> CmdResult<(String, usize)> {
    let root = PathBuf::from(folder);
    // Read before the run is written down: a folder that cannot be read
    // imports nothing and leaves no run.
    let mut hosts: Vec<PathBuf> = std::fs::read_dir(&root)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect();
    hosts.sort();
    let run_id = format!("imp-{}", crate::db::now_ms());
    {
        let conn = state.db.lock().map_err(db_err)?;
        cdb::open_run(
            &conn,
            &run_id,
            project_id,
            folder,
            false,
            Some(folder),
            "import",
        )
        .map_err(db_err)?;
    }
    // A device that cannot be stored ends the import: the run is closed
    // as failed, not left running.
    let _opened = RunWatch::new(&state.db, &run_id, None);
    let mut imported = 0usize;
    for host_dir in hosts {
        let host = host_dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let files = capture_files(&host_dir);
        let run = import_one(catalogs, &host, &files, options);
        persist_device(state, &run_id, &run, None, &[])?;
        imported += 1;
    }
    let conn = state.db.lock().map_err(db_err)?;
    cdb::finish_run(&conn, &run_id, "finished").map_err(db_err)?;
    cdb::prune_raw(&conn, project_id, cdb::RAW_KEPT_RUNS).map_err(db_err)?;
    Ok((run_id, imported))
}

/// (slug, path) for every `.txt` in a host's folder; the numeric prefix the
/// support capture adds is dropped from the slug.
fn capture_files(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("txt") {
                continue;
            }
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let stem = stem.splitn(2, '-').collect::<Vec<_>>();
            let name = if stem.len() == 2 && stem[0].chars().all(|c| c.is_ascii_digit()) {
                stem[1].to_string()
            } else {
                stem.join("-")
            };
            out.push((slug(&name), p));
        }
    }
    out.sort();
    out
}

pub fn slug(command: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in command.trim().chars() {
        if c.is_ascii_alphanumeric() || c == '.' {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    out.trim_end_matches('-').to_string()
}

/// The file for a command, and for a `{vrf}`-shaped command every file that
/// fits, with the name the placeholder stood for.
fn files_for(files: &[(String, PathBuf)], cmd: &str) -> Vec<(Option<String>, PathBuf)> {
    if !cmd.contains('{') {
        let s = slug(cmd);
        return files
            .iter()
            .filter(|(f, _)| *f == s)
            .map(|(_, p)| (None, p.clone()))
            .collect();
    }
    let pattern = slug(&cmd.replace(['{', '}'], ""));
    // slug("show ip route vrf {vrf}") = "show-ip-route-vrf-vrf": the placeholder's own slug is the tail to replace.
    let key = cmd
        .split('{')
        .nth(1)
        .and_then(|s| s.split('}').next())
        .unwrap_or("vrf");
    let (before, after) = match pattern.rsplit_once(&slug(key)) {
        Some(x) => x,
        None => return Vec::new(),
    };
    files
        .iter()
        .filter_map(|(f, p)| {
            let rest = f.strip_prefix(before)?;
            let name = rest.strip_suffix(after)?;
            if name.is_empty() || name.contains('-') && after.is_empty() && false {
                return None;
            }
            Some((Some(name.to_string()), p.clone()))
        })
        .collect()
}

/// VRFs from the file names of any {vrf}-shaped command. A file name
/// holds a server's address only as a slug, so the per-server commands are
/// not imported and their files name no VRF; nor does the file of a
/// command asked once for each name the device listed.
fn vrfs_from_files(catalog: &Catalog, files: &[(String, PathBuf)]) -> Vec<String> {
    let mut vrfs: Vec<String> = Vec::new();
    for c in catalog.commands.iter().filter(|c| {
        c.foreach
            .as_deref()
            .is_some_and(|k| !corelens_collect::run::is_item_kind(k))
    }) {
        for (name, _) in files_for(files, &c.cmd) {
            if let Some(n) = name {
                vrfs.push(n);
            }
        }
    }
    vrfs.sort();
    vrfs.dedup();
    vrfs
}

fn import_one(
    catalogs: &[Catalog],
    host: &str,
    files: &[(String, PathBuf)],
    options: &RunOptions,
) -> DeviceRun {
    use corelens_catalog::{plan, Facts};
    use corelens_collect::capabilities::{apply_probe, initial_facts};
    use corelens_collect::fingerprint::{identify, probes};
    use corelens_collect::run::{CommandOutcome, ProbeResult, StepResult};

    let mut run = DeviceRun {
        host: host.to_string(),
        ..Default::default()
    };
    let read = |p: &Path| std::fs::read_to_string(p).unwrap_or_default();
    let mut identified = None;
    for probe in probes(catalogs) {
        for (_, p) in files_for(files, &probe) {
            if let Some(id) = identify(catalogs, &probe, &read(&p)) {
                identified = Some(id);
                break;
            }
        }
        if identified.is_some() {
            break;
        }
    }
    let Some(id) = identified else {
        run.failure = Some("unrecognised".into());
        run.log
            .push("no version file matched a catalog fingerprint".into());
        return run;
    };
    run.os = Some(id.os.clone());
    run.identified_by = Some(id.probe.clone());
    run.version_text = id.answer.clone();
    let catalog = catalogs.iter().find(|c| c.os == id.os).unwrap();
    let mut facts: Facts = initial_facts(catalog, &run.version_text, None);
    for probe in &catalog.caps_probe {
        for (_, p) in files_for(files, &probe.cmd) {
            let raw = read(&p);
            let flags_set = apply_probe(catalog, &probe.id, &raw, &mut facts);
            run.probes.push(ProbeResult {
                id: probe.id.clone(),
                cmd: probe.cmd.clone(),
                outcome: CommandOutcome {
                    status: "ok".into(),
                    raw,
                    ..Default::default()
                },
                flags_set,
            });
        }
    }
    let vrfs = vrfs_from_files(catalog, files);
    if !vrfs.is_empty() {
        facts.contexts.insert("vrf".into(), vrfs.clone());
        facts.caps.insert("vrf".into());
    }
    // Every command with a file is worth parsing whatever its gate said.
    for c in &catalog.commands {
        if !files_for(files, &c.cmd).is_empty() {
            for name in corelens_catalog::Gate::parse(&c.gate)
                .map(|g| g.names())
                .unwrap_or_default()
            {
                if let Some(flag) = name.strip_prefix("cap.") {
                    facts.caps.insert(flag.to_string());
                }
            }
        }
    }
    // Twice, as a live run plans: what the device listed in one reply (its
    // NICs) names the files of the command asked once for each.
    let mut read_already: std::collections::BTreeSet<(String, String)> =
        std::collections::BTreeSet::new();
    for _pass in 0..2 {
        let p = plan(catalog, &facts);
        run.plan = Some(p.clone());
        for step in &p.steps {
            if read_already.contains(&(step.id.clone(), step.cmd.clone())) {
                continue;
            }
            let Some((_, path)) = files_for(files, &step.cmd).into_iter().next() else {
                continue;
            };
            read_already.insert((step.id.clone(), step.cmd.clone()));
            // A capture's reply was answered whenever it was captured, which
            // the file does not say: `finished_ms` stays 0 rather than the
            // time of the import.
            let mut outcome =
                corelens_collect::reply::outcome_from_capture(step, &read(&path), catalog, options);
            // A configuration is scrubbed as a live run scrubs it.
            if step.parser == "raw" || step.feeds.iter().any(|t| t == "raw_config") {
                outcome.raw = corelens_collect::scrub::scrub(&outcome.raw);
            }
            run.results.push(StepResult {
                step: step.clone(),
                outcome,
            });
        }
        let mut learned = false;
        for (kind, (names, _)) in corelens_collect::run::listed_found(catalog, &run.results) {
            if facts.contexts.get(&kind) != Some(&names) {
                facts.contexts.insert(kind, names);
                learned = true;
            }
        }
        if !learned {
            break;
        }
    }
    run.role = facts.role.clone();
    run.caps = facts.caps.iter().cloned().collect();
    run.log.push(format!("imported {} files", files.len()));
    run
}

#[cfg(test)]
mod tests {
    /// The older SSH algorithms are allowed only for what is an address or
    /// a host name, each named once; anything else is refused with its name.
    #[test]
    fn older_ssh_algorithms_are_allowed_only_for_named_devices() {
        let hosts = |h: &[&str]| {
            super::legacy_ssh_hosts(&h.iter().map(|s| s.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(
            hosts(&[
                " 192.0.2.10 ",
                "",
                "old-sw.example.net",
                "192.0.2.10",
                "2001:db8::1"
            ])
            .unwrap()
            .into_iter()
            .collect::<Vec<_>>(),
            ["192.0.2.10", "2001:db8::1", "old-sw.example.net"]
        );
        assert!(hosts(&[]).unwrap().is_empty());
        for bad in ["192.0.2.10; reload", "-oProxyCommand=x", "a b"] {
            assert!(hosts(&[bad]).unwrap_err().contains(bad), "{bad}");
        }
        assert!(hosts(&vec!["192.0.2.1"; 1001]).is_err());
    }

    /// A release build carries no path of the machine that built it: the
    /// development checkout is reached only through `repo_root()`, whose
    /// manifest path is compiled into debug and test builds alone. Every
    /// other `CARGO_MANIFEST_DIR` in the crate's sources must sit in code
    /// that is compiled for tests only: a module declared under
    /// `#[cfg(test)]`, or an item marked so.
    #[test]
    fn no_release_code_embeds_the_build_machines_checkout() {
        use std::collections::HashSet;
        let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        let mut stack = vec![src.clone()];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    files.push(p);
                }
            }
        }
        // Modules declared `#[cfg(test)] mod name;` (or `mod name { ... }`
        // holding further `mod name;` lines) are test-only, file and folder.
        let mut test_only: HashSet<PathBuf> = HashSet::new();
        for f in &files {
            let text = std::fs::read_to_string(f).unwrap();
            let lines: Vec<&str> = text.lines().collect();
            let base = match f.file_name().and_then(|n| n.to_str()) {
                Some("main.rs" | "lib.rs" | "mod.rs") => f.parent().unwrap().to_path_buf(),
                _ => f.with_extension(""),
            };
            for (i, l) in lines.iter().enumerate() {
                if l.trim() != "#[cfg(test)]" {
                    continue;
                }
                let Some(next) = lines.get(i + 1).map(|n| n.trim()) else {
                    continue;
                };
                let decl = next
                    .trim_start_matches("pub(crate) ")
                    .trim_start_matches("pub ");
                if let Some(name) = decl.strip_prefix("mod ").and_then(|r| r.strip_suffix(';')) {
                    test_only.insert(base.join(format!("{name}.rs")));
                    test_only.insert(base.join(name));
                } else if let Some(name) =
                    decl.strip_prefix("mod ").and_then(|r| r.strip_suffix(" {"))
                {
                    test_only.insert(base.join(name));
                }
            }
        }
        let mut found = Vec::new();
        for f in &files {
            if test_only.iter().any(|t| f == t || f.starts_with(t)) {
                continue;
            }
            let text = std::fs::read_to_string(f).unwrap();
            // Items marked `#[cfg(test)]` (an inline test module, a test
            // helper) run from the attribute to the column-0 line that
            // closes them, or the one line of a declaration.
            let lines: Vec<&str> = text.lines().collect();
            let mut skipping = false;
            let mut gate = String::new();
            for (n, l) in lines.iter().enumerate() {
                if l.starts_with("#[cfg(test)]") {
                    skipping = !lines.get(n + 1).is_some_and(|next| next.ends_with(';'));
                    continue;
                }
                if skipping {
                    skipping = *l != "}";
                    continue;
                }
                if n > 0 && lines[n - 1].starts_with("#[cfg(test)]") {
                    continue;
                }
                let t = l.trim();
                if t.starts_with("#[cfg(") {
                    gate = t.to_string();
                }
                if l.contains(concat!("CARGO_", "MANIFEST_DIR")) {
                    let rel = f.strip_prefix(&src).unwrap().display().to_string();
                    if rel == "collection.rs" && gate == "#[cfg(any(debug_assertions, test))]" {
                        continue;
                    }
                    found.push(format!("{rel}:{}", n + 1));
                }
            }
        }
        assert!(found.is_empty(), "release code embeds the build machine's checkout path; use collection::repo_root(): {found:?}");
    }

    /// A release build has no checkout to fall back on: never a relative
    /// folder, which would be looked up in whatever folder the program was
    /// started from (and a Python found there run as the collector).
    #[test]
    fn a_release_build_has_no_checkout_to_fall_back_on() {
        let text = include_str!("collection.rs");
        let signature = concat!("pub(crate) fn repo_", "root() -> Option<PathBuf> {");
        let body = text.split(signature).nth(1).unwrap_or_else(|| {
            panic!("repo_root gives an Option, None where there is no checkout")
        });
        let release = body
            .split(concat!("#[cfg(not(any(debug_", "assertions, test)))]"))
            .nth(1)
            .unwrap();
        let block = release
            .split('}')
            .next()
            .unwrap()
            .trim()
            .trim_start_matches('{')
            .trim();
        assert_eq!(block, "None", "the release branch of repo_root");
    }

    /// A collection that cannot be recorded in the ledger fails before its
    /// sidecar is started or any device is dialled.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_collection_that_cannot_be_recorded_contacts_nothing() {
        use std::sync::{Arc, Mutex};
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        cdb::open_run(
            &state.db.lock().unwrap(),
            "run-x",
            "p1",
            "192.0.2.1",
            false,
            None,
            "live",
        )
        .unwrap();
        state
            .db
            .lock()
            .unwrap()
            .execute_batch("DROP TABLE ledger_body")
            .unwrap();
        let ticket = state.jobs.start(crate::jobs::Kind::Collect).unwrap();
        let plan = RunPlan {
            targets: vec!["192.0.2.1".into()],
            limits: corelens_collect::follow::Limits {
                max_hops: 0,
                max_devices: 1,
                subnets: Vec::new(),
                follow_anywhere: false,
                login_classes: Vec::new(),
            },
            scan_subnets: Vec::new(),
            port: 22,
            os_hint: None,
            role_override: None,
            transport: Default::default(),
            hop_through: false,
            following: false,
            rules: Vec::new(),
            auth: Auth {
                username: "reader".into(),
                password: "not-a-real-password".into(),
                enable: None,
                private_key: None,
            },
            more_logins: Vec::new(),
            saved: Vec::new(),
            api_login: None,
            fmc_host: None,
            snmp_auth: None,
            jump: None,
            catalogs: Vec::new(),
            options: RunOptions::default(),
            // An interpreter that is not there: reaching it would fail the
            // run with another reason.
            at_once: None,
            location: SidecarLocation {
                python: PathBuf::from("/nonexistent/python"),
                cwd: PathBuf::from("/nonexistent"),
                templates_dir: PathBuf::from("/nonexistent"),
            }
            .into(),
            engines: Default::default(),
            engine_override: None,
            session_shadow: None,
            host_keys: Arc::new(Mutex::new(corelens_discover::hostkeys::HostKeyStore::new())),
            diagnostic: None,
            secrets: vec!["not-a-real-password".into()],
            run_id: "run-x".into(),
            project_id: "p1".into(),
            token: ticket.token(),
            progress: ticket.progress(),
            login: json!({ "typed": true }),
            asked: None,
        };
        let events: Mutex<Vec<CollectionEvent>> = Mutex::new(Vec::new());
        let send = |ev: CollectionEvent| events.lock().unwrap().push(ev);
        run_collection(plan, &state, &send).await;
        let events = events.into_inner().unwrap();
        let failed: Vec<&str> = events
            .iter()
            .filter_map(|e| {
                if let CollectionEvent::Failed { error, .. } = e {
                    Some(error.as_str())
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(failed.len(), 1, "one failure");
        assert!(
            failed[0].starts_with("Nothing was started"),
            "{}",
            failed[0]
        );
        assert!(
            events
                .iter()
                .all(|e| matches!(e, CollectionEvent::Failed { .. })),
            "nothing else happened"
        );
        assert_eq!(
            cdb::list_runs(&state.db.lock().unwrap(), "p1").unwrap()[0].status,
            "failed"
        );
    }

    /// A run with the two session engines compared, as `start_collection`
    /// runs it, over three switches of the simulated campus: each is
    /// collected by the sidecar, then logged in to once more and repeated by
    /// the Rust engine; none differs; and the database, read back, holds a
    /// line per switch and not one line of any reply a switch gave, nor a
    /// password. Skipped where the development sidecar is not set up.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_run_comparing_the_session_engines_keeps_no_reply_text() {
        use std::sync::{Arc, Mutex};
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
        let python = std::env::var("CORELENS_SIDECAR_PYTHON")
            .map(PathBuf::from)
            .unwrap_or_else(|_| repo.join("sidecar/.venv/bin/python"));
        if !python.exists() {
            eprintln!("skipped: no development sidecar (sidecar/.venv or CORELENS_SIDECAR_PYTHON)");
            return;
        }
        let location = SidecarLocation {
            python,
            cwd: repo.join("sidecar"),
            templates_dir: repo.join("resources/templates/ntc"),
        };
        let net = crate::diagnose::score::network("campus");
        let sim = corelens_sim::Simulator::start(&net, None, 0).await.unwrap();
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        cdb::open_run(
            &state.db.lock().unwrap(),
            "run-s",
            "p1",
            "127.31.1.1",
            false,
            None,
            "live",
        )
        .unwrap();
        let ticket = state.jobs.start(crate::jobs::Kind::Collect).unwrap();
        let targets = ["127.31.1.1", "127.31.1.11", "127.31.1.21"];
        let plan = RunPlan {
            targets: targets.map(String::from).to_vec(),
            limits: corelens_collect::follow::Limits {
                max_hops: 0,
                max_devices: 3,
                subnets: Vec::new(),
                follow_anywhere: false,
                login_classes: Vec::new(),
            },
            scan_subnets: Vec::new(),
            port: sim.port(),
            os_hint: None,
            role_override: None,
            transport: Default::default(),
            hop_through: false,
            following: false,
            rules: Vec::new(),
            auth: Auth {
                username: "reader".into(),
                password: crate::mcp::fake_device::PASSWORD.into(),
                enable: None,
                private_key: None,
            },
            more_logins: Vec::new(),
            saved: Vec::new(),
            api_login: None,
            fmc_host: None,
            snmp_auth: None,
            jump: None,
            catalogs: corelens_catalog::load_dir(&repo.join("resources/catalog")).unwrap(),
            options: RunOptions {
                engine: Some(Arc::new(corelens_catalog::textfsm::Engine::new(
                    repo.join("resources/templates/ntc"),
                ))),
                ..Default::default()
            },
            at_once: None,
            location: location.into(),
            engines: corelens_collect::engine::Choice::sidecar(),
            engine_override: Some(corelens_collect::engine::Kind::Sidecar),
            session_shadow: Some(crate::session_shadow::run_key(&state)),
            host_keys: Arc::new(Mutex::new(corelens_discover::hostkeys::HostKeyStore::new())),
            diagnostic: None,
            secrets: vec![crate::mcp::fake_device::PASSWORD.into()],
            run_id: "run-s".into(),
            project_id: "p1".into(),
            token: ticket.token(),
            progress: ticket.progress(),
            login: crate::device_ledger::login(&state, Some("p1"), Some("cred-1")),
            asked: None,
        };
        let events: Mutex<Vec<CollectionEvent>> = Mutex::new(Vec::new());
        let send = |ev: CollectionEvent| events.lock().unwrap().push(ev);
        run_collection(plan, &state, &send).await;
        let events = events.into_inner().unwrap();
        let finished = events.iter().find_map(|ev| match ev {
            CollectionEvent::Finished {
                devices,
                failed,
                cancelled,
                ..
            } => Some((*devices, *failed, *cancelled)),
            _ => None,
        });
        assert_eq!(finished, Some((3, 0, false)));
        let compared_phase = events.iter().filter(|ev| matches!(ev, CollectionEvent::Device { phase, .. } if phase == "comparing session engines")).count();
        assert_eq!(
            compared_phase, 3,
            "each switch says when its second session starts"
        );
        // Each switch: the fingerprint's login, the collection's, and one more
        // for the comparison.
        for d in net
            .devices
            .iter()
            .filter(|d| targets.contains(&d.spec.address.as_str()))
        {
            let logins = sim
                .ssh_logins()
                .iter()
                .filter(|n| **n == d.spec.name)
                .count();
            assert_eq!(logins, 3, "{}: {:?}", d.spec.name, sim.ssh_logins());
        }
        let conn = state.db.lock().unwrap();
        type Kept = (String, String, String, i64, i64, Option<String>, String);
        let lines: Vec<Kept> = conn
            .prepare("SELECT host, primary_engine, shadow_engine, compared, mismatches, failure, keyed_by FROM session_shadow_devices WHERE run_id = 'run-s' ORDER BY host")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(lines.len(), 3, "{lines:?}");
        for (host, first, second, compared, mismatches, failure, keyed_by) in &lines {
            assert_eq!(
                (
                    first.as_str(),
                    second.as_str(),
                    *mismatches,
                    failure.as_deref(),
                    keyed_by.as_str()
                ),
                ("sidecar", "rust", 0, None, "vault"),
                "{host}"
            );
            assert!(*compared > 20, "{host}: {compared} commands compared");
        }
        let period = crate::session_shadow::period(&conn, Some("p1")).unwrap();
        assert_eq!(period.len(), 1);
        assert_eq!(
            (
                period[0].os.as_str(),
                period[0].runs,
                period[0].clean_runs,
                period[0].mismatched_runs,
                period[0].devices
            ),
            ("cisco_ios", 1, 1, 0, 3)
        );
        // The ledger says the run asked for the second logins.
        let records =
            crate::mcp::ledger::records(&conn, &crate::mcp::ledger::project_chain("p1")).unwrap();
        let started = &records
            .iter()
            .find(|r| r.1 == "collection.started")
            .unwrap()
            .3;
        assert_eq!(started["sessionShadow"], serde_json::json!(true));
        // And that it asked for the sidecar for every device, so none went
        // through the Rust engine.
        assert_eq!(started["sessionEngines"], serde_json::json!("sidecar"));
        assert_eq!(started["anyRust"], serde_json::json!(false));
        // Read the store back: nothing any of the three switches answered.
        let kept = crate::session_shadow::everything_kept(&conn);
        let mut checked = 0;
        for d in net
            .devices
            .iter()
            .filter(|d| targets.contains(&d.spec.address.as_str()))
        {
            let dir = net.root.join(
                d.spec
                    .dir
                    .clone()
                    .unwrap_or_else(|| d.spec.name.to_lowercase()),
            );
            for f in std::fs::read_dir(&dir).unwrap().flatten() {
                for line in std::fs::read_to_string(f.path())
                    .unwrap_or_default()
                    .lines()
                    .map(str::trim)
                    .filter(|l| l.len() >= 6 && l.chars().any(|c| !c.is_ascii_hexdigit()))
                {
                    checked += 1;
                    assert!(
                        !kept.contains(line),
                        "{line:?} from {} is in the shadow store",
                        f.path().display()
                    );
                }
            }
            assert!(
                !kept.contains(&d.spec.name),
                "{} is in the shadow store",
                d.spec.name
            );
        }
        assert!(checked > 500, "only {checked} reply lines checked");
        assert!(!kept.contains(crate::mcp::fake_device::PASSWORD));
        assert_eq!(corelens_collect::scrub::scrub(&kept), kept);
    }

    /// The development sidecar, where one is set up: the one the variable
    /// names, or the checkout's own.
    fn dev_sidecar() -> Option<SidecarLocation> {
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
        let python = std::env::var("CORELENS_SIDECAR_PYTHON")
            .map(PathBuf::from)
            .unwrap_or_else(|_| repo.join("sidecar/.venv/bin/python"));
        python.exists().then(|| SidecarLocation {
            python,
            cwd: repo.join("sidecar"),
            templates_dir: repo.join("resources/templates/ntc"),
        })
    }

    /// The simulated campus's seven switches, in the order they are named.
    const CAMPUS_SWITCHES: [&str; 7] = [
        "127.31.1.1",
        "127.31.1.2",
        "127.31.1.11",
        "127.31.1.12",
        "127.31.1.21",
        "127.31.1.22",
        "127.31.1.23",
    ];

    /// The campus's switches as `start_collection` plans their run, with
    /// neighbours followed inside the simulated management subnet and as
    /// many devices at once as `at_once` asks.
    fn campus_plan(
        state: &AppState,
        location: SidecarLocation,
        port: u16,
        run_id: &str,
        at_once: Option<usize>,
        ticket: &crate::jobs::Ticket,
    ) -> RunPlan {
        use std::sync::{Arc, Mutex};
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
        RunPlan {
            targets: CAMPUS_SWITCHES.map(String::from).to_vec(),
            // The simulated management subnet as the boundary, as a run's subnet limit is.
            limits: corelens_collect::follow::Limits {
                max_hops: 4,
                max_devices: 50,
                subnets: vec![corelens_collect::follow::parse_subnet("127.31.1.0/24").unwrap()],
                follow_anywhere: false,
                login_classes: Vec::new(),
            },
            scan_subnets: Vec::new(),
            port,
            os_hint: None,
            role_override: None,
            transport: Default::default(),
            hop_through: false,
            following: true,
            rules: Vec::new(),
            auth: Auth {
                username: "reader".into(),
                password: crate::mcp::fake_device::PASSWORD.into(),
                enable: None,
                private_key: None,
            },
            more_logins: Vec::new(),
            saved: Vec::new(),
            api_login: None,
            fmc_host: None,
            snmp_auth: None,
            jump: None,
            catalogs: corelens_catalog::load_dir(&repo.join("resources/catalog")).unwrap(),
            options: RunOptions {
                engine: Some(Arc::new(corelens_catalog::textfsm::Engine::new(
                    repo.join("resources/templates/ntc"),
                ))),
                ..Default::default()
            },
            at_once,
            location: location.into(),
            engines: Default::default(),
            engine_override: None,
            session_shadow: None,
            host_keys: Arc::new(Mutex::new(corelens_discover::hostkeys::HostKeyStore::new())),
            diagnostic: None,
            secrets: vec!["not-a-real-password".into(), "not-a-real-enable".into()],
            run_id: run_id.into(),
            project_id: "p1".into(),
            token: ticket.token(),
            progress: ticket.progress(),
            login: crate::device_ledger::login(state, Some("p1"), Some("cred-1")),
            asked: None,
        }
    }

    /// One fake switch collected as `start_collection` runs it, offered
    /// the run's three saved logins in their usual order: two it refuses,
    /// then the one it accepts. The device's log lines, as kept.
    async fn collect_with_three_logins(
        state: &AppState,
        location: SidecarLocation,
        engines: corelens_collect::engine::Choice,
        port: u16,
        run_id: &str,
    ) -> Vec<String> {
        let devices =
            collect_three_logins_with(state, location, engines, port, run_id, |_| {}).await;
        assert_eq!(devices[0].failure, None, "{:?}", devices[0].log);
        devices[0].log.clone()
    }

    /// `collect_with_three_logins`, with the run changed by `change`
    /// before it starts, and the device as the run kept it.
    async fn collect_three_logins_with(
        state: &AppState,
        location: SidecarLocation,
        engines: corelens_collect::engine::Choice,
        port: u16,
        run_id: &str,
        change: impl FnOnce(&mut RunPlan),
    ) -> Vec<cdb::DeviceSummary> {
        use std::sync::Mutex;
        cdb::open_run(
            &state.db.lock().unwrap(),
            run_id,
            "p1",
            "127.0.0.1",
            false,
            None,
            "live",
        )
        .unwrap();
        let ticket = state.jobs.start(crate::jobs::Kind::Collect).unwrap();
        let login = |user: &str, password: &str| Auth {
            username: user.into(),
            password: password.into(),
            enable: None,
            private_key: None,
        };
        let (first, second, third) = (
            login("alpha", "not-a-real-password-a"),
            login("beta", "not-a-real-password-b"),
            login("reader", crate::mcp::fake_device::PASSWORD),
        );
        let mut plan = campus_plan(state, location, port, run_id, Some(1), &ticket);
        plan.targets = vec!["127.0.0.1".into()];
        plan.limits = corelens_collect::follow::Limits {
            max_hops: 0,
            max_devices: 1,
            subnets: Vec::new(),
            follow_anywhere: false,
            login_classes: Vec::new(),
        };
        plan.following = false;
        // Logged in to, recognised and planned: the logins are what is
        // looked at here, not what the switch is then asked.
        plan.options.plan_only = true;
        plan.engines = engines;
        plan.saved = vec![
            ("cred-a".into(), first.clone()),
            ("cred-b".into(), second.clone()),
            ("cred-1".into(), third.clone()),
        ];
        plan.auth = first;
        plan.more_logins = vec![second, third];
        change(&mut plan);
        let events: Mutex<Vec<CollectionEvent>> = Mutex::new(Vec::new());
        let send = |ev: CollectionEvent| events.lock().unwrap().push(ev);
        run_collection(plan, state, &send).await;
        let devices = cdb::list_devices(&state.db.lock().unwrap(), run_id).unwrap();
        assert_eq!(devices.len(), 1, "{devices:?}");
        devices
    }

    /// A live check offers each device on the path the login picked for
    /// the check, then the one that device accepted last time: a device
    /// that takes the fourth of four logins is sent two, not four. Once a
    /// device on the path has refused the picked login and taken another,
    /// the devices after it are not sent the picked one first again.
    #[test]
    fn a_live_check_offers_a_device_its_remembered_login_before_the_other_fallbacks() {
        use super::live_login_order as order;
        // Nothing remembered: the list's own order.
        assert_eq!(order(4, 0, None), [0, 1, 2, 3]);
        // The device accepted the fourth last time.
        let offered = order(4, 0, Some(3));
        assert_eq!(offered, [0, 3, 1, 2]);
        assert_eq!(offered.iter().position(|i| *i == 3), Some(1));
        // The picked login is the remembered one: offered once.
        assert_eq!(order(3, 0, Some(0)), [0, 1, 2]);
        // An earlier device refused the picked login and took the second:
        // this device's own remembered login leads, then that one.
        assert_eq!(order(4, 1, Some(3)), [3, 1, 0, 2]);
        assert_eq!(order(4, 1, None), [1, 0, 2, 3]);
        // A remembered login that is not among those offered changes nothing.
        assert_eq!(order(2, 0, Some(5)), [0, 1]);
        assert!(order(0, 0, None).is_empty());
    }

    /// A step's error is the application's own sentence: it keeps its
    /// words where they name a password or a community, loses every known
    /// secret, the longer of two that overlap first, and a configuration
    /// line it quotes is scrubbed.
    #[test]
    fn a_step_s_error_keeps_its_words_and_loses_every_secret() {
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        cdb::open_run(
            &state.db.lock().unwrap(),
            "run-1",
            "p1",
            "192.0.2.1",
            false,
            None,
            "live",
        )
        .unwrap();
        let step = corelens_catalog::Step {
            id: "show_version".into(),
            cmd: "show version".into(),
            gate: "always".into(),
            because: vec![],
            parser: "raw".into(),
            feeds: vec![],
            weight: corelens_catalog::Weight::Light,
            timeout: 60,
            verified: corelens_catalog::Verified::Docs,
            context: None,
            scope: None,
        };
        let run = corelens_collect::run::DeviceRun {
            host: "192.0.2.1".into(),
            results: vec![corelens_collect::run::StepResult {
                step,
                outcome: corelens_collect::run::CommandOutcome {
                    status: "error".into(),
                    error: Some(
                        "no prompt after the enable password was sent (fixture-secret-long)\nsnmp-server community fake-community-string RO"
                            .into(),
                    ),
                    ..Default::default()
                },
            }],
            ..Default::default()
        };
        let secrets = [
            "fixture-secret".to_string(),
            "fixture-secret-long".to_string(),
        ];
        super::persist_device(&state, "run-1", &run, None, &secrets).unwrap();
        let log = cdb::list_log(&state.db.lock().unwrap(), "run-1", None).unwrap();
        let error = log[0].error.clone().expect("the step's error is kept");
        assert!(
            error.starts_with("no prompt after the enable password was sent ([redacted])"),
            "{error}"
        );
        assert!(
            !error.contains("fake-community-string") && !error.contains("fixture-secret"),
            "{error}"
        );
        assert_eq!(
            super::own_words("login fixture-secret-long refused", &secrets),
            "login [redacted] refused"
        );
    }

    /// A switch that agrees on none of the newer SSH algorithms is refused
    /// once in a run, not once for every session and every login tried on
    /// it; and what the run learned is kept beside the login the switch
    /// accepted, so the next run is not refused at all. A run that forbids
    /// the older algorithms connects with the newer ones alone, and the
    /// switch is no longer remembered as needing the older. Through each
    /// session engine; the sidecar's half is skipped where the development
    /// sidecar is not set up.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_switch_that_needed_the_older_ssh_algorithms_is_remembered_with_its_login() {
        use corelens_collect::engine::Choice;
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
        let no_sidecar = SidecarLocation {
            python: PathBuf::from("/nonexistent/python"),
            cwd: PathBuf::from("/nonexistent"),
            templates_dir: repo.join("resources/templates/ntc"),
        };
        let mut engines = vec![("rust", no_sidecar, Choice::every_os_rust())];
        match dev_sidecar() {
            Some(location) => engines.push(("sidecar", location, Choice::sidecar())),
            None => eprintln!(
                "the sidecar's half is skipped: no development sidecar (sidecar/.venv or CORELENS_SIDECAR_PYTHON)"
            ),
        }
        for (engine, location, choice) in engines {
            let device = crate::mcp::fake_device::FakeDevice::start_old().await;
            let state = crate::mcp::roundtrip::app_state_as("unused", true);
            crate::discovery::save_two_refused_logins(&state);
            let noted =
                || crate::db::hosts_needing_older_ssh(&state.db.lock().unwrap(), "p1").unwrap();
            let refusals = |log: &[String]| {
                log.iter()
                    .filter(|l| l.contains("agreed on none of the newer SSH algorithms"))
                    .count()
            };

            // Two logins it refuses and one it takes, then two sessions
            // with that one: refused for its algorithms once, on the
            // first connection of them all.
            let devices = collect_three_logins_with(
                &state,
                location.clone(),
                choice.clone(),
                device.port,
                "run-1",
                |_| {},
            )
            .await;
            assert_eq!(devices[0].failure, None, "{engine}: {:?}", devices[0].log);
            assert_eq!(
                device
                    .logins_offered()
                    .iter()
                    .filter(|u| *u == "alpha")
                    .count(),
                1,
                "{engine}"
            );
            assert_eq!(
                device.connections(),
                5,
                "{engine}: one refused for its algorithms, one for each refused login, \
                 the session that identified it and the catalog's own: {:?}",
                devices[0].log
            );
            assert_eq!(noted(), ["127.0.0.1"], "{engine}");

            // The next run: the login it took, and the older algorithms,
            // from its first connection.
            let seen = device.connections();
            let devices = collect_three_logins_with(
                &state,
                location.clone(),
                choice.clone(),
                device.port,
                "run-2",
                |_| {},
            )
            .await;
            let log = &devices[0].log;
            assert_eq!(devices[0].failure, None, "{engine}: {log:?}");
            assert_eq!(refusals(log), 0, "{engine}: {log:?}");
            assert!(
                log.iter().any(|l| l
                    == "older SSH algorithms offered to 127.0.0.1 at once: it agreed on none of the newer ones on an earlier run"),
                "{engine}: {log:?}"
            );
            assert_eq!(
                device.connections() - seen,
                2,
                "{engine}: a connection for each session and none refused: {log:?}"
            );

            // Forbidden: the newer ones alone, and nothing noted after.
            let seen = device.connections();
            let devices =
                collect_three_logins_with(&state, location, choice, device.port, "run-3", |plan| {
                    plan.options.forbid_older_ssh = true
                })
                .await;
            let log = &devices[0].log;
            assert_eq!(
                devices[0].failure.as_deref(),
                Some("error"),
                "{engine}: {log:?}"
            );
            assert_eq!(device.connections() - seen, 1, "{engine}: {log:?}");
            assert!(
                log.iter().any(|l| l.contains(
                    "needed the older SSH algorithms on an earlier run; they are not allowed in this run"
                )),
                "{engine}: {log:?}"
            );
            assert!(noted().is_empty(), "{engine}: {:?}", noted());
            assert_eq!(
                crate::db::accepted_logins(&state.db.lock().unwrap(), "p1")
                    .unwrap()
                    .get("127.0.0.1")
                    .map(String::as_str),
                Some("cred-1"),
                "{engine}: the login it accepted is still remembered"
            );
        }
    }

    /// A device is offered the login it accepted last time before any
    /// other. Every run used to offer the saved logins in one order, so a
    /// device that takes the third was sent the two it refuses on every
    /// run: two failed logins a run in its own log, and on a device that
    /// locks an account after a few, a lockout. What is kept is the saved
    /// login's id by the device's address and name; a remembered login the
    /// device now refuses falls back to the others in their usual order,
    /// and what is remembered moves to the one it takes. Through each
    /// session engine, which get the one order decided above them; the
    /// sidecar's half is skipped where the development sidecar is not set up.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_device_is_offered_the_login_it_accepted_last_time_first() {
        use corelens_collect::engine::Choice;
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
        let no_sidecar = SidecarLocation {
            python: PathBuf::from("/nonexistent/python"),
            cwd: PathBuf::from("/nonexistent"),
            templates_dir: repo.join("resources/templates/ntc"),
        };
        let mut engines = vec![("rust", no_sidecar, Choice::every_os_rust())];
        match dev_sidecar() {
            Some(location) => engines.push(("sidecar", location, Choice::sidecar())),
            None => eprintln!(
                "the sidecar's half is skipped: no development sidecar (sidecar/.venv or CORELENS_SIDECAR_PYTHON)"
            ),
        }
        for (engine, location, choice) in engines {
            let device = crate::mcp::fake_device::FakeDevice::start().await;
            let state = crate::mcp::roundtrip::app_state_as("unused", true);
            crate::discovery::save_two_refused_logins(&state);
            let remembered =
                || crate::db::accepted_logins(&state.db.lock().unwrap(), "p1").unwrap();
            // What the switch was offered since `from`, a login repeated
            // for the same account's next session counted once.
            let offered_since = |from: usize| {
                let mut users = device.logins_offered()[from..].to_vec();
                users.dedup();
                users
            };
            let said_first = |log: &[String]| {
                log.iter()
                    .any(|l| l == "the login this device accepted last time was offered first")
            };

            // Nothing is remembered yet: the usual order, two refusals.
            let started = std::time::Instant::now();
            let log = collect_with_three_logins(
                &state,
                location.clone(),
                choice.clone(),
                device.port,
                "run-1",
            )
            .await;
            assert_eq!(offered_since(0), ["alpha", "beta", "reader"], "{engine}");
            // Each refusal is known when the switch refuses, whichever
            // engine asked: this switch's refusal no longer lists the
            // password method, and a session that then waited out the
            // login wait took two of them here.
            let login_wait = std::time::Duration::from_millis(RunOptions::default().auth_ms);
            assert!(
                started.elapsed() < login_wait,
                "{engine}: two refused logins took {:?}, with a login wait of {login_wait:?}",
                started.elapsed()
            );
            assert!(!said_first(&log), "{engine}: {log:?}");
            let kept = remembered();
            assert_eq!(
                kept.get("127.0.0.1").map(String::as_str),
                Some("cred-1"),
                "{engine}"
            );
            assert_eq!(
                kept.get("sw1").map(String::as_str),
                Some("cred-1"),
                "{engine}: by the name on its prompt too"
            );

            // The next run offers it that login first, and no other.
            let seen = device.logins_offered().len();
            let log = collect_with_three_logins(
                &state,
                location.clone(),
                choice.clone(),
                device.port,
                "run-2",
            )
            .await;
            assert_eq!(offered_since(seen), ["reader"], "{engine}");
            assert!(said_first(&log), "{engine}: {log:?}");

            // What is remembered is a login the switch refuses now: it is
            // offered first, the others follow in their usual order, and
            // the one it takes is remembered in its place.
            {
                let conn = state.db.lock().unwrap();
                for host in ["127.0.0.1", "sw1"] {
                    crate::db::remember_accepted_login(&conn, "p1", host, "cred-b", 5).unwrap();
                }
            }
            let seen = device.logins_offered().len();
            let log = collect_with_three_logins(
                &state,
                location.clone(),
                choice.clone(),
                device.port,
                "run-3",
            )
            .await;
            assert_eq!(offered_since(seen), ["beta", "alpha", "reader"], "{engine}");
            assert!(said_first(&log), "{engine}: {log:?}");
            assert_eq!(
                remembered().get("127.0.0.1").map(String::as_str),
                Some("cred-1"),
                "{engine}: the memory moved to the login it took"
            );

            // A login the project no longer keeps is not offered for
            // having been accepted once: the usual order.
            {
                let conn = state.db.lock().unwrap();
                crate::db::remember_accepted_login(&conn, "p1", "127.0.0.1", "cred-gone", 6)
                    .unwrap();
            }
            let seen = device.logins_offered().len();
            let log =
                collect_with_three_logins(&state, location, choice, device.port, "run-4").await;
            assert_eq!(offered_since(seen), ["alpha", "beta", "reader"], "{engine}");
            assert!(!said_first(&log), "{engine}: {log:?}");
            // Nothing kept names an account or holds a secret.
            let conn = state.db.lock().unwrap();
            let all: String = conn
                .query_row(
                    "SELECT group_concat(host || ' ' || credential_id, ' ') FROM accepted_logins",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            for word in ["reader", "alpha", crate::mcp::fake_device::PASSWORD] {
                assert!(!all.contains(word), "{engine}: {all}");
            }
        }
    }

    /// A login one engine found is the first the other offers: a
    /// collection after a crawl, and a crawl after a collection, each
    /// offer the switch the login it took and no other.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_login_one_engine_found_is_the_first_the_other_offers() {
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
        let location = SidecarLocation {
            python: PathBuf::from("/nonexistent/python"),
            cwd: PathBuf::from("/nonexistent"),
            templates_dir: repo.join("resources/templates/ntc"),
        };
        let rust = corelens_collect::engine::Choice::every_os_rust;
        let deduped = |mut users: Vec<String>| {
            users.dedup();
            users
        };

        // The crawler first, then the collector.
        let device = crate::mcp::fake_device::FakeDevice::start().await;
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        crate::discovery::save_two_refused_logins(&state);
        let result = crate::discovery::crawl_with_three_logins(&state, device.port).await;
        assert_eq!(result.devices.len(), 1, "{:?}", result.failures);
        assert_eq!(device.logins_offered(), ["alpha", "beta", "reader"]);
        let seen = device.logins_offered().len();
        let log =
            collect_with_three_logins(&state, location.clone(), rust(), device.port, "run-1").await;
        assert_eq!(
            deduped(device.logins_offered()[seen..].to_vec()),
            ["reader"],
            "{log:?}"
        );

        // The collector first, then the crawler.
        let device = crate::mcp::fake_device::FakeDevice::start().await;
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        crate::discovery::save_two_refused_logins(&state);
        collect_with_three_logins(&state, location, rust(), device.port, "run-1").await;
        assert_eq!(
            deduped(device.logins_offered()),
            ["alpha", "beta", "reader"]
        );
        let seen = device.logins_offered().len();
        let result = crate::discovery::crawl_with_three_logins(&state, device.port).await;
        assert_eq!(result.devices.len(), 1, "{:?}", result.failures);
        assert_eq!(device.logins_offered()[seen..], ["reader"]);
    }

    /// The order a device's logins are offered in once one is remembered
    /// for it: behind the logins a rule gives the device itself, ahead of
    /// every other, each login still offered once; and what a device's
    /// answer leaves remembered.
    #[test]
    fn the_remembered_login_goes_behind_a_devices_own_and_ahead_of_the_rest() {
        let rules = vec![
            rule("subnet", "192.0.2.0/24", "cred-branch", "branch"),
            rule("device", "192.0.2.20", "cred-own", "own"),
        ];
        let first = auth("everyone");
        let more = vec![auth("spare"), auth("typed")];
        let saved = vec![
            ("cred-first".to_string(), auth("everyone")),
            ("cred-spare".to_string(), auth("spare")),
        ];
        let order = |address: &str, remembered: Option<&str>| {
            let (logins, at) = super::logins_remembering(
                &rules,
                &super::Said::default(),
                address,
                &first,
                &more,
                &saved,
                remembered,
            );
            (
                logins
                    .iter()
                    .map(|l| l.auth.username.clone())
                    .collect::<Vec<_>>(),
                at,
            )
        };
        let users = |list: &[&str]| list.iter().map(|u| u.to_string()).collect::<Vec<_>>();
        // Nothing remembered: the usual order.
        assert_eq!(
            order("192.0.2.20", None),
            (
                users(&["own", "branch", "everyone", "spare", "typed"]),
                None
            )
        );
        // The device's own login stays first; the remembered one is next.
        assert_eq!(
            order("192.0.2.20", Some("cred-spare")),
            (
                users(&["own", "spare", "branch", "everyone", "typed"]),
                Some(1)
            )
        );
        // No login of its own: the remembered one leads, ahead of the subnet's rule.
        assert_eq!(
            order("192.0.2.30", Some("cred-first")),
            (users(&["everyone", "branch", "spare", "typed"]), Some(0))
        );
        // A rule's login remembered where the rule still covers the device.
        assert_eq!(
            order("192.0.2.30", Some("cred-branch")),
            (users(&["branch", "everyone", "spare", "typed"]), Some(0))
        );
        // The rule no longer covers this device, or the login is gone: not
        // offered because it was accepted once.
        assert_eq!(
            order("198.51.100.9", Some("cred-branch")),
            (users(&["everyone", "spare", "typed"]), None)
        );
        assert_eq!(
            order("198.51.100.9", Some("cred-deleted")),
            (users(&["everyone", "spare", "typed"]), None)
        );

        // Each login offered is named by the saved login it is; a typed one by none.
        let (logins, at) = super::logins_remembering(
            &rules,
            &super::Said::default(),
            "192.0.2.30",
            &first,
            &more,
            &saved,
            Some("cred-first"),
        );
        let ids: Vec<Option<&str>> = logins.iter().map(|l| l.saved.as_deref()).collect();
        assert_eq!(
            ids,
            [
                Some("cred-first"),
                Some("cred-branch"),
                Some("cred-spare"),
                None
            ]
        );
        let ended = |logged_in: bool, failure: Option<&str>| DeviceRun {
            logged_in,
            failure: failure.map(str::to_string),
            ..Default::default()
        };
        use super::{what_to_remember, Remember};
        // It took the remembered login, or another saved one.
        assert_eq!(
            what_to_remember(&logins, 0, at, &ended(true, None)),
            Remember::Login("cred-first")
        );
        assert_eq!(
            what_to_remember(&logins, 2, at, &ended(true, Some("unrecognised"))),
            Remember::Login("cred-spare")
        );
        // It refused the remembered login and took the typed one, or none.
        assert_eq!(
            what_to_remember(&logins, 3, at, &ended(true, None)),
            Remember::Forget
        );
        assert_eq!(
            what_to_remember(&logins, 3, at, &ended(false, Some("auth"))),
            Remember::Forget
        );
        // It did not answer: nothing was refused, nothing changes.
        assert_eq!(
            what_to_remember(&logins, 0, at, &ended(false, Some("timeout"))),
            Remember::Keep
        );
        // It was never offered a remembered login and took a typed one.
        assert_eq!(
            what_to_remember(&logins, 3, None, &ended(true, None)),
            Remember::Keep
        );
    }

    /// The most devices in flight at once, from a run's events, and the
    /// order they started in.
    fn in_flight_of(events: &[CollectionEvent]) -> (usize, Vec<String>) {
        let (mut flying, mut most) = (0usize, 0usize);
        let mut order = Vec::new();
        for ev in events {
            match ev {
                CollectionEvent::Device { phase, host, .. } if phase == "connecting" => {
                    flying += 1;
                    most = most.max(flying);
                    order.push(host.clone());
                }
                CollectionEvent::DeviceDone { .. } => flying -= 1,
                _ => {}
            }
        }
        (most, order)
    }

    /// A run that asks for fewer devices at once is held to it: two at
    /// once at most when it asks for two; with one, one after another in
    /// the order they were named. Each collects the whole campus, and its
    /// ledger record says how many at once it ran.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_campus_is_collected_as_many_at_once_as_the_run_asks() {
        use std::sync::Mutex;
        let Some(location) = dev_sidecar() else {
            eprintln!("skipped: no development sidecar (sidecar/.venv or CORELENS_SIDECAR_PYTHON)");
            return;
        };
        let net = crate::diagnose::score::network("campus");
        let sim = corelens_sim::Simulator::start(&net, None, 0).await.unwrap();
        for (at_once, run_id) in [(2usize, "run-two"), (1, "run-one")] {
            let state = crate::mcp::roundtrip::app_state_as("unused", true);
            cdb::open_run(
                &state.db.lock().unwrap(),
                run_id,
                "p1",
                "127.31.1.1",
                false,
                None,
                "live",
            )
            .unwrap();
            let ticket = state.jobs.start(crate::jobs::Kind::Collect).unwrap();
            let plan = campus_plan(
                &state,
                location.clone(),
                sim.port(),
                run_id,
                Some(at_once),
                &ticket,
            );
            let events: Mutex<Vec<CollectionEvent>> = Mutex::new(Vec::new());
            let send = |ev: CollectionEvent| events.lock().unwrap().push(ev);
            run_collection(plan, &state, &send).await;
            let events = events.into_inner().unwrap();
            let finished = events.iter().find_map(|ev| match ev {
                CollectionEvent::Finished {
                    devices,
                    failed,
                    cancelled,
                    ..
                } => Some((*devices, *failed, *cancelled)),
                _ => None,
            });
            assert_eq!(finished, Some((7, 0, false)), "{at_once} at once");
            let (most, order) = in_flight_of(&events);
            assert_eq!(most, at_once, "asked for {at_once} at once");
            if at_once == 1 {
                assert_eq!(order, CAMPUS_SWITCHES, "one after another, as named");
            }
            let conn = state.db.lock().unwrap();
            let records =
                crate::mcp::ledger::records(&conn, &crate::mcp::ledger::project_chain("p1"))
                    .unwrap();
            let started = &records
                .iter()
                .find(|r| r.1 == "collection.started")
                .unwrap()
                .3;
            assert_eq!(started["atOnce"], json!(at_once));
            assert_eq!(started["secondFactor"], json!(false));
        }
    }

    /// A preview of the plan logs in, recognises and plans, and stops: a
    /// device whose SSH session did not open is not read over SNMP instead,
    /// and no API is asked, though the run was given both logins.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_plan_preview_reads_nothing_over_snmp_or_an_api() {
        use std::sync::Mutex;
        let Some(location) = dev_sidecar() else {
            eprintln!("skipped: no development sidecar (sidecar/.venv or CORELENS_SIDECAR_PYTHON)");
            return;
        };
        let net = crate::diagnose::score::network("campus");
        let sim = corelens_sim::Simulator::start(&net, None, 0).await.unwrap();
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        cdb::open_run(
            &state.db.lock().unwrap(),
            "run-preview",
            "p1",
            "127.31.1.99",
            false,
            None,
            "live",
        )
        .unwrap();
        let ticket = state.jobs.start(crate::jobs::Kind::Collect).unwrap();
        let mut plan = campus_plan(
            &state,
            location,
            sim.port(),
            "run-preview",
            Some(1),
            &ticket,
        );
        // Nothing listens on this address, so its SSH session does not open.
        plan.targets = vec!["127.31.1.99".into()];
        plan.options.plan_only = true;
        plan.snmp_auth = Some(corelens_discover::snmp::SnmpAuth::V2c {
            community: "not-a-real-community".into(),
        });
        let events: Mutex<Vec<CollectionEvent>> = Mutex::new(Vec::new());
        let send = |ev: CollectionEvent| events.lock().unwrap().push(ev);
        run_collection(plan, &state, &send).await;
        let devices = cdb::list_devices(&state.db.lock().unwrap(), "run-preview").unwrap();
        assert_eq!(devices.len(), 1, "{devices:?}");
        assert!(devices[0].failure.is_some(), "{devices:?}");
        assert!(
            !devices[0].log.iter().any(|l| l.contains("SNMP")),
            "{:?}",
            devices[0].log
        );
    }

    /// A range among the targets is swept for the login port before any
    /// device is dialled, and the addresses that answer are collected at
    /// hop 0 after the targets named singly: here after the one address,
    /// which names two of them as its neighbours. The silent addresses of
    /// the range are never dialled. A subnet limit that leaves the range
    /// out does not hold its answers back, since the range was named, as
    /// an address named outside the limit is still dialled.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_range_among_the_targets_is_swept_and_what_answers_is_collected_in_its_place() {
        use std::sync::Mutex;
        let Some(location) = dev_sidecar() else {
            eprintln!("skipped: no development sidecar (sidecar/.venv or CORELENS_SIDECAR_PYTHON)");
            return;
        };
        let net = crate::diagnose::score::network("campus");
        let sim = corelens_sim::Simulator::start(&net, None, 0).await.unwrap();
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        cdb::open_run(
            &state.db.lock().unwrap(),
            "run-range",
            "p1",
            "127.31.1.0/28, 127.31.1.21",
            false,
            None,
            "live",
        )
        .unwrap();
        let ticket = state.jobs.start(crate::jobs::Kind::Collect).unwrap();
        let mut plan = campus_plan(&state, location, sim.port(), "run-range", Some(1), &ticket);
        // 127.31.1.1 to .14: the two cores and two distribution switches
        // answer; the other ten addresses have nothing listening.
        plan.targets = vec!["127.31.1.0/28".into(), "127.31.1.21".into()];
        plan.limits.subnets = vec![corelens_collect::follow::parse_subnet("192.0.2.0/24").unwrap()];
        let events: Mutex<Vec<CollectionEvent>> = Mutex::new(Vec::new());
        let send = |ev: CollectionEvent| events.lock().unwrap().push(ev);
        run_collection(plan, &state, &send).await;
        let events = events.into_inner().unwrap();
        let finished = events.iter().find_map(|ev| match ev {
            CollectionEvent::Finished {
                devices,
                failed,
                cancelled,
                ..
            } => Some((*devices, *failed, *cancelled)),
            _ => None,
        });
        assert_eq!(
            finished,
            Some((5, 0, false)),
            "{}",
            serde_json::to_string(&events).unwrap_or_default()
        );
        let swept: Vec<(String, u32, usize)> = events
            .iter()
            .filter_map(|ev| match ev {
                CollectionEvent::Scanned {
                    subnet,
                    tried,
                    answered,
                    ..
                } => Some((subnet.clone(), *tried, *answered)),
                _ => None,
            })
            .collect();
        assert_eq!(swept, vec![("127.31.1.0/28".to_string(), 14, 4)]);
        let (_, order) = in_flight_of(&events);
        assert_eq!(
            order,
            [
                "127.31.1.21",
                "127.31.1.1",
                "127.31.1.2",
                "127.31.1.11",
                "127.31.1.12"
            ],
            "the address named singly, then the range's answers"
        );
        // Nothing was logged in to on an address that did not answer, and
        // the two access switches outside the range and unnamed were left alone.
        let logins = sim.ssh_logins();
        for name in ["ACC-2", "ACC-3"] {
            assert!(!logins.iter().any(|n| n == name), "{name}: {logins:?}");
        }
        for name in ["CORE-1", "CORE-2", "DIST-1", "DIST-2", "ACC-1"] {
            assert!(logins.iter().any(|n| n == name), "{name}: {logins:?}");
        }
        // The topology's hop 0 is the range's answers and the address.
        let built = store_topology(&state.db.lock().unwrap(), "run-range", None).unwrap();
        let mut first: Vec<&str> = built
            .devices
            .iter()
            .filter(|d| d.hops == 0)
            .map(|d| d.hostname.as_str())
            .collect();
        first.sort_unstable();
        assert_eq!(first, ["ACC-1", "CORE-1", "CORE-2", "DIST-1", "DIST-2"]);
    }

    /// A range among the targets is taken as the classic crawler takes a
    /// range seed: up to a /20, refused beyond it or when it is no range,
    /// each range once.
    #[test]
    fn a_target_range_is_held_to_a_slash_20() {
        let ranges =
            |t: &[&str]| target_ranges(&t.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let got = ranges(&[
            "192.0.2.1",
            "198.51.100.0/20",
            "192.0.2.0/24",
            "192.0.2.0/24",
        ])
        .unwrap();
        assert_eq!(
            got.iter()
                .map(|c| format!("{}/{}", c.network(), c.prefix()))
                .collect::<Vec<_>>(),
            ["198.51.96.0/20", "192.0.2.0/24"]
        );
        let e = ranges(&["198.51.100.0/19"]).unwrap_err();
        assert!(
            e.contains("198.51.100.0/19") && e.contains("larger than a /20"),
            "{e}"
        );
        let e = ranges(&["192.0.2.0/33"]).unwrap_err();
        assert!(e.starts_with("192.0.2.0/33"), "{e}");
        assert!(ranges(&["192.0.2.1", "core-sw1.example.test"])
            .unwrap()
            .is_empty());
    }

    /// The seeds a run dials: each range replaced, where it was named, by
    /// the addresses in it that answered; a range nothing answered in
    /// leaves nothing behind.
    /// A range is swept on the ports its devices are logged in on: over
    /// telnet, telnet's; with telnet after SSH, both, and a device that
    /// answered on either is one seed, in address order.
    #[test]
    fn a_range_is_swept_on_the_ports_the_run_logs_in_on() {
        use corelens_collect::run::Transport;
        assert_eq!(Transport::Ssh.login_ports(22), [22]);
        assert_eq!(Transport::Telnet.login_ports(22), [23]);
        assert_eq!(Transport::SshThenTelnet.login_ports(22), [22, 23]);
        assert_eq!(Transport::Telnet.login_ports(2222), [2222]);
        assert_eq!(Transport::SshThenTelnet.login_ports(2222), [2222]);
        let scan = |subnet: &str, tried: u32, answered: &[&str]| {
            corelens_discover::subnetscan::SubnetScan {
                subnet: subnet.into(),
                tried,
                answered: answered.iter().map(|a| a.to_string()).collect(),
            }
        };
        let merged = merge_scans(vec![
            vec![
                scan("198.51.100.0/29", 6, &["198.51.100.2", "198.51.100.5"]),
                scan("192.0.2.0/30", 2, &[]),
            ],
            vec![
                scan("198.51.100.0/29", 6, &["198.51.100.3", "198.51.100.5"]),
                scan("192.0.2.0/30", 2, &["192.0.2.1"]),
            ],
        ]);
        let got: Vec<(String, u32, Vec<String>)> = merged
            .into_iter()
            .map(|s| (s.subnet, s.tried, s.answered))
            .collect();
        assert_eq!(
            got,
            vec![
                (
                    "198.51.100.0/29".to_string(),
                    6,
                    vec![
                        "198.51.100.2".to_string(),
                        "198.51.100.3".to_string(),
                        "198.51.100.5".to_string()
                    ]
                ),
                ("192.0.2.0/30".to_string(), 2, vec!["192.0.2.1".to_string()]),
            ]
        );
    }

    #[test]
    fn a_range_s_answers_come_after_the_targets_named_singly() {
        let targets: Vec<String> = ["192.0.2.9", "198.51.100.0/29", "192.0.2.0/30", "192.0.2.1"]
            .map(String::from)
            .to_vec();
        let scans = vec![
            corelens_discover::subnetscan::SubnetScan {
                subnet: "198.51.100.0/29".into(),
                tried: 6,
                answered: vec!["198.51.100.2".into(), "198.51.100.5".into()],
            },
            corelens_discover::subnetscan::SubnetScan {
                subnet: "192.0.2.0/30".into(),
                tried: 2,
                answered: Vec::new(),
            },
        ];
        let scans = [
            scans,
            vec![corelens_discover::subnetscan::SubnetScan {
                subnet: "192.0.2.8/30".into(),
                tried: 2,
                answered: vec!["192.0.2.9".into(), "192.0.2.10".into()],
            }],
        ]
        .concat();
        let targets = [targets, vec!["192.0.2.8/30".to_string()]].concat();
        let (named, answers) = seeds_and_range_answers(&targets, &scans);
        assert_eq!(named, ["192.0.2.9", "192.0.2.1"]);
        assert_eq!(
            answers,
            ["198.51.100.2", "198.51.100.5", "192.0.2.10"],
            "after the named targets, and no named target twice"
        );
        // The topology's hop 0: a range stands for what was collected in it.
        assert_eq!(
            seed_hosts(
                "192.0.2.9, 198.51.100.0/29",
                &["198.51.100.5".to_string(), "203.0.113.1".to_string()]
            ),
            ["192.0.2.9", "198.51.100.5"]
        );
    }

    /// The devices a session is held against are the chain it would take:
    /// none without hopping, none through a parent of unknown platform or
    /// one with no ssh client, otherwise the parent's own chain and the
    /// parent; and wherever a chain is named, the hop to the next device
    /// can be spelled, so the session takes exactly that chain.
    #[test]
    fn a_session_is_held_against_the_chain_it_takes() {
        use corelens_collect::run::ViaHop;
        use std::collections::HashMap;
        let hop = |host: &str| ViaHop {
            host: host.into(),
            port: 22,
            known_host_key: None,
            hop_command: "ssh x".into(),
            jump_login: None,
        };
        let found_by: HashMap<String, String> = [
            ("leaf".to_string(), "spine".to_string()),
            ("ap".to_string(), "wlc".to_string()),
            ("odd".to_string(), "unknown".to_string()),
        ]
        .into();
        let reached: HashMap<String, (Vec<ViaHop>, Option<String>)> = [
            (
                "spine".to_string(),
                (vec![hop("edge")], Some("cisco_nxos".to_string())),
            ),
            (
                "wlc".to_string(),
                (vec![], Some("cisco_wlc_aireos".to_string())),
            ),
            ("unknown".to_string(), (vec![], None)),
        ]
        .into();
        assert!(via_hosts(false, &found_by, &reached, "leaf").is_empty());
        assert_eq!(
            via_hosts(true, &found_by, &reached, "leaf"),
            vec!["edge", "spine"]
        );
        assert!(
            via_hosts(true, &found_by, &reached, "ap").is_empty(),
            "a controller has no ssh client"
        );
        assert!(
            via_hosts(true, &found_by, &reached, "odd").is_empty(),
            "a parent of unknown platform"
        );
        assert!(
            via_hosts(true, &found_by, &reached, "seed").is_empty(),
            "a seed was found by nobody"
        );
        for (parent, (_, os)) in &reached {
            let named = found_by
                .iter()
                .filter(|(_, p)| *p == parent)
                .any(|(child, _)| !via_hosts(true, &found_by, &reached, child).is_empty());
            let spelled = os
                .as_deref()
                .and_then(|os| corelens_collect::run::hop_command(os, "u", "next"))
                .is_some();
            assert_eq!(named, spelled, "{parent}: held and taken agree");
        }
    }

    /// A jump server whose key is known carries a tunnel for every device
    /// behind it at once, so no session is held against it; one whose key
    /// is not known yet is held by the one session taking it, apart from
    /// its address as a device. The devices typed on after it are held as
    /// before. A device found through one reached behind the jump server
    /// takes that device, the jump server's hold being the run's to add.
    #[test]
    fn a_jump_server_is_held_only_until_its_key_is_known() {
        use corelens_collect::run::ViaHop;
        use std::collections::HashMap;
        let jump = |known: Option<&str>| {
            ViaHop::jump_server(
                "192.0.2.5",
                22,
                known.map(str::to_string),
                Auth {
                    username: "jumper".into(),
                    password: "jump-fixture".into(),
                    enable: None,
                    private_key: None,
                },
            )
        };
        let typed = ViaHop {
            host: "edge".into(),
            port: 22,
            known_host_key: None,
            hop_command: "ssh x".into(),
            jump_login: None,
        };
        let known = jump(Some("SHA256:fixture"));
        assert!(held_via(std::slice::from_ref(&known)).is_empty());
        assert_eq!(held_via(&[known.clone(), typed.clone()]), vec!["edge"]);
        let unknown = jump(None);
        assert_eq!(
            held_via(std::slice::from_ref(&unknown)),
            vec!["jump server 192.0.2.5:22"]
        );
        assert_eq!(
            held_via(&[unknown.clone(), typed]),
            vec!["edge", "jump server 192.0.2.5:22"]
        );
        let found_by: HashMap<String, String> = [("leaf".to_string(), "spine".to_string())].into();
        let reached: HashMap<String, (Vec<ViaHop>, Option<String>)> = [(
            "spine".to_string(),
            (vec![unknown], Some("cisco_nxos".to_string())),
        )]
        .into();
        assert_eq!(via_hosts(true, &found_by, &reached, "leaf"), vec!["spine"]);
    }

    /// A device reached only through a jump server is never read straight
    /// from this machine: no SNMP fallback, and no call to its own API. An
    /// FTD behind one still has its FMC asked, which is not the device.
    #[test]
    fn a_device_behind_a_jump_server_is_never_read_straight_from_here() {
        use corelens_collect::run::ViaHop;
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
        let catalogs = corelens_catalog::load_dir(&repo.join("resources/catalog")).unwrap();
        let behind = Target {
            host: "198.51.100.9".into(),
            port: 22,
            via: vec![ViaHop::jump_server(
                "192.0.2.5",
                22,
                None,
                Auth {
                    username: "jumper".into(),
                    password: "jump-fixture".into(),
                    enable: None,
                    private_key: None,
                },
            )],
            ..Default::default()
        };
        let direct = Target {
            host: "198.51.100.9".into(),
            port: 22,
            ..Default::default()
        };
        let run = |os: &str, version: &str| DeviceRun {
            host: "198.51.100.9".into(),
            os: Some(os.into()),
            version_text: version.into(),
            ..Default::default()
        };
        assert_eq!(
            direct_reads(&direct, &run("fortios", ""), &catalogs),
            (true, true)
        );
        assert_eq!(
            direct_reads(&behind, &run("fortios", ""), &catalogs),
            (false, false)
        );
        assert_eq!(
            direct_reads(&behind, &run("panos", ""), &catalogs),
            (false, false)
        );
        assert_eq!(
            direct_reads(
                &behind,
                &run(
                    "cisco_asa",
                    "Cisco Firepower Threat Defense for VMware v7.4"
                ),
                &catalogs
            ),
            (false, true)
        );
        assert_eq!(
            direct_reads(&behind, &run("cisco_ios", ""), &catalogs),
            (false, true)
        );
    }

    /// A login refused after the jump server's key was first seen leaves
    /// that key for the run to remember, whatever the next login's run says.
    #[test]
    fn a_later_login_keeps_the_jump_server_s_first_seen_key() {
        let earlier = DeviceRun {
            jump_host_key: Some("SHA256:first".into()),
            jump_host_key_first_seen: true,
            ..Default::default()
        };
        let mut again = DeviceRun {
            jump_host_key: Some("SHA256:first".into()),
            jump_host_key_first_seen: false,
            ..Default::default()
        };
        carry_jump_key(&earlier, &mut again);
        assert!(again.jump_host_key_first_seen);
        assert_eq!(again.jump_host_key.as_deref(), Some("SHA256:first"));
        let mut refused_at_the_jump = DeviceRun::default();
        carry_jump_key(&earlier, &mut refused_at_the_jump);
        assert!(refused_at_the_jump.jump_host_key_first_seen);
        assert_eq!(
            refused_at_the_jump.jump_host_key.as_deref(),
            Some("SHA256:first")
        );
        let mut known_before = DeviceRun::default();
        carry_jump_key(&DeviceRun::default(), &mut known_before);
        assert!(!known_before.jump_host_key_first_seen);
    }

    /// The jump server's key is remembered when it is new; one another
    /// session was shown meanwhile is never overwritten, and is named.
    #[test]
    fn a_jump_server_s_key_is_never_overwritten_by_another_session_s() {
        use corelens_collect::run::ViaHop;
        let jump = ViaHop::jump_server(
            "192.0.2.5",
            22,
            None,
            Auth {
                username: "jumper".into(),
                password: "jump-fixture".into(),
                enable: None,
                private_key: None,
            },
        );
        let store = std::sync::Mutex::new(corelens_discover::hostkeys::HostKeyStore::default());
        assert_eq!(remember_jump_key(&store, &jump, "SHA256:first"), Ok(true));
        assert_eq!(remember_jump_key(&store, &jump, "SHA256:first"), Ok(false));
        assert_eq!(
            remember_jump_key(&store, &jump, "SHA256:other"),
            Err("SHA256:first".to_string())
        );
        assert_eq!(
            store.lock().unwrap().known("192.0.2.5", 22).as_deref(),
            Some("SHA256:first")
        );
    }

    /// A run's jump server is refused with a bad address or reach or no
    /// login; otherwise its own saved login is opened, its port defaults to
    /// 22 and its secret joins those redacted. Only the Rust session engine
    /// opens the tunnel, and it is the default, so no switch has to be
    /// turned on in Settings first.
    #[test]
    fn a_jump_server_is_checked_before_a_run_starts() {
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        let given = |host: &str, reach: &str, id: &str| JumpServerInput {
            host: host.into(),
            port: None,
            credential_id: id.into(),
            reach: reach.into(),
        };
        let mut secrets = Vec::new();
        for (input, why) in [
            (given("", "", "cred-1"), "not an address"),
            (given("192.0.2.5;x", "", "cred-1"), "not an address"),
            (
                given("192.0.2.5", "198.51.100.0/40", "cred-1"),
                "Reached through",
            ),
            (given("192.0.2.5", "", " "), "saved login"),
        ] {
            let e = open_jump_server(&state, "p1", &input, &mut secrets)
                .err()
                .unwrap();
            assert!(e.contains(why), "{e}");
        }
        assert!(secrets.is_empty(), "nothing opened while refused");
        let jump = open_jump_server(
            &state,
            "p1",
            &given(" 192.0.2.5 ", "198.51.100.0/24", "cred-1"),
            &mut secrets,
        )
        .unwrap();
        assert_eq!((jump.host.as_str(), jump.port), ("192.0.2.5", 22));
        assert_eq!(jump.login.username, "reader");
        assert!(!secrets.is_empty() && secrets.contains(&jump.login.password));
        assert!(jump.reach.covers("198.51.100.20") && !jump.reach.covers("192.0.2.20"));
        let hop = jump.hop(&std::sync::Mutex::new(
            corelens_discover::hostkeys::HostKeyStore::from_pairs([(
                "192.0.2.5:22".to_string(),
                "SHA256:fixture".to_string(),
            )]),
        ));
        assert!(hop.is_jump_server());
        assert_eq!(hop.known_host_key.as_deref(), Some("SHA256:fixture"));
    }

    /// The number at once is the run's, or four, never below one, and never
    /// above eight while any OS goes through the Python sidecar or above
    /// thirty-two with every OS on the Rust session engine. A run that
    /// compares the engines starts a sidecar in every slot whatever the
    /// OSes are on, so it is held to the sidecar's limit.
    #[test]
    fn at_once_is_held_to_the_engines_limit() {
        assert_eq!(at_once_for(None, false, false), 4);
        assert_eq!(at_once_for(None, true, false), 4);
        assert_eq!(at_once_for(Some(0), false, false), 1);
        assert_eq!(at_once_for(Some(2), false, false), 2);
        assert_eq!(at_once_for(Some(16), false, false), 8);
        assert_eq!(at_once_for(Some(16), true, false), 16);
        assert_eq!(at_once_for(Some(64), true, false), 32);
        assert_eq!(at_once_for(Some(16), true, true), 8);
        assert_eq!(at_once_for(Some(64), true, true), 8);
        assert_eq!(at_once_for(Some(2), true, true), 2);
    }

    /// A login waits 20 seconds unless the run says otherwise; behind a
    /// push factor at least 90, since a person approves it; never more
    /// than five minutes.
    #[test]
    fn a_push_factor_waits_for_the_person() {
        assert_eq!(auth_wait_secs(None, false), 20);
        assert_eq!(auth_wait_secs(None, true), 90);
        assert_eq!(auth_wait_secs(Some(30), true), 90);
        assert_eq!(auth_wait_secs(Some(120), true), 120);
        assert_eq!(auth_wait_secs(Some(900), true), 300);
        assert_eq!(auth_wait_secs(Some(0), false), 1);
    }

    /// A collection run as `start_collection` runs it, against the
    /// simulated campus through the real sidecar, its seven switches named
    /// (the simulator answers on loopback addresses, which a run never
    /// follows). Every switch is collected once and stored, the run
    /// finishes, and switches were collected side by side, never more than
    /// the run allows. Skipped where the development sidecar is not set up.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_campus_is_collected_whole_several_switches_at_once() {
        use std::sync::Mutex;
        let Some(location) = dev_sidecar() else {
            eprintln!("skipped: no development sidecar (sidecar/.venv or CORELENS_SIDECAR_PYTHON)");
            return;
        };
        // Every switch takes the test vault's login, which the diagnosis
        // at the end logs in with.
        let net = crate::diagnose::score::network("campus");
        let sim = corelens_sim::Simulator::start(&net, None, 0).await.unwrap();
        // An unlocked vault holding the login the diagnosis below uses.
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        cdb::open_run(
            &state.db.lock().unwrap(),
            "run-c",
            "p1",
            "127.31.1.1",
            false,
            None,
            "live",
        )
        .unwrap();
        let ticket = state.jobs.start(crate::jobs::Kind::Collect).unwrap();
        let plan = campus_plan(&state, location, sim.port(), "run-c", None, &ticket);
        let events: Mutex<Vec<CollectionEvent>> = Mutex::new(Vec::new());
        let send = |ev: CollectionEvent| events.lock().unwrap().push(ev);
        run_collection(plan, &state, &send).await;
        let events = events.into_inner().unwrap();
        let mut flying = 0i32;
        let mut most = 0i32;
        let mut finished = None;
        for ev in &events {
            match ev {
                CollectionEvent::Device { phase, .. } if phase == "connecting" => {
                    flying += 1;
                    most = most.max(flying);
                }
                CollectionEvent::DeviceDone { failure, host, .. } => {
                    assert_eq!(failure.as_deref(), None, "{host} failed");
                    flying -= 1;
                }
                CollectionEvent::Finished {
                    devices,
                    failed,
                    cancelled,
                    ..
                } => finished = Some((*devices, *failed, *cancelled)),
                _ => {}
            }
        }
        // A run that ends early says why only in its Failed event.
        let failed_with: Vec<&str> = events
            .iter()
            .filter_map(|ev| match ev {
                CollectionEvent::Failed { error, .. } => Some(error.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            finished,
            Some((7, 0, false)),
            "the run did not finish; it failed with {failed_with:?}"
        );
        assert!(
            most > 1 && most as usize <= COLLECT_AT_ONCE,
            "at most {most} at once"
        );
        {
            let conn = state.db.lock().unwrap();
            let mut hosts: Vec<String> = cdb::list_devices(&conn, "run-c")
                .unwrap()
                .into_iter()
                .map(|d| d.host)
                .collect();
            hosts.sort();
            assert_eq!(
                hosts,
                vec![
                    "127.31.1.1",
                    "127.31.1.11",
                    "127.31.1.12",
                    "127.31.1.2",
                    "127.31.1.21",
                    "127.31.1.22",
                    "127.31.1.23"
                ]
            );
            assert_eq!(cdb::list_runs(&conn, "p1").unwrap()[0].status, "finished");
            let lldp = cdb::read_table(&conn, "run-c", "neighbor", None).unwrap();
            assert!(
                lldp.len() >= 30,
                "every switch's neighbours were stored: {}",
                lldp.len()
            );
            // The run is in the project's ledger: begun before the first
            // switch was dialled, ended with its count, and nothing of a
            // login or of what a switch answered in either record.
            let records =
                crate::mcp::ledger::records(&conn, &crate::mcp::ledger::project_chain("p1"))
                    .unwrap();
            let kinds: Vec<&str> = records
                .iter()
                .map(|r| r.1.as_str())
                .filter(|k| k.starts_with("collection."))
                .collect();
            assert_eq!(kinds, ["collection.started", "collection.ended"]);
            let started = &records
                .iter()
                .find(|r| r.1 == "collection.started")
                .unwrap()
                .3;
            assert_eq!(started["targets"].as_array().map(Vec::len), Some(7));
            assert_eq!(started["login"]["label"], "reader");
            assert_eq!(started["workspace"], json!(crate::workspaces::UNASSIGNED));
            assert_eq!(
                started["sessionShadow"],
                json!(false),
                "no second login asked for"
            );
            assert_eq!(
                started["sessionEngines"],
                json!("settings"),
                "no engine asked for the run"
            );
            let ended = &records
                .iter()
                .find(|r| r.1 == "collection.ended")
                .unwrap()
                .3;
            assert_eq!(
                (
                    ended["status"].as_str(),
                    ended["devices"].as_u64(),
                    ended["failed"].as_u64()
                ),
                (Some("finished"), Some(7), Some(0))
            );
            let bodies = records
                .iter()
                .filter(|r| r.1.starts_with("collection."))
                .map(|r| r.3.to_string())
                .collect::<Vec<_>>()
                .join("\n");
            for canary in [
                crate::mcp::fake_device::PASSWORD,
                "not-a-real-enable",
                "CORE-1",
                "DIST-1",
                "10.100.0.10",
            ] {
                assert!(
                    !bodies.contains(canary),
                    "{canary} is in the ledger: {bodies}"
                );
            }
            assert!(
                crate::mcp::ledger::verify(&conn, &crate::mcp::ledger::project_chain("p1"))
                    .unwrap()
                    .broken
                    .is_none()
            );
        }
        // The assistants' trace over the run just stored.
        // DIST-1 reaches the server VLAN over both cores, each hop citing the
        // table it was decided by.
        let traced: Value = serde_json::from_str(
            &path_tool(
                &state,
                "p1",
                &serde_json::json!({ "from": "DIST-1", "to": "10.100.0.10" }),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(traced["run"], "run-c");
        let paths = traced["trace"]["forward"]["paths"].as_array().unwrap();
        let delivered: Vec<&Value> = paths
            .iter()
            .filter(|p| p["ending"]["kind"] == "delivered")
            .collect();
        let via: std::collections::BTreeSet<String> = delivered
            .iter()
            .filter_map(|p| {
                p["hops"].as_array()?.get(1)?["device"]
                    .as_str()
                    .map(str::to_string)
            })
            .collect();
        assert_eq!(
            via,
            ["CORE-1".to_string(), "CORE-2".to_string()]
                .into_iter()
                .collect(),
            "{traced:#}"
        );
        assert!(
            delivered
                .iter()
                .flat_map(|p| p["hops"].as_array().unwrap())
                .all(|h| h["matched"]["command"]
                    .as_str()
                    .is_some_and(|c| !c.is_empty())),
            "every hop names what it rests on"
        );
        assert!(path_tool(&state, "p1", &serde_json::json!({ "from": "DIST-1", "to": "10.100.0.10", "run_id": "someone-else" })).is_err(), "only the open project's runs");

        // Diagnose's path scope over the same run: the devices between them
        // are the modeled path's, both cores included, not a walk of the
        // drawn links.
        let package: crate::db::ProjectPackage = serde_json::from_value(json!({
            "meta": { "id": "p1", "name": "Simulated", "customer": "", "site": "HQ", "created_at": 1, "updated_at": 1 },
            "document_version": 1,
            "document": crate::diagnose::score::project_of(&net)
        }))
        .unwrap();
        crate::db::upsert_project(&state.db.lock().unwrap(), &package).unwrap();
        let scope = corelens_diagnose::model::Scope::Path {
            src: "DIST-1".into(),
            dst: "10.100.0.10".into(),
        };
        let resolved = crate::diagnose::resolve(&state, "p1", &scope, None).unwrap();
        let asked: std::collections::BTreeSet<String> = resolved
            .targets
            .iter()
            .map(|t| t.device.label().to_string())
            .collect();
        assert!(
            ["DIST-1", "CORE-1", "CORE-2"]
                .iter()
                .all(|d| asked.contains(*d)),
            "{asked:?}"
        );
        assert!(
            resolved.note.contains("modeled over collection run run-c")
                && resolved.note.contains("equal-cost"),
            "{}",
            resolved.note
        );
        assert!(
            !asked.contains("ACC-1"),
            "a switch off the path is not asked: {asked:?}"
        );

        // The diagnosis itself keeps each equal-cost path as a leg of its
        // own, one entering each core from DIST-1, every hop judged on what
        // its device answered and when.
        let report = crate::diagnose::score::run_on(
            &state,
            sim.port(),
            json!({ "scope": "path", "src": "DIST-1", "dst": "10.100.0.10", "depth": "quick" }),
            None,
        )
        .await;
        let path = report.path.as_ref().expect("a path result");
        assert_eq!(
            path.legs[0]
                .hops
                .iter()
                .map(|h| &h.device)
                .collect::<Vec<_>>(),
            path.hops.iter().map(|h| &h.device).collect::<Vec<_>>(),
            "the first leg is the path's hops"
        );
        let entered = |leg: &corelens_diagnose::model::PathLeg| {
            leg.hops
                .get(1)
                .map(|h| h.device.clone())
                .unwrap_or_default()
        };
        let via: std::collections::BTreeSet<String> = path.legs.iter().map(entered).collect();
        assert_eq!(
            via,
            ["CORE-1".to_string(), "CORE-2".to_string()]
                .into_iter()
                .collect(),
            "{:#?}",
            path.legs
        );
        let second = path
            .legs
            .iter()
            .skip(1)
            .find(|l| entered(l) != entered(&path.legs[0]))
            .unwrap();
        let core = &second.hops[1];
        let read: Vec<&corelens_diagnose::model::HopCheck> = core
            .checks
            .iter()
            .filter(|c| c.what.ends_with(") up"))
            .collect();
        assert!(
            !read.is_empty(),
            "{}'s ports were read: {core:#?}",
            core.device
        );
        assert!(
            read.iter().all(|c| !c.command.is_empty()
                && c.asked_ms >= report.started_ms
                && c.asked_ms <= report.finished_ms),
            "each port check names its command and when it was answered: {read:#?}"
        );
    }

    use crate::collection_db as cdb;
    use corelens_collect::tables::normalise;
    use serde_json::json;

    /// A simulated device's replies as a host folder of captures. Its
    /// structured replies are named as a kept diagnostic names them, after
    /// the command as sent, suffix and all (`show-interface-brief-json.txt`).
    fn captured(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from)
            .unwrap()
            .flatten()
            .filter(|e| e.path().is_file())
        {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }

    /// Capture import needs no sidecar: an NX-OS folder of JSON replies
    /// and a Junos folder of XML replies become a run whose structured
    /// steps were read in Rust into the tables, and a secret in a
    /// structured reply is not in the reply kept with the run.
    #[test]
    fn captures_are_imported_with_no_sidecar() {
        let networks = super::repo_root()
            .unwrap()
            .join("crates/corelens-sim/networks");
        let folder = tempfile::tempdir().unwrap();
        captured(
            &networks.join("fabric/leaf-1"),
            &folder.path().join("leaf-1"),
        );
        captured(
            &networks.join("access-junos/acc-j1"),
            &folder.path().join("acc-j1"),
        );
        // A secret in each kind of structured reply; obviously fake values.
        let edit = |path: std::path::PathBuf, from: &str, to: &str| {
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(text.contains(from), "{}", path.display());
            std::fs::write(&path, text.replacen(from, to, 1)).unwrap();
        };
        edit(
            folder
                .path()
                .join("acc-j1/show-interfaces-terse-display-xml.txt"),
            "<physical-interface>",
            "<physical-interface>\n<authentication-key>not-a-real-xml-secret</authentication-key>",
        );
        edit(
            folder
                .path()
                .join("leaf-1/show-interface-description-json.txt"),
            "{",
            "{\n  \"note\": \"ppp chap password 0 not-a-real-json-secret\",",
        );

        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        let catalogs =
            corelens_catalog::load_dir(&super::repo_root().unwrap().join("resources/catalog"))
                .unwrap();
        let options = super::RunOptions {
            engine: Some(std::sync::Arc::new(corelens_catalog::textfsm::Engine::new(
                super::repo_root().unwrap().join("resources/templates/ntc"),
            ))),
            ..Default::default()
        };
        let (run_id, imported) = super::import_folder(
            &state,
            "p1",
            &folder.path().to_string_lossy(),
            &catalogs,
            &options,
        )
        .unwrap();
        assert_eq!(imported, 2);

        let conn = state.db.lock().unwrap();
        let devices = cdb::list_devices(&conn, &run_id).unwrap();
        let os: std::collections::BTreeMap<String, Option<String>> = devices
            .iter()
            .map(|d| (d.host.clone(), d.os.clone()))
            .collect();
        assert_eq!(
            os.get("leaf-1").cloned().flatten().as_deref(),
            Some("cisco_nxos"),
            "{devices:?}"
        );
        assert_eq!(
            os.get("acc-j1").cloned().flatten().as_deref(),
            Some("juniper_junos"),
            "{devices:?}"
        );
        let log = cdb::list_log(&conn, &run_id, None).unwrap();
        for (host, parser, cmd) in [
            ("leaf-1", "json", "show interface brief | json"),
            ("leaf-1", "json", "show interface description | json"),
            ("acc-j1", "xml", "show interfaces terse | display xml"),
            ("acc-j1", "xml", "show lldp neighbors | display xml"),
        ] {
            let device = devices.iter().find(|d| d.host == host).unwrap();
            let e = log
                .iter()
                .find(|e| e.device_id == device.device_id && e.cmd == cmd)
                .unwrap_or_else(|| {
                    panic!(
                        "{host}: `{cmd}` was not imported: {:?}",
                        log.iter()
                            .filter(|e| e.device_id == device.device_id)
                            .map(|e| (&e.cmd, &e.parser, &e.status, e.rows))
                            .collect::<Vec<_>>()
                    )
                });
            assert_eq!(
                (e.parser.as_str(), e.status.as_str(), e.engine.as_deref()),
                (parser, "ok", Some("rust")),
                "{host} `{cmd}`: {:?}",
                e.error
            );
            assert!(e.rows > 0, "{host} `{cmd}` gave no rows");
        }
        for host in ["leaf-1", "acc-j1"] {
            let device = devices.iter().find(|d| d.host == host).unwrap();
            assert!(
                !cdb::read_table(&conn, &run_id, "interface", Some(&device.device_id))
                    .unwrap()
                    .is_empty(),
                "{host} has interfaces"
            );
        }
        for (host, cmd, secret) in [
            (
                "acc-j1",
                "show interfaces terse | display xml",
                "not-a-real-xml-secret",
            ),
            (
                "leaf-1",
                "show interface description | json",
                "not-a-real-json-secret",
            ),
        ] {
            let device = devices.iter().find(|d| d.host == host).unwrap();
            let e = log
                .iter()
                .find(|e| e.device_id == device.device_id && e.cmd == cmd)
                .unwrap();
            let kept = cdb::read_raw(
                &conn,
                &run_id,
                e.raw_ref.as_deref().expect("the reply is kept"),
            )
            .unwrap()
            .expect("kept");
            assert!(!kept.contains(secret), "{host} `{cmd}` kept: {kept}");
            assert!(
                kept.contains("TABLE_interface") || kept.contains("physical-interface"),
                "the rest of the reply is kept: {kept}"
            );
        }
    }

    /// A capture is read as the sidecar's `parse` read it: what the device
    /// said is never taken for a refusal because it holds the catalog's
    /// words for one. A configuration whose description says "syntax
    /// error" is imported with its rows, not as a command the device
    /// rejected.
    #[test]
    fn a_capture_holding_a_refusal_s_words_is_imported_as_read() {
        let networks = super::repo_root()
            .unwrap()
            .join("crates/corelens-sim/networks");
        let folder = tempfile::tempdir().unwrap();
        captured(
            &networks.join("access-junos/acc-j1"),
            &folder.path().join("acc-j1"),
        );
        let file = folder
            .path()
            .join("acc-j1/show-configuration-interfaces-display-inheritance-display-xml.txt");
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(
            &file,
            text.replacen(
                "<description>to ACC-J2</description>",
                "<description>to ACC-J2 (was syntax error on old uplink)</description>",
                1,
            ),
        )
        .unwrap();
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        let catalogs =
            corelens_catalog::load_dir(&super::repo_root().unwrap().join("resources/catalog"))
                .unwrap();
        let options = super::RunOptions {
            engine: Some(std::sync::Arc::new(corelens_catalog::textfsm::Engine::new(
                super::repo_root().unwrap().join("resources/templates/ntc"),
            ))),
            ..Default::default()
        };
        let (run_id, _) = super::import_folder(
            &state,
            "p1",
            &folder.path().to_string_lossy(),
            &catalogs,
            &options,
        )
        .unwrap();
        let conn = state.db.lock().unwrap();
        let log = cdb::list_log(&conn, &run_id, None).unwrap();
        let cmd = "show configuration interfaces | display inheritance | display xml";
        let e = log.iter().find(|e| e.cmd == cmd).unwrap_or_else(|| {
            panic!(
                "`{cmd}` was not imported: {:?}",
                log.iter().map(|e| &e.cmd).collect::<Vec<_>>()
            )
        });
        assert_eq!(
            (e.status.as_str(), e.error.as_deref()),
            ("ok", None),
            "a capture taken for a refusal"
        );
        assert!(e.rows > 0, "no rows from `{cmd}`");
    }

    /// A kept diagnostic holds each device's own log beside its replies:
    /// why it stopped, each command's status and time, redacted; and a
    /// device that answered nothing still has one saying why.
    #[test]
    fn a_kept_diagnostic_says_why_each_device_stopped_and_how_long_each_command_took() {
        use std::sync::{Arc, Mutex};
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&conn);
        cdb::open_run(&conn, "run-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        let (engine, _rx) = corelens_probe::Engine::new(1);
        let state = crate::AppState {
            engine,
            db: Mutex::new(conn),
            session_id: Mutex::new(None),
            project_id: Mutex::new(None),
            jobs: Arc::new(crate::jobs::Jobs::default()),
            vault_key: Mutex::new(None),
            limiter: crate::ratelimit::RateLimiter::default(),
            sessions: Arc::new(crate::terminal::Sessions::default()),
            export_targets: crate::commands::ExportTargets::default(),
            open_project: Mutex::new(Some("p1".into())),
            open_workspace: Mutex::new(None),
            ledger_keys: crate::mcp::ledger_sign::SigningKeys::in_memory(),
            licence: Arc::new(crate::licence::Licensing::permitting()),
            drafts: Default::default(),
        };
        let step = |cmd: &str| corelens_catalog::Step {
            id: cmd.replace(' ', "_"),
            cmd: cmd.into(),
            gate: "always".into(),
            because: vec![],
            parser: "raw".into(),
            feeds: vec![],
            weight: corelens_catalog::Weight::Light,
            timeout: 60,
            verified: corelens_catalog::Verified::Docs,
            context: None,
            scope: None,
        };
        let secret = "not-a-real-password";
        let run = corelens_collect::run::DeviceRun {
            host: "192.0.2.1".into(),
            os: Some("cisco_ios".into()),
            failure: Some("timeout".into()),
            log: vec![format!("login with {secret} accepted")],
            results: vec![
                corelens_collect::run::StepResult {
                    step: step("show ip ospf neighbor"),
                    outcome: corelens_collect::run::CommandOutcome {
                        status: "ok".into(),
                        raw: "Neighbor ID".into(),
                        duration_ms: 412,
                        engine: Some("rust".into()),
                        ..Default::default()
                    },
                },
                corelens_collect::run::StepResult {
                    step: step("show ip ospf interface brief"),
                    outcome: corelens_collect::run::CommandOutcome {
                        status: "timeout".into(),
                        duration_ms: 60_000,
                        engine: Some("rust".into()),
                        error: Some("timed out; the session is closed".into()),
                        stall: Some(corelens_collect::run::Stall {
                            phase: "prompt".into(),
                            bytes: 120,
                            quiet_ms: 59_000,
                            tail: format!(
                                "Gi1/0/1   1   0  up\nusername admin secret {secret}\n --More-- "
                            ),
                        }),
                        ..Default::default()
                    },
                },
            ],
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        super::persist_device(&state, "run-1", &run, Some(dir.path()), &[secret.into()]).unwrap();
        let text = std::fs::read_to_string(dir.path().join("192.0.2.1/device-log.txt")).unwrap();
        assert!(text.contains("stopped: timeout"), "{text}");
        // Where the command was stuck and how its reply ended, masked.
        assert!(
            text.contains(
                "    stalled: waited for the prompt; 120 bytes arrived, then nothing for 59000 ms\n"
            ),
            "{text}"
        );
        assert!(
            text.contains(
                "    it ended: Gi1/0/1   1   0  up\\nusername [value removed]\\n --More--\n"
            ),
            "{text}"
        );
        assert!(
            text.contains("ok\t412\trust\tshow ip ospf neighbor"),
            "{text}"
        );
        assert!(
            text.contains("timeout\t60000\trust\tshow ip ospf interface brief\ttimed out; the session is closed"),
            "{text}"
        );
        assert!(!text.contains(secret), "the log is redacted: {text}");

        // A device that answered nothing: its folder holds the log alone.
        let silent = corelens_collect::run::DeviceRun {
            host: "192.0.2.2".into(),
            failure: Some("auth".into()),
            log: vec!["the login was refused".into()],
            ..Default::default()
        };
        super::persist_device(&state, "run-1", &silent, Some(dir.path()), &[]).unwrap();
        let text = std::fs::read_to_string(dir.path().join("192.0.2.2/device-log.txt")).unwrap();
        assert!(
            text.contains("stopped: auth") && text.contains("the login was refused"),
            "{text}"
        );
        assert!(text.contains("os: not identified"), "{text}");
    }

    /// With no diagnostic folder asked for, every reply is still kept with
    /// the run, redacted, and the command log points at it.
    #[test]
    fn every_reply_is_kept_with_the_run_redacted_without_a_diagnostic_folder() {
        use std::sync::{Arc, Mutex};
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&conn);
        cdb::open_run(&conn, "run-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        let (engine, _rx) = corelens_probe::Engine::new(1);
        let state = crate::AppState {
            engine,
            db: Mutex::new(conn),
            session_id: Mutex::new(None),
            project_id: Mutex::new(None),
            jobs: Arc::new(crate::jobs::Jobs::default()),
            vault_key: Mutex::new(None),
            limiter: crate::ratelimit::RateLimiter::default(),
            sessions: Arc::new(crate::terminal::Sessions::default()),
            export_targets: crate::commands::ExportTargets::default(),
            open_project: Mutex::new(Some("p1".into())),
            open_workspace: Mutex::new(None),
            ledger_keys: crate::mcp::ledger_sign::SigningKeys::in_memory(),
            licence: Arc::new(crate::licence::Licensing::permitting()),
            drafts: Default::default(),
        };
        let step = corelens_catalog::Step {
            id: "show_running_config".into(),
            cmd: "show running-config".into(),
            gate: "always".into(),
            because: vec![],
            parser: "raw".into(),
            feeds: vec!["raw_config".into()],
            weight: corelens_catalog::Weight::Heavy,
            timeout: 60,
            verified: corelens_catalog::Verified::Docs,
            context: None,
            scope: None,
        };
        let raw = "hostname SW1\nusername admin privilege 15 secret 0 not-a-real-password\nsnmp-server community fake-community-string RO\n";
        let outcome = corelens_collect::run::CommandOutcome {
            status: "ok".into(),
            raw: raw.into(),
            finished_ms: 1_796_000_000_000,
            ..Default::default()
        };
        let run = corelens_collect::run::DeviceRun {
            host: "192.0.2.1".into(),
            results: vec![corelens_collect::run::StepResult { step, outcome }],
            ..Default::default()
        };
        super::persist_device(&state, "run-1", &run, None, &["not-a-real-password".into()])
            .unwrap();
        let conn = state.db.lock().unwrap();
        let log = cdb::list_log(&conn, "run-1", None).unwrap();
        let raw_ref = log[0]
            .raw_ref
            .clone()
            .expect("the log points at the kept reply");
        let kept = cdb::read_raw(&conn, "run-1", &raw_ref)
            .unwrap()
            .expect("kept");
        assert!(kept.contains("hostname SW1"), "{kept}");
        assert!(
            !kept.contains("not-a-real-password") && !kept.contains("fake-community-string"),
            "kept redacted: {kept}"
        );
    }

    /// A project with one finished collection of two switches cabled to
    /// each other, one of which names a third nobody logged in to.
    fn collected(tag: &str) -> (tempfile::TempDir, rusqlite::Connection) {
        let kept = tempfile::tempdir().unwrap();
        let conn = crate::db::open(&kept.path().join(format!("{tag}.db"))).unwrap();
        conn.execute(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1','P',0,0)",
            [],
        )
        .unwrap();
        a_run(&conn, "col-1");
        (kept, conn)
    }

    fn a_run(conn: &rusqlite::Connection, run: &str) {
        cdb::open_run(conn, run, "p1", "192.0.2.1", false, None, "live").unwrap();
        for (dev, host, name, peer, peer_ip, local, remote) in [
            (
                "dev-a",
                "192.0.2.1",
                "SW-A",
                "SW-B",
                "192.0.2.2",
                "Gi1/0/1",
                "Gi1/0/2",
            ),
            (
                "dev-b",
                "192.0.2.2",
                "SW-B",
                "SW-A",
                "192.0.2.1",
                "Gi1/0/2",
                "Gi1/0/1",
            ),
        ] {
            cdb::write_device(
                conn,
                run,
                dev,
                host,
                Some("cisco_ios"),
                Some("switch"),
                &[],
                "",
                &format!("{name}#"),
                None,
                &[],
                None,
                &[],
                None,
            )
            .unwrap();
            cdb::write_row(
                conn,
                run,
                dev,
                "show_version",
                &normalise(
                    "device",
                    &json!({"hostname": name, "serial": format!("FAKE-{name}")}),
                ),
            )
            .unwrap();
            let neighbour = |peer: &str, ip: &str, local: &str, remote: &str| {
                let mut n = normalise(
                    "neighbor",
                    &json!({"neighbor_name": peer, "local_interface": local, "neighbor_interface": remote, "mgmt_address": ip}),
                );
                n.columns.insert("proto".into(), "cdp".into());
                n
            };
            cdb::write_row(
                conn,
                run,
                dev,
                "show_cdp_neighbors_detail",
                &neighbour(peer, peer_ip, local, remote),
            )
            .unwrap();
            if dev == "dev-b" {
                cdb::write_row(
                    conn,
                    run,
                    dev,
                    "show_cdp_neighbors_detail",
                    &neighbour("SW-C", "192.0.2.3", "Gi1/0/3", "Gi1/0/1"),
                )
                .unwrap();
            }
        }
        cdb::finish_run(conn, run, "finished").unwrap();
    }

    fn crawl_runs(conn: &rusqlite::Connection) -> Vec<(String, i64, i64, String)> {
        let mut stmt = conn.prepare("SELECT id, taken_at, devices, status FROM crawl_runs WHERE project_id = 'p1' ORDER BY id").unwrap();
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap();
        rows.map(|r| r.unwrap()).collect()
    }

    fn rule(kind: &str, value: &str, id: &str, user: &str) -> super::Rule {
        use corelens_discover::bindings::{Binding, Scope};
        use corelens_discover::ssh::{Credentials, Secret};
        let login = Credentials {
            username: user.into(),
            password: Secret::new("not-a-password"),
            enable_password: None,
        };
        super::Rule {
            credential_id: id.into(),
            binding: Binding {
                scope: Scope::parse(kind, value).unwrap(),
                ssh: Some(login),
                snmp: None,
            },
        }
    }
    fn auth(user: &str) -> corelens_collect::sidecar::Auth {
        corelens_collect::sidecar::Auth {
            username: user.into(),
            password: "not-a-password".into(),
            enable: None,
            private_key: None,
        }
    }

    /// A device is offered the logins its rules name before the run's own,
    /// the most specific rule first, and each distinct login once. Under
    /// this engine the rules were never sent: a rule written to keep a
    /// wrong login off devices that lock an account after three refusals
    /// did nothing, and every device was offered the run's first login.
    #[test]
    fn a_devices_logins_follow_its_rules_then_the_runs() {
        let rules = vec![
            rule("vendor", "fortiswitch", "cred-forti", "forti"),
            rule("subnet", "192.0.2.0/24", "cred-branch", "branch"),
            rule("device", "edge-fw", "cred-fw", "firewall"),
            // The same login as the run's first, bound again: once is enough.
            rule("subnet", "192.0.2.0/25", "cred-first-again", "everyone"),
        ];
        let first = auth("everyone");
        let more = vec![auth("spare"), auth("branch")];
        let order = |address: &str,
                     name: Option<&str>,
                     platform: Option<&str>|
         -> Vec<(Option<String>, String)> {
            super::logins_for(
                &rules,
                &super::Said {
                    name: name.map(str::to_string),
                    platform: platform.map(str::to_string),
                },
                address,
                &first,
                &more,
            )
            .into_iter()
            .map(|l| (l.rule, l.auth.username))
            .collect()
        };
        let some = |s: &str| Some(s.to_string());
        // In the branch subnet: the narrower subnet's rule, then the wider, then the run's that are left.
        assert_eq!(
            order("192.0.2.20", None, None),
            vec![
                (some("cred-first-again"), "everyone".into()),
                (some("cred-branch"), "branch".into()),
                (None, "spare".into())
            ]
        );
        // The firewall by the name a neighbour gave it, and its platform's rule after its own.
        assert_eq!(
            order("192.0.2.200", Some("EDGE-FW"), Some("FortiSwitch-248E")),
            vec![
                (some("cred-fw"), "firewall".into()),
                (some("cred-branch"), "branch".into()),
                (some("cred-forti"), "forti".into()),
                (None, "everyone".into()),
                (None, "spare".into())
            ]
        );
        // Outside every rule: the run's own, as before.
        assert_eq!(
            order("198.51.100.9", None, None),
            vec![
                (None, "everyone".into()),
                (None, "spare".into()),
                (None, "branch".into())
            ]
        );
    }

    /// A seed's logins, in the order the cases the dry run is tested on
    /// say: what a dry run lists is the order the run offers them in.
    #[test]
    fn a_seeds_logins_are_the_order_the_dry_run_lists() {
        let cases: Value =
            serde_json::from_str(include_str!("../fixtures/login-order-cases.json")).unwrap();
        let text = |v: &Value| v.as_str().unwrap().to_string();
        let rules: Vec<super::Rule> = cases["rules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                let id = text(&r["credentialId"]);
                rule(&text(&r["scope"]), &text(&r["value"]), &id, &id)
            })
            .collect();
        let first = auth(&text(&cases["run"]));
        let more: Vec<_> = cases["more"]
            .as_array()
            .unwrap()
            .iter()
            .map(|u| auth(&text(u)))
            .collect();
        let all = cases["cases"].as_array().unwrap();
        assert!(all.len() >= 4);
        for case in all {
            let seed = text(&case["seed"]);
            let offered: Vec<String> =
                super::logins_for(&rules, &super::Said::default(), &seed, &first, &more)
                    .into_iter()
                    .map(|l| l.rule.unwrap_or(l.auth.username))
                    .collect();
            let wanted: Vec<String> = case["logins"]
                .as_array()
                .unwrap()
                .iter()
                .map(text)
                .collect();
            assert_eq!(offered, wanted, "{seed}");
        }
    }

    /// What a neighbour says a device is called and is, kept by the
    /// address it will be reached on: a rule by name or by vendor is
    /// judged on it before the device is dialled.
    #[test]
    fn what_a_neighbour_said_of_a_device_is_kept_for_its_rules() {
        let mut n = normalise(
            "neighbor",
            &json!({"neighbor_name": "EDGE-FW", "local_interface": "Gi1/0/1", "neighbor_interface": "port1", "mgmt_address": "192.0.2.200", "platform": "FortiGate-60F"}),
        );
        n.columns.insert("proto".into(), "lldp".into());
        let found = corelens_collect::follow::found_in_rows(&[n]);
        let said = found
            .said
            .get("192.0.2.200")
            .expect("nothing kept of what the neighbour said");
        assert_eq!(said.name.as_deref(), Some("EDGE-FW"));
        assert_eq!(said.platform.as_deref(), Some("FortiGate-60F"));
    }

    /// A collection is one crawl run, however often its topology is built.
    /// Every press of Build stored another, "complete" and stamped now: the
    /// change report compared a copy with its original and found nothing
    /// changed, a view narrowed to one VLAN was read as the estate, and an
    /// old run built again became the newest.
    #[test]
    fn a_collection_is_one_crawl_run_however_often_it_is_built() {
        let (_kept, conn) = collected("one-run");
        let finished: i64 = conn
            .query_row(
                "SELECT finished_ms FROM collection_runs WHERE id = 'col-1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        // A copy an earlier version left behind.
        crate::db::open_crawl_run(
            &conn,
            "topo-col-1-1700000000000",
            "p1",
            1_700_000_000_000,
            "collection col-1",
        )
        .unwrap();

        let first = super::store_topology(&conn, "col-1", None).unwrap();
        assert_eq!(first.crawl_run_id, "topo-col-1");
        assert_eq!(first.devices.len(), 2);
        assert_eq!(
            crawl_runs(&conn),
            vec![(
                "topo-col-1".to_string(),
                finished,
                2,
                "complete".to_string()
            )],
            "one run, taken when the collection finished, and the old copy gone"
        );

        // Built again: the same run, not another.
        let again = super::store_topology(&conn, "col-1", None).unwrap();
        assert_eq!(again.crawl_run_id, "topo-col-1");
        assert_eq!(
            crawl_runs(&conn).len(),
            1,
            "a second build stored a second crawl run"
        );
        let stored = crate::db::crawl_run_result(&conn, "topo-col-1", "p1")
            .unwrap()
            .unwrap();
        assert_eq!(
            stored["devices"].as_array().unwrap().len(),
            2,
            "built twice, its devices were stored twice"
        );
        assert_eq!(stored["notVisited"].as_array().unwrap().len(), 1);

        // A narrower view is looked at, not stored: what is kept is still the whole run.
        let narrow = corelens_topology::crawl_view::ViewOptions {
            placeholders: false,
            ..Default::default()
        };
        let view = super::store_topology(&conn, "col-1", Some(narrow)).unwrap();
        assert_eq!(view.crawl_run_id, "topo-col-1");
        assert!(
            view.not_visited.is_empty(),
            "the view asked for is the view returned"
        );
        assert_eq!(crawl_runs(&conn).len(), 1);
        let stored = crate::db::crawl_run_result(&conn, "topo-col-1", "p1")
            .unwrap()
            .unwrap();
        assert_eq!(
            stored["notVisited"].as_array().unwrap().len(),
            1,
            "a narrowed view was stored over the whole run"
        );
    }

    /// A narrower view asked for first still leaves the whole run stored,
    /// and a run that was stopped is stored as stopped.
    #[test]
    fn a_narrow_view_first_and_a_stopped_run() {
        let (_kept, conn) = collected("narrow-first");
        let narrow = corelens_topology::crawl_view::ViewOptions {
            placeholders: false,
            ..Default::default()
        };
        let view = super::store_topology(&conn, "col-1", Some(narrow)).unwrap();
        assert!(view.not_visited.is_empty());
        let stored = crate::db::crawl_run_result(&conn, "topo-col-1", "p1")
            .unwrap()
            .unwrap();
        assert_eq!(stored["notVisited"].as_array().unwrap().len(), 1);
        assert_eq!(stored["cancelled"], false);

        a_run(&conn, "col-2");
        cdb::finish_run(&conn, "col-2", "cancelled").unwrap();
        super::store_topology(&conn, "col-2", None).unwrap();
        let (status, result): (String, String) = conn
            .query_row(
                "SELECT status, result FROM crawl_runs WHERE id = 'topo-col-2'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            status, "cancelled",
            "a run stopped part-way was stored as complete"
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&result).unwrap()["cancelled"],
            true
        );
    }

    /// A run that did not read the whole network is stored as one that was
    /// cut short, however it ended: stopped by hand, left by a closed app,
    /// failed, or still going. Only a finished run is a complete crawl, the
    /// kind two of which are compared for what changed.
    #[test]
    fn a_run_cut_short_is_never_stored_as_a_complete_crawl() {
        let (_kept, conn) = collected("cut-short");
        let stored_as = |run: &str| -> (String, serde_json::Value) {
            let (status, result): (String, String) = conn
                .query_row(
                    "SELECT status, result FROM crawl_runs WHERE id = ?1",
                    [format!("topo-{run}")],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            (
                status,
                serde_json::from_str::<serde_json::Value>(&result).unwrap()["cancelled"].clone(),
            )
        };
        for (n, (ended, crawl, cut)) in [
            ("aborted", "cancelled", true),
            ("failed", "cancelled", true),
            ("cancelled", "cancelled", true),
            ("running", "cancelled", true),
            ("finished", "complete", false),
        ]
        .into_iter()
        .enumerate()
        {
            let run = format!("col-{}", n + 2);
            a_run(&conn, &run);
            if ended == "running" {
                conn.execute(
                    "UPDATE collection_runs SET status = 'running', finished_ms = NULL WHERE id = ?1",
                    [&run],
                )
                .unwrap();
            } else {
                cdb::finish_run(&conn, &run, ended).unwrap();
            }
            super::store_topology(&conn, &run, None).unwrap();
            assert_eq!(
                stored_as(&run),
                (crawl.to_string(), serde_json::json!(cut)),
                "a collection run that ended {ended}"
            );
        }

        // A run looked at while it was going is stored again, as the whole
        // run it became, the next time it is looked at through any view.
        let narrow = || {
            Some(corelens_topology::crawl_view::ViewOptions {
                placeholders: false,
                ..Default::default()
            })
        };
        cdb::finish_run(&conn, "col-5", "finished").unwrap();
        super::store_topology(&conn, "col-5", narrow()).unwrap();
        assert_eq!(
            stored_as("col-5"),
            ("complete".to_string(), serde_json::json!(false))
        );
        // And one stored as complete before it was known to have been cut
        // short does not keep that.
        conn.execute(
            "UPDATE crawl_runs SET status = 'complete' WHERE id = 'topo-col-2'",
            [],
        )
        .unwrap();
        super::store_topology(&conn, "col-2", narrow()).unwrap();
        assert_eq!(
            stored_as("col-2"),
            ("cancelled".to_string(), serde_json::json!(true))
        );
        // The narrowed look stored the whole run, not the view asked for.
        let stored = crate::db::crawl_run_result(&conn, "topo-col-2", "p1")
            .unwrap()
            .unwrap();
        assert_eq!(stored["notVisited"].as_array().unwrap().len(), 1);
    }

    /// What a run did not visit, and why, is kept with the run and comes
    /// back with its topology, on the day and from a kept run.
    #[test]
    fn what_a_run_did_not_visit_is_kept_with_it() {
        let (_kept, conn) = collected("left-out");
        assert_eq!(
            cdb::left_out(&conn, "col-1").unwrap(),
            cdb::LeftOut::default()
        );
        let left = cdb::LeftOut {
            device_limit: Some(2),
            not_followed: vec![
                cdb::NotFollowed {
                    address: "192.0.2.3".into(),
                    reason: "the limit of 2 devices was reached".into(),
                },
                cdb::NotFollowed {
                    address: "192.0.2.40".into(),
                    reason: "more than 1 hop(s) from a seed".into(),
                },
            ],
            ..Default::default()
        };
        cdb::set_left_out(&conn, "col-1", &left).unwrap();
        assert_eq!(cdb::left_out(&conn, "col-1").unwrap(), left);
        let built = super::store_topology(&conn, "col-1", None).unwrap();
        assert_eq!(
            built.left_out, left,
            "the reasons did not come back with the topology"
        );
        let stored = crate::db::crawl_run_result(&conn, "topo-col-1", "p1")
            .unwrap()
            .unwrap();
        assert_eq!(stored["leftOut"]["deviceLimit"], 2);
        assert_eq!(
            stored["leftOut"]["notFollowed"][1]["reason"],
            "more than 1 hop(s) from a seed"
        );
    }

    fn input_of(v: serde_json::Value) -> super::CollectionInput {
        serde_json::from_value(v).unwrap()
    }

    /// A run whose task ends in a panic (one device's reading stopping on
    /// something it could not read, say) is not left marked running: it is
    /// closed as failed and the page is told once. A run that ended by
    /// itself is left as it ended and nothing more is said, and a run
    /// handed over to its task is the task's to close.
    #[test]
    fn a_run_that_ends_without_finishing_is_closed_as_failed_and_says_so() {
        use std::sync::Mutex;
        let (_kept, conn) = collected("watch");
        for run in [
            "col-panics",
            "col-cancelled",
            "col-handed",
            "col-not-started",
        ] {
            cdb::open_run(&conn, run, "p1", "192.0.2.10", false, None, "live").unwrap();
        }
        let db = Mutex::new(conn);
        let said: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
        let send = |ev: super::CollectionEvent| {
            if let super::CollectionEvent::Failed { run_id, error } = ev {
                said.lock().unwrap().push((run_id, error));
            }
        };
        let status = |run: &str| {
            cdb::list_runs(&db.lock().unwrap(), "p1")
                .unwrap()
                .into_iter()
                .find(|r| r.id == run)
                .unwrap()
                .status
        };

        // The task unwinds while the run is still running.
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _watch = super::RunWatch::new(&db, "col-panics", Some(&send));
            let cells: Vec<&str> = Vec::new();
            cells[3].len()
        }));
        assert!(ended.is_err());
        assert_eq!(status("col-panics"), "failed");
        assert_eq!(
            said.lock().unwrap().as_slice(),
            &[("col-panics".to_string(), super::RUN_ENDED_EARLY.to_string())]
        );

        // The run ended by itself before its watch went.
        {
            let _watch = super::RunWatch::new(&db, "col-cancelled", Some(&send));
            cdb::finish_run(&db.lock().unwrap(), "col-cancelled", "cancelled").unwrap();
        }
        assert_eq!(status("col-cancelled"), "cancelled");

        // Handed over: the one that started it no longer closes it.
        super::RunWatch::new(&db, "col-handed", None).hand_over();
        assert_eq!(status("col-handed"), "running");

        // An error on the way to starting it: closed, with nobody to tell
        // but the caller, who has the error.
        fn refused(db: &Mutex<rusqlite::Connection>) -> Result<(), String> {
            let _opened = super::RunWatch::new(db, "col-not-started", None);
            "192.0.2.300"
                .parse::<std::net::IpAddr>()
                .map_err(|e| e.to_string())?;
            Ok(())
        }
        assert!(refused(&db).is_err());
        assert_eq!(status("col-not-started"), "failed");
        assert_eq!(said.lock().unwrap().len(), 1, "nothing more was said");
        // The finished run the project had is untouched.
        assert_eq!(status("col-1"), "finished");
    }

    /// A captures folder that cannot be read imports nothing, and leaves
    /// no run behind marked running.
    #[test]
    fn an_import_from_a_folder_that_cannot_be_read_leaves_no_run() {
        let state = routed_state();
        let gone = tempfile::tempdir().unwrap().path().join("not-there");
        let refused = super::import_folder(
            &state,
            "p1",
            &gone.to_string_lossy(),
            &[],
            &corelens_collect::RunOptions::default(),
        );
        assert!(refused.is_err());
        let runs = cdb::list_runs(&state.db.lock().unwrap(), "p1").unwrap();
        assert_eq!(
            runs.iter()
                .map(|r| (r.id.as_str(), r.status.as_str()))
                .collect::<Vec<_>>(),
            vec![("run-r", "finished")]
        );
    }

    /// A live run is stamped with what it was pointed at: the targets,
    /// the limits, the subnets and the saved logins by id. What belongs to
    /// that one press (a preview, the diagnostic, asking again, the engine
    /// comparison) is not part of it. The stamp reads back as the input of
    /// the next run, which is what collecting again sends.
    #[test]
    fn a_run_keeps_the_scope_it_was_pointed_at() {
        let (_kept, conn) = collected("scope");
        let run = |id: &str| {
            cdb::list_runs(&conn, "p1")
                .unwrap()
                .into_iter()
                .find(|r| r.id == id)
                .unwrap()
        };
        assert!(run("col-1").scope.is_none(), "a run from before has none");
        let input = input_of(json!({
            "projectId": "p1",
            "targets": "192.0.2.10\n192.0.2.11",
            "port": 22,
            "osHint": "cisco_ios",
            "planOnly": false,
            "lightOnly": true,
            "credentialId": "cred-ssh",
            "keepDiagnostic": true,
            "askAgain": true,
            "loginClasses": ["switch", "router"],
            "transport": "sshThenTelnet",
            "follow": {"maxHops": 2, "maxDevices": 50, "subnetLimit": "192.0.2.0/24"},
            "fallbackCredentialIds": ["cred-ssh-2"],
            "scanSubnets": ["198.51.100.0/24"],
            "forbidOlderSsh": true,
            "bindings": [{"scope": "subnet", "value": "192.0.2.0/24", "credentialId": "cred-branch"}],
            "sessionShadow": true,
            "sessionEngineOverride": "rust"
        }));
        super::open_live_run(&conn, "col-9", "p1", &input, None).unwrap();
        let stamped = run("col-9");
        assert_eq!(stamped.seed, "192.0.2.10\n192.0.2.11");
        let scope = stamped.scope.expect("the run carries its scope");
        assert_eq!(scope["targets"], "192.0.2.10\n192.0.2.11");
        assert_eq!(scope["follow"]["maxHops"], 2);
        assert_eq!(scope["follow"]["subnetLimit"], "192.0.2.0/24");
        assert_eq!(scope["scanSubnets"][0], "198.51.100.0/24");
        assert_eq!(scope["bindings"][0]["credentialId"], "cred-branch");
        assert_eq!(scope["credentialId"], "cred-ssh");
        assert_eq!(scope["lightOnly"], true);
        assert_eq!(
            scope["forbidOlderSsh"], true,
            "collected again, the older SSH algorithms stay forbidden: {scope}"
        );
        for one_press in [
            "projectId",
            "planOnly",
            "keepDiagnostic",
            "askAgain",
            "sessionShadow",
            "sessionEngineOverride",
        ] {
            assert!(
                scope.get(one_press).is_none(),
                "{one_press} is not part of the scope: {scope}"
            );
        }
        let mut again = scope.clone();
        again["projectId"] = json!("p1");
        again["planOnly"] = json!(false);
        again["keepDiagnostic"] = json!(false);
        let next = input_of(again);
        assert_eq!(super::RunScope::of(&next), super::RunScope::of(&input));
    }

    /// The topology of a run lists what its tables named and nothing
    /// followed: a routing neighbour, and a switch seen only in ARP.
    #[test]
    fn what_a_run_saw_and_did_not_reach_comes_back_with_its_topology() {
        let (_kept, conn) = collected("unreached");
        let row = |table: &str, cols: &[(&str, &str)]| corelens_collect::tables::Normalised {
            table: table.into(),
            columns: cols
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            extra: Default::default(),
        };
        cdb::write_row(
            &conn,
            "col-1",
            "dev-a",
            "show_ip_ospf_neighbor",
            &row(
                "routing_neighbor",
                &[("proto", "ospf"), ("neighbor_ip", "192.0.2.7")],
            ),
        )
        .unwrap();
        cdb::write_row(
            &conn,
            "col-1",
            "dev-a",
            "show_ip_arp",
            &row("arp", &[("ip", "192.0.2.30"), ("mac", "0000.0c00.0030")]),
        )
        .unwrap();
        let input = input_of(json!({
            "projectId": "p1", "targets": "192.0.2.1", "port": 22, "planOnly": false,
            "lightOnly": false, "keepDiagnostic": false
        }));
        cdb::set_scope(&conn, "col-1", &super::RunScope::of(&input)).unwrap();
        let built = super::store_topology(&conn, "col-1", None).unwrap();
        let found: Vec<(String, corelens_topology::unreached::UnreachedKind)> = built
            .left_out
            .unreached
            .iter()
            .map(|u| (u.address.clone(), u.kind))
            .collect();
        use corelens_topology::unreached::UnreachedKind as K;
        assert_eq!(
            found,
            vec![
                ("192.0.2.7".to_string(), K::RoutingNeighbor),
                ("192.0.2.30".to_string(), K::NetworkVendor)
            ]
        );
        assert!(
            built
                .left_out
                .unreached
                .iter()
                .all(|u| u.address != "192.0.2.3" && u.address != "192.0.2.2"),
            "a neighbour already on the map and a collected device are not candidates"
        );
        let stored = crate::db::crawl_run_result(&conn, "topo-col-1", "p1")
            .unwrap()
            .unwrap();
        assert_eq!(stored["leftOut"]["unreached"][0]["kind"], "routingNeighbor");
    }

    /// A link the project's engineer entered by hand, kept as a project
    /// setting, is drawn over what CDP said on that port whenever the run's
    /// topology is built, and is marked as entered by hand; a setting that
    /// is not a list of links is ignored rather than failing the build.
    #[test]
    fn a_project_s_hand_entered_links_are_part_of_its_topology() {
        let (_kept, conn) = collected("manual");
        crate::db::set_project_setting(
            &conn,
            "p1",
            "manualLinks",
            Some(r#"[{"a":"SW-A","aPort":"Gi1/0/1","b":"SW-B","bPort":"Gi1/0/9"}]"#),
        )
        .unwrap();
        let built = super::store_topology(&conn, "col-1", None).unwrap();
        let manual: Vec<&corelens_topology::Link> = built
            .graph
            .links
            .iter()
            .filter(|l| l.kind == corelens_topology::LinkKind::Manual)
            .collect();
        assert_eq!(manual.len(), 1, "{:#?}", built.graph.links);
        let ports = [manual[0].a.port.clone(), manual[0].b.port.clone()];
        assert!(
            ports.contains(&Some("GigabitEthernet1/0/1".into()))
                && ports.contains(&Some("GigabitEthernet1/0/9".into())),
            "{ports:?}"
        );
        let sw_a = built
            .graph
            .nodes
            .iter()
            .find(|n| n.name == "SW-A")
            .map(|n| n.id.clone())
            .unwrap();
        assert!(
            !built
                .graph
                .links
                .iter()
                .any(|l| l.kind == corelens_topology::LinkKind::Cdp
                    && [&l.a, &l.b].iter().any(
                        |e| e.node == sw_a && e.port.as_deref() == Some("GigabitEthernet1/0/1")
                    )),
            "the CDP link on SW-A Gi1/0/1 gives way: {:#?}",
            built.graph.links
        );
        crate::db::set_project_setting(&conn, "p1", "manualLinks", Some("not a list")).unwrap();
        crate::db::set_project_setting(
            &conn,
            "p1",
            "linkDescriptionPattern",
            Some("^TO (?P<device>\\S+) (?P<port>\\S+)"),
        )
        .unwrap();
        let built = super::store_topology(&conn, "col-1", None).unwrap();
        assert!(built
            .graph
            .links
            .iter()
            .all(|l| l.kind != corelens_topology::LinkKind::Manual));
    }

    #[test]
    fn a_bundled_sidecar_is_found_and_an_intel_mac_is_told_why_it_cannot_run_it() {
        // A folder that removes itself, whichever assertion below fails.
        let kept = tempfile::tempdir().unwrap();
        let dir = kept.path().join("sidecar");
        let python = if cfg!(windows) {
            dir.join("python.exe")
        } else {
            dir.join("bin/python")
        };
        assert_eq!(bundled_python(&dir, false), Ok(None));
        std::fs::create_dir_all(python.parent().unwrap()).unwrap();
        std::fs::write(&python, b"").unwrap();
        assert_eq!(bundled_python(&dir, false), Ok(Some(python.clone())));
        let err = bundled_python(&dir, true).unwrap_err();
        assert!(
            err.contains("Apple Silicon")
                && err.contains("Rust session engine")
                && err.contains("Classic crawler"),
            "{err}"
        );
    }

    /// The sidecar is needed by a run only where one of its sessions goes
    /// through it: with every OS on the Rust engine and no comparison, a
    /// sidecar that cannot be found (an Intel Mac's) does not stop the run,
    /// and the reason is kept for a session that would ask for it; with an
    /// OS on the sidecar, or the engines compared, the run is refused with
    /// that reason before it starts.
    #[test]
    fn a_run_on_the_rust_engine_alone_needs_no_sidecar() {
        use corelens_collect::engine::{Choice, SidecarAt};
        let catalogs = corelens_catalog::load_dir(
            &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../resources/catalog"),
        )
        .unwrap();
        let why = || -> CmdResult<SidecarLocation> { Err("no Python here".into()) };
        let templates = || Ok(PathBuf::from("/templates"));
        let every = Choice::of(&catalogs, &std::collections::BTreeMap::new(), false);
        match sidecar_for_run(why(), templates, &every, false) {
            Ok(SidecarAt::Missing { templates_dir, why }) => {
                assert_eq!(
                    (templates_dir, why.as_str()),
                    (PathBuf::from("/templates"), "no Python here")
                );
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            sidecar_for_run(why(), templates, &every, true).unwrap_err(),
            "no Python here",
            "a comparison logs in through the sidecar too"
        );
        let one_back: std::collections::BTreeMap<String, String> =
            [("fortios".to_string(), "sidecar".to_string())].into();
        let some = Choice::of(&catalogs, &one_back, false);
        assert_eq!(
            sidecar_for_run(why(), templates, &some, false).unwrap_err(),
            "no Python here"
        );
        let found = SidecarLocation {
            python: PathBuf::from("/py"),
            cwd: PathBuf::from("/cwd"),
            templates_dir: PathBuf::from("/templates"),
        };
        assert!(matches!(
            sidecar_for_run(Ok(found), templates, &some, false),
            Ok(SidecarAt::Found(l)) if l.python == std::path::Path::new("/py")
        ));
    }
    /// What `collection_raw` lets through.
    #[test]
    fn a_reply_reference_stays_inside_the_run() {
        assert!(raw_ref_is_inside_the_run("192.0.2.1/004-show-version.txt"));
        for bad in [
            "../x",
            "/etc/passwd",
            "a\\b",
            "C:/Users/x/file",
            "c:\\x",
            "",
        ] {
            assert!(!raw_ref_is_inside_the_run(bad), "{bad}");
        }
    }

    /// A device is named for the watcher by its own prompt, by a
    /// neighbour's word where no session opened, and not at all otherwise.
    #[test]
    fn a_device_is_named_for_the_watcher_by_its_prompt_then_by_a_neighbour() {
        let said = corelens_collect::follow::Said {
            name: Some("core-example-1.example.net".into()),
            platform: None,
        };
        assert_eq!(
            watched_name("core-example-1#", Some(&said)).as_deref(),
            Some("core-example-1")
        );
        assert_eq!(
            watched_name("", Some(&said)).as_deref(),
            Some("core-example-1.example.net")
        );
        assert_eq!(watched_name("", None), None);
        assert_eq!(
            watched_name("", Some(&corelens_collect::follow::Said::default())),
            None
        );
    }

    /// What the interface reads is what Rust sends — `runId`,
    /// `deviceId`, not `run_id`. Every variant, every key.
    #[test]
    fn every_collection_event_reaches_the_interface_in_camel_case() {
        let events = vec![
            CollectionEvent::Started {
                run_id: "col-1".into(),
                targets: 1,
            },
            CollectionEvent::Device {
                run_id: "col-1".into(),
                device_id: "d".into(),
                host: "192.0.2.1".into(),
                phase: "connecting".into(),
                name: Some("core-example-1".into()),
            },
            CollectionEvent::Identified {
                run_id: "col-1".into(),
                device_id: "d".into(),
                os: "cisco_ios".into(),
                probe: "show version".into(),
            },
            CollectionEvent::Probe {
                run_id: "col-1".into(),
                device_id: "d".into(),
                id: "p".into(),
                cmd: "c".into(),
                status: "ok".into(),
                flags: vec![],
            },
            CollectionEvent::Planned {
                run_id: "col-1".into(),
                device_id: "d".into(),
                steps: 1,
                skipped: 0,
            },
            CollectionEvent::Step {
                run_id: "col-1".into(),
                device_id: "d".into(),
                step_id: "s".into(),
                cmd: "c".into(),
                status: "ok".into(),
                rows: 1,
                duration_ms: 3,
                context: None,
            },
            CollectionEvent::DeviceDone {
                run_id: "col-1".into(),
                device_id: "d".into(),
                host: "192.0.2.1".into(),
                os: None,
                failure: None,
                commands: 1,
                name: None,
            },
            CollectionEvent::Finished {
                run_id: "col-1".into(),
                devices: 1,
                failed: 0,
                cancelled: false,
                not_visited: 0,
                device_limit: None,
            },
            CollectionEvent::Failed {
                run_id: "col-1".into(),
                error: "e".into(),
            },
        ];
        for e in events {
            let v = serde_json::to_value(&e).unwrap();
            let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
            assert!(keys.iter().all(|k| !k.contains('_')), "{v}");
            assert_eq!(v["runId"], "col-1", "{v}");
        }
    }

    use super::*;

    /// An imported folder's per-server statistics are no VRF: only a
    /// `{vrf}`-shaped command's files name one.
    #[test]
    fn a_server_s_statistics_file_names_no_vrf() {
        let catalogs = corelens_catalog::load_dir(
            &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../resources/catalog"),
        )
        .unwrap();
        let nxos = catalogs.iter().find(|c| c.os == "cisco_nxos").unwrap();
        let files: Vec<(String, PathBuf)> = [
            "show-radius-server-statistics-10-255-32-245",
            "show-forwarding-ipv4-route-vrf-erp",
        ]
        .iter()
        .map(|f| (f.to_string(), PathBuf::from(format!("{f}.txt"))))
        .collect();
        assert_eq!(vrfs_from_files(nxos, &files), ["erp"]);
    }

    /// An imported FortiGate folder: the NIC list names the files of the
    /// command asked once for each NIC, each read into that NIC's row under
    /// the name the device listed; and a NIC's file names no VRF.
    #[test]
    fn an_imported_folder_s_nic_files_are_read_by_the_names_the_device_listed() {
        let catalogs = corelens_catalog::load_dir(
            &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../resources/catalog"),
        )
        .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let nic = |mac: &str| {
            format!("Description         :FortiASIC NP6XLITE Adapter\nBoard               :60F\nCurrent_HWaddr       {mac}\nPermanent_HWaddr     {mac}\n========== Link Status ==========\nAdmin               :up\n")
        };
        for (file, text) in [
            (
                "001-get-system-status.txt",
                "Version: FortiGate-60F v7.6.4,build3596,250820 (GA.M)\nVirtual domain configuration: disable\nCurrent HA mode: standalone\n".to_string(),
            ),
            (
                "002-get-hardware-nic.txt",
                "The following NICs are available:\n\twan1\n\tnpu0_vlink0\n\tdmz\n".to_string(),
            ),
            ("003-get-hardware-nic-wan1.txt", nic("02:5e:00:00:00:01")),
            ("004-get-hardware-nic-npu0-vlink0.txt", nic("02:5e:00:00:00:02")),
            // Not in the device's list: never read as a NIC.
            ("005-get-hardware-nic-other.txt", nic("02:5e:00:00:00:03")),
        ] {
            std::fs::write(dir.path().join(file), text).unwrap();
        }
        let files = capture_files(dir.path());
        let fortios = catalogs.iter().find(|c| c.os == "fortios").unwrap();
        assert!(vrfs_from_files(fortios, &files).is_empty());
        let run = import_one(&catalogs, "192.0.2.1", &files, &RunOptions::default());
        assert_eq!(run.os.as_deref(), Some("fortios"), "{:?}", run.log);
        let nics: Vec<(String, String)> = run
            .results
            .iter()
            .filter(|r| r.step.id == "get_hardware_nic_each")
            .flat_map(|r| corelens_collect::tables::rows_for_step(&r.step, &r.outcome.rows))
            .filter(|n| n.table == "interface")
            .map(|n| (n.columns["name"].clone(), n.columns["mac"].clone()))
            .collect();
        assert_eq!(
            nics,
            [
                ("wan1".to_string(), "02:5e:00:00:00:01".to_string()),
                ("npu0_vlink0".to_string(), "02:5e:00:00:00:02".to_string()),
            ]
        );
    }

    #[test]
    fn targets_split_on_lines_commas_and_spaces() {
        assert_eq!(
            split_targets("192.0.2.1, 192.0.2.2\n sw3 ;sw4"),
            vec!["192.0.2.1", "192.0.2.2", "sw3", "sw4"]
        );
        assert!(split_targets("  \n").is_empty());
    }

    #[test]
    fn capture_file_names_match_commands_with_and_without_a_prefix() {
        let files = vec![
            (slug("show ip arp"), PathBuf::from("a")),
            (slug("show ip route vrf CUST-A"), PathBuf::from("b")),
            (slug("show ip route vrf CUST-B"), PathBuf::from("c")),
            (slug("show ip route"), PathBuf::from("d")),
        ];
        assert_eq!(files_for(&files, "show ip arp").len(), 1);
        assert_eq!(files_for(&files, "show ip route").len(), 1);
        let vrf: Vec<String> = files_for(&files, "show ip route vrf {vrf}")
            .into_iter()
            .filter_map(|(n, _)| n)
            .collect();
        assert_eq!(vrf, vec!["cust-a", "cust-b"]);
        let kept = tempfile::tempdir().unwrap();
        let dir = kept.path().to_path_buf();
        std::fs::write(dir.join("002-show-ip-arp.txt"), "x").unwrap();
        std::fs::write(dir.join("show version.txt"), "x").unwrap();
        std::fs::write(dir.join("notes.md"), "x").unwrap();
        let got: Vec<String> = capture_files(&dir).into_iter().map(|(s, _)| s).collect();
        assert_eq!(got, vec!["show-ip-arp", "show-version"]);
    }

    /// One table row with its columns as the collection stores them.
    fn stored(table: &str, cols: &[(&str, &str)]) -> corelens_collect::tables::Normalised {
        corelens_collect::tables::Normalised {
            table: table.into(),
            columns: cols
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            extra: Default::default(),
        }
    }

    /// A routed core stored as a finished collection run: ACC1 is the
    /// gateway for 192.0.2.0/24 and has two equal-cost OSPF routes to
    /// 203.0.113.0/24, out Gi1/0/49 to CORE1 and out Gi1/0/50 to CORE2,
    /// both reaching DC1.
    fn routed_state() -> AppState {
        use std::sync::{Arc, Mutex};
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&conn);
        cdb::open_run(&conn, "run-r", "p1", "192.0.2.1", false, None, "live").unwrap();
        use corelens_collect::tables::Normalised;
        fn addr(i: &str, ip: &str, len: &str) -> Normalised {
            stored(
                "ip_address",
                &[("interface", i), ("ip", ip), ("prefixlen", len)],
            )
        }
        fn route(p: &str, len: &str, proto: &str, nh: &str, i: &str) -> Normalised {
            let mut cols = vec![
                ("prefix", p),
                ("mask", len),
                ("proto", proto),
                ("interface", i),
            ];
            if !nh.is_empty() {
                cols.push(("next_hop", nh));
            }
            stored("route", &cols)
        }
        fn cdp(local: &str, name: &str, port: &str) -> Normalised {
            stored(
                "neighbor",
                &[
                    ("local_if", local),
                    ("rem_sysname", name),
                    ("rem_port_id", port),
                    ("proto", "cdp"),
                ],
            )
        }
        let arp = |ip: &str, mac: &str, i: &str| {
            stored("arp", &[("ip", ip), ("mac", mac), ("interface", i)])
        };
        #[allow(clippy::too_many_arguments)] // one core router's addressing, as the scenario lays it out
        fn core(
            name: &str,
            up: &str,
            up_net: &str,
            acc: &str,
            acc_port: &str,
            down: &str,
            down_net: &str,
            dc: &str,
            dc_port: &str,
            mac: &str,
        ) -> Vec<Normalised> {
            let serial = format!("FAKE{name}");
            vec![
                stored("device", &[("hostname", name), ("serial", &serial)]),
                stored("interface", &[("name", "Gi1/1"), ("mac", mac)]),
                addr("Gi1/1", up, "30"),
                addr("Gi1/2", down, "30"),
                route(up_net, "30", "C", "", "Gi1/1"),
                route(down_net, "30", "C", "", "Gi1/2"),
                route("203.0.113.0", "24", "O", dc, "Gi1/2"),
                route("192.0.2.0", "24", "O", acc, "Gi1/1"),
                cdp("Gi1/1", "ACC1", acc_port),
                cdp("Gi1/2", "DC1", dc_port),
            ]
        }
        let devices: Vec<(&str, &str, &str, &str, Vec<Normalised>)> = vec![
            (
                "dev-acc1",
                "192.0.2.1",
                "l3_switch",
                "cisco_ios",
                vec![
                    stored("device", &[("hostname", "ACC1"), ("serial", "FAKEACC1")]),
                    stored("interface", &[("name", "Gi1/0/3")]),
                    addr("Vlan10", "192.0.2.1", "24"),
                    addr("Gi1/0/49", "198.51.100.1", "30"),
                    addr("Gi1/0/50", "198.51.100.5", "30"),
                    route("192.0.2.0", "24", "C", "", "Vlan10"),
                    route("198.51.100.0", "30", "C", "", "Gi1/0/49"),
                    route("198.51.100.4", "30", "C", "", "Gi1/0/50"),
                    route("203.0.113.0", "24", "O", "198.51.100.2", "Gi1/0/49"),
                    route("203.0.113.0", "24", "O", "198.51.100.6", "Gi1/0/50"),
                    arp("192.0.2.50", "0000.0000.5001", "Vlan10"),
                    arp("198.51.100.2", "0000.0000.c101", "Gi1/0/49"),
                    arp("198.51.100.6", "0000.0000.c201", "Gi1/0/50"),
                    stored(
                        "mac_table",
                        &[
                            ("vlan", "10"),
                            ("mac", "0000.0000.5001"),
                            ("interface", "Gi1/0/5"),
                            ("type", "DYNAMIC"),
                        ],
                    ),
                    cdp("Gi1/0/49", "CORE1", "Gi1/1"),
                    cdp("Gi1/0/50", "CORE2", "Gi1/1"),
                ],
            ),
            (
                "dev-core1",
                "198.51.100.2",
                "router",
                "cisco_ios",
                core(
                    "CORE1",
                    "198.51.100.2",
                    "198.51.100.0",
                    "198.51.100.1",
                    "Gi1/0/49",
                    "198.51.100.9",
                    "198.51.100.8",
                    "198.51.100.10",
                    "Gi0/1",
                    "0000.0000.c101",
                ),
            ),
            (
                "dev-core2",
                "198.51.100.6",
                "router",
                "cisco_ios",
                core(
                    "CORE2",
                    "198.51.100.6",
                    "198.51.100.4",
                    "198.51.100.5",
                    "Gi1/0/50",
                    "198.51.100.13",
                    "198.51.100.12",
                    "198.51.100.14",
                    "Gi0/2",
                    "0000.0000.c201",
                ),
            ),
            (
                "dev-dc1",
                "198.51.100.10",
                "l3_switch",
                "cisco_nxos",
                vec![
                    stored("device", &[("hostname", "DC1"), ("serial", "FAKEDC1")]),
                    addr("Vlan20", "203.0.113.1", "24"),
                    addr("Eth1/1", "198.51.100.10", "30"),
                    addr("Eth1/2", "198.51.100.14", "30"),
                    route("203.0.113.0", "24", "direct", "", "Vlan20"),
                    route("198.51.100.8", "30", "direct", "", "Eth1/1"),
                    route("198.51.100.12", "30", "direct", "", "Eth1/2"),
                    route("192.0.2.0", "24", "ospf-1", "198.51.100.9", "Eth1/1"),
                    route("192.0.2.0", "24", "ospf-1", "198.51.100.13", "Eth1/2"),
                    arp("203.0.113.50", "0000.0000.5002", "Vlan20"),
                    stored(
                        "mac_table",
                        &[
                            ("vlan", "20"),
                            ("mac", "0000.0000.5002"),
                            ("interface", "Eth1/10"),
                            ("type", "DYNAMIC"),
                        ],
                    ),
                ],
            ),
        ];
        for (dev, host, role, os, rows) in &devices {
            let name = rows
                .iter()
                .find(|r| r.table == "device")
                .and_then(|r| r.columns.get("hostname"))
                .unwrap()
                .clone();
            cdb::write_device(
                &conn,
                "run-r",
                dev,
                host,
                Some(os),
                Some(role),
                &[],
                "",
                &format!("{name}#"),
                None,
                &[],
                None,
                &[],
                None,
            )
            .unwrap();
            for r in rows {
                cdb::write_row(&conn, "run-r", dev, "show_collected", r).unwrap();
            }
        }
        cdb::finish_run(&conn, "run-r", "finished").unwrap();
        let (engine, _rx) = corelens_probe::Engine::new(1);
        crate::AppState {
            engine,
            db: Mutex::new(conn),
            session_id: Mutex::new(None),
            project_id: Mutex::new(None),
            jobs: Arc::new(crate::jobs::Jobs::default()),
            vault_key: Mutex::new(None),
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

    /// The routers of each forward path of a `trace_path` answer, sorted,
    /// and the forward trace's warnings.
    fn legs(answer: &str) -> (Vec<Vec<String>>, Vec<String>) {
        let v: Value = serde_json::from_str(answer).unwrap();
        let f = &v["trace"]["forward"];
        let mut paths: Vec<Vec<String>> = f["paths"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                p["hops"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|h| h["device"].as_str().unwrap().to_string())
                    .collect()
            })
            .collect();
        paths.sort();
        let warnings = f["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w.as_str().unwrap().to_string())
            .collect();
        (paths, warnings)
    }

    /// An assistant marks ACC1's routed port towards CORE1 down: the trace
    /// leaves by the other equal-cost leg only, and says that a what-if over
    /// collected routes approximates how the network would reconverge.
    #[test]
    fn the_assistants_trace_takes_a_routed_interface_down_and_says_it_approximates() {
        let state = routed_state();
        let (both, _) = legs(
            &path_tool(
                &state,
                "p1",
                &json!({ "from": "192.0.2.50", "to": "203.0.113.50", "run_id": "run-r" }),
            )
            .unwrap(),
        );
        assert_eq!(
            both,
            vec![vec!["ACC1", "CORE1", "DC1"], vec!["ACC1", "CORE2", "DC1"]]
        );
        let args = json!({ "from": "192.0.2.50", "to": "203.0.113.50", "run_id": "run-r", "down_links": [{ "target": "ACC1", "interface": "GigabitEthernet1/0/49" }] });
        let (one, warnings) = legs(&path_tool(&state, "p1", &args).unwrap());
        assert_eq!(one, vec![vec!["ACC1", "CORE2", "DC1"]]);
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("approximates how the network would reconverge")),
            "{warnings:?}"
        );
        // A device marked down by its name, likewise.
        let args = json!({ "from": "192.0.2.50", "to": "203.0.113.50", "run_id": "run-r", "down_devices": ["core2"] });
        let (one, _) = legs(&path_tool(&state, "p1", &args).unwrap());
        assert_eq!(one, vec![vec!["ACC1", "CORE1", "DC1"]]);
    }

    /// A device or an interface the run does not know is refused, naming
    /// the ones it could have meant, rather than traced as if nothing were
    /// down.
    #[test]
    fn an_unknown_device_or_interface_marked_down_is_refused_with_candidates() {
        let state = routed_state();
        let ask = |extra: Value| {
            let mut args = json!({ "from": "192.0.2.50", "to": "203.0.113.50", "run_id": "run-r" });
            args.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            path_tool(&state, "p1", &args)
        };
        let e = ask(json!({ "down_devices": ["CORE3"] })).unwrap_err();
        assert!(
            e.contains("CORE3") && e.contains("CORE1") && e.contains("CORE2"),
            "{e}"
        );
        let e = ask(json!({ "down_links": [{ "target": "CORE9", "interface": "Gi1/1" }] }))
            .unwrap_err();
        assert!(
            e.contains("CORE9") && e.contains("CORE1") && e.contains("CORE2"),
            "{e}"
        );
        let e = ask(json!({ "down_links": [{ "target": "ACC1", "interface": "Gi1/0/51" }] }))
            .unwrap_err();
        assert!(
            e.contains("Gi1/0/51")
                && e.contains("Gi1/0/49")
                && e.contains("Gi1/0/50")
                && !e.contains("Eth1/1"),
            "{e}"
        );
        // A port only the interface table lists is offered as the device
        // writes it, not in the form ports are compared in.
        let e = ask(json!({ "down_links": [{ "target": "ACC1", "interface": "Gi1/0/33" }] }))
            .unwrap_err();
        let offered: Vec<&str> = e
            .rsplit_once("It could be: ")
            .unwrap()
            .1
            .trim_end_matches('.')
            .split(", ")
            .collect();
        assert!(
            offered.contains(&"Gi1/0/3") && !e.to_ascii_lowercase().contains("gigabitethernet"),
            "{e}"
        );
        let e = ask(json!({ "down_links": [{ "target": "ACC1" }] })).unwrap_err();
        assert!(e.contains("interface"), "{e}");
        let e = ask(json!({ "down_devices": "CORE1" })).unwrap_err();
        assert!(e.contains("down_devices"), "{e}");
    }
}

// ------------------------------------------------------------------- diff

/// Two collection runs of one project compared — devices, links,
/// CDP/LLDP neighbours, routing neighbours, routes and overlays, with devices
/// matched by serial and MAC rather than by the address each run reached.
#[tauri::command(async)]
pub fn collection_diff(
    state: State<'_, AppState>,
    before: String,
    after: String,
) -> CmdResult<corelens_topology::diff::RunDiff> {
    let (bi, ai, opts) = {
        let conn = state.db.lock().map_err(db_err)?;
        let bp = cdb::run_project(&conn, before.trim())
            .map_err(db_err)?
            .ok_or("The earlier run no longer exists.")?;
        let ap = cdb::run_project(&conn, after.trim())
            .map_err(db_err)?
            .ok_or("That run no longer exists.")?;
        if bp != ap {
            return Err("Those two runs belong to different projects.".into());
        }
        (
            cdb::topology_input(&conn, before.trim()).map_err(db_err)?,
            cdb::topology_input(&conn, after.trim()).map_err(db_err)?,
            topology_options(&conn, &ap),
        )
    };
    let (gb, ga) = (
        corelens_topology::build_with(&bi, &opts),
        corelens_topology::build_with(&ai, &opts),
    );
    Ok(corelens_topology::diff::diff(
        corelens_topology::diff::Side {
            graph: &gb,
            devices: &bi,
        },
        corelens_topology::diff::Side {
            graph: &ga,
            devices: &ai,
        },
    ))
}

// ------------------------------------------------------------------- path

/// What a trace request may carry. The builder is pure and bounded;
/// these limits keep one request from asking it for a runaway walk.
fn check_path_request(r: &corelens_path::Request) -> CmdResult<()> {
    let short = |s: &str, n: usize, what: &str| {
        if s.len() > n {
            Err(format!("{what} is longer than {n} characters."))
        } else {
            Ok(())
        }
    };
    if r.from.trim().is_empty() || r.to.trim().is_empty() {
        return Err("A trace needs where it starts and where it goes.".into());
    }
    short(&r.from, 255, "The source")?;
    short(&r.to, 255, "The destination")?;
    short(r.vrf.as_deref().unwrap_or(""), 64, "The VRF")?;
    short(r.protocol.as_deref().unwrap_or(""), 16, "The protocol")?;
    if r.down_devices.len() > 256 || r.down_links.len() > 256 {
        return Err("At most 256 devices and 256 links can be marked down.".into());
    }
    for d in &r.down_devices {
        short(d, 255, "A device marked down")?;
    }
    for l in &r.down_links {
        short(&l.device, 255, "A device marked down")?;
        short(&l.interface, 64, "An interface marked down")?;
    }
    if let Some(t) = &r.traceroute {
        if t.len() > 64 {
            return Err("A traceroute of more than 64 hops is not compared.".into());
        }
        for h in t.iter().flatten() {
            short(h, 64, "A traceroute hop")?;
        }
    }
    Ok(())
}

/// The model of one run: its devices, and the graph P2 builds from them.
pub(crate) fn path_model(state: &AppState, run_id: &str) -> CmdResult<corelens_path::Net> {
    let (input, opts) = {
        let conn = state.db.lock().map_err(db_err)?;
        let opts = cdb::run_project(&conn, run_id)
            .map_err(db_err)?
            .map(|p| topology_options(&conn, &p))
            .unwrap_or_default();
        (cdb::topology_input(&conn, run_id).map_err(db_err)?, opts)
    };
    if input.is_empty() {
        return Err(
            "That collection run reached no device, so there is nothing to trace over.".into(),
        );
    }
    let graph = corelens_topology::build_with(&input, &opts);
    Ok(corelens_path::Net::build(&input, &graph))
}

/// `trace_path` for the assistants: the path over the open project's newest
/// collection run (or the one named), as the Path-Trace screen computes it.
/// The project's newest collection run that reached a device and is not
/// still running.
pub(crate) fn newest_run(state: &AppState, project_id: &str) -> CmdResult<Option<String>> {
    let conn = state.db.lock().map_err(db_err)?;
    let runs = cdb::list_runs(&conn, project_id).map_err(db_err)?;
    Ok(runs
        .into_iter()
        .find(|r| r.devices > 0 && r.status != "running")
        .map(|r| r.id))
}

pub(crate) fn path_tool(state: &AppState, project_id: &str, args: &Value) -> CmdResult<String> {
    let text = |k: &str| {
        args.get(k)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let request = corelens_path::Request {
        from: text("from").ok_or("trace_path needs from: a device or an address.")?,
        to: text("to").ok_or("trace_path needs to: a device or an address.")?,
        vrf: text("vrf"),
        protocol: text("protocol"),
        port: args
            .get("port")
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok()),
        down_devices: down_devices(args)?,
        down_links: down_links(args)?,
        ..Default::default()
    };
    check_path_request(&request)?;
    let run_id = match text("run_id") {
        Some(r) => {
            let conn = state.db.lock().map_err(db_err)?;
            let runs = cdb::list_runs(&conn, project_id).map_err(db_err)?;
            if !runs.iter().any(|x| x.id == r) {
                return Err(format!("{r} is not a collection run of the open project."));
            }
            r
        }
        None => newest_run(state, project_id)?.ok_or("The open project has no collection run to trace over. The engineer collects first (Discover → Collect).")?,
    };
    let net = path_model(state, &run_id)?;
    known_down(&net, &run_id, &request)?;
    let outcome = corelens_path::run(&net, &request);
    serde_json::to_string_pretty(&serde_json::json!({ "run": run_id, "trace": outcome }))
        .map_err(|e| e.to_string())
}

/// `down_devices` as `trace_path` takes it: device names or addresses.
fn down_devices(args: &Value) -> CmdResult<Vec<String>> {
    match args.get("down_devices") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(all)) => all
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .ok_or_else(|| {
                        "down_devices takes device names: each one a name or an address."
                            .to_string()
                    })
            })
            .collect(),
        Some(_) => Err("down_devices takes a list of device names.".into()),
    }
}

/// `down_links` as `trace_path` takes it: each a device (`target`) and one
/// of its interfaces.
fn down_links(args: &Value) -> CmdResult<Vec<corelens_path::walk::DownLink>> {
    let Some(given) = args.get("down_links").filter(|v| !v.is_null()) else {
        return Ok(Vec::new());
    };
    let all = given
        .as_array()
        .ok_or("down_links takes a list of links, each {target, interface}.")?;
    all.iter()
        .map(|v| {
            let field = |k: &str| {
                v.get(k)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            };
            Ok(corelens_path::walk::DownLink {
                device: field("target").ok_or("Each of down_links names its device as target.")?,
                interface: field("interface")
                    .ok_or("Each of down_links names the device's interface as interface.")?,
            })
        })
        .collect()
}

/// Every device and interface a request marks down is one the run holds.
/// One it does not is refused, naming those it could have meant, so a
/// misspelt name is never traced as if nothing were down.
pub(crate) fn known_down(
    net: &corelens_path::Net,
    run_id: &str,
    request: &corelens_path::Request,
) -> CmdResult<()> {
    let device = |asked: &str| -> CmdResult<usize> {
        net.find_box(asked).ok_or_else(|| {
            let names: Vec<String> = net.boxes.iter().map(|b| b.name.clone()).collect();
            format!("\"{asked}\" is not a device of collection run {run_id}, so it cannot be marked down. It could be: {}.", likest(asked, names, str::to_ascii_lowercase).join(", "))
        })
    };
    for d in &request.down_devices {
        device(d)?;
    }
    for l in &request.down_links {
        let b = device(&l.device)?;
        let ports = interfaces_of(net, b);
        if !ports.is_empty() && !ports.contains_key(&corelens_topology::ifname::key(&l.interface)) {
            return Err(format!(
                "{} has no interface \"{}\" in collection run {run_id}, so it cannot be marked down. It could be: {}.",
                net.boxes[b].name,
                l.interface.trim(),
                likest(&l.interface, ports.into_values().collect(), corelens_topology::ifname::key).join(", ")
            ));
        }
    }
    Ok(())
}

/// The interfaces the run knows a device by, keyed as ports are compared,
/// each named as the device writes it where a row did.
fn interfaces_of(net: &corelens_path::Net, b: usize) -> std::collections::BTreeMap<String, String> {
    use corelens_topology::ifname::key;
    let mut out = std::collections::BTreeMap::new();
    let bx = &net.boxes[b];
    let mut named = |name: &str| {
        if !name.trim().is_empty() {
            out.entry(key(name))
                .or_insert_with(|| name.trim().to_string());
        }
    };
    for a in &bx.addrs {
        named(a.iface.as_deref().unwrap_or(""));
    }
    for r in bx.routes.iter().chain(&bx.fib) {
        for h in &r.next_hops {
            named(h.iface.as_deref().unwrap_or(""));
        }
    }
    for c in &net.cables {
        let ports = if c.a == bx.node_id {
            &c.a_ports
        } else if c.b == bx.node_id {
            &c.b_ports
        } else {
            continue;
        };
        for (_, name) in ports {
            named(name);
        }
    }
    for k in &bx.ifaces {
        out.entry(k.clone())
            .or_insert_with(|| bx.iface_names.get(k).cloned().unwrap_or_else(|| k.clone()));
    }
    out
}

/// At most ten of `all`, the most like `asked` first: by the length of the
/// start they share once both are put in the form `norm` gives.
pub(crate) fn likest(
    asked: &str,
    mut all: Vec<String>,
    norm: impl Fn(&str) -> String,
) -> Vec<String> {
    let a = norm(asked.trim());
    let shared = |n: &str| {
        a.chars()
            .zip(norm(n).chars())
            .take_while(|(x, y)| x == y)
            .count()
    };
    all.sort_by(|x, y| shared(y).cmp(&shared(x)).then_with(|| x.cmp(y)));
    all.dedup();
    all.truncate(10);
    all
}

/// The modeled path over a collection run — the way there,
/// the way back and how they differ, and the comparison with a traceroute
/// when the request carries one.
#[tauri::command(async)]
pub fn collection_path(
    state: State<'_, AppState>,
    run_id: String,
    request: corelens_path::Request,
) -> CmdResult<corelens_path::Outcome> {
    own_run(&state, &run_id)?;
    check_path_request(&request)?;
    let net = path_model(&state, run_id.trim())?;
    Ok(corelens_path::run(&net, &request))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PathLiveInput {
    pub run_id: String,
    pub request: corelens_path::Request,
    /// A saved login (must belong to the open project), else `credentials`.
    pub credential_id: Option<String>,
    pub port: u16,
    /// Which of the equal-cost paths to ask along; the first when absent.
    pub path: Option<usize>,
}

/// One device on the path, asked.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveHop {
    pub device: String,
    pub host: Option<String>,
    pub os: Option<String>,
    pub run: Option<corelens_collect::live::LiveRun>,
    pub check: corelens_path::compare::LiveCheck,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveReport {
    pub path: usize,
    pub hops: Vec<LiveHop>,
}

/// A MAC in the form the device's own commands take.
fn mac_for(os: &str, hex12: &str) -> String {
    let h = hex12.to_ascii_lowercase();
    if h.len() != 12 {
        return h;
    }
    if os.starts_with("cisco_") {
        format!("{}.{}.{}", &h[0..4], &h[4..8], &h[8..12])
    } else {
        (0..6)
            .map(|i| &h[i * 2..i * 2 + 2])
            .collect::<Vec<_>>()
            .join(":")
    }
}

/// The values a live command's placeholders are filled from, for one hop.
fn live_vars(
    hop: &corelens_path::walk::Hop,
    os: &str,
    request: &corelens_path::Request,
) -> std::collections::BTreeMap<String, String> {
    let mut v = std::collections::BTreeMap::new();
    let mut put = |k: &str, val: Option<String>| {
        if let Some(val) = val.filter(|x| !x.is_empty()) {
            v.insert(k.to_string(), val);
        }
    };
    put("dst", Some(hop.dst.clone()));
    put("src", Some(hop.src.clone()));
    put("vrf", Some(hop.vrf.clone()));
    put("vr", Some(hop.vrf.clone()));
    put("nh", hop.next_hop.clone());
    put("mac", hop.next_hop_mac.as_deref().map(|m| mac_for(os, m)));
    put("in_if", hop.in_interface.clone());
    put(
        "zone",
        hop.firewall.as_ref().and_then(|f| f.zone_in.clone()),
    );
    put("z1", hop.firewall.as_ref().and_then(|f| f.zone_in.clone()));
    put("z2", hop.firewall.as_ref().and_then(|f| f.zone_out.clone()));
    let proto = request
        .protocol
        .as_deref()
        .map(|p| p.trim().to_ascii_lowercase());
    put("proto", proto.clone());
    put(
        "p",
        proto
            .as_deref()
            .and_then(corelens_path::firewall::proto_number)
            .map(|n| n.to_string()),
    );
    put("dport", request.port.map(|p| p.to_string()));
    put("dp", request.port.map(|p| p.to_string()));
    put("sport", request.source_port.map(|p| p.to_string()));
    put("sp", request.source_port.map(|p| p.to_string()));
    v
}

/// What the comparison reads from one answer: its rows as route rows.
fn evidence(a: &corelens_collect::live::LiveAnswer) -> corelens_path::compare::LiveEvidence {
    let rows = normalise_all(&["route".to_string()], &a.rows);
    let mut next_hops = Vec::new();
    let mut interfaces = Vec::new();
    for r in rows {
        if let Some(h) = r.columns.get("next_hop") {
            next_hops.extend(
                h.split([',', ' '])
                    .map(str::trim)
                    .filter(|x| !x.is_empty())
                    .map(str::to_string),
            );
        }
        if let Some(i) = r.columns.get("interface") {
            interfaces.push(i.clone());
        }
    }
    corelens_path::compare::LiveEvidence {
        command: a.command.clone(),
        status: a.status.clone(),
        next_hops,
        interfaces,
        raw: a.raw.clone(),
    }
}

/// Each collected device on a modeled path asked, with its
/// catalog's `live_path` commands, what it would do with this flow now.
/// One login per device, never cycled; the read-only guard in
/// `session::guarded_run` is the one every collection command passes.
#[tauri::command]
pub async fn collection_live(
    app: AppHandle,
    state: State<'_, AppState>,
    input: PathLiveInput,
    credentials: Option<CredentialInput>,
) -> CmdResult<LiveReport> {
    // It logs into every device on the path: refused while read-only,
    // before any login is read or any device is dialled.
    crate::licence::permit(&state, crate::licence::Action::LivePath)?;
    state.limiter.allow(crate::ratelimit::Job::LivePath)?;
    check_path_request(&input.request)?;
    let net = path_model(&state, input.run_id.trim())?;
    // Each device's VDOMs or contexts, as its collection found them.
    let contexts: std::collections::BTreeMap<String, (String, Vec<String>)> = {
        let conn = state.db.lock().map_err(db_err)?;
        cdb::list_devices(&conn, input.run_id.trim())
            .map_err(db_err)?
            .into_iter()
            .filter_map(|d| d.context_kind.map(|k| (d.host, (k, d.contexts))))
            .collect()
    };
    let outcome = corelens_path::run(
        &net,
        &corelens_path::Request {
            traceroute: None,
            no_reverse: true,
            ..input.request.clone()
        },
    );
    let which = input.path.unwrap_or(0);
    let path = outcome
        .forward
        .paths
        .get(which)
        .ok_or("That path is not in the trace.")?
        .clone();
    let chosen = input
        .credential_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let first: corelens_discover::ssh::Credentials = match chosen {
        Some(id) => {
            let c = crate::vault_commands::ssh_credentials(&state, id)?;
            crate::vault_commands::note_use(
                &state,
                None,
                id,
                "Live path check",
                &format!(
                    "{} to {}",
                    input.request.from.trim(),
                    input.request.to.trim()
                ),
            );
            c
        }
        None => credentials
            .filter(|c| !c.username.trim().is_empty())
            .map(Into::into)
            .ok_or("A login is needed: pick a saved one or type one.")?,
    };
    // Then every other SSH login the project keeps, for a device that
    // refuses the first. Each with the saved login it is, where it is one,
    // so the login a device accepts can be noted by reference.
    let mut logins = vec![first];
    let mut login_ids: Vec<Option<String>> = vec![chosen.map(str::to_string)];
    for id in &crate::vault_commands::project_login_order(&state, &[], chosen) {
        if !crate::vault_commands::credential_exists(&state, id) {
            continue;
        }
        if let Ok(c) = crate::vault_commands::ssh_credentials(&state, id) {
            crate::vault_commands::note_use(
                &state,
                None,
                id,
                "Live path check (fallback login)",
                &format!(
                    "{} to {}",
                    input.request.from.trim(),
                    input.request.to.trim()
                ),
            );
            logins.push(c);
            login_ids.push(Some(id.clone()));
        }
    }
    let secrets: Vec<String> = logins.iter().flat_map(|c| c.secrets()).collect();
    let auths: Vec<Auth> = logins
        .iter()
        .map(|c| {
            let s = c.secrets();
            Auth {
                username: c.username.clone(),
                password: s.first().cloned().unwrap_or_default(),
                enable: s.get(1).cloned(),
                private_key: None,
            }
        })
        .collect();
    let catalogs = load_catalogs(&app)?;
    // Each device asked through its OS's session engine, as a collection
    // would log in to it; the sidecar is needed only for an OS on it.
    let engines = {
        let conn = state.db.lock().map_err(db_err)?;
        crate::session_shadow::switch(&conn)
            .choice(&catalogs, &crate::session_shadow::chosen(&conn))
    };
    let location = corelens_collect::engine::EngineLocation::with_choice(
        sidecar_for_run(
            sidecar_location(&app),
            || templates_dir(&app),
            &engines,
            false,
        )?,
        engines,
    );
    let host_keys = crate::discovery::load_host_keys(&state)?;
    let options = RunOptions {
        engine: Some(rust_engine(&app)?),
        ..RunOptions::default()
    };
    // One job at a time with collections: both drive the one sidecar kind.
    let _ticket = state.jobs.start(crate::jobs::Kind::Collect)?;
    // In the ledger before the first device is asked; a check that cannot
    // be recorded is not made.
    let project = crate::commands::open_project(&state);
    let mut devices: Vec<&str> = Vec::new();
    for hop in &path.hops {
        if !devices.contains(&hop.device.as_str()) {
            devices.push(&hop.device);
        }
    }
    crate::device_ledger::started(
        &state,
        project.as_deref(),
        crate::device_ledger::LIVE_CHECK_STARTED,
        serde_json::json!({
            "run": input.run_id.trim(),
            "from": input.request.from.trim(),
            "to": input.request.to.trim(),
            "path": which,
            "devices": devices,
            "login": crate::device_ledger::login(&state, project.as_deref(), chosen),
            "otherLogins": logins.len() - 1,
        }),
        &secrets,
    )?;
    // Which saved login each device accepted last time, in any job, and
    // where this check notes the one each accepts now.
    let memory =
        crate::vault_commands::AcceptedLogins::load(&state, project.as_deref().unwrap_or_default());
    let offered = LiveLogins {
        auths: &auths,
        ids: &login_ids,
        memory: &memory,
        state: &state,
    };
    let report = live_hops(
        &app, &net, &path, &input, &contexts, &catalogs, &location, &host_keys, &options, &offered,
        &secrets,
    )
    .await;
    let ended = match &report {
        Ok(hops) => serde_json::json!({
            "status": "finished",
            "asked": hops.iter().filter(|h| h.run.is_some()).count(),
            "failed": hops.iter().filter(|h| h.run.as_ref().is_some_and(|r| r.failure.is_some())).count(),
        }),
        Err(_) => serde_json::json!({ "status": "failed" }),
    };
    crate::device_ledger::ended(
        &state,
        project.as_deref(),
        crate::device_ledger::LIVE_CHECK_ENDED,
        ended,
        &secrets,
    );
    Ok(LiveReport {
        path: which,
        hops: report?,
    })
}

/// The logins a live check offers each device on the path, and what is
/// remembered of which one each device accepts.
struct LiveLogins<'a> {
    auths: &'a [Auth],
    /// The saved login each of `auths` is, by id; none for one typed.
    ids: &'a [Option<String>],
    /// Which saved login each device accepted last time, and where the
    /// one each accepts now is noted.
    memory: &'a crate::vault_commands::AcceptedLogins,
    state: &'a AppState,
}

/// The order one device on the path is offered the check's logins in, by
/// their place in the list. The first is the one picked for the check and
/// stays first, with the login this device accepted last time, in any job,
/// next. Once a device on the path has refused the picked login and taken
/// another (`preferred`), the picked one is not sent first to the devices
/// after it: this device's remembered login leads, then the one the last
/// device took. The others follow in their own order, each login once.
fn live_login_order(logins: usize, preferred: usize, remembered: Option<usize>) -> Vec<usize> {
    let mut order: Vec<usize> = Vec::with_capacity(logins);
    let mut offer = |i: usize| {
        if i < logins && !order.contains(&i) {
            order.push(i);
        }
    };
    if preferred == 0 {
        offer(0);
    }
    if let Some(r) = remembered {
        offer(r);
    }
    offer(preferred);
    for i in 0..logins {
        offer(i);
    }
    order
}

/// Each device on the path asked in turn, through one sidecar.
#[allow(clippy::too_many_arguments)]
async fn live_hops(
    app: &AppHandle,
    net: &corelens_path::Net,
    path: &corelens_path::walk::Path,
    input: &PathLiveInput,
    contexts: &std::collections::BTreeMap<String, (String, Vec<String>)>,
    catalogs: &[Catalog],
    location: &corelens_collect::engine::EngineLocation,
    host_keys: &std::sync::Arc<std::sync::Mutex<corelens_discover::hostkeys::HostKeyStore>>,
    options: &RunOptions,
    offered: &LiveLogins<'_>,
    secrets: &[String],
) -> CmdResult<Vec<LiveHop>> {
    let auths = offered.auths;
    // The login the last device took is tried first on the next.
    let mut preferred = 0usize;
    let mut engine = location.start().await?;
    let mut hops: Vec<LiveHop> = Vec::new();
    for hop in &path.hops {
        if hops.iter().any(|h| h.device == hop.device) {
            continue;
        }
        let bx = net.find_box(&hop.device).map(|i| &net.boxes[i]);
        let host = bx.map(|b| b.host.clone()).filter(|h| !h.is_empty());
        let os = bx.and_then(|b| b.os.clone());
        let catalog = os
            .as_deref()
            .and_then(|o| catalogs.iter().find(|c| c.os == o));
        let (Some(host_s), Some(os_s), Some(catalog)) = (host.clone(), os.clone(), catalog) else {
            hops.push(LiveHop { device: hop.device.clone(), host, os, run: None, check: corelens_path::compare::LiveCheck { agrees: None, detail: "Not asked: the collection did not record how to reach this device or which catalog it uses.".into() } });
            continue;
        };
        let known_host_key = host_keys
            .lock()
            .ok()
            .and_then(|k| k.known(&host_s, input.port));
        let target = Target {
            host: host_s.clone(),
            port: input.port,
            os_hint: Some(os_s.clone()),
            role_override: None,
            known_host_key,
            transport: Default::default(),
            via: Vec::new(),
        };
        let mut vars = live_vars(hop, &os_s, &input.request);
        // A hop in a VDOM or context is asked inside it, where its table is the default one.
        let context = contexts
            .get(&host_s)
            .filter(|(k, list)| (k == "vdom" || k == "context") && list.contains(&hop.vrf))
            .map(|(k, _)| (k.clone(), hop.vrf.clone()));
        if context.is_some() {
            vars.insert("vrf".into(), "default".into());
            vars.insert("vr".into(), "default".into());
        }
        let remembered_at = offered
            .memory
            .of(&host_s, Some(hop.device.as_str()))
            .and_then(|last| {
                offered
                    .ids
                    .iter()
                    .position(|id| id.as_deref() == Some(last.as_str()))
            });
        let order = live_login_order(auths.len(), preferred, remembered_at);
        let mut run = corelens_collect::live::ask(
            &mut engine,
            catalog,
            &target,
            &auths[order[0]],
            options,
            &vars,
            context.clone(),
        )
        .await;
        let mut taken = order[0];
        // Only a refused login moves on to the next.
        for &i in order.iter().skip(1) {
            if run.failure.as_deref() != Some("auth") {
                break;
            }
            run = corelens_collect::live::ask(
                &mut engine,
                catalog,
                &target,
                &auths[i],
                options,
                &vars,
                context.clone(),
            )
            .await;
            taken = i;
        }
        if run.failure.is_none() {
            preferred = taken;
        }
        // The saved login it took is the first the next job offers it; one
        // that refused the login it took last time is no longer remembered
        // as taking it. A device that did not answer changes nothing.
        let refused_all = run.failure.as_deref() == Some("auth");
        let tried = order.iter().position(|i| *i == taken).unwrap_or(0);
        match offered.ids.get(taken).and_then(|id| id.as_deref()) {
            Some(id) if run.failure.is_none() => {
                offered
                    .memory
                    .note(offered.state, &host_s, Some(hop.device.as_str()), Some(id))
            }
            _ => {
                let refused = if refused_all { tried + 1 } else { tried };
                if remembered_at
                    .and_then(|r| order.iter().position(|i| *i == r))
                    .is_some_and(|at| at < refused)
                {
                    offered
                        .memory
                        .note(offered.state, &host_s, Some(hop.device.as_str()), None);
                }
            }
        }
        if let (true, Some(key)) = (run.host_key_first_seen, run.host_key.clone()) {
            if let Ok(mut k) = host_keys.lock() {
                k.remember(&host_s, input.port, &key);
            }
            crate::discovery::persist_host_keys(app, host_keys);
        }
        for a in &mut run.answers {
            // The login never appears in what is shown, whatever a device echoed.
            for s in secrets {
                if !s.is_empty() {
                    a.raw = a.raw.replace(s.as_str(), "********");
                }
            }
        }
        let check = match &run.failure {
            Some(f) => corelens_path::compare::LiveCheck {
                agrees: None,
                detail: format!("Not asked: the session failed ({f})."),
            },
            None => corelens_path::compare::live_check(
                hop,
                &run.answers.iter().map(evidence).collect::<Vec<_>>(),
            ),
        };
        let sidecar_gone = run.failure.as_deref() == Some("sidecar");
        hops.push(LiveHop {
            device: hop.device.clone(),
            host: Some(host_s),
            os: Some(os_s),
            run: Some(run),
            check,
        });
        if sidecar_gone {
            break;
        }
    }
    corelens_collect::session::CollectorSession::quit(engine).await;
    Ok(hops)
}

// --------------------------------------------------------------- topology

/// What the Collect tab shows after building, and hands on to the
/// Discover panel's review.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopologyBuilt {
    /// The crawl run the collection is kept as, which Path-Trace,
    /// Where-is, Tracert, the register and the change report read too.
    pub crawl_run_id: String,
    pub devices: Vec<corelens_discover::crawl::CrawledDevice>,
    pub not_visited: Vec<corelens_discover::types::Neighbor>,
    pub graph: corelens_topology::Graph,
    /// What the run did not visit, and why.
    pub left_out: cdb::LeftOut,
}

#[tauri::command(async)]
pub fn collection_topology(
    state: State<'_, AppState>,
    run_id: String,
    options: Option<corelens_topology::crawl_view::ViewOptions>,
) -> CmdResult<TopologyBuilt> {
    own_run(&state, &run_id)?;
    let conn = state.db.lock().map_err(db_err)?;
    store_topology(&conn, &run_id, options)
}

/// What the project's engineer added to discovery: the pattern that reads
/// links from interface descriptions, and the links entered by hand. A
/// stored value that does not read is left out, not an error: the build
/// goes on with discovery alone.
pub(crate) fn topology_options(
    conn: &rusqlite::Connection,
    project: &str,
) -> corelens_topology::BuildOptions {
    let settings = crate::db::project_settings(conn, project).unwrap_or_default();
    corelens_topology::BuildOptions {
        description_pattern: settings
            .get("linkDescriptionPattern")
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty()),
        manual_links: settings
            .get("manualLinks")
            .and_then(|v| serde_json::from_str(v).ok())
            .unwrap_or_default(),
    }
}

/// Whether a view is the whole run as it is drawn by default: nothing
/// narrowed to a VLAN or a VRF, no link left out for its confidence,
/// placeholders in, bundles and stacks folded.
fn whole_view(o: &corelens_topology::crawl_view::ViewOptions) -> bool {
    o.collapse_bundles
        && o.collapse_stacks
        && o.placeholders
        && o.min_confidence <= 0.0
        && o.vlan.is_none()
        && o.vrf.is_none()
}

/// Builds a collection run's topology, keeps it as the run's one crawl
/// run, and returns the view asked for.
///
/// One crawl run per collection, `topo-<run>`, replaced when built again
/// and taken when the collection finished, not when Build was pressed.
/// Each build used to store another, stamped now and "complete": the
/// change report compared a copy with its original, a view narrowed to a
/// VLAN was read by Where-is and the register as the estate, an old run
/// built again became the newest, and the copies pushed real crawls out of
/// the runs a project keeps. What is stored is always the whole view; a
/// narrower one is returned and not stored. A run that was stopped is
/// stored as stopped.
pub(crate) fn store_topology(
    conn: &rusqlite::Connection,
    run_id: &str,
    options: Option<corelens_topology::crawl_view::ViewOptions>,
) -> CmdResult<TopologyBuilt> {
    use rusqlite::OptionalExtension;
    let mut options = options.unwrap_or_default();
    let project = cdb::run_project(conn, run_id)
        .map_err(db_err)?
        .ok_or("That collection run no longer exists.")?;
    let run = cdb::list_runs(conn, &project)
        .map_err(db_err)?
        .into_iter()
        .find(|r| r.id == run_id);
    // Hop 0 is the run's seeds — what the operator typed, a range standing
    // for what was collected inside it — unless the page said otherwise.
    if options.seeds.is_empty() {
        if let Some(run) = &run {
            let collected: Vec<String> = cdb::list_devices(conn, run_id)
                .map_err(db_err)?
                .into_iter()
                .map(|d| d.host)
                .collect();
            options.seeds = seed_hosts(&run.seed, &collected);
        }
    }
    let input = cdb::topology_input(conn, run_id).map_err(db_err)?;
    if input.is_empty() {
        return Err("That run reached no device, so there is nothing to draw.".into());
    }
    let graph = corelens_topology::build_with(&input, &topology_options(conn, &project));
    cdb::write_topology(conn, run_id, &graph).map_err(db_err)?;
    let mut left_out = cdb::left_out(conn, run_id).map_err(db_err)?;
    // What its tables named and nothing followed. The run accounts for its
    // seeds, every device it tried and every address it listed with a reason.
    let known: std::collections::BTreeSet<String> =
        split_targets(&run.as_ref().map(|r| r.seed.clone()).unwrap_or_default())
            .into_iter()
            .chain(
                cdb::list_devices(conn, run_id)
                    .map_err(db_err)?
                    .into_iter()
                    .map(|d| d.host),
            )
            .chain(left_out.not_followed.iter().map(|n| n.address.clone()))
            .collect();
    left_out.unreached = corelens_topology::unreached::unreached(
        &input,
        &graph,
        &scope_subnets(run.as_ref().and_then(|r| r.scope.as_ref())),
        &known,
    );
    let view = corelens_topology::crawl_view::view_with(&graph, &options);

    let crawl_run_id = format!("topo-{run_id}");
    // A run that did not read the whole network is a crawl that was cut
    // short, however it ended: stopped by hand, left by a closed app,
    // failed, or still going when it is looked at. The statuses are named
    // one by one: only those say a run is partial.
    let cancelled = run.as_ref().is_some_and(|r| {
        matches!(
            r.status.as_str(),
            "cancelled" | "aborted" | "failed" | "running"
        )
    });
    let status = if cancelled { "cancelled" } else { "complete" };
    let stored: Option<String> = conn
        .query_row(
            "SELECT status FROM crawl_runs WHERE id = ?1",
            [&crawl_run_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(db_err)?;
    // Stored again, too, when what is kept says otherwise than the run now
    // does: looked at while it ran, or kept as complete by a version that
    // did not know the run had been cut short.
    if whole_view(&options) || stored.as_deref() != Some(status) {
        let whole = if whole_view(&options) {
            None
        } else {
            let defaults = corelens_topology::crawl_view::ViewOptions {
                seeds: options.seeds.clone(),
                ..Default::default()
            };
            Some(corelens_topology::crawl_view::view_with(&graph, &defaults))
        };
        let keep = whole.as_ref().unwrap_or(&view);
        // When the estate was read, which is what puts runs in order.
        let taken_at = run
            .as_ref()
            .map(|r| r.finished_ms.unwrap_or(r.started_ms))
            .unwrap_or_else(crate::db::now_ms);
        // The run as stored before, and the copies an earlier version left.
        let copies = format!("{crawl_run_id}-");
        conn.execute(
            "DELETE FROM crawl_runs WHERE project_id = ?1 AND (id = ?2 OR substr(id, 1, ?4) = ?3)",
            rusqlite::params![project, crawl_run_id, copies, copies.len() as i64],
        )
        .map_err(db_err)?;
        // Stored exactly as a crawl stores a run: devices one by one, the rest as the summary.
        crate::db::open_crawl_run(
            conn,
            &crawl_run_id,
            &project,
            taken_at,
            &format!("collection {run_id}"),
        )
        .map_err(db_err)?;
        for d in &keep.devices {
            let json = serde_json::to_string(d).map_err(|e| e.to_string())?;
            crate::db::append_crawl_device(conn, &crawl_run_id, &json).map_err(db_err)?;
        }
        let summary = serde_json::json!({
            "notVisited": keep.not_visited,
            "failures": [],
            "cancelled": cancelled,
            "firstSeenKeys": [],
            "collectionRunId": run_id,
            "findings": graph.findings,
            "leftOut": left_out,
        });
        crate::db::close_crawl_run(conn, &crawl_run_id, status, &summary.to_string())
            .map_err(db_err)?;
    }
    Ok(TopologyBuilt {
        crawl_run_id,
        devices: view.devices,
        not_visited: view.not_visited,
        graph,
        left_out,
    })
}

/// A run written for tests from the simulated campus's replies, with no
/// sidecar and no device, reads back as a collected run does.
#[cfg(test)]
mod offline_run_tests {
    use super::*;
    use std::sync::Arc;

    const RAN_AT: u64 = 1_767_225_600_000;

    fn campus_runs() -> Vec<DeviceRun> {
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
        let net =
            corelens_sim::Network::load(repo.join("crates/corelens-sim/networks/campus")).unwrap();
        let catalog = corelens_catalog::load_dir(&repo.join("resources/catalog"))
            .unwrap()
            .into_iter()
            .find(|c| c.os == "cisco_ios")
            .unwrap();
        let options = RunOptions {
            engine: Some(Arc::new(corelens_catalog::textfsm::Engine::new(
                repo.join("resources/templates/ntc"),
            ))),
            ..Default::default()
        };
        net.devices
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let reply = |cmd: &str| d.replies.get(&corelens_sim::network::slug(cmd)).cloned();
                corelens_collect::reply::device_run_from_replies(
                    &catalog,
                    &d.spec.address,
                    &format!("{}#", d.spec.name),
                    reply,
                    &options,
                    RAN_AT + i as u64 * 1000,
                )
            })
            .collect()
    }

    fn database(name: &str) -> (PathBuf, rusqlite::Connection) {
        let dir = std::env::temp_dir().join(format!(
            "cv-{name}-{}-{}",
            std::process::id(),
            crate::db::now_ms()
        ));
        let conn = crate::db::open(&dir.join("corelens.db")).unwrap();
        conn.execute(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1','P',0,0)",
            [],
        )
        .unwrap();
        (dir, conn)
    }

    #[test]
    fn every_row_of_an_offline_run_says_when_its_reply_was_read() {
        let (dir, conn) = database("offline-run");
        let runs = campus_runs();
        let run_id = write_offline_run(&conn, "p1", &runs).unwrap();

        let listed = cdb::list_runs(&conn, "p1").unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(
            (
                listed[0].id.as_str(),
                listed[0].devices,
                listed[0].status.as_str()
            ),
            (run_id.as_str(), 7, "finished")
        );
        let devices = cdb::list_devices(&conn, &run_id).unwrap();
        let core = devices.iter().find(|d| d.prompt == "CORE-1#").unwrap();
        assert!(
            core.caps.iter().any(|c| c == "ospf"),
            "the capability probes were read: {:?}",
            core.caps
        );
        assert!(!cdb::list_log(&conn, &run_id, Some(&core.device_id))
            .unwrap()
            .is_empty());

        let mut tables = 0;
        for (table, _) in cdb::TABLES {
            let rows = cdb::read_table(&conn, &run_id, table, None).unwrap();
            if !rows.is_empty() {
                tables += 1;
            }
            for r in &rows {
                assert!(
                    r.get("_ran_at")
                        .and_then(serde_json::Value::as_i64)
                        .is_some_and(|t| t >= RAN_AT as i64),
                    "{table}: {r}"
                );
                assert!(
                    r.get("_seq").is_some() && r.get("_cmd").is_some(),
                    "{table}: {r}"
                );
            }
        }
        for table in [
            "device",
            "interface",
            "neighbor",
            "route",
            "routing_neighbor",
            "stp",
            "trunk",
            "lag",
            "fhrp",
        ] {
            assert!(
                !cdb::read_table(&conn, &run_id, table, None)
                    .unwrap()
                    .is_empty(),
                "the campus has {table} rows"
            );
        }
        assert!(tables >= 9);
        let links: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM d_link WHERE run_id = ?1",
                [&run_id],
                |r| r.get(0),
            )
            .unwrap();
        assert!(links >= 10, "the campus's cables: {links}");

        // Every row the builder reads finds its command and time in the side index.
        let times = cdb::run_times(&conn, &run_id).unwrap();
        let input = cdb::topology_input(&conn, &run_id).unwrap();
        assert_eq!(input.len(), 7);
        for d in &input {
            let i = runs
                .iter()
                .position(|r| device_id_of(&r.host) == d.device_id)
                .unwrap();
            for (table, rows) in &d.tables {
                for row in rows {
                    let ran = times
                        .get(&(d.device_id.clone(), cdb::reply_of(row)))
                        .unwrap_or_else(|| {
                            panic!("{} {table}: no time for {}", d.device_id, row.command)
                        });
                    assert_eq!(ran.at, (RAN_AT + i as u64 * 1000) as i64);
                    assert!(ran.cmd.starts_with("show "), "{}", ran.cmd);
                }
            }
        }
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_row_with_a_time_and_no_log_line_is_cited_by_its_step() {
        let (dir, conn) = database("run-times");
        cdb::open_run(&conn, "run-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        cdb::write_device(
            &conn,
            "run-1",
            "r1",
            "192.0.2.1",
            Some("cisco_ios"),
            None,
            &[],
            "",
            "R1#",
            None,
            &[],
            None,
            &[],
            None,
        )
        .unwrap();
        let row =
            corelens_collect::tables::normalise("device", &serde_json::json!({"hostname": "R1"}));
        cdb::write_row(
            &conn,
            "run-1",
            "r1",
            cdb::Source {
                step_id: "show_version",
                seq: 0,
                ran_at: Some(42),
            },
            &row,
        )
        .unwrap();
        // A row with neither a log line nor a time has nothing to cite.
        cdb::write_row(&conn, "run-1", "r1", "show_inventory", &row).unwrap();
        let times = cdb::run_times(&conn, "run-1").unwrap();
        assert_eq!(
            times.get(&("r1".into(), cdb::Reply::Step("show_version".into()))),
            Some(&cdb::RanAt {
                cmd: "show_version".into(),
                at: 42
            })
        );
        assert_eq!(times.len(), 1);
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_step_sent_once_per_vrf_cites_each_row_by_its_own_reply() {
        let (dir, conn) = database("run-times-vrf");
        cdb::open_run(&conn, "run-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        cdb::write_device(
            &conn,
            "run-1",
            "r1",
            "192.0.2.1",
            Some("cisco_ios"),
            None,
            &[],
            "",
            "R1#",
            None,
            &[],
            None,
            &[],
            None,
        )
        .unwrap();
        let line = |seq: i64, vrf: &str, status: &str, at: i64| cdb::LogEntry {
            device_id: "r1".into(),
            seq,
            step_id: "show_ip_route_vrf".into(),
            cmd: format!("show ip route vrf {vrf}"),
            kind: "command".into(),
            context_kind: Some("vrf".into()),
            context_name: Some(vrf.into()),
            gate: "cap.vrf".into(),
            parser: "textfsm:x".into(),
            feeds: vec!["route".into()],
            status: status.into(),
            duration_ms: 1,
            rows: 0,
            raw_ref: None,
            error: None,
            verified: None,
            shadow: None,
            shadow_detail: None,
            engine: None,
            ran_at: Some(at),
        };
        // VRF A's reply was read; VRF B's, later, timed out.
        cdb::write_log(&conn, "run-1", "r1", 10, &line(10, "A", "ok", 1_000)).unwrap();
        cdb::write_log(&conn, "run-1", "r1", 11, &line(11, "B", "timeout", 2_000)).unwrap();
        let route = corelens_collect::tables::normalise(
            "route",
            &serde_json::json!({"protocol": "C", "network": "192.0.2.0", "prefix_length": "24", "vrf": "A"}),
        );
        cdb::write_row(
            &conn,
            "run-1",
            "r1",
            cdb::Source {
                step_id: "show_ip_route_vrf",
                seq: 10,
                ran_at: None,
            },
            &route,
        )
        .unwrap();

        let times = cdb::run_times(&conn, "run-1").unwrap();
        let input = cdb::topology_input(&conn, "run-1").unwrap();
        let row = &input[0].tables["route"][0];
        let ran = times
            .get(&("r1".into(), cdb::reply_of(row)))
            .expect("the row is cited");
        assert_eq!(
            ran,
            &cdb::RanAt {
                cmd: "show ip route vrf A".into(),
                at: 1_000
            },
            "the row came from VRF A's reply"
        );
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
