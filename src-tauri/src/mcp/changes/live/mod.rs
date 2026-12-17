use std::future::Future;
use std::sync::{Arc, Mutex};

use serde_json::Value;

use super::*;
use crate::mcp::fake_device::{FakeDevice, FakeKind};
use crate::mcp::{execute, Activity, Host, Source};

/// The collection's templates, which the checks read replies with.
pub(crate) fn ntc() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../resources/templates/ntc")
}

pub(crate) struct Lab {
    pub(crate) dev: FakeDevice,
    pub(crate) state: AppState,
    pub(crate) hub: ChangeHub,
    pub(crate) shown: Arc<Mutex<Vec<Change>>>,
}

pub(crate) async fn lab_as(kind: FakeKind) -> Lab {
    let dev = FakeDevice::start_as(kind).await;
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    Lab {
        dev,
        state,
        hub: ChangeHub::default(),
        shown: Arc::new(Mutex::new(Vec::new())),
    }
}

/// What the device was asked, less the trial each target's proposal ran in
/// its candidate configuration (its exchanges as the change records them):
/// what the push and everything after it sent.
pub(crate) fn past_the_trial(asked: &[String], c: &Change) -> Vec<String> {
    let mut out: Vec<String> = asked.to_vec();
    for t in &c.targets {
        let Some(trial) = &t.trial else { continue };
        let sent: Vec<&str> = trial.exchanges.iter().map(|e| e.command.trim()).collect();
        if sent.is_empty() {
            continue;
        }
        if let Some(at) = out
            .windows(sent.len())
            .position(|w| w.iter().map(|a| a.trim()).eq(sent.iter().copied()))
        {
            out.drain(at..at + sent.len());
        }
    }
    out
}

pub(crate) async fn lab() -> Lab {
    lab_as(FakeKind::Ios).await
}

impl Lab {
    pub(crate) async fn call(&self, tool: &str, arguments: Value) -> corelens_mcp::Outcome {
        let emit = |_: &Activity| {};
        let shown = Arc::clone(&self.shown);
        let emit_change = move |c: &Change| shown.lock().unwrap().push(c.clone());
        let host = Host {
            state: &self.state,
            templates: Some(ntc()),
            ssh_port: self.dev.port,
            emit: &emit,
            changes: Some(&self.hub),
            emit_change: &emit_change,
            source: Source::Mcp {
                client: Some("test-client 1".into()),
            },
            app: None,
        };
        execute(&host, tool, arguments).await
    }

    /// Plan rollback on device `seq` of change `id`, and the rollback it
    /// proposes approved as the engineer approves it: the rollback, as it
    /// ended.
    pub(crate) async fn rollback(&self, id: &str, seq: u32) -> Change {
        self.rollback_result(id, seq).await.unwrap()
    }

    /// Plan rollback clicked on a device of a change: the proposal it makes.
    pub(crate) fn plan_rollback(&self, id: &str, seq: u32) -> Change {
        self.plan_rollback_result(id, seq).unwrap()
    }

    /// Plan rollback clicked on a device of a change, through the checks
    /// the window's command makes: the proposal, or why none was planned.
    pub(crate) fn plan_rollback_result(&self, id: &str, seq: u32) -> CmdResult<Change> {
        let emit = |_: &Activity| {};
        let emit_change = |_: &Change| {};
        let host = Host {
            state: &self.state,
            templates: Some(ntc()),
            ssh_port: self.dev.port,
            emit: &emit,
            changes: Some(&self.hub),
            emit_change: &emit_change,
            source: Source::Operator,
            app: None,
        };
        plan_rollback_as_operator(&host, id, seq)
    }

    /// The rollbacks or keeps of a device of a change waiting for a
    /// decision, newest first.
    pub(crate) fn proposed(&self, id: &str, seq: u32, kind: Kind) -> Vec<Change> {
        store::list(&self.state.db.lock().unwrap(), None, 1000)
            .unwrap()
            .into_iter()
            .filter(|c| {
                c.kind == kind
                    && c.status == ChangeStatus::Pending
                    && c.parent
                        .as_ref()
                        .is_some_and(|p| p.id == id && p.seq == seq)
            })
            .collect()
    }

    /// Waits for the decision on proposal `id` and decides it with
    /// `decide`, as the engineer would in the window; the proposal as it
    /// ended.
    pub(crate) async fn settle(
        &self,
        id: &str,
        decide: impl FnOnce(&Change) -> (Vec<u32>, Vec<String>),
    ) -> Change {
        let emit = |_: &Activity| {};
        let shown = Arc::clone(&self.shown);
        let emit_change = move |c: &Change| shown.lock().unwrap().push(c.clone());
        let host = Host {
            state: &self.state,
            templates: Some(ntc()),
            ssh_port: self.dev.port,
            emit: &emit,
            changes: Some(&self.hub),
            emit_change: &emit_change,
            source: Source::Operator,
            app: None,
        };
        let call = rollback::settle(&host, id);
        tokio::pin!(call);
        let c = crate::test_wait::while_running(
            &mut call,
            "the proposal to wait for its decision",
            || self.hub.is_waiting(id).then(|| self.stored(id)),
        )
        .await;
        let (approve, typed) = decide(&c);
        decide_as_operator(&self.state, &self.hub, id, approve, &typed, None).unwrap();
        call.await.unwrap()
    }

    /// The proposal shown to the engineer, once one waits while `call`
    /// runs.
    pub(crate) async fn pending<F>(&self, call: &mut F) -> Change
    where
        F: Future<Output = corelens_mcp::Outcome> + Unpin,
    {
        crate::test_wait::while_running(call, "a proposal to be shown", || {
            self.shown
                .lock()
                .unwrap()
                .iter()
                .rev()
                .find(|c| c.status == ChangeStatus::Pending && self.hub.is_waiting(&c.id))
                .cloned()
        })
        .await
    }

    /// Runs `call` and, once it shows a proposal, does `act` with it, as
    /// the engineer would in the window; what the call gave back and what
    /// `act` did.
    pub(crate) async fn when_shown<T>(
        &self,
        call: impl Future<Output = corelens_mcp::Outcome>,
        act: impl FnOnce(Change) -> T,
    ) -> (corelens_mcp::Outcome, T) {
        tokio::pin!(call);
        let c = self.pending(&mut call).await;
        let done = act(c);
        (call.await, done)
    }

    /// Proposes, and decides the way the engineer would, in the window.
    pub(crate) async fn propose_and(
        &self,
        arguments: Value,
        decide: impl FnOnce(&Change) -> (Vec<u32>, Vec<String>),
    ) -> (corelens_mcp::Outcome, Change) {
        let (outcome, decided) = self
            .when_shown(self.call("propose_config_change", arguments), |c| {
                let (approve, typed) = decide(&c);
                decide_as_operator(&self.state, &self.hub, &c.id, approve, &typed, None).unwrap();
                c.id
            })
            .await;
        let stored = store::get(&self.state.db.lock().unwrap(), &decided)
            .unwrap()
            .unwrap();
        (outcome, stored)
    }

    /// Proposes, and approves every device the way the engineer would,
    /// typing `values` (device, line, value) in the dialog for the lines
    /// that wait for a secret and ticking every change Corelens cannot
    /// undo as accepted.
    pub(crate) async fn propose_typing(
        &self,
        arguments: Value,
        values: &[(u32, usize, &str)],
    ) -> (corelens_mcp::Outcome, Change) {
        let (outcome, decided) = self
            .when_shown(self.call("propose_config_change", arguments), |c| {
                let approve: Vec<u32> = c.targets.iter().map(|t| t.seq).collect();
                let typed: Vec<String> = c.targets.iter().map(|t| t.device.clone()).collect();
                let extras = decide::Extras {
                    values: values
                        .iter()
                        .map(|(seq, line, v)| SlotValue {
                            seq: *seq,
                            line: *line,
                            value: zeroize::Zeroizing::new(v.to_string()),
                        })
                        .collect(),
                    accepted: c
                        .targets
                        .iter()
                        .filter(|t| t.irreversible())
                        .map(|t| t.seq)
                        .collect(),
                };
                decide_with_extras(&self.state, &self.hub, &c.id, approve, &typed, extras).unwrap();
                c.id
            })
            .await;
        let stored = store::get(&self.state.db.lock().unwrap(), &decided)
            .unwrap()
            .unwrap();
        (outcome, stored)
    }

    pub(crate) fn running_text(&self) -> String {
        self.dev.running().join("\n")
    }
}
