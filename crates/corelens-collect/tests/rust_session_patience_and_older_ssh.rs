//! How long the Rust session engine waits while a session opens, and the
//! older SSH algorithms it offers only to a device they were allowed for.
//!
//! The patience is the sidecar's (its slow-banner and bounded-open cases):
//! a device whose management plane takes longer than the connect timeout
//! to send its SSH banner is still reached, and one that answers the
//! handshake and then never grants the channel, or never answers the shell
//! request, is given up on within the same bound, as a timeout.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use corelens_catalog::load_dir;
use corelens_collect::run::{collect_device, Quiet, RunOptions, Target};
use corelens_collect::rust_session::{RustSession, RustStart};
use corelens_collect::session::{guarded_run, CollectorSession, StartSession};
use corelens_collect::sidecar::Auth;
use russh::server::{self, Auth as SshAuth, Msg, Session};
use russh::{Channel, ChannelId};
use serde_json::Value;

mod fake_switch;
use fake_switch::{start_old, start_tapped};

const PASSWORD: &str = "correct-horse-fixture";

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
        username: "reader".into(),
        password: PASSWORD.into(),
        enable: None,
        private_key: None,
    }
}

fn ios() -> Value {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    serde_json::to_value(
        &catalogs
            .iter()
            .find(|c| c.os == "cisco_ios")
            .unwrap()
            .session,
    )
    .unwrap()
}

/// A listener that holds each connection `delay` before passing it on to
/// `port`: the device's SSH banner comes `delay` late.
async fn slow_banner(port: u16, delay: Duration) -> u16 {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let slow = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut client, _)) = listener.accept().await {
            tokio::spawn(async move {
                tokio::time::sleep(delay).await;
                let Ok(mut device) = tokio::net::TcpStream::connect(("127.0.0.1", port)).await
                else {
                    return;
                };
                let _ = tokio::io::copy_bidirectional(&mut client, &mut device).await;
            });
        }
    });
    slow
}

/// A banner sixteen seconds late, far past the connect timeout, is waited
/// for: the session opens. With the patience cut to two seconds the same
/// device is a timeout that names the banner.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_banner_after_sixteen_seconds_is_waited_for() {
    let (port, tap) = start_tapped().await;
    let slow = slow_banner(port, Duration::from_secs(16)).await;
    let spec = ios();
    let patient = async {
        let mut rust = engine().await;
        let opened = rust
            .open(
                "s",
                "127.0.0.1",
                slow,
                "cisco_ios",
                &auth(),
                &spec,
                5000,
                20000,
                None,
                "ssh",
                &[],
            )
            .await
            .unwrap();
        let _ = rust.close("s").await;
        opened
    };
    let hurried = async {
        let mut rust = engine().await.with_patience(Duration::from_secs(2));
        let started = Instant::now();
        let opened = rust
            .open(
                "h",
                "127.0.0.1",
                slow,
                "cisco_ios",
                &auth(),
                &spec,
                5000,
                1000,
                None,
                "ssh",
                &[],
            )
            .await
            .unwrap();
        (opened, started.elapsed())
    };
    let (opened, (hurried, waited)) = tokio::join!(patient, hurried);
    assert_eq!(opened.status, "ok", "{:?}", opened.error);
    assert!(
        opened.extra["prompt"]
            .as_str()
            .unwrap_or_default()
            .contains("SW1#"),
        "{:?}",
        opened.extra
    );
    assert_eq!(hurried.status, "timeout", "{:?}", hurried.error);
    assert!(
        hurried
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("SSH banner"),
        "{:?}",
        hurried.error
    );
    assert!(waited < Duration::from_secs(10), "{waited:?}");
    assert!(tap.offered() >= 1, "the patient session logged in");
}

/// A device that logs in and then does not do what is asked next.
#[derive(Clone, Copy)]
enum Stall {
    /// The session channel is never granted.
    Channel,
    /// The channel and the terminal are, the shell request never answered.
    Shell,
}

#[derive(Clone)]
struct Stalling(Stall);

impl server::Handler for Stalling {
    type Error = russh::Error;

    async fn auth_password(
        &mut self,
        _user: &str,
        _password: &str,
    ) -> Result<SshAuth, Self::Error> {
        Ok(SshAuth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        if let Stall::Channel = self.0 {
            std::future::pending::<()>().await;
        }
        reply.accept().await;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _term: &str,
        _cw: u32,
        _rh: u32,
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
        _channel: ChannelId,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        // Neither success nor failure, and nothing written.
        Ok(())
    }
}

async fn stalling(stall: Stall) -> u16 {
    let key =
        russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519).unwrap();
    let config = Arc::new(server::Config {
        inactivity_timeout: Some(Duration::from_secs(120)),
        auth_rejection_time: Duration::from_millis(1),
        keys: vec![key],
        ..Default::default()
    });
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let config = Arc::clone(&config);
            tokio::spawn(async move {
                let _ = server::run_stream(config, stream, Stalling(stall)).await;
            });
        }
    });
    port
}

/// Past the login, a channel that is never granted and a shell request
/// that is never answered are each waited for as long as the banner is,
/// and the open is then a timeout that says which, not a session held open
/// for an hour or forever.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_channel_never_granted_and_a_shell_never_answered_are_bounded() {
    let spec = ios();
    for (stall, says) in [
        (Stall::Channel, "session channel"),
        (Stall::Shell, "shell request"),
    ] {
        let port = stalling(stall).await;
        let mut rust = engine().await.with_patience(Duration::from_secs(1));
        let started = Instant::now();
        let opened = rust
            .open(
                "s",
                "127.0.0.1",
                port,
                "cisco_ios",
                &auth(),
                &spec,
                2000,
                500,
                None,
                "ssh",
                &[],
            )
            .await
            .unwrap();
        let waited = started.elapsed();
        assert_eq!(opened.status, "timeout", "{says}: {:?}", opened.error);
        assert!(
            opened.error.as_deref().unwrap_or_default().contains(says),
            "{:?}",
            opened.error
        );
        assert!(waited < Duration::from_secs(8), "{says}: waited {waited:?}");
        rust.quit().await;
    }
}

/// The patience is never under thirty seconds, and follows a longer login.
#[test]
fn the_patience_is_thirty_seconds_at_least() {
    assert_eq!(
        corelens_collect::rust_session::PATIENCE,
        Duration::from_secs(30)
    );
}

/// A switch that knows only a SHA-1 key exchange, a CBC cipher and a SHA-1
/// MAC is not reached with the modern algorithms alone, and nothing is
/// offered to it; with the older ones allowed for it, it is reached, and
/// the reply names what was agreed. A modern switch offered the older ones
/// too still agrees on modern ones.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_older_algorithms_are_offered_only_where_allowed() {
    let (old, tap) = start_old().await;
    let spec = ios();
    let mut rust = engine().await;
    let modern = rust
        .open(
            "m",
            "127.0.0.1",
            old,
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
    assert_eq!(modern.status, "error", "{:?}", modern.error);
    assert_eq!(
        tap.offered(),
        0,
        "a password was offered before any algorithm was agreed"
    );
    let older = rust
        .open(
            "o",
            "127.0.0.1",
            old,
            "cisco_ios",
            &auth(),
            &spec,
            5000,
            5000,
            None,
            "ssh_legacy",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(older.status, "ok", "{:?}", older.error);
    let names = older.extra["ssh_algorithms"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(
        names.contains("diffie-hellman-group14-sha1")
            && names.contains("aes128-cbc")
            && names.contains("hmac-sha1")
            && names.ends_with("(older algorithms)"),
        "{names}"
    );
    assert_eq!(older.extra["ssh_older_algorithms"], true);
    let _ = rust.close("o").await;

    let (new, _) = start_tapped().await;
    let offered_both = rust
        .open(
            "n",
            "127.0.0.1",
            new,
            "cisco_ios",
            &auth(),
            &spec,
            5000,
            5000,
            None,
            "ssh_legacy",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(offered_both.status, "ok", "{:?}", offered_both.error);
    assert_eq!(
        offered_both.extra["ssh_older_algorithms"], false,
        "{:?}",
        offered_both.extra["ssh_algorithms"]
    );
    let _ = rust.close("n").await;

    // Through the collector: allowed by address, logged, and never otherwise.
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let target = Target {
        host: "127.0.0.1".into(),
        port: old,
        os_hint: Some("cisco_ios".into()),
        ..Default::default()
    };
    let refused = collect_device(
        &mut rust,
        &catalogs,
        &target,
        &auth(),
        &RunOptions {
            light_only: true,
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    assert_eq!(
        refused.failure.as_deref(),
        Some("error"),
        "{:?}",
        refused.log
    );
    assert!(
        !refused.log.iter().any(|l| l.contains("older")),
        "{:?}",
        refused.log
    );
    let allowed = RunOptions {
        light_only: true,
        legacy_ssh: BTreeSet::from(["127.0.0.1".to_string()]),
        ..Default::default()
    };
    let run = collect_device(&mut rust, &catalogs, &target, &auth(), &allowed, &Quiet).await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert!(
        run.log
            .iter()
            .any(|l| l == "older SSH algorithms offered to 127.0.0.1, as allowed for it"),
        "{:?}",
        run.log
    );
    assert!(
        run.log
            .iter()
            .any(|l| l.starts_with("SSH with 127.0.0.1: key exchange diffie-hellman-group14-sha1")),
        "{:?}",
        run.log
    );
    assert!(!run.log.iter().any(|l| l.contains(PASSWORD)));
    rust.quit().await;
}

/// A hardened switch locked to the NIST ECDH key exchanges is reached
/// without the older algorithms: those curves are offered to every device,
/// as the classic crawler and the sidecar offer them, and a session on
/// them is not called one on older algorithms.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_switch_locked_to_nist_ecdh_is_reached_without_the_older_algorithms() {
    use russh::kex;
    let nist = russh::Preferred {
        kex: std::borrow::Cow::Borrowed(&[kex::ECDH_SHA2_NISTP521, kex::ECDH_SHA2_NISTP384]),
        ..russh::Preferred::DEFAULT
    };
    let (port, tap) = fake_switch::start_offering(nist).await;
    let spec = ios();
    let mut rust = engine().await;
    let opened = rust
        .open(
            "n",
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
    assert_eq!(opened.status, "ok", "{:?}", opened.error);
    let names = opened.extra["ssh_algorithms"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(names.contains("ecdh-sha2-nistp521"), "{names}");
    assert_eq!(opened.extra["ssh_older_algorithms"], false, "{names}");
    assert!(tap.offered() >= 1);
    let _ = rust.close("n").await;
    rust.quit().await;
}

/// A device that agrees on no algorithm Corelens offers without the
/// older ones is not tried over telnet when SSH-then-telnet is its
/// transport: SSH answered, and the credentials are not sent in clear
/// text for want of the opt-in. The log says what would reach it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_common_algorithm_is_not_a_reason_to_fall_back_to_telnet() {
    let (old, tap) = start_old().await;
    let spec = ios();
    let mut rust = engine().await;
    let opened = rust
        .open(
            "m",
            "127.0.0.1",
            old,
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
    assert_eq!(opened.status, "error", "{:?}", opened.error);
    assert_eq!(
        opened.extra.get("ssh_no_common_algorithm"),
        Some(&Value::Bool(true)),
        "{:?}",
        opened.extra
    );
    assert!(
        opened
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("Older SSH algorithms for these devices only"),
        "{:?}",
        opened.error
    );

    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let target = Target {
        host: "127.0.0.1".into(),
        port: old,
        os_hint: Some("cisco_ios".into()),
        transport: corelens_collect::run::Transport::SshThenTelnet,
        ..Default::default()
    };
    let run = collect_device(
        &mut rust,
        &catalogs,
        &target,
        &auth(),
        &RunOptions {
            light_only: true,
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    assert_eq!(run.failure.as_deref(), Some("error"), "{:?}", run.log);
    assert!(
        !run.log.iter().any(|l| l.contains("telnet on port")),
        "telnet was tried: {:?}",
        run.log
    );
    assert!(
        run.log.iter().any(
            |l| l.contains("Older SSH algorithms for these devices only")
                && l.contains("telnet was not tried")
        ),
        "{:?}",
        run.log
    );
    assert_eq!(tap.offered(), 0, "a password was offered");
    rust.quit().await;
}

/// A switch whose whole SSH session stops on one command: the command is
/// echoed and then nothing more is read or answered, not even the
/// client's keepalives, as when the connection dies under a command. It
/// refuses `terminal length 0` as a command-authorization server would,
/// and answers the rest with its prompt.
#[derive(Clone, Default)]
struct GoesDead {
    pending: String,
}

impl server::Handler for GoesDead {
    type Error = russh::Error;

    async fn auth_password(
        &mut self,
        _user: &str,
        _password: &str,
    ) -> Result<SshAuth, Self::Error> {
        Ok(SshAuth::Accept)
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
        _cw: u32,
        _rh: u32,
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
        session.data(channel, b"\r\nSW9#".to_vec())?;
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let typed = String::from_utf8_lossy(data).to_string();
        session.data(channel, typed.replace('\n', "\r\n").into_bytes())?;
        self.pending.push_str(&typed);
        let Some(nl) = self.pending.find(['\n', '\r']) else {
            return Ok(());
        };
        let line: String = self.pending.drain(..=nl).collect();
        self.pending = self.pending.trim_start_matches(['\r', '\n']).to_string();
        let body = match line.trim() {
            // The session stops here, the connection still open.
            "show clock" => std::future::pending::<&str>().await,
            "terminal length 0" => "Command authorization failed.\r\n",
            "show version" => "Cisco IOS Software, Version 15.2(4)E7\r\n",
            _ => "",
        };
        session.data(channel, format!("{body}SW9#").into_bytes())?;
        Ok(())
    }
}

async fn goes_dead() -> u16 {
    let key =
        russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519).unwrap();
    let config = Arc::new(server::Config {
        inactivity_timeout: Some(Duration::from_secs(120)),
        auth_rejection_time: Duration::from_millis(1),
        keys: vec![key],
        ..Default::default()
    });
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let config = Arc::clone(&config);
            tokio::spawn(async move {
                let _ = server::run_stream(config, stream, GoesDead::default()).await;
            });
        }
    });
    port
}

/// A connection that dies under a command is found dead by the SSH
/// keepalives within a few of their intervals, not at the command's
/// deadline, and said as a lost connection that took the session with it:
/// the same session can be opened again at once and answers. A device
/// that answers the keepalives is not given up on however long it takes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connection_that_dies_under_a_command_is_found_by_the_keepalives() {
    async fn open(rust: &mut RustSession, port: u16) -> corelens_collect::sidecar::Reply {
        rust.open(
            "s",
            "127.0.0.1",
            port,
            "cisco_ios",
            &auth(),
            &ios(),
            5000,
            5000,
            None,
            "ssh",
            &[],
        )
        .await
        .unwrap()
    }
    let port = goes_dead().await;
    let mut rust = engine().await.with_keepalive(Duration::from_millis(250));
    let opened = open(&mut rust, port).await;
    assert_eq!(opened.status, "ok", "{:?}", opened.error);
    // The refused opening step is said, with the device's words.
    assert_eq!(
        opened.extra["steps_refused"],
        serde_json::json!([{"step": "terminal length 0", "reply": "Command authorization failed."}]),
        "{:?}",
        opened.extra
    );
    // Quiet for several intervals, keepalives answered: still there.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let alive = guarded_run(&mut rust, "s", "show version", "none", &[], 5000)
        .await
        .unwrap();
    assert_eq!(alive.status, "ok", "{:?}", alive.error);

    let started = Instant::now();
    let dead = guarded_run(&mut rust, "s", "show clock", "none", &[], 60_000)
        .await
        .unwrap();
    let waited = started.elapsed();
    assert_eq!(dead.status, "error", "{:?}", dead.error);
    assert!(
        dead.error
            .as_deref()
            .unwrap_or_default()
            .starts_with("connection lost: "),
        "{:?}",
        dead.error
    );
    assert_eq!(
        dead.extra.get("session_closed"),
        Some(&Value::Bool(true)),
        "{:?}",
        dead.extra
    );
    assert!(waited < Duration::from_secs(10), "waited {waited:?}");

    // The session went with the connection: it opens again under its name.
    let again = open(&mut rust, port).await;
    assert_eq!(again.status, "ok", "{:?}", again.error);
    let answered = guarded_run(&mut rust, "s", "show version", "none", &[], 5000)
        .await
        .unwrap();
    assert_eq!(answered.status, "ok", "{:?}", answered.error);
    assert!(answered.raw.contains("15.2(4)E7"), "{:?}", answered.raw);
    rust.quit().await;
}
