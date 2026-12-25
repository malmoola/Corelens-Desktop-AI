//! A backup and its show commands, taken from a device that answers only
//! telnet: whole, filed like any other, and only when telnet was asked for.
//!
//! No real device was available to test against. The switch below opens
//! as a Cisco does on telnet: options, Username and Password, a user-mode
//! prompt, `enable` with its own password.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use corelens_discover::backup::BackupKind;
use corelens_discover::capture::{run_backups, BackupOptions, BackupTarget, ShowPlan};
use corelens_discover::crawl::Transport;
use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::{Credentials, Secret, SshOptions};

const IAC: u8 = 255;
const WILL: u8 = 251;
const OPT_ECHO: u8 = 1;
const OPT_SGA: u8 = 3;

/// A configuration long enough to come in many pieces, ending as IOS's do.
fn running_config() -> String {
    let mut c = String::from("Building configuration...\r\n\r\nCurrent configuration : 4096 bytes\r\n!\r\nhostname SW-TELNET\r\n!\r\n");
    for i in 1..=200 {
        c.push_str(&format!("interface GigabitEthernet1/0/{i}\r\n description port {i}\r\n switchport access vlan 10\r\n!\r\n"));
    }
    c.push_str("end\r\n");
    c
}

async fn line(socket: &mut TcpStream) -> Option<String> {
    let mut seen = Vec::new();
    let mut buf = [0u8; 512];
    while !seen.contains(&b'\n') {
        let n = socket.read(&mut buf).await.ok()?;
        if n == 0 {
            return None;
        }
        seen.extend_from_slice(&buf[..n]);
    }
    // Options the client answered with are not part of the line.
    let text: Vec<u8> = {
        let mut out = Vec::new();
        let mut i = 0;
        while i < seen.len() {
            if seen[i] == IAC && i + 2 < seen.len() {
                i += 3;
            } else {
                out.push(seen[i]);
                i += 1;
            }
        }
        out
    };
    Some(String::from_utf8_lossy(&text).trim().to_string())
}

/// A telnet-only switch. Counts the connections made to it.
async fn telnet_switch() -> (u16, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let connections = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&connections);
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            counted.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                socket
                    .write_all(&[IAC, WILL, OPT_ECHO, IAC, WILL, OPT_SGA])
                    .await
                    .unwrap();
                socket
                    .write_all(b"\r\nUser Access Verification\r\n\r\nUsername: ")
                    .await
                    .unwrap();
                let Some(user) = line(&mut socket).await else {
                    return;
                };
                socket.write_all(b"\r\nPassword: ").await.unwrap();
                let Some(password) = line(&mut socket).await else {
                    return;
                };
                if user != "fake-user" || password != "not-a-real-password" {
                    socket
                        .write_all(b"\r\n% Login invalid\r\n\r\nUsername: ")
                        .await
                        .unwrap();
                    let _ = line(&mut socket).await;
                    return;
                }
                let mut prompt = "SW-TELNET>";
                socket
                    .write_all(format!("\r\n{prompt}").as_bytes())
                    .await
                    .unwrap();
                while let Some(command) = line(&mut socket).await {
                    let body = match command.as_str() {
                        "terminal length 0" | "terminal width 0" => String::new(),
                        "enable" => {
                            socket.write_all(b"enable\r\nPassword: ").await.unwrap();
                            let secret = line(&mut socket).await.unwrap_or_default();
                            if secret == "not-a-real-enable" {
                                prompt = "SW-TELNET#";
                            }
                            socket.write_all(format!("\r\n{prompt}").as_bytes()).await.unwrap();
                            continue;
                        }
                        "show running-config" if prompt.ends_with('#') => {
                            // In pieces, as a long answer arrives.
                            socket.write_all(b"show running-config\r\n").await.unwrap();
                            for piece in running_config().as_bytes().chunks(700) {
                                socket.write_all(piece).await.unwrap();
                                tokio::time::sleep(Duration::from_millis(2)).await;
                            }
                            socket.write_all(prompt.as_bytes()).await.unwrap();
                            continue;
                        }
                        "show startup-config" if prompt.ends_with('#') => "Using 4096 out of 524288 bytes\r\n!\r\nhostname SW-TELNET\r\n!\r\nend\r\n".into(),
                        "show version" => "Cisco IOS Software, C2960X Software (C2960X-UNIVERSALK9-M), Version 15.2(7)E8\r\n".into(),
                        "show clock" => "*12:00:00.000 UTC Wed Dec 2 2026\r\n".into(),
                        other => format!("              ^\r\n% Invalid input detected at '^' marker: {other}\r\n"),
                    };
                    socket
                        .write_all(format!("{command}\r\n{body}{prompt}").as_bytes())
                        .await
                        .unwrap();
                }
            });
        }
    });
    (port, connections)
}

/// A port nothing listens on, held by a socket that is bound and never
/// listening, so no other test's server can take it while the caller keeps
/// the socket.
fn closed_port() -> (tokio::net::TcpSocket, u16) {
    let held = tokio::net::TcpSocket::new_v4().unwrap();
    held.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let port = held.local_addr().unwrap().port();
    (held, port)
}

fn temp_root(label: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "corelens-telnet-backup-{label}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn login() -> Credentials {
    Credentials {
        username: "fake-user".into(),
        password: Secret::new("not-a-real-password"),
        enable_password: Some(Secret::new("not-a-real-enable")),
    }
}

fn options(
    root: std::path::PathBuf,
    transport: Transport,
    ssh_port: u16,
    telnet_port: u16,
) -> BackupOptions {
    BackupOptions {
        root,
        kinds: vec![BackupKind::Running, BackupKind::Startup],
        ssh: SshOptions {
            port: ssh_port,
            connect_timeout: Duration::from_secs(3),
            auth_timeout: Duration::from_secs(5),
            command_timeout: Duration::from_secs(10),
            ..SshOptions::default()
        },
        show: Some(ShowPlan {
            commands: vec!["show clock".into()],
            paging: corelens_discover::showcmd::Paging::Auto,
        }),
        transport,
        telnet_port,
        ..BackupOptions::default()
    }
}

async fn back_up(options: BackupOptions) -> (corelens_discover::capture::BackupRun, Vec<String>) {
    let (tx, mut rx) = mpsc::channel(256);
    let notes = tokio::spawn(async move {
        let mut said = Vec::new();
        while let Some(e) = rx.recv().await {
            if let corelens_discover::capture::BackupEvent::Note { text, .. } = e {
                said.push(text);
            }
        }
        said
    });
    let run = run_backups(
        vec![BackupTarget {
            ssh_port: None,
            telnet_port: None,
            address: "127.0.0.1".into(),
            name: "sw-telnet".into(),
            ..Default::default()
        }],
        login(),
        options,
        Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
        "20261202-120000".into(),
        tx,
        CancellationToken::new(),
    )
    .await;
    (run, notes.await.unwrap())
}

#[tokio::test]
async fn a_telnet_only_device_is_backed_up_whole_when_telnet_is_chosen() {
    let (port, _) = telnet_switch().await;
    let root = temp_root("only");
    let (run, _) = back_up(options(root.clone(), Transport::Telnet, 22, port)).await;
    assert!(run.failed.is_empty(), "{:?}", run.failed);
    assert_eq!(
        run.saved.len(),
        3,
        "running, startup and the show commands: {:?}",
        run.saved
    );

    let running = run
        .saved
        .iter()
        .find(|s| s.kind == BackupKind::Running)
        .unwrap();
    let text = std::fs::read_to_string(&running.path).unwrap();
    assert!(
        text.contains("interface GigabitEthernet1/0/200"),
        "cut short: …{}",
        &text[text.len().saturating_sub(200)..]
    );
    assert!(text.trim_end().ends_with("end"), "does not reach its end");
    assert!(!running.ends_early);
    assert!(
        !text.contains("SW-TELNET#"),
        "the prompt is not part of the configuration"
    );
    assert_eq!(
        running.name, "SW-TELNET",
        "filed under the device's own name"
    );

    let startup = run
        .saved
        .iter()
        .find(|s| s.kind == BackupKind::Startup)
        .unwrap();
    assert!(std::fs::read_to_string(&startup.path)
        .unwrap()
        .contains("hostname SW-TELNET"));

    let shown = run
        .saved
        .iter()
        .find(|s| s.path.contains("show"))
        .expect("the show commands are filed");
    let shown = std::fs::read_to_string(&shown.path).unwrap();
    assert!(
        shown.contains("show clock") && shown.contains("12:00:00.000 UTC"),
        "{shown}"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn telnet_is_never_tried_unless_it_was_asked_for() {
    let (telnet, connections) = telnet_switch().await;
    let root = temp_root("never");
    let (_held, ssh_port) = closed_port();
    let (run, _) = back_up(options(root.clone(), Transport::Ssh, ssh_port, telnet)).await;
    assert!(
        run.saved.is_empty() && run.failed.len() == 1,
        "{:?}",
        run.failed
    );
    assert_eq!(
        connections.load(Ordering::SeqCst),
        0,
        "nothing went to the telnet port"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn where_nothing_answers_on_ssh_telnet_is_tried_and_said() {
    let (telnet, connections) = telnet_switch().await;
    let root = temp_root("fallback");
    let (_held, ssh_port) = closed_port();
    let (run, notes) = back_up(options(
        root.clone(),
        Transport::SshThenTelnet,
        ssh_port,
        telnet,
    ))
    .await;
    assert!(run.failed.is_empty(), "{:?}", run.failed);
    assert_eq!(run.saved.len(), 3);
    assert_eq!(connections.load(Ordering::SeqCst), 1);
    assert!(
        notes
            .iter()
            .any(|n| n.contains("trying telnet") && n.contains("clear text")),
        "{notes:?}"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn a_refused_login_over_telnet_fails_the_device_and_says_so() {
    let (port, _) = telnet_switch().await;
    let root = temp_root("refused");
    let mut wrong = options(root.clone(), Transport::Telnet, 22, port);
    wrong.kinds = vec![BackupKind::Running];
    let (tx, _rx) = mpsc::channel(256);
    let run = run_backups(
        vec![BackupTarget {
            ssh_port: None,
            telnet_port: None,
            address: "127.0.0.1".into(),
            name: "sw-telnet".into(),
            ..Default::default()
        }],
        Credentials {
            username: "fake-user".into(),
            password: Secret::new("not-the-password"),
            enable_password: None,
        },
        wrong,
        Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
        "20261202-120000".into(),
        tx,
        CancellationToken::new(),
    )
    .await;
    assert!(run.saved.is_empty());
    assert_eq!(run.failed.len(), 1);
    let _ = std::fs::remove_dir_all(root);
}

// ------------------------------------- asked again, and how it was reached

use corelens_discover::capture::{read_again, BackupEvent, Reread, RereadError, TRYING_TELNET};

/// One device asked again for its running configuration, with every note
/// the asking said on the way.
async fn ask_again(
    options: BackupOptions,
    login: Credentials,
) -> (
    Result<corelens_discover::capture::Reading, RereadError>,
    Vec<String>,
) {
    let (tx, mut rx) = mpsc::channel(256);
    let asked = read_again(
        &BackupTarget {
            ssh_port: None,
            telnet_port: None,
            address: "127.0.0.1".into(),
            name: "sw-telnet".into(),
            ..Default::default()
        },
        &login,
        &options,
        &Reread::Configuration(BackupKind::Running),
        corelens_discover::showcmd::Paging::Auto,
        "20261202-130000",
        Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
        &tx,
        &|_| {},
        &CancellationToken::new(),
    )
    .await;
    // A note is in the channel before the asking goes on, so every one
    // said is here by the time it has returned.
    let mut notes = Vec::new();
    while let Ok(event) = rx.try_recv() {
        if let BackupEvent::Note { text, .. } = event {
            notes.push(text);
        }
    }
    (asked, notes)
}

/// A device asked again over telnet says so in what it returns: whoever
/// shows the answer can say the login and the answer crossed in clear text.
#[tokio::test]
async fn a_device_asked_again_over_telnet_says_it_was_telnet() {
    let (port, connections) = telnet_switch().await;
    let root = temp_root("again-only");
    let (asked, notes) =
        ask_again(options(root.clone(), Transport::Telnet, 22, port), login()).await;
    let reading = asked.unwrap_or_else(|e| panic!("the device was asked again: {e}"));
    assert!(reading.telnet, "reached over telnet");
    assert!(reading.text.contains("interface GigabitEthernet1/0/200"));
    assert_eq!(reading.commands, ["show running-config"]);
    assert_eq!(connections.load(Ordering::SeqCst), 1);
    // Telnet was chosen, not fallen back to: there is nothing to note.
    assert!(notes.is_empty(), "{notes:?}");
    let _ = std::fs::remove_dir_all(root);
}

/// Where nothing answers on SSH and the run allows telnet, the asking says
/// telnet is tried before it is dialled, and the answer says it came over
/// telnet. The same form over SSH would have said neither.
#[tokio::test]
async fn asked_again_where_nothing_answers_on_ssh_telnet_is_tried_and_said() {
    let (telnet, connections) = telnet_switch().await;
    let root = temp_root("again-fallback");
    let (_held, ssh_port) = closed_port();
    let (asked, notes) = ask_again(
        options(root.clone(), Transport::SshThenTelnet, ssh_port, telnet),
        login(),
    )
    .await;
    let reading = asked.unwrap_or_else(|e| panic!("the device was asked again: {e}"));
    assert!(reading.telnet, "reached over telnet");
    assert_eq!(connections.load(Ordering::SeqCst), 1);
    assert_eq!(
        notes,
        [TRYING_TELNET],
        "said once, before telnet is dialled"
    );
    assert!(TRYING_TELNET.contains("trying telnet") && TRYING_TELNET.contains("clear text"));
    let _ = std::fs::remove_dir_all(root);
}

/// A login the device refuses over telnet has still crossed in clear text:
/// the note that telnet is tried was said before the refusal, so a failed
/// asking can say so too.
#[tokio::test]
async fn asked_again_a_login_refused_over_telnet_was_still_said_to_go_over_telnet() {
    let (telnet, connections) = telnet_switch().await;
    let root = temp_root("again-refused");
    let (_held, ssh_port) = closed_port();
    let (asked, notes) = ask_again(
        options(root.clone(), Transport::SshThenTelnet, ssh_port, telnet),
        Credentials {
            username: "fake-user".into(),
            password: Secret::new("not-the-password"),
            enable_password: None,
        },
    )
    .await;
    match asked {
        Err(RereadError::Connect { error, .. })
            if matches!(*error, corelens_discover::ssh::SshError::AuthFailed { .. }) => {}
        Err(other) => panic!("failed for another reason: {other}"),
        Ok(_) => panic!("a refused login was accepted"),
    }
    assert_eq!(connections.load(Ordering::SeqCst), 1);
    assert_eq!(notes, [TRYING_TELNET]);
    let _ = std::fs::remove_dir_all(root);
}
