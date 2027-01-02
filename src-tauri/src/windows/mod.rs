//! Windows servers: signed in to over SSH, read freely, changed only
//! through the approval card.
//!
//! A server is any device of the project. It is signed in to with the
//! login saved on that device, or else with one saved in the vault for
//! Windows servers: the only one there is, or the one the engineer named.
//! No login is ever tried after another, and one a server refused is not
//! offered to it again until it is saved anew: a password tried against a
//! domain that does not know it counts towards locking the account. The
//! logins of network devices are never offered.
//!
//! A server is reached through its own OpenSSH service, on port 22 or
//! the port the device keeps in the project, its host key checked against
//! the keys the project keeps before the login is sent. A Windows login
//! often opens a whole domain, so a machine met for the first time is sent
//! none: its key waits until the engineer approves it in the window
//! ([`cleared`]), and a server that later shows another is not signed in
//! to. Each command
//! is run by a PowerShell started for it ([`session`]).

#[cfg(test)]
pub(crate) mod fake;
pub mod reads;
mod script;
pub(crate) mod session;
#[cfg(test)]
mod transport_tests;
pub(crate) mod way;
#[cfg(test)]
mod winrm_tests;

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;
use session::{Ended, Failed, Output, Session, Stop, Stopper};
use way::{Link, Over, Way};

use crate::commands::AppState;
use crate::mcp::{self, from_chat, project, tools, Host, Raw};
use crate::vault_commands::WindowsLogin;

/// How long one read may take on a server.
const READ: Duration = Duration::from_secs(90);

/// The tools here.
pub const READ_TOOL: &str = "run_windows_read";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadArgs {
    target: String,
    command: String,
    login: Option<String>,
}

/// A server a call names: where it is, the port its SSH service answers
/// on, and the id of the login for it.
pub(crate) struct Server {
    pub name: String,
    pub address: String,
    pub port: u16,
    /// How it is reached, by the person's choice for this server.
    pub over: Over,
    pub login: String,
    /// The login is the device's own, which the engineer put on it.
    pub own_login: bool,
}

/// Where the tests' own server listens, for one test's application
/// state. The application has no such thing: it dials the port the
/// device keeps, or 22.
#[cfg(test)]
pub(crate) mod seam {
    use std::collections::HashMap;
    use std::sync::Mutex;

    static DIAL: Mutex<Option<HashMap<usize, u16>>> = Mutex::new(None);

    fn key(state: &crate::commands::AppState) -> usize {
        std::ptr::from_ref(state) as usize
    }

    /// For `state`, which must stay where it is from here on.
    pub(crate) fn set(state: &crate::commands::AppState, port: u16) {
        DIAL.lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(key(state), port);
    }

    /// As [`set`], `state`'s engineer having approved `server`: its key kept
    /// as the window keeps it.
    pub(crate) fn arrive(state: &crate::commands::AppState, server: &super::fake::Fake) {
        set(state, server.port);
        crate::api_certificates::approve_for_tests(
            state,
            "p1",
            "127.0.0.1",
            server.port,
            &server.fingerprint,
        );
    }

    pub(super) fn of(state: &crate::commands::AppState) -> Option<u16> {
        DIAL.lock().unwrap().as_ref()?.get(&key(state)).copied()
    }
}

impl Server {
    pub(crate) fn way(&self) -> Way {
        Way {
            over: self.over,
            port: self.port,
        }
    }
}

/// The port a server is dialled on over SSH.
fn dialled(_state: &AppState, server: &Server) -> u16 {
    #[cfg(test)]
    if let Some(port) = seam::of(_state) {
        return port;
    }
    server.port
}

/// Which login a server is signed in to with: the one asked for by its
/// name or user name, else the device's own, else the only one saved for
/// Windows servers. Where there are several, the engineer says which:
/// nothing here tries them in turn.
fn choose(
    device: &str,
    own: Option<&str>,
    asked: Option<&str>,
    saved: &[WindowsLogin],
) -> Result<String, String> {
    let names = || {
        saved
            .iter()
            .map(|l| format!("{} ({})", l.label, l.username))
            .collect::<Vec<_>>()
            .join("; ")
    };
    if let Some(asked) = asked.map(str::trim).filter(|a| !a.is_empty()) {
        let hits: Vec<&WindowsLogin> = saved
            .iter()
            .filter(|l| {
                l.label.trim().eq_ignore_ascii_case(asked)
                    || l.username.trim().eq_ignore_ascii_case(asked)
            })
            .collect();
        return match hits.as_slice() {
            [one] => Ok(one.id.clone()),
            [] if saved.is_empty() => Err(NO_LOGIN.replace("{device}", device)),
            [] => Err(format!(
                "No login saved for Windows servers is called {asked:?}. Saved: {}.",
                names()
            )),
            _ => Err(format!(
                "More than one saved login matches {asked:?}. Saved: {}.",
                names()
            )),
        };
    }
    if let Some(own) = own {
        return Ok(own.to_string());
    }
    match saved {
        [one] => Ok(one.id.clone()),
        [] => Err(NO_LOGIN.replace("{device}", device)),
        _ => Err(format!(
            "Several logins are saved for Windows servers, and Corelens does not try them in turn: a wrong one counts towards locking the account. Ask the engineer which is for {device}, then call again with it as login. Saved: {}.",
            names()
        )),
    }
}

const NO_LOGIN: &str = "No Windows login is saved for {device}. The engineer adds one under Settings → Saved logins, for Windows server, or on the device itself in its inspector with This is a Windows server's login ticked, as DOMAIN\\name or name@domain. The logins of network devices are not offered to it.";

/// The server `target` names, held to the rules every login is held to
/// (the open project, an address something vouches for, the vault open).
pub(crate) fn server_for(
    host: &Host<'_>,
    project_id: &str,
    target: &str,
    login: Option<&str>,
) -> Result<Server, String> {
    server_of(host.state, project_id, target, login)
}

/// As [`server_for`], for the window's own use.
pub(crate) fn server_of(
    state: &AppState,
    project_id: &str,
    target: &str,
    login: Option<&str>,
) -> Result<Server, String> {
    let (device, address) = mcp::device_for(state, project_id, target)?;
    // The device's own login where it is one for a Windows server. Its
    // SSH login is never sent to it as a Windows login.
    let own = Some(device.field("sshCredentialId")).filter(|id| {
        !id.is_empty()
            && crate::vault_commands::credential_kind(state, id)
                .is_ok_and(|kind| kind == crate::vault_commands::WINDOWS)
    });
    let saved = crate::vault_commands::windows_logins(state, project_id)?;
    let chosen = choose(device.label(), own, login, &saved)?;
    let over = way::chosen(state, project_id, &address);
    Ok(Server {
        own_login: own == Some(chosen.as_str()),
        login: chosen,
        name: project::called(&device, &address),
        port: match over {
            Over::Ssh => crate::device_port::own(&device.data, crate::device_port::Over::Ssh)
                .filter(|p| *p != 0)
                .unwrap_or(22),
            Over::Https => corelens_winrm::HTTPS_PORT,
            Over::Http => corelens_winrm::HTTP_PORT,
        },
        over,
        address,
    })
}

/// The logins refused while the app has been open, each as its id and the
/// version of it that was refused. Not by server: a domain counts a wrong
/// password whichever server it was tried on.
type Refused = HashSet<(String, Vec<u8>)>;
static REFUSED: Mutex<Option<Refused>> = Mutex::new(None);

/// One sign-in at a time, so that a login one server is refusing is not
/// being sent to the next.
static SIGNING_IN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The login `server` is signed in to with, unless it was refused before:
/// one sign-in at a time is the caller's, by [`SIGNING_IN`].
fn login_for(
    state: &AppState,
    server: &Server,
) -> Result<(crate::vault_commands::OpenedLogin, (String, Vec<u8>)), String> {
    let login = crate::vault_commands::windows_credentials(state, &server.login)?;
    let this = (server.login.clone(), login.version.clone());
    let refused_before = REFUSED
        .lock()
        .map_err(|_| "The list of refused logins could not be read.")?
        .as_ref()
        .is_some_and(|r| r.contains(&this));
    if refused_before {
        return Err(format!(
            "This login was refused earlier, so it was not sent to {}: another try counts towards locking the account. The engineer saves it again with the right password first.",
            server.name
        ));
    }
    Ok((login, this))
}

/// Keeps a login a server refused, so that it is not sent again.
fn refused(this: (String, Vec<u8>)) {
    if let Ok(mut r) = REFUSED.lock() {
        r.get_or_insert_with(Default::default).insert(this);
    }
}

/// What a server's approval is kept under, beside its SSH host key: that
/// the machine with this key is a Windows server the Windows logins may be
/// sent to. A host key alone does not say so: a switch has one as well.
fn approval(address: &str) -> String {
    format!("{}{address}", crate::api_certificates::WINDOWS_PREFIX)
}

/// What the certificate approved for a server's WinRM is kept under.
fn certificate_of(address: &str) -> String {
    format!("{}{address}", crate::api_certificates::WINRM_PREFIX)
}

/// The host keys `server` may be signed in to with, or why it may not be.
///
/// A Windows login often opens a whole domain, so it goes only to a machine
/// the engineer has approved by its host key, or to one whose own saved
/// login it is and whose key is kept already. Anything else waits for them
/// in the window, and no login is sent. Nothing an assistant can call
/// approves one.
async fn cleared(
    state: &AppState,
    project_id: &str,
    server: &Server,
    port: u16,
) -> Result<std::sync::Arc<Mutex<corelens_discover::hostkeys::HostKeyStore>>, String> {
    let store = crate::discovery::load_host_keys(state)?;
    if let Ok(mut s) = store.lock() {
        s.only_approved();
    }
    if approved(&store, server, port) {
        return Ok(store);
    }
    let kept = store
        .lock()
        .ok()
        .and_then(|s| s.known(&server.address, port));
    let key = match kept {
        Some(key) => key,
        // Reached with no login at all, for the key it shows.
        None => {
            let met = Session::connect(
                &server.address,
                crate::device_port::ssh_options(port),
                "",
                "",
                std::sync::Arc::clone(&store),
            )
            .await;
            let shown = store
                .lock()
                .ok()
                .and_then(|mut s| s.take_unapproved().pop())
                .map(|(_, _, key)| key);
            match (shown, met) {
                (Some(key), _) => key,
                (None, Err(e)) => return Err(explain(server, port, &e)),
                (None, Ok(s)) => {
                    s.close().await;
                    return Err(format!("{}: its host key could not be read.", server.name));
                }
            }
        }
    };
    crate::api_certificates::wait_for_server(state, project_id, &server.address, port, &key);
    Err(not_approved(server, &key))
}

fn approved(
    store: &Mutex<corelens_discover::hostkeys::HostKeyStore>,
    server: &Server,
    port: u16,
) -> bool {
    store.lock().is_ok_and(|s| {
        s.known(&server.address, port).is_some_and(|key| {
            server.own_login || s.known(&approval(&server.address), port).as_ref() == Some(&key)
        })
    })
}

fn not_approved(server: &Server, key: &str) -> String {
    format!("{}: this machine has not been approved as a Windows server yet, so no login was sent. Its SSH host key is {key}. The engineer compares it with the server's own and approves it under Settings, Host keys.", server.name)
}

/// Whether a plan may name `server`: one not approved yet is refused when
/// the plan is made, not half way through it. Nothing is contacted.
///
/// Over WinRM the server is known by its certificate, checked each time and
/// refused before the login where neither this computer nor the person
/// accepts it, or by nothing over HTTP, which the person chose for it
/// knowing that.
pub(crate) fn approved_for_a_plan(state: &AppState, server: &Server) -> Result<(), String> {
    if server.over != Over::Ssh {
        return Ok(());
    }
    let store = crate::discovery::load_host_keys(state)?;
    if approved(&store, server, dialled(state, server)) {
        return Ok(());
    }
    Err(format!("{}: this machine has not been approved as a Windows server yet. Read it once with {READ_TOOL}: that sends no login, and puts its host key before the engineer, who approves it under Settings, Host keys. Then propose the plan again.", server.name))
}

/// Signs in to `server`, once.
pub(crate) async fn open(
    state: &AppState,
    project_id: &str,
    server: &Server,
    purpose: &str,
) -> Result<Link, String> {
    let _one = SIGNING_IN.lock().await;
    let (login, this) = login_for(state, server)?;
    if server.over != Over::Ssh {
        return winrm(state, project_id, server, purpose, &login, this)
            .await
            .map(|s| Link::WinRm(Box::new(s)));
    }
    let port = dialled(state, server);
    let store = cleared(state, project_id, server, port).await?;
    crate::vault_commands::note_use(
        state,
        Some(project_id),
        &server.login,
        &format!("{purpose} (over SSH)"),
        &crate::device_port::place(&server.address, port),
    );
    let opened = Session::connect(
        &server.address,
        crate::device_port::ssh_options(port),
        &login.username,
        &login.password,
        std::sync::Arc::clone(&store),
    )
    .await;
    if opened.as_ref().is_err_and(Failed::login_refused) {
        refused(this);
    }
    opened
        .map(|s| Link::Ssh(Box::new(s)))
        .map_err(|e| explain(server, port, &e))
}

/// Signs in to `server` over WinRM, once. Over HTTPS its certificate is
/// checked before the login is sent; one this computer does not accept
/// waits for the person in the window, and no login is sent until they
/// approve that very certificate. Nothing an assistant can call approves it.
async fn winrm(
    state: &AppState,
    project_id: &str,
    server: &Server,
    purpose: &str,
    login: &crate::vault_commands::OpenedLogin,
    this: (String, Vec<u8>),
) -> Result<corelens_winrm::Session, String> {
    // Nothing says who answers over HTTP, so only the login the person put
    // on this very server goes there: none that a tool or a plan names, and
    // none that is merely saved for Windows servers.
    if server.over == Over::Http && !server.own_login {
        return Err(format!("{}: {}", server.name, way::HTTP_OWN_LOGIN));
    }
    let approved = crate::discovery::load_host_keys(state)?
        .lock()
        .map_err(|_| "The approved certificates could not be read.")?
        .known(&certificate_of(&server.address), server.port);
    let (port, transport) = way::dial(state, server.over, approved.clone());
    crate::vault_commands::note_use(
        state,
        Some(project_id),
        &server.login,
        &format!("{purpose} ({})", server.over.said()),
        &crate::device_port::place(&server.address, port),
    );
    let opened = corelens_winrm::Session::connect(
        &server.address,
        port,
        &transport,
        &login.username,
        &login.password,
    )
    .await;
    opened.map_err(|e| {
        if let corelens_winrm::WinRmError::Certificate {
            why,
            shown: Some(certificate),
            ..
        } = &e
        {
            let fingerprint = corelens_winrm::fingerprint(certificate);
            if approved.is_some() {
                return way::certificate_changed(&server.name, why, &fingerprint);
            }
            crate::api_certificates::wait_for_winrm(
                state,
                project_id,
                &server.address,
                server.port,
                certificate,
            );
            return way::certificate_waits(&server.name, why, &fingerprint);
        }
        let failed = Failed::WinRm(e);
        if failed.login_refused() {
            refused(this);
        }
        explain(server, port, &failed)
    })
}

/// PowerShell on `server` for the person to type into, where the server is
/// reached over WinRM: signed in to as a read is, with the same login and
/// once.
pub(crate) async fn typed(
    state: &AppState,
    project_id: &str,
    server: &Server,
) -> Result<corelens_winrm::typed::Typed, String> {
    let session = {
        let _one = SIGNING_IN.lock().await;
        let (login, this) = login_for(state, server)?;
        let purpose = "Terminal session on a Windows server";
        winrm(state, project_id, server, purpose, &login, this).await?
    };
    let shell = session
        .shell()
        .await
        .map_err(|e| way::explain(&server.name, server.over, &e))?;
    let typed = corelens_winrm::typed::Typed::start(shell);
    if server.over == Over::Http {
        typed.say(way::HTTP_WARNING);
    }
    Ok(typed)
}

/// A session on `server` for the person to type into, in the terminal:
/// signed in to as a read is, with the same login and once, and given a
/// terminal of `cols` by `rows`.
pub(crate) async fn shell(
    state: &AppState,
    project_id: &str,
    server: &Server,
    cols: u32,
    rows: u32,
) -> Result<corelens_discover::ssh::Shell, String> {
    let _one = SIGNING_IN.lock().await;
    let (login, this) = login_for(state, server)?;
    let port = dialled(state, server);
    let store = cleared(state, project_id, server, port).await?;
    crate::vault_commands::note_use(
        state,
        Some(project_id),
        &server.login,
        "Terminal session on a Windows server (over SSH)",
        &crate::device_port::place(&server.address, port),
    );
    let credentials = corelens_discover::ssh::Credentials {
        username: login.username.clone(),
        password: corelens_discover::ssh::Secret::new(login.password.as_str()),
        enable_password: None,
    };
    let opened = corelens_discover::ssh::open_shell_first_accepted(
        &server.address,
        &[credentials],
        crate::device_port::ssh_options(port),
        std::sync::Arc::clone(&store),
        cols,
        rows,
        None,
    )
    .await;
    match opened {
        Ok((shell, _)) => Ok(shell),
        Err(e) => {
            let failed = Failed::Ssh(e);
            if failed.login_refused() {
                refused(this);
            }
            Err(explain(server, port, &failed))
        }
    }
}

/// What is said to an assistant about a server, said to the person at
/// the window instead: the assistant is told what the engineer can do,
/// and the person is the engineer.
const FOR_PERSON: [(&str, &str); 7] = [
    (
        "The engineer checks the login saved on the device: ",
        "Check the login saved on the device: ",
    ),
    (
        "The engineer saves it again with the right password first.",
        "Save it again with the right password first.",
    ),
    ("The engineer adds one under ", "Add one under "),
    (
        "The engineer compares it with the server's own and approves it under Settings, Host keys.",
        "Compare it with the server's own (on the server: ssh-keygen -lf C:\\ProgramData\\ssh\\ssh_host_ed25519_key.pub), approve it under Settings, Host keys, and connect again.",
    ),
    (
        way::COMPARE_CERTIFICATE,
        "Compare this fingerprint with the server's own, approve the certificate above or under Settings, Host keys, and connect again. How to use Corelens says how to read it on the server, under Windows servers: WinRM.",
    ),
    ("the engineer forgets the old one", "forget the old one"),
    (
        "Ask the engineer which is for ",
        "Save the right one on the device itself, in its inspector, with This is a Windows server's login ticked; that is the one used for ",
    ),
];

/// A refusal of this module in the words for the person at the window.
pub(crate) fn for_person(said: String) -> String {
    let mut said = FOR_PERSON
        .iter()
        .fold(said, |said, (from, to)| said.replace(from, to));
    // What only an assistant can do next.
    if let Some(at) = said.find(", then call again with it as login.") {
        said.replace_range(at..at + ", then call again with it as login.".len(), ".");
    }
    said
}

/// What a script's failure means where the server's execution policy
/// caused it, in plain words.
const POLICY_STOPPED: &str = "The server's PowerShell execution policy stopped a script file or a module from loading. Corelens starts PowerShell under the server's own policy and does not override it. On that server, Get-ExecutionPolicy -List shows which policy applies and where it is set; its administrator decides whether that module may load.";

/// What a server needs before it can be signed in to, said where nothing
/// answered there.
const NEEDS_SSH: &str = " A Windows server is reached through its own OpenSSH Server: the feature installed, the sshd service running, and port 22 open to this computer. How to use Corelens says how to switch it on, under Windows servers.";

/// Why a server could not be signed in to or asked, with what to do.
fn explain(server: &Server, port: u16, e: &Failed) -> String {
    let name = &server.name;
    match e {
        Failed::WinRm(e) => way::explain(name, server.over, e),
        Failed::Ssh(ssh) if e.login_refused() => {
            let _ = ssh;
            format!("{name}: the server refused this login. It was tried once and not again, so that the account is not locked. The engineer checks the login saved on the device: DOMAIN\\name or name@domain, and its password.")
        }
        // Nothing was refused: the password was never sent.
        Failed::Ssh(corelens_discover::ssh::SshError::NoPasswordLogin { offered, .. }) => {
            format!("{name}: this server does not accept a password login. Its SSH service offers {offered} only, so the password was not sent, and nothing was counted against the account. Corelens signs in to a Windows server with a password: on the server, PasswordAuthentication in sshd_config says whether one is taken.")
        }
        Failed::Ssh(ssh) => {
            let said = crate::mcp::show::explain(&server.address, port, ssh);
            if crate::mcp::show::nothing_answered(&said) {
                format!("{name}: {said}{NEEDS_SSH}")
            } else {
                format!("{name}: {said}")
            }
        }
        other => format!("{name}: {other}."),
    }
}

/// What is said where a script that was ended may still be running.
const LEFT_RUNNING: &str = " Corelens could not confirm that it ended on the server: it may still be running there. On the server, Get-Process powershell lists what is.";

/// What is said where the connection went under a script and it is now
/// known to be gone from the server, and where it is not.
const LOST_ENDED: &str = " Corelens signed in again and ended it there: it is no longer running on the server. What it had done by then stays done.";
const LOST_UNKNOWN: &str = " Corelens could not end it on the server or confirm that it ended: it may still be running there, or have run to its end. On the server, Get-Process powershell lists what is running; check what the command was to do before it is sent again.";

/// What is said of a script that ended by itself having written more
/// than is read.
const CUT: &str = "(The command ran to its end. It wrote more than Corelens reads, so only its beginning is here.)";

/// The first lines of what a command wrote, whole ones: the saved secrets
/// are taken out after this, and one cut in two would not be known.
fn beginning(text: &str) -> &str {
    let Some((end, _)) = text.char_indices().nth(4_000) else {
        return text;
    };
    let head = &text[..end];
    head.rfind('\n')
        .or_else(|| head.rfind(char::is_whitespace))
        .map_or("", |at| &head[..at])
}

/// What a command wrote, as the assistant is given it.
pub(crate) fn told(out: &Output, limit: Duration) -> Result<String, String> {
    let text = reads::without_secrets(&out.stdout);
    let text = text.trim_matches('\n').trim_end();
    let err = reads::without_secrets(&out.stderr);
    let err = err.trim();
    match (out.ended, out.code) {
        (Some(Ended::TooLong), _) => Err(format!(
            "The command was still running after {} seconds, so Corelens ended it on the server.{} What it had written:\n{text}",
            limit.as_secs(),
            if out.left_running { LEFT_RUNNING } else { "" }
        )),
        (Some(Ended::TooMuch), _) => Err(format!(
            "The command wrote more than Corelens reads, so it was ended.{} Ask for less: fewer rows with Select-Object -First, or fewer columns. Its beginning:\n{}",
            if out.left_running { LEFT_RUNNING } else { "" },
            beginning(text)
        )),
        (Some(Ended::Lost), _) => Err(format!(
            "The connection to the server was lost while the command was running, before it said how it ended.{} What it had written:\n{text}",
            if out.left_running { LOST_UNKNOWN } else { LOST_ENDED }
        )),
        (Some(Ended::Stopped), _) if !out.started && !out.left_running => {
            Err("The command was given up on before it was sent: nothing of it ran on the server.".into())
        }
        (Some(Ended::Stopped), _) => Err(format!(
            "The command was given up on while it was running, so Corelens ended it on the server.{} What it had written:\n{text}",
            if out.left_running { LEFT_RUNNING } else { "" }
        )),
        (None, Some(0)) if out.cut => Ok(format!(
            "{}\n{CUT}",
            beginning(text)
        )),
        (None, Some(0)) if text.is_empty() && err.is_empty() => {
            Ok("(the command ran and wrote nothing)".into())
        }
        (None, Some(0)) => Ok(text.to_string()),
        (None, code) => Err(format!(
            "The command failed{}: {}",
            code.map(|c| format!(" (code {c})")).unwrap_or_default(),
            [
                err,
                text,
                if out.stopped_by_execution_policy() {
                    POLICY_STOPPED
                } else {
                    ""
                }
            ]
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
        )),
    }
}

/// What is said where a server is no longer reached the way a plan was
/// approved for.
fn another_way(server: &Server, approved: Way) -> String {
    if server.over != approved.over {
        return format!(
            "{}: nothing was sent. The plan was approved for another way of reaching the server ({}), and it is now set to be reached {}. Propose the plan again and approve the new card.",
            server.name,
            approved.over.name(),
            server.over.said()
        );
    }
    let approved = approved.port;
    format!(
        "{}: nothing was sent. The plan was approved for this server's SSH port {approved}, and the device now keeps port {}. Propose the plan again and approve the new card.",
        server.name, server.port
    )
}

/// Runs one line of an approved plan on a server, with the secrets it
/// reads beside it. The caller holds it to what was approved; `approved`
/// is how the approval's card said the server is reached, and the line goes
/// that way or is not sent.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn change(
    host: &Host<'_>,
    project_id: &str,
    device: &str,
    login: Option<&str>,
    approved: Way,
    line: &str,
    secrets: Vec<(String, zeroize::Zeroizing<String>)>,
    limit: Duration,
    reached: &mut (dyn FnMut(bool) + Send),
) -> Result<String, String> {
    crate::policy::permit_changes()?;
    crate::licence::permit(host.state, crate::licence::Action::Change)?;
    let server = server_for(host, project_id, device, login)?;
    if server.way() != approved {
        return Err(another_way(&server, approved));
    }
    let s = open(host.state, project_id, &server, "Approved plan").await?;
    // Signed in: from here the line may run, and that is kept before it
    // is sent.
    reached(true);
    for (_, value) in &secrets {
        crate::applog::remember_secret(value);
    }
    let secrets: Vec<session::Secret> = secrets
        .into_iter()
        .map(|(name, value)| session::Secret { name, value })
        .collect();
    let out = carried(s, line.to_string(), secrets, limit).await;
    let port = dialled(host.state, &server);
    // Refused before it was sent, or ended by PowerShell itself (its exit
    // status came) without the script having started: nothing of the line
    // was run after all. Anything less sure is not said to be so: a
    // script given up on, or lost with its connection, may have run.
    let never_ran = match &out {
        Err(
            Failed::Script(_)
            | Failed::Shell(_)
            | Failed::NotReady(_)
            | Failed::WinRm(corelens_winrm::WinRmError::Script(_)),
        ) => true,
        Ok(out) => !out.started && out.ended.is_none() && out.code.is_some(),
        Err(_) => false,
    };
    if never_ran {
        reached(false);
    }
    let out = out.map_err(|e| explain(&server, port, &e))?;
    told(&out, limit)
}

/// The scripts running on servers now, each with the way to give it up.
static CARRIED: Mutex<Vec<(u64, std::sync::Arc<Stopper>, Whose)>> = Mutex::new(Vec::new());

/// Whose a running script is. The application's are all its own; a
/// test's are those begun on its own thread, so that one test giving up
/// "every" script leaves another test's alone.
type Whose = u64;

#[cfg(not(test))]
fn whose() -> Whose {
    0
}

#[cfg(test)]
fn whose() -> Whose {
    thread_local! {
        static MINE: u64 = NEXT_CARRIED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    MINE.with(|mine| *mine)
}
static NEXT_CARRIED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Takes a script off the list of those running when its task ends,
/// however it ends.
struct Listed(u64);

impl Drop for Listed {
    fn drop(&mut self) {
        if let Ok(mut all) = CARRIED.lock() {
            all.retain(|(id, _, _)| *id != self.0);
        }
    }
}

/// Gives a script up when whoever waited for it stops waiting before it
/// has ended: the chat's Stop drops the turn that asked for it.
struct Waited(Option<std::sync::Arc<Stopper>>);

impl Drop for Waited {
    fn drop(&mut self) {
        if let Some(stopper) = self.0.take() {
            stopper.stop();
        }
    }
}

/// Runs `script` on the server `s` is signed in to and closes `s`. The
/// script is carried by a task of its own, so that it is seen to its end
/// whatever becomes of the caller: where the caller is dropped while it
/// runs, the script is ended on the server by that task, and is not left
/// running there with nothing waiting for it.
async fn carried(
    mut s: Link,
    script: String,
    secrets: Vec<session::Secret>,
    limit: Duration,
) -> Result<Output, Failed> {
    let (stopper, mut stop) = Stop::pair();
    let stopper = std::sync::Arc::new(stopper);
    let id = NEXT_CARRIED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if let Ok(mut all) = CARRIED.lock() {
        all.push((id, std::sync::Arc::clone(&stopper), whose()));
    }
    let (done, ended) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let _listed = Listed(id);
        let out = s.run(&script, &secrets, limit, &mut stop).await;
        s.close().await;
        let _ = done.send(out);
    });
    let mut waited = Waited(Some(stopper));
    let out = ended.await;
    waited.0 = None;
    // The task ended without saying how: what became of the script is
    // not known, and is not said to be.
    out.unwrap_or_else(|_| {
        Ok(Output {
            ended: Some(Ended::Lost),
            left_running: true,
            ..Output::default()
        })
    })
}

/// Gives up every script running on a server and waits, no longer than
/// `within`, for each to be ended there: before the application goes,
/// which would otherwise leave them running. How many had not ended.
pub async fn end_all(within: Duration) -> usize {
    let mine = whose();
    let left = || {
        CARRIED
            .lock()
            .map_or(0, |all| all.iter().filter(|(_, _, w)| *w == mine).count())
    };
    if let Ok(all) = CARRIED.lock() {
        for (_, stopper, _) in all.iter().filter(|(_, _, w)| *w == mine) {
            stopper.stop();
        }
    }
    let until = tokio::time::Instant::now() + within;
    while left() > 0 && tokio::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    left()
}

/// Whether `named` is an address of the device or its name as the project
/// has it, in full; or the first part of that name, which the server
/// completes with its own domain.
fn is_called(device: &crate::mcp::project::Device, address: &str, named: &str) -> bool {
    let named = named.trim_end_matches('.');
    let own = [
        device.label(),
        device.field("hostname"),
        device.field("dnsName"),
    ];
    named.eq_ignore_ascii_case(address)
        || device.answers_at(named)
        || own.iter().filter(|n| !n.is_empty()).any(|name| {
            let name = name.trim().trim_end_matches('.');
            name.eq_ignore_ascii_case(named)
                || (!named.contains('.')
                    && name
                        .split('.')
                        .next()
                        .is_some_and(|first| first.eq_ignore_ascii_case(named)))
        })
}

/// A read that has the server sign in to another computer takes the login
/// there with it, so that computer has to be a device of the project.
pub(crate) fn only_project_servers(
    state: &AppState,
    project_id: &str,
    command: &str,
) -> Result<(), String> {
    for named in reads::other_computers(command)? {
        let (device, address) = mcp::device_for(state, project_id, &named).map_err(|_| {
            format!("it has the server sign in to {named:?}, which is not a device of this project")
        })?;
        // The server looks the name up as it is written: one with another
        // domain is another computer, whatever its first part is.
        if !is_called(&device, &address, &named) {
            return Err(format!(
                "it has the server sign in to {named:?}, which is not how this project names that device: give it as {} or {address}",
                device.label()
            ));
        }
    }
    Ok(())
}

/// `run_windows_read`.
pub async fn read(host: &Host<'_>, project_id: &str, arguments: &Value) -> Raw {
    read_at(host, project_id, arguments, None).await
}

/// [`read`] for a check of an approved plan: it goes the way the approval's
/// card showed, or is not sent.
pub async fn read_at(
    host: &Host<'_>,
    project_id: &str,
    arguments: &Value,
    way: Option<Way>,
) -> Raw {
    let mut raw = Raw {
        result: Err(String::new()),
        device: String::new(),
        address: String::new(),
        command: String::new(),
    };
    raw.result = read_inner(host, project_id, arguments, way, &mut raw).await;
    raw
}

async fn read_inner(
    host: &Host<'_>,
    project_id: &str,
    arguments: &Value,
    approved: Option<Way>,
    raw: &mut Raw,
) -> Result<String, String> {
    if !from_chat(&host.source) {
        return Err("Windows servers are read from the chat in Corelens, not from here.".into());
    }
    let args: ReadArgs = tools::args(READ_TOOL, arguments)?;
    let command = args.command.trim();
    raw.command = command.to_string();
    let not_sent = |why: String| {
        format!("`{command}` was not sent: {why}. {READ_TOOL} sends only what reads.")
    };
    reads::check(command).map_err(not_sent)?;
    only_project_servers(host.state, project_id, command).map_err(not_sent)?;
    let server = server_for(host, project_id, &args.target, args.login.as_deref())?;
    raw.device = server.name.clone();
    raw.address = server.address.clone();
    if let Some(approved) = approved.filter(|w| *w != server.way()) {
        return Err(another_way(&server, approved));
    }
    let s = open(
        host.state,
        project_id,
        &server,
        "Ask AI: read-only Windows command",
    )
    .await?;
    let out = carried(s, command.to_string(), Vec::new(), READ).await;
    let port = dialled(host.state, &server);
    let out = out.map_err(|e| explain(&server, port, &e))?;
    let said = told(&out, READ)?;
    Ok(if server.over == Over::Http {
        format!("{said}\n\n({})", way::HTTP_WARNING)
    } else {
        said
    })
}

#[cfg(test)]
mod tests {
    /// Long output is cut between lines, so no value is cut in two before
    /// the saved secrets are taken out.
    #[test]
    fn long_output_is_cut_between_lines() {
        let text = format!("{}\nEXAMPLE-VALUE-CUT", "x".repeat(3_990));
        assert_eq!(super::beginning(&text), "x".repeat(3_990));
        assert_eq!(super::beginning("short"), "short");
        assert_eq!(super::beginning(&"y".repeat(5_000)), "");
    }

    /// Every refusal a person can meet when opening a session from the
    /// terminal speaks to them, not about them.
    #[test]
    fn a_refusal_shown_in_the_window_speaks_to_the_person() {
        let logins = |n: usize| -> Vec<WindowsLogin> {
            (0..n)
                .map(|i| WindowsLogin {
                    id: format!("id-{i}"),
                    label: format!("Servers {i}"),
                    username: format!("EXAMPLE\\reader{i}"),
                })
                .collect()
        };
        let server = Server {
            name: "SRV-A".into(),
            address: "192.0.2.10".into(),
            port: 22,
            over: Over::Ssh,
            login: "id-0".into(),
            own_login: false,
        };
        let refused = Failed::Ssh(corelens_discover::ssh::SshError::AuthFailed {
            host: "192.0.2.10".into(),
        });
        let said = [
            explain(&server, 22, &refused),
            "This login was refused earlier, so it was not sent to SRV-A: another try counts towards locking the account. The engineer saves it again with the right password first.".to_string(),
            not_approved(&server, "SHA256:fixture"),
            choose("SRV-A", None, None, &logins(0)).unwrap_err(),
            choose("SRV-A", None, None, &logins(2)).unwrap_err(),
        ];
        for text in said {
            assert!(text.contains("ngineer"), "{text}");
            let person = for_person(text);
            assert!(
                !person.contains("ngineer") && !person.contains("call again"),
                "{person}"
            );
        }
    }

    use super::*;

    fn out(code: Option<i32>, stdout: &str, stderr: &str, ended: Option<Ended>) -> Output {
        Output {
            stdout: stdout.into(),
            stderr: stderr.into(),
            code,
            ended,
            started: true,
            left_running: false,
            cut: false,
        }
    }

    /// The device's own login, or the only one saved for Windows, or the
    /// one named; never a guess among several.
    #[test]
    fn a_login_is_chosen_and_never_guessed() {
        let login = |id: &str, label: &str, username: &str| WindowsLogin {
            id: id.into(),
            label: label.into(),
            username: username.into(),
        };
        let one = [login("a", "Domain reader", "EXAMPLE\\reader")];
        let two = [one[0].clone(), login("b", "Domain admin", "EXAMPLE\\admin")];
        let pick = |own, asked, saved: &[WindowsLogin]| choose("SRV1", own, asked, saved);
        assert_eq!(pick(Some("own"), None, &two), Ok("own".into()));
        assert_eq!(pick(None, None, &one), Ok("a".into()));
        assert_eq!(pick(None, Some("domain ADMIN"), &two), Ok("b".into()));
        assert_eq!(pick(None, Some("example\\reader"), &two), Ok("a".into()));
        let several = pick(None, None, &two).unwrap_err();
        assert!(
            several.contains("Ask the engineer") && several.contains("Domain admin"),
            "{several}"
        );
        assert!(pick(None, None, &[]).unwrap_err().contains("SRV1"));
        // A name that is not there is not answered with another.
        assert!(pick(Some("own"), Some("other"), &two).is_err());
    }

    #[test]
    fn an_ending_is_told_as_it_was() {
        let t = |o: &Output| told(o, READ);
        assert_eq!(t(&out(Some(0), "\nName\n", "", None)), Ok("Name".into()));
        assert!(t(&out(Some(0), "", "", None)).unwrap().contains("nothing"));
        let failed = t(&out(Some(1), "", "Cannot find it", None)).unwrap_err();
        assert!(failed.contains("code 1") && failed.contains("Cannot find it"));
        let long = t(&out(None, "half", "", Some(Ended::TooLong))).unwrap_err();
        assert!(long.contains("90 seconds") && long.contains("half"));
        let secret = t(&out(Some(0), "SharedSecret : not-a-real-value", "", None)).unwrap();
        assert!(!secret.contains("not-a-real"));
        // A script that could not be ended on the server is said to be
        // one that may still run there.
        let mut left = out(None, "half", "", Some(Ended::TooLong));
        assert!(!t(&left).unwrap_err().contains("may still be running"));
        left.left_running = true;
        assert!(t(&left).unwrap_err().contains("may still be running"));
        // A connection lost under a script is said, with what became of
        // the script: ended on the server, or not known.
        let mut lost = out(None, "half", "", Some(Ended::Lost));
        let said = t(&lost).unwrap_err();
        assert!(
            said.contains("connection to the server was lost")
                && said.contains("no longer running on the server")
                && said.contains("half"),
            "{said}"
        );
        lost.left_running = true;
        let said = t(&lost).unwrap_err();
        assert!(
            said.contains("may still be running") && said.contains("or have run to its end"),
            "{said}"
        );
        // One that ended by itself is a command that ran, however much it
        // wrote.
        let mut much = out(Some(0), "beginning", "", None);
        much.cut = true;
        let said = t(&much).unwrap();
        assert!(
            said.contains("beginning") && said.contains("ran to its end"),
            "{said}"
        );
    }
}
