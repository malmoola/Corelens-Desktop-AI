//! How a Windows server is reached, against a fake one: HTTPS with the
//! certificate checked unless the person allowed HTTP for that server, the
//! warning wherever HTTP is used, and nothing but the project's own
//! setting deciding it.

use corelens_winrm::fake::{Fake, Says, Shows};
use serde_json::{json, Value};

use super::*;
use crate::mcp::fake_device::PASSWORD;
use crate::mcp::{Activity, Source};

/// The name the fixture's saved login signs in with.
const LOGIN: &str = "reader";

/// An application state that stays where it is, as the tests' dial is
/// looked up by it.
fn desk() -> Box<AppState> {
    let state = Box::new(crate::mcp::roundtrip::app_state_as("SRV1", true));
    crate::mcp::roundtrip::save_windows_login(&state);
    state
}

/// The device's own login is an SSH login, and a server is never signed in
/// to with one: without a login saved for Windows servers nothing is sent.
#[tokio::test]
async fn a_devices_ssh_login_is_never_sent_to_it_as_a_windows_login() {
    let state = Box::new(crate::mcp::roundtrip::app_state_as("SRV1", true));
    let https = Fake::https(LOGIN, PASSWORD, Says::ok("ready\r\n"), Shows::Valid).await;
    seam::set(
        &state,
        seam::Dial {
            https: https.port,
            http: closed(),
            authority: https.authority.clone(),
        },
    );
    let said = asked(&state, get_date()).await.unwrap_err();
    assert!(said.contains("No Windows login is saved"), "{said}");
    let seen = settled(&https).await;
    assert_eq!((seen.connections, seen.logins), (0, 0));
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

fn allow(state: &AppState, list: &str) {
    crate::db::set_project_setting(&state.db.lock().unwrap(), "p1", HTTP_SERVERS, Some(list))
        .unwrap();
}

/// A port nothing listens on.
fn closed() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// How the login's uses were written down.
fn purposes(state: &AppState) -> Vec<String> {
    let conn = state.db.lock().unwrap();
    let mut q = conn
        .prepare("SELECT purpose FROM credential_use ORDER BY id")
        .unwrap();
    let rows = q.query_map([], |r| r.get::<_, String>(0)).unwrap();
    rows.collect::<Result<_, _>>().unwrap()
}

/// What a server has received once it has had time to receive it.
async fn settled(server: &Fake) -> corelens_winrm::fake::Seen {
    tokio::time::sleep(Duration::from_millis(150)).await;
    server.seen()
}

#[tokio::test]
async fn a_server_is_read_over_https_with_its_certificate_checked() {
    let state = desk();
    let https = Fake::https(LOGIN, PASSWORD, Says::ok("ready\r\n"), Shows::Valid).await;
    let http = Fake::http(LOGIN, PASSWORD, Says::ok("ready\r\n")).await;
    seam::set(
        &state,
        seam::Dial {
            https: https.port,
            http: http.port,
            authority: https.authority.clone(),
        },
    );
    let said = asked(&state, get_date()).await.unwrap();
    assert_eq!(said, "ready");
    let seen = https.seen();
    assert_eq!((seen.handshakes, seen.logins), (1, 1));
    assert!(seen.channel.is_some() && seen.target.as_deref() == Some("HTTP/127.0.0.1"));
    assert_eq!(seen.scripts, ["Get-Date"]);
    // Nothing was said to the HTTP port, and the record says how it went.
    assert_eq!(settled(&http).await.connections, 0);
    let noted = purposes(&state);
    assert!(
        noted.iter().any(|p| p.ends_with("(over HTTPS)")),
        "{noted:?}"
    );
}

#[tokio::test]
async fn without_the_switch_http_is_never_used_whatever_becomes_of_https() {
    // Nothing listens for HTTPS; an HTTP listener is right there.
    let state = desk();
    let http = Fake::http(LOGIN, PASSWORD, Says::ok("ready\r\n")).await;
    seam::set(
        &state,
        seam::Dial {
            https: closed(),
            http: http.port,
            authority: None,
        },
    );
    let refused = asked(&state, get_date()).await.unwrap_err();
    for part in [
        "HTTPS on port 5986 did not work",
        "did not try HTTP",
        "allow unencrypted HTTP for this one server",
    ] {
        assert!(refused.contains(part), "{refused}");
    }
    assert_eq!(settled(&http).await.connections, 0);

    // HTTPS answers with a certificate this computer does not trust.
    let state = desk();
    let https = Fake::https(LOGIN, PASSWORD, Says::ok("ready\r\n"), Shows::Valid).await;
    seam::set(
        &state,
        seam::Dial {
            https: https.port,
            http: http.port,
            authority: None,
        },
    );
    let refused = asked(&state, get_date()).await.unwrap_err();
    for part in [
        "does not trust",
        "nothing was sent",
        "HTTPS on port 5986 did not work",
        "did not try HTTP",
    ] {
        assert!(refused.contains(part), "{refused}");
    }
    let seen = settled(&https).await;
    assert!(seen.requests.is_empty() && seen.logins == 0, "{seen:?}");
    assert_eq!(http.seen().connections, 0);
    assert!(!refused.contains(PASSWORD));
}

#[tokio::test]
async fn with_the_switch_http_is_used_and_every_answer_carries_the_warning() {
    let state = desk();
    let https = Fake::https(LOGIN, PASSWORD, Says::ok("ready\r\n"), Shows::Valid).await;
    let http = Fake::http(LOGIN, PASSWORD, Says::ok("ready\r\n")).await;
    seam::set(
        &state,
        seam::Dial {
            https: https.port,
            http: http.port,
            authority: https.authority.clone(),
        },
    );
    allow(&state, r#"["127.0.0.1"]"#);
    let said = asked(&state, get_date()).await.unwrap();
    assert!(said.starts_with("ready\n\nUnencrypted HTTP: "), "{said}");
    for part in [
        "over HTTP on port 5985",
        "not protected by a certificate",
        "can capture the login attempt",
        "only on a network you trust",
    ] {
        assert!(said.contains(part), "{said}");
    }
    let seen = http.seen();
    assert_eq!((seen.logins, seen.in_clear), (1, 0));
    assert_eq!(settled(&https).await.connections, 0);
    let noted = purposes(&state);
    assert!(
        noted
            .iter()
            .any(|p| p.ends_with("(over HTTP, not encrypted)")),
        "{noted:?}"
    );

    // A command that fails over HTTP says so as well.
    let state = desk();
    let says = Says {
        stdout: String::new(),
        stderr: "Cannot find an object with identity: 'nobody'".into(),
        code: 1,
    };
    let failing = Fake::http(LOGIN, PASSWORD, says).await;
    seam::set(
        &state,
        seam::Dial {
            https: closed(),
            http: failing.port,
            authority: None,
        },
    );
    allow(&state, r#"["127.0.0.1"]"#);
    let failed = asked(&state, get_date()).await.unwrap_err();
    assert!(
        failed.contains("Cannot find an object") && failed.contains("Unencrypted HTTP: "),
        "{failed}"
    );
}

#[test]
fn http_is_allowed_for_the_listed_server_and_for_no_other() {
    let state = desk();
    let allowed = |address: &str| http_allowed(&state, "p1", address);
    assert!(!allowed("127.0.0.1"));
    assert_eq!(transport_name(&state, "p1", "127.0.0.1"), "https");
    allow(&state, r#"["192.0.2.7", "srv2.example.test"]"#);
    assert!(!allowed("127.0.0.1"));
    assert!(allowed("192.0.2.7") && allowed(" SRV2.example.test"));
    assert!(!allowed("192.0.2.70") && !allowed("") && !allowed("  "));
    // Another project's list is not this one's.
    assert!(!http_allowed(&state, "p2", "192.0.2.7"));
    assert_eq!(transport_name(&state, "p1", "192.0.2.7"), "http");
    // What is not a list of addresses allows nothing.
    for bad in [
        "true",
        "1",
        r#""127.0.0.1""#,
        r#"{"127.0.0.1":true}"#,
        "[",
        "[true]",
    ] {
        allow(&state, bad);
        assert!(!allowed("127.0.0.1"), "{bad}");
    }
}

#[test]
fn the_setting_is_a_projects_own_and_the_window_stores_it() {
    // In the project's table, so it does not follow into another project,
    // and among what the window's settings command takes.
    assert!(crate::db::is_project_key(HTTP_SERVERS));
    assert!(crate::commands::SETTABLE.contains(&HTTP_SERVERS));
    assert_eq!(HTTP_SERVERS, "windowsHttpServers");
}

#[tokio::test]
async fn nothing_the_assistant_can_reach_allows_http() {
    let state = desk();
    let http = Fake::http(LOGIN, PASSWORD, Says::ok("ready\r\n")).await;
    seam::set(
        &state,
        seam::Dial {
            https: closed(),
            http: http.port,
            authority: None,
        },
    );
    // The read takes a target, a command and a login's name, and refuses
    // a call that names anything else.
    for (name, value) in [
        ("transport", json!("http")),
        ("http", json!(true)),
        ("allow_http", json!(true)),
        ("port", json!(5985)),
        (HTTP_SERVERS, json!(["127.0.0.1"])),
    ] {
        let mut arguments = get_date();
        arguments[name] = value;
        assert!(asked(&state, arguments).await.is_err(), "{name}");
    }
    // The device as the document draws it cannot say so either: the
    // document is not where it is kept.
    {
        let conn = state.db.lock().unwrap();
        let mut package = crate::db::load_project(&conn, "p1").unwrap().unwrap();
        let data = &mut package.document["pages"][0]["nodes"][0]["data"];
        for name in ["transport", "allowHttp", "windowsHttp", HTTP_SERVERS] {
            data[name] = json!(true);
        }
        data["winrmPort"] = json!(5985);
        crate::db::upsert_project(&conn, &package).unwrap();
    }
    assert!(asked(&state, get_date()).await.is_err());
    // The assistant's own settings command does not take the key.
    let list = Some(r#"["127.0.0.1"]"#.to_string());
    assert!(crate::ai::set_setting(&state, HTTP_SERVERS.into(), list).is_err());
    assert!(!http_allowed(&state, "p1", "127.0.0.1"));
    assert_eq!(settled(&http).await.connections, 0);

    // No tool's arguments name the setting or a way to reach a server,
    // and the read's are the three it had.
    let read_tool = corelens_mcp::tools::find(READ_TOOL).unwrap();
    let schema = (read_tool.schema)();
    let mut names: Vec<&str> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["command", "login", "target"]);
    assert_eq!(schema["additionalProperties"], json!(false));
    for tool in corelens_mcp::tools::TOOLS {
        let schema = (tool.schema)().to_string();
        for word in [HTTP_SERVERS, "allow_http", "allowHttp"] {
            assert!(!schema.contains(word), "{}: {word}", tool.name);
        }
        // A plan's steps and the read name no transport of their own.
        if tool.name.contains("windows") || tool.name.contains("plan") {
            assert!(!schema.contains("\"transport\""), "{}", tool.name);
        }
    }
}

#[test]
fn a_refusal_by_the_execution_policy_is_said_in_plain_words() {
    let out = Output {
        stdout: String::new(),
        stderr: "Import-Module : File C:\\Modules\\Example\\Example.psm1 cannot be loaded because running scripts is disabled on this system. For more information, see about_Execution_Policies.\n    + CategoryInfo          : SecurityError: (:) [Import-Module], PSSecurityException\n    + FullyQualifiedErrorId : UnauthorizedAccess".into(),
        code: Some(1),
        ended: None,
        started: true,
    };
    let failed = told(&out, READ).unwrap_err();
    for part in [
        "running scripts is disabled",
        "execution policy stopped a script file or a module from loading",
        "does not override it",
        "Get-ExecutionPolicy -List",
    ] {
        assert!(failed.contains(part), "{failed}");
    }
    // Any other failure is left as the server said it.
    let other = Output {
        stderr: "Cannot find path".into(),
        code: Some(1),
        ..Output::default()
    };
    assert!(!told(&other, READ).unwrap_err().contains("execution policy"));
}
