//! The session abstraction: every command reaches an engine only through
//! `session::guarded_run` (`session.rs` runs every case the allowlist's
//! implementations share through it). Here a scripted engine collects a
//! device through that path, and a host-key mismatch over SSH is never
//! followed by telnet.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use corelens_catalog::load_dir;
use corelens_collect::run::{collect_device, Quiet, RunOptions, Target, Transport, ViaHop};
use corelens_collect::session::{Allowed, Auth, CollectorSession, Reply, SessionError};
use serde_json::{json, Value};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn auth() -> Auth {
    Auth {
        username: "reader".into(),
        password: "not-a-real-password-fixture".into(),
        enable: None,
        private_key: None,
    }
}

/// What a scripted engine was asked, in order.
#[derive(Default, Clone)]
struct Script {
    /// The status `open` answers per transport; `ok` when not named.
    open_status: Vec<(&'static str, &'static str)>,
    /// Replies by command; a command not named is `unsupported`.
    replies: Vec<(&'static str, &'static str)>,
    calls: Arc<Mutex<Vec<String>>>,
}

impl Script {
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl CollectorSession for Script {
    async fn open(
        &mut self,
        session: &str,
        host: &str,
        port: u16,
        _os: &str,
        _auth: &Auth,
        _spec: &Value,
        _connect_ms: u64,
        _auth_ms: u64,
        _known: Option<&str>,
        transport: &str,
        _via: &[ViaHop],
    ) -> Result<Reply, SessionError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("open {transport} {host}:{port}"));
        let status = self
            .open_status
            .iter()
            .find(|(t, _)| *t == transport)
            .map(|(_, s)| *s)
            .unwrap_or("ok");
        let error = (status != "ok").then(|| format!("fixture {status}"));
        Ok(Reply {
            status: status.into(),
            session: Some(session.into()),
            error,
            extra: [("prompt".to_string(), json!("FIXTURE#"))].into(),
            ..Default::default()
        })
    }
    async fn run(
        &mut self,
        session: &str,
        cmd: &Allowed,
        _parser: &str,
        _also: &[String],
        _timeout_ms: u64,
    ) -> Result<Reply, SessionError> {
        let cmd = cmd.as_str();
        self.calls.lock().unwrap().push(format!("run {cmd}"));
        let reply = match self.replies.iter().find(|(c, _)| *c == cmd) {
            Some((_, raw)) => Reply {
                status: "ok".into(),
                raw: raw.to_string(),
                ..Default::default()
            },
            None => Reply {
                status: "unsupported".into(),
                raw: "% Invalid input detected at '^' marker.".into(),
                error: Some("rejected by device".into()),
                ..Default::default()
            },
        };
        Ok(Reply {
            session: Some(session.into()),
            cmd: Some(cmd.into()),
            ..reply
        })
    }
    async fn switch(
        &mut self,
        session: &str,
        kind: &str,
        name: Option<&str>,
    ) -> Result<Reply, SessionError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("switch {kind} {}", name.unwrap_or("-")));
        Ok(Reply {
            status: "ok".into(),
            session: Some(session.into()),
            ..Default::default()
        })
    }
    async fn close(&mut self, session: &str) -> Result<Reply, SessionError> {
        self.calls.lock().unwrap().push("close".into());
        Ok(Reply {
            status: "ok".into(),
            session: Some(session.into()),
            ..Default::default()
        })
    }
    async fn quit(self) {}
}

fn target(transport: Transport) -> Target {
    Target {
        host: "192.0.2.10".into(),
        port: 22,
        os_hint: Some("cisco_ios".into()),
        transport,
        ..Default::default()
    }
}

/// Any engine collects a device through the same run: it is opened,
/// asked the catalog's commands (each of which the allowlist passed on the
/// way) and closed.
#[tokio::test]
async fn an_engine_collects_through_the_guarded_path() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let engine_script = Script {
        replies: vec![(
            "show version",
            "Cisco IOS Software, C2960X Software (C2960X-UNIVERSALK9-M), Version 15.2(7)E7",
        )],
        ..Default::default()
    };
    let mut engine = engine_script.clone();
    let run = collect_device(
        &mut engine,
        &catalogs,
        &target(Transport::Ssh),
        &auth(),
        &RunOptions {
            light_only: true,
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert_eq!(run.os.as_deref(), Some("cisco_ios"));
    assert!(!run.results.is_empty(), "the plan ran");
    let calls = engine_script.calls();
    assert_eq!(
        calls.first().map(String::as_str),
        Some("open ssh 192.0.2.10:22")
    );
    assert_eq!(calls.last().map(String::as_str), Some("close"));
    let ran: Vec<&str> = calls
        .iter()
        .filter_map(|c| c.strip_prefix("run "))
        .collect();
    assert!(ran.contains(&"show version"), "{ran:?}");
    for cmd in &ran {
        assert!(
            corelens_catalog::verdict(cmd).is_ok(),
            "{cmd:?} reached the engine"
        );
    }
}

/// A host key that does not match is its own status: the run ends there
/// with `host_key`, and telnet is not tried after it, though the target
/// allows telnet when SSH does not answer.
#[tokio::test]
async fn a_host_key_mismatch_is_never_followed_by_telnet() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let engine_script = Script {
        open_status: vec![("ssh", "host_key")],
        ..Default::default()
    };
    let mut engine = engine_script.clone();
    let run = collect_device(
        &mut engine,
        &catalogs,
        &target(Transport::SshThenTelnet),
        &auth(),
        &RunOptions::default(),
        &Quiet,
    )
    .await;
    assert_eq!(run.failure.as_deref(), Some("host_key"));
    assert_eq!(
        engine_script.calls(),
        vec!["open ssh 192.0.2.10:22".to_string()],
        "nothing after the mismatch"
    );
}

/// SSH that does not answer is followed by telnet on port 23, as the
/// target allows: the same policy, on any engine.
#[tokio::test]
async fn ssh_that_does_not_answer_is_followed_by_telnet() {
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let engine_script = Script {
        open_status: vec![("ssh", "timeout")],
        ..Default::default()
    };
    let mut engine = engine_script.clone();
    let run = collect_device(
        &mut engine,
        &catalogs,
        &target(Transport::SshThenTelnet),
        &auth(),
        &RunOptions {
            light_only: true,
            ..Default::default()
        },
        &Quiet,
    )
    .await;
    let calls = engine_script.calls();
    assert_eq!(
        &calls[..2],
        &[
            "open ssh 192.0.2.10:22".to_string(),
            "open telnet 192.0.2.10:23".to_string()
        ],
        "{:?}",
        run.log
    );
}
