//! How long the Rust session engine waits while a session opens; the
//! older SSH algorithms, offered only to a device that agreed on nothing
//! newer or that was named for them; and telnet, never tried once a
//! device's SSH server has answered.
//!
//! The patience: a device whose management plane takes longer than the connect timeout
//! to send its SSH banner is still reached, and one that answers the
//! handshake and then never grants the channel, or never answers the shell
//! request, is given up on within the same bound, as a timeout.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use corelens_catalog::load_dir;
use corelens_collect::run::{collect_device, OlderSshNeeded, Quiet, RunOptions, Target};
use corelens_collect::rust_session::{RustSession, RustStart};
use corelens_collect::session::{guarded_run, Auth, CollectorSession, Reply, StartSession};
use russh::server::{self, Auth as SshAuth, Msg, Session};
use russh::{Channel, ChannelId};
use serde_json::Value;

mod fake_switch;
use fake_switch::{offers_seen, start_old, start_tapped, OLDER_NAMES};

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

/// A device that answers SSH and then does not do what is asked next.
#[derive(Clone, Copy)]
enum Stall {
    /// The password is never answered: neither taken nor refused.
    Login,
    /// The session channel is never granted.
    Channel,
    /// The channel and the terminal are, the shell request never answered.
    Shell,
    /// The shell is granted and nothing is ever drawn on it.
    Prompt,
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
        if let Stall::Login = self.0 {
            std::future::pending::<()>().await;
        }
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
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if let Stall::Prompt = self.0 {
            session.channel_success(channel)?;
        }
        // Otherwise neither success nor failure; nothing written either way.
        Ok(())
    }
}

async fn stalling(stall: Stall) -> u16 {
    stalling_counted(stall).await.0
}

/// The stalling device's port, and how many connections it has taken.
async fn stalling_counted(stall: Stall) -> (u16, Arc<AtomicUsize>) {
    let connections = Arc::new(AtomicUsize::new(0));
    let taken = Arc::clone(&connections);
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
            taken.fetch_add(1, Ordering::SeqCst);
            let config = Arc::clone(&config);
            tokio::spawn(async move {
                let _ = server::run_stream(config, stream, Stalling(stall)).await;
            });
        }
    });
    (port, connections)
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

/// A device whose SSH server answered and then never completed the login
/// is not tried over telnet when SSH-then-telnet is its transport: it
/// speaks SSH, and its login is not sent in clear text because the login
/// was slow. The log says telnet was not
/// tried, and nothing connected to the device a second time (its telnet
/// port here is its SSH port). The run ends as a login not completed in
/// time, which is what it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_login_not_completed_in_time_is_not_a_reason_for_telnet() {
    /// The run's log through `conn`.
    async fn stalled_login<S: CollectorSession>(conn: &mut S, engine: &str) -> Vec<String> {
        let (port, connections) = stalling_counted(Stall::Login).await;
        let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
        let target = Target {
            host: "127.0.0.1".into(),
            port,
            os_hint: Some("cisco_ios".into()),
            transport: corelens_collect::run::Transport::SshThenTelnet,
            ..Default::default()
        };
        let run = collect_device(
            conn,
            &catalogs,
            &target,
            &auth(),
            &RunOptions {
                light_only: true,
                connect_ms: 2000,
                auth_ms: 1000,
                ..Default::default()
            },
            &Quiet,
        )
        .await;
        assert_eq!(
            run.failure.as_deref(),
            Some("login_timeout"),
            "{engine}: {:?}",
            run.log
        );
        assert!(
            run.log
                .iter()
                .any(|l| l.starts_with("SSH on 127.0.0.1 answered, so telnet was not tried (")),
            "{engine}: {:?}",
            run.log
        );
        assert!(
            !run.log.iter().any(|l| l.contains("trying telnet")),
            "{engine}: telnet was tried: {:?}",
            run.log
        );
        assert_eq!(connections.load(Ordering::SeqCst), 1, "{engine}");
        assert!(!run.log.iter().any(|l| l.contains(PASSWORD)), "{engine}");
        run.log
    }
    let mut rust = engine().await.with_patience(Duration::from_secs(1));
    stalled_login(&mut rust, "rust").await;
    rust.quit().await;
}

/// A device whose session never opened ends its run with what stopped
/// it, each in its own word: a port that refused the connection, a login
/// not completed in time, and a login taken with no prompt after it. None
/// of them is `timeout`, which is a command's: no command was sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_that_never_opened_says_what_stopped_it() {
    async fn collected(port: u16) -> corelens_collect::run::DeviceRun {
        let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
        let target = Target {
            host: "127.0.0.1".into(),
            port,
            os_hint: Some("cisco_ios".into()),
            ..Default::default()
        };
        let mut rust = engine().await.with_patience(Duration::from_secs(1));
        let run = collect_device(
            &mut rust,
            &catalogs,
            &target,
            &auth(),
            &RunOptions {
                light_only: true,
                connect_ms: 2000,
                auth_ms: 1000,
                ..Default::default()
            },
            &Quiet,
        )
        .await;
        rust.quit().await;
        run
    }

    // Nothing listens on the port: the listener that held it is gone.
    let closed = {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        listener.local_addr().unwrap().port()
    };
    let run = collected(closed).await;
    assert_eq!(
        run.failure.as_deref(),
        Some("connection_refused"),
        "{:?}",
        run.log
    );

    // The device answers and the login is never taken or refused.
    let run = collected(stalling(Stall::Login).await).await;
    assert_eq!(
        run.failure.as_deref(),
        Some("login_timeout"),
        "{:?}",
        run.log
    );

    // The login is taken and the shell granted, and no prompt is drawn.
    let run = collected(stalling(Stall::Prompt).await).await;
    assert_eq!(run.failure.as_deref(), Some("no_prompt"), "{:?}", run.log);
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

    rust.quit().await;
}

/// Through the collector, a switch that agrees on none of the newer
/// algorithms is connected to once more with the older ones offered after
/// them, and its log says so and names what it offers and what was
/// agreed. A run that forbids that does not connect again and the switch
/// is not reached; a switch named for the older algorithms is offered
/// them on its first connection. A switch that agrees on something newer
/// is connected to once and is never offered an older algorithm.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_switch_that_agrees_on_nothing_newer_is_reached_with_the_older_algorithms() {
    /// What the log of the first run through `conn` says of SSH.
    async fn older_ssh<S: CollectorSession>(conn: &mut S, engine: &str) -> Vec<String> {
        let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
        let (old, tap) = start_old().await;
        let target = Target {
            host: "127.0.0.1".into(),
            port: old,
            os_hint: Some("cisco_ios".into()),
            ..Default::default()
        };
        let light = RunOptions {
            light_only: true,
            ..Default::default()
        };
        let run = collect_device(conn, &catalogs, &target, &auth(), &light, &Quiet).await;
        assert_eq!(run.failure, None, "{engine}: {:?}", run.log);
        assert!(
            run.log.iter().any(|l| l
                == "127.0.0.1 agreed on none of the newer SSH algorithms (for the key exchange it offers diffie-hellman-group14-sha1); connecting again with the older ones offered after them"),
            "{engine}: {:?}",
            run.log
        );
        assert!(
            run.log.iter().any(|l| l
                == "SSH with 127.0.0.1: key exchange diffie-hellman-group14-sha1, host key ssh-ed25519, cipher aes128-cbc, MAC hmac-sha1 (older algorithms)"),
            "{engine}: {:?}",
            run.log
        );
        assert_eq!(
            tap.connections(),
            2,
            "{engine}: one connection, then one more"
        );
        assert_eq!(
            tap.offered(),
            1,
            "{engine}: the login was sent once, on the second"
        );
        assert!(!run.log.iter().any(|l| l.contains(PASSWORD)), "{engine}");
        let said: Vec<String> = run
            .log
            .iter()
            .filter(|l| l.contains("SSH"))
            .cloned()
            .collect();

        // Forbidden for the run: not connected to again, and said.
        let (old, tap) = start_old().await;
        let target = Target {
            port: old,
            ..target.clone()
        };
        let forbidden = RunOptions {
            light_only: true,
            forbid_older_ssh: true,
            ..Default::default()
        };
        let refused = collect_device(conn, &catalogs, &target, &auth(), &forbidden, &Quiet).await;
        assert_eq!(
            refused.failure.as_deref(),
            Some("error"),
            "{engine}: {:?}",
            refused.log
        );
        assert!(
            refused.log.iter().any(|l| l
                == "127.0.0.1 agreed on none of the newer SSH algorithms (for the key exchange it offers diffie-hellman-group14-sha1); the older ones are not allowed in this run, so it was not connected to again"),
            "{engine}: {:?}",
            refused.log
        );
        assert_eq!(tap.connections(), 1, "{engine}");
        assert_eq!(tap.offered(), 0, "{engine}");

        // Named for them, even in a run that forbids the second
        // connection: offered at once.
        let named = RunOptions {
            light_only: true,
            forbid_older_ssh: true,
            legacy_ssh: BTreeSet::from(["127.0.0.1".to_string()]),
            ..Default::default()
        };
        let run = collect_device(conn, &catalogs, &target, &auth(), &named, &Quiet).await;
        assert_eq!(run.failure, None, "{engine}: {:?}", run.log);
        assert!(
            run.log
                .iter()
                .any(|l| l
                    == "older SSH algorithms offered to 127.0.0.1 at once: its address is listed for them"),
            "{engine}: {:?}",
            run.log
        );
        assert!(
            run.log
                .iter()
                .any(|l| l
                    .starts_with("SSH with 127.0.0.1: key exchange diffie-hellman-group14-sha1")),
            "{engine}: {:?}",
            run.log
        );
        assert_eq!(
            tap.connections(),
            2,
            "{engine}: the one refused before, and this one"
        );

        // A switch that agrees on something newer: one connection, and no
        // older algorithm in what it was offered.
        let (new, tap) = start_tapped().await;
        let (front, offers) = offers_seen(new).await;
        let target = Target {
            port: front,
            ..target.clone()
        };
        let run = collect_device(conn, &catalogs, &target, &auth(), &light, &Quiet).await;
        assert_eq!(run.failure, None, "{engine}: {:?}", run.log);
        assert_eq!(tap.connections(), 1, "{engine}");
        let offers = offers.lock().unwrap().clone();
        assert_eq!(offers.len(), 1, "{engine}");
        assert!(
            offers[0].contains("curve25519-sha256"),
            "{engine}: {:?}",
            offers[0]
        );
        for older in OLDER_NAMES {
            assert!(
                !offers[0].contains(older),
                "{engine}: {older} was offered to a switch that agrees on newer ones"
            );
        }
        assert!(
            !run.log.iter().any(|l| l.contains("older")),
            "{engine}: {:?}",
            run.log
        );
        said
    }
    let mut rust = engine().await;
    older_ssh(&mut rust, "rust").await;
    rust.quit().await;
}

/// A switch that needed the older algorithms is refused once, not once
/// for each of its sessions: the session after the one that found out
/// opens with them at once, and the log says why. Told so from an earlier
/// run, the next run's first connection offers them too. A run that
/// forbids the older algorithms connects with the newer ones whatever was
/// remembered, and what was remembered is dropped.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_switch_that_needed_the_older_algorithms_is_not_refused_again_for_each_session() {
    async fn remembered<S: CollectorSession>(conn: &mut S, engine: &str) -> Vec<String> {
        let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
        let about_ssh = |log: &[String]| -> Vec<String> {
            log.iter().filter(|l| l.contains("SSH")).cloned().collect()
        };
        // No hint: a fingerprint session, then the catalog's own.
        let (old, tap) = start_old().await;
        let target = Target {
            host: "127.0.0.1".into(),
            port: old,
            ..Default::default()
        };
        let needed = OlderSshNeeded::default();
        let light = RunOptions {
            light_only: true,
            older_ssh_needed: needed.clone(),
            ..Default::default()
        };
        let run = collect_device(conn, &catalogs, &target, &auth(), &light, &Quiet).await;
        assert_eq!(run.failure, None, "{engine}: {:?}", run.log);
        assert_eq!(
            tap.connections(),
            3,
            "{engine}: refused once, then one connection for each session: {:?}",
            run.log
        );
        assert_eq!(
            run.log
                .iter()
                .filter(|l| l.contains("agreed on none of the newer SSH algorithms"))
                .count(),
            1,
            "{engine}: {:?}",
            run.log
        );
        assert!(
            run.log.iter().any(|l| l
                == "older SSH algorithms offered to 127.0.0.1 at once: it agreed on none of the newer ones earlier in this run"),
            "{engine}: {:?}",
            run.log
        );
        assert_eq!(
            needed.take_change("127.0.0.1", old),
            Some(true),
            "{engine}: the run says what it learned"
        );
        assert_eq!(needed.take_change("127.0.0.1", old), None, "{engine}: once");
        let mut said = about_ssh(&run.log);

        // The next run, told what the last one learned: never refused.
        let (old, tap) = start_old().await;
        let target = Target {
            port: old,
            ..target.clone()
        };
        let known = OlderSshNeeded::from_earlier_runs([format!("127.0.0.1:{old}")]);
        let next = RunOptions {
            light_only: true,
            older_ssh_needed: known.clone(),
            ..Default::default()
        };
        let run = collect_device(conn, &catalogs, &target, &auth(), &next, &Quiet).await;
        assert_eq!(run.failure, None, "{engine}: {:?}", run.log);
        assert_eq!(
            tap.connections(),
            2,
            "{engine}: one connection for each session: {:?}",
            run.log
        );
        assert!(
            run.log.iter().any(|l| l
                == "older SSH algorithms offered to 127.0.0.1 at once: it agreed on none of the newer ones on an earlier run"),
            "{engine}: {:?}",
            run.log
        );
        assert!(
            !run.log
                .iter()
                .any(|l| l.contains("agreed on none of the newer SSH")),
            "{engine}: {:?}",
            run.log
        );
        assert_eq!(
            known.take_change("127.0.0.1", old),
            None,
            "{engine}: nothing new to keep"
        );
        said.extend(about_ssh(&run.log));

        // Forbidden for the run: the newer ones alone, whatever was
        // remembered, and that is no longer remembered.
        let (old, tap) = start_old().await;
        let target = Target {
            port: old,
            ..target.clone()
        };
        let known = OlderSshNeeded::from_earlier_runs([format!("127.0.0.1:{old}")]);
        let forbidden = RunOptions {
            light_only: true,
            forbid_older_ssh: true,
            older_ssh_needed: known.clone(),
            ..Default::default()
        };
        let refused = collect_device(conn, &catalogs, &target, &auth(), &forbidden, &Quiet).await;
        assert_eq!(
            refused.failure.as_deref(),
            Some("error"),
            "{engine}: {:?}",
            refused.log
        );
        assert_eq!(tap.connections(), 1, "{engine}: {:?}", refused.log);
        assert_eq!(tap.offered(), 0, "{engine}");
        assert!(
            refused.log.iter().any(|l| l
                == "127.0.0.1 needed the older SSH algorithms on an earlier run; they are not allowed in this run, so it is connected to with the newer ones alone and that is no longer remembered"),
            "{engine}: {:?}",
            refused.log
        );
        assert_eq!(
            known.take_change("127.0.0.1", old),
            Some(false),
            "{engine}: the run says what to forget"
        );
        // Without the names of what the device offers, which follow these words.
        said.extend(about_ssh(&refused.log).into_iter().map(|l| {
            match l.split_once(" are offered as well: ") {
                Some((ours, _)) => ours.to_string(),
                None => l,
            }
        }));
        said
    }
    let mut rust = engine().await;
    remembered(&mut rust, "rust").await;
    rust.quit().await;
}

/// A hardened switch locked to the NIST ECDH key exchanges is reached
/// without the older algorithms: those curves are offered to every device,
/// as the classic crawler offers them, the one agreed is the first of them
/// in the session's order, and a session on them is not called one on
/// older algorithms.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_switch_locked_to_nist_ecdh_is_reached_without_the_older_algorithms() {
    use russh::kex;
    let nist = russh::Preferred {
        kex: std::borrow::Cow::Borrowed(&[kex::ECDH_SHA2_NISTP521, kex::ECDH_SHA2_NISTP384]),
        ..russh::Preferred::DEFAULT
    };
    let (port, tap) = fake_switch::start_offering(nist.clone()).await;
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
    // The curve agreed is the first of the switch's two in the session's
    // own order of preference.
    let ours = corelens_discover::ssh::modern_device_algorithms();
    let first = ours
        .kex
        .iter()
        .find(|k| nist.kex.contains(k))
        .expect("the session offers the switch's curves");
    assert!(
        names.starts_with(&format!("key exchange {},", first.as_ref())),
        "{names}"
    );
    assert_eq!(opened.extra["ssh_older_algorithms"], false, "{names}");
    assert!(tap.offered() >= 1);
    let _ = rust.close("n").await;
    rust.quit().await;
}

/// A device that agrees on no algorithm Corelens offers without the
/// older ones, in a run that forbids those, is not tried over telnet when
/// SSH-then-telnet is its transport: SSH answered, and the credentials
/// are not sent in clear text. The log says what would reach it.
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
            .contains("Offer the older SSH algorithms at once to these devices"),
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
            forbid_older_ssh: true,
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
        run.log.iter().any(|l| l
            .contains("Offer the older SSH algorithms at once to these devices")
            && l.contains("telnet was not tried")),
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
    async fn open(rust: &mut RustSession, port: u16) -> Reply {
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
