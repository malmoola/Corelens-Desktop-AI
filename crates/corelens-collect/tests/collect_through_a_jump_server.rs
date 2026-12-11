//! A device behind a jump server, collected through the jump server's
//! SSH direct-tcpip tunnel by the Rust session engine: the device's own
//! host key is checked and reported, the jump server's key is reported for
//! remembering, each login goes only to its own server, nothing is typed on
//! the jump server, and a device whose tunnel does not open is not tried
//! straight from here instead.
//!
//! The jump server is a russh server on the loopback that opens a tunnel
//! to one documentation address only, mapped to the fake switch's port,
//! and refuses a session channel. Obviously fake secrets.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use corelens_catalog::load_dir;
use corelens_collect::run::{collect_device, Quiet, RunOptions, Target, Transport, ViaHop};
use corelens_collect::rust_session::{RustSession, RustStart};
use corelens_collect::session::{guarded_run, CollectorSession, StartSession};
use corelens_collect::sidecar::Auth;
use russh::server::{self, Auth as SshAuth, Msg, Session};
use russh::Channel;
use serde_json::Value;

mod fake_switch;
use fake_switch::start_tapped;

/// The device's address, which only the jump server reaches.
const FAR: &str = "198.51.100.9";

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

async fn engine() -> RustSession {
    RustStart::new(repo().join("resources/templates/ntc"))
        .start()
        .await
        .expect("the Rust engine starts")
}

fn device_login() -> Auth {
    Auth {
        username: "reader".into(),
        password: "correct-horse-fixture".into(),
        enable: None,
        private_key: None,
    }
}

fn jump_login(password: &str) -> Auth {
    Auth {
        username: "jumper".into(),
        password: password.into(),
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

#[derive(Default)]
struct Seen {
    logins: Vec<String>,
    sessions: usize,
    tunnels: Vec<String>,
}

#[derive(Clone)]
struct JumpServer {
    device_port: u16,
    seen: Arc<Mutex<Seen>>,
}

impl server::Handler for JumpServer {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<SshAuth, Self::Error> {
        self.seen
            .lock()
            .unwrap()
            .logins
            .push(format!("{user}:{password}"));
        if user == "jumper" && password == "jump-fixture" {
            Ok(SshAuth::Accept)
        } else {
            Ok(SshAuth::Reject {
                proceed_with_methods: None,
                partial_success: false,
            })
        }
    }

    async fn channel_open_session(
        &mut self,
        _c: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _s: &mut Session,
    ) -> Result<(), Self::Error> {
        self.seen.lock().unwrap().sessions += 1;
        reply
            .reject(russh::ChannelOpenFailure::AdministrativelyProhibited)
            .await;
        Ok(())
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host_to_connect: &str,
        port_to_connect: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.seen
            .lock()
            .unwrap()
            .tunnels
            .push(format!("{host_to_connect}:{port_to_connect}"));
        let far = if host_to_connect == FAR && port_to_connect == 22 {
            tokio::net::TcpStream::connect(("127.0.0.1", self.device_port))
                .await
                .ok()
        } else {
            None
        };
        let Some(mut far) = far else {
            reply.reject(russh::ChannelOpenFailure::ConnectFailed).await;
            return Ok(());
        };
        reply.accept().await;
        tokio::spawn(async move {
            let mut near = channel.into_stream();
            let _ = tokio::io::copy_bidirectional(&mut near, &mut far).await;
        });
        Ok(())
    }
}

async fn start_jump(device_port: u16) -> (u16, Arc<Mutex<Seen>>) {
    start_jump_with(device_port, false).await
}

/// A jump server; with `new_key_each_time`, one that presents a different
/// host key on every connection, as something put in its place would.
async fn start_jump_with(device_port: u16, new_key_each_time: bool) -> (u16, Arc<Mutex<Seen>>) {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let config_with = || {
        let key =
            russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519)
                .unwrap();
        Arc::new(server::Config {
            inactivity_timeout: Some(Duration::from_secs(60)),
            auth_rejection_time: Duration::from_millis(1),
            keys: vec![key],
            ..Default::default()
        })
    };
    let mut config = config_with();
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let handler = JumpServer {
        device_port,
        seen: Arc::clone(&seen),
    };
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            if new_key_each_time {
                config = config_with();
            }
            let (config, handler) = (Arc::clone(&config), handler.clone());
            tokio::spawn(async move {
                let _ = server::run_stream(config, stream, handler).await;
            });
        }
    });
    (port, seen)
}

#[tokio::test]
async fn a_session_through_a_jump_server_checks_the_device_s_own_key_and_runs() {
    let (device_port, tap) = start_tapped().await;
    let (jump_port, jump) = start_jump(device_port).await;
    let via = [ViaHop::jump_server(
        "127.0.0.1",
        jump_port,
        None,
        jump_login("jump-fixture"),
    )];
    let mut rust = engine().await;
    let opened = rust
        .open(
            "j",
            FAR,
            22,
            "cisco_ios",
            &device_login(),
            &ios(),
            5000,
            5000,
            None,
            "ssh",
            &via,
        )
        .await
        .unwrap();
    assert_eq!(opened.status, "ok", "{:?}", opened.error);
    // The device's own key, checked here and first seen.
    assert!(
        opened.extra["host_key"]
            .as_str()
            .is_some_and(|k| k.starts_with("SHA256:")),
        "{:?}",
        opened.extra
    );
    assert_eq!(opened.extra["host_key_first_seen"], true);
    // The jump server named, and its key given for remembering.
    assert_eq!(opened.extra["via"], serde_json::json!(["127.0.0.1"]));
    assert!(opened.extra["jump_host_key"]
        .as_str()
        .is_some_and(|k| k.starts_with("SHA256:")));
    assert_eq!(opened.extra["jump_host_key_first_seen"], true);
    assert_ne!(opened.extra["jump_host_key"], opened.extra["host_key"]);

    let reply = guarded_run(&mut rust, "j", "show version", "none", &[], 10_000)
        .await
        .unwrap();
    assert_eq!(reply.status, "ok", "{:?}", reply.error);
    let _ = rust.close("j").await;

    let jump = jump.lock().unwrap();
    assert_eq!(jump.logins, vec!["jumper:jump-fixture".to_string()]);
    assert_eq!(jump.tunnels, vec![format!("{FAR}:22")]);
    assert_eq!(jump.sessions, 0, "nothing is typed on a jump server");
    assert_eq!(tap.offered(), 1, "the device's login went to the device");
    assert!(tap.typed().iter().any(|l| l.contains("show version")));
}

#[tokio::test]
async fn a_remembered_key_the_device_no_longer_has_is_refused_through_the_tunnel() {
    let (device_port, tap) = start_tapped().await;
    let (jump_port, _jump) = start_jump(device_port).await;
    let via = [ViaHop::jump_server(
        "127.0.0.1",
        jump_port,
        None,
        jump_login("jump-fixture"),
    )];
    let mut rust = engine().await;
    let opened = rust
        .open(
            "k",
            FAR,
            22,
            "cisco_ios",
            &device_login(),
            &ios(),
            5000,
            5000,
            Some("SHA256:notTheKeyThisSwitchHasAAAAAAAAAAAAAAAAAAAAAA"),
            "ssh",
            &via,
        )
        .await
        .unwrap();
    assert_eq!(opened.status, "host_key", "{:?}", opened.error);
    assert_eq!(tap.offered(), 0, "no login was sent to the device");
}

#[tokio::test]
async fn a_device_behind_a_jump_server_is_collected_and_never_tried_directly() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let (device_port, _tap) = start_tapped().await;
    let (jump_port, _jump) = start_jump(device_port).await;
    let target = |password: &str| Target {
        host: FAR.into(),
        port: 22,
        os_hint: Some("cisco_ios".into()),
        transport: Transport::Ssh,
        via: vec![ViaHop::jump_server(
            "127.0.0.1",
            jump_port,
            None,
            jump_login(password),
        )],
        ..Default::default()
    };
    let mut rust = engine().await;
    let run = collect_device(
        &mut rust,
        &catalogs,
        &target("jump-fixture"),
        &device_login(),
        &RunOptions {
            light_only: true,
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    assert!(run.failure.is_none(), "{:?}", run.log);
    assert_eq!(run.reached_via, vec!["127.0.0.1".to_string()]);
    // Both keys are given back to be remembered, each its own.
    assert!(run.host_key.is_some() && run.host_key_first_seen, "{run:?}");
    assert!(
        run.jump_host_key.is_some() && run.jump_host_key_first_seen,
        "{run:?}"
    );
    assert_ne!(run.jump_host_key, run.host_key);
    assert!(
        run.log
            .iter()
            .any(|l| l.contains(&format!("reaching {FAR} through the jump server 127.0.0.1"))),
        "{:?}",
        run.log
    );

    // The jump server refusing its login fails the device; nothing is
    // tried straight from here, and the log says why.
    let run = collect_device(
        &mut rust,
        &catalogs,
        &target("wrong-fixture"),
        &device_login(),
        &RunOptions {
            light_only: true,
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    assert!(run.failure.is_some(), "{:?}", run.log);
    assert!(
        run.log.iter().any(|l| l.contains("not tried directly")),
        "{:?}",
        run.log
    );
    assert!(
        !run.log
            .iter()
            .any(|l| l.contains("reaching") && l.contains("directly")),
        "{:?}",
        run.log
    );
}

#[test]
fn a_jump_server_s_login_never_prints() {
    let hop = ViaHop::jump_server("192.0.2.5", 22, None, jump_login("jump-fixture"));
    let printed = format!("{hop:?}");
    assert!(!printed.contains("jump-fixture"), "{printed}");
    assert!(printed.contains("jumper"), "{printed}");
    assert!(hop.is_jump_server());
    // And it is never handed to the sidecar.
    let sent = serde_json::to_string(&hop).unwrap();
    assert!(!sent.contains("jump-fixture"), "{sent}");
}

/// A device's sessions after the first (the real one after the fingerprint
/// pass) check the jump server against the key the first was shown: one
/// that presents another key the second time is refused before its login
/// is sent again, and the device fails on it.
#[tokio::test]
async fn a_jump_server_whose_key_changes_between_a_device_s_sessions_is_refused() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let (device_port, tap) = start_tapped().await;
    let (jump_port, jump) = start_jump_with(device_port, true).await;
    let target = Target {
        host: FAR.into(),
        port: 22,
        // No hint: a fingerprint session first, then the real one.
        os_hint: None,
        transport: Transport::Ssh,
        via: vec![ViaHop::jump_server(
            "127.0.0.1",
            jump_port,
            None,
            jump_login("jump-fixture"),
        )],
        ..Default::default()
    };
    let mut rust = engine().await;
    let run = collect_device(
        &mut rust,
        &catalogs,
        &target,
        &device_login(),
        &RunOptions {
            light_only: true,
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    assert_eq!(run.failure.as_deref(), Some("host_key"), "{:?}", run.log);
    assert_eq!(
        jump.lock().unwrap().logins,
        vec!["jumper:jump-fixture".to_string()],
        "the jump server's login went only to the key first shown"
    );
    assert_eq!(
        tap.offered(),
        1,
        "the device's login went only through the first tunnel"
    );
}
