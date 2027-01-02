//! One device, start to finish: fingerprint → open → capabilities → plan →
//! run light-first, every command optional → close. Contexts (VDOM, ASA
//! context, vsys) are entered and left around the steps that need them;
//! VRFs found on the way expand the `foreach vrf` steps in a second pass,
//! the RADIUS and TACACS+ servers the configuration names expand the
//! steps that ask about each server, and what the device itself listed in
//! one reply (its NICs) expands the steps asked once for each name.
//! A raw configuration is scrubbed here, before it can reach anything.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use corelens_catalog::{plan, Catalog, Facts, Plan, Step, Verified, Weight};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::capabilities::{apply_probe, initial_facts};
use crate::fingerprint::{identify, is_refusal, probes, Identified};
use crate::scrub::scrub;
use crate::session::{guarded_run, Auth, CollectorSession, Reply, SessionError, ENGINE_FAILED};

#[derive(Debug, Clone, Default)]
pub struct Target {
    /// The SSH host-key fingerprint Corelens remembers for this host,
    /// if any. A device presenting another is refused before a password is sent.
    pub known_host_key: Option<String>,
    pub host: String,
    pub port: u16,
    /// The catalog `os`, when the operator or a previous run already knows it; skips the fingerprint pass.
    pub os_hint: Option<String>,
    /// The operator's role override, which survives re-runs.
    pub role_override: Option<String>,
    /// How the device is reached.
    pub transport: Transport,
    /// Devices to go through, first to last, for one this machine may not
    /// reach directly: the session opens to the first and runs each one's
    /// own `ssh` to the next. Empty: straight from here. A hop that does
    /// not land falls back to a direct session, as the classic crawler's
    /// does, so no device is lost to it; a login refused on the way is
    /// the answer, and is not offered again directly. The first may be a jump server
    /// ([`ViaHop::jump_server`]): the next device is then reached through
    /// its SSH tunnel, and a device behind one is never tried directly.
    pub via: Vec<ViaHop>,
}

impl Target {
    /// This target with the key `learned` for its jump server, when it goes
    /// through one Corelens had no key for: a later session to the same
    /// device (the real one after the fingerprint pass, another login)
    /// then checks the jump server against the key the first presented
    /// instead of taking whatever it is shown again.
    pub fn with_jump_key(&self, learned: Option<&str>) -> Target {
        let mut target = self.clone();
        if let (Some(first), Some(key)) = (target.via.first_mut(), learned) {
            if first.is_jump_server() && first.known_host_key.is_none() {
                first.known_host_key = Some(key.to_string());
            }
        }
        target
    }
}

impl Target {
    /// The port the hop typed on the last device of `via` names; 22 where
    /// it names none, and nothing where the device is not hopped to.
    fn last_hop_port(&self) -> Option<u16> {
        let last = self.via.last().filter(|v| !v.is_jump_server())?;
        let named = corelens_discover::hop::without_the_port(&last.hop_command, self.port);
        Some(if named.is_some() { self.port } else { 22 })
    }

    /// The port its login is offered on first: the last hop's, or the first
    /// its transport tries where it is dialled from here.
    pub fn first_login_port(&self) -> u16 {
        self.last_hop_port().unwrap_or_else(|| {
            let ports = self.transport.login_ports(self.port);
            ports.first().copied().unwrap_or(self.port)
        })
    }
}

/// One device a session goes through.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ViaHop {
    pub host: String,
    pub port: u16,
    /// The host key Corelens remembers for this device, checked before any
    /// credential is sent to it.
    pub known_host_key: Option<String>,
    /// The command run on this device to reach the next one, spelled for
    /// its platform (`hop_command`). Empty for a jump server.
    pub hop_command: String,
    /// A jump server's own login, set only on one: the next device is
    /// reached through an SSH `direct-tcpip` tunnel the jump server opens,
    /// and nothing is typed on it. Only the first device a session goes
    /// through may be one. Never serialised.
    #[serde(skip)]
    pub jump_login: Option<JumpLogin>,
}

impl ViaHop {
    /// A jump server at `host`:`port`, logged in to with `login`, its own
    /// and never a device's.
    pub fn jump_server(
        host: impl Into<String>,
        port: u16,
        known_host_key: Option<String>,
        login: Auth,
    ) -> ViaHop {
        ViaHop {
            host: host.into(),
            port,
            known_host_key,
            hop_command: String::new(),
            jump_login: Some(JumpLogin(login)),
        }
    }

    /// Whether this is a jump server reached by a tunnel rather than a
    /// device typed on.
    pub fn is_jump_server(&self) -> bool {
        self.jump_login.is_some()
    }
}

/// A jump server's login. Its `Debug` names the user and never the secrets.
#[derive(Clone)]
pub struct JumpLogin(pub Auth);

impl std::fmt::Debug for JumpLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "JumpLogin({}, ***)", self.0.username)
    }
}

impl PartialEq for JumpLogin {
    fn eq(&self, other: &Self) -> bool {
        self.0.username == other.0.username
            && self.0.password == other.0.password
            && self.0.enable == other.0.enable
            && self.0.private_key == other.0.private_key
    }
}

impl Eq for JumpLogin {}

/// How a device of this catalog `os` spells `ssh` to the next device, as
/// the classic crawler's `dialect::hop_dialect_for` decides it per family;
/// `None` for one with no client to hop from (a wireless controller, a
/// device answering only an API).
pub fn hop_dialect_for_os(os: &str) -> Option<corelens_discover::hop::HopDialect> {
    use corelens_discover::hop::HopDialect;
    match os {
        "cumulus" | "cumulus_nvue" | "sonic" | "vyos" | "ubiquiti_edgeos" | "hosts" => {
            Some(HopDialect::OpenSsh)
        }
        "cisco_ios" | "cisco_nxos" | "cisco_iosxr" => Some(HopDialect::CiscoDashL),
        "fortios" => Some(HopDialect::FortiOs),
        "cisco_wlc_aireos" | "aruba_os" | "meraki" | "cisco_viptela" | "generic" => None,
        _ => Some(HopDialect::UserAtHost),
    }
}

/// The command `via` runs to reach `next` as `user`.
pub fn hop_command(os: &str, user: &str, next: &str) -> Option<String> {
    hop_dialect_for_os(os).map(|d| d.ssh_command(user, next))
}

/// Whose ssh client a device of this catalog `os` has, for whether it takes
/// another port than 22: the makers' references are named on
/// [`corelens_discover::hop::SshClient`].
fn ssh_client_of_os(os: &str) -> corelens_discover::hop::SshClient {
    use corelens_discover::hop::SshClient;
    match os {
        "cisco_ios" => SshClient::Ios,
        "cisco_iosxr" => SshClient::IosXr,
        "arista_eos" => SshClient::Eos,
        "juniper_junos" => SshClient::Junos,
        _ => SshClient::Unread,
    }
}

/// [`hop_command`] in a run that logs in to every device on `port`: the
/// command names the port where the device's client is known to take one,
/// and is [`hop_command`]'s where it is not, which the device's log says
/// ([`hops_without_the_port`]).
pub fn hop_command_on(os: &str, user: &str, next: &str, port: u16) -> Option<String> {
    hop_dialect_for_os(os).map(|d| {
        d.ssh_command_in_run(user, next, port, ssh_client_of_os(os))
            .0
    })
}

/// What the log of the device at `host` says of each hop to it that names no port, in a run
/// that logs in to every device on another than 22.
fn hops_without_the_port(via: &[ViaHop], host: &str, port: u16, user: &str) -> Vec<String> {
    let after = via.iter().skip(1).map(|v| (v.host.as_str(), v.port));
    via.iter()
        .zip(after.chain([(host, port)]))
        .filter(|(link, (next, port))| {
            *port != 22
                && !link.is_jump_server()
                && corelens_discover::hop::HopDialect::ALL
                    .iter()
                    .any(|d| d.ssh_command(user, next) == link.hop_command)
        })
        .map(|(link, (next, port))| {
            format!(
                "the hop from {} to {next} named no port: that device's ssh client is not known to take one, so it went to port 22 and not to this run's {port}",
                link.host
            )
        })
        .collect()
}

/// SSH, telnet when SSH does not answer, or telnet alone. Telnet is
/// never tried after a password was *rejected* over SSH — the account exists
/// and the credentials are wrong, and sending them again in clear text would
/// be worse than failing — only when nothing answered or the connection was
/// refused. Telnet goes to port 23 unless the operator named another port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Transport {
    #[default]
    Ssh,
    SshThenTelnet,
    Telnet,
}

impl Transport {
    pub fn parse(s: Option<&str>) -> Transport {
        match s.map(str::trim) {
            Some("telnet") => Transport::Telnet,
            Some("sshThenTelnet") | Some("ssh_then_telnet") => Transport::SshThenTelnet,
            _ => Transport::Ssh,
        }
    }

    /// The ports a device is logged in on with `port` named: SSH's, telnet's,
    /// or both, each once. A sweep for devices to log in to checks these.
    pub fn login_ports(self, port: u16) -> Vec<u16> {
        let telnet = telnet_port_of(port);
        match self {
            Transport::Ssh => vec![port],
            Transport::Telnet => vec![telnet],
            Transport::SshThenTelnet if telnet == port => vec![port],
            Transport::SshThenTelnet => vec![port, telnet],
        }
    }
}

/// The port telnet goes to: the operator's, unless it is SSH's default.
fn telnet_port(target: &Target) -> u16 {
    telnet_port_of(target.port)
}

fn telnet_port_of(port: u16) -> u16 {
    if port == 22 {
        23
    } else {
        port
    }
}

/// Open a session the way the target says — SSH, and telnet after
/// it when SSH did not answer; or telnet alone. The reply is the last
/// attempt's; `run.log` says what was tried.
#[allow(clippy::too_many_arguments)] // one open, every part of it
pub(crate) async fn open_by_policy<S: CollectorSession>(
    conn: &mut S,
    session: &str,
    target: &Target,
    os: &str,
    auth: &Auth,
    spec: &Value,
    options: &RunOptions,
    known: Option<&str>,
    run: &mut DeviceRun,
) -> Result<Reply, SessionError> {
    let before = run.login_port.take();
    let opened = open_each_way(conn, session, target, os, auth, spec, options, known, run).await?;
    if opened.status != "ok" {
        run.login_port = before;
    }
    note_opening(&opened, run);
    Ok(opened)
}

/// The answer for a target whose SSH server's version line says it is a
/// server: read from here with nothing sent, on the port a direct SSH
/// login would go to (22 where the run uses telnet alone). `None` where
/// the line does not say so, or none came.
async fn held_as_server(session: &str, target: &Target, run: &mut DeviceRun) -> Option<Reply> {
    use corelens_discover::windowshost::{answers_as_server, LOOK};
    let port = match target.transport {
        Transport::Telnet => 22,
        _ => target
            .transport
            .login_ports(target.port)
            .first()
            .copied()
            .unwrap_or(target.port),
    };
    let why = answers_as_server(&target.host, port, LOOK * 3).await?;
    run.log.push(format!(
        "{} is a server ({why}); Servers is not ticked under Log in to, so no login was sent",
        target.host
    ));
    let mut extra = std::collections::HashMap::new();
    extra.insert(
        crate::failure::NOT_OPENED.to_string(),
        Value::String(crate::failure::SERVER_HOST.into()),
    );
    Some(Reply {
        id: Value::Null,
        status: "unsupported".into(),
        session: Some(session.into()),
        error: Some(format!("{} is a server: {why}", target.host)),
        extra,
        ..Default::default()
    })
}

/// `open_by_policy`, tried again while the login timed out, up to
/// `RunOptions::session_retries` more times with the waits of
/// `pace::backoff`. Only a timeout is tried again: a login the device
/// refused (`auth`), a changed host key and the rest are answered at once,
/// and a login behind a push factor is sent once, since each would ask a
/// person again. A wait that would outlast the device's time is not begun.
#[allow(clippy::too_many_arguments)] // one open, every part of it
async fn open_retrying<S: CollectorSession>(
    conn: &mut S,
    session: &str,
    target: &Target,
    os: &str,
    auth: &Auth,
    spec: &Value,
    options: &RunOptions,
    known: Option<&str>,
    deadline: Option<tokio::time::Instant>,
    run: &mut DeviceRun,
) -> Result<Reply, SessionError> {
    let tries = options.session_retries + 1;
    let mut attempt = 0u32;
    loop {
        // Boxed, so a device's future holds one pointer per open rather
        // than the open itself, however many ways it is tried.
        let opened = Box::pin(open_by_policy(
            conn, session, target, os, auth, spec, options, known, run,
        ))
        .await?;
        if opened.status != "timeout" || options.session_retries == 0 {
            return Ok(opened);
        }
        if options.login_gate.is_some() {
            run.log.push(
                "the login timed out; behind a push factor it is not sent again, since each try would ask for another approval".into(),
            );
            return Ok(opened);
        }
        if attempt >= options.session_retries {
            run.log
                .push(format!("the login timed out on each of {tries} tries"));
            return Ok(opened);
        }
        attempt += 1;
        let wait = crate::pace::backoff(attempt);
        if deadline.is_some_and(|d| tokio::time::Instant::now() + wait >= d) {
            run.log.push(format!(
                "the login timed out, and the device's {} s would be spent before it could be tried again",
                options.device_budget.map_or(0, |b| b.as_secs())
            ));
            return Ok(opened);
        }
        run.log.push(format!(
            "the login timed out ({}); trying again in {} s, try {} of {tries}",
            opened
                .error
                .clone()
                .unwrap_or_else(|| opened.status.clone()),
            wait.as_secs(),
            attempt + 1
        ));
        tokio::time::sleep(wait).await;
    }
}

/// What the log says of how a session opened beyond its status: an
/// opening step the device refused (paging that may stay on), and a reply
/// that paged while it opened.
fn note_opening(opened: &Reply, run: &mut DeviceRun) {
    if opened.status != "ok" {
        return;
    }
    for refused in opened
        .extra
        .get("steps_refused")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let step = refused.get("step").and_then(Value::as_str).unwrap_or("");
        let said = refused.get("reply").and_then(Value::as_str).unwrap_or("");
        run.log.push(format!(
            "the device refused `{step}` as the session opened ({said}); the session goes on, and a reply that pages is read page by page"
        ));
    }
    if opened.extra.get("paged").and_then(Value::as_bool) == Some(true) {
        run.log.push(format!("opening: {PAGING_STILL_ON}"));
    }
}

#[allow(clippy::too_many_arguments)] // one open, every part of it
async fn open_each_way<S: CollectorSession>(
    conn: &mut S,
    session: &str,
    target: &Target,
    os: &str,
    auth: &Auth,
    spec: &Value,
    options: &RunOptions,
    known: Option<&str>,
    run: &mut DeviceRun,
) -> Result<Reply, SessionError> {
    // A device behind a jump server is reached through it or not at all:
    // it is there because this machine does not reach it, and the person
    // said how it is reached.
    let behind_jump = target.via.first().is_some_and(ViaHop::is_jump_server);
    if behind_jump && target.transport == Transport::Telnet {
        run.log.push(format!(
            "{} is reached through the jump server {}, which carries SSH only; telnet was not tried",
            target.host, target.via[0].host
        ));
        return Ok(Reply {
            id: Value::Null,
            status: "unsupported".into(),
            session: Some(session.into()),
            error: Some("a jump server's tunnel carries SSH only".into()),
            ..Default::default()
        });
    }
    if behind_jump {
        let path = target.via[1..]
            .iter()
            .map(|v| format!(" → {}", v.host))
            .collect::<String>();
        run.log.push(format!(
            "reaching {} through the jump server {}{path}",
            target.host, target.via[0].host
        ));
        // The session's SSH is the device's: the jump server is offered
        // the same algorithms.
        let first = target
            .via
            .get(1)
            .map_or(target.host.as_str(), |v| v.host.as_str());
        let through = open_over_ssh(
            conn,
            session,
            target,
            os,
            auth,
            spec,
            options,
            known,
            &target.via,
            first,
            run,
        )
        .await?;
        if through.status != "ok" {
            run.log.push(format!(
                "the jump server did not reach {} ({}); it was not tried directly",
                target.host,
                through
                    .error
                    .clone()
                    .unwrap_or_else(|| through.status.clone()),
            ));
        }
        return Ok(through);
    }
    if !target.via.is_empty() && target.transport != Transport::Telnet {
        let path = target
            .via
            .iter()
            .map(|v| v.host.as_str())
            .collect::<Vec<_>>()
            .join(" → ");
        run.log
            .push(format!("reaching {} through {path}", target.host));
        let through = open_over_ssh(
            conn,
            session,
            target,
            os,
            auth,
            spec,
            options,
            None,
            &target.via,
            &target.via[0].host,
            run,
        )
        .await?;
        if through.status == "ok" {
            return Ok(through);
        }
        // A login refused on the way (by a device gone through, or by the
        // far one: its own login, or the secret its privilege asked for)
        // is the answer. Opened straight from here next, the device was
        // offered the same login and secret a second time, and where it
        // is not reached from here the refusal became a timeout, which a
        // run tries again through the hop.
        if through.status == "auth" {
            run.log.push(format!(
                "the login was refused on the way to {} ({}); it was not offered again directly",
                target.host,
                through
                    .error
                    .clone()
                    .unwrap_or_else(|| through.status.clone()),
            ));
            return Ok(through);
        }
        // Nor is it offered to whatever showed a key that is not the
        // device's, by any other way to it.
        if through
            .extra
            .get(crate::rust_session::FAR_KEY_REFUSED)
            .and_then(Value::as_bool)
            == Some(true)
        {
            run.log.push(format!(
                "{} showed another host key than the one remembered for it; it was not tried directly",
                target.host
            ));
            return Ok(through);
        }
        run.log.push(format!(
            "the hop did not land ({}); reaching {} directly",
            through
                .error
                .clone()
                .unwrap_or_else(|| through.status.clone()),
            target.host
        ));
    }
    // Whatever led here, the login that follows is this machine's own to
    // the address: a server is found out first and sent none.
    if options.asks_server_before_direct && !target.via.is_empty() {
        if let Some(held) = held_as_server(session, target, run).await {
            return Ok(held);
        }
    }
    if target.transport == Transport::Telnet {
        run.log.push(format!(
            "reaching {} over telnet, port {}",
            target.host,
            telnet_port(target)
        ));
        run.login_port = Some(LoginPort {
            port: telnet_port(target),
            telnet: true,
        });
        return gated(
            options,
            &target.host,
            &[],
            run,
            conn.open(
                session,
                &target.host,
                telnet_port(target),
                os,
                auth,
                spec,
                options.connect_ms,
                options.auth_ms,
                None,
                "telnet",
                &[],
            ),
        )
        .await;
    }
    let first = open_over_ssh(
        conn,
        session,
        target,
        os,
        auth,
        spec,
        options,
        known,
        &[],
        &target.host,
        run,
    )
    .await?;
    // An SSH server that answered and agreed on no algorithm is not a
    // device without SSH: the login is not sent over telnet in its place.
    if target.transport == Transport::SshThenTelnet && agreed_on_nothing(&first) {
        let older = if options.legacy_ssh.contains(&target.host) || !options.forbid_older_ssh {
            String::new()
        } else {
            format!(
                "; with its address under \"{}\" it may be reached",
                crate::rust_session::OLDER_SSH_SETTING
            )
        };
        run.log.push(format!(
            "SSH on {} agreed on no algorithm, so telnet was not tried{older}",
            target.host
        ));
        return Ok(first);
    }
    // Nor is one that answered and then stopped the session for any other
    // reason: a login not completed in time, a channel never granted. The
    // device speaks SSH, and its login is not sent in clear text because
    // of what went wrong after it answered.
    if target.transport == Transport::SshThenTelnet
        && first.status != "ok"
        && first.extra.get("ssh_answered").and_then(Value::as_bool) == Some(true)
    {
        // A refused login and a changed host key never went on to telnet;
        // only a session that would have is said to have stopped here.
        if matches!(first.status.as_str(), "timeout" | "error") {
            run.log.push(format!(
                "SSH on {} answered, so telnet was not tried ({})",
                target.host,
                first.error.clone().unwrap_or_else(|| first.status.clone()),
            ));
        }
        return Ok(first);
    }
    if target.transport == Transport::SshThenTelnet
        && matches!(first.status.as_str(), "timeout" | "error")
    {
        run.log.push(format!(
            "SSH did not answer ({}); trying telnet on port {}",
            first.error.clone().unwrap_or_else(|| first.status.clone()),
            telnet_port(target)
        ));
        run.login_port = Some(LoginPort {
            port: telnet_port(target),
            telnet: true,
        });
        return gated(
            options,
            &target.host,
            &[],
            run,
            conn.open(
                session,
                &target.host,
                telnet_port(target),
                os,
                auth,
                spec,
                options.connect_ms,
                options.auth_ms,
                None,
                "telnet",
                &[],
            ),
        )
        .await;
    }
    Ok(first)
}

/// What a session said of the hops to `host` that went to port 22 though
/// the run is on another: a line of the device's log for each, and the port
/// the last one landed on.
fn note_hops_on_22(opened: &Reply, host: &str, run: &mut DeviceRun) {
    let went = opened
        .extra
        .get(crate::rust_session::HOPS_ON_22)
        .and_then(Value::as_array);
    for hop in went.into_iter().flatten() {
        let (Some(from), Some(to), Some(port)) =
            (hop[0].as_str(), hop[1].as_str(), hop[2].as_u64())
        else {
            continue;
        };
        if to == host {
            run.hopped_on = Some(22);
        }
        let line = format!(
            "nothing answered the hop from {from} to {to} on this run's port {port}, so it went to port 22"
        );
        if !run.log.contains(&line) {
            run.log.push(line);
        }
    }
}

/// `open`, run while holding the run's login gate where it has one: one
/// login waits on a person at a time, and the gate is free again once the
/// session is open or refused. Every login of a run passes here, so here
/// too it keeps the run's gaps (`RunOptions::pace`) to the device `host`
/// and through the first device of `via`.
async fn gated<T>(
    options: &RunOptions,
    host: &str,
    via: &[ViaHop],
    run: &mut DeviceRun,
    open: impl std::future::Future<Output = T>,
) -> T {
    let _turn = match &options.login_gate {
        Some(g) => Some(g.lock().await),
        None => None,
    };
    // Boxed: this sits inside every open, several of which a device's
    // future holds, and a wait inline would grow each of them.
    let waited = Box::pin(options.pace.before_login(host, via)).await;
    if !waited.is_zero() {
        run.log.push(format!(
            "waited {} ms before logging in, to keep the run's gap between logins",
            waited.as_millis()
        ));
    }
    open.await
}

/// Whether an open ended with an SSH server that agreed on none of the
/// algorithms offered.
fn agreed_on_nothing(opened: &Reply) -> bool {
    opened
        .extra
        .get("ssh_no_common_algorithm")
        .and_then(Value::as_bool)
        == Some(true)
}

/// Whether an open ended with an SSH server whose key exchange started and
/// did not complete: the group it offers for a group exchange is too
/// small, as a rule. No login was sent.
fn key_exchange_refused(opened: &Reply) -> bool {
    opened
        .extra
        .get("ssh_key_exchange_refused")
        .and_then(Value::as_bool)
        == Some(true)
}

/// One session opened over SSH from here: to the target, or to `first`,
/// the first device on the way to it (`via`). The newer algorithms are
/// offered; a device that agrees on none of them is connected to once
/// more with the older ones offered after them, unless the run forbids
/// that (`RunOptions::forbid_older_ssh`), so a device that agrees on
/// something newer is never offered an older one. So is a device whose
/// key exchange with the newer ones did not complete: with the older ones
/// allowed, the session engine leaves the group exchanges out and a fixed
/// group both sides have is used. A device named in
/// `RunOptions::legacy_ssh` is offered them at once. The log says which
/// happened, what the device offers and what was agreed.
#[allow(clippy::too_many_arguments)] // one open, every part of it
async fn open_over_ssh<S: CollectorSession>(
    conn: &mut S,
    session: &str,
    target: &Target,
    os: &str,
    auth: &Auth,
    spec: &Value,
    options: &RunOptions,
    known: Option<&str>,
    via: &[ViaHop],
    first: &str,
    run: &mut DeviceRun,
) -> Result<Reply, SessionError> {
    // Straight from here, or through a jump server's tunnel: the port is
    // the device's. Typed on another device, it is that device's client
    // that went there, to the run's port or to 22, and the run keeps none.
    let own = via.is_empty() || (via.len() == 1 && via[0].is_jump_server());
    run.login_port = own.then_some(LoginPort {
        port: target.port,
        telnet: false,
    });
    run.hopped_on = (!own).then(|| target.last_hop_port()).flatten();
    let word = ssh_word(first, target.port, options, run);
    for said in hops_without_the_port(via, &target.host, target.port, &auth.username) {
        if !run.log.contains(&said) {
            run.log.push(said);
        }
    }
    let opened = gated(
        options,
        &target.host,
        via,
        run,
        conn.open(
            session,
            &target.host,
            target.port,
            os,
            auth,
            spec,
            options.connect_ms,
            options.auth_ms,
            known,
            word,
            via,
        ),
    )
    .await?;
    note_hops_on_22(&opened, &target.host, run);
    let exchange_refused = key_exchange_refused(&opened);
    if word != "ssh" || !(agreed_on_nothing(&opened) || exchange_refused) {
        note_algorithms(&opened, first, run);
        return Ok(opened);
    }
    let offers = opened
        .extra
        .get("ssh_device_offers")
        .and_then(Value::as_str)
        .map(|o| format!(" ({o})"))
        .unwrap_or_default();
    // What stopped the first connection, for the log.
    let stopped = if exchange_refused {
        format!("the SSH key exchange with {first} did not complete with the newer algorithms")
    } else {
        format!("{first} agreed on none of the newer SSH algorithms{offers}")
    };
    if options.forbid_older_ssh {
        run.log.push(format!(
            "{stopped}; the older ones are not allowed in this run, so it was not connected to again"
        ));
        return Ok(opened);
    }
    run.log.push(if exchange_refused {
        format!("{stopped}; connecting again with the older ones allowed, which leaves the group exchanges out if it stops there again")
    } else {
        format!("{stopped}; connecting again with the older ones offered after them")
    });
    let mut again = gated(
        options,
        &target.host,
        via,
        run,
        conn.open(
            session,
            &target.host,
            target.port,
            os,
            auth,
            spec,
            options.connect_ms,
            options.auth_ms,
            known,
            "ssh_legacy",
            via,
        ),
    )
    .await?;
    note_hops_on_22(&again, &target.host, run);
    // The first connection showed an SSH server there. A second one that
    // failed before its own key exchange does not make it a device without
    // SSH, and its login is never sent to telnet for it.
    again
        .extra
        .entry("ssh_answered".to_string())
        .or_insert(Value::Bool(true));
    note_algorithms(&again, first, run);
    // What it took to get past the algorithms is known for the device's
    // other sessions, of this run and of the next.
    if !agreed_on_nothing(&again) && !key_exchange_refused(&again) {
        options.older_ssh_needed.learned(first, target.port);
    }
    Ok(again)
}

/// The SSH a session to `host` opens with first: `ssh_legacy`, with the
/// older algorithms offered after the newer ones, where the person named
/// this device for them (`RunOptions::legacy_ssh`) or where it is known to
/// agree on none of the newer ones (`RunOptions::older_ssh_needed`), and
/// the log says which; `ssh`, the newer ones alone, everywhere else. A
/// run that forbids the older algorithms opens with the newer ones
/// whatever is known of the device, and what was known is dropped.
fn ssh_word(host: &str, port: u16, options: &RunOptions, run: &mut DeviceRun) -> &'static str {
    if options.legacy_ssh.contains(host) {
        run.log.push(format!(
            "older SSH algorithms offered to {host} at once: its address is listed for them"
        ));
        return "ssh_legacy";
    }
    if options.forbid_older_ssh {
        if options.older_ssh_needed.forget(host, port) {
            run.log.push(format!(
                "{host} needed the older SSH algorithms on an earlier run; they are not allowed in this run, so it is connected to with the newer ones alone and that is no longer remembered"
            ));
        }
        return "ssh";
    }
    match options.older_ssh_needed.of(host, port) {
        Some(found) => {
            run.log.push(format!(
                "older SSH algorithms offered to {host} at once: it agreed on none of the newer ones {}",
                match found {
                    OlderSshFound::ThisRun => "earlier in this run",
                    OlderSshFound::EarlierRun => "on an earlier run",
                }
            ));
            "ssh_legacy"
        }
        None => "ssh",
    }
}

/// When a device was found to agree on none of the newer SSH algorithms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OlderSshFound {
    /// By a session of this run.
    ThisRun,
    /// By a run before this one, which the caller kept.
    EarlierRun,
}

/// Since when each device, by address and port, is known to need them.
type OlderSshHosts = BTreeMap<(String, u16), OlderSshFound>;

/// The devices, by address, known to agree on none of the newer SSH
/// algorithms: each was refused once, connected to again with the older
/// ones offered after the newer, and got further. One for a whole run, so
/// that a device is refused once and not once for each of its sessions
/// (the session that identifies it, the catalog's own, one for each login
/// tried); and filled from what earlier runs learned, so that the next
/// run is not refused at all. The older algorithms still come after the
/// newer ones: a device that has since learned newer ones agrees on those.
///
/// What a run learns and what it drops is the caller's to keep
/// (`take_change`). Names of hosts only.
#[derive(Clone, Default)]
pub struct OlderSshNeeded {
    /// By address and port: another port of an address is another device.
    hosts: Arc<std::sync::Mutex<OlderSshHosts>>,
    /// What this run changed: a host, and whether it needs them (learned)
    /// or is no longer known to (dropped by a run that forbids them).
    changed: Arc<std::sync::Mutex<BTreeMap<(String, u16), bool>>>,
}

impl std::fmt::Debug for OlderSshNeeded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let known = self.hosts.lock().map(|h| h.len()).unwrap_or(0);
        write!(f, "OlderSshNeeded({known} hosts)")
    }
}

impl OlderSshNeeded {
    /// What earlier runs learned, each as
    /// [`corelens_discover::ssh::login_memory_place`] writes it: one with
    /// no port in it was on port 22.
    pub fn from_earlier_runs(hosts: impl IntoIterator<Item = String>) -> Self {
        let known = OlderSshNeeded::default();
        if let Ok(mut h) = known.hosts.lock() {
            h.extend(
                hosts
                    .into_iter()
                    .map(|host| corelens_discover::ssh::read_memory_place(&Self::key(&host)))
                    .map(|at| (at, OlderSshFound::EarlierRun)),
            );
        }
        known
    }

    /// A host as it is kept: without regard to case, as the login a host
    /// accepted is.
    fn key(host: &str) -> String {
        corelens_discover::ssh::login_memory_key(host)
    }

    /// Whether the device at `host` and `port` is known to need the older
    /// algorithms, and since when. Another port of the same address is
    /// another SSH server, and what this run learned of one says nothing
    /// of the other.
    pub fn of(&self, host: &str, port: u16) -> Option<OlderSshFound> {
        let hosts = self.hosts.lock().ok()?;
        let host = Self::key(host);
        hosts.get(&(host, port)).copied()
    }

    /// The device at `host` and `port` agreed on none of the newer
    /// algorithms and got further with the older ones offered.
    fn learned(&self, host: &str, port: u16) {
        let host = Self::key(host);
        let new = self
            .hosts
            .lock()
            .map(|mut h| {
                h.insert((host.clone(), port), OlderSshFound::ThisRun)
                    .is_none()
            })
            .unwrap_or(false);
        if new {
            if let Ok(mut c) = self.changed.lock() {
                c.insert((host, port), true);
            }
        }
    }

    /// Drops what is known of the device at `host` and `port`: it is to be
    /// connected to with the newer algorithms alone. True when something
    /// was known.
    fn forget(&self, host: &str, port: u16) -> bool {
        let host = Self::key(host);
        let known = self
            .hosts
            .lock()
            .map(|mut h| h.remove(&(host.clone(), port)).is_some())
            .unwrap_or(false);
        if known {
            if let Ok(mut c) = self.changed.lock() {
                c.insert((host, port), false);
            }
        }
        known
    }

    /// What the run has changed of the device at `host` and `port` since
    /// this was last asked, for
    /// the caller to keep: `true` where it was found to need the older
    /// algorithms, `false` where that is no longer to be remembered. Given
    /// once; asked host by host, so that a run with several devices under
    /// way keeps each one's with that device.
    pub fn take_change(&self, host: &str, port: u16) -> Option<bool> {
        self.changed.lock().ok()?.remove(&(Self::key(host), port))
    }
}

/// The algorithms an SSH session agreed on, in the log, where the engine
/// said: names only.
fn note_algorithms(opened: &Reply, host: &str, run: &mut DeviceRun) {
    if let Some(names) = opened.extra.get("ssh_algorithms").and_then(Value::as_str) {
        run.log.push(format!("SSH with {host}: {names}"));
    }
}

/// How long a fingerprint or capability probe may take on the device, in
/// milliseconds: the wait every shipped run uses.
pub const PROBE_MS: u64 = 20_000;

#[derive(Clone)]
pub struct RunOptions {
    pub connect_ms: u64,
    pub auth_ms: u64,
    /// How long one fingerprint or capability probe may take; `PROBE_MS`
    /// outside tests.
    pub probe_ms: u64,
    /// Skip commands marked heavy — the quick look a first crawl wants.
    pub light_only: bool,
    /// Stop after the plan: fingerprint, probe, plan, close — the preview the
    /// operator sees before a run. Nothing from `commands:` is sent.
    pub plan_only: bool,
    /// The TextFSM engine. With it, a `textfsm:` reply is read here and the
    /// session is asked for the reply's text alone; without it, the session
    /// reads the reply with the template itself.
    pub engine: Option<std::sync::Arc<corelens_catalog::textfsm::Engine>>,
    /// Per host, the step ids the device refused on its last run
    /// ("Invalid input", "Unknown action", …). They are not asked again; the
    /// log says so, and a run with `--ask-again` (an empty map) asks everything.
    pub known_unsupported: std::collections::BTreeMap<String, BTreeSet<String>>,
    /// Per host, the catalog `os` its last run identified it as. A device
    /// with no hint of its own is then opened straight as that OS, without
    /// the generic fingerprint session, and its version reply, asked in the
    /// real session, must still say so: one that says otherwise is closed
    /// and fingerprinted afresh. An OS whose forms open sessions of their
    /// own (an FTD under the ASA catalog) is fingerprinted as before, since
    /// only the fingerprint pass says which form to open.
    pub remembered_os: BTreeMap<String, String>,
    /// The OSes this run reads through their own API (`fortios` when a
    /// FortiOS token was given). The plan's `api.<os>` fact: a command the
    /// API answers is then not also asked over SSH.
    pub api: BTreeSet<String>,
    /// The devices, by address, a person named for the older SSH
    /// algorithms: offered to them after the newer ones on the first
    /// connection, whatever `forbid_older_ssh` says.
    pub legacy_ssh: BTreeSet<String>,
    /// Never connect a second time with the older SSH algorithms to a
    /// device that agreed on none of the newer ones: it is then not
    /// reached, and the log says why. Off, such a device is connected to
    /// once more with the older ones offered after the newer.
    pub forbid_older_ssh: bool,
    /// The devices known to agree on none of the newer SSH algorithms,
    /// from earlier runs and from this one's sessions so far: each opens
    /// with the older ones offered after the newer at once, unless
    /// `forbid_older_ssh`. Shared by every device of a run.
    pub older_ssh_needed: OlderSshNeeded,
    /// Shared by every device of a run whose logins wait on a person (a
    /// push factor such as Duo): each session's login holds it from the
    /// moment it dials until the session is open or refused, so only one
    /// approval is asked for at a time. The commands after a login still
    /// run side by side. `None`: logins are not waited on.
    pub login_gate: Option<Arc<tokio::sync::Mutex<()>>>,
    /// How long one device may take, logins and every command, before
    /// nothing more is asked of it. Checked before each step: what was read
    /// stands, the session is closed as usual, and the device ends with
    /// failure `budget`. `None`: each command's own timeout is the only limit.
    pub device_budget: Option<Duration>,
    /// How many more times a device whose login port did not answer is
    /// dialled, 2 s, 4 s and 6 s apart, before its first session opens. Only
    /// the port is dialled (`dial`); no login is sent until it answers, so
    /// a login is never sent twice. 0: no dial before the first open.
    pub retries: u32,
    /// How the login port is dialled before a device's first session: a
    /// TCP connection, closed at once, outside tests.
    pub dial: Dialer,
    /// How many more times a login that timed out, or a plan command that
    /// timed out, is tried, 2 s, 4 s and 6 s later, before the device is
    /// failed. A login the device refused is never sent again here (the
    /// caller offers the next saved login), nor is one behind a push
    /// factor, where each would ask a person again. 0: a login that timed
    /// out is not sent again, and a command that timed out is not asked
    /// again, as it always was.
    pub session_retries: u32,
    /// The gaps kept between logins and the pause between commands; none
    /// by default.
    pub pace: crate::pace::Pace,
    /// The run keeps its replies as a capture. A command whose parser has
    /// met no capture yet then says its reply is in this one.
    pub keeps_capture: bool,
    /// Only the planned steps this keeps are sent: one question put to one
    /// device (who is on its ports) and nothing else read. The fingerprint
    /// and the capability probes are asked as on any run, since the plan's
    /// gates read their answers. `None`: the whole plan.
    pub only: Option<fn(&Step) -> bool>,
    /// This run does not log in to servers and nothing says this address
    /// is a network device: where it is reached through other devices and
    /// would next be logged in to straight from here (the hop did not
    /// land, or the run uses telnet, which no hop carries), its SSH
    /// server's version line is read first, with nothing sent, and a
    /// server is sent no login. An address dialled from here from the
    /// start is asked before the run, by the caller.
    pub asks_server_before_direct: bool,
}

/// Dials `host:port` within `timeout` and says whether it answered.
pub type Dialer = Arc<
    dyn Fn(String, u16, Duration) -> futures_util::future::BoxFuture<'static, Dialled>
        + Send
        + Sync,
>;

/// What dialling a device's login port found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dialled {
    /// The port took the connection.
    Answered,
    /// The device refused it: something is there, and no retry will change that.
    Refused,
    /// Nothing answered in time, or the network said the host is not
    /// there: worth another try. The reason, for the log.
    Silent(String),
    /// The host is a name no address was found for: there is nothing to
    /// dial, now or in a few seconds. What the system said, for the log.
    Unknown(String),
}

/// A TCP connection to the port, dropped as soon as it is made; nothing is
/// written to it.
pub fn dial_tcp() -> Dialer {
    Arc::new(|host: String, port: u16, timeout: Duration| {
        Box::pin(async move {
            match tokio::time::timeout(
                timeout,
                tokio::net::TcpStream::connect((host.as_str(), port)),
            )
            .await
            {
                Ok(Ok(_)) => Dialled::Answered,
                Ok(Err(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused => Dialled::Refused,
                Ok(Err(e)) if crate::failure::name_not_found(&host, &e) => {
                    Dialled::Unknown(e.to_string())
                }
                Ok(Err(e)) => Dialled::Silent(e.to_string()),
                Err(_) => Dialled::Silent(format!("no answer within {} ms", timeout.as_millis())),
            }
        })
    })
}

impl Default for RunOptions {
    fn default() -> Self {
        RunOptions {
            connect_ms: 8000,
            auth_ms: 20000,
            probe_ms: PROBE_MS,
            light_only: false,
            plan_only: false,
            engine: None,
            known_unsupported: Default::default(),
            remembered_os: BTreeMap::new(),
            api: BTreeSet::new(),
            legacy_ssh: BTreeSet::new(),
            forbid_older_ssh: false,
            older_ssh_needed: OlderSshNeeded::default(),
            login_gate: None,
            device_budget: None,
            retries: 0,
            dial: dial_tcp(),
            session_retries: 0,
            pace: crate::pace::Pace::default(),
            keeps_capture: false,
            only: None,
            asks_server_before_direct: false,
        }
    }
}

/// What one command came back with: the contract's status and fields.
#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct CommandOutcome {
    pub status: String,
    pub rows: Vec<Value>,
    pub raw: String,
    pub duration_ms: u64,
    pub error: Option<String>,
    /// What answered: `rust` for a reply a session carried, `snmp` or
    /// `api` for one that came that way.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    /// When the reply arrived, in milliseconds since the Unix epoch; 0 for
    /// a step that was not sent. What a fact read from it says is true as of
    /// this moment.
    #[serde(default)]
    pub finished_ms: u64,
    /// Where a command that timed out was stuck, where the engine said.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stall: Option<Stall>,
}

/// What a command that timed out was waiting for and what had arrived:
/// whether the device never echoed it, went silent after the echo, was
/// still sending when time ran out, or stopped at a pager's marker.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Stall {
    /// `write`, `echo`, `prompt`, `pager` or `overall` (the reply was still
    /// arriving when the command's overall limit ran out).
    pub phase: String,
    /// How many bytes arrived during the wait that failed.
    pub bytes: u64,
    /// How long nothing at all had arrived when time ran out.
    pub quiet_ms: u64,
    /// The last characters that arrived, with secrets masked.
    pub tail: String,
}

impl Stall {
    /// The stall in one line for a log, without its tail.
    pub fn summary(&self) -> String {
        if self.phase == "overall" {
            return format!(
                "the reply was still arriving when the command's overall limit ran out; {} bytes arrived, the last of them {} ms before the limit",
                self.bytes, self.quiet_ms
            );
        }
        let waited = match self.phase.as_str() {
            "write" => "the connection to take the command",
            "echo" => "the command's echo",
            "pager" => "the next page after a pager's marker",
            _ => "the prompt",
        };
        format!(
            "waited for {waited}; {} bytes arrived, then nothing for {} ms",
            self.bytes, self.quiet_ms
        )
    }
}

/// Now, in milliseconds since the Unix epoch.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// What the session is asked to read a step's reply with: nothing for a
/// configuration, nothing for a reply read here once it has arrived (one of
/// Corelens's own readers, or a template where the run has the TextFSM
/// engine), the step's parser otherwise.
pub fn session_parser(step: &Step, options: &RunOptions) -> String {
    let read_here = step.parser.starts_with("reader:")
        || (step.parser.starts_with("textfsm:") && options.engine.is_some());
    if step.parser == "raw" || read_here {
        "none".to_string()
    } else {
        step.parser.clone()
    }
}

/// After the session answered: a reply one of Corelens's own readers or a
/// template reads gets its rows here.
pub fn settle(outcome: &mut CommandOutcome, step: &Step, also: &[String], options: &RunOptions) {
    if let Some(name) = step.parser.strip_prefix("reader:") {
        if outcome.status == "ok" || outcome.status == "parse_error" {
            match crate::readers::read(name, &outcome.raw) {
                Ok(mut rows) => {
                    name_listed_rows(step, &mut rows);
                    outcome.rows = rows;
                    outcome.status = "ok".into();
                    outcome.error = None;
                }
                Err(e) => {
                    outcome.rows.clear();
                    outcome.status = "parse_error".into();
                    outcome.error = Some(e);
                }
            }
            outcome.engine = Some("rust".into());
        }
        return;
    }
    let (Some(template), Some(engine)) = (step.parser.strip_prefix("textfsm:"), &options.engine)
    else {
        return;
    };
    if outcome.status != "ok" && outcome.status != "parse_error" {
        return;
    }
    match parse_with_template(engine, template, also, &outcome.raw) {
        Ok(mut rows) => {
            name_the_gateway(template, &outcome.raw, &mut rows);
            outcome.rows = rows;
            outcome.status = "ok".into();
            outcome.error = None;
        }
        Err(e) => {
            outcome.rows.clear();
            outcome.status = "parse_error".into();
            outcome.error = Some(e);
        }
    }
    outcome.engine = Some("rust".into());
}

/// Templates of replies that state the switch's own default gateway beside
/// its addresses, and pass over it.
const STATES_ITS_GATEWAY: [&str; 2] = ["hp_procurve_show_ip", "cisco_s300_show_ip_interface"];

/// The gateway such a reply states, on each of its rows.
fn name_the_gateway(template: &str, raw: &str, rows: &mut [Value]) {
    if !STATES_ITS_GATEWAY.contains(&template) {
        return;
    }
    let Some(gateway) = corelens_discover::defaultroute::stated_gateway(raw) else {
        return;
    };
    for row in rows.iter_mut().filter_map(Value::as_object_mut) {
        row.insert(
            corelens_discover::defaultroute::STATED_GATEWAY.into(),
            Value::String(gateway.to_string()),
        );
    }
}

/// Templates that write an entry out only when one particular line of it
/// appears, so an entry without that line is lost, or its fields carried
/// into the next. A reply to one of these is read one entry at a time.
/// IOS's CDP detail template writes an entry at its `Version :` block,
/// and IOS-XE 17 prints entries with no such block. The small business
/// switches' switchport template reads one port to its end and stops on
/// the next, where the command prints every port. Each with how a reply is
/// cut into its entries.
type Cut = fn(&str) -> Vec<String>;
const READ_ONE_ENTRY_AT_A_TIME: [(&str, Cut); 2] = [
    ("cisco_ios_show_cdp_neighbors_detail", cdp_entries),
    ("cisco_s300_show_interfaces_switchport", port_entries),
];

/// A reply read with a template, as rows: the way every reply a template
/// reads is read, one entry at a time where the template asks for that.
pub fn parse_with_template(
    engine: &corelens_catalog::textfsm::Engine,
    template: &str,
    also: &[String],
    raw: &str,
) -> Result<Vec<Value>, String> {
    let entries = READ_ONE_ENTRY_AT_A_TIME
        .iter()
        .find(|(name, _)| *name == template)
        .map(|(_, cut)| cut(raw))
        .unwrap_or_default();
    if entries.len() < 2 {
        return engine
            .parse(template, also, raw)
            .map(|rows| rows.into_iter().map(Value::Object).collect());
    }
    let mut rows = Vec::new();
    for entry in entries {
        rows.extend(
            engine
                .parse(template, also, &entry)?
                .into_iter()
                .map(Value::Object),
        );
    }
    Ok(rows)
}

/// A `show cdp neighbors detail` reply cut into its entries: each begins
/// at a run of dashes or, where the device printed none before it, at its
/// `Device ID:` line.
fn cdp_entries(raw: &str) -> Vec<String> {
    let mut entries: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut named = false;
    for line in raw.lines() {
        let t = line.trim();
        let dashes = t.len() >= 4 && t.chars().all(|c| c == '-');
        let device = t.starts_with("Device ID:");
        if (dashes || (device && named)) && !current.trim().is_empty() {
            entries.push(std::mem::take(&mut current));
            named = false;
        }
        if dashes {
            continue;
        }
        named |= device;
        current.push_str(line);
        current.push('\n');
    }
    if !current.trim().is_empty() {
        entries.push(current);
    }
    entries
}

/// A small business switch's `show interfaces switchport` cut into its
/// ports: each begins at its `Port : gi1/1/2` line.
fn port_entries(raw: &str) -> Vec<String> {
    let mut entries: Vec<String> = Vec::new();
    for line in raw.lines() {
        let opens = line
            .split_once(':')
            .is_some_and(|(label, _)| label.trim() == "Port");
        if opens || entries.is_empty() {
            entries.push(String::new());
        }
        if let Some(entry) = entries.last_mut() {
            entry.push_str(line);
            entry.push('\n');
        }
    }
    entries.retain(|e| !e.trim().is_empty());
    entries
}

/// A step's other form, its placeholders filled the way the plan
/// filled the step's own.
pub fn fallback_of(catalog: &Catalog, step: &Step) -> Option<String> {
    let alt = catalog
        .commands
        .iter()
        .find(|c| c.id == step.id)?
        .fallback
        .clone()?;
    Some(match &step.context {
        Some((kind, name)) => alt
            .replace(&format!("{{{kind}}}"), name)
            .replace("{vr}", name)
            .replace("{ri}", name)
            .replace("{ctx}", name),
        None => alt,
    })
}

impl From<Reply> for CommandOutcome {
    fn from(r: Reply) -> Self {
        let stall = r
            .extra
            .get("stall")
            .and_then(|s| serde_json::from_value(s.clone()).ok());
        // The engine that carried the command says so; a reply that does
        // not (a refused command, a session that is not open) came from
        // the same engine.
        let engine = r
            .extra
            .get("engine")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| Some("rust".into()));
        CommandOutcome {
            status: r.status,
            rows: r.rows,
            raw: r.raw,
            duration_ms: r.duration_ms,
            error: r.error,
            engine,
            finished_ms: now_ms(),
            stall,
        }
    }
}

/// Whether a command's reply took the device's session with it: it timed
/// out (unless the engine found the session still answering and kept it),
/// or the engine found the connection gone. The run opens the session
/// again once rather than ask the rest of a dead one.
pub(crate) fn session_went(reply: &Reply) -> bool {
    let flag = |key: &str| reply.extra.get(key).and_then(Value::as_bool) == Some(true);
    (reply.status == "timeout" && !flag("session_kept")) || flag("session_closed")
}

/// What the run's log says of a reply beyond its status: where a command
/// that timed out was stuck, and, once a device, that its replies page
/// although the catalog turns paging off.
fn note_reply(run: &mut DeviceRun, cmd: &str, reply: &Reply) {
    if let Some(stall) = reply
        .extra
        .get("stall")
        .and_then(|s| serde_json::from_value::<Stall>(s.clone()).ok())
    {
        run.log.push(format!("`{cmd}`: {}", stall.summary()));
    }
    if reply.status == "timeout"
        && reply.extra.get("session_kept").and_then(Value::as_bool) == Some(true)
    {
        run.log.push(format!(
            "`{cmd}`: timed out, but its prompt came back after a line end, so the session was kept"
        ));
    }
    for change in reply
        .extra
        .get("prompt_changed")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let side = |k: &str| change.get(k).and_then(Value::as_str).unwrap_or_default();
        run.log.push(format!(
            "`{cmd}`: the prompt changed from `{}` to `{}`; replies are read to the new one",
            side("from"),
            side("to")
        ));
    }
    if reply.extra.get("paged").and_then(Value::as_bool) == Some(true)
        && !run.log.iter().any(|l| l.ends_with(PAGING_STILL_ON))
    {
        run.log.push(format!("`{cmd}`: {PAGING_STILL_ON}"));
    }
}

/// What the log says, once a device, when its replies page although the
/// catalog turns paging off.
const PAGING_STILL_ON: &str =
    "the reply paged, so paging is still on; replies are read page by page";

/// What the log says of a command that took the session with it.
fn went_why(outcome: &CommandOutcome) -> String {
    if outcome.status == "timeout" {
        "timed out".to_string()
    } else {
        format!(
            "lost the connection ({})",
            outcome.error.as_deref().unwrap_or("connection lost")
        )
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ProbeResult {
    pub id: String,
    pub cmd: String,
    pub outcome: CommandOutcome,
    pub flags_set: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StepResult {
    pub step: Step,
    pub outcome: CommandOutcome,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct DeviceRun {
    pub host: String,
    pub os: Option<String>,
    pub identified_by: Option<String>,
    pub version_text: String,
    pub prompt: String,
    pub role: Option<String>,
    pub caps: Vec<String>,
    pub contexts: Vec<String>,
    pub context_kind: Option<String>,
    pub probes: Vec<ProbeResult>,
    pub plan: Option<Plan>,
    pub results: Vec<StepResult>,
    pub log: Vec<String>,
    /// The host key the device presented, and whether Corelens had
    /// none for it before — the caller remembers it then.
    pub host_key: Option<String>,
    pub host_key_first_seen: bool,
    /// Why the run stopped before its plan, if it did: `auth`,
    /// `enable_refused`, `enable_missing`, `host_key`,
    /// `timeout` (a command's), `unrecognised`, `engine`, …; and for a
    /// session that did not open, what stopped it (`crate::failure`).
    pub failure: Option<String>,
    /// The devices the session went through, first to last, when it was
    /// reached by hopping; empty when it was reached directly.
    pub reached_via: Vec<String>,
    /// The host key the jump server the session went through presented,
    /// and whether Corelens had none for it before: the caller remembers
    /// it then, under the jump server's own address.
    pub jump_host_key: Option<String>,
    pub jump_host_key_first_seen: bool,
    /// A session was opened with the login: the device accepted it,
    /// whatever became of the run afterwards. For the caller that offered
    /// the login, and no part of what a run is kept as.
    #[serde(skip)]
    pub logged_in: bool,
    /// The port of the device's own the session was opened to, and whether
    /// over telnet. None where the session was typed on another device
    /// (`reached_via`): what port the device answers on from here is not
    /// known from that.
    #[serde(skip)]
    pub login_port: Option<LoginPort>,
    /// The port the last hop went to, where the session was typed on another
    /// device: the run's, or 22.
    #[serde(skip)]
    pub hopped_on: Option<u16>,
    /// The line of `log` that says why the device failed, as the session
    /// put it, for the caller to keep apart from what it adds of its own.
    #[serde(skip)]
    pub why: Option<String>,
}

/// The port a session was opened to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoginPort {
    pub port: u16,
    pub telnet: bool,
}

impl DeviceRun {
    /// Whether the device answered anything: its version, or one of the
    /// commands it was sent. One the run was stopped on before that has
    /// nothing to keep.
    pub fn answered(&self) -> bool {
        !self.version_text.is_empty()
            || self.probes.iter().any(|p| p.outcome.status == "ok")
            || self.results.iter().any(|r| r.outcome.status == "ok")
    }

    /// The port the login went to: the device's own where it was dialled,
    /// the last hop's where the session was typed on another device.
    pub fn login_went_to(&self) -> Option<u16> {
        self.login_port.map(|at| at.port).or(self.hopped_on)
    }

    /// Whether it refused the login, or the secret its privileged level
    /// asks for.
    pub fn login_refused(&self) -> bool {
        self.failure
            .as_deref()
            .is_some_and(crate::failure::login_refused)
    }
}

/// Progress, for a screen that watches the run.
pub enum RunEvent<'a> {
    Identified(&'a Identified),
    Probe(&'a ProbeResult),
    Planned(&'a Plan),
    Step(&'a StepResult),
    Log(String),
    /// The login port did not answer; it is dialled again, this many
    /// times so far.
    Retrying {
        attempt: u32,
    },
}

pub trait RunSink: Sync {
    fn event(&self, ev: RunEvent<'_>);
}

/// A sink that keeps nothing.
pub struct Quiet;
impl RunSink for Quiet {
    fn event(&self, _ev: RunEvent<'_>) {}
}

/// VRF names a step's rows revealed, from whichever column carries them.
/// Whether a name a device gave can be typed into a later command as one
/// word: nothing in it ends the line, pipes it or begins another.
fn typed_as_one_word(name: &str) -> bool {
    name.chars()
        .all(|c| !c.is_control() && !c.is_whitespace() && !"|;<>&`$?\"'\\".contains(c))
}

fn vrf_names(rows: &[Value]) -> Vec<String> {
    let mut out = BTreeSet::new();
    for row in rows {
        for key in [
            "name",
            "vrf",
            "vrf_name",
            "routing_instance",
            "instance",
            "vpn_instance",
            "vrf-name-out",
        ] {
            if let Some(v) = row.get(key).and_then(Value::as_str) {
                let v = v.trim();
                if !v.is_empty()
                    && v != "default"
                    && v != "management"
                    && v != "mgmt"
                    && v != "<not set>"
                    && typed_as_one_word(v)
                {
                    out.insert(v.to_string());
                }
            }
        }
    }
    out.into_iter().collect()
}

/// The VRF names every answered step that feeds the `vrf` table revealed,
/// sorted and once each.
pub fn vrfs_found(results: &[StepResult]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for r in results {
        if r.step.feeds.iter().any(|t| t == "vrf") && r.outcome.status == "ok" {
            // A structured reply arrives as one wrapped document; its rows are inside.
            found.extend(vrf_names(&crate::tables::rows_of(
                &r.step.parser,
                &r.outcome,
            )));
        }
    }
    found.sort();
    found.dedup();
    found
}

/// The `foreach` kinds a device's own RADIUS and TACACS+ servers fill, each
/// with the protocol its servers are rows of in the `aaa_server` table.
pub const SERVER_KINDS: [(&str, &str); 2] =
    [("radius_server", "radius"), ("tacacs_server", "tacacs+")];

/// Whether `kind` is a `foreach` over the device's AAA servers: no
/// context the session enters, only a word put into the command.
pub fn is_server_kind(kind: &str) -> bool {
    SERVER_KINDS.iter().any(|(k, _)| *k == kind)
}

/// Whether `kind` is a `foreach` over things the device listed itself in
/// the reply to another command (the catalog's `names_from`).
pub fn is_listed_kind(kind: &str) -> bool {
    corelens_catalog::LISTED_KINDS.contains(&kind)
}

/// Whether `kind` is a `foreach` that only puts a word into the command
/// (an AAA server, a listed name) rather than a context the session
/// enters or a VRF the rows belong to.
pub fn is_item_kind(kind: &str) -> bool {
    is_server_kind(kind) || is_listed_kind(kind)
}

/// The most names of one kind a device's list is asked about one by one.
/// A list longer than this is cut here and the log says so, so that no
/// reply can make a run send commands without end.
pub const MAX_LISTED: usize = 64;

/// Whether a name a device listed can be put into a command as one word:
/// letters, digits, and the marks an interface name carries. Anything
/// else, a space or a `;` or a pipe among them, is never sent.
fn sendable_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && !s.starts_with('-')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '/' | ':'))
}

/// What the device listed for each `foreach` kind the catalog fills from a
/// reply (`names_from`): the `name` of every row of the answered step the
/// command names, in the device's order and once each, with the count of
/// names left out because the list was longer than [`MAX_LISTED`]. Only
/// the step asked as written is read, never one asked for each of
/// something.
pub fn listed_found(
    catalog: &Catalog,
    results: &[StepResult],
) -> BTreeMap<String, (Vec<String>, usize)> {
    let mut found: BTreeMap<String, (Vec<String>, usize)> = BTreeMap::new();
    for c in &catalog.commands {
        let (Some(kind), Some(from)) = (c.foreach.as_deref(), c.names_from.as_deref()) else {
            continue;
        };
        if !is_listed_kind(kind) {
            continue;
        }
        let (names, left_out) = found.entry(kind.to_string()).or_default();
        for r in results {
            if r.step.id != from || r.step.context.is_some() || r.outcome.status != "ok" {
                continue;
            }
            for row in crate::tables::rows_of(&r.step.parser, &r.outcome) {
                let Some(name) = row.get("name").and_then(Value::as_str).map(str::trim) else {
                    continue;
                };
                if !sendable_name(name) || names.iter().any(|n| n == name) {
                    continue;
                }
                if names.len() < MAX_LISTED {
                    names.push(name.to_string());
                } else {
                    *left_out += 1;
                }
            }
        }
    }
    found.retain(|_, (names, _)| !names.is_empty());
    found
}

/// A row read by a step asked once for one listed name is that thing's:
/// where the reply does not name it (a NIC's own page does not), the row
/// takes the name the step was asked with.
fn name_listed_rows(step: &Step, rows: &mut [Value]) {
    let Some((kind, name)) = &step.context else {
        return;
    };
    if !is_listed_kind(kind) {
        return;
    }
    for row in rows {
        if let Some(o) = row.as_object_mut() {
            o.entry("name")
                .or_insert_with(|| Value::String(name.clone()));
        }
    }
}

/// Whether a server's address or name, read from the device's own
/// configuration, can be put into a command as one word: an IP address, or
/// a host name of letters, digits, dots and hyphens. Anything else is
/// never sent.
fn sendable_server(s: &str) -> bool {
    s.parse::<std::net::IpAddr>().is_ok()
        || (!s.is_empty()
            && s.len() <= 253
            && !s.starts_with('-')
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-'))
}

/// The RADIUS and TACACS+ servers every answered step that read the
/// configuration's servers named, by `foreach` kind, sorted and once
/// each. The per-server steps' own rows are not read, so a server is
/// found only where the configuration names it.
pub fn servers_found(results: &[StepResult]) -> BTreeMap<String, Vec<String>> {
    let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for r in results {
        if r.outcome.status != "ok"
            || r.step.context.is_some()
            || !r.step.feeds.iter().any(|t| t == "aaa_server")
        {
            continue;
        }
        for row in crate::tables::rows_of(&r.step.parser, &r.outcome) {
            let (Some(proto), Some(address)) = (
                row.get("proto").and_then(Value::as_str),
                row.get("address").and_then(Value::as_str),
            ) else {
                continue;
            };
            let Some((kind, _)) = SERVER_KINDS.iter().find(|(_, p)| *p == proto) else {
                continue;
            };
            let address = address.trim();
            if sendable_server(address) {
                found
                    .entry(kind.to_string())
                    .or_default()
                    .insert(address.to_string());
            }
        }
    }
    found
        .into_iter()
        .map(|(k, v)| (k, v.into_iter().collect()))
        .collect()
}

/// Collect one device. Exactly one login is tried (the lockout rule: never
/// cycle credentials against a device); an authentication failure ends the
/// run with `failure = "auth"` and the caller decides what to do next.
///
/// A device its last run identified (`RunOptions::remembered_os`) is
/// opened straight as that OS, one session instead of two. Should its
/// version reply name another OS, the session is closed and the device
/// fingerprinted afresh with the same login, which it has just accepted.
/// A session that did not open is the device's failure, as on any run: a
/// login that timed out is not sent again.
pub async fn collect_device<S: CollectorSession>(
    conn: &mut S,
    catalogs: &[Catalog],
    target: &Target,
    auth: &Auth,
    options: &RunOptions,
    sink: &dyn RunSink,
) -> DeviceRun {
    let mut run = DeviceRun::default();
    collect_device_into(conn, catalogs, target, auth, options, sink, &mut run).await;
    run
}

/// [`collect_device`], written into `run` as the device answers: its
/// identity, its probes, its plan and each command's reply are there the
/// moment they are known. A caller that stops waiting part-way (the run
/// was stopped) still holds everything the device had answered by then,
/// with no failure set, since the device did not fail.
pub async fn collect_device_into<S: CollectorSession>(
    conn: &mut S,
    catalogs: &[Catalog],
    target: &Target,
    auth: &Auth,
    options: &RunOptions,
    sink: &dyn RunSink,
    run: &mut DeviceRun,
) {
    collect_whole(conn, catalogs, target, auth, options, sink, run).await;
    // What was said last is why it failed; whatever a caller adds to the
    // log after this is its own.
    run.why = run
        .failure
        .is_some()
        .then(|| run.log.last().cloned())
        .flatten();
}

/// One device, opened as its last run identified it where that is known,
/// and fingerprinted afresh where it turns out to be something else.
async fn collect_whole<S: CollectorSession>(
    conn: &mut S,
    catalogs: &[Catalog],
    target: &Target,
    auth: &Auth,
    options: &RunOptions,
    sink: &dyn RunSink,
    run: &mut DeviceRun,
) {
    let fresh = || DeviceRun {
        host: target.host.clone(),
        ..Default::default()
    };
    *run = fresh();
    let Some(remembered) = remembered_catalog(catalogs, target, options) else {
        collect_device_as(conn, catalogs, target, auth, options, sink, None, run).await;
        crate::unread::mark(&mut run.results);
        return;
    };
    let started = tokio::time::Instant::now();
    collect_device_as(
        conn,
        catalogs,
        target,
        auth,
        options,
        sink,
        Some(remembered),
        run,
    )
    .await;
    if run.failure.as_deref() != Some(NOT_AS_REMEMBERED) {
        crate::unread::mark(&mut run.results);
        return;
    }
    // Afresh: the key the device just presented is the one to hold it to,
    // its port has answered, and what is left of its time is what it has.
    // The first try's log leads the second's from its start, so a run
    // stopped during the second still says what the first did.
    let tried = std::mem::replace(run, fresh());
    let again = Target {
        known_host_key: target
            .known_host_key
            .clone()
            .or_else(|| tried.host_key.clone()),
        ..target.clone()
    };
    let later = RunOptions {
        retries: 0,
        device_budget: options
            .device_budget
            .map(|b| b.saturating_sub(started.elapsed())),
        remembered_os: BTreeMap::new(),
        ..options.clone()
    };
    run.log = tried.log;
    collect_device_as(conn, catalogs, &again, auth, &later, sink, None, run).await;
    crate::unread::mark(&mut run.results);
    if tried.host_key_first_seen {
        run.host_key_first_seen = true;
        run.host_key = run.host_key.take().or(tried.host_key);
    }
}

/// What a device opened as its remembered OS ends with when that OS
/// proved wrong; never the end of a run, which then fingerprints it.
const NOT_AS_REMEMBERED: &str = "not_as_remembered";

/// The catalog a device's last run identified it as, where it may be
/// opened straight as that: no hint of the run's own, a fingerprint probe
/// to check the device against, and no forms with sessions of their own.
fn remembered_catalog<'c>(
    catalogs: &'c [Catalog],
    target: &Target,
    options: &RunOptions,
) -> Option<&'c Catalog> {
    if target.os_hint.is_some() {
        return None;
    }
    let os = options.remembered_os.get(&target.host)?;
    catalogs
        .iter()
        .find(|c| &c.os == os)
        .filter(|c| c.fingerprint.is_some() && c.session.variants.is_empty())
}

#[allow(clippy::too_many_arguments)] // the device's run, written where the caller can see it
async fn collect_device_as<S: CollectorSession>(
    conn: &mut S,
    catalogs: &[Catalog],
    target: &Target,
    auth: &Auth,
    options: &RunOptions,
    sink: &dyn RunSink,
    remembered: Option<&Catalog>,
    run: &mut DeviceRun,
) {
    let session = format!("s-{}", target.host);
    let deadline = options
        .device_budget
        .map(|b| tokio::time::Instant::now() + b);

    // 0. Where retries were asked for, the login port is dialled until it
    // answers, before any login is sent.
    if options.retries > 0 && target.via.is_empty() {
        if let Err(failure) = wait_for_the_port(target, options, deadline, run, sink).await {
            run.failure = Some(failure);
            return;
        }
    }

    // 1. Which catalog.
    let identified = match (&target.os_hint, remembered) {
        // A hint may name a form of a catalog's OS (an FTD under the ASA catalog).
        (Some(os), _) => catalogs
            .iter()
            .find(|c| c.answers_to(os))
            .map(|c| Identified {
                os: c.os.clone(),
                probe: String::new(),
                answer: String::new(),
            }),
        (None, Some(c)) => {
            run.log.push(format!(
                "identified as {} on its last run: opened as that, and its version checked in the same session",
                c.os
            ));
            Some(Identified {
                os: c.os.clone(),
                probe: String::new(),
                answer: String::new(),
            })
        }
        (None, None) => {
            match fingerprint(conn, catalogs, target, auth, options, deadline, run).await {
                Ok(found) => found,
                Err(failure) => {
                    run.failure = Some(failure);
                    return;
                }
            }
        }
    };
    let Some(identified) = identified else {
        run.failure = Some("unrecognised".into());
        run.log
            .push("no catalog's fingerprint matched what the device answered".into());
        return;
    };
    sink.event(RunEvent::Identified(&identified));
    run.os = Some(identified.os.clone());
    run.identified_by = Some(identified.probe.clone());
    run.version_text = identified.answer.clone();
    let catalog = catalogs
        .iter()
        .find(|c| c.os == identified.os)
        .expect("identified from these catalogs");

    // A catalog whose OS comes in forms with sessions of their own (an FTD
    // under the ASA catalog) needs the device's answer to its fingerprint
    // probe to open the right one; a run from a hint has not read it yet.
    // A jump server's key the fingerprint pass learned is checked from now on.
    let target = &target.with_jump_key(run.jump_host_key.as_deref());
    if run.version_text.is_empty() && !catalog.session.variants.is_empty() {
        match fingerprint(
            conn,
            std::slice::from_ref(catalog),
            target,
            auth,
            options,
            deadline,
            run,
        )
        .await
        {
            Ok(found) => run.version_text = found.map(|f| f.answer).unwrap_or_default(),
            Err(failure) => {
                run.failure = Some(failure);
                return;
            }
        }
    }

    // 2. Open the real session.
    // The keys the fingerprint passes learned count as known for the real
    // session: the device's, and its jump server's.
    let target = &target.with_jump_key(run.jump_host_key.as_deref());
    let known = target
        .known_host_key
        .clone()
        .or_else(|| run.host_key.clone());
    // The session of the form the device answered as (an FTD under the ASA
    // catalog), or, with no answer, the form the hint names.
    let (session_os, spec) = match (run.version_text.is_empty(), &target.os_hint) {
        (true, Some(hint)) => catalog.session_spec_as(hint),
        _ => catalog.session_spec_for(&run.version_text),
    };
    if session_os != catalog.os {
        run.log.push(format!(
            "opened as {session_os}, the form of {} the device is",
            catalog.os
        ));
    }
    if out_of_time(deadline, options, "its session opened", run) {
        return;
    }
    let opened = match open_retrying(
        conn,
        &session,
        target,
        &session_os,
        auth,
        &spec,
        options,
        known.as_deref(),
        deadline,
        run,
    )
    .await
    {
        Ok(r) => r,
        Err(e) => {
            run.failure = Some(ENGINE_FAILED.into());
            run.log.push(e.to_string());
            return;
        }
    };
    if opened.status != "ok" {
        run.failure = Some(crate::failure::of_open(&opened));
        // A timeout here may be a port that never answered or a login
        // still waiting on its approval, so the login is not sent again
        // to fingerprint it. The run's failed row makes the next run
        // fingerprint it afresh.
        if remembered.is_some() {
            run.log.push(format!(
                "it was opened as {}, which its last run found; the next run recognises it afresh",
                catalog.os
            ));
        }
        run.log.push(opened.error.clone().unwrap_or_default());
        return;
    }
    run.logged_in = true;
    note_host_key(run, target, &opened);
    run.prompt = opened
        .extra
        .get("prompt")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    run.contexts = opened
        .extra
        .get("contexts")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    run.context_kind = opened
        .extra
        .get("context_kind")
        .and_then(Value::as_str)
        .map(str::to_string);

    // The run's pause between commands, or the longer one this OS asks for.
    let mut spacing =
        crate::pace::CommandSpacing::new(crate::pace::command_pause_for(catalog, &options.pace));

    // 3. Facts: role, defaults, contexts, then the probes.
    let mut facts: Facts =
        initial_facts(catalog, &run.version_text, target.role_override.as_deref());
    if let (Some(kind), false) = (&run.context_kind, run.contexts.is_empty()) {
        facts.contexts.insert(kind.clone(), run.contexts.clone());
        facts.caps.insert(kind.clone());
    }
    if run.version_text.is_empty() {
        // Opened straight from a hint: fetch the version text for the role hint and the device table.
        if let Some(fp) = &catalog.fingerprint {
            spacing.before_command().await;
            let reply = guarded_run(conn, &session, &fp.probe, "none", &[], options.probe_ms).await;
            // Opened as the OS its last run found: the reply must still say
            // so, or the device is something else now.
            if remembered.is_some() {
                let confirmed = match &reply {
                    Ok(r) => {
                        r.status == "ok"
                            && !is_refusal(&r.raw)
                            && identify(catalogs, &fp.probe, &r.raw)
                                .is_some_and(|i| i.os == catalog.os)
                    }
                    Err(e) => {
                        run.failure = Some(ENGINE_FAILED.into());
                        run.log.push(e.to_string());
                        if !matches!(e, SessionError::Timeout(_) | SessionError::Closed) {
                            let _ = conn.close(&session).await;
                        }
                        return;
                    }
                };
                if !confirmed {
                    run.log.push(format!(
                        "`{}` did not answer as {} does; closed and fingerprinted afresh",
                        fp.probe, catalog.os
                    ));
                    let _ = conn.close(&session).await;
                    run.failure = Some(NOT_AS_REMEMBERED.into());
                    return;
                }
                run.identified_by = Some(fp.probe.clone());
            }
            if let Ok(r) = reply {
                if r.status == "ok" {
                    run.version_text = r.raw.clone();
                    let role = crate::capabilities::role_hint(catalog, &run.version_text);
                    if target.role_override.is_none() {
                        facts = initial_facts(catalog, &run.version_text, None);
                        if let Some(kind) = &run.context_kind {
                            if !run.contexts.is_empty() {
                                facts.contexts.insert(kind.clone(), run.contexts.clone());
                                facts.caps.insert(kind.clone());
                            }
                        }
                    }
                    run.log.push(format!("role hint: {role}"));
                }
            }
        }
    }
    for probe in &catalog.caps_probe {
        if out_of_time(deadline, options, &format!("`{}`", probe.cmd), run) {
            let _ = conn.close(&session).await;
            return;
        }
        if let Some(g) = &probe.gate {
            if !corelens_catalog::Gate::parse(g)
                .map(|g| g.eval(&facts))
                .unwrap_or(false)
            {
                continue;
            }
        }
        let parser = probe.parser.clone().unwrap_or_else(|| "none".into());
        spacing.before_command().await;
        let outcome: CommandOutcome = match guarded_run(
            conn,
            &session,
            &probe.cmd,
            &parser,
            &[],
            u64::from(probe.timeout) * 1000,
        )
        .await
        {
            Ok(r) => r.into(),
            Err(e) => {
                run.failure = Some(ENGINE_FAILED.into());
                run.log.push(e.to_string());
                // An engine that timed out or closed cannot answer a close.
                if !matches!(e, SessionError::Timeout(_) | SessionError::Closed) {
                    let _ = conn.close(&session).await;
                }
                return;
            }
        };
        // The flags are read from the reply's own text, which a reply no
        // parser could make rows of still holds whole.
        let flags_set = if matches!(outcome.status.as_str(), "ok" | "parse_error") {
            apply_probe(catalog, &probe.id, &outcome.raw, &mut facts)
        } else {
            vec![]
        };
        let pr = ProbeResult {
            id: probe.id.clone(),
            cmd: probe.cmd.clone(),
            outcome,
            flags_set,
        };
        sink.event(RunEvent::Probe(&pr));
        run.probes.push(pr);
    }

    // What the device is, as far as its probes say, is on the run from
    // here: a reading cut short after them still knows its role.
    run.role = facts.role.clone();
    run.caps = facts.caps.iter().cloned().collect();

    // Which of the device's commands its API answers instead.
    facts.api = options.api.clone();

    // 4. Plan and run; a second pass for the VRFs, AAA servers and listed names the first pass found.
    let mut ran: BTreeSet<String> = BTreeSet::new();
    // How many times the session has been opened again after a command
    // timed out: once for the commands after it, as it always was, and
    // once more for each try `session_retries` allows.
    let mut reopens = 0u32;
    let most_reopens = 1 + options.session_retries;
    // The retries each step that timed out has had.
    let mut timed_out: BTreeMap<String, u32> = BTreeMap::new();
    for pass in 0..2 {
        let mut p = plan(catalog, &facts);
        if options.light_only {
            p.steps.retain(|s| s.weight == Weight::Light);
        }
        if let Some(keep) = options.only {
            p.steps.retain(keep);
        }
        if pass == 0 {
            sink.event(RunEvent::Planned(&p));
            run.plan = Some(p.clone());
            if options.plan_only {
                break;
            }
        }
        let steps: Vec<Step> = p
            .steps
            .into_iter()
            .filter(|s| !ran.contains(&step_key(s)))
            .collect();
        if steps.is_empty() {
            break;
        }
        let mut steps = steps;
        loop {
            let Err(e) = run_steps(
                conn,
                &session,
                catalog,
                &steps,
                run,
                &mut ran,
                sink,
                options,
                deadline,
                &mut timed_out,
                &mut spacing,
            )
            .await
            else {
                break;
            };
            // A command that timed out took the session with it. One slow
            // command should not cost the device every command after it:
            // the session is opened again, once, and the rest are asked; the
            // one that timed out is not asked again, unless the run's
            // retries allow it another try, which waits before the session
            // is opened again for it.
            // Not when the device's time is spent: the log says so, and
            // the failure below is what happened to the session.
            let may_reopen = matches!(e, SessionError::SessionGone) && reopens < most_reopens;
            let late =
                may_reopen && out_of_time(deadline, options, "the session was opened again", run);
            let last = run.results.last();
            let lost = last.is_some_and(|r| r.outcome.status != "timeout");
            // The step that timed out, when it is to be asked again.
            let again = last
                .filter(|r| r.outcome.status == "timeout" && !ran.contains(&step_key(&r.step)))
                .map(|r| {
                    let key = step_key(&r.step);
                    let n = timed_out.get(&key).copied().unwrap_or(1);
                    (key, n)
                });
            if may_reopen && !late {
                reopens += 1;
                let (cmd, why) = last
                    .map(|r| (r.step.cmd.clone(), went_why(&r.outcome)))
                    .unwrap_or_default();
                match again {
                    Some((key, n)) => {
                        let wait = crate::pace::backoff(n);
                        if deadline.is_some_and(|d| tokio::time::Instant::now() + wait >= d) {
                            ran.insert(key);
                            run.log.push(format!(
                                "`{cmd}` {why} and took the session with it; the device's time would be spent before it could be asked again, so the session is opened again for the commands after it"
                            ));
                        } else {
                            run.log.push(format!(
                                "`{cmd}` {why} and took the session with it; opening it again in {} s and asking it again, try {} of {}",
                                wait.as_secs(),
                                n + 1,
                                options.session_retries + 1
                            ));
                            tokio::time::sleep(wait).await;
                        }
                    }
                    None => run.log.push(format!(
                        "`{cmd}` {why} and took the session with it; opening it again for the commands after it"
                    )),
                }
                match open_retrying(
                    conn,
                    &session,
                    target,
                    &session_os,
                    auth,
                    &spec,
                    options,
                    known.as_deref(),
                    deadline,
                    run,
                )
                .await
                {
                    Ok(again) if again.status == "ok" => {
                        spacing.session_opened();
                        steps.retain(|s| !ran.contains(&step_key(s)));
                        continue;
                    }
                    Ok(again) => {
                        run.log.push(format!(
                            "the session could not be opened again ({}): {}",
                            again.status,
                            again.error.unwrap_or_default()
                        ));
                    }
                    Err(e) => run
                        .log
                        .push(format!("the session could not be opened again: {e}")),
                }
            }
            // The device's session went, not the engine.
            run.failure = Some(
                match &e {
                    SessionError::SessionGone if lost => "connection",
                    SessionError::SessionGone => "timeout",
                    _ => ENGINE_FAILED,
                }
                .into(),
            );
            run.log
                .push(if matches!(e, SessionError::SessionGone) && lost {
                    "the device's connection was lost".to_string()
                } else {
                    e.to_string()
                });
            // An engine that timed out is still busy with the stuck
            // command, and one that closed is gone; asking either to close
            // the session only waits. The caller replaces it.
            if !matches!(e, SessionError::Timeout(_) | SessionError::Closed) {
                let _ = conn.close(&session).await;
            }
            return;
        }
        if run.failure.as_deref() == Some("budget") {
            break;
        }
        // Anything that fed the vrf table may have named VRFs we did not
        // know, and the configuration AAA servers a step asks about.
        let mut learned = false;
        let found = vrfs_found(&run.results);
        let known = facts.contexts.get("vrf").cloned().unwrap_or_default();
        if !found.is_empty() && found != known {
            run.log.push(format!("VRFs found: {}", found.join(", ")));
            facts.contexts.insert("vrf".into(), found);
            facts.caps.insert("vrf".into());
            learned = true;
        }
        for (kind, servers) in servers_found(&run.results) {
            // Only where the catalog has a step to ask about each.
            let asked = catalog
                .commands
                .iter()
                .any(|c| c.foreach.as_deref() == Some(kind.as_str()));
            if asked && facts.contexts.get(&kind) != Some(&servers) {
                run.log.push(format!(
                    "{} found: {}",
                    kind.replace('_', " "),
                    servers.join(", ")
                ));
                facts.contexts.insert(kind, servers);
                learned = true;
            }
        }
        for (kind, (names, left_out)) in listed_found(catalog, &run.results) {
            if facts.contexts.get(&kind) != Some(&names) {
                run.log
                    .push(format!("{kind} names listed: {}", names.join(", ")));
                if left_out > 0 {
                    run.log.push(format!(
                        "the device listed {left_out} more {kind} names than the {MAX_LISTED} that are asked about one by one; those were left out"
                    ));
                }
                facts.contexts.insert(kind, names);
                learned = true;
            }
        }
        if !learned {
            break;
        }
        if let Some(p0) = &mut run.plan {
            let again = plan(catalog, &facts);
            p0.steps = again.steps;
            p0.skipped = again.skipped;
        }
    }
    run.role = facts.role.clone();
    run.caps = facts.caps.iter().cloned().collect();
    let _ = conn.close(&session).await;
}

/// Whether the device's time (`RunOptions::device_budget`) is spent. When
/// it is, the device ends with failure `budget` and the log says what was
/// not done: `before` names it.
fn out_of_time(
    deadline: Option<tokio::time::Instant>,
    options: &RunOptions,
    before: &str,
    run: &mut DeviceRun,
) -> bool {
    let Some(deadline) = deadline else {
        return false;
    };
    if tokio::time::Instant::now() < deadline {
        return false;
    }
    run.failure = Some("budget".into());
    run.log.push(format!(
        "out of time after {} s, before {before}; what was read before it is kept",
        options.device_budget.map_or(0, |b| b.as_secs())
    ));
    true
}

/// Dial the device's login port until it answers, up to
/// `RunOptions::retries` more times, 2 s, 4 s and 6 s apart. Only the port is
/// dialled, so nothing of a login has been sent when a dial is repeated.
/// A port that refused, or answered, goes on to the session as before. One
/// that never answered ends the device with `no_answer`, unless telnet may
/// still be tried after SSH, which the session then does as it always has.
/// A name no address was found for ends it at once with `name_unknown`.
async fn wait_for_the_port(
    target: &Target,
    options: &RunOptions,
    deadline: Option<tokio::time::Instant>,
    run: &mut DeviceRun,
    sink: &dyn RunSink,
) -> Result<(), String> {
    let port = if target.transport == Transport::Telnet {
        telnet_port(target)
    } else {
        target.port
    };
    let tries = options.retries + 1;
    let mut attempt = 0u32;
    loop {
        let why = match (options.dial)(
            target.host.clone(),
            port,
            Duration::from_millis(options.connect_ms),
        )
        .await
        {
            Dialled::Answered | Dialled::Refused => {
                if attempt > 0 {
                    run.log.push(format!(
                        "port {port} answered on try {} of {tries}",
                        attempt + 1
                    ));
                }
                return Ok(());
            }
            Dialled::Unknown(why) => {
                run.log
                    .push(format!("no address was found for its name ({why})"));
                return Err(crate::failure::NAME_UNKNOWN.into());
            }
            Dialled::Silent(why) => why,
        };
        if attempt >= options.retries {
            let telnet_next = target.transport == Transport::SshThenTelnet;
            if !telnet_next {
                run.log.push("no login was sent to it on that port".into());
            }
            run.log.push(format!(
                "nothing answered on port {port} in {tries} tries ({why})"
            ));
            if telnet_next {
                return Ok(());
            }
            return Err(crate::failure::NO_ANSWER.into());
        }
        attempt += 1;
        let wait = Duration::from_secs(2 * u64::from(attempt));
        // A wait that would outlast the device's time is not begun.
        if deadline.is_some_and(|d| tokio::time::Instant::now() + wait >= d) {
            run.log.push(format!(
                "out of time after {} s, before its port was dialled again; no login was sent to it",
                options.device_budget.map_or(0, |b| b.as_secs())
            ));
            return Err("budget".into());
        }
        run.log.push(format!(
            "nothing answered on port {port} ({why}); trying again in {} s, try {} of {tries}",
            wait.as_secs(),
            attempt + 1
        ));
        sink.event(RunEvent::Retrying { attempt });
        tokio::time::sleep(wait).await;
    }
}

/// Record the key the device presented; first sight only when Corelens had none.
fn note_host_key(run: &mut DeviceRun, target: &Target, opened: &Reply) {
    if let Some(k) = opened.extra.get("jump_host_key").and_then(Value::as_str) {
        if run.jump_host_key.is_none() {
            run.jump_host_key_first_seen = target
                .via
                .first()
                .is_some_and(|j| j.known_host_key.is_none());
        }
        run.jump_host_key = Some(k.to_string());
    }
    if let Some(via) = opened.extra.get("via").and_then(Value::as_array) {
        run.reached_via = via
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
        // Through a jump server's tunnel alone, the device's own key was
        // checked here and is remembered as a direct session's is; after a
        // device typed on, it was checked by that device's own client and
        // there is none of it here.
        if !target.via.iter().all(ViaHop::is_jump_server) {
            return;
        }
    } else {
        run.reached_via.clear();
    }
    if let Some(k) = opened.extra.get("host_key").and_then(Value::as_str) {
        if run.host_key.is_none() {
            run.host_key_first_seen = target.known_host_key.is_none();
        }
        run.host_key = Some(k.to_string());
    }
}

/// What the log says of a reply whose parser has met no capture yet: a
/// run that keeps its replies holds the capture that can verify it, and
/// does not ask for one to be kept.
fn answered_unverified(cmd: &str, keeps_capture: bool) -> String {
    if keeps_capture {
        format!("{cmd}: answered; its reply is in this run's capture, which is what can verify its parser")
    } else {
        format!("{cmd}: answered; unverified until a capture is kept")
    }
}

/// Whether a command that timed out on a session still open is asked
/// again: while `RunOptions::session_retries` allows, after the wait of
/// `pace::backoff`, and never past the device's time. The log says which.
async fn another_try(
    cmd: &str,
    key: &str,
    timed_out: &mut BTreeMap<String, u32>,
    options: &RunOptions,
    deadline: Option<tokio::time::Instant>,
    run: &mut DeviceRun,
) -> bool {
    let n = timed_out.entry(key.to_string()).or_insert(0);
    if *n >= options.session_retries {
        return false;
    }
    let wait = crate::pace::backoff(*n + 1);
    if deadline.is_some_and(|d| tokio::time::Instant::now() + wait >= d) {
        run.log.push(format!(
            "`{cmd}` timed out; the device's time would be spent before it could be asked again"
        ));
        return false;
    }
    *n += 1;
    run.log.push(format!(
        "`{cmd}` timed out; asking it again in {} s, try {} of {}",
        wait.as_secs(),
        *n + 1,
        options.session_retries + 1
    ));
    tokio::time::sleep(wait).await;
    true
}

fn step_key(s: &Step) -> String {
    format!("{}\u{0}{}", s.id, s.cmd)
}

/// The session opened to find out what a device is: no catalog's, and
/// with the `banner` of every catalog as `banners`. A device that asks a
/// notice's question at its login, or in its shell before its prompt, is
/// answered there as its own catalog's session would answer it; given no
/// answer it refused this session, so its own was never opened and each
/// other saved login was offered to it in turn.
///
/// With them goes the `login` of every catalog as `logins`: the questions
/// of a device that asks for the user name and the password again in its
/// shell. Left at its first question, such a device drew no prompt and
/// was never identified unless the person had named what it was.
pub(crate) fn fingerprint_spec(catalogs: &[Catalog]) -> Value {
    let mut banners: Vec<Value> = Vec::new();
    let mut logins: Vec<Value> = Vec::new();
    for catalog in catalogs {
        let own = std::iter::once(&catalog.session);
        let variants = catalog.session.variants.iter().map(|v| &*v.session);
        for session in own.chain(variants) {
            let login = session
                .rest
                .get("login")
                .and_then(|l| serde_json::to_value(l).ok());
            let asked = |key: &str| {
                login
                    .as_ref()
                    .and_then(|l| l.get(key))
                    .and_then(Value::as_str)
                    .filter(|q| !q.trim().is_empty())
            };
            if let (Some(user), Some(password)) =
                (asked("username_prompt"), asked("password_prompt"))
            {
                let login = serde_json::json!({
                    "username_prompt": user,
                    "password_prompt": password,
                });
                if !logins.contains(&login) {
                    logins.push(login);
                }
            }
            let banner = session
                .rest
                .get("banner")
                .and_then(|b| serde_json::to_value(b).ok())
                .filter(|b| b.get("prompt").and_then(Value::as_str).is_some());
            if let Some(banner) = banner {
                let notice = serde_json::json!({
                    "prompt": banner["prompt"],
                    "answer": banner.get("answer").and_then(Value::as_str).unwrap_or(""),
                });
                if !banners.contains(&notice) {
                    banners.push(notice);
                }
            }
        }
    }
    serde_json::json!({ "banners": banners, "logins": logins })
}

pub(crate) async fn fingerprint<S: CollectorSession>(
    conn: &mut S,
    catalogs: &[Catalog],
    target: &Target,
    auth: &Auth,
    options: &RunOptions,
    deadline: Option<tokio::time::Instant>,
    run: &mut DeviceRun,
) -> Result<Option<Identified>, String> {
    let session = format!("fp-{}", target.host);
    // A login with no time left to use it is not sent: behind a push
    // factor it would ask a person for nothing.
    if out_of_time(deadline, options, "it was logged in to", run) {
        return Err("budget".into());
    }
    let opened = open_retrying(
        conn,
        &session,
        target,
        "generic",
        auth,
        &fingerprint_spec(catalogs),
        options,
        target.known_host_key.as_deref(),
        deadline,
        run,
    )
    .await
    .map_err(|e| {
        run.log.push(e.to_string());
        ENGINE_FAILED.to_string()
    })?;
    if opened.status != "ok" {
        let failure = crate::failure::of_open(&opened);
        run.log.push(opened.error.unwrap_or_default());
        return Err(failure);
    }
    run.logged_in = true;
    note_host_key(run, target, &opened);
    run.prompt = opened
        .extra
        .get("prompt")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut found = None;
    for probe in probes(catalogs) {
        if out_of_time(deadline, options, &format!("`{probe}`"), run) {
            let _ = conn.close(&session).await;
            return Err("budget".into());
        }
        let reply = match guarded_run(conn, &session, &probe, "none", &[], options.probe_ms).await {
            Ok(r) => r,
            Err(e) => {
                run.log.push(e.to_string());
                if !matches!(e, SessionError::Timeout(_) | SessionError::Closed) {
                    let _ = conn.close(&session).await;
                }
                return Err(ENGINE_FAILED.into());
            }
        };
        run.log
            .push(format!("fingerprint {probe}: {}", reply.status));
        if reply.status != "ok" || is_refusal(&reply.raw) {
            continue;
        }
        if let Some(id) = identify(catalogs, &probe, &reply.raw) {
            found = Some(id);
            break;
        }
    }
    let _ = conn.close(&session).await;
    Ok(found)
}

#[allow(clippy::too_many_arguments)] // the run's state, threaded through one loop
async fn run_steps<S: CollectorSession>(
    conn: &mut S,
    session: &str,
    catalog: &Catalog,
    steps: &[Step],
    run: &mut DeviceRun,
    ran: &mut BTreeSet<String>,
    sink: &dyn RunSink,
    options: &RunOptions,
    deadline: Option<tokio::time::Instant>,
    timed_out: &mut BTreeMap<String, u32>,
    spacing: &mut crate::pace::CommandSpacing,
) -> Result<(), SessionError> {
    let has_contexts = catalog.session.contexts.is_some() && !run.contexts.is_empty();
    let mut current: Option<String> = None; // None = system
    for step in steps {
        // Out of time: nothing more is asked, and what was read stands.
        if out_of_time(deadline, options, &format!("`{}`", step.cmd), run) {
            break;
        }
        // Where this step runs: a named VDOM/context/vsys, the global scope, or the system prompt.
        let wanted: Option<String> = match (&step.context, &step.scope) {
            (Some((kind, name)), _)
                if kind != "vrf" && kind != "instance" && !is_item_kind(kind) =>
            {
                Some(name.clone())
            }
            (_, Some(scope)) if scope == "global" && has_contexts => Some("global".into()),
            _ => None,
        };
        if wanted != current {
            if has_contexts || wanted.is_none() {
                let kind = run.context_kind.clone().unwrap_or_else(|| "context".into());
                let r = conn.switch(session, &kind, wanted.as_deref()).await?;
                if r.status != "ok" {
                    run.log.push(format!(
                        "could not enter {}: {}",
                        wanted.clone().unwrap_or_else(|| "system".into()),
                        r.error.unwrap_or_default()
                    ));
                    ran.insert(step_key(step));
                    let sr = StepResult {
                        step: step.clone(),
                        outcome: CommandOutcome {
                            status: "unsupported".into(),
                            error: Some("context not entered".into()),
                            ..Default::default()
                        },
                    };
                    sink.event(RunEvent::Step(&sr));
                    run.results.push(sr);
                    continue;
                }
            }
            current = wanted;
        }
        // Refused last time on this host: not asked, and said so. A step
        // asked once for each name the device listed is refused by name:
        // one name's refusal is not the others', and the device offered
        // every one of them itself, so those are asked.
        let per_listed_name = step
            .context
            .as_ref()
            .is_some_and(|(kind, _)| is_listed_kind(kind));
        if !per_listed_name
            && options
                .known_unsupported
                .get(&run.host)
                .map(|s| s.contains(&step.id))
                .unwrap_or(false)
        {
            ran.insert(step_key(step));
            run.log.push(format!(
                "{}: refused on the last run, not asked again",
                step.cmd
            ));
            let sr = StepResult {
                step: step.clone(),
                outcome: CommandOutcome {
                    status: "skipped".into(),
                    error: Some("refused on the last run; not asked again".into()),
                    ..Default::default()
                },
            };
            sink.event(RunEvent::Step(&sr));
            run.results.push(sr);
            continue;
        }
        let also: Vec<String> = catalog
            .commands
            .iter()
            .find(|c| c.id == step.id)
            .map(|c| c.also.clone())
            .unwrap_or_default();
        let parser = session_parser(step, options);
        let key = step_key(step);
        // Asked again after it timed out: that try gives way to this one.
        if timed_out.contains_key(&key) {
            run.results
                .retain(|r| !(r.outcome.status == "timeout" && step_key(&r.step) == key));
        }
        let reply = loop {
            spacing.before_command().await;
            let reply = guarded_run(
                conn,
                session,
                &step.cmd,
                &parser,
                &also,
                u64::from(step.timeout) * 1000,
            )
            .await?;
            // Timed out on a session the engine kept: asked again on it,
            // where the run's retries allow.
            if reply.status != "timeout" || session_went(&reply) {
                break reply;
            }
            note_reply(run, &step.cmd, &reply);
            if !another_try(&step.cmd, &key, timed_out, options, deadline, run).await {
                break reply;
            }
        };
        // A timed-out command took the SSH session with it (unless the
        // engine found it still answering), as does a connection found
        // dead; what was collected before it stands, and nothing after it
        // is asked.
        let gone = session_went(&reply);
        if reply.status != "timeout" || gone {
            note_reply(run, &step.cmd, &reply);
        }
        let mut outcome: CommandOutcome = reply.into();
        if gone {
            // A step that timed out and may be tried again is left
            // unasked, so the session opened again asks it first.
            let retry = outcome.status == "timeout" && {
                let n = timed_out.entry(key.clone()).or_insert(0);
                let more = *n < options.session_retries;
                if more {
                    *n += 1;
                }
                more
            };
            if !retry {
                ran.insert(key);
            }
            let sr = StepResult {
                step: step.clone(),
                outcome,
            };
            sink.event(RunEvent::Step(&sr));
            run.results.push(sr);
            return Err(SessionError::SessionGone);
        }
        settle(&mut outcome, step, &also, options);
        // A reply that read to nothing — refused, or not the form its
        // reader knows — is asked again in the command's other form, read by
        // the same parser. The step then names the form that answered. One
        // that timed out (on a session that was kept) never came, and is
        // not asked again in any form.
        let mut step = step.clone();
        if let Some(alt) = fallback_of(catalog, &step)
            .filter(|_| outcome.rows.is_empty() && outcome.status != "timeout")
        {
            spacing.before_command().await;
            let reply = guarded_run(
                conn,
                session,
                &alt,
                &parser,
                &also,
                u64::from(step.timeout) * 1000,
            )
            .await?;
            let gone = session_went(&reply);
            note_reply(run, &alt, &reply);
            let mut second: CommandOutcome = reply.into();
            let alt_step = Step {
                cmd: alt.clone(),
                ..step.clone()
            };
            if gone {
                ran.insert(step_key(&step));
                let sr = StepResult {
                    step: alt_step,
                    outcome: second,
                };
                sink.event(RunEvent::Step(&sr));
                run.results.push(sr);
                return Err(SessionError::SessionGone);
            }
            settle(&mut second, &alt_step, &also, options);
            if !second.rows.is_empty() || outcome.status != "ok" {
                run.log
                    .push(format!("{}: read nothing; asked `{alt}` instead", step.cmd));
                ran.insert(step_key(&step));
                outcome = second;
                step = alt_step;
            }
        }
        let step = &step;
        if step.parser == "raw" || step.feeds.iter().any(|t| t == "raw_config") {
            outcome.raw = scrub(&outcome.raw);
        }
        if step.verified == Verified::Unverified && outcome.status == "ok" {
            run.log
                .push(answered_unverified(&step.cmd, options.keeps_capture));
        }
        ran.insert(step_key(step));
        let sr = StepResult {
            step: step.clone(),
            outcome,
        };
        sink.event(RunEvent::Step(&sr));
        run.results.push(sr);
    }
    if current.is_some() && has_contexts {
        let kind = run.context_kind.clone().unwrap_or_else(|| "context".into());
        let _ = conn.switch(session, &kind, None).await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The session opened to find out what a device is is handed the
    /// banner of every catalog that has one, each once: the notice
    /// accepted at an SSH login, the key pressed at a shell's banner, and
    /// the banner any key passes. With them it is handed the questions of
    /// every catalog's login in the shell, and nothing else of any
    /// catalog's session.
    #[test]
    fn the_fingerprint_session_is_handed_every_catalog_s_banner() {
        let dir =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog");
        let catalogs = corelens_catalog::load_dir(&dir).unwrap();
        let spec = fingerprint_spec(&catalogs);
        let banners = spec["banners"].as_array().expect("a list");
        for notice in [
            json!({"prompt": "Do you accept", "answer": "yes"}),
            json!({"prompt": "(Press 'a' to accept):", "answer": "a"}),
            json!({"prompt": "any key to continue", "answer": ""}),
        ] {
            assert_eq!(
                banners.iter().filter(|b| **b == notice).count(),
                1,
                "{notice} in {banners:?}"
            );
        }
        assert_eq!(
            spec["logins"],
            json!([{"username_prompt": "User:", "password_prompt": "ssword"}]),
            "{spec}"
        );
        assert_eq!(spec.as_object().map(|o| o.len()), Some(2), "{spec}");
        assert_eq!(fingerprint_spec(&[]), json!({"banners": [], "logins": []}));
    }

    /// What a device listed is asked about only by names that are one
    /// plain word, once each, from the command the catalog names and no
    /// other, and no more of them than the limit.
    #[test]
    fn listed_names_are_plain_words_from_the_named_command_and_bounded() {
        const C: &str = r#"
vendor: Test
os: test_os
name: Test OS
phase: 1
session: {}
commands:
  - { id: nics, cmd: get hardware nic, gate: always, parser: none, feeds: [interface], verified: docs }
  - { id: ports, cmd: get system interface physical, gate: always, parser: none, feeds: [interface], verified: docs }
  - { id: nic, cmd: 'get hardware nic {nic}', gate: always, foreach: nic, names_from: nics, parser: none, feeds: [interface], verified: docs }
"#;
        let catalog = corelens_catalog::load_str(C).unwrap();
        let step = |id: &str| {
            plan(&catalog, &Facts::default())
                .steps
                .into_iter()
                .find(|s| s.id == id)
                .unwrap()
        };
        let answered = |id: &str, status: &str, rows: Vec<Value>| StepResult {
            step: step(id),
            outcome: CommandOutcome {
                status: status.into(),
                rows,
                ..Default::default()
            },
        };
        let results = vec![
            answered(
                "nics",
                "ok",
                vec![
                    json!({"name": "wan1"}),
                    json!({"name": "internal1"}),
                    json!({"name": "wan1"}),
                    json!({"name": "wan2; execute reboot"}),
                    json!({"name": "a b"}),
                    json!({"name": "-h"}),
                    json!({"name": "x | grep y"}),
                    json!({"name": ""}),
                    json!({"other": "dmz"}),
                    json!({"name": "npu0_vlink0"}),
                ],
            ),
            // Another command's interfaces are not the list.
            answered("ports", "ok", vec![json!({"name": "modem"})]),
        ];
        let found = listed_found(&catalog, &results);
        assert_eq!(
            found.get("nic"),
            Some(&(
                vec![
                    "wan1".to_string(),
                    "internal1".to_string(),
                    "npu0_vlink0".to_string()
                ],
                0
            ))
        );
        // A list that was refused names nothing.
        let refused = vec![answered(
            "nics",
            "unsupported",
            vec![json!({"name": "wan1"})],
        )];
        assert!(listed_found(&catalog, &refused).is_empty());
        // A list longer than the limit is cut, and how much was cut is known.
        let long: Vec<Value> = (0..MAX_LISTED + 5)
            .map(|i| json!({"name": format!("port{i}")}))
            .collect();
        let (names, left_out) = listed_found(&catalog, &[answered("nics", "ok", long)])
            .remove("nic")
            .unwrap();
        assert_eq!((names.len(), left_out), (MAX_LISTED, 5));
        assert_eq!(names[0], "port0");
    }

    fn reply(status: &str, extra: Value) -> Reply {
        Reply {
            id: Value::Null,
            status: status.into(),
            extra: serde_json::from_value(extra).unwrap(),
            ..Default::default()
        }
    }

    /// An opening step the device refused is in the log with its words,
    /// and paging seen while the session opened is said; a session that
    /// did not open says neither.
    #[test]
    fn what_the_device_refused_as_it_opened_is_logged() {
        let mut run = DeviceRun::default();
        let opened = reply(
            "ok",
            json!({"steps_refused": [{"step": "terminal length 0", "reply": "Command authorization failed."}], "paged": true}),
        );
        note_opening(&opened, &mut run);
        assert_eq!(
            run.log,
            [
                "the device refused `terminal length 0` as the session opened (Command authorization failed.); the session goes on, and a reply that pages is read page by page".to_string(),
                format!("opening: {PAGING_STILL_ON}"),
            ]
        );
        let mut none = DeviceRun::default();
        note_opening(
            &reply(
                "auth",
                json!({"steps_refused": [{"step": "x", "reply": "y"}]}),
            ),
            &mut none,
        );
        assert!(none.log.is_empty(), "{:?}", none.log);
    }

    /// Paging that stayed on is said once a device however many replies
    /// page; a stall is said in one line without the reply's end.
    #[test]
    fn paging_is_said_once_and_a_stall_without_its_tail() {
        let mut run = DeviceRun::default();
        let paged = reply("ok", json!({"paged": true}));
        note_reply(&mut run, "show interfaces status", &paged);
        note_reply(&mut run, "show vlan brief", &paged);
        assert_eq!(
            run.log,
            [format!("`show interfaces status`: {PAGING_STILL_ON}")]
        );
        let stalled = reply(
            "timeout",
            json!({"stall": {"phase": "prompt", "bytes": 812, "quiet_ms": 60000, "tail": "Gi1/0/1 up"}}),
        );
        note_reply(&mut run, "show ip ospf interface brief", &stalled);
        assert_eq!(
            run.log.last().map(String::as_str),
            Some("`show ip ospf interface brief`: waited for the prompt; 812 bytes arrived, then nothing for 60000 ms")
        );
        let outcome: CommandOutcome = stalled.into();
        assert_eq!(
            outcome.stall,
            Some(Stall {
                phase: "prompt".into(),
                bytes: 812,
                quiet_ms: 60000,
                tail: "Gi1/0/1 up".into()
            })
        );
    }

    /// A timeout and a connection the engine found closed take the session
    /// with them; any other error does not.
    #[test]
    fn a_timeout_and_a_closed_connection_take_the_session() {
        assert!(session_went(&reply("timeout", json!({}))));
        assert!(session_went(&reply(
            "error",
            json!({"session_closed": true})
        )));
        assert!(!session_went(&reply("error", json!({}))));
        assert!(!session_went(&reply("ok", json!({}))));
    }

    /// A timeout after which the engine found the session still answering
    /// (a line end brought its prompt back, twice, with nothing between)
    /// leaves the session open: the command timed out, the session stays.
    #[test]
    fn a_timeout_with_the_session_kept_does_not_take_it() {
        let kept = reply("timeout", json!({"session_kept": true}));
        assert!(!session_went(&kept));
        let mut run = DeviceRun::default();
        note_reply(&mut run, "show ip ospf interface brief", &kept);
        assert_eq!(
            run.log,
            ["`show ip ospf interface brief`: timed out, but its prompt came back after a line end, so the session was kept"]
        );
        assert!(session_went(&reply(
            "timeout",
            json!({"session_kept": false})
        )));
    }

    /// A prompt that changed under a command is said in the log, with the
    /// prompt replies are read to from then on.
    #[test]
    fn a_prompt_that_changed_is_said() {
        let mut run = DeviceRun::default();
        note_reply(
            &mut run,
            "show version",
            &reply(
                "ok",
                json!({"prompt_changed": [{"from": "edge-9#", "to": "edge-10#"}]}),
            ),
        );
        assert_eq!(
            run.log,
            ["`show version`: the prompt changed from `edge-9#` to `edge-10#`; replies are read to the new one"]
        );
    }

    /// A reply still arriving when the command's overall limit ran out is
    /// said as that, not as a silence.
    #[test]
    fn a_stall_at_the_overall_limit_is_said_as_one() {
        let stall = Stall {
            phase: "overall".into(),
            bytes: 40_000,
            quiet_ms: 4_000,
            tail: String::new(),
        };
        assert_eq!(
            stall.summary(),
            "the reply was still arriving when the command's overall limit ran out; 40000 bytes arrived, the last of them 4000 ms before the limit"
        );
    }
    /// A command with no capture behind its parser says so; in a run that
    /// keeps its replies, it says the reply is in that capture and does
    /// not ask for one to be kept.
    #[test]
    fn a_run_that_keeps_its_capture_does_not_ask_for_one() {
        assert_eq!(
            answered_unverified("get system arp", false),
            "get system arp: answered; unverified until a capture is kept"
        );
        let kept = answered_unverified("get system arp", true);
        assert!(kept.contains("in this run's capture"), "{kept}");
        assert!(!kept.contains("until a capture is kept"), "{kept}");
    }
}
