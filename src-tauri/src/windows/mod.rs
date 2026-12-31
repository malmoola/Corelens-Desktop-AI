//! Windows servers: signed in to over WinRM, read freely, changed only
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
//! A server is reached over HTTPS on port 5986, its certificate checked
//! against the authorities this computer trusts. Where that does not work
//! the sign-in fails and says why: nothing here goes on over HTTP by
//! itself. HTTP on port 5985 is used only for a server the person allowed
//! it for, by its address, in the project's own settings
//! ([`HTTP_SERVERS`]). That list is written by the window's settings
//! command and by nothing else: no tool, plan or step has an argument for
//! it, and it is not part of the project's document, so neither a drawing
//! nor an imported project can carry it.

pub mod reads;
#[cfg(test)]
mod transport_tests;

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Duration;

use corelens_winrm::{Ended, Output, Session, Transport, WinRmError};
use serde::Deserialize;
use serde_json::Value;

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

/// The project setting that lists the addresses of the servers the person
/// allowed unencrypted HTTP for, as one JSON list. Addresses only.
pub const HTTP_SERVERS: &str = "windowsHttpServers";

/// What is said wherever a server is reached over HTTP.
pub(crate) const HTTP_WARNING: &str = "Unencrypted HTTP: {server} was reached over HTTP on port 5985, which was allowed for this server in its settings. The login and the session were not protected by a certificate: a machine that answers at that address can capture the login attempt. Use it only on a network you trust.";

/// Whether the person allowed HTTP for the server at `address`. Anything
/// that cannot be read is a no.
pub(crate) fn http_allowed(state: &AppState, project_id: &str, address: &str) -> bool {
    let Ok(conn) = state.db.lock() else {
        return false;
    };
    let listed = crate::db::project_settings(&conn, project_id)
        .ok()
        .and_then(|all| all.get(HTTP_SERVERS).cloned())
        .and_then(|list| serde_json::from_str::<Vec<String>>(&list).ok())
        .unwrap_or_default();
    let address = address.trim();
    !address.is_empty()
        && listed
            .iter()
            .any(|a| a.trim().eq_ignore_ascii_case(address))
}

/// `https` or `http`: how a server at `address` would be reached now.
pub(crate) fn transport_name(state: &AppState, project_id: &str, address: &str) -> &'static str {
    if http_allowed(state, project_id, address) {
        "http"
    } else {
        "https"
    }
}

/// A server a call names: where it is, the id of the login for it, and
/// whether the person allowed HTTP for it.
pub(crate) struct Server {
    pub name: String,
    pub address: String,
    pub login: String,
    pub http: bool,
}

/// Where the tests' own server listens, and the authority it is trusted
/// by, for one test's application state. The application has no such
/// thing: it dials 5986 and 5985 and trusts what this computer trusts.
#[cfg(test)]
pub(crate) mod seam {
    use std::collections::HashMap;
    use std::sync::Mutex;

    #[derive(Clone, Default)]
    pub(crate) struct Dial {
        pub https: u16,
        pub http: u16,
        pub authority: Option<Vec<u8>>,
    }

    static DIAL: Mutex<Option<HashMap<usize, Dial>>> = Mutex::new(None);

    fn key(state: &crate::commands::AppState) -> usize {
        std::ptr::from_ref(state) as usize
    }

    /// For `state`, which must stay where it is from here on.
    pub(crate) fn set(state: &crate::commands::AppState, dial: Dial) {
        DIAL.lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(key(state), dial);
    }

    pub(super) fn of(state: &crate::commands::AppState) -> Option<Dial> {
        DIAL.lock().unwrap().as_ref()?.get(&key(state)).cloned()
    }
}

/// The port and the transport a server is dialled with.
fn dialled(_state: &AppState, http: bool) -> (u16, Transport) {
    #[cfg(test)]
    if let Some(d) = seam::of(_state) {
        return if http {
            (d.http, Transport::Http)
        } else {
            let trust = corelens_winrm::Trust::system_and(d.authority.into_iter().collect());
            (d.https, Transport::Https(trust))
        };
    }
    let transport = if http {
        Transport::Http
    } else {
        Transport::https()
    };
    (transport.port(), transport)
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
    Ok(Server {
        login: choose(device.label(), own, login, &saved)?,
        name: project::called(&device, &address),
        http: http_allowed(state, project_id, &address),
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

/// Signs in to `server`, once: over HTTPS, or over HTTP where `http` says
/// so, which a caller only does for a server the person allowed it for.
/// The one is never tried after the other.
pub(crate) async fn open(
    state: &AppState,
    project_id: &str,
    server: &Server,
    purpose: &str,
    http: bool,
) -> Result<Session, String> {
    let http = http && server.http;
    let login = crate::vault_commands::windows_credentials(state, &server.login)?;
    let _one = SIGNING_IN.lock().await;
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
    let (port, transport) = dialled(state, http);
    crate::vault_commands::note_use(
        state,
        Some(project_id),
        &server.login,
        &format!(
            "{purpose} ({})",
            if http {
                "over HTTP, not encrypted"
            } else {
                "over HTTPS"
            }
        ),
        &server.address,
    );
    let opened = Session::connect(
        &server.address,
        port,
        &transport,
        &login.username,
        &login.password,
    )
    .await;
    if matches!(opened, Err(WinRmError::LoginRefused)) {
        if let Ok(mut r) = REFUSED.lock() {
            r.get_or_insert_with(Default::default).insert(this);
        }
    }
    opened.map_err(|e| explain(&server.name, &e, http))
}

/// What is said to an assistant about a server, said to the person at
/// the window instead: the assistant is told what the engineer can do,
/// and the person is the engineer.
const FOR_PERSON: [(&str, &str); 5] = [
    (
        "the engineer can allow unencrypted HTTP for this one server on the device, in its inspector, and ask again.",
        "you can allow unencrypted HTTP for this one server on the device, in its inspector, and open the session again.",
    ),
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

/// A PowerShell session on `server` for the person to type into, in the
/// terminal: signed in to as a read is, over HTTPS, or over HTTP where
/// the person allowed it for that server, which the session then says on
/// its screen.
pub(crate) async fn typed(
    state: &AppState,
    project_id: &str,
    server: &Server,
) -> Result<corelens_winrm::typed::Typed, String> {
    let http = server.http;
    let session = open(state, project_id, server, "PowerShell session", http).await?;
    let shell = session
        .shell()
        .await
        .map_err(|e| explain(&server.name, &e, http))?;
    let typed = corelens_winrm::typed::Typed::start(shell);
    if http {
        typed.say(&HTTP_WARNING.replace("{server}", &server.name));
    }
    Ok(typed)
}

/// `said` with the warning under it, where the server was reached over
/// HTTP: whoever reads the answer reads how it was fetched.
fn warned(said: Result<String, String>, server: &Server, http: bool) -> Result<String, String> {
    if !http {
        return said;
    }
    let under = |text: String| {
        format!(
            "{text}\n\n{}",
            HTTP_WARNING.replace("{server}", &server.name)
        )
    };
    said.map(under).map_err(under)
}

/// What a script's failure means where the server's execution policy
/// caused it, in plain words.
const POLICY_STOPPED: &str = "The server's PowerShell execution policy stopped a script file or a module from loading. Corelens starts PowerShell under the server's own policy and does not override it. On that server, Get-ExecutionPolicy -List shows which policy applies and where it is set; its administrator decides whether that module may load.";

/// What is said where HTTPS did not work: HTTP is not tried by itself.
const NO_FALLBACK: &str = " Corelens did not try HTTP instead. If this server is on a network you trust, the engineer can allow unencrypted HTTP for this one server on the device, in its inspector, and ask again.";

/// Why a server could not be signed in to or asked, with what to do.
fn explain(name: &str, e: &WinRmError, http: bool) -> String {
    let https = |why: &str| format!(" HTTPS on port 5986 did not work: {why}{NO_FALLBACK}");
    let then = match e {
        WinRmError::Unreachable(..) if !http => https("nothing answered there. The server needs a WinRM HTTPS listener with a certificate issued for its name."),
        WinRmError::Certificate { .. } => https("the server's certificate did not pass this computer's check. It has to be issued for the name or address the device has in the project, by an authority this computer trusts, and be in date."),
        WinRmError::Tls(..) => https("no secure connection could be made. The server needs a WinRM HTTPS listener with a certificate issued for its name."),
        WinRmError::Unreachable(..) => " On the server, Enable-PSRemoting turns it on.".to_string(),
        WinRmError::LoginRefused => " The engineer checks the login saved on the device: DOMAIN\\name or name@domain, and its password.".to_string(),
        WinRmError::NoNegotiate(_) | WinRmError::Ntlm(_) => " The server's policy for WinRM decides which logins it takes.".to_string(),
        _ => String::new(),
    };
    format!("{name}: {e}.{then}")
}

/// What a command wrote, as the assistant is given it.
pub(crate) fn told(out: &Output, limit: Duration) -> Result<String, String> {
    let text = reads::without_secrets(&out.stdout);
    let text = text.trim_matches('\n').trim_end();
    let err = reads::without_secrets(&out.stderr);
    let err = err.trim();
    match (out.ended, out.code) {
        (Some(Ended::TooLong), _) => Err(format!(
            "The command was still running after {} seconds, so Corelens ended it on the server. What it had written:\n{text}",
            limit.as_secs()
        )),
        (Some(Ended::TooMuch), _) => Err(format!(
            "The command wrote more than Corelens reads, so it was ended. Ask for less: fewer rows with Select-Object -First, or fewer columns. Its beginning:\n{}",
            text.chars().take(4_000).collect::<String>()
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

/// Runs one line of an approved plan on a server, with the secrets it
/// reads beside it. The caller holds it to what was approved, and that
/// includes the way there: `http` is whether the approved card said the
/// step goes over HTTP. Where it did not, the step goes over HTTPS even
/// if HTTP has been allowed for the server since.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn change(
    host: &Host<'_>,
    project_id: &str,
    device: &str,
    login: Option<&str>,
    line: &str,
    secrets: Vec<(String, zeroize::Zeroizing<String>)>,
    limit: Duration,
    http: bool,
    reached: &mut (dyn FnMut(bool) + Send),
) -> Result<String, String> {
    crate::policy::permit_changes()?;
    crate::licence::permit(host.state, crate::licence::Action::Change)?;
    let server = server_for(host, project_id, device, login)?;
    let http = http && server.http;
    let mut s = open(host.state, project_id, &server, "Approved plan", http).await?;
    // Signed in: from here the line may run, and that is kept before it
    // is sent.
    reached(true);
    for (_, value) in &secrets {
        crate::applog::remember_secret(value);
    }
    let secrets: Vec<corelens_winrm::Secret> = secrets
        .into_iter()
        .map(|(name, value)| corelens_winrm::Secret { name, value })
        .collect();
    let out = s.run(line, &secrets, limit).await;
    // Refused before it was sent, or ended by PowerShell without the
    // script having started: nothing of the line was run after all.
    let never_ran = match &out {
        Err(WinRmError::Script(_)) => true,
        Ok(out) => !out.started && out.ended.is_none(),
        Err(_) => false,
    };
    if never_ran {
        reached(false);
    }
    let out = out.map_err(|e| explain(&server.name, &e, http))?;
    warned(told(&out, limit), &server, http)
}

/// `run_windows_read`.
pub async fn read(host: &Host<'_>, project_id: &str, arguments: &Value) -> Raw {
    let mut raw = Raw {
        result: Err(String::new()),
        device: String::new(),
        address: String::new(),
        command: String::new(),
    };
    raw.result = read_inner(host, project_id, arguments, &mut raw).await;
    raw
}

async fn read_inner(
    host: &Host<'_>,
    project_id: &str,
    arguments: &Value,
    raw: &mut Raw,
) -> Result<String, String> {
    if !from_chat(&host.source) {
        return Err("Windows servers are read from the chat in Corelens, not from here.".into());
    }
    let args: ReadArgs = tools::args(READ_TOOL, arguments)?;
    let command = args.command.trim();
    raw.command = command.to_string();
    reads::check(command).map_err(|why| {
        format!("`{command}` was not sent: {why}. {READ_TOOL} sends only what reads.")
    })?;
    let server = server_for(host, project_id, &args.target, args.login.as_deref())?;
    raw.device = server.name.clone();
    raw.address = server.address.clone();
    let mut s = open(
        host.state,
        project_id,
        &server,
        "Ask AI: read-only Windows command",
        server.http,
    )
    .await?;
    let out = s
        .run(command, &[], READ)
        .await
        .map_err(|e| explain(&server.name, &e, server.http))?;
    warned(told(&out, READ), &server, server.http)
}

#[cfg(test)]
mod tests {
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
        let said = [
            explain("SRV-A", &WinRmError::Unreachable("srv-a.example".into(), 5986), false),
            explain("SRV-A", &WinRmError::Tls("srv-a.example".into(), 5986, "x".into()), false),
            explain("SRV-A", &WinRmError::LoginRefused, true),
            "This login was refused earlier, so it was not sent to SRV-A: another try counts towards locking the account. The engineer saves it again with the right password first.".to_string(),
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
    }
}
