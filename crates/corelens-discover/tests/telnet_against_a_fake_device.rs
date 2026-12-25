//! Drives the telnet client against a server that behaves like a switch.
//!
//! The negotiation and prompt logic are unit-tested in the module; this is
//! the part those cannot cover — that the client answers a real socket in the
//! right order and comes away with a usable session.
//!
//! No real device was available to test against. The exchange below is what a
//! Cisco does on telnet: options first, then a banner, then Username and
//! Password, then a prompt.

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use corelens_discover::ssh::{Credentials, Received, Secret, SshError};
use corelens_discover::telnet::{TelnetDevice, LOGIN_LINE_ENDS, LOGIN_QUIET};

const IAC: u8 = 255;
const DO: u8 = 253;
const WILL: u8 = 251;
const OPT_ECHO: u8 = 1;
const OPT_SGA: u8 = 3;
const OPT_TERMINAL_TYPE: u8 = 24;

/// A switch that wants a password, or one that refuses it.
async fn fake_switch(accept: bool) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();

        // Options first, exactly as a Cisco opens.
        socket
            .write_all(&[
                IAC,
                WILL,
                OPT_ECHO,
                IAC,
                WILL,
                OPT_SGA,
                IAC,
                DO,
                OPT_TERMINAL_TYPE,
            ])
            .await
            .unwrap();
        socket
            .write_all(b"\r\nUnauthorised access prohibited.\r\nUsername: ")
            .await
            .unwrap();

        let mut buf = [0u8; 1024];
        // The client's option replies and the username arrive together or
        // separately; read until a line ends.
        let mut seen = Vec::new();
        while !seen.contains(&b'\n') {
            let n = socket.read(&mut buf).await.unwrap();
            if n == 0 {
                return;
            }
            seen.extend_from_slice(&buf[..n]);
        }
        socket.write_all(b"\r\nPassword: ").await.unwrap();

        seen.clear();
        while !seen.contains(&b'\n') {
            let n = socket.read(&mut buf).await.unwrap();
            if n == 0 {
                return;
            }
            seen.extend_from_slice(&buf[..n]);
        }

        if !accept {
            socket
                .write_all(b"\r\n% Login invalid\r\n\r\nUsername: ")
                .await
                .unwrap();
            // Sit there, as a real device does, waiting for another attempt.
            let _ = socket.read(&mut buf).await;
            return;
        }

        socket.write_all(b"\r\nSW-TELNET>").await.unwrap();

        // Then answer commands until the client goes away.
        loop {
            let n = match socket.read(&mut buf).await {
                Ok(0) | Err(_) => return,
                Ok(n) => n,
            };
            let line = String::from_utf8_lossy(&buf[..n]).trim().to_string();
            let body = match line.as_str() {
                "terminal length 0" => String::new(),
                "enable" => {
                    socket.write_all(b"\r\nPassword: ").await.unwrap();
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    socket.write_all(b"\r\nSW-TELNET#").await.unwrap();
                    continue;
                }
                "show version" => "Cisco IOS Software, C2960X Software\r\n".into(),
                // A configuration in two pieces, the first ending on a line
                // that reads like a prompt; the rest follows a moment later.
                "show running-config" => {
                    socket
                        .write_all(b"show running-config\r\n!\r\nbanner motd ^\r\nBuilding-2#\r\n")
                        .await
                        .unwrap();
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    socket
                        .write_all(b"^\r\ninterface Vlan10\r\n!\r\nend\r\nSW-TELNET>")
                        .await
                        .unwrap();
                    continue;
                }
                // A session the device ends part-way through an answer.
                "show startup-config" => {
                    socket
                        .write_all(
                            b"show startup-config\r\n!\r\nversion 15.2\r\ninterface Vlan10\r\n",
                        )
                        .await
                        .unwrap();
                    return;
                }
                other => format!("% Unknown command: {other}\r\n"),
            };
            let prompt = "SW-TELNET>";
            socket
                .write_all(format!("{line}\r\n{body}{prompt}").as_bytes())
                .await
                .unwrap();
        }
    });

    port
}

fn creds() -> Credentials {
    Credentials {
        username: "netops".into(),
        password: Secret::new("correct-horse"),
        enable_password: Some(Secret::new("enable-me")),
    }
}

#[tokio::test]
async fn logs_in_over_telnet_and_runs_a_command() {
    let port = fake_switch(true).await;
    let mut device = TelnetDevice::connect(
        "127.0.0.1",
        port,
        &creds(),
        Duration::from_secs(5),
        Duration::from_secs(5),
    )
    .await
    .expect("the session should establish");

    assert_eq!(device.hostname(), "SW-TELNET");
    assert!(!device.prompt.enabled, "a telnet login lands in user mode");

    let out = device
        .run("show version")
        .await
        .expect("the command should run");
    assert!(out.contains("Cisco IOS Software"), "got: {out:?}");
    // The echoed command must not be in the output.
    assert!(!out.starts_with("show version"), "the echo leaked: {out:?}");

    device.close().await;
}

/// `enable` asks for a password, which is not a command prompt. The read
/// waited for one all the same, to its timeout, and the device was left at
/// `Password:` to take the next command for the secret.
#[tokio::test]
async fn enable_over_telnet_answers_the_password_it_is_asked_for() {
    let port = fake_switch(true).await;
    let mut device = TelnetDevice::connect(
        "127.0.0.1",
        port,
        &creds(),
        Duration::from_secs(5),
        Duration::from_secs(5),
    )
    .await
    .expect("login should succeed");
    assert!(!device.prompt.enabled);
    let enabled = device
        .enable(creds().enable_password.as_ref())
        .await
        .expect("enable should not fail");
    assert!(
        enabled && device.prompt.enabled,
        "the device should be in privileged mode: {:?}",
        device.prompt
    );
}

#[tokio::test]
async fn a_configuration_is_read_past_a_line_that_only_looks_like_a_prompt() {
    let port = fake_switch(true).await;
    let mut device = TelnetDevice::connect(
        "127.0.0.1",
        port,
        &creds(),
        Duration::from_secs(5),
        Duration::from_secs(5),
    )
    .await
    .expect("the session should establish");

    let config = device
        .run("show running-config")
        .await
        .expect("the command should run");
    assert!(
        config.contains("interface Vlan10"),
        "stopped early: {config:?}"
    );
    assert!(
        config.trim().ends_with("end"),
        "did not reach the end: {config:?}"
    );
    // Nothing of it is left to arrive in front of the next answer.
    let version = device.run("show version").await.unwrap();
    assert!(version.starts_with("Cisco IOS Software"), "{version:?}");

    device.close().await;
}

#[tokio::test]
async fn a_session_that_closes_part_way_through_an_answer_says_so() {
    let port = fake_switch(true).await;
    let mut device = TelnetDevice::connect(
        "127.0.0.1",
        port,
        &creds(),
        Duration::from_secs(5),
        Duration::from_secs(5),
    )
    .await
    .expect("the session should establish");

    let said = device
        .run("show startup-config")
        .await
        .expect_err("a part of an answer is not an answer")
        .to_string();
    assert!(
        said.contains("closed the session") && said.contains("show startup-config"),
        "{said}"
    );

    device.close().await;
}

#[tokio::test]
async fn a_refused_login_is_reported_rather_than_retried_forever() {
    // A device that rejects the credentials asks again. Taking the second
    // prompt for the first would sit there retrying until the timeout.
    let port = fake_switch(false).await;
    let err = TelnetDevice::connect(
        "127.0.0.1",
        port,
        &creds(),
        Duration::from_secs(5),
        Duration::from_secs(5),
    )
    .await
    .map(|_| ())
    .expect_err("a refused login must not succeed");

    assert!(
        matches!(err, SshError::AuthFailed { .. }),
        "should be an authentication failure, got: {err}"
    );
    assert!(
        !err.to_string().contains("correct-horse"),
        "the password leaked into the error: {err}"
    );
}

#[tokio::test]
async fn nothing_listening_fails_quickly() {
    // Bound and never listening: no other program can be handed the port
    // while the test runs, and a connection to it is refused.
    let held = tokio::net::TcpSocket::new_v4().unwrap();
    held.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let port = held.local_addr().unwrap().port();

    let err = TelnetDevice::connect(
        "127.0.0.1",
        port,
        &creds(),
        Duration::from_secs(2),
        Duration::from_secs(2),
    )
    .await
    .map(|_| ())
    .expect_err("there is nothing there");
    assert!(
        matches!(
            err,
            SshError::Connect { .. } | SshError::ConnectTimeout { .. }
        ),
        "{err}"
    );
}

/// What a scripted device does next.
enum Step {
    /// Sends these bytes.
    Say(&'static [u8]),
    /// Waits for a line end, and keeps the line it ended.
    Hear,
    /// Says nothing for this long, and keeps whatever arrives meanwhile.
    Quiet(Duration),
}

/// A device that follows `steps` and then holds the connection open, as
/// one waiting at its prompt does. What it heard, one entry for each
/// `Hear` and each `Quiet` in their order, is handed over once the steps
/// are done or the client has gone.
async fn scripted(steps: Vec<Step>) -> (u16, tokio::sync::oneshot::Receiver<Vec<Vec<u8>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (done, heard_by_it) = tokio::sync::oneshot::channel();

    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut heard: Vec<Vec<u8>> = Vec::new();
        // What arrived after the end of a line already taken.
        let mut carry: Vec<u8> = Vec::new();
        let mut buf = [0u8; 1024];
        'steps: for step in steps {
            match step {
                Step::Say(bytes) => {
                    if socket.write_all(bytes).await.is_err() {
                        break 'steps;
                    }
                }
                Step::Hear => loop {
                    if let Some(end) = carry.iter().position(|b| *b == b'\n') {
                        let rest = carry.split_off(end + 1);
                        heard.push(std::mem::replace(&mut carry, rest));
                        break;
                    }
                    match socket.read(&mut buf).await {
                        Ok(0) | Err(_) => break 'steps,
                        Ok(n) => carry.extend_from_slice(&buf[..n]),
                    }
                },
                Step::Quiet(time) => {
                    let until = tokio::time::Instant::now() + time;
                    let mut arrived = std::mem::take(&mut carry);
                    let mut gone = false;
                    loop {
                        match tokio::time::timeout_at(until, socket.read(&mut buf)).await {
                            Err(_) => break,
                            Ok(Ok(0)) | Ok(Err(_)) => {
                                gone = true;
                                break;
                            }
                            Ok(Ok(n)) => arrived.extend_from_slice(&buf[..n]),
                        }
                    }
                    heard.push(arrived);
                    if gone {
                        break 'steps;
                    }
                }
            }
        }
        let _ = done.send(heard);
        let _ = socket.read(&mut buf).await;
    });
    (port, heard_by_it)
}

/// What the scripted device heard, once it has finished.
async fn heard(by_it: tokio::sync::oneshot::Receiver<Vec<Vec<u8>>>) -> Vec<Vec<u8>> {
    tokio::time::timeout(Duration::from_secs(10), by_it)
        .await
        .expect("the device did not finish what it had to do")
        .expect("the device went away")
}

/// A login that draws no options, as a console line does.
async fn log_in_to(port: u16, login_timeout: Duration) -> Result<TelnetDevice, SshError> {
    TelnetDevice::connect_bare(
        "127.0.0.1",
        port,
        &creds(),
        Duration::from_secs(5),
        login_timeout,
    )
    .await
}

/// A console line draws nothing until a key is pressed. The login only
/// read, and ended as a timeout; now a bare line end is typed once the line
/// has said nothing for a while, and the questions it then asks are
/// answered: the user name and the password once each, to their own
/// questions, and nothing but a line end before them.
#[tokio::test]
async fn a_console_that_draws_nothing_until_a_key_is_pressed_is_logged_in_to() {
    let (port, by_it) = scripted(vec![
        Step::Hear,
        Step::Say(b"\r\nUser Access Verification\r\n\r\nUsername: "),
        Step::Hear,
        Step::Say(b"\r\nPassword: "),
        Step::Hear,
        Step::Say(b"\r\nSW-CONSOLE>"),
    ])
    .await;

    let started = std::time::Instant::now();
    let device = log_in_to(port, Duration::from_secs(20))
        .await
        .expect("a line end wakes the console and the login goes on");
    assert!(
        started.elapsed() >= LOGIN_QUIET,
        "the line end was typed before the device had been quiet: {:?}",
        started.elapsed()
    );
    assert_eq!(device.hostname(), "SW-CONSOLE");

    let heard = heard(by_it).await;
    assert_eq!(
        heard,
        vec![
            b"\r\n".to_vec(),
            b"netops\r\n".to_vec(),
            b"correct-horse\r\n".to_vec()
        ],
        "a bare line end, then each answer once"
    );
    device.close().await;
}

/// A notice held open until a key is pressed, before the login and again
/// after the password: each gets one bare line end, and neither the user
/// name nor the password is typed at it.
#[tokio::test]
async fn a_notice_that_waits_for_a_key_gets_a_line_end_before_and_after_the_password() {
    let (port, by_it) = scripted(vec![
        Step::Say(b"\r\nAuthorised use only.\r\n\r\nPress any key to continue"),
        Step::Hear,
        Step::Say(b"\r\n\r\nUsername: "),
        Step::Hear,
        Step::Say(b"Password: "),
        Step::Hear,
        Step::Say(b"\r\nYour last login was yesterday.\r\n\r\nPress any key to continue"),
        Step::Hear,
        Step::Say(b"\r\nSW-ANYKEY# "),
    ])
    .await;

    let device = log_in_to(port, Duration::from_secs(30))
        .await
        .expect("each notice is passed with a line end");
    assert_eq!(device.hostname(), "SW-ANYKEY");

    let heard = heard(by_it).await;
    assert_eq!(
        heard,
        vec![
            b"\r\n".to_vec(),
            b"netops\r\n".to_vec(),
            b"correct-horse\r\n".to_vec(),
            b"\r\n".to_vec()
        ]
    );
    device.close().await;
}

/// A device that never says anything is typed a bare line end three times
/// and no more, however long the login may still wait, and nothing else:
/// no user name and no password goes to a device that asked for neither.
#[tokio::test]
async fn a_device_that_never_speaks_is_typed_three_line_ends_and_nothing_else() {
    // Long enough for a fourth line end, were there one.
    let login_timeout = LOGIN_QUIET * (LOGIN_LINE_ENDS as u32 + 1) + Duration::from_secs(1);
    let (port, by_it) = scripted(vec![Step::Quiet(login_timeout + Duration::from_secs(5))]).await;

    let err = log_in_to(port, login_timeout)
        .await
        .map(|_| ())
        .expect_err("a device that never speaks is not logged in to");
    assert!(
        matches!(
            err,
            SshError::CommandTimeout { .. } | SshError::NoPrompt { .. }
        ),
        "{err}"
    );

    let heard = heard(by_it).await;
    assert_eq!(
        heard,
        vec![b"\r\n".repeat(LOGIN_LINE_ENDS)],
        "three line ends, and nothing of the login"
    );
}

/// A device that takes its time to ask for the password, and then to check
/// it, is left alone meanwhile: a line end typed then would be the answer
/// to its next question, or leave a second prompt behind.
#[tokio::test]
async fn nothing_is_typed_while_a_device_takes_its_time_over_a_login() {
    let slow = LOGIN_QUIET + Duration::from_secs(1);
    let (port, by_it) = scripted(vec![
        Step::Say(b"\r\nUsername: "),
        Step::Hear,
        Step::Quiet(slow),
        Step::Say(b"\r\nPassword: "),
        Step::Hear,
        Step::Quiet(slow),
        Step::Say(b"\r\nSW-SLOW>"),
    ])
    .await;

    let device = log_in_to(port, Duration::from_secs(30))
        .await
        .expect("the login goes on once the device answers");
    assert_eq!(device.hostname(), "SW-SLOW");

    let heard = heard(by_it).await;
    assert_eq!(
        heard,
        vec![
            b"netops\r\n".to_vec(),
            Vec::new(),
            b"correct-horse\r\n".to_vec(),
            Vec::new()
        ],
        "each answer once, and nothing while the device was quiet"
    );
    device.close().await;
}

/// A device that is only slow to ask its first question has, by the time
/// it asks, been typed a line end by a login that wakes silent lines. It
/// takes that for an empty user name and asks for a password: nobody's.
/// The saved password is not typed there. The question is answered with
/// nothing, the device asks for the user name again, and the name and the
/// password then go once each, to their own questions.
#[tokio::test]
async fn a_device_slow_to_ask_is_not_given_the_password_for_an_empty_name() {
    let (port, by_it) = scripted(vec![
        Step::Quiet(LOGIN_QUIET + Duration::from_secs(1)),
        Step::Say(b"\r\nUsername: \r\nPassword: "),
        Step::Hear,
        Step::Say(b"\r\n% Login invalid\r\n\r\nUsername: "),
        Step::Hear,
        Step::Say(b"\r\nPassword: "),
        Step::Hear,
        Step::Say(b"\r\nSW-LATE>"),
    ])
    .await;

    let device = log_in_to(port, Duration::from_secs(40))
        .await
        .expect("the login goes on once the device asks for the user name");
    assert_eq!(device.hostname(), "SW-LATE");

    let heard = heard(by_it).await;
    assert_eq!(
        heard,
        vec![
            b"\r\n".to_vec(),
            b"\r\n".to_vec(),
            b"netops\r\n".to_vec(),
            b"correct-horse\r\n".to_vec()
        ],
        "the line end, nothing for nobody's password, then each answer once"
    );
    device.close().await;
}

/// A console line that was already waiting at its user-name question
/// before the connection draws only the password question after the line
/// end. That question is nobody's as well: it is answered with nothing
/// first, and the login goes on when the device asks for the user name.
#[tokio::test]
async fn a_password_question_after_a_line_end_at_a_silent_line_is_first_answered_with_nothing() {
    let (port, by_it) = scripted(vec![
        Step::Hear,
        Step::Say(b"\r\nPassword: "),
        Step::Hear,
        Step::Say(b"\r\n% Login invalid\r\n\r\nUsername: "),
        Step::Hear,
        Step::Say(b"\r\nPassword: "),
        Step::Hear,
        Step::Say(b"\r\nSW-WAITING>"),
    ])
    .await;

    let device = log_in_to(port, Duration::from_secs(40))
        .await
        .expect("the login goes on once the device asks for the user name");
    assert_eq!(device.hostname(), "SW-WAITING");

    let heard = heard(by_it).await;
    assert_eq!(
        heard,
        vec![
            b"\r\n".to_vec(),
            b"\r\n".to_vec(),
            b"netops\r\n".to_vec(),
            b"correct-horse\r\n".to_vec()
        ]
    );
    device.close().await;
}

/// A silent line that asks only for passwords, never for a user name, is
/// one with a line password: asked again with no user-name question
/// between, it is given the saved password, as a device that asks for one
/// straight away is.
#[tokio::test]
async fn a_silent_line_that_asks_only_for_a_password_is_given_it_at_the_second_asking() {
    let (port, by_it) = scripted(vec![
        Step::Hear,
        Step::Say(b"\r\nUser Access Verification\r\n\r\nPassword: "),
        Step::Hear,
        Step::Say(b"\r\nPassword: "),
        Step::Hear,
        Step::Say(b"\r\nSW-LINE>"),
    ])
    .await;

    let device = log_in_to(port, Duration::from_secs(40))
        .await
        .expect("a line password is given once the device has shown it asks for nothing else");
    assert_eq!(device.hostname(), "SW-LINE");

    let heard = heard(by_it).await;
    assert_eq!(
        heard,
        vec![
            b"\r\n".to_vec(),
            b"\r\n".to_vec(),
            b"correct-horse\r\n".to_vec()
        ]
    );
    device.close().await;
}

/// A device that says it echoes, is slow to ask, and then takes its time
/// between its questions: the line end was its user name, and the name
/// typed at the question still on the screen was read as nobody's
/// password. It was not written back, so the password question that
/// follows is not the password's for that name and the password is held,
/// however long the device then says nothing. Typed there, the device read
/// it as the next user name, wrote it back in clear and kept it in its
/// log. Once the device asks for the user name again the name goes again,
/// is written back, and the password goes to the question after it.
#[tokio::test]
async fn the_password_is_held_where_an_echoing_device_did_not_write_the_user_name_back() {
    let slow = LOGIN_QUIET + Duration::from_secs(1);
    let (port, by_it) = scripted(vec![
        Step::Say(&[IAC, WILL, OPT_ECHO]),
        // The line end is typed while it says nothing.
        Step::Quiet(slow),
        Step::Say(b"\r\nUsername: "),
        // It has read the line end as the name and is asking its server:
        // the name arrives meanwhile.
        Step::Quiet(slow),
        Step::Say(b"\r\nPassword: "),
        // It has read the name as that password and is checking it.
        Step::Quiet(slow),
        Step::Say(b"\r\n% Login invalid\r\n\r\nUsername: "),
        Step::Hear,
        Step::Say(b"netops\r\nPassword: "),
        Step::Hear,
        Step::Say(b"\r\nSW-ECHO>"),
    ])
    .await;

    let device = log_in_to(port, Duration::from_secs(60))
        .await
        .expect("the login goes on once the device is in step");
    assert_eq!(device.hostname(), "SW-ECHO");

    let heard = heard(by_it).await;
    assert_eq!(
        heard,
        vec![
            // Its offer to echo agreed to, and the line end.
            [&[IAC, DO, OPT_ECHO][..], &b"\r\n"[..]].concat(),
            b"netops\r\n".to_vec(),
            Vec::new(),
            b"netops\r\n".to_vec(),
            b"correct-horse\r\n".to_vec()
        ],
        "the password went once, after the name was written back"
    );
    device.close().await;
}

/// A notice held open until a key is pressed gets one line end, however
/// long the device then takes to ask for the login: the notice stayed in
/// what had been read, and was answered again every few seconds, each
/// line end an empty answer to the question that followed.
#[tokio::test]
async fn a_notice_is_given_its_key_once_however_long_the_device_then_takes() {
    let (port, by_it) = scripted(vec![
        Step::Say(b"\r\nAuthorised use only.\r\n\r\nPress any key to continue"),
        Step::Hear,
        Step::Quiet(LOGIN_QUIET * 2 + Duration::from_secs(1)),
        Step::Say(b"\r\nUsername: "),
        Step::Hear,
        Step::Say(b"\r\nPassword: "),
        Step::Hear,
        Step::Say(b"\r\nSW-ONEKEY>"),
    ])
    .await;

    let device = log_in_to(port, Duration::from_secs(40))
        .await
        .expect("the login goes on once the device asks");
    assert_eq!(device.hostname(), "SW-ONEKEY");

    let heard = heard(by_it).await;
    assert_eq!(
        heard,
        vec![
            b"\r\n".to_vec(),
            Vec::new(),
            b"netops\r\n".to_vec(),
            b"correct-horse\r\n".to_vec()
        ],
        "one line end for the notice, and nothing while the device was quiet"
    );
    device.close().await;
}

/// A crawl's login waits for the device to ask, as it always did: a
/// device slow to draw its first question is typed nothing meanwhile, and
/// the name and the password go once each when it asks.
#[tokio::test]
async fn a_crawl_types_nothing_at_a_device_slow_to_ask() {
    let (port, by_it) = scripted(vec![
        Step::Quiet(LOGIN_QUIET + Duration::from_secs(1)),
        Step::Say(b"\r\nUsername: "),
        Step::Hear,
        Step::Say(b"\r\nPassword: "),
        Step::Hear,
        Step::Say(b"\r\nSW-CRAWL>"),
        Step::Hear,
        Step::Say(b"terminal length 0\r\nSW-CRAWL>"),
    ])
    .await;

    let device = TelnetDevice::connect(
        "127.0.0.1",
        port,
        &creds(),
        Duration::from_secs(5),
        Duration::from_secs(20),
    )
    .await
    .expect("the login goes on once the device asks");
    assert_eq!(device.hostname(), "SW-CRAWL");

    let heard = heard(by_it).await;
    assert_eq!(
        heard,
        vec![
            Vec::new(),
            b"netops\r\n".to_vec(),
            b"correct-horse\r\n".to_vec(),
            b"terminal length 0\r\n".to_vec()
        ],
        "nothing while the device was quiet, then each answer once"
    );
    device.close().await;
}

/// What a session engine reads over telnet is the bytes the device sent. A
/// description in an encoding that is not UTF-8 came through as replacement
/// characters, and a byte that could begin a character was kept back from
/// the engine until more arrived.
#[tokio::test]
async fn bytes_that_are_not_utf8_reach_a_session_engine_as_they_came() {
    let (port, by_it) = scripted(vec![
        Step::Say(b"\r\nUsername: "),
        Step::Hear,
        Step::Say(b"\r\nPassword: "),
        Step::Hear,
        // The prompt, and with it the first byte of a two-byte character.
        Step::Say(b"\r\nSW-BYTES>\xc4"),
        Step::Hear,
        // Its second byte, a Latin-1 letter, and a literal 255, which
        // travels doubled.
        Step::Say(b"\xe3 caf\xe9 \xff\xff\r\nSW-BYTES>"),
    ])
    .await;

    let mut device = log_in_to(port, Duration::from_secs(10))
        .await
        .expect("the login is plain text");
    assert_eq!(device.hostname(), "SW-BYTES");

    // The byte the login's last read ended on is handed over first.
    assert_eq!(
        device.next_bytes(Duration::from_secs(2)).await,
        Received::Data(vec![0xc4])
    );
    device
        .send_bytes(b"show interfaces description\r\n")
        .await
        .expect("the command is written");
    let mut reply: Vec<u8> = Vec::new();
    while !reply.ends_with(b"SW-BYTES>") {
        match device.next_bytes(Duration::from_secs(5)).await {
            Received::Data(bytes) => reply.extend_from_slice(&bytes),
            other => panic!("{other:?} after {reply:?}"),
        }
    }
    assert_eq!(reply, b"\xe3 caf\xe9 \xff\r\nSW-BYTES>".to_vec());

    let heard = heard(by_it).await;
    assert_eq!(heard.len(), 3, "{heard:?}");
    device.close().await;
}
