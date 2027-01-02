//! How a Windows server is reached: over SSH, unless the person chose
//! WinRM for that one server, over HTTPS or over unencrypted HTTP.
//!
//! The choice is kept by the server's address in the project's own settings
//! ([`SERVERS`]), written by the window's settings command and by nothing
//! else: no tool, plan or step has an argument for it, and it is not part of
//! the project's document, so neither a drawing nor an imported project can
//! carry it. No way is ever tried in place of another.

use std::collections::HashMap;
use std::time::Duration;

use corelens_winrm::{CertProblem, Transport, WinRmError};

use super::session::{self, Failed, Output, Secret, Stop};
use crate::commands::AppState;

/// The project setting: one JSON object of addresses, each `https` or
/// `http`. A server that is not in it is reached over SSH.
pub const SERVERS: &str = "windowsWinRmServers";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Over {
    Ssh,
    Https,
    Http,
}

/// What an approval covers: how the server is reached and on which port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Way {
    pub over: Over,
    pub port: u16,
}

impl Over {
    /// As a plan's card and its record say it.
    pub fn name(self) -> &'static str {
        match self {
            Over::Ssh => "ssh",
            Over::Https => "https",
            Over::Http => "http",
        }
    }

    pub fn of(name: &str) -> Option<Over> {
        [Over::Ssh, Over::Https, Over::Http]
            .into_iter()
            .find(|o| o.name() == name)
    }

    /// As the log of logins says it.
    pub fn said(self) -> &'static str {
        match self {
            Over::Ssh => "over SSH",
            Over::Https => "over WinRM, HTTPS",
            Over::Http => "over WinRM, unencrypted HTTP",
        }
    }
}

/// How the person chose the server at `address` to be reached. Anything
/// that cannot be read is SSH.
pub(crate) fn chosen(state: &AppState, project_id: &str, address: &str) -> Over {
    let Ok(conn) = state.db.lock() else {
        return Over::Ssh;
    };
    crate::db::project_settings(&conn, project_id)
        .ok()
        .and_then(|all| all.get(SERVERS).cloned())
        .and_then(|kept| serde_json::from_str::<HashMap<String, String>>(&kept).ok())
        .and_then(|kept| {
            kept.iter()
                .find(|(a, _)| a.trim().eq_ignore_ascii_case(address.trim()))
                .and_then(|(_, over)| Over::of(over))
        })
        .unwrap_or(Over::Ssh)
}

/// The port and transport of WinRM `over` HTTPS or HTTP, `approved` being
/// the fingerprint of the certificate the person approved for the server.
pub(super) fn dial(_state: &AppState, over: Over, approved: Option<String>) -> (u16, Transport) {
    #[cfg(test)]
    if let Some((port, authority)) = seam::of(_state) {
        let transport = match over {
            Over::Http => Transport::Http,
            _ => Transport::Https(
                corelens_winrm::Trust::system_and(authority.into_iter().collect())
                    .approving(approved),
            ),
        };
        return (port, transport);
    }
    let transport = match over {
        Over::Http => Transport::Http,
        _ => Transport::Https(corelens_winrm::Trust::system().approving(approved)),
    };
    (transport.port(), transport)
}

/// A server signed in to, by either way.
pub(crate) enum Link {
    Ssh(Box<session::Session>),
    WinRm(Box<corelens_winrm::Session>),
}

impl Link {
    pub async fn run(
        &mut self,
        script: &str,
        secrets: &[Secret],
        limit: Duration,
        stop: &mut Stop,
    ) -> Result<Output, Failed> {
        match self {
            Link::Ssh(s) => s.run(script, secrets, limit, stop).await,
            Link::WinRm(s) => {
                let secrets: Vec<corelens_winrm::Secret> = secrets
                    .iter()
                    .map(|s| corelens_winrm::Secret {
                        name: s.name.clone(),
                        value: s.value.clone(),
                    })
                    .collect();
                if stop.is_asked() {
                    return Ok(Output {
                        ended: Some(session::Ended::Stopped),
                        ..Output::default()
                    });
                }
                let out = match s
                    .run_until(script, &secrets, limit, &|| stop.is_asked())
                    .await
                {
                    Ok(out) => out,
                    // What became of the script is not known.
                    Err(WinRmError::Lost(_)) => {
                        return Ok(Output {
                            ended: Some(session::Ended::Lost),
                            left_running: true,
                            ..Output::default()
                        })
                    }
                    Err(e) => return Err(Failed::WinRm(e)),
                };
                Ok(Output {
                    stdout: out.stdout,
                    stderr: out.stderr,
                    code: out.code,
                    ended: out.ended.map(|e| match e {
                        corelens_winrm::Ended::TooLong => session::Ended::TooLong,
                        corelens_winrm::Ended::TooMuch => session::Ended::TooMuch,
                        corelens_winrm::Ended::Stopped => session::Ended::Stopped,
                    }),
                    started: out.started,
                    left_running: out.left_running,
                    cut: false,
                })
            }
        }
    }

    pub async fn close(self) {
        // Over WinRM each script's shell was deleted as it ended.
        if let Link::Ssh(s) = self {
            s.close().await;
        }
    }
}

/// Said where the server's certificate waits for the person: it did not
/// pass this computer's check, and nobody approved it yet.
pub(super) fn certificate_waits(name: &str, why: &CertProblem, fingerprint: &str) -> String {
    format!("{name}: this computer does not accept the server's certificate by itself ({why}), and it has not been approved yet, so no login was sent. Its SHA-256 fingerprint is {fingerprint}. {COMPARE_CERTIFICATE} Corelens did not try unencrypted HTTP or SSH instead.")
}

pub(super) const COMPARE_CERTIFICATE: &str = "The engineer compares this fingerprint with the server's own and approves the certificate under Settings, Host keys.";

/// Said where a certificate is approved for the server and it showed another.
pub(super) fn certificate_changed(name: &str, why: &CertProblem, fingerprint: &str) -> String {
    format!("{name}: the server showed another certificate than the one approved for it, and this computer does not accept it by itself ({why}), so no login was sent. The fingerprint it showed is {fingerprint}. A renewed certificate does this, and so does another machine at that address. If it was renewed, the engineer forgets the old one (winrm: and the server's address) under Settings, Host keys, and the new one is then shown for approval at the next try. Corelens did not try unencrypted HTTP or SSH instead.")
}

/// Why WinRM did not do what was asked, with what to do about it.
pub(super) fn explain(name: &str, over: Over, e: &WinRmError) -> String {
    let more = match e {
        WinRmError::LoginRefused => " The engineer checks the login saved on the device: DOMAIN\\name or name@domain, and its password.",
        WinRmError::Unreachable(..) | WinRmError::Certificate { .. } | WinRmError::Tls(..) => match over {
            Over::Https => " Corelens did not try unencrypted HTTP or SSH instead. How this server is reached is chosen on the device, in its inspector.",
            _ => " Corelens did not try another way instead. How this server is reached is chosen on the device, in its inspector.",
        },
        _ => "",
    };
    format!("{name}: {e}.{more}")
}

/// Said where a server reached over HTTP has no login of its own.
pub(super) const HTTP_OWN_LOGIN: &str = "no login was sent. This server is set to unencrypted HTTP, where nothing says who answers, so only the login saved on the device itself is sent there, and no other. Save it on the device, in its inspector, with This is a Windows server's login ticked, or choose SSH or HTTPS for it.";

/// What is said wherever a server was reached over HTTP.
pub(super) const HTTP_WARNING: &str = "Unencrypted HTTP: this server was reached over HTTP on port 5985, which was chosen for it in its inspector. No certificate said who answered: a machine that answers at that address can capture the login attempt and try it on other servers. Use it only on a network you trust.";

/// Where the tests' own WinRM server listens and the authority it is
/// trusted by. The application dials 5986 and 5985 and trusts what this
/// computer trusts.
#[cfg(test)]
pub(crate) mod seam {
    use std::collections::HashMap;
    use std::sync::Mutex;

    type Dial = (u16, Option<Vec<u8>>);
    static DIAL: Mutex<Option<HashMap<usize, Dial>>> = Mutex::new(None);

    pub(crate) fn set(state: &crate::commands::AppState, port: u16, authority: Option<Vec<u8>>) {
        DIAL.lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(std::ptr::from_ref(state) as usize, (port, authority));
    }

    pub(super) fn of(state: &crate::commands::AppState) -> Option<Dial> {
        DIAL.lock()
            .unwrap()
            .as_ref()?
            .get(&(std::ptr::from_ref(state) as usize))
            .cloned()
    }
}
