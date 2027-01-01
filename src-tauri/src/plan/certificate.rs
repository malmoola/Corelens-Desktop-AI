//! A step that hands a certificate over: the signing request out of a
//! Palo Alto firewall, and the signed certificate back into it.
//!
//! Each is one line on the card, in words, since the firewall's command
//! line has none that does it: Corelens carries it out over the firewall's
//! own API, with the login the device has. The private key is made on the
//! firewall and stays there.
//!
//! - `request certificate NAME common-name "TEXT" [ca]` makes a key and a
//!   request in the configuration not committed yet, and reads the request.
//! - `import certificate NAME from <from:SAVED>` puts the signed certificate
//!   in under the same name, reads it back and commits.

use corelens_collect::api::{
    conntest, panos, panos_cert, pin_id, ApiClient, ApiError, AwaitsApproval, PinPolicy,
};

use super::model::{Step, StepKind};
use crate::mcp::{self, Host};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    Request {
        name: String,
        common_name: String,
        ca: bool,
    },
    Import {
        name: String,
        from: String,
    },
}

/// The line as what it does, or why it is not one of the two.
pub fn read(line: &str) -> Result<Act, String> {
    const HOW: &str = "a certificate step is one line: request certificate NAME common-name \"TEXT\" [ca], or import certificate NAME from <from:SAVED>";
    let line = line.trim();
    let named = |n: &str| {
        if panos_cert::is_name(n) {
            Ok(n.to_string())
        } else {
            Err("a certificate's name has at most 31 letters, digits, dots, hyphens and underscores".to_string())
        }
    };
    if let Some(rest) = line.strip_prefix("request certificate ") {
        let (name, rest) = rest.trim().split_once(' ').ok_or(HOW)?;
        let rest = rest.trim().strip_prefix("common-name ").ok_or(HOW)?.trim();
        let (common_name, rest) = rest
            .strip_prefix('"')
            .and_then(|r| r.split_once('"'))
            .ok_or(HOW)?;
        if !panos_cert::is_common_name(common_name) {
            return Err(
                "the common name has at most 64 letters, digits, spaces, dots and hyphens".into(),
            );
        }
        let ca = match rest.trim() {
            "" => false,
            "ca" => true,
            _ => return Err(HOW.into()),
        };
        return Ok(Act::Request {
            name: named(name)?,
            common_name: common_name.to_string(),
            ca,
        });
    }
    if let Some(rest) = line.strip_prefix("import certificate ") {
        let (name, rest) = rest.trim().split_once(" from ").ok_or(HOW)?;
        let from = rest
            .trim()
            .strip_prefix("<from:")
            .and_then(|r| r.strip_suffix('>'))
            .ok_or(HOW)?;
        return Ok(Act::Import {
            name: named(name.trim())?,
            from: from.trim().to_string(),
        });
    }
    Err(HOW.into())
}

fn said(e: ApiError) -> String {
    match e {
        ApiError::PinMismatch { .. } => "the firewall's web certificate is not the one remembered for it, so nothing was sent. If it was changed on purpose, forget it under Settings, Host keys, first".into(),
        ApiError::NotApproved { .. } => "the firewall's web certificate has not been approved yet, so nothing was sent. Check its fingerprint and approve it under Settings, Host keys, then run the step again".into(),
        e => e.to_string(),
    }
}

/// Signs in to the firewall's API with the device's own login.
struct Session {
    client: ApiClient,
    key: String,
    admin: String,
}

async fn sign_in(host: &Host<'_>, project_id: &str, device: &str) -> Result<Session, String> {
    let login = mcp::login_for(host.state, project_id, device, host.ssh_port)?;
    let id = login
        .chain
        .first()
        .map(|(id, _)| id.clone())
        .ok_or("no login is saved for the firewall")?;
    let opened = crate::vault_commands::password_login(host.state, &id)?;
    let store = crate::discovery::load_host_keys(host.state)?;
    let (place, port) = pin_id(&login.address);
    let known = store.lock().ok().and_then(|k| k.known(&place, port));
    let policy = known.map_or(PinPolicy::Unapproved, PinPolicy::Pinned);
    let client = ApiClient::new(&login.address, policy, 120).map_err(said)?;
    crate::vault_commands::note_use(
        host.state,
        Some(project_id),
        &id,
        "Approved plan: certificate",
        &login.address,
    );
    let key = panos::keygen(&client, &opened.username, &opened.password)
        .await
        .map_err(|e| {
            if let (ApiError::NotApproved { .. }, Some(der)) = (&e, client.pin.seen_der()) {
                crate::api_certificates::wait_for(
                    host.state,
                    project_id,
                    &AwaitsApproval {
                        host: place.clone(),
                        port,
                        certificate: conntest::cert_info(&der),
                    },
                );
            }
            said(e)
        })?;
    crate::applog::remember_secret(&key);
    Ok(Session {
        client,
        key,
        admin: opened.username,
    })
}

/// What a certificate step did: what is told of it and the PEM it read.
pub struct Done {
    pub told: String,
    pub pem: String,
}

/// Whose changes wait, for a person to read.
fn whose(waiting: &[panos_cert::Waiting]) -> String {
    let mut names: Vec<&str> = waiting.iter().map(|w| w.owner.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    names.join(", ")
}

/// Whether what waits is this certificate's own request and nothing else.
fn only(waiting: &[panos_cert::Waiting], admin: &str, name: &str) -> bool {
    waiting.iter().any(|w| w.names(admin, name)) && waiting.iter().all(|w| w.is_of(admin, name))
}

/// Carries a step out. `pem` is the certificate it imports. `going` is
/// called right before the first thing that changes the firewall, so a step
/// refused before that has nothing to take back.
pub async fn carry_out(
    host: &Host<'_>,
    project_id: &str,
    device: &str,
    act: &Act,
    pem: Option<&str>,
    plan: &str,
    going: &mut (dyn FnMut() + Send),
) -> Result<Done, String> {
    let s = sign_in(host, project_id, device).await?;
    let (c, k) = (&s.client, s.key.as_str());
    let waiting = panos_cert::waiting(c, k).await.map_err(said)?;
    match act {
        Act::Request {
            name,
            common_name,
            ca,
        } => {
            // Its commit would take along what somebody else began.
            if !waiting.is_empty() {
                return Err(format!("nothing was sent: changes of {} wait for a commit on the firewall. Commit or revert them first", whose(&waiting)));
            }
            // The firewall itself would replace it and not say so.
            if panos_cert::exists(c, k, name).await.map_err(said)? {
                return Err(format!("nothing was sent: the firewall already has a certificate named {name}, which a new request would replace. Use another name"));
            }
            going();
            let made = async {
                panos_cert::generate(c, k, name, common_name, *ca).await?;
                panos_cert::export(c, k, name, "pkcs10").await
            }
            .await;
            let pem = match made {
                Ok(pem) => pem,
                Err(e) => {
                    // Left as it was found, so the step can be run again.
                    let left = drop_request(&s, name).await;
                    return Err(format!(
                        "{}{}",
                        said(e),
                        match left {
                            Ok(_) => String::new(),
                            Err(why) => format!(". What it began is still on the firewall: {why}"),
                        }
                    ));
                }
            };
            Ok(Done {
                told: format!("Key and signing request {name} made on the firewall, not committed yet. The key stays on the firewall."),
                pem,
            })
        }
        Act::Import { name, .. } => {
            let pem = pem.ok_or("the certificate it imports was not saved by an earlier step")?;
            let plain = |t: &str| super::fill::certificate_in(t);
            // A commit that ended after its wait did: nothing is left to do.
            if waiting.is_empty() {
                let there = panos_cert::export(c, k, name, "pem").await.map_err(said)?;
                if matches!((plain(&there), plain(pem)), (Ok(a), Ok(b)) if a == b) {
                    return Ok(Done {
                        told: format!("{name} is in already, and nothing waits for a commit."),
                        pem: there,
                    });
                }
            }
            if !only(&waiting, &s.admin, name) {
                return Err(if waiting.is_empty() {
                    format!("nothing was sent: the request {name} no longer waits on the firewall")
                } else {
                    format!("nothing was sent: changes of {} that are not of this certificate wait for a commit on the firewall, and its commit would take them along. Commit or revert them first", whose(&waiting))
                });
            }
            going();
            panos_cert::import(c, k, name, pem).await.map_err(said)?;
            let there = panos_cert::export(c, k, name, "pem").await.map_err(said)?;
            if plain(&there)? != plain(pem)? {
                return Err(format!(
                    "the firewall holds another certificate under {name} than the one sent"
                ));
            }
            // Whatever began since the look above is not committed with it.
            let now = panos_cert::waiting(c, k).await.map_err(said)?;
            if !only(&now, &s.admin, name) {
                return Err(format!("{name} is in and not committed: other changes began on the firewall meanwhile, and the commit would take them along"));
            }
            let job = panos_cert::commit(
                c,
                k,
                &s.admin,
                &format!("Corelens {plan}"),
                crate::device_wait::commit(),
            )
            .await
            .map_err(said)?;
            Ok(Done {
                told: format!("{name} is in and was read back the same. {job}"),
                pem: there,
            })
        }
    }
}

/// Drops what waits on the firewall where that is this certificate and
/// nothing else: a revert takes all the administrator has waiting.
async fn drop_request(s: &Session, name: &str) -> Result<String, String> {
    let waiting = panos_cert::waiting(&s.client, &s.key).await.map_err(said)?;
    if !waiting.iter().any(|w| w.names(&s.admin, name)) {
        return Ok("nothing of it waits on the firewall any more".into());
    }
    if !waiting
        .iter()
        .filter(|w| w.owner == s.admin)
        .all(|w| w.is_of(&s.admin, name))
    {
        return Err(format!("{} has other changes waiting on the firewall, which would be dropped with {name}. Commit or revert them there", s.admin));
    }
    panos_cert::revert(&s.client, &s.key, &s.admin)
        .await
        .map_err(said)?;
    Ok("what was not committed is dropped".into())
}

/// Drops what was never committed. A certificate that was is left: nothing
/// uses one because it is there.
pub async fn take_back(
    host: &Host<'_>,
    project_id: &str,
    device: &str,
    act: &Act,
) -> Result<String, String> {
    let (Act::Request { name, .. } | Act::Import { name, .. }) = act;
    let s = sign_in(host, project_id, device).await?;
    let told = drop_request(&s, name).await?;
    Ok(match act {
        Act::Import { .. } => {
            format!("{told}; a certificate that was committed stays, and nothing uses it because it is there")
        }
        Act::Request { .. } => told,
    })
}

/// Whether the steps hand a certificate over in one go: an import directly
/// after the request of its name on that firewall, with no other step there
/// between, whose commit would take the open request along.
pub fn in_one_go(steps: &[&Step]) -> Result<(), String> {
    let line = |s: &Step| s.commands.first().map(|c| c.trim().to_string());
    for (n, s) in steps.iter().enumerate() {
        if s.kind == StepKind::Check {
            continue;
        }
        let before = steps[..n].iter().rev().find(|b| {
            b.kind != StepKind::Check && b.device.trim().eq_ignore_ascii_case(s.device.trim())
        });
        let act_of = |s: &Step| match s.kind {
            StepKind::Certificate => s.commands.first().and_then(|c| read(c).ok()),
            _ => None,
        };
        let (was, is) = (before.and_then(|b| act_of(b)), act_of(s));
        let at = |why: String| Err(format!("step {} ({}): {why}", n + 1, s.title.trim()));
        // The same line again is a repair of it.
        let again = before.is_some_and(|b| b.kind == s.kind && line(b) == line(s));
        match (&was, &is) {
            (Some(Act::Request { name: a, .. }), Some(Act::Import { name: b, .. })) if a == b => {}
            (_, Some(Act::Import { name, .. })) if !again => {
                return at(format!("an import follows the step that requests {name} on the same firewall, with no other step on that firewall between the two"));
            }
            (Some(Act::Request { name, .. }), _) if !again => {
                return at(format!(
                    "the request {name} still waits on that firewall: its import comes first"
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_one_of_the_two_and_nothing_else() {
        assert_eq!(
            read("request certificate Fwd-Trust common-name \"Example Trust CA\" ca"),
            Ok(Act::Request {
                name: "Fwd-Trust".into(),
                common_name: "Example Trust CA".into(),
                ca: true
            })
        );
        assert_eq!(
            read("import certificate Fwd-Trust from <from:signed>"),
            Ok(Act::Import {
                name: "Fwd-Trust".into(),
                from: "signed".into()
            })
        );
        for no in [
            "request certificate generate x",
            "request certificate a/b common-name \"x\"",
            "request certificate a common-name \"x</name>\"",
            "request certificate a common-name \"x\" and more",
            "import certificate a from file.cer",
            "import certificate a from <from:x> now",
            "request restart system",
        ] {
            assert!(read(no).is_err(), "{no}");
        }
    }

    #[test]
    fn a_certificate_is_handed_over_in_one_go() {
        let on = |device: &str, kind: StepKind, line: &str| Step {
            device: device.into(),
            title: line.into(),
            kind,
            commands: vec![line.into()],
            part: String::new(),
            check: Vec::new(),
            expect: Vec::new(),
            undo: Vec::new(),
            undo_note: String::new(),
            source: String::new(),
            save_as: String::new(),
            login: String::new(),
        };
        let ask = on(
            "FW-1",
            StepKind::Certificate,
            "request certificate A common-name \"a\"",
        );
        let sign = on("DC-1", StepKind::Windows, "certreq -submit");
        let put = on(
            "fw-1",
            StepKind::Certificate,
            "import certificate A from <from:s>",
        );
        let other = on(
            "FW-1",
            StepKind::Certificate,
            "import certificate B from <from:s>",
        );
        let set = on(
            "FW-1",
            StepKind::Config,
            "set address x ip-netmask 192.0.2.1",
        );
        assert_eq!(in_one_go(&[&set, &ask, &sign, &put, &set]), Ok(()));
        // Again, line for line: a repair of the step.
        assert_eq!(in_one_go(&[&ask, &ask, &sign, &put, &put]), Ok(()));
        assert!(in_one_go(&[&put]).is_err());
        assert!(in_one_go(&[&ask, &other]).is_err());
        assert!(in_one_go(&[&ask, &set, &put]).is_err());
    }

    #[test]
    fn only_this_certificate_s_own_request_is_committed_or_dropped() {
        let w = |owner: &str, xpath: &str| panos_cert::Waiting {
            owner: owner.into(),
            xpath: xpath.into(),
        };
        let mine = w("netadmin", "/config/shared/certificate/entry[@name='A']");
        assert!(only(std::slice::from_ref(&mine), "netadmin", "A"));
        assert!(!only(&[], "netadmin", "A"));
        let table = w("netadmin", "/config/shared/certificate");
        assert!(only(&[table.clone(), mine.clone()], "netadmin", "A"));
        assert!(!only(&[table], "netadmin", "A"));
        assert!(!only(std::slice::from_ref(&mine), "netadmin", "B"));
        assert!(!only(
            &[mine.clone(), w("netadmin", "/config/shared/x")],
            "netadmin",
            "A"
        ));
        assert!(!only(
            &[mine, w("other", "/config/shared/certificate")],
            "netadmin",
            "A"
        ));
    }
}
