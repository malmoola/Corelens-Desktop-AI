//! A firewall that has a notice accepted at its SSH login, before any
//! shell, opened by the Rust session engine with what its catalog says:
//! the password goes to the password's question, the catalog's answer to
//! the notice's, and neither to the other. Built from documentation
//! (netmiko's `paloalto_panos.py`): the firewall here is a fake, and none
//! was recorded.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use corelens_catalog::load_dir;
use corelens_collect::run::{collect_device, Quiet, RunOptions, Target, Transport};
use corelens_collect::rust_session::{RustSession, RustStart};
use corelens_collect::session::{Auth, CollectorSession, StartSession};
use russh::server::{self, Auth as SshAuth, Msg, Session};
use russh::{Channel, ChannelId, MethodKind, MethodSet};
use serde_json::Value;

const PASSWORD: &str = "correct-horse-fixture";
const NOTICE: &str = "Do you accept and acknowledge the statement above ? (yes/no) : ";
const PROMPT: &str = "sim@PA-LAB-1> ";

/// What the firewall saw: the answers to each round of its login's
/// questions, how often the password method was tried, and every line
/// typed in its shell.
#[derive(Clone, Default)]
struct Seen {
    answers: Arc<Mutex<Vec<Vec<String>>>>,
    password_method: Arc<AtomicUsize>,
    typed: Arc<Mutex<Vec<String>>>,
}

/// A firewall that takes only keyboard-interactive: it asks for the
/// password, then puts its notice as a question, and lets in only a login
/// that answered the first with the password and the second with `yes`.
struct NoticeFirewall {
    /// How far through its questions this connection is.
    step: u8,
    pending: String,
    seen: Seen,
}

fn asks(prompt: &'static str, echo: bool) -> SshAuth {
    SshAuth::Partial {
        name: "".into(),
        instructions: "".into(),
        prompts: vec![(prompt.into(), echo)].into(),
    }
}

fn only_keyboard_interactive() -> SshAuth {
    SshAuth::Reject {
        proceed_with_methods: Some(MethodSet::from(&[MethodKind::KeyboardInteractive][..])),
        partial_success: false,
    }
}

impl server::Handler for NoticeFirewall {
    type Error = russh::Error;

    async fn auth_none(&mut self, _user: &str) -> Result<SshAuth, Self::Error> {
        Ok(only_keyboard_interactive())
    }

    async fn auth_password(
        &mut self,
        _user: &str,
        _password: &str,
    ) -> Result<SshAuth, Self::Error> {
        self.seen.password_method.fetch_add(1, Ordering::SeqCst);
        Ok(only_keyboard_interactive())
    }

    async fn auth_keyboard_interactive(
        &mut self,
        _user: &str,
        _submethods: &str,
        response: Option<server::Response<'_>>,
    ) -> Result<SshAuth, Self::Error> {
        let given: Option<Vec<String>> =
            response.map(|r| r.map(|b| String::from_utf8_lossy(&b).to_string()).collect());
        if let Some(given) = &given {
            self.seen.answers.lock().unwrap().push(given.clone());
        }
        let one = given.as_deref().and_then(|g| match g {
            [only] => Some(only.as_str()),
            _ => None,
        });
        Ok(match (self.step, given.is_some(), one) {
            (0, false, _) => asks("Password: ", false),
            (0, true, Some(PASSWORD)) => {
                self.step = 1;
                asks(NOTICE, true)
            }
            (1, true, Some("yes")) => SshAuth::Accept,
            _ => SshAuth::Reject {
                proceed_with_methods: None,
                partial_success: false,
            },
        })
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _term: &str,
        _cols: u32,
        _rows: u32,
        _pw: u32,
        _ph: u32,
        _modes: &[(russh::Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        session.data(channel, format!("\r\n{PROMPT}").into_bytes())?;
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let typed = String::from_utf8_lossy(data).to_string();
        // What is typed is echoed as it is typed, and the line run on its end.
        session.data(channel, typed.replace('\n', "\r\n").into_bytes())?;
        self.pending.push_str(&typed);
        let Some(nl) = self.pending.find(['\n', '\r']) else {
            return Ok(());
        };
        let line: String = self.pending.drain(..=nl).collect();
        self.pending = self.pending.trim_start_matches(['\r', '\n']).to_string();
        let command = line.trim();
        self.seen.typed.lock().unwrap().push(command.to_string());
        let body = match command {
            "" | "set cli scripting-mode on" | "set cli pager off" => String::new(),
            "show system info" => {
                "hostname: PA-LAB-1\r\nmodel: PA-VM\r\nsw-version: 11.1.0\r\nmulti-vsys: off\r\n"
                    .into()
            }
            "exit" => return Ok(()),
            other => format!("Unknown command: {other}\r\n"),
        };
        session.data(channel, format!("{body}{PROMPT}").into_bytes())?;
        Ok(())
    }
}

/// The firewall's port, and what it sees.
async fn start_firewall() -> (u16, Seen) {
    let seen = Seen::default();
    let key = russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519)
        .expect("host key");
    let config = Arc::new(server::Config {
        inactivity_timeout: Some(Duration::from_secs(60)),
        auth_rejection_time: Duration::from_millis(1),
        keys: vec![key],
        ..Default::default()
    });
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let kept = seen.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let config = Arc::clone(&config);
            let firewall = NoticeFirewall {
                step: 0,
                pending: String::new(),
                seen: kept.clone(),
            };
            tokio::spawn(async move {
                let _ = server::run_stream(config, stream, firewall).await;
            });
        }
    });
    (port, seen)
}

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

async fn engine() -> RustSession {
    RustStart::new(repo().join("resources/templates/ntc"))
        .start()
        .await
        .expect("the Rust engine starts")
}

fn auth() -> Auth {
    Auth {
        username: "sim".into(),
        password: PASSWORD.into(),
        enable: None,
        private_key: None,
    }
}

/// The catalog's own `session:` block for `os`.
fn session_of(os: &str) -> Value {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    serde_json::to_value(&catalogs.iter().find(|c| c.os == os).unwrap().session).unwrap()
}

/// Opened as PAN-OS, the firewall's notice is answered with the catalog's
/// `yes` at the login, where it is asked, and the session opens: the
/// password was given once, to the password's question, and the answer
/// was never typed in the shell.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_notice_at_the_ssh_login_is_answered_from_the_catalog() {
    let (port, seen) = start_firewall().await;
    let spec = session_of("panos");
    let mut rust = engine().await;
    let opened = rust
        .open(
            "p",
            "127.0.0.1",
            port,
            "panos",
            &auth(),
            &spec,
            5000,
            5000,
            None,
            "ssh",
            &[],
        )
        .await
        .unwrap();
    rust.quit().await;
    assert_eq!(opened.status, "ok", "{:?}", opened.error);
    assert!(
        opened.extra["prompt"]
            .as_str()
            .unwrap_or_default()
            .contains("sim@PA-LAB-1>"),
        "{:?}",
        opened.extra
    );
    assert_eq!(
        *seen.answers.lock().unwrap(),
        vec![vec![PASSWORD.to_string()], vec!["yes".to_string()]]
    );
    let typed = seen.typed.lock().unwrap().clone();
    assert!(
        !typed.iter().any(|l| l == "yes" || l.contains(PASSWORD)),
        "{typed:?}"
    );
    assert!(
        typed.iter().any(|l| l == "set cli pager off"),
        "the session did not go on to its opening steps: {typed:?}"
    );
}

/// Opened with a catalog that has no such notice, the same firewall's
/// question gets nothing, and never the password: the login is refused,
/// and the answer is `auth`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_notice_the_catalog_does_not_know_gets_nothing() {
    let (port, seen) = start_firewall().await;
    let spec = session_of("cisco_ios");
    let mut rust = engine().await;
    let opened = rust
        .open(
            "i",
            "127.0.0.1",
            port,
            "cisco_ios",
            &auth(),
            &spec,
            5000,
            5000,
            None,
            "ssh",
            &[],
        )
        .await
        .unwrap();
    rust.quit().await;
    assert_eq!(opened.status, "auth", "{:?}", opened.error);
    assert_eq!(
        *seen.answers.lock().unwrap(),
        vec![vec![PASSWORD.to_string()], vec![String::new()]]
    );
    assert!(seen.typed.lock().unwrap().is_empty());
}

/// Collected with no OS given, the firewall is first opened by the session
/// that finds out what a device is, which has no catalog: handed the
/// notice of every catalog, it answers the firewall's at the login as the
/// PAN-OS session does after it, and the firewall is identified. With no
/// answer carried that session was refused, the run ended `auth` with the
/// right password, and the firewall could not be collected until its OS
/// was named by hand.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_firewall_with_a_notice_at_its_login_is_identified_with_no_os_given() {
    let (port, seen) = start_firewall().await;
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let mut rust = engine().await;
    let target = Target {
        host: "127.0.0.1".into(),
        port,
        os_hint: None,
        transport: Transport::Ssh,
        ..Default::default()
    };
    let options = RunOptions {
        light_only: true,
        ..Default::default()
    };
    let run = collect_device(&mut rust, &catalogs, &target, &auth(), &options, &Quiet).await;
    rust.quit().await;
    assert_ne!(run.failure.as_deref(), Some("auth"), "{:?}", run.log);
    assert_eq!(run.os.as_deref(), Some("panos"), "{:?}", run.log);
    // Every login gave the password to the password's question and the
    // catalog's answer to the notice's, and nothing else.
    let answers = seen.answers.lock().unwrap().clone();
    assert!(!answers.is_empty(), "nothing was answered");
    for login in answers.chunks(2) {
        assert_eq!(
            login,
            [vec![PASSWORD.to_string()], vec!["yes".to_string()]],
            "{answers:?}"
        );
    }
    let typed = seen.typed.lock().unwrap().clone();
    assert!(
        !typed.iter().any(|l| l == "yes" || l.contains(PASSWORD)),
        "{typed:?}"
    );
    assert!(
        typed.iter().any(|l| l == "show system info"),
        "the firewall was not asked what it is: {typed:?}"
    );
}
