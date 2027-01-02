//! How a Windows server is reached, against a fake one: over SSH with its
//! host key checked, one login sent once, the script on PowerShell's
//! standard input, a secret handed over before it, and a script that is
//! given up on ended on the server.

use std::sync::Arc;

use corelens_discover::hostkeys::HostKeyStore;
use serde_json::{json, Value};
use zeroize::Zeroizing;

use super::fake::{Fake, Says, Takes};
use super::session::Secret;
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
async fn settled(server: &Fake) -> super::fake::Seen {
    tokio::time::sleep(Duration::from_millis(150)).await;
    server.seen()
}

fn store() -> Arc<std::sync::Mutex<HostKeyStore>> {
    Arc::new(std::sync::Mutex::new(HostKeyStore::new()))
}

async fn signed_in(server: &Fake) -> Session {
    Session::connect(
        "127.0.0.1",
        crate::device_port::ssh_options(server.port),
        LOGIN,
        PASSWORD,
        store(),
    )
    .await
    .unwrap()
}

fn secret(name: &str, value: &str) -> Secret {
    Secret {
        name: name.into(),
        value: Zeroizing::new(value.into()),
    }
}

/// A machine nobody approved is sent no login, whoever asks: its key waits
/// for the engineer, and once approved it is signed in to. An SSH host key
/// kept already is no approval, since a switch has one as well.
#[tokio::test]
async fn a_windows_login_goes_only_to_a_machine_the_engineer_approved() {
    let state = desk();
    let server = Fake::start(LOGIN, PASSWORD, Says::ok("ready\r\n")).await;
    seam::set(&state, server.port);
    let key = |said: &str| {
        said.split_whitespace()
            .find(|w| w.starts_with("SHA256:"))
            .expect("the key is named")
            .trim_end_matches('.')
            .to_string()
    };
    let said = asked(&state, get_date()).await.unwrap_err();
    assert!(said.contains("not been approved"), "{said}");
    let found = server_of(&state, "p1", "SRV1", None).unwrap();
    let shelled = shell(&state, "p1", &found, 80, 24).await.err().unwrap();
    assert_eq!(key(&shelled), key(&said));
    assert!(approved_for_a_plan(&state, &found).is_err());
    let seen = settled(&server).await;
    assert_eq!((seen.logins, seen.refused, seen.shells), (0, 0, 0));
    assert!(purposes(&state).is_empty(), "no use of a login not sent");

    // Its key kept as any device's is: still no approval.
    {
        let conn = state.db.lock().unwrap();
        let id = corelens_discover::hostkeys::host_id("127.0.0.1", server.port);
        crate::db::remember_host_key(&conn, "p1", &id, &key(&said), 1).unwrap();
    }
    assert!(asked(&state, get_date())
        .await
        .unwrap_err()
        .contains("not been approved"));
    let seen = settled(&server).await;
    assert_eq!((seen.logins, seen.refused), (0, 0));

    crate::api_certificates::approve_for_tests(&state, "p1", "127.0.0.1", server.port, &key(&said));
    assert!(approved_for_a_plan(&state, &found).is_ok());
    assert_eq!(asked(&state, get_date()).await.unwrap(), "ready");
}

/// A read that would have the server sign in elsewhere is not sent unless
/// that computer is a device of the project.
#[tokio::test]
async fn a_read_signs_in_to_no_computer_outside_the_project() {
    let state = desk();
    let server = Fake::start(LOGIN, PASSWORD, Says::ok("ready\r\n")).await;
    seam::arrive(&state, &server);
    for command in [
        "Get-ADUser jo -Server dc-9.example.net",
        "certutil -config DC-9\\EXAMPLE-CA -cainfo",
    ] {
        let said = asked(&state, json!({ "target": "SRV1", "command": command }))
            .await
            .unwrap_err();
        assert!(said.contains("not a device of this project"), "{said}");
    }
    // The name of a device of the project in another domain is not its.
    let elsewhere =
        json!({ "target": "SRV1", "command": "Get-ADUser jo -Server SRV1.other.example.net" });
    let said = asked(&state, elsewhere).await.unwrap_err();
    assert!(said.contains("sign in to"), "{said}");
    assert!(settled(&server).await.scripts.is_empty());
    let inside = json!({ "target": "SRV1", "command": "Get-ADUser jo -Server SRV1" });
    assert!(asked(&state, inside).await.is_ok());
}

/// The device's own login is an SSH login, and a server is never signed in
/// to with one: without a login saved for Windows servers nothing is sent.
#[tokio::test]
async fn a_devices_ssh_login_is_never_sent_to_it_as_a_windows_login() {
    let state = Box::new(crate::mcp::roundtrip::app_state_as("SRV1", true));
    let server = Fake::start(LOGIN, PASSWORD, Says::ok("ready\r\n")).await;
    seam::set(&state, server.port);
    let said = asked(&state, get_date()).await.unwrap_err();
    assert!(said.contains("No Windows login is saved"), "{said}");
    let seen = settled(&server).await;
    assert_eq!((seen.connections, seen.logins, seen.refused), (0, 0, 0));
}

#[tokio::test]
async fn a_server_is_read_over_ssh_and_its_key_is_remembered() {
    let state = desk();
    let server = Fake::start(LOGIN, PASSWORD, Says::ok("ready\r\n")).await;
    seam::arrive(&state, &server);
    let said = asked(&state, get_date()).await.unwrap();
    assert_eq!(said, "ready");
    let seen = settled(&server).await;
    assert_eq!((seen.logins, seen.refused), (1, 0));
    // The shell is asked which it is, and one PowerShell is started in
    // its form by a line that is the same for every script; the script is
    // as it was written, inside the block on standard input.
    assert_eq!(
        seen.command_lines,
        [
            "echo %OS% $PSVersionTable.PSVersion.Major",
            "powershell.exe -NoProfile -NonInteractive -Command '[Console]::InputEncoding = New-Object System.Text.UTF8Encoding $false; [Console]::Out.WriteLine(''corelens: ready''); powershell.exe -NoProfile -NonInteractive -Command -; exit $LASTEXITCODE'; exit $LASTEXITCODE"
        ]
    );
    assert_eq!(seen.scripts, ["Get-Date"]);
    assert!(seen.secrets.is_empty());
    assert!(
        purposes(&state).iter().any(|p| p.contains("(over SSH)")),
        "{:?}",
        purposes(&state)
    );
    // The key it showed is the project's to check the next time.
    let known = crate::discovery::load_host_keys(&state).unwrap();
    assert!(known
        .lock()
        .unwrap()
        .known("127.0.0.1", server.port)
        .is_some());
}

#[tokio::test]
async fn a_server_whose_key_is_not_the_one_remembered_is_sent_no_login() {
    let server = Fake::start(LOGIN, PASSWORD, Says::ok("ready\r\n")).await;
    let known = store();
    known.lock().unwrap().remember(
        "127.0.0.1",
        server.port,
        "SHA256:not-the-key-this-server-shows",
    );
    let refused = Session::connect(
        "127.0.0.1",
        crate::device_port::ssh_options(server.port),
        LOGIN,
        PASSWORD,
        known,
    )
    .await
    .err()
    .expect("no session");
    assert!(
        matches!(
            refused,
            Failed::Ssh(corelens_discover::ssh::SshError::HostKeyChanged(_))
        ),
        "{refused}"
    );
    let seen = settled(&server).await;
    assert_eq!((seen.logins, seen.refused), (0, 0));
    assert!(seen.command_lines.is_empty());
}

#[tokio::test]
async fn a_refused_login_is_sent_once_and_not_again() {
    let state = desk();
    let server = Fake::start(LOGIN, "another-fixture-password", Says::ok("ready\r\n")).await;
    seam::arrive(&state, &server);
    let first = asked(&state, get_date()).await.unwrap_err();
    assert!(
        first.contains("refused this login") && first.contains("tried once"),
        "{first}"
    );
    assert!(!first.contains(PASSWORD));
    let again = asked(&state, get_date()).await.unwrap_err();
    assert!(again.contains("was refused earlier"), "{again}");
    let seen = settled(&server).await;
    assert_eq!((seen.logins, seen.refused), (0, 1));
    assert!(seen.command_lines.is_empty());
}

/// The terminal's session on a server is signed in to as a read is: with
/// the login saved for Windows servers, once, and a refusal is kept.
#[tokio::test]
async fn a_terminal_session_on_a_server_is_signed_in_to_with_its_windows_login_once() {
    let state = desk();
    let server = Fake::start(LOGIN, PASSWORD, Says::ok("")).await;
    seam::arrive(&state, &server);
    let found = server_of(&state, "p1", "SRV1", None).unwrap();
    let mut opened = shell(&state, "p1", &found, 100, 30).await.unwrap();
    let mut shown = String::new();
    while !shown.contains("PS C:") {
        let piece = tokio::time::timeout(Duration::from_secs(10), opened.read())
            .await
            .expect("the prompt")
            .expect("an open session");
        shown.push_str(&String::from_utf8_lossy(&piece));
    }
    opened.close().await;
    let seen = settled(&server).await;
    assert_eq!((seen.logins, seen.refused, seen.shells), (1, 0, 1));
    assert!(seen.command_lines.is_empty());
    assert!(
        purposes(&state)
            .iter()
            .any(|p| p.contains("Terminal session on a Windows server")),
        "{:?}",
        purposes(&state)
    );

    // Refused: said once, the login is not sent a second time, and no
    // other login of the project follows it.
    let other = Fake::start(LOGIN, "another-fixture-password", Says::ok("")).await;
    seam::arrive(&state, &other);
    let first = shell(&state, "p1", &found, 100, 30).await.err().unwrap();
    assert!(first.contains("refused this login"), "{first}");
    let again = shell(&state, "p1", &found, 100, 30).await.err().unwrap();
    assert!(again.contains("was refused earlier"), "{again}");
    let seen = settled(&other).await;
    assert_eq!((seen.logins, seen.refused, seen.shells), (0, 1, 0));
}

#[tokio::test]
async fn where_nothing_answers_the_way_to_switch_ssh_on_is_said() {
    let state = desk();
    seam::set(&state, closed());
    let said = asked(&state, get_date()).await.unwrap_err();
    for part in ["OpenSSH Server", "sshd", "How to use Corelens"] {
        assert!(said.contains(part), "{said}");
    }
}

#[tokio::test]
async fn a_script_that_fails_is_told_with_its_own_code_whatever_the_shell() {
    for shell in [Takes::PowerShell, Takes::Cmd] {
        let says = Says {
            stdout: "half\r\n".into(),
            stderr: "Cannot find an object\r\n".into(),
            code: 7,
        };
        let server = Fake::start_as(LOGIN, PASSWORD, says, shell).await;
        let mut s = signed_in(&server).await;
        let out = s
            .run("Get-Example", &[], READ, &mut Stop::never())
            .await
            .unwrap();
        assert_eq!(out.code, Some(7), "{shell:?}");
        assert!(out.started && out.ended.is_none());
        assert_eq!(out.stdout, "half\n");
        assert_eq!(out.stderr, "Cannot find an object\n");
        let failed = told(&out, READ).unwrap_err();
        assert!(failed.contains("code 7") && failed.contains("Cannot find an object"));
    }
}

#[tokio::test]
async fn a_secret_is_handed_over_before_the_script_and_is_no_part_of_it() {
    let value = "not-a-real % ^ & \" ! caf\u{e9}";
    for (shell, quote) in [(Takes::PowerShell, '\''), (Takes::Cmd, '"')] {
        let server = Fake::start_as(LOGIN, PASSWORD, Says::ok("done\r\n"), shell).await;
        let mut s = signed_in(&server).await;
        let out = s
            .run(
                "Set-Example -Password $Secret1 -Other $Secret2",
                &[
                    secret("Secret1", value),
                    secret("Secret2", "another-fixture"),
                ],
                READ,
                &mut Stop::never(),
            )
            .await
            .unwrap();
        assert_eq!((out.code, out.stdout.as_str()), (Some(0), "done\n"));
        let seen = settled(&server).await;
        assert_eq!(
            seen.secrets,
            [
                ("Secret1".to_string(), value.to_string()),
                ("Secret2".to_string(), "another-fixture".to_string())
            ]
        );
        // Nothing of the script was in the pipe before the line that
        // says the secrets are held.
        assert!(!seen.early, "{shell:?}");
        // The shell was asked once, and the starting line is in its form.
        assert_eq!(seen.command_lines.len(), 2, "{:?}", seen.command_lines);
        assert_eq!(
            seen.command_lines[0],
            "echo %OS% $PSVersionTable.PSVersion.Major"
        );
        assert!(
            seen.command_lines[1].contains(&format!("-Command {quote}[Console]::InputEncoding"))
        );
        // No value is on a line a process list or a log would show, or
        // in the script's own text.
        for sent in seen.command_lines.iter().chain(&seen.stdin) {
            for never in [value, "not-a-real", "another-fixture"] {
                assert!(!sent.contains(never), "{sent}");
            }
        }
        // A second script on the same session does not ask again.
        s.run(
            "Set-Example $Secret1",
            &[secret("Secret1", value)],
            READ,
            &mut Stop::never(),
        )
        .await
        .unwrap();
        assert_eq!(settled(&server).await.command_lines.len(), 3);
    }
}

#[tokio::test]
async fn a_secret_is_not_sent_through_a_shell_that_is_not_known() {
    let server = Fake::start_as(LOGIN, PASSWORD, Says::ok("done\r\n"), Takes::Other).await;
    let mut s = signed_in(&server).await;
    let refused = s
        .run(
            "Set-Example $Secret1",
            &[secret("Secret1", "not-a-real-value")],
            READ,
            &mut Stop::never(),
        )
        .await
        .expect_err("not sent");
    assert!(matches!(refused, Failed::Shell(_)), "{refused}");
    let said = refused.to_string();
    assert!(said.contains("neither cmd.exe nor PowerShell") && !said.contains("not-a-real"));
    let seen = settled(&server).await;
    assert!(
        seen.secrets.is_empty() && seen.scripts.is_empty(),
        "{seen:?}"
    );
    // A script with no secret, in ASCII, goes by the line that reads the
    // same to any shell and runs all the same.
    assert_eq!(
        s.run("Get-Date", &[], READ, &mut Stop::never())
            .await
            .unwrap()
            .code,
        Some(0)
    );
    assert_eq!(
        settled(&server).await.command_lines.last().unwrap(),
        "powershell.exe -NoProfile -NonInteractive -Command -"
    );
    // One with letters outside ASCII is not sent where they may not
    // arrive as they were written.
    let refused = s
        .run(
            "Get-ADUser -Filter \"Name -eq 'Z\u{f6}e'\"",
            &[],
            READ,
            &mut Stop::never(),
        )
        .await
        .expect_err("not sent");
    assert!(matches!(refused, Failed::Shell(_)), "{refused}");
    assert_eq!(settled(&server).await.scripts, ["Get-Date"]);
}

/// A script with letters outside ASCII reaches PowerShell as it was
/// written: the line that starts PowerShell has its input read as UTF-8.
#[tokio::test]
async fn a_script_outside_ascii_arrives_as_it_was_written() {
    let asked = "Get-ADUser -Filter \"Name -eq 'Z\u{f6}e \u{65e5}\u{672c}'\"";
    for shell in [Takes::PowerShell, Takes::Cmd] {
        let server = Fake::start_as(LOGIN, PASSWORD, Says::ok("ok\r\n"), shell).await;
        let mut s = signed_in(&server).await;
        assert_eq!(
            s.run(asked, &[], READ, &mut Stop::never())
                .await
                .unwrap()
                .code,
            Some(0)
        );
        let seen = settled(&server).await;
        assert_eq!(seen.scripts, [asked], "{shell:?}");
        assert!(seen.command_lines[1]
            .contains("[Console]::InputEncoding = New-Object System.Text.UTF8Encoding $false"));
    }
}

#[tokio::test]
async fn a_secret_that_did_not_reach_the_script_ends_it_before_its_first_line() {
    let server = Fake::start(LOGIN, PASSWORD, Says::ok("done\r\n")).await;
    server.lose_secrets();
    let mut s = signed_in(&server).await;
    let out = s
        .run(
            "Set-Example $Secret1",
            &[secret("Secret1", "not-a-real-value")],
            READ,
            &mut Stop::never(),
        )
        .await
        .unwrap();
    assert!(!out.started);
    assert!(out.code.is_some_and(|c| c != 0), "{out:?}");
    assert!(out.stderr.contains("the secret did not reach the server"));
    assert!(settled(&server).await.scripts.is_empty());
}

#[tokio::test]
async fn a_script_that_outlasts_its_limit_is_ended_on_the_server() {
    let server = Fake::start(LOGIN, PASSWORD, Says::ok("never\r\n")).await;
    server.hang();
    let mut s = signed_in(&server).await;
    let out = s
        .run(
            "Start-Sleep 600",
            &[],
            Duration::from_millis(400),
            &mut Stop::never(),
        )
        .await
        .unwrap();
    assert_eq!((out.ended, out.code), (Some(Ended::TooLong), None));
    assert!(out.started && !out.left_running);
    let seen = settled(&server).await;
    // Ended by the number its first line gave, and nothing is left.
    assert_eq!(seen.ended.len(), 1);
    assert!(seen.running.is_empty(), "{seen:?}");
    assert!(seen.command_lines.contains(&format!(
        "taskkill /T /F /PID {}; exit $LASTEXITCODE",
        seen.ended[0]
    )));
    let said = told(&out, Duration::from_secs(1)).unwrap_err();
    assert!(said.contains("ended it on the server") && !said.contains("may still be running"));
}

/// Whether the process is gone is told by the exit status of what ended
/// it, not by its words: a server speaks its own language, and through
/// either shell.
#[tokio::test]
async fn a_script_is_known_to_be_ended_on_a_server_that_speaks_another_language() {
    for shell in [Takes::PowerShell, Takes::Cmd] {
        let server = Fake::start_as(LOGIN, PASSWORD, Says::ok(""), shell).await;
        server.hang();
        server.speak_another_language();
        let mut s = signed_in(&server).await;
        let out = s
            .run(
                "Start-Sleep 600",
                &[],
                Duration::from_millis(400),
                &mut Stop::never(),
            )
            .await
            .unwrap();
        assert_eq!(out.ended, Some(Ended::TooLong), "{shell:?}");
        assert!(!out.left_running, "{shell:?}");
        let seen = settled(&server).await;
        assert!(seen.running.is_empty() && seen.ended.len() == 1, "{seen:?}");
    }
}

/// A server on which what ends a process says nothing of how it went is
/// not said to have ended it.
#[tokio::test]
async fn a_process_that_was_not_there_to_end_is_known_gone_and_an_unknown_end_is_not() {
    use super::script::{ended_by, DefaultShell};
    let server = Fake::start(LOGIN, PASSWORD, Says::ok("")).await;
    let s = signed_in(&server).await;
    // No process of that number: the status says so, through PowerShell
    // only because the line gives the program's code on itself.
    let line = super::script::end_line(Some(&DefaultShell::PowerShell), 99_999);
    let (_, status) = Session::ask_for_tests(&s, &line).await;
    assert_eq!(status, Some(128));
    assert!(ended_by(status));
    let (_, status) = Session::ask_for_tests(&s, "taskkill /T /F /PID 99999").await;
    assert_eq!(status, Some(1), "PowerShell made 1 of it");
    assert!(!ended_by(status));
}

/// The connection goes while the script runs: no exit status came, so it
/// may be running still. Corelens signs in again and ends it by the
/// number its first line gave, and says what happened.
#[tokio::test]
async fn a_script_whose_connection_is_lost_is_ended_over_a_new_one() {
    let server = Fake::start(LOGIN, PASSWORD, Says::ok("never\r\n")).await;
    server.hang();
    let mut s = signed_in(&server).await;
    let cutting = async {
        while server.seen().running.is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        server.cut().await;
    };
    let mut never = Stop::never();
    let (out, ()) = tokio::join!(s.run("Start-Sleep 600", &[], READ, &mut never), cutting);
    let out = out.unwrap();
    assert_eq!((out.ended, out.code), (Some(Ended::Lost), None));
    assert!(out.started && !out.left_running, "{out:?}");
    let seen = settled(&server).await;
    assert_eq!(seen.ended.len(), 1, "{seen:?}");
    assert!(seen.running.is_empty(), "{seen:?}");
    // The first connection, and the one it was ended over.
    assert_eq!(seen.connections, 2);
    let said = told(&out, READ).unwrap_err();
    assert!(
        said.contains("connection to the server was lost")
            && said.contains("ended it there")
            && !said.contains("may still be running"),
        "{said}"
    );
}

/// A change whose connection is lost is not said never to have run, and
/// is not a plain failure: the step keeps that it was sent, and its
/// message says what became of the script.
#[tokio::test]
async fn a_change_whose_connection_is_lost_says_so_and_stays_sent() {
    let state = desk();
    let server = Fake::start(LOGIN, PASSWORD, Says::ok("")).await;
    server.hang();
    seam::arrive(&state, &server);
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
    let mut reached = Vec::new();
    let mut note = |r| reached.push(r);
    let cutting = async {
        while server.seen().running.is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        server.cut().await;
    };
    let (said, ()) = tokio::join!(
        change(
            &host,
            "p1",
            "SRV1",
            None,
            Way {
                over: Over::Ssh,
                port: 22,
            },
            "Set-Example",
            Vec::new(),
            READ,
            &mut note,
        ),
        cutting
    );
    let said = said.unwrap_err();
    assert!(
        said.contains("connection to the server was lost") && said.contains("ended it there"),
        "{said}"
    );
    assert_eq!(reached, [true], "sent, and not unsaid");
    assert!(settled(&server).await.running.is_empty());
}

/// The line that says PowerShell is ready is read through its end, and
/// the script's first line is found wherever a line begins: neither the
/// end of that line arriving late nor what a shell wrote first makes a
/// script that ran one that never started.
#[tokio::test]
async fn a_script_that_ran_is_never_taken_for_one_that_did_not_start() {
    let server = Fake::start(LOGIN, PASSWORD, Says::ok("done\r\n")).await;
    server.say_ready_in_two();
    let mut s = signed_in(&server).await;
    let out = s
        .run("Set-Example", &[], READ, &mut Stop::never())
        .await
        .unwrap();
    assert!(out.started, "{out:?}");
    assert_eq!((out.code, out.stdout.as_str()), (Some(0), "done\n"));
    s.close().await;

    for shell in [Takes::PowerShell, Takes::Other] {
        let server = Fake::start_as(LOGIN, PASSWORD, Says::ok("done\r\n"), shell).await;
        server.write_first("Welcome to this server\r\n");
        let mut s = signed_in(&server).await;
        let out = s
            .run("Set-Example", &[], READ, &mut Stop::never())
            .await
            .unwrap();
        assert!(out.started, "{shell:?}: {out:?}");
        assert_eq!(out.code, Some(0), "{shell:?}");
        assert_eq!(out.stdout, "Welcome to this server\ndone\n", "{shell:?}");
        s.close().await;
    }
}

/// The chat's Stop drops the turn that asked for a read. The script is
/// not left running on the server with nothing waiting for it: it is
/// ended there.
#[tokio::test]
async fn a_read_nobody_waits_for_any_more_is_ended_on_the_server() {
    let state = desk();
    let server = Fake::start(LOGIN, PASSWORD, Says::ok("")).await;
    server.hang();
    seam::arrive(&state, &server);
    {
        let mut reading = Box::pin(asked(&state, get_date()));
        let running = async {
            while server.seen().running.is_empty() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::select! {
            said = &mut reading => panic!("it never ends by itself: {said:?}"),
            () = running => {}
        }
        // Dropped here, as a turn that is stopped is.
    }
    // Nothing more is asked of it here: the drop alone ends the script.
    for _ in 0..500 {
        if server.seen().running.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let seen = server.seen();
    assert_eq!(seen.ended.len(), 1, "{seen:?}");
    assert!(seen.running.is_empty(), "{seen:?}");
}

/// The application goes while a script runs: every running script is
/// given up and ended on its server before it does.
#[tokio::test]
async fn a_script_running_when_the_application_goes_is_ended_on_the_server() {
    let state = desk();
    let server = Fake::start(LOGIN, PASSWORD, Says::ok("")).await;
    server.hang();
    seam::arrive(&state, &server);
    let leaving = async {
        while server.seen().running.is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        end_all(Duration::from_secs(10)).await
    };
    let (said, left) = tokio::join!(asked(&state, get_date()), leaving);
    assert_eq!(left, 0);
    let said = said.unwrap_err();
    assert!(
        said.contains("given up on") && said.contains("ended it on the server"),
        "{said}"
    );
    let seen = server.seen();
    assert_eq!(seen.ended.len(), 1, "{seen:?}");
    assert!(seen.running.is_empty(), "{seen:?}");
}

/// A script whose exit status has come is over. What it wrote may still
/// be arriving, and more of it than is read: it is not ended then, since
/// the number of its process may be another's by now, and it is told as
/// the command that ran which it is.
#[tokio::test]
async fn a_script_that_has_ended_is_not_ended_again_for_writing_much() {
    let much = "0123456789abcdef".repeat(300_000);
    let server = Fake::start(LOGIN, PASSWORD, Says::ok(&format!("{much}\r\n"))).await;
    server.say_the_status_first();
    let mut s = signed_in(&server).await;
    let out = s
        .run("Get-Example", &[], READ, &mut Stop::never())
        .await
        .unwrap();
    assert_eq!((out.ended, out.code), (None, Some(0)), "ended by itself");
    assert!(out.cut && out.started && !out.left_running);
    let seen = settled(&server).await;
    assert!(seen.ended.is_empty(), "nothing was ended: {:?}", seen.ended);
    let said = told(&out, READ).unwrap();
    assert!(
        said.contains("ran to its end"),
        "{}",
        &said[said.len() - 200..]
    );
}

/// A script can write a line that reads like the one the block writes
/// last. Where the channel says the script failed, such a line saying it
/// did not is not believed.
#[tokio::test]
async fn a_line_that_reads_like_the_last_one_does_not_make_a_failure_a_success() {
    let says = Says {
        stdout: "half\r\ncorelens: the script ended 0\r\n".into(),
        stderr: String::new(),
        code: 5,
    };
    for (shell, status) in [(Takes::PowerShell, 1), (Takes::Cmd, 5)] {
        let server = Fake::start_as(LOGIN, PASSWORD, says.clone(), shell).await;
        server.end_without_the_last_line();
        let mut s = signed_in(&server).await;
        let out = s
            .run("Get-Example", &[], READ, &mut Stop::never())
            .await
            .unwrap();
        assert_eq!(out.code, Some(status), "{shell:?}");
        assert!(out.stdout.contains("corelens: the script ended 0"));
        assert!(told(&out, READ).is_err());
    }
}

/// A server that takes no password names the ways it does take, and a
/// password is not among them: it is sent none. That is no refusal of
/// the login, which is not kept as one, and it is said as what it is.
#[tokio::test]
async fn a_server_that_takes_no_password_has_refused_nothing() {
    let state = desk();
    let server = Fake::start_taking_no_password(LOGIN, PASSWORD).await;
    seam::arrive(&state, &server);
    for _ in 0..2 {
        let said = asked(&state, get_date()).await.unwrap_err();
        assert!(
            said.contains("does not accept a password login")
                && said.contains("publickey")
                && said.contains("password was not sent"),
            "{said}"
        );
        assert!(!said.contains("refused"), "{said}");
    }
    let seen = settled(&server).await;
    assert_eq!((seen.connections, seen.logins, seen.refused), (2, 0, 0));
}

#[test]
fn the_reads_arguments_name_no_way_to_reach_a_server() {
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
        // A plan's steps and the read name no transport of their own: the
        // device in the project says where its server is.
        if tool.name.contains("windows") || tool.name.contains("plan") {
            for word in ["\"transport\"", "\"http\"", "allow_http"] {
                assert!(!schema.contains(word), "{}: {word}", tool.name);
            }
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
        left_running: false,
        cut: false,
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
