//! IPC for crawling and backing up devices.
//!
//! The rule this module exists to enforce: **credentials arrive per run and are
//! never stored.** They come in as command arguments, live in memory for the
//! length of one crawl or one backup, and go away with it. Nothing here writes
//! a password anywhere, and nothing here can hand one back to the interface —
//! the frontend sends them and never receives them.
//!
//! Host key fingerprints are the exception, and are not secret: a public key
//! fingerprint is what you would read out over the phone to verify a device.

use std::sync::Arc;

use corelens_diagnose::report::counted;
use corelens_discover::backup::BackupKind;
use corelens_discover::capture::{run_backups, BackupOptions, BackupTarget};
use corelens_discover::crawl::{crawl_from, CrawlEvent, CrawlOptions};
use corelens_discover::filter::DiscoveryFilter;
use corelens_discover::hostkeys::{host_id, HostKeyStore};
use corelens_discover::snmp::{AuthKind, PrivKind, SnmpAuth};
use corelens_discover::ssh::{Credentials, Secret, SshOptions};
use corelens_discover::types::{AddressPreference, DeviceClass};
use corelens_probe::sweep::parse_cidr;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use crate::commands::AppState;
use crate::db;

type CmdResult<T> = Result<T, String>;

fn db_err(e: impl std::fmt::Display) -> String {
    format!("Local database error: {e}")
}

/// Credentials as they arrive from the interface.
///
/// Deliberately not `Debug`: the whole point is that this never reaches a log
/// line. It is converted to the transport's `Credentials` immediately, where
/// the password lives inside a `Secret`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CredentialInput {
    pub username: String,
    pub password: String,
    pub enable_password: Option<String>,
}

impl From<CredentialInput> for Credentials {
    fn from(v: CredentialInput) -> Self {
        Credentials {
            username: v.username,
            password: Secret::new(v.password),
            enable_password: v.enable_password.filter(|p| !p.is_empty()).map(Secret::new),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrawlInput {
    /// One seed or several: addresses, hostnames and CIDR ranges,
    /// separated by commas, spaces or new lines.
    pub seed: String,
    /// Subnets the crawl may dial into. Empty means no limit, which is rarely
    /// what anyone wants — a crawl with no subnet limit follows a WAN link out
    /// of the estate.
    pub subnets: Vec<String>,
    /// Device classes worth logging into. Empty falls back to infrastructure.
    pub crawl_classes: Vec<String>,
    /// "Discover everything": follow a neighbour of a ticked kind wherever
    /// its private address is; `subnets` then only add public ranges.
    /// Absent or false, the subnets are a boundary.
    #[serde(default)]
    pub follow_anywhere: bool,
    pub max_hops: usize,
    pub max_devices: usize,
    pub second_factor: bool,
    pub address_preference: String,
    /// Named interface, when `address_preference` is "interface".
    pub interface_name: Option<String>,
    pub port: u16,
    /// "ssh", "telnet", or "sshThenTelnet". Absent means SSH.
    pub transport: Option<String>,
    /// Which VDOM to enter on a FortiGate that has them enabled. Absent means
    /// `root`, which is where a management VDOM usually is.
    pub vdom: Option<String>,
    /// Optional SNMP credentials, used only for devices that refuse SSH.
    /// SNMP credentials typed for this run. A list: v2c and v3
    /// can be mixed, and each is tried in turn.
    #[serde(default)]
    pub snmp: Vec<SnmpInput>,
    /// A saved credential to use instead of typed ones. The interface sends an
    /// id; the password is fetched inside Rust and never travels.
    pub credential_id: Option<String>,
    /// The project's other saved SSH logins, tried in order after the
    /// first when a device refuses it. By id; resolved from the vault here.
    #[serde(default)]
    pub fallback_credential_ids: Vec<String>,
    /// Saved SNMP credentials, likewise by reference. A list, for the same
    /// reason as `snmp`.
    #[serde(default)]
    pub snmp_credential_ids: Vec<String>,
    /// Which extra tables to read. Absent reads all of them.
    #[serde(default)]
    pub details: corelens_discover::crawl::DetailOptions,
    /// Saved credentials bound to devices, subnets or vendors.
    #[serde(default)]
    pub bindings: Vec<BindingInput>,
    /// Look up PTR names for what was found. Absent means yes.
    #[serde(default = "yes")]
    pub reverse_dns: bool,
    /// Devices at once, the per-device limit in seconds, and retries.
    /// Absent means 4, 300 and 1.
    pub concurrency: Option<usize>,
    pub per_host_timeout_secs: Option<u64>,
    pub retries: Option<u32>,
    /// The project the run is kept under, written device by device
    /// as the crawl goes. Absent means the run is not kept at all.
    #[serde(default)]
    pub project_id: Option<String>,
    /// Write a debug log of this run. Off unless asked for — a log
    /// nobody asked for is a file nobody is guarding.
    #[serde(default)]
    pub debug_log: bool,
    /// Keep every identity command's reply, redacted, for support.
    #[serde(default)]
    pub support_capture: bool,
    /// "direct" (the default), "throughParent", or
    /// "throughParentThenDirect" — whether to reach each device straight from
    /// this machine, or by hopping through the device that found it.
    #[serde(default)]
    pub reach: Option<String>,
    /// The subnets whose scan box is ticked — each swept for the
    /// login port, and what answers logged into after the neighbours.
    #[serde(default)]
    pub scan_subnets: Vec<String>,
}

fn yes() -> bool {
    true
}

/// A saved credential bound to a device, a subnet or a vendor.
/// Only the vault id travels; the secret is opened inside Rust.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BindingInput {
    /// "device", "subnet" or "vendor".
    pub scope: String,
    /// An address or hostname, a CIDR, or a vendor word.
    pub value: String,
    pub credential_id: String,
}

/// Opens each binding's credential. A binding whose scope does not parse is
/// dropped; one whose credential cannot be opened is an error, so a run never
/// silently skips a login the operator bound on purpose.
/// The saved credentials a crawl offers, by kind, and the bindings
/// that decide which devices each is offered to.
struct OfferedCredentials {
    ssh: Option<String>,
    snmp: Vec<String>,
    bound: Vec<(corelens_discover::bindings::Scope, String, String)>,
}

impl OfferedCredentials {
    fn of(
        state: &AppState,
        ssh: &Option<String>,
        snmp: &[String],
        bindings: &[(String, String, String)],
    ) -> Self {
        let bound = bindings
            .iter()
            .filter_map(|(scope, value, id)| {
                let scope = corelens_discover::bindings::Scope::parse(scope.trim(), value)?;
                let kind = crate::vault_commands::credential_kind(state, id).ok()?;
                Some((scope, id.clone(), kind))
            })
            .collect();
        Self {
            ssh: ssh.clone(),
            snmp: snmp.to_vec(),
            bound,
        }
    }

    /// The credentials offered to a device, by how it was reached.
    fn for_device(&self, d: &corelens_discover::crawl::CrawledDevice) -> Vec<String> {
        use corelens_discover::crawl::ReachedBy;
        let kind = match d.reached_by {
            ReachedBy::Ssh => "ssh",
            ReachedBy::Snmp => "snmp",
            ReachedBy::Reported => return Vec::new(),
        };
        let target = corelens_discover::bindings::Target {
            address: &d.address,
            port: d
                .details
                .ssh_port
                .or(d.details.telnet_port)
                .filter(|_| kind == "ssh"),
            hostname: Some(&d.hostname),
            platform: d.platform.as_deref(),
        };
        let mut ids: Vec<String> = match kind {
            "ssh" => self.ssh.iter().cloned().collect(),
            _ => self.snmp.clone(),
        };
        for (scope, id, k) in &self.bound {
            if bound_login_offered(k, kind)
                && corelens_discover::bindings::scope_matches(scope, &target)
                && !ids.contains(id)
            {
                ids.push(id.clone());
            }
        }
        ids
    }
}

/// Whether a login bound by a rule, of kind `bound`, is offered to a device
/// reached the `reached` way (`ssh` or `snmp`). Never one saved for
/// Windows servers: a domain account is offered to no network device.
fn bound_login_offered(bound: &str, reached: &str) -> bool {
    bound != crate::vault_commands::WINDOWS
        && (bound == reached || (reached == "ssh" && bound != "snmp"))
}

/// The port a crawl over `transport` logs in on first, `port` being the one
/// it was given: SSH's. Telnet has none of its own there and is on 23.
fn crawl_port(transport: Option<&str>, port: u16) -> u16 {
    match transport {
        Some("telnet") => 23,
        _ => port,
    }
}

/// A device a crawl read, as the log of logins says it: with the port it
/// was logged in to on where that is not 22. One reached by a hop from
/// another device was logged in to by that device, and one read over SNMP
/// by no login, so neither has a port the crawl can say.
fn crawled_at(
    hostname: &str,
    address: &str,
    details: &corelens_discover::crawl::DeviceDetails,
) -> String {
    let port = details.ssh_port.or(details.telnet_port).unwrap_or(22);
    crate::device_port::called_at(hostname, address, port)
}

/// The port a backup over telnet logs in on, `port` being the run's:
/// telnet alone on a port that is not SSH's is that port, otherwise
/// telnet's own.
pub(crate) fn backup_telnet_port(transport: corelens_discover::crawl::Transport, port: u16) -> u16 {
    if transport == corelens_discover::crawl::Transport::Telnet && port != 22 {
        port
    } else {
        23
    }
}

/// Each binding's login, opened, with the id it is saved under.
fn resolve_bindings_by_id(
    state: &AppState,
    inputs: &[BindingInput],
) -> CmdResult<Vec<(String, corelens_discover::bindings::Binding)>> {
    use corelens_discover::bindings::{Binding, Scope};
    let mut out = Vec::new();
    for b in inputs {
        let Some(scope) = Scope::parse(b.scope.trim(), &b.value) else {
            continue;
        };
        // A binding names a credential by id, and an id can go stale —
        // the credential was wiped, or this project was opened on a machine
        // whose vault never had it. **One stale binding used to fail the whole
        // crawl**, because a device somewhere on the diagram still pointed at
        // a deleted credential and `?` took the run down with it. A binding is
        // "try this one here" and is best-effort by construction, so one that
        // cannot be resolved is skipped and the run goes on.
        if !crate::vault_commands::credential_exists(state, &b.credential_id) {
            continue;
        }
        let kind = crate::vault_commands::credential_kind(state, &b.credential_id)?;
        // A login saved for Windows servers is sent to no device of a run.
        if kind == crate::vault_commands::WINDOWS {
            continue;
        }
        let binding = match kind.as_str() {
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
        out.push((b.credential_id.clone(), binding));
    }
    Ok(out)
}

/// The logins hosts accepted last time, opened for a crawl to offer each
/// its own first: those of `memory` that are among `saved`, the saved
/// logins this crawl offers at all. A login the project no longer keeps, or
/// that this run was not given, is left out, so nothing is offered for
/// having been accepted once.
pub(crate) fn remembered_for_crawl(
    memory: &crate::vault_commands::AcceptedLogins,
    saved: &[(String, Credentials)],
) -> (
    corelens_discover::ssh::RememberedLogins,
    tokio::sync::mpsc::UnboundedReceiver<corelens_discover::ssh::LoginOutcome>,
) {
    corelens_discover::ssh::RememberedLogins::new(memory.all().into_iter().filter_map(
        |(host, id)| {
            saved
                .iter()
                .find(|(saved_id, _)| *saved_id == id)
                .map(|(_, login)| (host, login.clone()))
        },
    ))
}

/// Notes what a crawl heard of one host's logins: the saved login it
/// accepted, by reference, in place of what was noted; nothing of a login
/// typed for the run, which has no reference; and what was noted forgotten
/// when the host was offered it and took another that is not saved, or none.
pub(crate) fn keep_login_outcome(
    state: &AppState,
    memory: &crate::vault_commands::AcceptedLogins,
    saved: &[(String, Credentials)],
    outcome: &corelens_discover::ssh::LoginOutcome,
) {
    let id = outcome.accepted.as_ref().and_then(|login| {
        saved
            .iter()
            .find(|(_, s)| corelens_discover::ssh::same_login(s, login))
            .map(|(id, _)| id.as_str())
    });
    if id.is_some() || outcome.remembered_refused {
        memory.note(
            state,
            &outcome.address,
            &outcome.ports,
            outcome.port,
            outcome.name.as_deref(),
            id,
        );
    }
}

/// SNMP credentials as the interface sends them.
///
/// Not `Debug`, for the same reason the SSH credentials are not: a community
/// string is a credential and belongs in no log line.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SnmpInput {
    /// "v2c" or "v3".
    pub version: String,
    /// v2c only.
    pub community: Option<String>,
    /// v3 only.
    pub username: Option<String>,
    /// "sha", "md5", "sha256"...
    pub auth_protocol: Option<String>,
    pub auth_password: Option<String>,
    /// "aes 256", "aes", "des"; absent means authentication without privacy.
    pub privacy: Option<String>,
    pub privacy_password: Option<String>,
}

impl SnmpInput {
    /// Returns `None` rather than a half-built credential: SNMP is optional,
    /// and an incomplete v3 user would fail on every device with an error that
    /// looks like the devices are at fault.
    fn into_auth(self) -> Option<SnmpAuth> {
        match self.version.as_str() {
            "v2c" => self
                .community
                .filter(|c| !c.is_empty())
                .map(|community| SnmpAuth::V2c { community }),
            "v3" => {
                let username = self.username.filter(|u| !u.is_empty())?;
                let auth_password = self.auth_password.filter(|p| !p.is_empty())?;
                Some(SnmpAuth::V3 {
                    username,
                    auth_protocol: AuthKind::parse(self.auth_protocol.as_deref().unwrap_or("sha"))?,
                    auth_password,
                    privacy: self.privacy.as_deref().and_then(PrivKind::parse),
                    privacy_password: self.privacy_password.unwrap_or_default(),
                })
            }
            _ => None,
        }
    }
}

/// Chooses between a saved credential and typed ones.
///
/// The saved reference wins when given, because sending both is how a stale
/// typed password silently overrides the one the user just picked from a list.
/// Fetching happens here, inside Rust, so the password never travels either
/// way across the interface boundary.
pub(crate) fn resolve_ssh(
    state: &AppState,
    saved: Option<&str>,
    typed: CredentialInput,
) -> CmdResult<Credentials> {
    match saved {
        Some(id) => crate::vault_commands::ssh_credentials(state, id),
        None => Ok(typed.into()),
    }
}

/// Logs in to `device` with the chosen saved login, or, when the device
/// refuses it, with every other SSH login the open project keeps, in
/// `project_login_order`'s order. Each login sent is noted against its own
/// id; only a refusal moves on to the next.
///
/// The chosen login stays first: it is the device's own, or the one a
/// person picked for this job. Among the others, the one this device
/// accepted last time, in any job, is tried before the rest; and the one
/// it accepts now is noted for the next.
pub async fn connect_with_project_logins(
    state: &AppState,
    device: &str,
    credential_id: &str,
    options: SshOptions,
    store: Arc<std::sync::Mutex<HostKeyStore>>,
    purpose: &str,
) -> CmdResult<corelens_discover::ssh::Device> {
    // The project the logins are noted against: the one open when the
    // device is dialled, not whichever is open once it answers.
    let project = crate::commands::open_project(state);
    let chain = crate::vault_commands::ssh_login_chain_for(
        state,
        project.as_deref(),
        credential_id,
        true,
        (device, options.port),
    )?;
    let place = crate::device_port::place(device, options.port);
    // In the ledger before the device is dialled.
    crate::device_ledger::device_action(state, purpose, &place, Some(credential_id))?;
    let logins = chain.credentials();
    let outcome =
        corelens_discover::ssh::connect_first_accepted(device, &logins, options, store, None).await;
    let sent = match &outcome {
        Ok((_, taken)) => taken + 1,
        Err(corelens_discover::ssh::SshError::AuthFailed { .. }) => logins.len(),
        Err(_) => 1,
    };
    match &outcome {
        Ok((session, taken)) => chain.accepted(state, *taken, Some(session.hostname())),
        // Every login refused, the remembered one among them.
        Err(corelens_discover::ssh::SshError::AuthFailed { .. }) => chain.refused_all(state),
        Err(_) => {}
    }
    for (i, (id, _)) in chain.logins.iter().take(sent).enumerate() {
        let what = if i == 0 {
            purpose.to_string()
        } else {
            format!("{purpose} (fallback login)")
        };
        crate::vault_commands::note_use(state, project.as_deref(), id, &what, &place);
    }
    outcome
        .map(|(session, _)| session)
        .map_err(|e| e.to_string())
}

/// What a job says when it would log in with no project open.
pub(crate) const NO_PROJECT_OPEN: &str =
    "Open a project first: remembered host keys belong to one project.";

/// Which project each store in flight was loaded for. A job may end after
/// the window has moved to another project, and what it learned belongs to
/// the project it ran in — not to whichever is open when it finishes.
static STORE_PROJECTS: std::sync::Mutex<
    Vec<(std::sync::Weak<std::sync::Mutex<HostKeyStore>>, String)>,
> = std::sync::Mutex::new(Vec::new());

/// Loads the open project's remembered host keys into a store the transport
/// can use. Only that project's: another project's key can neither vouch for
/// a device here nor refuse one, and two customers may share an address.
pub fn load_host_keys(state: &AppState) -> CmdResult<Arc<std::sync::Mutex<HostKeyStore>>> {
    let project = crate::commands::open_project(state).ok_or(NO_PROJECT_OPEN)?;
    let conn = state.db.lock().map_err(db_err)?;
    let pairs = db::all_host_keys(&conn, &project).map_err(db_err)?;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::from_pairs(pairs)));
    if let Ok(mut known) = STORE_PROJECTS.lock() {
        known.retain(|(weak, _)| weak.strong_count() > 0);
        known.push((Arc::downgrade(&store), project));
    }
    Ok(store)
}

/// The project a store was loaded for.
fn project_of(store: &Arc<std::sync::Mutex<HostKeyStore>>) -> Option<String> {
    let known = STORE_PROJECTS.lock().ok()?;
    known
        .iter()
        .find(|(weak, _)| weak.upgrade().is_some_and(|s| Arc::ptr_eq(&s, store)))
        .map(|(_, p)| p.clone())
}

/// Writes back any key learned during a run, into the project the run's
/// store was loaded for.
///
/// Called once a run finishes rather than per connection, because the store is
/// the source of truth while a crawl is in flight and the database only needs
/// to agree with it by the end.
///
/// `remember_host_key` refuses to overwrite, so this cannot launder a changed
/// key into the database: a device whose key differed never reached the point
/// of being remembered anyway, because the connection was refused.
pub fn persist_host_keys(app: &AppHandle, store: &Arc<std::sync::Mutex<HostKeyStore>>) {
    use tauri::Manager;
    persist_host_keys_to(&app.state::<AppState>(), store);
}

/// `persist_host_keys`, given the state rather than the app.
pub fn persist_host_keys_to(state: &AppState, store: &Arc<std::sync::Mutex<HostKeyStore>>) {
    let Some(project) = project_of(store) else {
        return;
    };
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let Ok(conn) = state.db.lock() else { return };
    // A project deleted while its job ran keeps nothing.
    if !db::project_exists(&conn, &project).unwrap_or(false) {
        return;
    }
    let Ok(guard) = store.lock() else { return };
    for (id, fingerprint) in guard.entries() {
        let _ = db::remember_host_key(&conn, &project, id, fingerprint, now_ms);
    }
}

pub(crate) fn parse_classes(names: &[String]) -> Vec<DeviceClass> {
    names
        .iter()
        .filter_map(|n| {
            DeviceClass::ALL
                .iter()
                .find(|c| serde_json::to_string(c).ok().as_deref() == Some(&format!("\"{n}\"")))
                .copied()
        })
        .collect()
}

fn parse_preference(kind: &str, interface: Option<&str>) -> AddressPreference {
    match kind {
        "management" => AddressPreference::Management,
        "first" => AddressPreference::First,
        "interface" => AddressPreference::Interface {
            name: interface.unwrap_or_default().to_string(),
        },
        _ => AddressPreference::Loopback,
    }
}

/// A crawl's first ledger record, written before any device is dialled:
/// its seeds, its login and how far it may go. An error means it must not
/// start.
#[allow(clippy::too_many_arguments)]
fn crawl_started(
    state: &AppState,
    project: Option<&str>,
    run_id: Option<&str>,
    seeds: &str,
    credential_id: Option<&str>,
    options: &CrawlOptions,
    kept_left_out: Option<usize>,
    typed: &[String],
    asked: Option<&crate::device_ledger::Asked>,
) -> CmdResult<()> {
    let body = serde_json::json!({
        "run": run_id,
        "seeds": crate::device_ledger::target_text(seeds),
        "login": crate::device_ledger::login(state, project, credential_id),
        "otherLogins": options.fallback_credentials.len(),
        "snmpLogins": options.snmp.len(),
        "boundLogins": options.bindings.len(),
        // Kept logins left out, the login being typed and the vault locked.
        "keptLoginsLeftOut": kept_left_out,
        "transport": format!("{:?}", options.transport).to_lowercase(),
        "maxHops": options.max_hops,
        "maxDevices": options.max_devices,
    });
    crate::device_ledger::started_for(
        state,
        project,
        crate::device_ledger::CRAWL_STARTED,
        body,
        typed,
        asked,
    )
    .map(|_| ())
}

/// A crawl's last ledger record: how it ended and how many devices it
/// reached, failed on and saw without visiting.
fn crawl_ended(
    state: &AppState,
    project: Option<&str>,
    run_id: Option<&str>,
    status: &str,
    result: &corelens_discover::crawl::CrawlResult,
    typed: &[String],
    asked: Option<&crate::device_ledger::Asked>,
) {
    let body = serde_json::json!({
        "run": run_id,
        "status": status,
        "devices": result.devices.len(),
        "failed": result.failures.len(),
        "notVisited": result.not_visited.len(),
    });
    crate::device_ledger::ended_for(
        state,
        project,
        crate::device_ledger::CRAWL_ENDED,
        body,
        typed,
        asked,
    );
}

/// A crawl's run from the moment it is written down until the crawl's own
/// task has it. Dropped before that (an error on the way to starting the
/// crawl), it closes the run as failed: a crawl that did not start leaves
/// no run marked running, and takes no place among the kept runs as one.
pub(crate) struct OpenedCrawlRun<'a> {
    db: &'a std::sync::Mutex<rusqlite::Connection>,
    run_id: Option<String>,
    started: bool,
}

impl<'a> OpenedCrawlRun<'a> {
    pub(crate) fn new(
        db: &'a std::sync::Mutex<rusqlite::Connection>,
        run_id: Option<&str>,
    ) -> Self {
        OpenedCrawlRun {
            db,
            run_id: run_id.map(str::to_string),
            started: false,
        }
    }

    /// The crawl is starting: its task closes the run from here.
    pub(crate) fn started(mut self) {
        self.started = true;
    }
}

impl Drop for OpenedCrawlRun<'_> {
    fn drop(&mut self) {
        if self.started {
            return;
        }
        if let Some(id) = &self.run_id {
            let conn = match self.db.lock() {
                Ok(conn) => conn,
                Err(poisoned) => poisoned.into_inner(),
            };
            let _ = crate::db::fail_crawl_run_if_running(&conn, id);
        }
    }
}

/// Starts a crawl. Returns as soon as it is scheduled; everything else arrives
/// on `corelens://crawl`.
#[tauri::command]
pub async fn start_crawl(
    app: AppHandle,
    state: State<'_, AppState>,
    input: CrawlInput,
    credentials: CredentialInput,
    // Tried in order when the first is rejected. One estate rarely has one
    // login: sites migrate between TACACS realms and appliances keep a local
    // account of their own.
    fallback_credentials: Option<Vec<CredentialInput>>,
) -> CmdResult<()> {
    crate::licence::permit(&state, crate::licence::Action::Crawl)?;
    crate::policy::permit_transport(input.transport.as_deref())?;
    let epoch = crate::commands::project_epoch();
    crate::commands::not_another_project(&state, input.project_id.as_deref().unwrap_or(""))?;
    state.limiter.allow(crate::ratelimit::Job::Crawl)?;
    // Which saved credentials this crawl offers, kept for the log.
    let input_credential_id = input.credential_id.clone();
    let input_snmp_ids = input.snmp_credential_ids.clone();
    let input_bindings: Vec<(String, String, String)> = input
        .bindings
        .iter()
        .map(|b| (b.scope.clone(), b.value.clone(), b.credential_id.clone()))
        .collect();
    let mut subnets = Vec::new();
    for s in &input.subnets {
        if s.trim().is_empty() {
            continue;
        }
        subnets.push(parse_cidr(s).map_err(|e| format!("{s}: {e}"))?);
    }

    let per_host_secs = input.per_host_timeout_secs.unwrap_or(300).clamp(30, 1_800);
    // The SNMP secrets, taken before the inputs below are moved into
    // the options, for the support capture's redaction.
    let snmp_secrets: Vec<String> = input
        .snmp
        .iter()
        .flat_map(|s| {
            [
                s.community.clone(),
                s.auth_password.clone(),
                s.privacy_password.clone(),
            ]
        })
        .flatten()
        .collect();
    // The saved SSH logins this crawl offers, by id: what a host accepts
    // is matched against them, to be remembered for it by reference.
    let mut saved_logins: Vec<(String, Credentials)> = Vec::new();
    if let Some(id) = input
        .credential_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    {
        if let Ok(login) = crate::vault_commands::ssh_credentials(&state, id) {
            saved_logins.push((id.to_string(), login));
        }
    }
    // Every other SSH login the project keeps, the ones the page names first.
    // With a login typed and the vault locked they are left out, with the
    // logins kept for a device, a subnet or a vendor: the typed one is
    // enough to start with.
    let kept = crate::vault_commands::kept_logins_for_run(
        &state,
        input.credential_id.as_deref(),
        &input.fallback_credential_ids,
        &input
            .bindings
            .iter()
            .map(|b| b.credential_id.as_str())
            .collect::<Vec<_>>(),
        None,
    )?;
    let kept_left_out = kept.left_out;
    let bound = match kept_left_out {
        Some(_) => Vec::new(),
        None => resolve_bindings_by_id(&state, &input.bindings)?,
    };
    let mut options = CrawlOptions {
        filter: DiscoveryFilter {
            subnets,
            crawl_classes: parse_classes(&input.crawl_classes),
            follow_anywhere: input.follow_anywhere,
            ..Default::default()
        }
        .bounded(),
        max_hops: input.max_hops.clamp(0, 32),
        max_devices: input.max_devices.clamp(1, 5_000),
        // A push factor still logs in one at a time (the auth gate);
        // commands afterwards may overlap.
        // Read once, because the SSH command timeout is derived from it.
        concurrency: input.concurrency.unwrap_or(4).clamp(1, 32),
        per_host_timeout: std::time::Duration::from_secs(per_host_secs),
        retries: input.retries.unwrap_or(1).min(3),
        second_factor: input.second_factor,
        address_preference: parse_preference(
            &input.address_preference,
            input.interface_name.as_deref(),
        ),
        ssh: SshOptions {
            port: input.port,
            // The inner timeout must fire before the outer budget.
            //
            // Both defaulted to 60 seconds and an operator can set the budget
            // from the panel while this one is not exposed at all. When the
            // budget wins, the failure is a sentence with nothing in it; when
            // this one wins, it is `SshError::CommandTimeout`, which says what
            // the device had sent. The richer error should always be the one
            // that happens, so this is kept a margin below the budget.
            command_timeout: std::time::Duration::from_secs(
                per_host_secs.saturating_sub(5).clamp(10, 60),
            ),
            ..SshOptions::default()
        },
        transport: match input.transport.as_deref() {
            Some("telnet") => corelens_discover::crawl::Transport::Telnet,
            Some("sshThenTelnet") => corelens_discover::crawl::Transport::SshThenTelnet,
            // Anything unrecognised is SSH. Falling back to telnet because a
            // string was misspelled would put credentials on the wire in
            // clear text without anyone asking for it.
            _ => corelens_discover::crawl::Transport::Ssh,
        },
        vdom: input
            .vdom
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or("root")
            .to_string(),
        // The project's saved logins first, in its order, then any
        // typed ones. One that has gone is one fewer to try.
        fallback_credentials: {
            let mut all = Vec::new();
            // And every other SSH login the project keeps.
            for (id, login) in kept.logins {
                saved_logins.push((id.clone(), login.clone()));
                all.push(login);
                crate::vault_commands::note_use(
                    &state,
                    None,
                    &id,
                    "Crawl (fallback login)",
                    &crate::device_port::dialled_on(
                        &input.seed,
                        [crawl_port(input.transport.as_deref(), input.port)],
                    ),
                );
            }
            all.extend(
                fallback_credentials
                    .unwrap_or_default()
                    .into_iter()
                    // A set with no username is an empty form, not a credential.
                    .filter(|c| !c.username.trim().is_empty())
                    .map(Credentials::from),
            );
            all
        },
        // Saved credentials first, then typed ones: a reference the operator
        // picked from a list is a deliberate choice, and a form left filled
        // in from last time is not. Every one that resolves is kept, because
        // trying several is the point.
        snmp: {
            let mut all = Vec::new();
            for id in &input.snmp_credential_ids {
                // "every one that resolves is kept" is what the comment
                // above has always said, and what the code did not do — a `?`
                // here meant one wiped credential in the list stopped the whole
                // scan. Trying several is the point; one that has gone is one
                // fewer to try.
                if !crate::vault_commands::credential_exists(&state, id) {
                    continue;
                }
                all.push(crate::vault_commands::snmp_credentials(&state, id)?);
            }
            all.extend(input.snmp.into_iter().filter_map(SnmpInput::into_auth));
            all
        },
        details: input.details,
        bindings: {
            saved_logins.extend(
                bound
                    .iter()
                    .filter_map(|(id, b)| b.ssh.clone().map(|login| (id.clone(), login))),
            );
            bound.into_iter().map(|(_, binding)| binding).collect()
        },
        // Hop through the device that found each one, when asked.
        reach: input
            .reach
            .as_deref()
            .map(corelens_discover::crawl::ReachMode::parse)
            .unwrap_or_default(),
        scan_subnets: corelens_discover::subnetscan::parse_scan_subnets(&input.scan_subnets)?,
        ..CrawlOptions::default()
    };

    let offered = OfferedCredentials::of(
        &state,
        &input_credential_id,
        &input_snmp_ids,
        &input_bindings,
    );
    let store = load_host_keys(&state)?;
    // The login is read before the crawl is written down: a saved login
    // that is no longer there, or a locked vault, refuses the crawl and
    // leaves no run behind.
    let credentials = resolve_ssh(&state, input.credential_id.as_deref(), credentials)?;
    // One crawl at a time, and a second is refused rather than
    // silently replacing the first.
    let ticket = state.jobs.start(crate::jobs::Kind::Crawl)?;
    let token = ticket.token();

    // The run is opened now and written device by device, so a
    // process that dies under a two-hour crawl leaves what it had found. A
    // run that cannot be opened is reported now rather than discovered
    // missing afterwards — the lesson.
    let run_id = match input
        .project_id
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        Some(project_id) => {
            let id = format!("crawl-{}", crate::db::now_ms());
            let conn = state.db.lock().map_err(db_err)?;
            crate::db::open_crawl_run(&conn, &id, project_id, crate::db::now_ms(), &input.seed)
                .map_err(|e| format!("could not keep this crawl: {e}"))?;
            Some(id)
        }
        None => None,
    };
    // From here until the crawl's own task has it, an error closes the run
    // it would leave marked running.
    let opened = OpenedCrawlRun::new(&state.db, run_id.as_deref());

    let (tx, mut rx) = tokio::sync::mpsc::channel(1024);
    let emitter = app.clone();
    let pump_run_id = run_id.clone();
    let progress = ticket.progress();
    // Each login's use is noted in the crawl's project, whatever is open
    // by the time a device answers.
    let crawl_project = input
        .project_id
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .or_else(|| crate::commands::open_project(&state));
    // Which saved login each host of the project accepted last time,
    // whichever job found it: each is offered its own first, and what
    // each accepts now is noted as the crawl goes.
    let login_memory = crate::vault_commands::AcceptedLogins::load(
        &state,
        crawl_project.as_deref().unwrap_or_default(),
    );
    let (remembered, mut heard) = remembered_for_crawl(&login_memory, &saved_logins);
    options.remembered_logins = remembered;
    let pump = tauri::async_runtime::spawn(async move {
        // A crawl finds its own size as it goes, so `done` counts
        // devices settled — reached or failed — and there is no total.
        let mut settled: u64 = 0;
        loop {
            let event = tokio::select! {
                event = rx.recv() => match event {
                    Some(event) => event,
                    None => break,
                },
                Some(outcome) = heard.recv() => {
                    use tauri::Manager;
                    keep_login_outcome(
                        &emitter.state::<AppState>(),
                        &login_memory,
                        &saved_logins,
                        &outcome,
                    );
                    continue;
                }
            };
            match &event {
                CrawlEvent::Visiting { address, .. } => {
                    progress.set(format!("Visiting {address}"), settled, None)
                }
                CrawlEvent::Reached(_) | CrawlEvent::Failed { .. } => {
                    settled += 1;
                    progress.set("Crawling", settled, None);
                }
                _ => {}
            }
            if let CrawlEvent::Reached(device) = &event {
                use tauri::Manager;
                let state = emitter.state::<AppState>();
                // Every device reached, against the saved credentials
                // this crawl offered it — the chosen ones and the bindings
                // that match it.
                for id in offered.for_device(device) {
                    crate::vault_commands::note_use(
                        &state,
                        crawl_project.as_deref(),
                        &id,
                        "Crawl",
                        &crawled_at(&device.hostname, &device.address, &device.details),
                    );
                }
                // On disk before the interface even hears of it.
                if let Some(run_id) = &pump_run_id {
                    if let (Ok(conn), Ok(json)) = (state.db.lock(), serde_json::to_string(device)) {
                        if let Err(e) = crate::db::append_crawl_device(&conn, run_id, &json) {
                            crate::applog::warn(
                                "crawl",
                                &format!(
                                    "could not write {} to crawl run {run_id}: {e}",
                                    device.address
                                ),
                            );
                        }
                    }
                }
            }
            crate::commands::emit_in(&emitter, epoch, "corelens://crawl", &event);
        }
        // What the last devices accepted, said as the crawl ended.
        while let Ok(outcome) = heard.try_recv() {
            use tauri::Manager;
            keep_login_outcome(
                &emitter.state::<AppState>(),
                &login_memory,
                &saved_logins,
                &outcome,
            );
        }
    });

    let seed = input.seed;
    let reverse_dns = input.reverse_dns;
    let persist_store = Arc::clone(&store);

    // The support capture, opened now for the same reason as the
    // debug log below. Every secret the run holds is handed to the redaction
    // before a single reply is written.
    // One stamp for the run, so the log and the replies share a folder.
    let run_stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    // Everything this run writes goes under its own project's folder, so it
    // is deleted with the project and never sits beside another's.
    let ledger_project = crate::commands::open_project(&state);
    let files = crate::db::project_dir(ledger_project.as_deref().ok_or(NO_PROJECT_OPEN)?);
    let login_files = files.clone();
    // Every secret typed for this crawl, kept out of its ledger records as
    // the vault's are.
    let typed: Vec<String> = credentials
        .secrets()
        .into_iter()
        .chain(
            options
                .fallback_credentials
                .iter()
                .flat_map(|c| c.secrets()),
        )
        .chain(snmp_secrets.iter().cloned())
        .collect();
    if input.support_capture {
        let stamp = run_stamp;
        let mut secrets: Vec<String> = credentials.secrets();
        for c in &options.fallback_credentials {
            secrets.extend(c.secrets());
        }
        secrets.extend(snmp_secrets);
        // Saved SNMP logins and the logins bound to a device or a subnet are
        // sent on this run too, so they are redacted from it too.
        for auth in &options.snmp {
            secrets.extend(auth.secrets());
        }
        for binding in &options.bindings {
            if let Some(c) = &binding.ssh {
                secrets.extend(c.secrets());
            }
            if let Some(a) = &binding.snmp {
                secrets.extend(a.secrets());
            }
        }
        let folder = corelens_discover::support::folder_under(&files, stamp);
        let capture = corelens_discover::support::SupportCapture::open(folder, secrets)
            .map_err(|e| format!("could not open the support capture: {e}"))?;
        options.ssh.support_capture = Some(Arc::new(capture));
    }

    // Started here rather than inside the run, so a file that cannot
    // be opened is reported now. Somebody ticked a box and is waiting for a
    // file; silently not writing one is worse than saying so.
    if input.debug_log {
        // Beside the replies, in the run's own diagnostic folder,
        // when both were asked for; on its own otherwise.
        let dir = if input.support_capture {
            corelens_discover::support::diagnostic_folder(&files, run_stamp)
        } else {
            files.join("logs")
        };
        let _ = std::fs::create_dir_all(&dir);
        let header = format!(
            "Corelens {} — crawl debug log\nSeeds: {seed}\nMax hops: {}",
            env!("CARGO_PKG_VERSION"),
            options.max_hops,
        );
        let file = if input.support_capture {
            dir.join("debug.log")
        } else {
            dir.join(format!("crawl-{run_stamp}.log"))
        };
        corelens_discover::debuglog::start(&file, &header)
            .map_err(|e| format!("could not open the debug log: {e}"))?;
        // Which kind of login the run has, never whose.
        corelens_discover::ssh::say_login_kind(
            "crawl",
            input_credential_id.is_some(),
            options.fallback_credentials.len(),
        );
    } else {
        // A previous run may have left it on.
        corelens_discover::debuglog::stop();
    }

    // In the ledger before the first device is dialled; a crawl that
    // cannot be recorded does not start.
    // Whether this is the run of an assistant's proposal, which still
    // waits to hear what came of it: its records then say who asked.
    let asked = {
        use tauri::Manager;
        ledger_project.as_deref().and_then(|project| {
            app.try_state::<crate::mcp::changes::ChangeHub>()
                .and_then(|hub| {
                    hub.discoveries
                        .asked(project, "crawl", &[seed.trim().to_string()])
                })
        })
    };
    let started = crawl_started(
        &state,
        ledger_project.as_deref(),
        run_id.as_deref(),
        &seed,
        input_credential_id.as_deref(),
        &options,
        kept_left_out,
        &typed,
        asked.as_ref(),
    );
    if let Err(e) = started {
        corelens_discover::debuglog::stop();
        return Err(e);
    }
    opened.started();
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        // Addresses, names and ranges, resolved and narrowed to what
        // answers on a port the run logs in on; what could not be used is
        // reported.
        let (parsed, mut skipped) = corelens_discover::seeds::parse_seeds(&seed);
        // A seed is always dialled, whatever the subnet limit says.
        //
        // "Stay inside these subnets" governs where a crawl *spreads* — it is
        // what stops it walking neighbour to neighbour into a network nobody
        // asked about, and `should_crawl` still enforces that on every
        // neighbour. A seed is not a neighbour: somebody typed it and pressed
        // scan, which is as explicit as an instruction gets. Filtering it here
        // meant a seed outside the limit was dropped silently and the run
        // reached nothing, which reads as the app being broken rather than as
        // the boundary being enforced.
        let ports = options.transport.login_ports(options.ssh.port);
        let (seeds, more) =
            corelens_discover::seeds::resolve_seeds(&parsed, &ports, |_| true).await;
        skipped.extend(more);
        for s in skipped {
            let _ = tx
                .send(CrawlEvent::Skipped {
                    name: s.seed,
                    reason: s.reason,
                })
                .await;
        }
        let mut result = crawl_from(&seeds, credentials, options, store, tx, token).await;
        // A device that never reached a prompt leaves what it sent on
        // disk, without being asked. A crawl is often tested on a
        // different machine to the one being diagnosed from, so a Save dialog
        // one has to know to press is no use — the file has to already exist,
        // and the path has to be on screen.
        write_login_transcripts(&login_files, &mut result.failures);
        // Names from reverse DNS where nothing else named a device.
        if reverse_dns && !result.cancelled {
            corelens_discover::ptr::enrich_names(&mut result, |ip| {
                corelens_probe::sweep::reverse_name(ip, 1_500)
            })
            .await;
        }
        // Emitted separately from the event stream because it carries the
        // neighbours that were seen but never visited, which no single event
        // contains.
        // Before the result, so a host key learned on the last device is
        // already durable by the time the interface reacts.
        persist_host_keys(&handle, &persist_store);
        // `tx` went into `crawl_from` and is gone, so the pump drains
        // and ends; waiting for it means the last device is on disk before
        // the run is closed.
        let _ = pump.await;
        let status = if result.cancelled {
            "cancelled"
        } else {
            "complete"
        };
        if let Some(run_id) = &run_id {
            use tauri::Manager;
            let state = handle.state::<AppState>();
            let summary = serde_json::json!({
                "notVisited": result.not_visited,
                "failures": result.failures,
                "cancelled": result.cancelled,
                "firstSeenKeys": result.first_seen_keys,
            });
            // The devices as finished — point-to-point links joined,
            // reverse-DNS names — replace the copies written as each arrived.
            let finished: Vec<String> = result
                .devices
                .iter()
                .filter_map(|d| serde_json::to_string(d).ok())
                .collect();
            let closed = state.db.lock().map_err(|e| e.to_string()).and_then(|conn| {
                if !finished.is_empty() {
                    crate::db::rewrite_crawl_devices(&conn, run_id, &finished)
                        .map_err(|e| e.to_string())?;
                }
                crate::db::close_crawl_run(&conn, run_id, status, &summary.to_string())
                    .map_err(|e| e.to_string())
            });
            if let Err(e) = closed {
                crate::applog::warn("crawl", &format!("could not close crawl run {run_id}: {e}"));
            }
        }
        {
            use tauri::Manager;
            crawl_ended(
                &handle.state::<AppState>(),
                ledger_project.as_deref(),
                run_id.as_deref(),
                status,
                &result,
                &typed,
                asked.as_ref(),
            );
        }
        crate::commands::emit_in(
            &handle,
            epoch,
            "corelens://crawl-result",
            serde_json::json!({
                "devices": result.devices,
                "notVisited": result.not_visited,
                "failures": result.failures,
                "cancelled": result.cancelled,
                "firstSeenKeys": result.first_seen_keys,
                "runId": run_id,
                "status": status,
                // Where the replies went.
                "supportCapture": result.support_capture,
                // The log is closed here, and its path told. The page
                // has read `debugLogPath` and nothing ever sent
                // it, so the "Open folder" button never had anything to open.
                "debugLogPath": corelens_discover::debuglog::stop(),
            }),
        );
        // The slot empties when the crawl does, however it ended.
        drop(ticket);
        drop(result);
        crate::memory::give_back();
    });

    Ok(())
}

/// Writes the login stream of every device that failed with one, and records
/// where it went.
///
/// Into the project's own folder under the app's data folder —
/// `%LOCALAPPDATA%\Corelens\projects\<id>\logins` on Windows — because that is somewhere the app can always write and somewhere
/// an operator can be told to look. One file per device per run; the address
/// and the time are in the name so two runs do not overwrite each other.
///
/// A failure to write is not reported as a crawl failure: the crawl already
/// failed, and a second error about a log file would bury the first.
fn write_login_transcripts(
    project_files: &std::path::Path,
    failures: &mut [corelens_discover::CrawlFailure],
) {
    write_login_transcripts_into(&project_files.join("logins"), failures);
}

/// The part that does not need to know where the app keeps its data, so that
/// it can be tested somewhere harmless.
fn write_login_transcripts_into(
    dir: &std::path::Path,
    failures: &mut [corelens_discover::CrawlFailure],
) {
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    for failure in failures.iter_mut() {
        let Some(bytes) = failure.transcript.take() else {
            continue;
        };
        // The address goes in the file name, so anything that is not plainly
        // part of an address does not.
        let safe: String = failure
            .address
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let path = dir.join(format!("{safe}-{stamp}.log"));
        let body = format!(
            "Corelens {} — login transcript for {}\n\
             What this is: every byte {} sent between the password being \n\
             accepted and the crawl giving up, with control characters \n\
             written the way they would be typed. Nothing was run on the \n\
             device; this is the login only, so it holds no configuration.\n\
             Why it exists: the device never drew a prompt Corelens could \n\
             recognise. What it sent is the only thing that explains why.\n\
             \n\
             {}\n\
             \n\
             ---- begin ----\n{}\n---- end ----\n",
            env!("CARGO_PKG_VERSION"),
            failure.address,
            failure.address,
            failure.reason,
            corelens_discover::cli::escape_for_reading(&bytes),
        );
        if std::fs::write(&path, body).is_ok() {
            crate::db::owner_only(&path);
            failure.transcript_path = Some(path.to_string_lossy().into_owned());
        }
    }
}

/// Can `device` reach `target`? Asked of the device itself, over SSH
/// with a saved credential, with its own ping. The target must be an IPv4
/// address; it is parsed before it goes anywhere near a command line.
#[tauri::command]
pub async fn ping_from_device(
    app: AppHandle,
    state: State<'_, AppState>,
    device: String,
    credential_id: String,
    target: String,
    count: Option<u32>,
    port: Option<u16>,
) -> CmdResult<corelens_discover::pathcheck::PingFromDevice> {
    crate::licence::permit(&state, crate::licence::Action::Connect)?;
    state.limiter.allow(crate::ratelimit::Job::DevicePing)?;
    let target: std::net::Ipv4Addr = target
        .trim()
        .parse()
        .map_err(|_| format!("{} is not an IPv4 address", target.trim()))?;
    let store = load_host_keys(&state)?;
    let mut session = connect_with_project_logins(
        &state,
        device.trim(),
        &credential_id,
        device_ssh_options(&state, &device, port),
        Arc::clone(&store),
        "Ping from a device",
    )
    .await?;
    let output = session
        .run(&corelens_discover::pathcheck::ping_command(
            target,
            count.unwrap_or(3),
        ))
        .await
        .map_err(|e| e.to_string());
    session.close().await;
    persist_host_keys(&app, &store);
    let output = output?;
    corelens_discover::pathcheck::parse_ios_ping(&output).ok_or_else(|| {
        format!(
            "{} did not report a result: {}",
            device.trim(),
            output.lines().last().unwrap_or("").trim()
        )
    })
}

/// One device asked what it is — model, serials, software, stack members —
/// and nothing else. Not a crawl: one login to the one address given, the
/// identity questions `corelens_discover::deviceinfo` lists, no question
/// about a neighbour, and no other address contacted. Nothing is kept but
/// what is returned.
#[tauri::command]
pub async fn get_device_info(
    app: AppHandle,
    state: State<'_, AppState>,
    device: String,
    credential_id: String,
    port: Option<u16>,
) -> CmdResult<corelens_discover::deviceinfo::DeviceInfo> {
    crate::licence::permit(&state, crate::licence::Action::Connect)?;
    state.limiter.allow(crate::ratelimit::Job::DeviceInfo)?;
    let device = device.trim();
    if device.is_empty() {
        return Err("That device has no address to connect to.".into());
    }
    let store = load_host_keys(&state)?;
    let options = device_ssh_options(&state, device, port);
    let mut session = connect_with_project_logins(
        &state,
        device,
        &credential_id,
        options,
        Arc::clone(&store),
        "Get device info",
    )
    .await?;
    let info = corelens_discover::deviceinfo::read(&mut session, device).await;
    session.close().await;
    persist_host_keys(&app, &store);
    Ok(info)
}

/// One device asked who is on its ports, and nobody gone to.
///
/// For checking a diagram somebody drew against the devices on it: the
/// neighbour tables of this one address, and its own port table for what
/// each port is made of. No neighbour is contacted, here or afterwards —
/// the answer goes back to the page, which matches it to what is drawn.
#[tauri::command]
pub async fn get_device_links(
    app: AppHandle,
    state: State<'_, AppState>,
    device: String,
    credential_id: String,
    port: Option<u16>,
) -> CmdResult<corelens_discover::devicelinks::DeviceLinks> {
    crate::licence::permit(&state, crate::licence::Action::Connect)?;
    state.limiter.allow(crate::ratelimit::Job::DeviceLinks)?;
    let device = device.trim();
    if device.is_empty() {
        return Err("That device has no address to connect to.".into());
    }
    let store = load_host_keys(&state)?;
    let options = device_ssh_options(&state, device, port);
    let mut session = connect_with_project_logins(
        &state,
        device,
        &credential_id,
        options,
        Arc::clone(&store),
        "Fill in drawn links",
    )
    .await?;
    let links = corelens_discover::devicelinks::read(&mut session).await;
    session.close().await;
    persist_host_keys(&app, &store);
    Ok(links)
}

/// What a device saw, hop by hop, running its own traceroute.
///
/// The platform is read off the device's version banner first, the way a
/// crawl does, because the command is the platform's own. A platform with
/// no traceroute this reads is refused by name.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeasuredTrace {
    pub hops: Vec<corelens_discover::trace::TraceHop>,
    pub command: String,
    pub platform: String,
    /// False when the device was still tracing at the time limit, or when
    /// it was stopped.
    pub complete: bool,
    /// Whether it was a Stop that ended it, and not the time limit.
    pub stopped: bool,
    pub elapsed_ms: u64,
}

/// A device's trace so far, on `corelens://tracert`.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TracertProgress {
    pub device: String,
    pub target: String,
    pub hops: Vec<corelens_discover::trace::TraceHop>,
    pub elapsed_ms: u64,
}

/// Logs in, reads the version banner and hands back the dialect it names.
async fn identify(
    session: &mut corelens_discover::ssh::Device,
) -> (String, Box<dyn corelens_discover::dialect::Dialect>) {
    // One spelling at a time, and only those worth asking of what has
    // answered so far. Where none identified the platform the version is
    // empty: what a device said in refusing a command is not its version.
    let mut probe = corelens_discover::dialect::VersionProbe::new();
    while let Some(command) = probe.next_command() {
        probe.answered(session.run(command).await.unwrap_or_default());
    }
    let version = probe.into_banner();
    let dialect = corelens_discover::dialect::dialect_for(&version);
    (version, dialect)
}

/// How a device is logged in to for a question asked of it alone (what it
/// is, its links, a ping or a trace from it, the leg it hashes a flow
/// onto): on the port the page gives, typed or the device's own, else the
/// one its run reached it on, else 22.
fn device_ssh_options(state: &AppState, device: &str, port: Option<u16>) -> SshOptions {
    use crate::device_port::{for_page, ssh_options, Over};
    ssh_options(for_page(state, None, device, port, Over::Ssh))
}

#[tauri::command]
pub async fn traceroute_from_device(
    app: AppHandle,
    state: State<'_, AppState>,
    device: String,
    credential_id: String,
    target: String,
    port: Option<u16>,
) -> CmdResult<MeasuredTrace> {
    crate::licence::permit(&state, crate::licence::Action::Connect)?;
    let epoch = crate::commands::project_epoch();
    state
        .limiter
        .allow(crate::ratelimit::Job::DeviceTraceroute)?;
    let target: std::net::Ipv4Addr = target
        .trim()
        .parse()
        .map_err(|_| format!("{} is not an IPv4 address", target.trim()))?;
    let store = load_host_keys(&state)?;
    // A job, so it is in the job strip with its time and a Stop, and one
    // runs at a time. The slot empties when this returns, however it ends.
    let ticket = state.jobs.start(crate::jobs::Kind::Traceroute)?;
    let token = ticket.token();
    let progress = ticket.progress();
    progress.set(format!("Logging in to {}", device.trim()), 0, None);
    // A traceroute waits on every silent hop; three minutes covers thirty.
    let options = SshOptions {
        command_timeout: std::time::Duration::from_secs(180),
        ..device_ssh_options(&state, &device, port)
    };
    let stopped_before = || {
        format!(
            "The traceroute from {} was stopped before it began.",
            device.trim()
        )
    };
    // Stop takes effect while the login waits (a second factor, a slow
    // device) and while the platform is asked, not only once the trace runs.
    let connected = tokio::select! {
        c = connect_with_project_logins(
            &state,
            device.trim(),
            &credential_id,
            options,
            Arc::clone(&store),
            "Traceroute from a device",
        ) => Some(c),
        () = token.cancelled() => None,
    };
    let Some(connected) = connected else {
        persist_host_keys(&app, &store);
        return Err(stopped_before());
    };
    let mut session = connected?;
    if token.is_cancelled() {
        session.close().await;
        persist_host_keys(&app, &store);
        return Err(stopped_before());
    }
    let identified = tokio::select! {
        i = identify(&mut session) => Some(i),
        () = token.cancelled() => None,
    };
    let Some((_, dialect)) = identified else {
        session.close().await;
        persist_host_keys(&app, &store);
        return Err(stopped_before());
    };
    // The hops as the device prints them, to the Tracert tab, with the time so far.
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    session.watch(Some(tx));
    let started = std::time::Instant::now();
    let (app2, from, to) = (app.clone(), device.trim().to_string(), target.to_string());
    // What the device has printed so far, kept where a Stop can read it.
    let printed = Arc::new(std::sync::Mutex::new(String::new()));
    let printed2 = Arc::clone(&printed);
    let relay_progress = progress.clone();
    progress.set(format!("Tracing to {target}"), 0, None);
    let relay = tokio::spawn(async move {
        let mut seen = String::new();
        let mut last = 0usize;
        while let Some(chunk) = rx.recv().await {
            seen.push_str(&chunk);
            if let Ok(mut p) = printed2.lock() {
                p.clone_from(&seen);
            }
            let hops = corelens_discover::trace::parse_traceroute(
                &corelens_discover::cli::readable(&seen),
            );
            if hops.len() != last {
                last = hops.len();
                relay_progress.set(format!("Tracing to {to}"), last as u64, None);
                crate::commands::emit_in(
                    &app2,
                    epoch,
                    "corelens://tracert",
                    &TracertProgress {
                        device: from.clone(),
                        target: to.clone(),
                        hops,
                        elapsed_ms: started.elapsed().as_millis() as u64,
                    },
                );
            }
        }
    });
    let outcome = match corelens_discover::trace::traceroute_command(dialect.family(), target) {
        // Stop ends the command: the run is given up and the session
        // closed below, which ends the traceroute on the device. What it
        // had printed is kept, as a trace cut short.
        Some(command) => match tokio::select! {
            ran = session.run(&command) => Some(ran),
            () = token.cancelled() => None,
        } {
            Some(Ok(out)) => Ok((command, out, true, false)),
            // A trace that reaches its limit keeps what arrived.
            Some(Err(corelens_discover::ssh::SshError::CommandTimeout { .. })) => {
                let partial = session.take_partial(&command);
                Ok((command, partial, false, false))
            }
            Some(Err(e)) => Err(e.to_string()),
            None => {
                let seen = printed.lock().map(|p| p.clone()).unwrap_or_default();
                Ok((
                    command,
                    corelens_discover::cli::readable(&seen),
                    false,
                    true,
                ))
            }
        },
        None => Err(format!(
            "{} runs {}, which has no traceroute this can read.",
            device.trim(),
            dialect.name()
        )),
    };
    session.watch(None);
    session.close().await;
    relay.abort();
    persist_host_keys(&app, &store);
    let (command, output, complete, stopped) = outcome?;
    let hops = corelens_discover::trace::parse_traceroute(&output);
    if hops.is_empty() {
        return Err(if token.is_cancelled() {
            format!(
                "The traceroute from {} was stopped before it printed a hop.",
                device.trim()
            )
        } else if complete {
            format!(
                "{} did not report a trace: {}",
                device.trim(),
                output.lines().last().unwrap_or("").trim()
            )
        } else {
            format!(
                "{} printed no hop in {} s.",
                device.trim(),
                started.elapsed().as_secs()
            )
        });
    }
    drop(ticket);
    Ok(MeasuredTrace {
        hops,
        command,
        platform: dialect.name().to_string(),
        complete,
        stopped,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

/// Which equal-cost leg a device hashes one flow onto, from the
/// device's own answer.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeasuredLeg {
    pub next_hop: String,
    pub interface: Option<String>,
    pub command: String,
}

// A Tauri command takes its arguments flat, as `terminal.rs` already allows.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn ecmp_leg_from_device(
    app: AppHandle,
    state: State<'_, AppState>,
    device: String,
    credential_id: String,
    source: String,
    destination: String,
    protocol: Option<u8>,
    source_port: Option<u16>,
    destination_port: Option<u16>,
    port: Option<u16>,
) -> CmdResult<MeasuredLeg> {
    crate::licence::permit(&state, crate::licence::Action::Connect)?;
    state.limiter.allow(crate::ratelimit::Job::DeviceHash)?;
    let source: std::net::Ipv4Addr = source
        .trim()
        .parse()
        .map_err(|_| format!("{} is not an IPv4 address", source.trim()))?;
    let destination: std::net::Ipv4Addr = destination
        .trim()
        .parse()
        .map_err(|_| format!("{} is not an IPv4 address", destination.trim()))?;
    let store = load_host_keys(&state)?;
    let mut session = connect_with_project_logins(
        &state,
        device.trim(),
        &credential_id,
        device_ssh_options(&state, &device, port),
        Arc::clone(&store),
        "ECMP hash from a device",
    )
    .await?;
    let (_, dialect) = identify(&mut session).await;
    let ports = source_port.zip(destination_port);
    let outcome = match corelens_discover::trace::ecmp_command(
        dialect.family(),
        source,
        destination,
        protocol,
        ports,
    ) {
        Some(command) => session
            .run(&command)
            .await
            .map_err(|e| e.to_string())
            .map(|out| (command, out)),
        None => Err(format!(
            "{} runs {}, which cannot be asked which leg it hashes a flow onto.",
            device.trim(),
            dialect.name()
        )),
    };
    session.close().await;
    persist_host_keys(&app, &store);
    let (command, output) = outcome?;
    let leg = corelens_discover::trace::parse_ecmp_leg(&output).ok_or_else(|| {
        format!(
            "{} did not name a leg: {}",
            device.trim(),
            output.lines().last().unwrap_or("").trim()
        )
    })?;
    Ok(MeasuredLeg {
        next_hop: leg.next_hop,
        interface: leg.interface,
        command,
    })
}

#[tauri::command]
pub fn cancel_crawl(state: State<'_, AppState>) -> CmdResult<()> {
    state.jobs.cancel(crate::jobs::Kind::Crawl);
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BackupInput {
    /// A saved credential to use instead of typed ones.
    pub credential_id: Option<String>,
    pub targets: Vec<BackupTarget>,
    /// "running", "startup", or both.
    pub kinds: Vec<String>,
    pub second_factor: bool,
    pub port: u16,
    /// Show commands run on every selected device.
    #[serde(default)]
    pub show_commands: Vec<String>,
    /// How to stop paging first: "auto", "cisco-asa", "palo-alto" and so on.
    #[serde(default)]
    pub paging: Option<String>,
    /// How capture files are named; blank or absent is the default.
    #[serde(default)]
    pub file_pattern: Option<String>,
    /// Ask each Cisco device to send its configuration over SNMP to the
    /// project's SFTP server (named in Settings), using the saved
    /// read-write SNMP credential here. Absent means every device is read
    /// over SSH. A device that cannot — no such table, a read-only
    /// credential — is read over SSH as usual.
    #[serde(default)]
    pub snmp_copy: Option<SnmpCopyInput>,
    /// File each device's interface, ARP, MAC and routing tables with its
    /// backup. Absent means no.
    #[serde(default)]
    pub tables: bool,
    /// "ssh", "telnet", or "sshThenTelnet", as for a crawl. Absent means SSH.
    #[serde(default)]
    pub transport: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SnmpCopyInput {
    /// The saved SNMP credential the device accepts a write from.
    pub credential_id: String,
    /// Absent means 161.
    pub port: Option<u16>,
}

/// How a backup reaches a device's command line. Anything unrecognised is
/// SSH: a misspelled word must never put logins on the wire in clear text.
pub(crate) fn backup_transport(word: Option<&str>) -> corelens_discover::crawl::Transport {
    use corelens_discover::crawl::Transport;
    match word {
        Some("telnet") => Transport::Telnet,
        Some("sshThenTelnet") => Transport::SshThenTelnet,
        _ => Transport::Ssh,
    }
}

/// The SNMP backup a run asked for: the read-write credential from the
/// vault, and the SFTP server from the project's settings — host, port,
/// folder and the saved login the device is given. Each use is noted
/// against its credential, as every other use is.
fn snmp_backup_for(
    app: &AppHandle,
    state: &AppState,
    project_id: &str,
    ask: &SnmpCopyInput,
    devices: usize,
) -> CmdResult<corelens_discover::capture::SnmpBackup> {
    let settings = {
        let conn = state.db.lock().map_err(db_err)?;
        db::project_settings(&conn, project_id).map_err(db_err)?
    };
    let host = settings
        .get("sftpHost")
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())
        .ok_or("Name the SFTP server devices send their configuration to under Settings first.")?;
    let port = settings
        .get("sftpPort")
        .and_then(|p| p.trim().parse::<u16>().ok())
        .filter(|p| *p > 0)
        .unwrap_or(22);
    let folder = settings
        .get("sftpFolder")
        .map(|f| f.trim().to_string())
        .unwrap_or_default();
    let login_id = settings
        .get("sftpCredentialId")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or("Save the SFTP server's login under Settings first.")?;
    let (username, password) = crate::vault_commands::sftp_credentials(state, &login_id)?;
    let auth = crate::vault_commands::snmp_credentials(state, &ask.credential_id)?;
    crate::vault_commands::note_use(
        state,
        Some(project_id),
        &ask.credential_id,
        "Configuration backup over SNMP (write)",
        &counted(devices, "device", "devices"),
    );
    crate::vault_commands::note_use(
        state,
        Some(project_id),
        &login_id,
        "SFTP server for backups over SNMP",
        &crate::device_port::place(&host, port),
    );
    // Each device is recorded in the ledger before it is told to send a
    // configuration; one that cannot be recorded is not told.
    let before_write = {
        let app = app.clone();
        let (project, credential, server) = (
            project_id.to_string(),
            ask.credential_id.clone(),
            host.clone(),
        );
        corelens_discover::capture::WriteGuard(Arc::new(
            move |target: &BackupTarget, name: &str, kind: BackupKind| {
                use tauri::Manager;
                let write = crate::device_ledger::SnmpWrite {
                    project: Some(&project),
                    credential_id: &credential,
                    address: &target.address,
                    name,
                    configuration: kind.slug(),
                    server: &server,
                    typed: &[],
                };
                crate::device_ledger::snmp_write(&app.state::<AppState>(), &write).map(|_| ())
            },
        ))
    };
    Ok(corelens_discover::capture::SnmpBackup {
        before_write: Some(before_write),
        copy: corelens_discover::snmp_backup::SnmpCopy {
            auth,
            port: ask.port.filter(|p| *p > 0).unwrap_or(161),
            timeout: std::time::Duration::from_secs(5),
            // A large configuration over a slow management link; the device
            // is polled once a second meanwhile.
            wait: std::time::Duration::from_secs(180),
        },
        server: corelens_discover::snmp_backup::SftpServer {
            host,
            port,
            folder,
            username,
            password,
        },
    })
}

/// What the logins a run offers are saved under, for saying which one a
/// device took: the run's own first (none where it was typed), then the
/// others.
pub(crate) fn login_labels(
    state: &AppState,
    project: &str,
    own: Option<&str>,
    others: &[(String, Credentials)],
) -> Vec<Option<String>> {
    let Ok(conn) = state.db.lock() else {
        return Vec::new();
    };
    let label = |id: &str| {
        db::credential(&conn, project, id)
            .ok()
            .flatten()
            .map(|c| c.label)
    };
    std::iter::once(own.and_then(label))
        .chain(others.iter().map(|(id, _)| label(id)))
        .collect()
}

/// A backup's first ledger record, written before any device is dialled:
/// the devices, the login and what is to be read. An error means it must
/// not start.
fn backup_started(
    state: &AppState,
    project: &str,
    targets: &[BackupTarget],
    credential_id: Option<&str>,
    options: &BackupOptions,
    show_commands: usize,
    typed: &[String],
) -> CmdResult<()> {
    let body = serde_json::json!({
        "targets": targets.iter().map(|t| format!("{} ({})", t.name, t.address)).collect::<Vec<_>>(),
        "login": crate::device_ledger::login(state, Some(project), credential_id),
        "otherLogins": options.fallback_credentials.len(),
        "configurations": options.kinds.iter().map(|k| k.slug()).collect::<Vec<_>>(),
        "showCommands": show_commands,
        "tables": options.tables,
        "overSnmp": options.snmp_copy.is_some(),
        "transport": format!("{:?}", options.transport).to_lowercase(),
    });
    crate::device_ledger::started(
        state,
        Some(project),
        crate::device_ledger::BACKUP_STARTED,
        body,
        typed,
    )
    .map(|_| ())
}

/// A backup's last ledger record: how it ended and how many captures it
/// filed and devices it could not.
fn backup_ended(
    state: &AppState,
    project: &str,
    run: &corelens_discover::capture::BackupRun,
    typed: &[String],
) {
    let status = if run.cancelled {
        "cancelled"
    } else {
        "finished"
    };
    let body = serde_json::json!({ "status": status, "saved": run.saved.len(), "failed": run.failed.len() });
    crate::device_ledger::ended(
        state,
        Some(project),
        crate::device_ledger::BACKUP_ENDED,
        body,
        typed,
    );
}

/// Backs up the given devices into the chosen backup folder.
#[tauri::command]
pub async fn start_backup(
    app: AppHandle,
    state: State<'_, AppState>,
    input: BackupInput,
    credentials: CredentialInput,
    stamp: String,
    project_id: String,
) -> CmdResult<()> {
    crate::licence::permit(&state, crate::licence::Action::Backup)?;
    crate::policy::permit_transport(input.transport.as_deref())?;
    let epoch = crate::commands::project_epoch();
    state.limiter.allow(crate::ratelimit::Job::Backup)?;
    // This project's folder, so one customer's captures do not land in
    // another's pile.
    let root = backup_root(&state, &project_id)?;

    let kinds: Vec<BackupKind> = input
        .kinds
        .iter()
        .filter_map(|k| match k.as_str() {
            "startup" => Some(BackupKind::Startup),
            "running" => Some(BackupKind::Running),
            _ => None,
        })
        .collect();
    if input.targets.is_empty() {
        return Err("Choose at least one device to back up.".into());
    }

    // Checked here, before a single connection is opened, so a list
    // with a `reload` in it is refused as a whole rather than half-run. The
    // capture loop checks again, because it is a public function too.
    let every_command: Vec<String> = input
        .show_commands
        .iter()
        .cloned()
        .chain(
            input
                .targets
                .iter()
                .flat_map(|t| t.commands.iter().cloned()),
        )
        .collect();
    let refused = corelens_discover::showcmd::refused(&every_command);
    if !refused.is_empty() {
        let list = refused
            .iter()
            .map(|(c, why)| format!("`{c}` — {why}"))
            .collect::<Vec<_>>()
            .join("; ");
        return Err(format!(
            "Nothing was run. Only commands that read are allowed: {list}"
        ));
    }
    let wants_show = every_command.iter().any(|c| !c.trim().is_empty());
    if kinds.is_empty() && !wants_show && !input.tables {
        return Err("Choose a configuration to capture, or give at least one show command.".into());
    }
    let paging = match input.paging.as_deref() {
        None => corelens_discover::showcmd::Paging::Auto,
        Some(word) => corelens_discover::showcmd::Paging::parse(word)
            .ok_or_else(|| format!("Unknown paging choice: {word}"))?,
    };

    // A pattern that would overwrite captures, or has a typo in a
    // token, refuses the run before anything connects.
    let file_pattern = input
        .file_pattern
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string);
    if let Some(p) = &file_pattern {
        corelens_discover::backup::check_pattern(p)
            .map_err(|why| format!("Nothing was run: {why}."))?;
    }

    let snmp_copy = match &input.snmp_copy {
        None => None,
        Some(ask) => Some(snmp_backup_for(
            &app,
            &state,
            &project_id,
            ask,
            input.targets.len(),
        )?),
    };

    let transport = backup_transport(input.transport.as_deref());
    let telnet_port = backup_telnet_port(transport, input.port);
    // Every other SSH login the project keeps, for a device that refuses
    // the run's own, each with its id. One that has gone is one fewer to try.
    let mut saved_logins: Vec<(String, Credentials)> = Vec::new();
    for id in
        &crate::vault_commands::project_login_order(&state, &[], input.credential_id.as_deref())
    {
        if !crate::vault_commands::credential_exists(&state, id) {
            continue;
        }
        if let Ok(c) = crate::vault_commands::ssh_credentials(&state, id) {
            crate::vault_commands::note_use(
                &state,
                Some(project_id.as_str()),
                id,
                "Configuration backup (fallback login)",
                &crate::device_port::dialled_on(
                    &counted(input.targets.len(), "device", "devices"),
                    input
                        .targets
                        .iter()
                        .map(|t| t.login_port(transport, input.port, telnet_port)),
                ),
            );
            saved_logins.push((id.clone(), c));
        }
    }

    let mut options = BackupOptions {
        filed_port: None,
        root,
        kinds,
        snmp_copy,
        ssh: SshOptions {
            port: input.port,
            // A FortiGate 60F's `show` took 34 s in the lab; a larger
            // configuration would pass the default 60.
            command_timeout: std::time::Duration::from_secs(300),
            ..SshOptions::default()
        },
        second_factor: input.second_factor,
        show: (wants_show || input.tables).then(|| corelens_discover::capture::ShowPlan {
            commands: input.show_commands.clone(),
            paging,
        }),
        tables: input.tables,
        transport,
        telnet_port,
        file_pattern,
        fallback_credentials: saved_logins.iter().map(|(_, c)| c.clone()).collect(),
        login_labels: login_labels(
            &state,
            &project_id,
            input.credential_id.as_deref(),
            &saved_logins,
        ),
        words: crate::terminal::BACKUP_WORDS,
        // Filled below, once the run's own login is opened.
        remembered_logins: Default::default(),
    };

    let store = load_host_keys(&state)?;
    // One backup at a time; see `jobs.rs`.
    let ticket = state.jobs.start(crate::jobs::Kind::Backup)?;
    let token = ticket.token();
    let progress = ticket.progress();

    let (tx, mut rx) = tokio::sync::mpsc::channel(1024);
    let emitter = app.clone();
    tauri::async_runtime::spawn(async move {
        use corelens_discover::capture::BackupEvent;
        // The registry hears how many devices are done of how many.
        let mut done: u64 = 0;
        while let Some(event) = rx.recv().await {
            match &event {
                BackupEvent::Started { devices } => {
                    progress.set("Backing up", 0, Some(*devices as u64))
                }
                BackupEvent::Saved(_) | BackupEvent::Failed(_) => {
                    done += 1;
                    progress.set("Backing up", done, None);
                }
                _ => {}
            }
            crate::commands::emit_in(&emitter, epoch, "corelens://backup", &event);
        }
    });

    let credentials = resolve_ssh(&state, input.credential_id.as_deref(), credentials)?;
    corelens_discover::ssh::say_login_kind(
        "backup",
        input.credential_id.is_some(),
        saved_logins.len(),
    );
    // Which saved login each device accepted last time, whichever job
    // found it: each is offered its own ahead of the run's other logins,
    // and what each accepts now is noted when the run ends.
    if let Some(id) = input.credential_id.as_deref() {
        saved_logins.insert(0, (id.to_string(), credentials.clone()));
    }
    let login_memory = crate::vault_commands::AcceptedLogins::load(&state, &project_id);
    let (remembered, mut heard) = remembered_for_crawl(&login_memory, &saved_logins);
    options.remembered_logins = remembered;
    let targets = input.targets;
    // In the ledger before the first device is dialled; a backup that
    // cannot be recorded does not start.
    let typed: Vec<String> = credentials.secrets();
    backup_started(
        &state,
        &project_id,
        &targets,
        input.credential_id.as_deref(),
        &options,
        every_command
            .iter()
            .filter(|c| !c.trim().is_empty())
            .count(),
        &typed,
    )?;
    if let Some(id) = input.credential_id.as_deref() {
        for t in &targets {
            crate::vault_commands::note_use(
                &state,
                Some(project_id.as_str()),
                id,
                "Configuration backup",
                &crate::device_port::called_at(
                    &t.name,
                    &t.address,
                    t.login_port(transport, options.ssh.port, telnet_port),
                ),
            );
        }
    }
    let persist_store = Arc::clone(&store);
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let run = run_backups(targets, credentials, options, store, stamp, tx, token).await;
        persist_host_keys(&handle, &persist_store);
        {
            use tauri::Manager;
            let state = handle.state::<AppState>();
            while let Ok(outcome) = heard.try_recv() {
                keep_login_outcome(&state, &login_memory, &saved_logins, &outcome);
            }
            backup_ended(&state, &project_id, &run, &typed);
        }
        drop(ticket);
    });

    Ok(())
}

#[tauri::command]
pub fn cancel_backup(state: State<'_, AppState>) -> CmdResult<()> {
    state.jobs.cancel(crate::jobs::Kind::Backup);
    Ok(())
}

// ------------------------------------------------------------ backup browsing

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupDevice {
    pub name: String,
    pub captures: usize,
    /// Newest capture, as its filename. Sortable, because the names begin with
    /// a timestamp.
    pub latest: Option<String>,
    /// Whether the newest capture differs from the one before it of
    /// the same kind. `None` with nothing to compare against.
    pub changed_at_latest: Option<bool>,
}

/// Where this **project's** backups live.
///
/// It used to be one folder for the machine, and every listing walked it — so
/// a new project opened showing the previous customer's device names and
/// offered their runs for comparison. The folder is a property of the work,
/// and the work is the project.
pub(crate) fn backup_root(state: &AppState, project_id: &str) -> CmdResult<std::path::PathBuf> {
    // Every backup command comes through here, so this is where another
    // project's captures are refused.
    crate::commands::not_another_project(state, project_id)?;
    if project_id.is_empty() {
        return Err("No project is open, so there is no backup folder to read.".into());
    }
    let conn = state.db.lock().map_err(db_err)?;
    let root = db::project_settings(&conn, project_id)
        .map_err(db_err)?
        .get("backupFolder")
        .cloned()
        .ok_or("No backup folder has been chosen for this project yet.")?;
    Ok(root.into())
}

/// Every device with backups, for the browser.
#[tauri::command(async)]
pub fn list_backup_devices(
    state: State<'_, AppState>,
    project_id: String,
) -> CmdResult<Vec<BackupDevice>> {
    let root = backup_root(&state, &project_id)?;
    let Ok(entries) = std::fs::read_dir(&root) else {
        return Ok(Vec::new());
    };

    let mut devices: Vec<BackupDevice> = entries
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let captures = corelens_discover::capture::list_captures(&root, &name, "");
            BackupDevice {
                latest: captures
                    .first()
                    .and_then(|p| p.file_name())
                    .map(|f| f.to_string_lossy().to_string()),
                captures: captures.len(),
                changed_at_latest: corelens_discover::capture::changed_at_latest(&root, &name),
                name,
            }
        })
        .filter(|d| d.captures > 0)
        .collect();
    devices.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(devices)
}

/// Every capture of one device, newest first, each flagged against
/// the previous of its kind.
#[tauri::command(async)]
pub fn device_capture_history(
    state: State<'_, AppState>,
    device: String,
    project_id: String,
) -> CmdResult<Vec<corelens_discover::capture::CaptureHistory>> {
    let root = backup_root(&state, &project_id)?;
    Ok(corelens_discover::capture::history(&root, &device))
}

/// Reads one capture.
///
/// Takes a device and a filename rather than a path, so the interface cannot
/// name a file outside the backup folder — the same reason the writer builds
/// its own paths instead of accepting them.
#[tauri::command(async)]
pub fn read_capture(
    state: State<'_, AppState>,
    device: String,
    filename: String,
    project_id: String,
) -> CmdResult<String> {
    let root = backup_root(&state, &project_id)?;
    let path = capture_path(&root, &device, &filename)?;
    std::fs::read_to_string(&path).map_err(|e| format!("Could not read {}: {e}", path.display()))
}

/// Searches every device's newest running or startup configuration for
/// a line. Reads the backup folder only; the matches, each with its stanza,
/// and every device searched with its count, so "which devices lack it" is
/// the ones counted zero.
#[tauri::command(async)]
pub fn search_backups(
    state: State<'_, AppState>,
    pattern: String,
    regex: bool,
    ignore_case: bool,
    kind: String,
    project_id: String,
) -> CmdResult<corelens_discover::configsearch::SearchResult> {
    let root = backup_root(&state, &project_id)?;
    let kind = match kind.as_str() {
        "running" => corelens_discover::backup::BackupKind::Running,
        "startup" => corelens_discover::backup::BackupKind::Startup,
        other => return Err(format!("`{other}` is not a configuration to search")),
    };
    corelens_discover::configsearch::search(
        &root,
        &corelens_discover::configsearch::Query {
            pattern,
            regex,
            ignore_case,
            kind,
        },
    )
}

/// Compares two captures of one device.
#[tauri::command(async)]
pub fn diff_captures(
    state: State<'_, AppState>,
    device: String,
    before: String,
    after: String,
    project_id: String,
) -> CmdResult<corelens_discover::confdiff::ConfigDiff> {
    let root = backup_root(&state, &project_id)?;
    let a = std::fs::read_to_string(capture_path(&root, &device, &before)?)
        .map_err(|e| e.to_string())?;
    let b = std::fs::read_to_string(capture_path(&root, &device, &after)?)
        .map_err(|e| e.to_string())?;
    // Without the lines a device writes anew at every read, as the badge
    // beside each capture is judged: two captures called unchanged are not
    // then shown to differ by the time each was read. In hunks under the
    // sections they change, numbered as the files are.
    use corelens_discover::confdiff::{config_diff, CONTEXT};
    Ok(config_diff(&a, &b, CONTEXT))
}

/// Every backup run, newest first, for the before-and-after picker.
#[tauri::command]
pub fn list_backup_runs(
    state: State<'_, AppState>,
    project_id: String,
) -> CmdResult<Vec<corelens_discover::compare::RunSummary>> {
    let root = backup_root(&state, &project_id)?;
    Ok(corelens_discover::compare::list_runs(&root))
}

/// Two runs compared device by device, and command by command for show
/// commands. Takes stamps, never paths; a stamp that is not the
/// shape of one is refused before anything is read.
#[tauri::command]
pub fn compare_backup_runs(
    state: State<'_, AppState>,
    before: String,
    after: String,
    project_id: String,
    masked: Option<bool>,
) -> CmdResult<Vec<corelens_discover::compare::DeviceComparison>> {
    let root = backup_root(&state, &project_id)?;
    compared_runs(&root, &before, &after, masked.unwrap_or(false))
}

/// The comparison, and with `masked` every line of it through the scrub
/// every export goes through: a backup is filed as the device gave it,
/// secrets and all, and a document of a comparison is made to be passed on.
pub(crate) fn compared_runs(
    root: &std::path::Path,
    before: &str,
    after: &str,
    masked: bool,
) -> CmdResult<Vec<corelens_discover::compare::DeviceComparison>> {
    let scrub = |text: &str| crate::applog::scrub(text);
    corelens_discover::compare::compare_runs_masked(
        root,
        before,
        after,
        masked.then_some(&scrub as corelens_discover::compare::Mask<'_>),
    )
}

/// Runs checks against one run's show-command captures. Reads files
/// only; the checks are the operator's own, sent from the Backups tab.
///
/// `roles` names each device's role as the diagram has it, so a
/// check written for one role is *not applicable* elsewhere rather than
/// failed. Absent means no device has a role.
#[tauri::command]
pub fn run_backup_checks(
    state: State<'_, AppState>,
    stamp: String,
    checks: Vec<corelens_discover::checks::Check>,
    project_id: String,
    roles: Option<std::collections::HashMap<String, String>>,
    masked: Option<bool>,
) -> CmdResult<Vec<corelens_discover::checks::CheckResult>> {
    let root = backup_root(&state, &project_id)?;
    let results =
        corelens_discover::checks::run_checks(&root, &stamp, &checks, &roles.unwrap_or_default())?;
    Ok(if masked.unwrap_or(false) {
        results.into_iter().map(masked_result).collect()
    } else {
        results
    })
}

/// A check's result with the text it quotes from a capture through the
/// scrub every export goes through, for a report made to be passed on.
pub(crate) fn masked_result(
    r: corelens_discover::checks::CheckResult,
) -> corelens_discover::checks::CheckResult {
    let scrub = |s: String| crate::applog::scrub(&s);
    corelens_discover::checks::CheckResult {
        evidence: r.evidence.map(scrub),
        block: r.block.map(scrub),
        why: scrub(r.why),
        ..r
    }
}

/// One entry of a gateway's ARP table, with the manufacturer behind its MAC.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewayArpEntry {
    pub ip: String,
    pub mac: String,
    pub vendor: Option<String>,
}

/// Reads a gateway's ARP table over SNMP with a saved credential.
///
/// The optional step after a ping sweep: a sweep reads MAC addresses only from
/// this machine's own ARP table, which never holds a host behind a router. The
/// gateway's does. Run only when the operator picks a saved SNMP credential
/// and asks — the sweep itself stays credential-free.
#[tauri::command]
pub async fn read_gateway_arp(
    state: State<'_, AppState>,
    gateway: String,
    credential_id: String,
) -> CmdResult<Vec<GatewayArpEntry>> {
    crate::licence::permit(&state, crate::licence::Action::Connect)?;
    // It walks a device's table with a saved community: counted like every
    // other command that takes a saved login to a device.
    state.limiter.allow(crate::ratelimit::Job::GatewayArp)?;
    let address: std::net::Ipv4Addr = gateway
        .trim()
        .parse()
        .map_err(|_| format!("`{}` is not an IPv4 address.", gateway.trim()))?;
    let auth = crate::vault_commands::snmp_credentials(&state, &credential_id)?;
    crate::device_ledger::device_action(
        &state,
        "Gateway ARP table",
        &address.to_string(),
        Some(&credential_id),
    )?;
    crate::vault_commands::note_use(
        &state,
        None,
        &credential_id,
        "Gateway ARP table",
        &address.to_string(),
    );
    let entries = corelens_discover::snmp::arp_table(
        &address.to_string(),
        161,
        &auth,
        std::time::Duration::from_secs(4),
    )
    .await
    .map_err(|e| e.to_string())?;
    Ok(entries
        .into_iter()
        .map(|e| {
            let vendor = if corelens_probe::neighbour::is_locally_administered(&e.mac) {
                None
            } else {
                corelens_probe::oui::vendor(&e.mac).map(str::to_string)
            };
            GatewayArpEntry {
                ip: e.ip.to_string(),
                mac: e.mac,
                vendor,
            }
        })
        .collect())
}

/// The most hosts one SNMP identification after a sweep asks: as many as
/// one sweep takes.
const MAX_SWEEP_IDENTIFY: usize = corelens_probe::sweep::MAX_SWEEP_HOSTS as usize;

/// Asks a sweep's hosts what they are over SNMP, with a saved credential.
///
/// The optional step after a ping sweep, the way the gateway's ARP table
/// is: off until a saved SNMP credential is picked and the button pressed,
/// and only to the hosts the page names. The sweep itself stays
/// credential-free. Every host is written to the ledger and to the
/// credential's use log before it is asked; they are asked a few at a time,
/// paced, each with a short timeout.
///
/// A job of its own: one at a time, listed with the others, stopped by the
/// jobs' Stop or by opening another project, and its count of hosts done
/// reported as it goes. A stopped one returns what it had learned.
#[tauri::command]
pub async fn identify_sweep_hosts(
    state: State<'_, AppState>,
    hosts: Vec<String>,
    credential_id: String,
) -> CmdResult<corelens_discover::snmp::SweepIdentification> {
    crate::licence::permit(&state, crate::licence::Action::Sweep)?;
    // Every host is sent a saved community or v3 user: counted like every
    // other command that takes a saved login to a device.
    state.limiter.allow(crate::ratelimit::Job::SweepSnmp)?;
    let mut addresses: Vec<std::net::Ipv4Addr> = Vec::with_capacity(hosts.len());
    let mut seen = std::collections::HashSet::new();
    for host in &hosts {
        let address: std::net::Ipv4Addr = host
            .trim()
            .parse()
            .map_err(|_| format!("`{}` is not an IPv4 address.", host.trim()))?;
        if seen.insert(address) {
            addresses.push(address);
        }
    }
    if addresses.len() > MAX_SWEEP_IDENTIFY {
        return Err(format!(
            "{} hosts is more than one identification asks ({MAX_SWEEP_IDENTIFY}). Tick fewer.",
            addresses.len()
        ));
    }
    let auth = crate::vault_commands::snmp_credentials(&state, &credential_id)?;
    // Claimed before anything is written or sent, so a second press while
    // one runs is refused rather than asking every host twice.
    let ticket = state.jobs.start(crate::jobs::Kind::SweepIdentify)?;
    let token = ticket.token();
    let progress = ticket.progress();
    let total = addresses.len() as u64;
    progress.set("Recording the hosts to ask", 0, Some(total));
    for address in &addresses {
        if token.is_cancelled() {
            break;
        }
        crate::device_ledger::device_action(
            &state,
            "SNMP identification after a sweep",
            &address.to_string(),
            Some(&credential_id),
        )?;
        crate::vault_commands::note_use(
            &state,
            None,
            &credential_id,
            "SNMP identification after a sweep",
            &address.to_string(),
        );
    }
    progress.set("Asking over SNMP", 0, Some(total));
    let found = corelens_discover::snmp::identify_hosts(
        &addresses,
        161,
        &auth,
        corelens_discover::snmp::SweepAsking::STANDARD,
        &token,
        |done| progress.set("Asking over SNMP", done as u64, Some(total)),
    )
    .await;
    // The slot empties here, however the run ended.
    drop(ticket);
    Ok(found)
}

/// Builds a path inside the backup folder from a device and a filename, and
/// refuses anything that would land outside it.
///
/// Both components are sanitised rather than trusted. They reach here from the
/// interface, which got them from a listing — but a listing is not a
/// guarantee, and this is the only place a caller-supplied name becomes a path.
pub(crate) fn capture_path(
    root: &std::path::Path,
    device: &str,
    filename: &str,
) -> CmdResult<std::path::PathBuf> {
    let device = corelens_discover::backup::safe_component(device)
        .ok_or("That is not a device name Corelens would have filed a backup under.")?;
    let filename = corelens_discover::backup::safe_component(filename)
        .ok_or("That is not a capture filename.")?;
    let path = root.join(device).join(filename);
    if !corelens_discover::backup::is_inside(root, &path) {
        return Err("That path is outside the backup folder.".into());
    }
    Ok(path)
}

// --------------------------------------------------------------- host keys

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostKeyRow {
    pub host: String,
    pub fingerprint: String,
}

/// The open project's remembered host keys, for its settings. With no
/// project open there are none to show.
#[tauri::command(async)]
pub fn list_host_keys(state: State<'_, AppState>) -> CmdResult<Vec<HostKeyRow>> {
    let Some(project) = crate::commands::open_project(&state) else {
        return Ok(Vec::new());
    };
    let conn = state.db.lock().map_err(db_err)?;
    let mut rows: Vec<HostKeyRow> = db::all_host_keys(&conn, &project)
        .map_err(db_err)?
        .into_iter()
        .map(|(host, fingerprint)| HostKeyRow { host, fingerprint })
        .collect();
    rows.sort_by(|a, b| a.host.cmp(&b.host));
    Ok(rows)
}

/// Forgets every host key the open project remembers. Returns how many
/// went, for the confirmation message.
#[tauri::command(async)]
pub fn clear_host_keys(state: State<'_, AppState>) -> CmdResult<usize> {
    let project = crate::commands::open_project(&state).ok_or(NO_PROJECT_OPEN)?;
    let conn = state.db.lock().map_err(db_err)?;
    db::clear_host_keys(&conn, &project).map_err(db_err)
}

/// Forgets one device's key in the open project, so the next connection is
/// treated as first contact. The narrower answer when a single switch was
/// replaced.
#[tauri::command(async)]
pub fn forget_host_key(state: State<'_, AppState>, host: String, port: u16) -> CmdResult<bool> {
    let project = crate::commands::open_project(&state).ok_or(NO_PROJECT_OPEN)?;
    let conn = state.db.lock().map_err(db_err)?;
    let id = host_id(&host, port);
    // The list shows the stored id directly, so accept either form.
    let removed = db::forget_host_key(&conn, &project, &host).map_err(db_err)?
        + db::forget_host_key(&conn, &project, &id).map_err(db_err)?;
    Ok(removed > 0)
}

/// Two saved logins a fake device refuses, `cred-a` and `cred-b`, kept for
/// project `p1` beside the `cred-1` it accepts.
#[cfg(test)]
pub(crate) fn save_two_refused_logins(state: &AppState) {
    for (id, login) in two_refused_logins() {
        crate::vault_commands::save_login_for_tests(
            state,
            "p1",
            &id,
            &login.username,
            &login.secrets()[0],
        );
    }
}

#[cfg(test)]
fn two_refused_logins() -> Vec<(String, Credentials)> {
    [
        ("cred-a", "alpha", "not-a-real-password-a"),
        ("cred-b", "beta", "not-a-real-password-b"),
    ]
    .into_iter()
    .map(|(id, user, password)| {
        (
            id.to_string(),
            Credentials {
                username: user.into(),
                password: corelens_discover::ssh::Secret::new(password),
                enable_password: None,
            },
        )
    })
    .collect()
}

/// One crawl of the fake device at `127.0.0.1:port` with the project's
/// three saved logins in their usual order, two it refuses and then the
/// one it accepts, the memory of accepted logins read and kept as
/// `start_crawl` reads and keeps it.
#[cfg(test)]
pub(crate) async fn crawl_with_three_logins(
    state: &AppState,
    port: u16,
) -> corelens_discover::CrawlResult {
    let mut saved = two_refused_logins();
    saved.push((
        "cred-1".to_string(),
        Credentials {
            username: "reader".into(),
            password: corelens_discover::ssh::Secret::new(crate::mcp::fake_device::PASSWORD),
            enable_password: None,
        },
    ));
    let memory = crate::vault_commands::AcceptedLogins::load(state, "p1");
    let (remembered, mut heard) = remembered_for_crawl(&memory, &saved);
    let options = CrawlOptions {
        max_hops: 0,
        ssh: SshOptions {
            port,
            ..SshOptions::default()
        },
        fallback_credentials: saved[1..].iter().map(|(_, c)| c.clone()).collect(),
        remembered_logins: remembered,
        ..CrawlOptions::default()
    };
    let (tx, mut rx) = tokio::sync::mpsc::channel(1024);
    let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
    let result = crawl_from(
        &["127.0.0.1".to_string()],
        saved[0].1.clone(),
        options,
        Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
        tx,
        tokio_util::sync::CancellationToken::new(),
    )
    .await;
    drain.await.unwrap();
    while let Ok(outcome) = heard.try_recv() {
        keep_login_outcome(state, &memory, &saved, &outcome);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A crawl's line in the log of logins has the port the device was
    /// logged in to on, where that is not 22, and none where another device
    /// or an SNMP login was the way in.
    #[test]
    fn a_crawled_device_is_logged_with_the_port_it_was_logged_in_to_on() {
        let at = |ssh: Option<u16>, telnet: Option<u16>| {
            crawled_at(
                "SW1",
                "192.0.2.1",
                &corelens_discover::crawl::DeviceDetails {
                    ssh_port: ssh,
                    telnet_port: telnet,
                    ..Default::default()
                },
            )
        };
        assert_eq!(at(Some(2222), None), "SW1 (192.0.2.1:2222)");
        assert_eq!(at(Some(22), None), "SW1 (192.0.2.1)");
        assert_eq!(at(None, Some(23)), "SW1 (192.0.2.1:23)");
        assert_eq!(at(None, None), "SW1 (192.0.2.1)");
        assert_eq!(crawl_port(None, 2222), 2222);
        assert_eq!(crawl_port(Some("sshThenTelnet"), 2222), 2222);
        assert_eq!(crawl_port(Some("telnet"), 2222), 23);
    }

    /// A backup's line has the port the backup dials: the device's own,
    /// else the run's, telnet's in a run over telnet alone.
    #[test]
    fn a_backed_up_device_is_logged_with_the_port_the_backup_dials() {
        use corelens_discover::crawl::Transport;
        let target = |ssh_port, telnet_port| BackupTarget {
            ssh_port,
            telnet_port,
            address: "192.0.2.1".into(),
            name: "SW1".into(),
            commands: Vec::new(),
            site: String::new(),
        };
        let port = |t: &BackupTarget, over: Transport, run: u16| {
            t.login_port(over, run, backup_telnet_port(over, run))
        };
        let (plain, own) = (target(None, None), target(Some(2202), Some(2303)));
        assert_eq!(port(&plain, Transport::Ssh, 22), 22);
        assert_eq!(port(&plain, Transport::SshThenTelnet, 2222), 2222);
        assert_eq!(port(&plain, Transport::Telnet, 22), 23);
        assert_eq!(port(&plain, Transport::Telnet, 2300), 2300);
        assert_eq!(port(&own, Transport::Ssh, 2222), 2202);
        assert_eq!(port(&own, Transport::Telnet, 22), 2303);
    }

    /// A crawl that fails to start after its run was written down (its
    /// support capture or its debug log cannot be opened, say) does not
    /// leave that run marked running: it is closed as failed. A crawl that
    /// starts keeps its run running, and one that ended is left as it ended.
    #[test]
    fn a_crawl_that_does_not_start_leaves_no_run_marked_running() {
        let kept = tempfile::tempdir().unwrap();
        let conn = crate::db::open(&kept.path().join("crawl-runs.db")).unwrap();
        conn.execute(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1','P',0,0)",
            [],
        )
        .unwrap();
        for (n, id) in ["crawl-refused", "crawl-started", "crawl-ended"]
            .iter()
            .enumerate()
        {
            crate::db::open_crawl_run(&conn, id, "p1", 1000 + n as i64, "192.0.2.1").unwrap();
        }
        let db = std::sync::Mutex::new(conn);
        let status = |id: &str| {
            crate::db::list_crawl_runs(&db.lock().unwrap(), "p1")
                .unwrap()
                .into_iter()
                .find(|r| r.id == id)
                .unwrap()
                .status
        };

        fn refused(db: &std::sync::Mutex<rusqlite::Connection>) -> Result<(), String> {
            let _opened = OpenedCrawlRun::new(db, Some("crawl-refused"));
            std::fs::File::open("/nonexistent-folder/debug.log")
                .map_err(|e| format!("could not open the debug log: {e}"))?;
            Ok(())
        }
        assert!(refused(&db).is_err());
        assert_eq!(status("crawl-refused"), "failed");

        OpenedCrawlRun::new(&db, Some("crawl-started")).started();
        assert_eq!(status("crawl-started"), "running");

        {
            let _opened = OpenedCrawlRun::new(&db, Some("crawl-ended"));
            crate::db::close_crawl_run(&db.lock().unwrap(), "crawl-ended", "cancelled", "{}")
                .unwrap();
        }
        assert_eq!(status("crawl-ended"), "cancelled");

        // A crawl with no project keeps no run, and there is nothing to close.
        drop(OpenedCrawlRun::new(&db, None));
    }

    /// A root shell that refuses `show version` is asked only the version
    /// spellings a shell runs, and what it said in refusing is not kept as
    /// its version.
    #[tokio::test]
    async fn a_shell_is_identified_without_a_network_os_s_other_spellings() {
        use crate::mcp::fake_device::{FakeDevice, FakeKind, PASSWORD};
        let dev = FakeDevice::start_as(FakeKind::OpenWrt).await;
        let login = Credentials {
            username: "reader".into(),
            password: corelens_discover::ssh::Secret::new(PASSWORD),
            enable_password: None,
        };
        let mut session = corelens_discover::ssh::Device::connect(
            "127.0.0.1",
            &login,
            SshOptions {
                port: dev.port,
                ..SshOptions::default()
            },
            Arc::new(std::sync::Mutex::new(HostKeyStore::default())),
            None,
        )
        .await
        .expect("a session to the fake");
        let (version, dialect) = identify(&mut session).await;
        session.close().await;
        assert_eq!(version, "", "a refusal is not a version");
        assert_eq!(
            dialect.family(),
            corelens_discover::dialect::Family::Generic
        );
        let asked = dev.asked();
        assert_eq!(asked.first().map(String::as_str), Some("show version"));
        for spelling in [
            "display version",
            "show system info",
            "show sysinfo",
            "/system resource print",
        ] {
            assert!(
                !asked.iter().any(|a| a == spelling),
                "`{spelling}` was typed into a shell: {asked:?}"
            );
        }
    }

    /// A backup goes over telnet only where the word for it was sent.
    #[test]
    fn a_backup_reaches_a_device_over_telnet_only_when_asked_by_name() {
        use corelens_discover::crawl::Transport;
        assert_eq!(backup_transport(None), Transport::Ssh);
        assert_eq!(backup_transport(Some("ssh")), Transport::Ssh);
        assert_eq!(backup_transport(Some("telnet")), Transport::Telnet);
        assert_eq!(
            backup_transport(Some("sshThenTelnet")),
            Transport::SshThenTelnet
        );
        for wrong in ["Telnet", "telnet ", "ssh-then-telnet", ""] {
            assert_eq!(backup_transport(Some(wrong)), Transport::Ssh, "{wrong:?}");
        }
    }

    #[test]
    fn device_class_names_from_the_interface_are_understood() {
        // The interface sends the kebab-case names serde produces, and a
        // mismatch here would silently mean "no classes selected", which
        // reads as the filter being ignored.
        let parsed = parse_classes(&[
            "router".into(),
            "switch".into(),
            "wireless-controller".into(),
            "access-point".into(),
        ]);
        assert_eq!(
            parsed,
            vec![
                DeviceClass::Router,
                DeviceClass::Switch,
                DeviceClass::WirelessController,
                DeviceClass::AccessPoint
            ]
        );
    }

    #[test]
    fn an_unknown_class_name_is_dropped_rather_than_guessed() {
        assert!(parse_classes(&["not-a-class".into()]).is_empty());
    }

    #[test]
    fn every_class_survives_a_round_trip_through_its_name() {
        // Guards against a class being added to the enum and quietly failing
        // to appear in the filter.
        for class in DeviceClass::ALL {
            let name = serde_json::to_string(&class).unwrap();
            let name = name.trim_matches('"').to_string();
            assert_eq!(
                parse_classes(std::slice::from_ref(&name)),
                vec![class],
                "{class:?} did not survive as {name:?}"
            );
        }
    }

    #[test]
    fn a_capture_path_cannot_escape_the_backup_folder() {
        // Both components arrive from the interface. It got them from a
        // listing, but a listing is not a guarantee, and this is the only
        // place a caller-supplied name becomes a path.
        let root = std::path::Path::new("/home/me/backups");
        for (device, file) in [
            ("../../../etc", "passwd"),
            ("SW1", "../../../etc/passwd"),
            ("..", ".."),
            ("SW1", "../../secrets.txt"),
        ] {
            match capture_path(root, device, file) {
                Err(_) => {}
                Ok(p) => assert!(
                    corelens_discover::backup::is_inside(root, &p),
                    "{device:?}/{file:?} produced {p:?}"
                ),
            }
        }
    }

    /// A comparison asked for masked, to be saved or printed, carries no
    /// secret of either capture, and still shows that the line changed.
    #[test]
    fn a_comparison_asked_for_masked_carries_no_secret() {
        use corelens_discover::capture::write_capture;
        let root = std::env::temp_dir().join(format!(
            "cv-masked-compare-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let config = |community: &str| {
            format!("version 15.2\n!\nhostname SW1\n!\nsnmp-server community {community} RO\n!\ninterface Gi0/1\n!\nend\n")
        };
        let (b, a) = ("20260828-090000", "20260828-110000");
        write_capture(
            &root,
            "SW1",
            "",
            b,
            BackupKind::Running,
            &config("fixture-ro-0001"),
        )
        .unwrap();
        write_capture(
            &root,
            "SW1",
            "",
            a,
            BackupKind::Running,
            &config("fixture-ro-0002"),
        )
        .unwrap();

        let plain = serde_json::to_string(&compared_runs(&root, b, a, false).unwrap()).unwrap();
        assert!(
            plain.contains("fixture-ro-0002"),
            "the app's own view is as filed"
        );
        let masked = compared_runs(&root, b, a, true).unwrap();
        let text = serde_json::to_string(&masked).unwrap();
        assert!(!text.contains("fixture-ro-000"), "{text}");
        let part = &masked[0].parts[0];
        assert_eq!((part.added, part.removed), (1, 1));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A check's result in a report quotes no secret from the capture.
    #[test]
    fn a_check_result_asked_for_masked_quotes_no_secret() {
        let r = corelens_discover::checks::CheckResult {
            device: "SW1".into(),
            check_id: "c1".into(),
            verdict: corelens_discover::checks::Verdict::Pass,
            severity: corelens_discover::checks::Severity::Warning,
            block: Some("snmp-server community fixture-ro-0003 RO".into()),
            line: Some(4),
            evidence: Some("snmp-server community fixture-ro-0003 RO".into()),
            why: "found".into(),
        };
        let m = masked_result(r);
        assert!(!m.evidence.unwrap().contains("fixture-ro-0003"));
        assert!(!m.block.unwrap().contains("fixture-ro-0003"));
        assert_eq!(m.line, Some(4));
    }

    #[test]
    fn an_ordinary_capture_path_is_built_as_expected() {
        let root = std::path::Path::new("/home/me/backups");
        let p = capture_path(root, "CORE-SW-01", "20260828-101530-running-config.txt").unwrap();
        assert_eq!(
            p,
            std::path::Path::new("/home/me/backups/CORE-SW-01/20260828-101530-running-config.txt")
        );
    }

    #[test]
    fn incomplete_snmp_credentials_yield_nothing_rather_than_half_a_user() {
        // A half-built v3 user fails on every device with an error that reads
        // like the devices are at fault.
        let missing_password = SnmpInput {
            version: "v3".into(),
            community: None,
            username: Some("netops".into()),
            auth_protocol: Some("sha".into()),
            auth_password: None,
            privacy: None,
            privacy_password: None,
        };
        assert!(missing_password.into_auth().is_none());

        let empty_community = SnmpInput {
            version: "v2c".into(),
            community: Some(String::new()),
            username: None,
            auth_protocol: None,
            auth_password: None,
            privacy: None,
            privacy_password: None,
        };
        assert!(empty_community.into_auth().is_none());
    }

    #[test]
    fn a_complete_v3_user_is_built_from_the_words_a_configuration_uses() {
        // These come off an `snmp-server user` line verbatim.
        let input = SnmpInput {
            version: "v3".into(),
            community: None,
            username: Some("LABUSR".into()),
            auth_protocol: Some("sha".into()),
            auth_password: Some("secret".into()),
            privacy: Some("aes 256".into()),
            privacy_password: Some("secret".into()),
        };
        match input.into_auth() {
            Some(SnmpAuth::V3 {
                username,
                auth_protocol,
                privacy,
                ..
            }) => {
                assert_eq!(username, "LABUSR");
                assert_eq!(auth_protocol, AuthKind::Sha1, "IOS 'sha' is SHA-1");
                assert_eq!(privacy, Some(PrivKind::Aes256));
            }
            other => panic!("expected a v3 user, got {other:?}"),
        }
    }

    #[test]
    fn address_preferences_map_from_their_names() {
        assert_eq!(
            parse_preference("loopback", None),
            AddressPreference::Loopback
        );
        assert_eq!(
            parse_preference("management", None),
            AddressPreference::Management
        );
        assert_eq!(parse_preference("first", None), AddressPreference::First);
        assert_eq!(
            parse_preference("interface", Some("Vlan100")),
            AddressPreference::Interface {
                name: "Vlan100".into()
            }
        );
        // Anything unrecognised falls back to the safest default rather than
        // failing a long run over a typo.
        assert_eq!(
            parse_preference("nonsense", None),
            AddressPreference::Loopback
        );
    }
}

/// A saved snmpwalk of one device, read into the record an SNMP crawl
/// builds. Pure text in, so nothing is contacted and nothing is stored.
#[tauri::command(async)]
pub fn read_snmp_walk(
    text: String,
    address: Option<String>,
) -> corelens_discover::walkfile::WalkReading {
    corelens_discover::walkfile::read_walk(&text, address.as_deref())
}

/// An Nmap XML report, read as ping-sweep rows.
#[tauri::command(async)]
pub fn read_nmap_xml(text: String) -> Result<corelens_formats::nmap_import::NmapReport, String> {
    corelens_formats::nmap_import::read_nmap_xml(&text)
}

#[cfg(test)]
mod transcript_tests {
    use corelens_discover::crawl::FailureKind;
    use corelens_discover::CrawlFailure;

    /// Diagnosis often happens on a different machine to the one
    /// running the crawl, so the file has to exist without being asked for
    /// and the path has to come back for the interface to show.
    #[test]
    fn a_failure_with_a_transcript_leaves_a_file_and_says_where() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut failure = CrawlFailure::new(
            "198.51.100.7".into(),
            "198.51.100.7 stopped responding while running `<login>`".into(),
            FailureKind::CommandTimedOut,
        );
        failure.transcript = Some(b"\x1b[2JPress any key to continue".to_vec());
        let mut failures = vec![failure];

        super::write_login_transcripts_into(dir.path(), &mut failures);

        let path = failures[0]
            .transcript_path
            .clone()
            .expect("a path came back");
        let written = std::fs::read_to_string(&path).expect("the file is there");
        assert!(
            written.contains("198.51.100.7"),
            "names the device: {written}"
        );
        assert!(
            written.contains(r"\x1b[2J"),
            "the escapes are readable: {written}"
        );
        assert!(
            !written.contains('\u{1b}'),
            "no raw escape reached the file"
        );
        // The transcript itself does not also travel to the interface.
        assert!(
            failures[0].transcript.is_none(),
            "the bytes were handed over, not copied"
        );
    }

    #[test]
    fn a_failure_with_nothing_recorded_leaves_nothing() {
        // A device that refused the connection never said anything, and an
        // empty file in a folder of transcripts is a false lead.
        let dir = tempfile::tempdir().expect("tempdir");
        let mut failures = vec![CrawlFailure::new(
            "198.51.100.8".into(),
            "nothing answered".into(),
            FailureKind::Unreachable,
        )];
        super::write_login_transcripts_into(dir.path(), &mut failures);
        assert!(failures[0].transcript_path.is_none());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn an_address_cannot_escape_the_folder_it_is_named_in() {
        // The address reaches a file name, so anything that is not plainly
        // part of an address must not survive the trip.
        let dir = tempfile::tempdir().expect("tempdir");
        let mut failure =
            CrawlFailure::new("../../etc/passwd".into(), "nope".into(), FailureKind::Other);
        failure.transcript = Some(b"x".to_vec());
        let mut failures = vec![failure];
        super::write_login_transcripts_into(dir.path(), &mut failures);
        let path = failures[0].transcript_path.clone().expect("a path");
        assert!(
            std::path::Path::new(&path).parent() == Some(dir.path()),
            "wrote outside the folder: {path}",
        );
    }
}

/// Device actions in the ledger, on the simulator and a fake device.
#[cfg(test)]
mod ledger_tests {
    use super::*;

    /// The records of p1's chain whose kind starts with one of `prefix`,
    /// in order, after the chain is checked whole.
    fn ledger_of(state: &AppState, prefix: &[&str]) -> Vec<(String, serde_json::Value)> {
        use crate::mcp::ledger;
        let conn = state.db.lock().unwrap();
        let chain = ledger::project_chain("p1");
        assert!(
            ledger::verify(&conn, &chain).unwrap().broken.is_none(),
            "the chain verifies"
        );
        ledger::records(&conn, &chain)
            .unwrap()
            .into_iter()
            .filter(|r| prefix.iter().any(|p| r.1.starts_with(p)))
            .map(|r| (r.1, r.3))
            .collect()
    }

    /// No login's secret and nothing a device answered is in a body.
    fn holds_no_canary(records: &[(String, serde_json::Value)], canaries: &[&str]) {
        let text = records
            .iter()
            .map(|r| r.1.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        for c in canaries {
            assert!(!text.contains(c), "{c} is in the ledger: {text}");
        }
    }

    /// A crawl of the simulated campus: recorded before its seed is dialled
    /// and again when it ends, with its seeds, its login, its count and
    /// nothing of what the switch said.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_crawl_on_the_simulator_is_in_the_ledger_from_start_to_end() {
        use crate::mcp::fake_device::PASSWORD;
        let net = crate::diagnose::score::network("campus");
        let sim = corelens_sim::Simulator::start(&net, None, 0).await.unwrap();
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        let options = CrawlOptions {
            filter: DiscoveryFilter {
                subnets: vec![parse_cidr("127.31.1.0/24").unwrap()],
                ..Default::default()
            },
            max_hops: 0,
            ssh: SshOptions {
                port: sim.port(),
                ..SshOptions::default()
            },
            ..CrawlOptions::default()
        };
        let typed = vec!["not-a-real-typed-enable".to_string()];
        crawl_started(
            &state,
            Some("p1"),
            Some("crawl-1"),
            "127.31.1.1",
            Some("cred-1"),
            &options,
            None,
            &typed,
            None,
        )
        .unwrap();
        assert_eq!(
            ledger_of(&state, &["crawl."]).len(),
            1,
            "recorded before anything is dialled"
        );
        let credentials = Credentials {
            username: "reader".into(),
            password: Secret::new(PASSWORD),
            enable_password: Some(Secret::new("not-a-real-typed-enable")),
        };
        let (tx, mut rx) = tokio::sync::mpsc::channel(1024);
        let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
        let result = crawl_from(
            &["127.31.1.1".to_string()],
            credentials,
            options,
            Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
            tx,
            tokio_util::sync::CancellationToken::new(),
        )
        .await;
        drain.await.unwrap();
        assert_eq!(result.devices.len(), 1, "{:?}", result.failures);
        let hostname = result.devices[0].hostname.clone();
        crawl_ended(
            &state,
            Some("p1"),
            Some("crawl-1"),
            "complete",
            &result,
            &typed,
            None,
        );
        let records = ledger_of(&state, &["crawl."]);
        let kinds: Vec<&str> = records.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(kinds, ["crawl.started", "crawl.ended"]);
        assert_eq!(records[0].1["seeds"], "127.31.1.1");
        assert_eq!(records[0].1["login"]["label"], "reader");
        assert_eq!(
            records[0].1["workspace"],
            serde_json::json!(crate::workspaces::UNASSIGNED)
        );
        assert_eq!(
            (
                records[1].1["status"].as_str(),
                records[1].1["devices"].as_u64()
            ),
            (Some("complete"), Some(1))
        );
        holds_no_canary(&records, &[PASSWORD, "not-a-real-typed-enable", &hostname]);
    }

    /// A question to one device is in the ledger before the device is
    /// dialled, and the login it used after; one that cannot be recorded
    /// is not asked.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_question_to_one_device_is_recorded_before_it_is_asked() {
        let device = crate::mcp::fake_device::FakeDevice::start().await;
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        let options = SshOptions {
            port: device.port,
            ..SshOptions::default()
        };
        let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
        let session = connect_with_project_logins(
            &state,
            "127.0.0.1",
            "cred-1",
            options.clone(),
            Arc::clone(&store),
            "Get device info",
        )
        .await
        .unwrap();
        session.close().await;
        let records = ledger_of(&state, &["device.", "credential."]);
        let kinds: Vec<&str> = records.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(kinds, ["device.action", "credential.used"]);
        assert_eq!(records[0].1["purpose"], "Get device info");
        // With its port, which is not SSH's own: another box may answer on
        // another port of the address.
        let place = format!("127.0.0.1:{}", device.port);
        assert_eq!(records[0].1["device"], place);
        assert_eq!(records[0].1["login"]["label"], "reader");
        assert_eq!(records[1].1["target"], place);
        holds_no_canary(&records, &[crate::mcp::fake_device::PASSWORD]);

        state
            .db
            .lock()
            .unwrap()
            .execute_batch("DROP TABLE ledger_body")
            .unwrap();
        let refused = connect_with_project_logins(
            &state,
            "127.0.0.1",
            "cred-1",
            options,
            store,
            "Get device info",
        )
        .await;
        let Err(e) = refused else {
            panic!("a question that cannot be recorded was asked")
        };
        assert!(e.starts_with("Nothing was started"), "{e}");
    }

    /// A configuration backup of one device: recorded before it is dialled
    /// and when it ends, with nothing of the configuration it sent.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_backup_is_in_the_ledger_from_start_to_end() {
        use crate::mcp::fake_device::PASSWORD;
        let device = crate::mcp::fake_device::FakeDevice::start().await;
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        let root = tempfile::tempdir().unwrap();
        let options = BackupOptions {
            root: root.path().to_path_buf(),
            kinds: vec![BackupKind::Running],
            ssh: SshOptions {
                port: device.port,
                ..SshOptions::default()
            },
            ..BackupOptions::default()
        };
        let targets = vec![BackupTarget {
            ssh_port: None,
            telnet_port: None,
            address: "127.0.0.1".into(),
            name: "SW1".into(),
            commands: Vec::new(),
            site: String::new(),
        }];
        backup_started(&state, "p1", &targets, Some("cred-1"), &options, 0, &[]).unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::channel(1024);
        let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
        let credentials = Credentials {
            username: "reader".into(),
            password: Secret::new(PASSWORD),
            enable_password: None,
        };
        let run = run_backups(
            targets,
            credentials,
            options,
            Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
            "20260101-000000".into(),
            tx,
            tokio_util::sync::CancellationToken::new(),
        )
        .await;
        drain.await.unwrap();
        assert_eq!(run.saved.len(), 1, "{:?}", run.failed);
        let config = std::fs::read_to_string(&run.saved[0].path).unwrap();
        backup_ended(&state, "p1", &run, &[]);
        let records = ledger_of(&state, &["backup."]);
        let kinds: Vec<&str> = records.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(kinds, ["backup.started", "backup.ended"]);
        assert_eq!(
            records[0].1["targets"],
            serde_json::json!(["SW1 (127.0.0.1)"])
        );
        assert_eq!(
            records[0].1["configurations"],
            serde_json::json!(["running-config"])
        );
        assert_eq!(
            (
                records[1].1["status"].as_str(),
                records[1].1["saved"].as_u64()
            ),
            (Some("finished"), Some(1))
        );
        let line = config
            .lines()
            .find(|l| {
                l.trim_start().starts_with("hostname") || l.trim_start().starts_with("interface")
            })
            .unwrap_or("")
            .trim();
        assert!(
            !line.is_empty(),
            "the capture has a line to look for: {config}"
        );
        holds_no_canary(&records, &[PASSWORD, line]);
    }

    /// A device told over SNMP to send its configuration is recorded first,
    /// per device and per configuration, with the server it sends to and
    /// no community or server password.
    #[test]
    fn an_snmp_backup_write_is_recorded_without_its_secrets() {
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        let typed = vec!["not-a-real-sftp-password".to_string()];
        let write = crate::device_ledger::SnmpWrite {
            project: Some("p1"),
            credential_id: "cred-1",
            address: "192.0.2.10",
            name: "SW1",
            configuration: "running-config",
            server: "192.0.2.50",
            typed: &typed,
        };
        crate::device_ledger::snmp_write(&state, &write).unwrap();
        let records = ledger_of(&state, &["snmp_backup."]);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].1["device"], "SW1");
        assert_eq!(records[0].1["configuration"], "running-config");
        assert_eq!(records[0].1["server"], "192.0.2.50");
        holds_no_canary(
            &records,
            &[
                "not-a-real-sftp-password",
                crate::mcp::fake_device::PASSWORD,
            ],
        );
    }
}

/// The login a device accepted, remembered and offered first: by a crawl
/// and by a question to one device, on a fake device that counts the
/// logins it is offered.
#[cfg(test)]
mod remembered_login_tests {
    use super::*;

    /// A crawl offers a device the login it accepted last time before any
    /// other. Every crawl used to offer the saved logins in one order, so a
    /// device that takes the third was sent the two it refuses each time.
    /// The debug log says the remembered login was offered first, and
    /// names no login; one the device refuses now falls back to the others
    /// in their usual order, and what is remembered moves to the one it
    /// takes.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_crawl_offers_a_device_the_login_it_accepted_last_time_first() {
        let device = crate::mcp::fake_device::FakeDevice::start().await;
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        save_two_refused_logins(&state);
        let remembered = || db::accepted_logins(&state.db.lock().unwrap(), "p1").unwrap();
        let offered_since = |from: usize| device.logins_offered()[from..].to_vec();

        // Nothing is remembered yet: the usual order, two refusals.
        let result = crawl_with_three_logins(&state, device.port).await;
        assert_eq!(result.devices.len(), 1, "{:?}", result.failures);
        assert_eq!(offered_since(0), ["alpha", "beta", "reader"]);
        let kept = remembered();
        assert_eq!(
            kept.get(&crate::device_port::place("127.0.0.1", device.port))
                .map(String::as_str),
            Some("cred-1")
        );
        assert_eq!(
            kept.get("sw1").map(String::as_str),
            Some("cred-1"),
            "by the name on its prompt too"
        );

        // The next crawl offers it that login and no other, and says so.
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("crawl.log");
        corelens_discover::debuglog::start(&log, "Corelens test").unwrap();
        let seen = device.logins_offered().len();
        let result = crawl_with_three_logins(&state, device.port).await;
        corelens_discover::debuglog::stop();
        assert_eq!(result.devices.len(), 1, "{:?}", result.failures);
        assert_eq!(offered_since(seen), ["reader"]);
        let said = std::fs::read_to_string(&log).unwrap();
        assert!(
            said.contains("127.0.0.1: the login it accepted last time is offered first"),
            "{said}"
        );
        for word in ["reader", crate::mcp::fake_device::PASSWORD] {
            let line = said
                .lines()
                .find(|l| l.contains("accepted last time"))
                .unwrap();
            assert!(!line.contains(word), "{line}");
        }
        // Nor does the line that says it is connecting name the login's
        // user: which login it is, by its place, and nothing of it.
        let connecting: Vec<&str> = said
            .lines()
            .filter(|l| l.contains("127.0.0.1") && l.contains("connecting"))
            .collect();
        assert!(!connecting.is_empty(), "{said}");
        for line in connecting {
            assert!(
                !line.contains("reader") && !line.contains("connecting as"),
                "{line}"
            );
        }
        assert!(
            said.contains("127.0.0.1: login 1 of 3 offered"),
            "which login it is, by its place: {said}"
        );

        // What is remembered is a login the switch refuses now: offered
        // first, then the others in their usual order, and the one it takes
        // is remembered in its place.
        for host in [&crate::device_port::place("127.0.0.1", device.port), "sw1"] {
            db::remember_accepted_login(&state.db.lock().unwrap(), "p1", host, "cred-b", 5)
                .unwrap();
        }
        let seen = device.logins_offered().len();
        let result = crawl_with_three_logins(&state, device.port).await;
        assert_eq!(result.devices.len(), 1, "{:?}", result.failures);
        assert_eq!(offered_since(seen), ["beta", "alpha", "reader"]);
        assert_eq!(
            remembered()
                .get(&crate::device_port::place("127.0.0.1", device.port))
                .map(String::as_str),
            Some("cred-1"),
            "the memory moved to the login it took"
        );

        // A login the project no longer keeps is not offered for having
        // been accepted once: the usual order.
        db::remember_accepted_login(
            &state.db.lock().unwrap(),
            "p1",
            &crate::device_port::place("127.0.0.1", device.port),
            "cred-gone",
            6,
        )
        .unwrap();
        db::forget_accepted_login(&state.db.lock().unwrap(), "p1", "sw1").unwrap();
        let seen = device.logins_offered().len();
        crawl_with_three_logins(&state, device.port).await;
        assert_eq!(offered_since(seen), ["alpha", "beta", "reader"]);
    }

    /// A device that refuses every login it is offered, the one it accepted
    /// last time among them, is no longer remembered as accepting it; one
    /// that did not answer leaves what is remembered alone.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_login_a_device_stops_accepting_is_forgotten() {
        let device = crate::mcp::fake_device::FakeDevice::start().await;
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        save_two_refused_logins(&state);
        let remembered = || db::accepted_logins(&state.db.lock().unwrap(), "p1").unwrap();
        let remember = |host: &str, id: &str| {
            db::remember_accepted_login(&state.db.lock().unwrap(), "p1", host, id, 5).unwrap()
        };
        let saved = two_refused_logins();
        let crawl = |port: u16| {
            let (state, saved) = (&state, saved.clone());
            async move {
                let memory = crate::vault_commands::AcceptedLogins::load(state, "p1");
                let (logins, mut heard) = remembered_for_crawl(&memory, &saved);
                let options = CrawlOptions {
                    max_hops: 0,
                    retries: 0,
                    ssh: SshOptions {
                        port,
                        connect_timeout: std::time::Duration::from_secs(2),
                        ..SshOptions::default()
                    },
                    fallback_credentials: vec![saved[1].1.clone()],
                    remembered_logins: logins,
                    ..CrawlOptions::default()
                };
                let (tx, mut rx) = tokio::sync::mpsc::channel(1024);
                let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
                let result = crawl_from(
                    &["127.0.0.1".to_string()],
                    saved[0].1.clone(),
                    options,
                    Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
                    tx,
                    tokio_util::sync::CancellationToken::new(),
                )
                .await;
                drain.await.unwrap();
                while let Ok(outcome) = heard.try_recv() {
                    keep_login_outcome(state, &memory, &saved, &outcome);
                }
                result
            }
        };

        // Nothing listens there: no login was refused, nothing changes.
        let held = tokio::net::TcpSocket::new_v4().unwrap();
        held.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        remember(
            &crate::device_port::place("127.0.0.1", device.port),
            "cred-b",
        );
        let result = crawl(held.local_addr().unwrap().port()).await;
        assert!(result.devices.is_empty());
        assert_eq!(
            remembered()
                .get(&crate::device_port::place("127.0.0.1", device.port))
                .map(String::as_str),
            Some("cred-b")
        );

        // The switch refuses both, the remembered one first.
        let result = crawl(device.port).await;
        assert!(result.devices.is_empty());
        assert_eq!(device.logins_offered(), ["beta", "alpha"]);
        assert!(remembered().is_empty(), "{:?}", remembered());
    }

    /// One fake switch backed up with the run's login `cred-a`, which it
    /// refuses, and the project's two others to fall back to, as
    /// `start_backup` runs it: what each device accepts is noted when the
    /// run ends.
    async fn back_up_with_three_logins(
        state: &AppState,
        port: u16,
    ) -> corelens_discover::capture::BackupRun {
        back_up_over(state, corelens_discover::crawl::Transport::Ssh, port, 23).await
    }

    async fn back_up_over(
        state: &AppState,
        transport: corelens_discover::crawl::Transport,
        port: u16,
        telnet_port: u16,
    ) -> corelens_discover::capture::BackupRun {
        let mut saved = two_refused_logins();
        saved.push((
            "cred-1".to_string(),
            Credentials {
                username: "reader".into(),
                password: corelens_discover::ssh::Secret::new(crate::mcp::fake_device::PASSWORD),
                enable_password: None,
            },
        ));
        let memory = crate::vault_commands::AcceptedLogins::load(state, "p1");
        let (remembered, mut heard) = remembered_for_crawl(&memory, &saved);
        let root = tempfile::tempdir().unwrap();
        let options = BackupOptions {
            root: root.path().to_path_buf(),
            kinds: vec![BackupKind::Running],
            ssh: SshOptions {
                port,
                ..SshOptions::default()
            },
            transport,
            telnet_port,
            fallback_credentials: saved[1..].iter().map(|(_, c)| c.clone()).collect(),
            remembered_logins: remembered,
            ..BackupOptions::default()
        };
        let targets = vec![BackupTarget {
            ssh_port: None,
            telnet_port: None,
            address: "127.0.0.1".into(),
            name: "SW1".into(),
            commands: Vec::new(),
            site: String::new(),
        }];
        let (tx, mut rx) = tokio::sync::mpsc::channel(1024);
        let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
        let run = run_backups(
            targets,
            saved[0].1.clone(),
            options,
            Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
            "20260101-000000".into(),
            tx,
            tokio_util::sync::CancellationToken::new(),
        )
        .await;
        drain.await.unwrap();
        while let Ok(outcome) = heard.try_recv() {
            keep_login_outcome(state, &memory, &saved, &outcome);
        }
        run
    }

    /// A configuration backup offers a device the login picked for the
    /// run, then the one that device accepted last time, in any job: the
    /// logins it refused are not sent to it again on every backup. What
    /// it accepts is noted for the next job; a device that refuses every
    /// login, the remembered one among them, is no longer remembered.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_backup_offers_a_device_its_remembered_login_before_the_runs_other_logins() {
        let device = crate::mcp::fake_device::FakeDevice::start().await;
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        save_two_refused_logins(&state);
        let remembered = || db::accepted_logins(&state.db.lock().unwrap(), "p1").unwrap();

        // Nothing is remembered yet: the usual order, two refusals.
        let run = back_up_with_three_logins(&state, device.port).await;
        assert_eq!(run.saved.len(), 1, "{:?}", run.failed);
        assert_eq!(device.logins_offered(), ["alpha", "beta", "reader"]);
        assert_eq!(
            remembered()
                .get(&crate::device_port::place("127.0.0.1", device.port))
                .map(String::as_str),
            Some("cred-1")
        );

        // The next backup: the picked login, then the one it accepted.
        let seen = device.logins_offered().len();
        let run = back_up_with_three_logins(&state, device.port).await;
        assert_eq!(run.saved.len(), 1, "{:?}", run.failed);
        assert_eq!(device.logins_offered()[seen..], ["alpha", "reader"]);

        // And a crawl offers the login the backup found, first.
        let seen = device.logins_offered().len();
        crawl_with_three_logins(&state, device.port).await;
        assert_eq!(device.logins_offered()[seen..], ["reader"]);

        // It refuses every login now, the remembered one among them.
        let other = crate::mcp::fake_device::FakeDevice::start().await;
        let place = crate::device_port::place("127.0.0.1", other.port);
        for host in [place.as_str(), "sw1"] {
            db::remember_accepted_login(&state.db.lock().unwrap(), "p1", host, "cred-b", 5)
                .unwrap();
        }
        let seen = other.logins_offered().len();
        let mut saved = two_refused_logins();
        let memory = crate::vault_commands::AcceptedLogins::load(&state, "p1");
        let (logins, mut heard) = remembered_for_crawl(&memory, &saved);
        let root = tempfile::tempdir().unwrap();
        let options = BackupOptions {
            root: root.path().to_path_buf(),
            kinds: vec![BackupKind::Running],
            ssh: SshOptions {
                port: other.port,
                ..SshOptions::default()
            },
            fallback_credentials: vec![saved.remove(1).1],
            remembered_logins: logins,
            ..BackupOptions::default()
        };
        let (tx, mut rx) = tokio::sync::mpsc::channel(1024);
        let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
        let run = run_backups(
            vec![BackupTarget {
                ssh_port: None,
                telnet_port: None,
                address: "127.0.0.1".into(),
                name: "SW1".into(),
                commands: Vec::new(),
                site: String::new(),
            }],
            saved[0].1.clone(),
            options,
            Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
            "20260101-000001".into(),
            tx,
            tokio_util::sync::CancellationToken::new(),
        )
        .await;
        drain.await.unwrap();
        assert!(run.saved.is_empty());
        assert_eq!(other.logins_offered()[seen..], ["alpha", "beta"]);
        let both = two_refused_logins();
        while let Ok(outcome) = heard.try_recv() {
            keep_login_outcome(&state, &memory, &both, &outcome);
        }
        assert!(!remembered().contains_key(&place), "{:?}", remembered());
    }

    /// A switch that answers telnet alone and takes `reader`'s login: its
    /// port, and the user names it was sent, in order.
    async fn telnet_only() -> (u16, Arc<std::sync::Mutex<Vec<String>>>) {
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let users = Arc::new(std::sync::Mutex::new(Vec::new()));
        let heard = Arc::clone(&users);
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let heard = Arc::clone(&heard);
                tokio::spawn(async move {
                    let (read, mut write) = socket.into_split();
                    let mut lines = BufReader::new(read).lines();
                    write.write_all(b"\r\nUsername: ").await.ok()?;
                    let user = lines.next_line().await.ok()??.trim().to_string();
                    heard.lock().unwrap().push(user.clone());
                    write.write_all(b"\r\nPassword: ").await.ok()?;
                    lines.next_line().await.ok()??;
                    if user != "reader" {
                        write.write_all(b"\r\n% Login invalid\r\n").await.ok()?;
                        write.shutdown().await.ok()?;
                        let mut rest = Vec::new();
                        lines.into_inner().read_to_end(&mut rest).await.ok()?;
                        return None;
                    }
                    write.write_all(b"\r\nSW-T#").await.ok()?;
                    while let Some(command) = lines.next_line().await.ok()? {
                        let command = command.trim();
                        let said = match command {
                            "show running-config" => {
                                "version 15.2\r\n!\r\nhostname SW-T\r\n!\r\ninterface GigabitEthernet1/0/1\r\n description uplink\r\n!\r\nend\r\n"
                            },
                            "show version" => "Cisco IOS Software, Version 15.2(7)E8\r\n",
                            _ => "",
                        };
                        let reply = format!("{command}\r\n{said}SW-T#");
                        write.write_all(reply.as_bytes()).await.ok()?;
                    }
                    Some(())
                });
            }
        });
        (port, users)
    }

    /// Under "SSH, then telnet" the login of a device that answers telnet
    /// alone is noted under telnet's port. It was looked for under SSH's,
    /// so every run sent the device the logins it refuses, in clear text,
    /// and one kept under SSH's port that it stopped taking led them for
    /// good.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_telnet_only_device_is_offered_its_login_first_where_ssh_is_tried_before() {
        use corelens_discover::crawl::Transport;
        // Bound and never listening: nothing answers on it.
        let held = tokio::net::TcpSocket::new_v4().unwrap();
        held.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let ssh = held.local_addr().unwrap().port();
        let (telnet, users) = telnet_only().await;
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        save_two_refused_logins(&state);
        let remembered = || db::accepted_logins(&state.db.lock().unwrap(), "p1").unwrap();
        let forget_the_name = || {
            // Reached by its address alone, as a seed is.
            let conn = state.db.lock().unwrap();
            for name in ["sw1", "sw-t"] {
                db::forget_accepted_login(&conn, "p1", name).unwrap();
            }
        };
        let sent = |from: usize| users.lock().unwrap()[from..].to_vec();
        let place = |port: u16| crate::device_port::place("127.0.0.1", port);

        // It takes the third login. The run's own stays first.
        let run = back_up_over(&state, Transport::SshThenTelnet, ssh, telnet).await;
        assert_eq!(run.saved.len(), 1, "{:?}", run.failed);
        assert_eq!(sent(0), ["alpha", "beta", "reader"]);
        assert_eq!(
            remembered().get(&place(telnet)).map(String::as_str),
            Some("cred-1")
        );
        forget_the_name();
        let seen = sent(0).len();
        back_up_over(&state, Transport::SshThenTelnet, ssh, telnet).await;
        assert_eq!(sent(seen), ["alpha", "reader"]);

        // One kept under SSH's port, which it refuses now, is offered once
        // more and not again.
        forget_the_name();
        db::remember_accepted_login(&state.db.lock().unwrap(), "p1", &place(ssh), "cred-b", 5)
            .unwrap();
        let seen = sent(0).len();
        back_up_over(&state, Transport::SshThenTelnet, ssh, telnet).await;
        assert_eq!(sent(seen), ["alpha", "beta", "reader"]);
        assert!(
            !remembered().contains_key(&place(ssh)),
            "{:?}",
            remembered()
        );
        forget_the_name();
        let seen = sent(0).len();
        back_up_over(&state, Transport::SshThenTelnet, ssh, telnet).await;
        assert_eq!(sent(seen), ["alpha", "reader"]);
    }

    /// What is kept under the address alone, from before ports were, or for
    /// the box on SSH's port, is dropped only where it led a run astray: a
    /// run over telnet alone finds its own note first and leaves the other
    /// box's.
    #[test]
    fn a_note_for_telnet_leaves_the_ssh_boxs_login_unless_it_stood_before_it() {
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        save_two_refused_logins(&state);
        let remembered = || db::accepted_logins(&state.db.lock().unwrap(), "p1").unwrap();
        let keep = |place: &str, id: &str| {
            db::remember_accepted_login(&state.db.lock().unwrap(), "p1", place, id, 5).unwrap()
        };
        let load = || crate::vault_commands::AcceptedLogins::load(&state, "p1");
        keep("192.0.2.5", "cred-a");
        let memory = load();
        assert_eq!(
            memory.of("192.0.2.5", &[23], None).as_deref(),
            Some("cred-a")
        );
        memory.note(&state, "192.0.2.5", &[23], 23, None, Some("cred-1"));
        assert_eq!(
            memory.of("192.0.2.5", &[23], None).as_deref(),
            Some("cred-1")
        );
        assert_eq!(
            memory.of("192.0.2.5", &[22], None).as_deref(),
            Some("cred-a")
        );
        // SSH tried first and not answering: the one before it goes.
        assert_eq!(
            memory.of("192.0.2.5", &[22, 23], None).as_deref(),
            Some("cred-a")
        );
        memory.note(&state, "192.0.2.5", &[22, 23], 23, None, Some("cred-1"));
        for memory in [&memory, &load()] {
            assert_eq!(
                memory.of("192.0.2.5", &[22, 23], None).as_deref(),
                Some("cred-1")
            );
        }
        assert!(!remembered().contains_key("192.0.2.5"));
        // Every login refused over telnet: the one that was found goes,
        // wherever it was kept.
        keep("192.0.2.6", "cred-a");
        let memory = load();
        memory.note(&state, "192.0.2.6", &[23], 23, None, None);
        assert_eq!(memory.of("192.0.2.6", &[23], None), None);
        assert!(!remembered().contains_key("192.0.2.6"));
    }

    /// The chain of logins a terminal session, an assistant's tool and a
    /// diagnosis offer one device: the login picked for the device stays
    /// first and, of the project's others, the one the device accepted
    /// last time is offered before the rest. With no login picked, the
    /// remembered one leads. What the device accepts is noted, and one
    /// that refuses every login is no longer remembered.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_shared_chain_offers_a_device_its_remembered_login_before_the_other_fallbacks() {
        let device = crate::mcp::fake_device::FakeDevice::start().await;
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        save_two_refused_logins(&state);
        let remembered = || db::accepted_logins(&state.db.lock().unwrap(), "p1").unwrap();
        let offer = |picked: bool| {
            let state = &state;
            let port = device.port;
            async move {
                let chain = crate::vault_commands::ssh_login_chain_for(
                    state,
                    Some("p1"),
                    "cred-a",
                    picked,
                    ("127.0.0.1", device.port),
                )
                .unwrap();
                let outcome = corelens_discover::ssh::connect_first_accepted(
                    "127.0.0.1",
                    &chain.credentials(),
                    SshOptions {
                        port,
                        ..SshOptions::default()
                    },
                    Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
                    None,
                )
                .await;
                match outcome {
                    Ok((session, taken)) => {
                        chain.accepted(state, taken, Some(session.hostname()));
                        session.close().await;
                    }
                    Err(_) => chain.refused_all(state),
                }
            }
        };
        // Nothing remembered: the picked login, then the others by label.
        offer(true).await;
        assert_eq!(device.logins_offered(), ["alpha", "beta", "reader"]);
        assert_eq!(
            remembered()
                .get(&crate::device_port::place("127.0.0.1", device.port))
                .map(String::as_str),
            Some("cred-1")
        );
        // Remembered: second, behind the picked login; first with none picked.
        offer(true).await;
        assert_eq!(device.logins_offered()[3..], ["alpha", "reader"]);
        offer(false).await;
        assert_eq!(device.logins_offered()[5..], ["reader"]);

        // The login is deleted: no host is remembered as accepting it.
        crate::vault_commands::delete_for_tests(&state, "p1", "cred-1");
        assert!(remembered().is_empty(), "{:?}", remembered());

        // A device that refuses every login, the remembered one among
        // them, is no longer remembered as accepting it.
        db::remember_accepted_login(
            &state.db.lock().unwrap(),
            "p1",
            &crate::device_port::place("127.0.0.1", device.port),
            "cred-b",
            5,
        )
        .unwrap();
        offer(true).await;
        assert_eq!(device.logins_offered()[6..], ["alpha", "beta"]);
        assert!(
            !remembered().contains_key(&crate::device_port::place("127.0.0.1", device.port)),
            "{:?}",
            remembered()
        );
    }

    /// One device asked a question: the login picked for it stays first,
    /// and of the project's others the one the device accepted last time
    /// is tried before the rest. What it accepts is remembered, for a crawl
    /// or a collection as much as for the next question.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_question_to_one_device_tries_its_remembered_login_before_the_other_fallbacks() {
        let device = crate::mcp::fake_device::FakeDevice::start().await;
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        save_two_refused_logins(&state);
        let ask = || async {
            let session = connect_with_project_logins(
                &state,
                "127.0.0.1",
                "cred-a",
                SshOptions {
                    port: device.port,
                    ..SshOptions::default()
                },
                Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
                "Get device info",
            )
            .await
            .unwrap();
            session.close().await;
        };
        ask().await;
        assert_eq!(device.logins_offered(), ["alpha", "beta", "reader"]);
        assert_eq!(
            db::accepted_logins(&state.db.lock().unwrap(), "p1")
                .unwrap()
                .get(&crate::device_port::place("127.0.0.1", device.port))
                .map(String::as_str),
            Some("cred-1")
        );
        ask().await;
        assert_eq!(
            device.logins_offered()[3..],
            ["alpha", "reader"],
            "the picked login, then the remembered one"
        );
        // And a crawl offers the login the question found, first.
        let seen = device.logins_offered().len();
        crawl_with_three_logins(&state, device.port).await;
        assert_eq!(device.logins_offered()[seen..], ["reader"]);
    }
}

#[cfg(test)]
mod logins_for_windows_servers {
    use super::*;

    #[test]
    fn a_bound_login_is_offered_by_its_kind_and_never_one_for_windows_servers() {
        assert!(bound_login_offered("ssh", "ssh"));
        assert!(bound_login_offered("snmp", "snmp"));
        assert!(!bound_login_offered("snmp", "ssh"));
        assert!(!bound_login_offered("ssh", "snmp"));
        for reached in ["ssh", "snmp"] {
            assert!(!bound_login_offered("windows", reached), "{reached}");
        }
    }

    /// A rule that names a login saved for Windows servers opens nothing:
    /// the login is sent to no device of the run.
    #[test]
    fn a_rule_with_a_login_for_windows_servers_opens_nothing() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let rule = vec![BindingInput {
            scope: "subnet".into(),
            value: "192.0.2.0/24".into(),
            credential_id: "cred-1".into(),
        }];
        assert_eq!(resolve_bindings_by_id(&state, &rule).unwrap().len(), 1);
        {
            let conn = state.db.lock().unwrap();
            let mut kept = crate::db::credential(&conn, "p1", "cred-1")
                .unwrap()
                .unwrap();
            kept.kind = crate::vault_commands::WINDOWS.into();
            crate::db::save_credential(&conn, "p1", &kept, 2).unwrap();
        }
        assert!(resolve_bindings_by_id(&state, &rule).unwrap().is_empty());
    }
}
