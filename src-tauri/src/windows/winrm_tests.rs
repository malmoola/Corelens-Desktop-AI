//! A server reached over WinRM because the person chose it for that server,
//! against a fake one: HTTPS with its certificate checked before the login
//! is sent, HTTP with its warning, and no way but the one chosen.

use corelens_winrm::fake::{Fake, Says, Shows};
use serde_json::{json, Value};

use super::*;
use crate::mcp::fake_device::PASSWORD;
use crate::mcp::{Activity, Source};

const LOGIN: &str = "reader";

/// An application state that stays where it is, `over` chosen for its server.
fn desk(over: &str) -> Box<AppState> {
    let state = Box::new(crate::mcp::roundtrip::app_state_as("SRV1", true));
    crate::mcp::roundtrip::save_windows_login(&state);
    choose(&state, over);
    own_login(&state, "cred-windows");
    state
}

/// The login `id` put on the server itself, as the inspector puts it.
fn own_login(state: &AppState, id: &str) {
    let conn = state.db.lock().unwrap();
    let mut package = crate::db::load_project(&conn, "p1").unwrap().unwrap();
    package.document["pages"][0]["nodes"][0]["data"]["sshCredentialId"] = json!(id);
    crate::db::upsert_project(&conn, &package).unwrap();
}

fn choose(state: &AppState, over: &str) {
    let conn = state.db.lock().unwrap();
    let kept = json!({ "127.0.0.1": over }).to_string();
    crate::db::set_project_setting(&conn, "p1", way::SERVERS, Some(&kept)).unwrap();
}

fn found(state: &AppState) -> Server {
    server_of(state, "p1", "SRV1", None).unwrap()
}

async fn asked(state: &AppState, arguments: Value) -> Result<String, String> {
    let quiet = |_: &Activity| {};
    let silent = |_: &crate::mcp::changes::Change| {};
    let host = Host {
        state,
        templates: None,
        ssh_port: 0,
        emit: &quiet,
        changes: None,
        emit_change: &silent,
        source: Source::Chat {
            provider: "local".into(),
            model: "example".into(),
        },
        app: None,
    };
    read(&host, "p1", &arguments).await.result
}

fn get_date() -> Value {
    json!({ "target": "SRV1", "command": "Get-Date" })
}

fn purposes(state: &AppState) -> Vec<String> {
    let conn = state.db.lock().unwrap();
    let mut q = conn
        .prepare("SELECT purpose FROM credential_use ORDER BY id")
        .unwrap();
    let rows = q.query_map([], |r| r.get::<_, String>(0)).unwrap();
    rows.collect::<Result<_, _>>().unwrap()
}

#[tokio::test]
async fn a_server_set_to_https_is_read_with_its_certificate_checked() {
    let state = desk("https");
    let server = Fake::https(LOGIN, PASSWORD, Says::ok("ready\r\n"), Shows::Valid).await;
    way::seam::set(&state, server.port, server.authority.clone());
    assert_eq!(
        found(&state).way(),
        Way {
            over: Over::Https,
            port: 5986
        }
    );
    // Its certificate is its approval: no host key is waited for.
    assert!(approved_for_a_plan(&state, &found(&state)).is_ok());
    assert_eq!(asked(&state, get_date()).await.unwrap(), "ready");
    let seen = server.seen();
    assert_eq!((seen.logins, seen.scripts.len()), (1, 1));
    assert_eq!(seen.deleted, 1);
    assert!(purposes(&state)[0].contains("over WinRM, HTTPS"));
}

/// A certificate that does not hold is sent no login, and neither HTTP nor
/// SSH is tried in its place.
#[tokio::test]
async fn a_certificate_that_does_not_hold_is_sent_no_login() {
    for (shows, trusted) in [
        (Shows::AnotherName, true),
        (Shows::Expired, true),
        (Shows::Valid, false),
    ] {
        let state = desk("https");
        let server = Fake::https(LOGIN, PASSWORD, Says::ok("ready"), shows).await;
        let authority = server.authority.clone().filter(|_| trusted);
        way::seam::set(&state, server.port, authority);
        let ssh = super::fake::Fake::start(LOGIN, PASSWORD, super::fake::Says::ok("no")).await;
        seam::arrive(&state, &ssh);
        let said = asked(&state, get_date()).await.unwrap_err();
        assert!(said.contains("did not try"), "{shows:?}: {said}");
        let seen = server.seen();
        assert_eq!((seen.logins, seen.requests.len()), (0, 0), "{shows:?}");
        assert_eq!(ssh.seen().connections, 0, "{shows:?}");
    }
}

/// A certificate this computer does not accept waits for the person; the
/// login goes once they approve that one, and not to another shown later.
#[tokio::test]
async fn an_approved_certificate_is_sent_the_login_and_another_is_not() {
    let waiting = |state: &AppState| -> i64 {
        let conn = state.db.lock().unwrap();
        conn.query_row("SELECT count(*) FROM api_certificates_waiting", [], |r| {
            r.get(0)
        })
        .unwrap()
    };
    let state = desk("https");
    let server = Fake::https(LOGIN, PASSWORD, Says::ok("ready"), Shows::AnotherName).await;
    way::seam::set(&state, server.port, None);
    let fingerprint = corelens_winrm::fingerprint(server.certificate.as_ref().unwrap());

    let said = asked(&state, get_date()).await.unwrap_err();
    assert!(
        said.contains(&fingerprint) && said.contains("no login was sent"),
        "{said}"
    );
    let shown = typed(&state, "p1", &found(&state)).await.err().unwrap();
    let shown = for_person(shown);
    assert!(shown.contains("connect again") && !shown.contains("The engineer"));
    assert_eq!(server.seen().requests.len(), 0);

    crate::api_certificates::approve_waiting_for_tests(
        &state,
        "p1",
        "winrm",
        "127.0.0.1",
        5986,
        &fingerprint,
    );
    assert_eq!(asked(&state, get_date()).await.unwrap(), "ready");
    assert_eq!(server.seen().logins, 1);

    // Another machine, or a renewed certificate, at the same address.
    let other = Fake::https(LOGIN, PASSWORD, Says::ok("ready"), Shows::AnotherName).await;
    way::seam::set(&state, other.port, None);
    let said = asked(&state, get_date()).await.unwrap_err();
    assert!(said.contains("another certificate"), "{said}");
    assert!(!for_person(said).contains("the engineer"));
    assert_eq!(other.seen().requests.len(), 0);
    assert_eq!(
        waiting(&state),
        0,
        "it is not offered in the old one's place"
    );
}

/// Approving a WinRM certificate approves no SSH host key, and the other way.
#[tokio::test]
async fn a_certificate_approved_for_winrm_is_no_approval_over_ssh() {
    let state = desk("https");
    own_login(&state, "");
    let server = Fake::https(LOGIN, PASSWORD, Says::ok("ready"), Shows::AnotherName).await;
    way::seam::set(&state, server.port, None);
    asked(&state, get_date()).await.unwrap_err();
    let fingerprint = corelens_winrm::fingerprint(server.certificate.as_ref().unwrap());
    crate::api_certificates::approve_waiting_for_tests(
        &state,
        "p1",
        "winrm",
        "127.0.0.1",
        5986,
        &fingerprint,
    );
    choose(&state, "ssh");
    assert!(approved_for_a_plan(&state, &found(&state)).is_err());
}

#[tokio::test]
async fn a_server_set_to_http_says_so_with_what_it_read() {
    let state = desk("http");
    let server = Fake::http(LOGIN, PASSWORD, Says::ok("ready\r\n")).await;
    way::seam::set(&state, server.port, None);
    let said = asked(&state, get_date()).await.unwrap();
    assert!(
        said.starts_with("ready") && said.contains(way::HTTP_WARNING),
        "{said}"
    );
    assert!(purposes(&state)[0].contains("unencrypted HTTP"));
}

/// Nothing says who answers over HTTP: a login that is not the server's own
/// is not sent there, whether it is the only one saved, one a call names, or
/// one for the terminal. Over HTTPS the certificate says who answers.
#[tokio::test]
async fn over_http_only_the_servers_own_login_is_sent() {
    let state = desk("http");
    own_login(&state, "");
    let server = Fake::http(LOGIN, PASSWORD, Says::ok("ready")).await;
    way::seam::set(&state, server.port, None);
    let named = json!({ "target": "SRV1", "command": "Get-Date", "login": "server reader" });
    for arguments in [get_date(), named.clone()] {
        let said = asked(&state, arguments).await.unwrap_err();
        assert!(said.contains(way::HTTP_OWN_LOGIN), "{said}");
    }
    let shell = typed(&state, "p1", &found(&state)).await.err().unwrap();
    assert!(shell.contains("no login was sent"), "{shell}");
    assert_eq!(server.seen().connections, 0);
    assert!(purposes(&state).is_empty(), "no use of a login not sent");
    // The same login, once it is the server's own.
    own_login(&state, "cred-windows");
    assert!(asked(&state, named).await.is_ok());

    let state = desk("https");
    own_login(&state, "");
    let server = Fake::https(LOGIN, PASSWORD, Says::ok("ready"), Shows::Valid).await;
    way::seam::set(&state, server.port, server.authority.clone());
    assert_eq!(asked(&state, get_date()).await.unwrap(), "ready");
}

/// The setting of one server is another's nowhere, and what cannot be read
/// is SSH.
#[tokio::test]
async fn anything_but_a_choice_for_this_server_is_ssh() {
    let state = desk("https");
    for kept in [
        "",
        "not json",
        r#"{"192.0.2.9":"http"}"#,
        r#"{"127.0.0.1":"telnet"}"#,
        r#"["127.0.0.1"]"#,
        r#"{"127.0.0.1":1}"#,
    ] {
        {
            let conn = state.db.lock().unwrap();
            crate::db::set_project_setting(&conn, "p1", way::SERVERS, Some(kept)).unwrap();
        }
        assert_eq!(found(&state).over, Over::Ssh, "{kept}");
        assert_eq!(found(&state).port, 22, "{kept}");
    }
    assert!(crate::db::is_project_key(way::SERVERS));
    assert!(crate::commands::SETTABLE.contains(&way::SERVERS));
}

#[tokio::test]
async fn a_login_refused_over_winrm_is_not_sent_again_by_either_way() {
    let state = desk("http");
    let server = Fake::http(LOGIN, "another-not-real-word", Says::ok("")).await;
    way::seam::set(&state, server.port, None);
    let said = asked(&state, get_date()).await.unwrap_err();
    assert!(said.contains("refused this login"), "{said}");
    let connections = server.seen().connections;
    let again = asked(&state, get_date()).await.unwrap_err();
    assert!(again.contains("refused earlier"), "{again}");
    assert_eq!(server.seen().connections, connections);
    choose(&state, "ssh");
    let over_ssh = asked(&state, get_date()).await.unwrap_err();
    assert!(over_ssh.contains("refused earlier"), "{over_ssh}");
}

/// What was approved for one way is not sent by another.
#[tokio::test]
async fn a_read_approved_for_another_way_is_not_sent() {
    let state = desk("http");
    let server = Fake::http(LOGIN, PASSWORD, Says::ok("ready")).await;
    way::seam::set(&state, server.port, None);
    let quiet = |_: &Activity| {};
    let silent = |_: &crate::mcp::changes::Change| {};
    let host = Host {
        state: &state,
        templates: None,
        ssh_port: 0,
        emit: &quiet,
        changes: None,
        emit_change: &silent,
        source: Source::Plan {
            id: "plan-1".into(),
        },
        app: None,
    };
    for over in [Over::Ssh, Over::Https] {
        let approved = Way { over, port: 5985 };
        let said = read_at(&host, "p1", &get_date(), Some(approved))
            .await
            .result
            .unwrap_err();
        assert!(
            said.contains("another way") && said.contains("Propose the plan again"),
            "{said}"
        );
    }
    assert_eq!(server.seen().connections, 0);
}

/// A script over WinRM that nobody waits for is ended on the server.
#[tokio::test]
async fn a_script_over_winrm_is_ended_when_the_application_goes() {
    let state = desk("http");
    let server = Fake::http(LOGIN, PASSWORD, Says::ok("")).await;
    way::seam::set(&state, server.port, None);
    let link = open(&state, "p1", &found(&state), "Test").await.unwrap();
    let run = carried(link, "Start-Sleep 600".into(), Vec::new(), READ);
    let (out, left) = tokio::join!(run, async {
        while server.seen().scripts.is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        end_all(Duration::from_secs(20)).await
    });
    assert_eq!(left, 0);
    let out = out.unwrap();
    assert_eq!(out.ended, Some(Ended::Stopped));
    assert!(!out.left_running);
    assert_eq!(server.seen().terminated, 1);
}

/// The terminal's session over WinRM is typed into and ended there.
#[tokio::test]
async fn a_terminal_session_over_winrm_is_ended_on_its_server() {
    let state = desk("http");
    let server = Fake::http(LOGIN, PASSWORD, Says::ok("")).await;
    way::seam::set(&state, server.port, None);
    let mut session = typed(&state, "p1", &found(&state)).await.unwrap();
    session.send(b"Get-Date\r");
    let mut shown = String::new();
    while !shown.contains("ran: Get-Date") {
        let piece = session.read().await.expect("it is still open");
        shown.push_str(&String::from_utf8_lossy(&piece));
    }
    assert!(shown.contains("Unencrypted HTTP"), "{shown}");
    session.close().await;
    assert_eq!(server.seen().deleted, 1);
}
