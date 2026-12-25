//! The session a collection talks to a device through.
//!
//! `CollectorSession` is the four operations a collection, a live question
//! and a fingerprint pass use: open, run, switch and close (and quit, for the
//! engine behind them). The Rust session engine (`rust_session`) implements
//! it; anything else that does answers with the same [`Reply`] and the same
//! status words (`ok`, `auth`, `host_key`, `timeout`, `error`,
//! `unsupported`, `refused`, …).
//!
//! **The read-only guard sits above every implementation.** A command
//! reaches an implementation only as an [`Allowed`], and the one place an
//! `Allowed` is made is [`guarded_run`], after the read-only allowlist
//! (`corelens_catalog::verdict`) has passed it. A command the allowlist
//! refuses is answered `refused` there and no implementation is called, so
//! no engine can be handed a command the allowlist refuses, whatever built
//! the command.
//!
//! An `Allowed` cannot be made anywhere else:
//!
//! ```compile_fail,E0451
//! let forged = corelens_collect::session::Allowed { cmd: "reload".to_string() };
//! ```

use std::collections::HashMap;
use std::future::Future;
use std::time::Duration;

use corelens_catalog::Verdict;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::run::ViaHop;

/// The failure a device ends with when its session engine stopped
/// answering or could not be started. A run stored by a version that had
/// a second engine may carry `sidecar` for the same thing.
pub const ENGINE_FAILED: &str = "engine";

/// One answer from a session engine, as the contract defines it.
#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct Reply {
    pub id: Value,
    pub status: String,
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub device: Option<String>,
    #[serde(default)]
    pub cmd: Option<String>,
    #[serde(default)]
    pub rows: Vec<Value>,
    #[serde(default)]
    pub raw: String,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub error: Option<String>,
    /// Anything else the engine put beside the contract's fields
    /// (`prompt`, `contexts`, `engine`, `host_key`, …).
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

/// A login, as a session's `open` wants it. Deliberately not `Debug`.
#[derive(Clone, Serialize)]
pub struct Auth {
    pub username: String,
    pub password: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enable: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub private_key: Option<String>,
}

/// Why an engine gave no reply at all. A device that refused a login, did
/// not answer a command or closed its connection is a [`Reply`] with that
/// status, never one of these.
#[derive(Debug, Error)]
pub enum SessionError {
    /// The engine is gone: nothing more will come from it.
    #[error("the session engine stopped answering")]
    Closed,
    /// The engine is still busy with what it was asked and did not answer
    /// in the time given.
    #[error("the session engine did not answer within {0:?}")]
    Timeout(Duration),
    /// A command timed out on the device and its session closed with it;
    /// the engine itself is fine and keeps serving.
    #[error("the device's session closed after a command timed out")]
    SessionGone,
}

/// A command the read-only allowlist has passed. Only [`guarded_run`]
/// makes one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allowed {
    cmd: String,
}

impl Allowed {
    /// The command, exactly as it was checked.
    pub fn as_str(&self) -> &str {
        &self.cmd
    }
}

/// One device's session, as an engine provides it. Implementations never
/// run a command themselves: callers go through [`guarded_run`], which is
/// the only way to get the [`Allowed`] that `run` takes.
pub trait CollectorSession: Send {
    /// Open a session. `known_host_key` is the fingerprint the host-key
    /// store holds for this host: the presented key is checked against it
    /// before any credential is sent, and a mismatch is answered with the
    /// status `host_key`, never `error`. `None` is first contact; the
    /// reply's `host_key` is then the key to remember. `transport` is
    /// `ssh` or `telnet`; `via` the devices to go through, first to last.
    #[allow(clippy::too_many_arguments)] // one open, every part of it
    fn open(
        &mut self,
        session: &str,
        host: &str,
        port: u16,
        os: &str,
        auth: &Auth,
        session_spec: &Value,
        connect_ms: u64,
        auth_ms: u64,
        known_host_key: Option<&str>,
        transport: &str,
        via: &[ViaHop],
    ) -> impl Future<Output = Result<Reply, SessionError>> + Send;

    /// Send one command the allowlist has passed and read its reply,
    /// parsed with `parser` (`none` for the raw text alone).
    fn run(
        &mut self,
        session: &str,
        cmd: &Allowed,
        parser: &str,
        also: &[String],
        timeout_ms: u64,
    ) -> impl Future<Output = Result<Reply, SessionError>> + Send;

    /// Enter the VDOM, security context or vsys `name` of `kind`, or go
    /// back to the system level with `None`, using the catalog's own
    /// commands for it.
    fn switch(
        &mut self,
        session: &str,
        kind: &str,
        name: Option<&str>,
    ) -> impl Future<Output = Result<Reply, SessionError>> + Send;

    /// Close a session.
    fn close(&mut self, session: &str) -> impl Future<Output = Result<Reply, SessionError>> + Send;

    /// End the engine itself once nothing more will be asked of it.
    fn quit(self) -> impl Future<Output = ()> + Send
    where
        Self: Sized;
}

/// Run one command through `session`. **The read-only guard lives here**:
/// every command a collection, a live question or a fingerprint pass sends
/// passes through this function, and one the allowlist refuses is answered
/// `refused` without the session being called.
pub async fn guarded_run<S: CollectorSession>(
    session: &mut S,
    id: &str,
    cmd: &str,
    parser: &str,
    also: &[String],
    timeout_ms: u64,
) -> Result<Reply, SessionError> {
    match check(cmd) {
        Ok(allowed) => session.run(id, &allowed, parser, also, timeout_ms).await,
        Err(refused) => Ok(refused_reply(id, cmd, &refused)),
    }
}

/// The allowlist's verdict on `cmd`, as an [`Allowed`] or the reason it was refused.
pub(crate) fn check(cmd: &str) -> Result<Allowed, String> {
    match corelens_catalog::verdict(cmd) {
        Verdict::Ok => Ok(Allowed {
            cmd: cmd.to_string(),
        }),
        Verdict::Refused(reason) => Err(reason),
    }
}

/// The answer to a refused command: the contract's `refused`, with the
/// allowlist's reason.
fn refused_reply(session: &str, cmd: &str, reason: &str) -> Reply {
    Reply {
        id: Value::Null,
        status: "refused".into(),
        session: Some(session.to_string()),
        cmd: Some(cmd.to_string()),
        error: Some(format!("refused by the read-only allowlist: {reason}")),
        ..Default::default()
    }
}

/// Starts the engine a run's sessions go through (`rust_session::RustStart`
/// starts the Rust session engine). A run keeps one per slot
/// (`collector::SessionSlot`) and starts another when one stops answering.
pub trait StartSession {
    type Session: CollectorSession;
    /// Start it, or say why it could not be started.
    fn start(&self) -> impl Future<Output = Result<Self::Session, String>> + Send;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// An engine that answers every call and writes down what reached it.
    #[derive(Default, Clone)]
    struct Recording {
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl CollectorSession for Recording {
        async fn open(
            &mut self,
            session: &str,
            host: &str,
            _port: u16,
            _os: &str,
            _auth: &Auth,
            _spec: &Value,
            _connect_ms: u64,
            _auth_ms: u64,
            _known: Option<&str>,
            _transport: &str,
            _via: &[ViaHop],
        ) -> Result<Reply, SessionError> {
            self.calls.lock().unwrap().push(format!("open {host}"));
            Ok(Reply {
                status: "ok".into(),
                session: Some(session.into()),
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
            self.calls
                .lock()
                .unwrap()
                .push(format!("run {}", cmd.as_str()));
            Ok(Reply {
                status: "ok".into(),
                session: Some(session.into()),
                cmd: Some(cmd.as_str().into()),
                ..Default::default()
            })
        }
        async fn switch(
            &mut self,
            _session: &str,
            kind: &str,
            _name: Option<&str>,
        ) -> Result<Reply, SessionError> {
            self.calls.lock().unwrap().push(format!("switch {kind}"));
            Ok(Reply {
                status: "ok".into(),
                ..Default::default()
            })
        }
        async fn close(&mut self, _session: &str) -> Result<Reply, SessionError> {
            self.calls.lock().unwrap().push("close".into());
            Ok(Reply {
                status: "ok".into(),
                ..Default::default()
            })
        }
        async fn quit(self) {}
    }

    fn shared_cases() -> Vec<(String, String)> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../resources/catalog/allowlist-cases.json"
        );
        let text = std::fs::read_to_string(path).expect("allowlist-cases.json beside the catalogs");
        serde_json::from_str::<Vec<Value>>(&text)
            .expect("a JSON list")
            .into_iter()
            .map(|c| {
                (
                    c["command"].as_str().unwrap().to_string(),
                    c["verdict"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    }

    /// Every case the allowlist implementations share, through the
    /// guard: a refused one is answered `refused` with the allowlist's own
    /// reason and never reaches the engine; an allowed one reaches it once,
    /// unchanged.
    #[tokio::test]
    async fn a_refused_command_never_reaches_the_engine() {
        let cases = shared_cases();
        assert!(
            cases.iter().any(|(_, v)| v == "ok") && cases.iter().any(|(_, v)| v != "ok"),
            "the fixture has both kinds"
        );
        for (command, expected) in cases {
            let mut engine = Recording::default();
            let reply = guarded_run(&mut engine, "s", &command, "none", &[], 1000)
                .await
                .expect("the guard answers");
            let calls = engine.calls.lock().unwrap().clone();
            if expected == "ok" {
                assert_eq!(reply.status, "ok", "for {command:?}");
                assert_eq!(calls, vec![format!("run {command}")], "for {command:?}");
            } else {
                assert_eq!(reply.status, "refused", "for {command:?}");
                assert_eq!(
                    reply.error.as_deref(),
                    Some(format!("refused by the read-only allowlist: {expected}").as_str()),
                    "for {command:?}"
                );
                assert_eq!(reply.cmd.as_deref(), Some(command.as_str()));
                assert!(
                    calls.is_empty(),
                    "{command:?} reached the engine: {calls:?}"
                );
            }
        }
    }

    /// What reaches the engine is the command the allowlist read, byte for byte.
    #[test]
    fn the_allowed_command_is_the_one_checked() {
        let allowed = check("show ip route 192.0.2.1").expect("a read");
        assert_eq!(allowed.as_str(), "show ip route 192.0.2.1");
        assert_eq!(
            check("show version\nreload").unwrap_err(),
            "carries a newline"
        );
    }
}
