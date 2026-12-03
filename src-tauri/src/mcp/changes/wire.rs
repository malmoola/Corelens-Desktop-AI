//! The wire: every command a change sends to a device, written to the
//! ledger as it goes.
//!
//! A [`Wire`] owns the session to one device, and every way of sending
//! something through it records what was sent and what came back, once the
//! reply is in: a command, a command whose questions are answered (with
//! the answers typed), and `enable`, whose secret is never recorded, only
//! [`redact::MARK`] where it was typed. Each record holds the device, its
//! address, when it was sent, the command and the reply, both through the
//! gate, so no record holds what the change record would not show.
//!
//! A record is appended after the device has answered and never while
//! waiting for it, under the database's lock for the append alone. One
//! that cannot be appended does not stop what is being sent: the device
//! has already taken it, and a procedure cut short half way leaves it in a
//! worse state than one finished. It is kept in [`Wire::failures`] for the
//! change to show, and written to the application's log.

use std::time::Duration;

use corelens_discover::ssh::{Device, Secret, SshError};
use serde_json::{json, Value};

use super::super::{ledger, redact};
use crate::commands::AppState;

/// The kind of a record of something sent to a device.
pub const SENT: &str = "change.sent";

/// Where a wire's records go: the project's chain, tied to one change and
/// to the step of it the session is for.
pub struct Trail<'s> {
    pub state: &'s AppState,
    pub project_id: String,
    pub change: String,
    /// `proposal`, `push`, `read back`, `rollback`, `save`.
    pub step: &'static str,
    pub actor: String,
    pub secrets: redact::Secrets,
}

/// A session to one device whose every exchange is recorded.
pub struct Wire<'s> {
    device: Device,
    name: String,
    address: String,
    trail: Trail<'s>,
    failures: Vec<String>,
}

impl<'s> Wire<'s> {
    pub fn new(device: Device, name: &str, address: &str, trail: Trail<'s>) -> Wire<'s> {
        Wire { device, name: name.to_string(), address: address.to_string(), trail, failures: Vec::new() }
    }

    /// Whether the session is privileged already.
    pub fn enabled(&self) -> bool {
        self.device.prompt.enabled
    }

    pub async fn run(&mut self, command: &str) -> Result<String, SshError> {
        let at = now_ms();
        let out = self.device.run(command).await;
        self.note(at, command, &[], reply(&out));
        out
    }

    /// [`Wire::run`] with a time limit of its own in place of the session's.
    pub async fn run_within(&mut self, command: &str, limit: Duration) -> Result<String, SshError> {
        let at = now_ms();
        let out = self.device.run_within(command, limit).await;
        self.note(at, command, &[], reply(&out));
        out
    }

    /// A command that asks before it finishes, each question named answered
    /// as given; the answers are recorded as typed.
    pub async fn run_answering(&mut self, command: &str, answers: &[(&str, &[u8])]) -> Result<String, SshError> {
        let at = now_ms();
        let out = self.device.run_answering(command, answers).await;
        let typed: Vec<Value> = answers.iter().map(|(question, answer)| json!({ "question": question, "answer": String::from_utf8_lossy(answer).trim_end_matches(['\r', '\n']) })).collect();
        self.note(at, command, &typed, reply(&out));
        out
    }

    /// Privilege, with the secret typed where one is given; the record
    /// holds the mark in its place.
    pub async fn enable(&mut self, password: Option<&Secret>) -> Result<bool, SshError> {
        let at = now_ms();
        let out = self.device.enable(password).await;
        let typed: Vec<Value> = password.map(|_| json!({ "question": "password", "answer": redact::MARK })).into_iter().collect();
        let said = match &out {
            Ok(true) => Ok("privileged".to_string()),
            Ok(false) => Ok("not privileged".to_string()),
            Err(e) => Err(e.to_string()),
        };
        self.note(at, "enable", &typed, said);
        out
    }

    pub async fn close(self) {
        self.device.close().await;
    }

    /// What could not be appended, in the order it happened.
    pub fn failures(&self) -> &[String] {
        &self.failures
    }

    fn note(&mut self, at_ms: i64, command: &str, answers: &[Value], said: Result<String, String>) {
        let mut body = json!({
            "change": self.trail.change,
            "step": self.trail.step,
            "device": self.name,
            "address": self.address,
            "sentMs": at_ms,
            "command": command,
        });
        if !answers.is_empty() {
            body["answers"] = Value::Array(answers.to_vec());
        }
        match said {
            Ok(text) => body["reply"] = json!(text),
            Err(e) => body["error"] = json!(e),
        }
        let t = &self.trail;
        if let Err(e) = ledger::note(t.state, &t.secrets, Some(&t.project_id), SENT, &t.actor, body) {
            crate::applog::warn("ledger", &format!("change {}: {e}", t.change));
            self.failures.push(e);
        }
    }
}

fn reply(out: &Result<String, SshError>) -> Result<String, String> {
    match out {
        Ok(o) => Ok(o.replace("\r\n", "\n")),
        Err(e) => Err(e.to_string()),
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}
