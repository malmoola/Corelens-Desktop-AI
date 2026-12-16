//! The order a fix plan's steps are proposed in: a save on a device waits
//! until every change step before it on that device has finished, so what
//! the save shows and writes includes what those changes did.

use std::sync::{Arc, Mutex};

use corelens_diagnose::model::{PlanStep, Report, Scope, StepStatus};
use corelens_diagnose::playbook::{Depth, FixKind};

use super::*;
use crate::mcp::changes::{decide_as_operator, Change, ChangeStatus, Kind};
use crate::mcp::fake_device::FakeDevice;

fn step(seq: u32, kind: FixKind, commands: &[&str]) -> PlanStep {
    PlanStep {
        seq,
        cause: "fixture|SW1".into(),
        device: "SW1".into(),
        kind,
        title: format!("step {seq}"),
        commands: commands.iter().map(|c| c.to_string()).collect(),
        verify: Vec::new(),
        impact: "fixture".into(),
        rollback: "fixture".into(),
        risk: "fixture".into(),
        status: StepStatus::Ready,
        note: String::new(),
        proposal_id: None,
        api_proposal_id: None,
        target: None,
        api: None,
    }
}

fn report(plan: Vec<PlanStep>) -> Report {
    Report {
        id: "plan-order".into(),
        scope: Scope::Project,
        depth: Depth::Quick,
        symptom: None,
        started_ms: 0,
        finished_ms: 0,
        cancelled: false,
        summary: Vec::new(),
        devices: Vec::new(),
        causes: Vec::new(),
        findings: Vec::new(),
        passed: Vec::new(),
        not_checked: Vec::new(),
        plan,
        diff: None,
        path: None,
        playbooks: Vec::new(),
        tables: Default::default(),
        sources: Default::default(),
        symptom_playbook: None,
        hypotheses: Vec::new(),
        timeline: Vec::new(),
        seen_before: Vec::new(),
        specialists: Vec::new(),
        investigation: None,
        asked: Vec::new(),
        inside: None,
    }
}

/// The proposals waiting for a decision now, oldest first.
fn waiting(shown: &Mutex<Vec<Change>>, hub: &ChangeHub) -> Vec<Change> {
    let mut out: Vec<Change> = Vec::new();
    for c in shown.lock().unwrap().iter() {
        if c.status == ChangeStatus::Pending
            && hub.is_waiting(&c.id)
            && !out.iter().any(|o| o.id == c.id)
        {
            out.push(c.clone());
        }
    }
    out
}

// Every ready step was proposed at once: a save beside a change on the
// same device showed startup against running as it was before the change,
// and approved first, it wrote a configuration the change had not reached.
#[tokio::test(flavor = "multi_thread")]
async fn a_save_step_is_proposed_only_after_the_change_steps_before_it_on_that_device_have_finished(
) {
    let dev = FakeDevice::start().await;
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let hub = ChangeHub::default();
    let r = report(vec![
        step(
            1,
            FixKind::Change,
            &["interface Gi1/0/24", " description LAB-PORT"],
        ),
        step(2, FixKind::Save, &[]),
    ]);
    store::put(&state.db.lock().unwrap(), "p1", "diagnose", &r).unwrap();
    let shown: Arc<Mutex<Vec<Change>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&shown);
    // Whether the change had reached the device, looked at the moment the
    // save was first shown and the moment the change step was told ended:
    // a step that ended once its change was shown rather than decided and
    // carried out lets the save in before the device holds the change.
    let changed = |dev: &FakeDevice| {
        dev.running()
            .iter()
            .any(|l| l.contains("description LAB-PORT"))
    };
    let save_shown_on_changed: Mutex<Vec<bool>> = Mutex::new(Vec::new());
    let emit_change = |c: &Change| {
        if c.kind == Kind::Save && !seen.lock().unwrap().iter().any(|o| o.id == c.id) {
            save_shown_on_changed.lock().unwrap().push(changed(&dev));
        }
        seen.lock().unwrap().push(c.clone());
    };
    let emit = |_: &Activity| {};
    // The templates the change's checks read replies with.
    let templates =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../resources/templates/ntc");
    let host = Host {
        state: &state,
        templates: Some(templates),
        ssh_port: dev.port,
        emit: &emit,
        changes: Some(&hub),
        emit_change: &emit_change,
        source: Source::Operator,
        app: None,
    };
    let finished: Mutex<Vec<(u32, bool)>> = Mutex::new(Vec::new());
    let after = |seq: u32| finished.lock().unwrap().push((seq, changed(&dev)));
    let plan = propose_plan(&host, "p1", &r, &after);
    tokio::pin!(plan);
    crate::test_wait::while_running(&mut plan, "the change to be shown", || {
        (!waiting(&shown, &hub).is_empty()).then_some(())
    })
    .await;
    // A save proposed beside the change would have begun when the plan did,
    // before the change was shown.
    let begun = |report: &str| {
        crate::diagnose::PROPOSING
            .lock()
            .unwrap()
            .iter()
            .filter(|(r, _)| r == report)
            .map(|(_, s)| *s)
            .collect::<Vec<u32>>()
    };
    assert_eq!(begun(&r.id), [1], "only the change's proposal has begun");
    let now = waiting(&shown, &hub);
    assert_eq!(
        now.iter().map(|c| c.kind).collect::<Vec<_>>(),
        [Kind::Change],
        "only the change waits at first"
    );
    decide_as_operator(
        &state,
        &hub,
        &now[0].id,
        vec![0],
        &[now[0].targets[0].device.clone()],
        None,
    )
    .unwrap();
    let save = crate::test_wait::while_running(
        &mut plan,
        "the save to be proposed once the change has finished",
        || {
            waiting(&shown, &hub)
                .into_iter()
                .find(|c| c.kind == Kind::Save)
        },
    )
    .await;
    assert_eq!(
        finished.lock().unwrap().as_slice(),
        [(1, true)],
        "the change step had finished, its change on the device, before the save was proposed"
    );
    assert_eq!(
        save_shown_on_changed.lock().unwrap().as_slice(),
        [true],
        "the save was shown only once the device held the change"
    );
    assert!(
        save.targets[0]
            .predicted
            .iter()
            .any(|d| d.mark == "+" && d.text.contains("LAB-PORT")),
        "the save shows what the change did: {:?}",
        save.targets[0].predicted
    );
    decide_as_operator(&state, &hub, &save.id, vec![0], &[], None).unwrap();
    plan.await;
    assert!(
        dev.startup()
            .iter()
            .any(|l| l.contains("description LAB-PORT")),
        "{:?}",
        dev.startup()
    );
    assert_eq!(dev.startup(), dev.running());
}
