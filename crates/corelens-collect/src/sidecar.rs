//! The JSON-lines client for the sidecar (`sidecar/corelens_sidecar/protocol.py`
//! is the other half). One process, spawned from a path the caller resolved
//! — the install directory in production, a venv in development — with
//! requests on stdin and responses and events on stdout. Secrets go down
//! stdin inside `open` and nowhere else: never argv, never the environment.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{mpsc, oneshot};

use crate::run::ViaHop;
use crate::session::{Allowed, CollectorSession, StartSession};

/// Where the sidecar's interpreter is and how to start it.
#[derive(Debug, Clone)]
pub struct SidecarLocation {
    /// The interpreter: `<resources>/sidecar/python.exe` installed, or a venv's `python` in development.
    pub python: PathBuf,
    /// The directory holding the `corelens_sidecar` package (`-m` finds it from here).
    pub cwd: PathBuf,
    /// `resources/templates/ntc` — sent in `hello`.
    pub templates_dir: PathBuf,
}

#[derive(Debug, Error)]
pub enum SidecarError {
    #[error("the sidecar could not be started: {0}")]
    Spawn(std::io::Error),
    #[error("the sidecar closed its output")]
    Closed,
    /// The interpreter ended before it answered; what it wrote to its error
    /// output then (a module or a shared library it could not load).
    #[error("the sidecar stopped before it answered{}", said(.0))]
    Exited(String),
    #[error("the sidecar answered something that is not JSON: {0}")]
    BadLine(String),
    #[error("the sidecar did not answer within {0:?}")]
    Timeout(Duration),
    /// A command timed out on the device and the SSH session closed
    /// with it; the sidecar itself is fine and keeps serving.
    #[error("the device's session closed after a command timed out")]
    SessionGone,
    #[error("the sidecar refused: {0}")]
    Protocol(String),
}

fn said(stderr: &str) -> String {
    if stderr.is_empty() {
        " (it wrote nothing to its error output)".into()
    } else {
        format!(": {stderr}")
    }
}

/// How much of the interpreter's error output is kept to explain a start
/// that failed: its last lines, each cut short.
/// Why the sidecar answers no session behind a jump server.
pub const JUMP_SERVER_UNSUPPORTED: &str =
    "a device behind a jump server is reached by the Rust session engine only; the Python sidecar opens no SSH tunnel";

const STDERR_LINES: usize = 20;
const STDERR_LINE_CHARS: usize = 300;

/// One answer from the sidecar, as the contract defines it.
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
    /// Anything else the sidecar put beside the contract's fields (`prompt`, `contexts`, versions).
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

/// An `event` line: a log line or a host key seen.
#[derive(Debug, Clone, Deserialize)]
pub struct Event {
    pub event: String,
    #[serde(default)]
    pub session: Option<String>,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

/// A login, as the sidecar's `open` wants it. Deliberately not `Debug`.
#[derive(Clone, Serialize)]
pub struct Auth {
    pub username: String,
    pub password: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enable: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub private_key: Option<String>,
}

/// The few variables the interpreter needs from the parent. The rest of
/// the environment is not passed: nothing of the operator's reaches the
/// sidecar but what it needs to run. On Windows, Python cannot open a
/// socket or seed its random source without `SYSTEMROOT` (WSAStartup fails
/// with 10106), and paramiko reads `USERPROFILE` for `~`.
fn inherited_env() -> Vec<(String, String)> {
    inherited_from(|k| std::env::var(k).ok())
}

/// The variables of `get` the interpreter is given: what it needs to start
/// and find its files, nothing that could carry a secret.
fn inherited_from(get: impl Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    let keep: &[&str] = if cfg!(windows) {
        &[
            "PATH",
            "SYSTEMROOT",
            "SystemRoot",
            "WINDIR",
            "TEMP",
            "TMP",
            "USERPROFILE",
            "LOCALAPPDATA",
            "APPDATA",
            "COMSPEC",
            "PATHEXT",
            "NUMBER_OF_PROCESSORS",
            "PROCESSOR_ARCHITECTURE",
        ]
    } else if cfg!(target_os = "linux") {
        // An interpreter installed without administrator rights finds its
        // own shared library through the library path.
        &[
            "PATH",
            "HOME",
            "TMPDIR",
            "LANG",
            "LC_ALL",
            "LD_LIBRARY_PATH",
        ]
    } else {
        &["PATH", "HOME", "TMPDIR", "LANG", "LC_ALL"]
    };
    keep.iter()
        .filter_map(|k| get(k).map(|v| ((*k).to_string(), v)))
        .collect()
}

pub struct Sidecar {
    child: Child,
    stdin: ChildStdin,
    next_id: AtomicU64,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Reply>>>>,
    events: mpsc::UnboundedReceiver<Event>,
    /// Kept so a caller can drain events after the fact.
    pub hello: Option<Reply>,
    /// Added to a command's own timeout before the client gives up on the
    /// sidecar's reply; `REPLY_SLACK` outside tests.
    reply_slack: Duration,
}

/// How long past a command's own timeout the client waits for the
/// sidecar's reply before it counts the sidecar as stuck.
pub const REPLY_SLACK: Duration = Duration::from_secs(15);

impl Sidecar {
    /// Start the process and say hello. Fails if it cannot start or does not
    /// answer within ten seconds — a wrong interpreter path shows up here,
    /// not on the first device.
    pub async fn spawn(location: &SidecarLocation) -> Result<Sidecar, SidecarError> {
        let mut command = Command::new(&location.python);
        // The interpreter is a console program; started from a windowed
        // app, Windows gives it a console window of its own unless told not to.
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let mut child = command
            .arg("-m")
            .arg("corelens_sidecar")
            .current_dir(&location.cwd)
            .env_clear()
            .envs(inherited_env())
            .env("PYTHONIOENCODING", "utf-8")
            .env("PYTHONDONTWRITEBYTECODE", "1")
            // Only the interpreter's own folder and its ._pth decide what is imported.
            .env("PYTHONNOUSERSITE", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(SidecarError::Spawn)?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        // The error output is read all the time, so the pipe never fills;
        // its last lines are kept only until the sidecar has answered, to
        // say why it did not start. Nothing after that is kept.
        let stderr = child.stderr.take().expect("piped stderr");
        let early: Arc<Mutex<Option<VecDeque<String>>>> =
            Arc::new(Mutex::new(Some(VecDeque::new())));
        let keep = early.clone();
        let stderr_reader = tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(tail) = keep.lock().unwrap().as_mut() {
                    tail.push_back(line.chars().take(STDERR_LINE_CHARS).collect());
                    while tail.len() > STDERR_LINES {
                        tail.pop_front();
                    }
                }
            }
        });
        let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Reply>>>> = Arc::default();
        let (event_tx, events) = mpsc::unbounded_channel();
        let reader_pending = pending.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if line.trim().is_empty() {
                    continue;
                }
                let Ok(value) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if value.get("event").is_some() {
                    if let Ok(ev) = serde_json::from_value::<Event>(value) {
                        let _ = event_tx.send(ev);
                    }
                    continue;
                }
                let Ok(reply) = serde_json::from_value::<Reply>(value) else {
                    continue;
                };
                let id = reply.id.as_u64();
                if let Some(id) = id {
                    if let Some(tx) = reader_pending.lock().unwrap().remove(&id) {
                        let _ = tx.send(reply);
                    }
                }
            }
            // The process went away: every waiter learns it.
            reader_pending.lock().unwrap().clear();
        });
        let mut sidecar = Sidecar {
            child,
            stdin,
            next_id: AtomicU64::new(1),
            pending,
            events,
            hello: None,
            reply_slack: REPLY_SLACK,
        };
        let hello = match sidecar
            .request(json!({"op": "hello", "protocol": 1, "templates_dir": location.templates_dir.to_string_lossy()}), Duration::from_secs(10))
            .await
        {
            Ok(hello) => hello,
            Err(SidecarError::Closed) => {
                // Let it finish and its error output be read to the end.
                let _ = tokio::time::timeout(Duration::from_secs(2), sidecar.child.wait()).await;
                let _ = tokio::time::timeout(Duration::from_secs(2), stderr_reader).await;
                let tail = early.lock().unwrap().take().unwrap_or_default();
                return Err(SidecarError::Exited(tail.into_iter().collect::<Vec<_>>().join("\n").trim().to_string()));
            }
            Err(e) => return Err(e),
        };
        *early.lock().unwrap() = None;
        if hello.status != "ok" {
            return Err(SidecarError::Protocol(
                hello.error.unwrap_or_else(|| "hello failed".into()),
            ));
        }
        sidecar.hello = Some(hello);
        Ok(sidecar)
    }

    /// The wait past a command's timeout for the sidecar's reply.
    pub fn reply_slack(&self) -> Duration {
        self.reply_slack
    }

    /// A shorter wait for the sidecar's reply, for tests that make it stall.
    pub fn set_reply_slack(&mut self, slack: Duration) {
        self.reply_slack = slack;
    }

    /// Send one request and wait for its answer. `body` must not carry `id`.
    /// Private: a command reaches the process only through `run`.
    async fn request(&mut self, mut body: Value, timeout: Duration) -> Result<Reply, SidecarError> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        body["id"] = json!(id);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        let mut line =
            serde_json::to_string(&body).map_err(|e| SidecarError::Protocol(e.to_string()))?;
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|_| SidecarError::Closed)?;
        self.stdin.flush().await.map_err(|_| SidecarError::Closed)?;
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(reply)) => Ok(reply),
            Ok(Err(_)) => Err(SidecarError::Closed),
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                Err(SidecarError::Timeout(timeout))
            }
        }
    }

    /// Open a session. `known_host_key` is the fingerprint Corelens's store
    /// holds for this host: the sidecar checks the presented key
    /// against it before any credential is sent and answers `host_key` on a
    /// mismatch. `None` is first contact; the reply's `host_key` is then the
    /// key to remember.
    #[allow(clippy::too_many_arguments)] // one request, every field of it
    pub async fn open(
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
    ) -> Result<Reply, SidecarError> {
        // The sidecar opens no SSH tunnel: a session behind a jump server
        // is never asked of it, and the jump server's login never sent.
        if via.iter().any(ViaHop::is_jump_server) {
            return Ok(Reply {
                id: Value::Null,
                status: "unsupported".into(),
                session: Some(session.into()),
                error: Some(JUMP_SERVER_UNSUPPORTED.into()),
                ..Default::default()
            });
        }
        let mut body = json!({
            "op": "open", "session": session, "host": host, "port": port, "os": os,
            "auth": auth, "session_spec": session_spec,
            "timeouts": {"connect_ms": connect_ms, "auth_ms": auth_ms},
            "known_host_key": known_host_key,
            // "ssh" or "telnet". The sidecar's SSH already offers the
            // older algorithms its library knows, so `ssh_legacy` is `ssh` to it.
            "transport": if transport == "ssh_legacy" { "ssh" } else { transport },
        });
        // Each hop is another connect and login, so each adds its own wait.
        let hops = via.len() as u64;
        if hops > 0 {
            body["via"] = json!(via);
        }
        self.request(
            body,
            Duration::from_millis((connect_ms + auth_ms) * (hops + 1) + 30_000),
        )
        .await
    }

    /// Send one command. It goes through `session::guarded_run`, the
    /// read-only guard every engine sits behind: one the allowlist refuses
    /// is answered `refused` without a byte written to the process —
    /// whatever built it, catalog or not.
    pub async fn run(
        &mut self,
        session: &str,
        cmd: &str,
        parser: &str,
        also: &[String],
        timeout_ms: u64,
    ) -> Result<Reply, SidecarError> {
        crate::session::guarded_run(self, session, cmd, parser, also, timeout_ms).await
    }

    /// The `run` request for a command the guard has passed.
    async fn run_allowed(
        &mut self,
        session: &str,
        cmd: &Allowed,
        parser: &str,
        also: &[String],
        timeout_ms: u64,
    ) -> Result<Reply, SidecarError> {
        let body = json!({"op": "run", "session": session, "cmd": cmd.as_str(), "parser": parser, "also": also, "timeout_ms": timeout_ms});
        self.request(body, Duration::from_millis(timeout_ms) + self.reply_slack)
            .await
    }

    pub async fn switch(
        &mut self,
        session: &str,
        kind: &str,
        name: Option<&str>,
    ) -> Result<Reply, SidecarError> {
        let body =
            json!({"op": "switch", "session": session, "context": {"kind": kind, "name": name}});
        self.request(body, Duration::from_secs(45)).await
    }

    pub async fn parse(
        &mut self,
        os: &str,
        cmd: &str,
        parser: &str,
        also: &[String],
        raw: &str,
    ) -> Result<Reply, SidecarError> {
        let body = json!({"op": "parse", "os": os, "cmd": cmd, "parser": parser, "also": also, "raw": raw});
        self.request(body, Duration::from_secs(60)).await
    }

    pub async fn close(&mut self, session: &str) -> Result<Reply, SidecarError> {
        self.request(
            json!({"op": "close", "session": session}),
            Duration::from_secs(45),
        )
        .await
    }

    /// Ask it to quit, then make sure it did.
    pub async fn quit(mut self) {
        let _ = self
            .request(json!({"op": "quit"}), Duration::from_secs(10))
            .await;
        let _ = tokio::time::timeout(Duration::from_secs(5), self.child.wait()).await;
        let _ = self.child.kill().await;
    }

    /// Events that have arrived so far (log lines, host keys), oldest first.
    pub fn drain_events(&mut self) -> Vec<Event> {
        let mut out = Vec::new();
        while let Ok(ev) = self.events.try_recv() {
            out.push(ev);
        }
        out
    }
}

impl CollectorSession for Sidecar {
    async fn open(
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
    ) -> Result<Reply, SidecarError> {
        Sidecar::open(
            self,
            session,
            host,
            port,
            os,
            auth,
            session_spec,
            connect_ms,
            auth_ms,
            known_host_key,
            transport,
            via,
        )
        .await
    }

    async fn run(
        &mut self,
        session: &str,
        cmd: &Allowed,
        parser: &str,
        also: &[String],
        timeout_ms: u64,
    ) -> Result<Reply, SidecarError> {
        self.run_allowed(session, cmd, parser, also, timeout_ms)
            .await
    }

    async fn switch(
        &mut self,
        session: &str,
        kind: &str,
        name: Option<&str>,
    ) -> Result<Reply, SidecarError> {
        Sidecar::switch(self, session, kind, name).await
    }

    async fn close(&mut self, session: &str) -> Result<Reply, SidecarError> {
        Sidecar::close(self, session).await
    }

    async fn quit(self) {
        Sidecar::quit(self).await
    }
}

impl StartSession for SidecarLocation {
    type Session = Sidecar;

    async fn start(&self) -> Result<Sidecar, String> {
        Sidecar::spawn(self)
            .await
            .map_err(|e| format!("the sidecar could not be started: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An interpreter whose shared library is found through the library
    /// path, as one installed for a user without administrator rights is,
    /// starts only if it is given that path; nothing secret goes with it.
    #[test]
    fn the_interpreter_keeps_the_library_path_and_nothing_secret() {
        let env: HashMap<&str, &str> = [
            ("PATH", "/usr/bin"),
            ("LD_LIBRARY_PATH", "/opt/python-fixture/lib"),
            ("AWS_SECRET_ACCESS_KEY", "FIXTURE-not-a-key"),
            ("SSH_AUTH_SOCK", "/tmp/agent-fixture"),
        ]
        .into();
        let kept = inherited_from(|k| env.get(k).map(|v| v.to_string()));
        let names: Vec<&str> = kept.iter().map(|(k, _)| k.as_str()).collect();
        if cfg!(target_os = "linux") {
            assert!(names.contains(&"LD_LIBRARY_PATH"), "{names:?}");
        }
        assert!(names.contains(&"PATH") || cfg!(windows), "{names:?}");
        assert!(
            !names.contains(&"AWS_SECRET_ACCESS_KEY") && !names.contains(&"SSH_AUTH_SOCK"),
            "{names:?}"
        );
    }
}
