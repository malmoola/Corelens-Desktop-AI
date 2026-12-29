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

pub mod reads;

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Duration;

use corelens_winrm::{Ended, Output, Session, WinRmError};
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

/// A server a call names: where it is and the id of the login for it.
pub(crate) struct Server {
    pub name: String,
    pub address: String,
    pub login: String,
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

const NO_LOGIN: &str = "No Windows login is saved for {device}. The engineer adds one under Settings → Saved logins, for Windows server, or on the device itself in its inspector, as DOMAIN\\name or name@domain. The logins of network devices are not offered to it.";

/// The server `target` names, held to the rules every login is held to
/// (the open project, an address something vouches for, the vault open).
pub(crate) fn server_for(
    host: &Host<'_>,
    project_id: &str,
    target: &str,
    login: Option<&str>,
) -> Result<Server, String> {
    let (device, address) = mcp::device_for(host.state, project_id, target)?;
    let own = Some(device.field("sshCredentialId"))
        .filter(|id| !id.is_empty() && crate::vault_commands::credential_exists(host.state, id));
    let saved = crate::vault_commands::windows_logins(host.state, project_id)?;
    Ok(Server {
        login: choose(device.label(), own, login, &saved)?,
        name: project::called(&device, &address),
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

/// Signs in to `server`, once.
pub(crate) async fn open(
    state: &AppState,
    project_id: &str,
    server: &Server,
    purpose: &str,
) -> Result<Session, String> {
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
    crate::vault_commands::note_use(
        state,
        Some(project_id),
        &server.login,
        purpose,
        &server.address,
    );
    let opened = Session::connect(
        &server.address,
        corelens_winrm::PORT,
        &login.username,
        &login.password,
    )
    .await;
    if matches!(opened, Err(WinRmError::LoginRefused)) {
        if let Ok(mut r) = REFUSED.lock() {
            r.get_or_insert_with(Default::default).insert(this);
        }
    }
    opened.map_err(|e| explain(&server.name, &e))
}

/// Why a server could not be signed in to or asked, with what to do.
fn explain(name: &str, e: &WinRmError) -> String {
    let then = match e {
        WinRmError::Unreachable(..) => " On the server, Enable-PSRemoting turns it on.",
        WinRmError::LoginRefused => " The engineer checks the login saved on the device: DOMAIN\\name or name@domain, and its password.",
        WinRmError::NoNegotiate(_) | WinRmError::Ntlm(_) => " The server's policy for WinRM decides which logins it takes.",
        _ => "",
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
            [err, text]
                .into_iter()
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join("\n")
        )),
    }
}

/// Runs one line of an approved plan on a server, with the secrets it
/// reads beside it. The caller holds it to what was approved.
pub(crate) async fn change(
    host: &Host<'_>,
    project_id: &str,
    device: &str,
    login: Option<&str>,
    line: &str,
    secrets: Vec<(String, zeroize::Zeroizing<String>)>,
    limit: Duration,
) -> Result<String, String> {
    crate::policy::permit_changes()?;
    crate::licence::permit(host.state, crate::licence::Action::Change)?;
    let server = server_for(host, project_id, device, login)?;
    let mut s = open(host.state, project_id, &server, "Approved plan").await?;
    for (_, value) in &secrets {
        crate::applog::remember_secret(value);
    }
    let secrets: Vec<corelens_winrm::Secret> = secrets
        .into_iter()
        .map(|(name, value)| corelens_winrm::Secret { name, value })
        .collect();
    let out = s
        .run(line, &secrets, limit)
        .await
        .map_err(|e| explain(&server.name, &e))?;
    told(&out, limit)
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
    )
    .await?;
    let out = s
        .run(command, &[], READ)
        .await
        .map_err(|e| explain(&server.name, &e))?;
    told(&out, READ)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out(code: Option<i32>, stdout: &str, stderr: &str, ended: Option<Ended>) -> Output {
        Output {
            stdout: stdout.into(),
            stderr: stderr.into(),
            code,
            ended,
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
