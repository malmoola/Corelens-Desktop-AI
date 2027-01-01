//! The wire: every command a change sends to a device, written to the
//! ledger as it goes.
//!
//! A [`Wire`] owns the session to one device, and every way of sending
//! something through it records what was sent and what came back, once the
//! reply is in: a command, a command whose questions are answered (with
//! the answers typed), and `enable`, whose secret is never recorded, only
//! [`redact::MARK`] where it was typed; and what the login sent on its own
//! before the wire took the session, marked as such. Each record holds the
//! device, its address, when it was sent by Corelens's own clock (labelled
//! computed), the command and the reply, both through the gate, so no
//! record holds what the change record would not show. A command is gated
//! with the commands typed before it in the session, so a private key typed
//! a line at a time is found in every line of it, and where the gate took
//! something out of a command, the command as typed is taken out of its
//! reply as well, in case the device echoed it.
//!
//! A record is appended after the device has answered and never while
//! waiting for it, under the database's lock for the append alone. One
//! that cannot be appended does not stop what is being sent: the device
//! has already taken it, and a procedure cut short half way leaves it in a
//! worse state than one finished. It is kept in [`Wire::failures`] for the
//! change to show, and written to the application's log.

use std::collections::VecDeque;
use std::time::Duration;

use corelens_discover::ssh::{Device, Received, Secret, SshError};
use serde_json::{json, Value};

use super::super::{ledger, redact};
use crate::commands::AppState;

/// The kind of a record of something sent to a device.
pub const SENT: &str = "change.sent";

/// How many of the commands sent before one are read with it, enough for a
/// key or a certificate chain typed a line at a time.
const CONTEXT: usize = 512;

/// The most a debug's output is read of, in bytes.
const MOST_HEARD: usize = 256 * 1024;

/// What came of a command that acts on the device.
pub struct Acted {
    /// Its reply, up to the prompt.
    pub said: String,
    /// What was printed after it, while it was listened for.
    pub heard: String,
    pub ended: Result<(), SshError>,
}

/// Where a wire's records go: the project's chain, tied to one change and
/// to the step of it the session is for.
pub struct Trail<'s> {
    pub state: &'s AppState,
    pub project_id: String,
    pub change: String,
    /// `proposal`, `push`, `read back`, `rollback`, `save`, `command`.
    pub step: &'static str,
    pub actor: String,
    pub secrets: redact::Secrets,
}

/// A session to one device whose every exchange is recorded.
pub struct Wire<'s> {
    device: Device,
    name: String,
    address: String,
    port: u16,
    trail: Trail<'s>,
    failures: Vec<String>,
    /// The commands sent most recently, as typed: what the next one is gated
    /// with. Kept in memory only.
    typed: VecDeque<String>,
    /// What the running configuration is read as for the change this
    /// session serves, where not the whole of it: [`super::platform::baseline_reads`].
    baseline: Option<Vec<String>>,
}

impl<'s> Wire<'s> {
    /// Reads the running configuration as `reads` from here on; `None`,
    /// the whole of it.
    pub fn read_baseline_as(&mut self, reads: Option<Vec<String>>) {
        self.baseline = reads;
    }

    /// What the running configuration is read as, where not the whole.
    pub fn baseline(&self) -> Option<&[String]> {
        self.baseline.as_deref()
    }

    /// Takes the session, and records first what its login sent on its own.
    /// `at` is the address and port it was dialled on.
    pub fn new(device: Device, name: &str, at: (&str, u16), trail: Trail<'s>) -> Wire<'s> {
        let mut wire = Wire {
            device,
            name: name.to_string(),
            address: at.0.to_string(),
            port: at.1,
            trail,
            failures: Vec::new(),
            typed: VecDeque::new(),
            baseline: None,
        };
        let at = now_ms();
        let login: Vec<(String, Result<String, String>)> = wire.device.sent_at_login().to_vec();
        for (command, said) in login {
            wire.note(
                at,
                &command,
                &[],
                said.map(|o| o.replace("\r\n", "\n")),
                true,
            );
        }
        wire
    }

    /// Whether the session is privileged already.
    pub fn enabled(&self) -> bool {
        self.device.prompt.enabled
    }

    pub async fn run(&mut self, command: &str) -> Result<String, SshError> {
        let at = now_ms();
        let out = self.device.run(command).await;
        self.note(at, command, &[], reply(&out), false);
        out
    }

    /// Whether the prompt the device drew last is a configuration mode's: the
    /// mode in brackets at its end, whatever it is called (`(config-if)#`,
    /// `(dhcp-config)#`, `(ca-trustpoint)#`, `(cfg-crypto-trans)#`).
    pub fn configuring(&self) -> bool {
        in_a_mode(self.device.stands_at())
    }

    /// [`Wire::run`] with a time limit of its own in place of the session's.
    pub async fn run_within(&mut self, command: &str, limit: Duration) -> Result<String, SshError> {
        let at = now_ms();
        let out = self.device.run_within(command, limit).await;
        self.note(at, command, &[], reply(&out), false);
        out
    }

    /// A command that asks before it finishes, each question named answered
    /// as given; the answers are recorded as typed.
    pub async fn run_answering(
        &mut self,
        command: &str,
        answers: &[(&str, &[u8])],
    ) -> Result<String, SshError> {
        let at = now_ms();
        let out = self.device.run_answering(command, answers).await;
        let typed: Vec<Value> = answers.iter().map(|(question, answer)| json!({ "question": question, "answer": String::from_utf8_lossy(answer).trim_end_matches(['\r', '\n']) })).collect();
        self.note(at, command, &typed, reply(&out), false);
        out
    }

    /// Types a command that acts on the device, its questions answered as
    /// given, and reads for `listen` more once it has ended, for what a
    /// debug prints. What the device printed, kept also where the command
    /// did not end, what it printed after, and how it ended. The value after any label that names
    /// a key or a password is taken out here, before the record: a debug
    /// prints those in no form the gate knows.
    pub async fn act(
        &mut self,
        command: &str,
        answers: &[(&str, &[u8])],
        limit: Duration,
        listen: Duration,
    ) -> Acted {
        let at = now_ms();
        let (said, ended) = match self
            .device
            .run_answering_within(command, answers, limit)
            .await
        {
            Ok(out) => (out, Ok(())),
            Err(e) => (self.device.take_partial(command), Err(e)),
        };
        let mut heard = Vec::new();
        if ended.is_ok() && !listen.is_zero() {
            let until = tokio::time::Instant::now() + listen;
            while heard.len() < MOST_HEARD {
                let left = until.saturating_duration_since(tokio::time::Instant::now());
                if left.is_zero() {
                    break;
                }
                match self.device.next_bytes(left).await {
                    Received::Data(bytes) => heard.extend(bytes),
                    Received::Quiet | Received::Closed => break,
                }
            }
        }
        let clean = |text: &str| {
            super::super::show::chat::without_labelled_secrets(command, &text.replace("\r\n", "\n"))
        };
        let said = clean(&said);
        let heard = if heard.is_empty() {
            String::new()
        } else {
            let text = corelens_discover::cli::readable(&String::from_utf8_lossy(&heard));
            format!("\n{}", clean(&text))
        };
        let typed: Vec<Value> = answers.iter().map(|(question, answer)| json!({ "ifAsked": question, "answer": String::from_utf8_lossy(answer).trim_end_matches(['\r', '\n']) })).collect();
        let noted = match &ended {
            Ok(()) => format!("{said}{heard}"),
            Err(e) => format!("{said}\n[Corelens: {e}]"),
        };
        self.note(at, command, &typed, Ok(noted), false);
        Acted { said, heard, ended }
    }

    /// Privilege, with the secret typed where one is given; the record
    /// holds the mark in its place.
    pub async fn enable(&mut self, password: Option<&Secret>) -> Result<bool, SshError> {
        let at = now_ms();
        let out = self.device.enable(password).await;
        let typed: Vec<Value> = password
            .map(|_| json!({ "question": "password", "answer": redact::MARK }))
            .into_iter()
            .collect();
        let said = match &out {
            Ok(true) => Ok("privileged".to_string()),
            Ok(false) => Ok("not privileged".to_string()),
            Err(e) => Err(e.to_string()),
        };
        self.note(at, "enable", &typed, said, false);
        out
    }

    pub async fn close(self) {
        self.device.close().await;
    }

    /// What could not be appended, in the order it happened.
    pub fn failures(&self) -> &[String] {
        &self.failures
    }

    fn note(
        &mut self,
        at_ms: i64,
        command: &str,
        answers: &[Value],
        said: Result<String, String>,
        at_login: bool,
    ) {
        self.typed.push_back(command.to_string());
        if self.typed.len() > CONTEXT {
            self.typed.pop_front();
        }
        let lines: Vec<&str> = self.typed.iter().map(String::as_str).collect();
        // The record's body goes through the gate as it is appended.
        let shown = redact::last_line_without_keys(&lines);
        let said = match said {
            Ok(text) => Ok(without_typed(&text, command, &shown)),
            Err(e) => Err(without_typed(&e, command, &shown)),
        };
        let mut body = json!({
            "change": self.trail.change,
            "step": self.trail.step,
            "device": self.name,
            "address": self.address,
            "port": self.port,
            "sentMs": at_ms,
            "clock": "computed",
            "command": shown,
        });
        if at_login {
            body["atLogin"] = json!(true);
        }
        if !answers.is_empty() {
            body["answers"] = Value::Array(answers.to_vec());
        }
        match said {
            Ok(text) => body["reply"] = json!(text),
            Err(e) => body["error"] = json!(e),
        }
        let t = &self.trail;
        if let Err(e) = ledger::note(
            t.state,
            &t.secrets,
            Some(&t.project_id),
            SENT,
            &t.actor,
            body,
        ) {
            crate::applog::warn("ledger", &format!("change {}: {e}", t.change));
            self.failures.push(e);
        }
    }
}

/// `text` without `typed` where the gate showed that command as `shown`:
/// a device that echoes a line of a key echoes what the line alone does not
/// give away.
pub(super) fn without_typed(text: &str, typed: &str, shown: &str) -> String {
    let typed = typed.trim();
    if typed == shown.trim() || typed.len() < 8 {
        return text.to_string();
    }
    text.replace(typed, redact::MARK)
}

fn reply(out: &Result<String, SshError>) -> Result<String, String> {
    match out {
        Ok(o) => Ok(o.replace("\r\n", "\n")),
        Err(e) => Err(e.to_string()),
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Whether a prompt ends in a mode's name in brackets.
fn in_a_mode(prompt: &str) -> bool {
    prompt
        .trim_end()
        .trim_end_matches(['#', '>'])
        .trim_end()
        .ends_with(')')
}

#[cfg(test)]
mod mode_tests {
    #[test]
    fn a_configuration_mode_is_known_whatever_it_is_called() {
        for p in [
            "SW1(config)#",
            "SW1(config-if)# ",
            "SW1(dhcp-config)#",
            "SW1(ca-trustpoint)#",
            "SW1(cfg-crypto-trans)#",
            "fw/ctx(config)#",
            "SW1(config-s-x)#",
        ] {
            assert!(super::in_a_mode(p), "{p}");
        }
        for p in ["SW1#", "SW1>", "fw/ctx/pri/act# "] {
            assert!(!super::in_a_mode(p), "{p}");
        }
    }
}
