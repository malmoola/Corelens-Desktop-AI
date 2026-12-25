//! The order a fix plan's steps are proposed in: a step on a device waits
//! until the step before it on that device has finished, so what a save
//! shows and writes, and what a change's diff is predicted against,
//! includes what the steps before it did.

use std::sync::{Arc, Mutex};

use corelens_diagnose::model::{PlanStep, Report, Scope, StepStatus};
use corelens_diagnose::playbook::{Depth, FixKind};

use super::*;
use crate::mcp::changes::{decide_as_operator, Change, ChangeStatus, Kind};
use crate::mcp::fake_device::FakeDevice;

fn step(seq: u32, kind: FixKind, commands: &[&str]) -> PlanStep {
    step_on("SW1", seq, kind, commands)
}

fn step_on(device: &str, seq: u32, kind: FixKind, commands: &[&str]) -> PlanStep {
    PlanStep {
        at_this_end: String::new(),
        seq,
        cause: format!("fixture|{device}"),
        device: device.into(),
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
    report_as("plan-order", plan)
}

/// A report with nothing in it but this plan.
pub(super) fn report_as(id: &str, plan: Vec<PlanStep>) -> Report {
    Report {
        known_before: Vec::new(),
        id: id.into(),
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
    let plan = propose_plan(&host, "p1", &r, &after, &|| {});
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

/// Where each step of a report stands: its number, its status, and for one
/// still ready, where it is in the plan being proposed.
type Standing = Vec<(u32, StepStatus, Option<Queued>)>;

/// The steps of a stored report by where each stands.
fn standing(state: &crate::AppState, id: &str) -> Standing {
    let report = store::get(&state.db.lock().unwrap(), id)
        .unwrap()
        .unwrap()
        .1;
    let queue = queue_of(&report);
    report
        .plan
        .iter()
        .map(|s| (s.seq, s.status, queue.get(&s.seq).copied()))
        .collect()
}

// Three change steps on one switch were all proposed at once: each read the
// device as it was before the others, whichever was read first was shown
// first (step 3 before step 2), and the report the window held, read
// before the later ones had begun, called them "being proposed" for as
// long as the first one waited.
#[tokio::test(flavor = "multi_thread")]
async fn change_steps_on_one_device_are_proposed_in_order_each_after_the_one_before_it() {
    let dev = FakeDevice::start().await;
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let hub = ChangeHub::default();
    let line = |n: u32| format!(" description STEP-{n}");
    let r = report_as(
        "plan-in-order",
        vec![
            step(1, FixKind::Change, &["interface Gi1/0/21", &line(1)]),
            step(2, FixKind::Change, &["interface Gi1/0/22", &line(2)]),
            step(3, FixKind::Change, &["interface Gi1/0/23", &line(3)]),
        ],
    );
    store::put(&state.db.lock().unwrap(), "p1", "diagnose", &r).unwrap();
    let shown: Arc<Mutex<Vec<Change>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&shown);
    let emit_change = move |c: &Change| seen.lock().unwrap().push(c.clone());
    let emit = |_: &Activity| {};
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
    // Where the steps stood each time the plan said one had moved: what a
    // window reading the report then would have shown.
    let told: Mutex<Vec<Standing>> = Mutex::new(Vec::new());
    let moved = || told.lock().unwrap().push(standing(&state, &r.id));
    let ended: Mutex<Vec<u32>> = Mutex::new(Vec::new());
    let after = |seq: u32| ended.lock().unwrap().push(seq);
    let plan = propose_plan(&host, "p1", &r, &after, &moved);
    tokio::pin!(plan);
    let begun = || {
        crate::diagnose::PROPOSING
            .lock()
            .unwrap()
            .iter()
            .filter(|(report, _)| report == "plan-in-order")
            .map(|(_, s)| *s)
            .collect::<Vec<u32>>()
    };
    let step_of = |c: &Change| -> u32 {
        (1..=3)
            .find(|n| c.targets[0].commands.iter().any(|l| *l == line(*n)))
            .unwrap()
    };
    for n in 1..=3u32 {
        let c = crate::test_wait::while_running(&mut plan, "the next step to be shown", || {
            waiting(&shown, &hub).into_iter().next()
        })
        .await;
        assert_eq!(step_of(&c), n, "the steps are shown in the plan's order");
        assert_eq!(
            waiting(&shown, &hub).len(),
            1,
            "one step of the device waits at a time"
        );
        assert_eq!(
            begun(),
            (1..=n).collect::<Vec<_>>(),
            "no later step's proposal has begun"
        );
        // What the report says of the steps while this one waits: this one
        // proposed, each later one waiting for the one before it.
        let now = standing(&state, &r.id);
        for (seq, status, queued) in &now {
            if *seq < n {
                assert_eq!(*status, StepStatus::Proposed);
            } else if *seq == n {
                assert_eq!((*status, *queued), (StepStatus::Proposed, None), "{now:?}");
            } else {
                assert_eq!(
                    (*status, *queued),
                    (StepStatus::Ready, Some(Queued::Waits { after: seq - 1 })),
                    "{now:?}"
                );
            }
        }
        // The window was told of it: the last word it had says the same.
        assert_eq!(told.lock().unwrap().last(), Some(&now));
        // A step waiting its turn is not proposed a second time beside it.
        if n < 3 {
            assert!(in_hand(&r.id, n + 1).is_some());
        }
        // The first is denied, the others approved: either way the next
        // one is proposed only after.
        if n == 1 {
            decide_as_operator(&state, &hub, &c.id, vec![], &[], Some("not now".into())).unwrap();
        } else {
            // What the step before it left is what this one was read on.
            if n == 3 {
                assert!(
                    dev.running().iter().any(|l| *l == line(2)),
                    "step 2 was on the device before step 3 was proposed"
                );
            }
            decide_as_operator(
                &state,
                &hub,
                &c.id,
                vec![0],
                &[c.targets[0].device.clone()],
                None,
            )
            .unwrap();
        }
    }
    plan.await;
    assert_eq!(ended.lock().unwrap().as_slice(), [1, 2, 3]);
    let running = dev.running();
    assert!(
        !running.iter().any(|l| *l == line(1))
            && running.iter().any(|l| *l == line(2))
            && running.iter().any(|l| *l == line(3)),
        "the denied step sent nothing, the approved ones were pushed: {running:?}"
    );
    // Nothing is left in hand once the plan is over.
    assert!((1..=3).all(|n| in_hand(&r.id, n).is_none()));
}

// A report whose steps were still ready when the app was closed said
// "being proposed" of them for ever, with nothing proposing them.
#[test]
fn a_ready_step_nothing_is_proposing_is_not_said_to_be_in_hand() {
    let r = report_as(
        "plan-left",
        vec![
            step(
                1,
                FixKind::Change,
                &["interface Gi1/0/21", " description A"],
            ),
            step_on(
                "SW2",
                2,
                FixKind::Change,
                &["interface Gi1/0/21", " description B"],
            ),
            step(3, FixKind::Save, &[]),
        ],
    );
    assert!(
        queue_of(&r).is_empty(),
        "nothing holds a stored report's steps"
    );
    // Taken to be proposed, each says where it stands: the first on each
    // device at its turn, the save after the change on its device.
    let taken = take_plan(&r);
    assert_eq!(
        queue_of(&r).into_iter().collect::<Vec<_>>(),
        [
            (1, Queued::Proposing),
            (2, Queued::Proposing),
            (3, Queued::Waits { after: 1 }),
        ]
    );
    // Held once: a second plan over the same report takes none of them.
    assert!(take_plan(&r).steps.is_empty());
    drop(taken);
    assert!(queue_of(&r).is_empty(), "let go when the plan is dropped");
}

/// A host over the fake device for a plan's proposals, with what it showed.
macro_rules! host_over {
    ($state:expr, $hub:expr, $dev:expr, $emit:expr, $emit_change:expr) => {
        Host {
            state: &$state,
            templates: Some(
                std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../resources/templates/ntc"),
            ),
            ssh_port: $dev.port,
            emit: &$emit,
            changes: Some(&$hub),
            emit_change: &$emit_change,
            source: Source::Operator,
            app: None,
        }
    };
}

// A step nobody decided ended when its time ran out, and the step after it
// on that device was then proposed: the device logged in to again, by a
// clock, once for every step of the plan, with nobody at the desk.
#[tokio::test(flavor = "multi_thread")]
async fn a_step_left_undecided_does_not_let_the_next_one_on_its_device_be_proposed() {
    let dev = FakeDevice::start().await;
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    // The time a proposal waits for its decision, short for the test.
    crate::db::set_setting(
        &state.db.lock().unwrap(),
        "testProposalTimeoutMs",
        Some("2500"),
    )
    .unwrap();
    let hub = ChangeHub::default();
    let line = |n: u32| format!(" description LEFT-{n}");
    let r = report_as(
        "plan-undecided",
        vec![
            step(1, FixKind::Change, &["interface Gi1/0/21", &line(1)]),
            step(2, FixKind::Change, &["interface Gi1/0/22", &line(2)]),
            step(3, FixKind::Save, &[]),
        ],
    );
    store::put(&state.db.lock().unwrap(), "p1", "diagnose", &r).unwrap();
    let shown: Arc<Mutex<Vec<Change>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&shown);
    let emit_change = move |c: &Change| seen.lock().unwrap().push(c.clone());
    let emit = |_: &Activity| {};
    let host = host_over!(state, hub, dev, emit, emit_change);
    let ended: Mutex<Vec<u32>> = Mutex::new(Vec::new());
    let after = |seq: u32| ended.lock().unwrap().push(seq);
    let begun = |report: &str| {
        crate::diagnose::PROPOSING
            .lock()
            .unwrap()
            .iter()
            .filter(|(r, _)| r == report)
            .map(|(_, s)| *s)
            .collect::<Vec<u32>>()
    };
    let plan = propose_plan(&host, "p1", &r, &after, &|| {});
    tokio::pin!(plan);
    crate::test_wait::while_running(&mut plan, "the first step to be shown", || {
        waiting(&shown, &hub).into_iter().next()
    })
    .await;
    let logins = dev.connections();
    // Nobody decides. The plan ends by itself once the first step's time
    // has run out, and nothing more was proposed.
    plan.await;
    assert_eq!(begun(&r.id), [1], "only the first step was ever proposed");
    assert_eq!(
        dev.connections(),
        logins,
        "the device was not logged in to again after the step timed out"
    );
    assert_eq!(ended.lock().unwrap().as_slice(), [1]);
    let timed_out = shown
        .lock()
        .unwrap()
        .iter()
        .any(|c| c.status == ChangeStatus::TimedOut);
    assert!(timed_out, "the first step's proposal timed out");
    // The later steps are ready and in nobody's hands: the window offers
    // Propose on each.
    assert_eq!(
        standing(&state, &r.id)
            .into_iter()
            .map(|(seq, status, queued)| (seq, status == StepStatus::Ready, queued))
            .collect::<Vec<_>>(),
        [(1, false, None), (2, true, None), (3, true, None)]
    );
    // And one proposed by the person then is proposed.
    crate::db::set_setting(
        &state.db.lock().unwrap(),
        "testProposalTimeoutMs",
        Some("600000"),
    )
    .unwrap();
    let one = again(&state, "p1", &r.id, 2).unwrap();
    let plan = propose_plan(&host, "p1", &one, &after, &|| {});
    tokio::pin!(plan);
    let c = crate::test_wait::while_running(&mut plan, "step 2 to be shown", || {
        waiting(&shown, &hub).into_iter().next()
    })
    .await;
    assert!(c.targets[0].commands.iter().any(|l| *l == line(2)));
    decide_as_operator(&state, &hub, &c.id, vec![], &[], Some("not now".into())).unwrap();
    plan.await;
}

// A step proposed again by the person was proposed at once, beside a
// later step of its device still waiting for its decision: two proposals
// on one device, each read without the other.
#[tokio::test(flavor = "multi_thread")]
async fn a_step_proposed_again_waits_for_the_step_of_its_device_that_is_waiting() {
    let dev = FakeDevice::start().await;
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let hub = ChangeHub::default();
    let line = |n: u32| format!(" description AGAIN-{n}");
    let r = report_as(
        "plan-again",
        vec![
            step(1, FixKind::Change, &["interface Gi1/0/21", &line(1)]),
            step(2, FixKind::Change, &["interface Gi1/0/22", &line(2)]),
        ],
    );
    store::put(&state.db.lock().unwrap(), "p1", "diagnose", &r).unwrap();
    let shown: Arc<Mutex<Vec<Change>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&shown);
    let emit_change = move |c: &Change| seen.lock().unwrap().push(c.clone());
    let emit = |_: &Activity| {};
    let host = host_over!(state, hub, dev, emit, emit_change);
    let step_of = |c: &Change| -> u32 {
        (1..=2)
            .find(|n| c.targets[0].commands.iter().any(|l| *l == line(*n)))
            .unwrap()
    };
    let begun = || {
        crate::diagnose::PROPOSING
            .lock()
            .unwrap()
            .iter()
            .filter(|(report, _)| report == "plan-again")
            .map(|(_, s)| *s)
            .collect::<Vec<u32>>()
    };
    let nothing = |_: u32| {};
    let plan = propose_plan(&host, "p1", &r, &nothing, &|| {});
    tokio::pin!(plan);
    let first = crate::test_wait::while_running(&mut plan, "step 1 to be shown", || {
        waiting(&shown, &hub).into_iter().next()
    })
    .await;
    assert_eq!(step_of(&first), 1);
    decide_as_operator(&state, &hub, &first.id, vec![], &[], Some("not now".into())).unwrap();
    let second = crate::test_wait::while_running(&mut plan, "step 2 to be shown", || {
        waiting(&shown, &hub).into_iter().next()
    })
    .await;
    assert_eq!(step_of(&second), 2);
    // Step 1 is proposed again while step 2 waits for its decision.
    let one = again(&state, "p1", &r.id, 1).unwrap();
    let taken = take_plan(&one);
    assert_eq!(
        in_hand(&r.id, 1),
        Some(Queued::Waits { after: 2 }),
        "proposed again, step 1 waits for the step of its device that is waiting"
    );
    let both = async {
        tokio::join!(
            &mut plan,
            propose_taken(&host, "p1", taken, &nothing, &|| {})
        )
    };
    tokio::pin!(both);
    // Given time to go wrong: nothing of step 1 is proposed meanwhile.
    tokio::select! {
        _ = &mut both => panic!("the plans ended with step 2 undecided"),
        _ = tokio::time::sleep(std::time::Duration::from_millis(1500)) => {}
    }
    assert_eq!(begun(), [1, 2], "step 1 was not proposed beside step 2");
    assert_eq!(
        waiting(&shown, &hub)
            .iter()
            .map(step_of)
            .collect::<Vec<_>>(),
        [2],
        "one step of the device waits at a time"
    );
    // Step 2 approved and carried out: now step 1's turn comes, and it is
    // read on the device as step 2 left it.
    decide_as_operator(
        &state,
        &hub,
        &second.id,
        vec![0],
        &[second.targets[0].device.clone()],
        None,
    )
    .unwrap();
    let third = crate::test_wait::while_running(&mut both, "step 1 to be shown again", || {
        waiting(&shown, &hub).into_iter().next()
    })
    .await;
    assert_eq!(step_of(&third), 1);
    assert!(
        dev.running().iter().any(|l| *l == line(2)),
        "step 2 was on the device before step 1 was proposed again"
    );
    assert_eq!(begun(), [1, 2, 1]);
    decide_as_operator(&state, &hub, &third.id, vec![], &[], Some("not now".into())).unwrap();
    both.await;
    assert!((1..=2).all(|n| in_hand(&r.id, n).is_none()));
}

/// The step at the far end of a link is proposed under the cause named for
/// the near end: its reason says what was found on the device it changes.
#[test]
fn a_step_at_the_far_end_says_what_was_found_there() {
    let lines = ["interface Gi1/0/24", " shutdown", " no shutdown"];
    let mut far = step_on("SW-B", 2, FixKind::Change, &lines);
    far.cause = "fixture|SW-A".into();
    far.at_this_end = "Gi1/0/24 on SW-B is err-disabled (udld).".into();
    let mut r = report(vec![step_on("SW-A", 1, FixKind::Change, &lines), far]);
    r.causes.push(corelens_diagnose::model::Cause {
        id: "fixture|SW-A".into(),
        risk: false,
        title: "SW-A Gi1/0/1 is err-disabled (udld)".into(),
        severity: corelens_diagnose::playbook::Severity::Critical,
        confidence: 0.9,
        why: String::new(),
        findings: Vec::new(),
        supporting: Vec::new(),
        ruling_out: Vec::new(),
    });
    let reason = |seq: u32| {
        step_arguments(&r, seq).unwrap().1["reason"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert!(
        reason(1).ends_with("Root cause: SW-A Gi1/0/1 is err-disabled (udld)."),
        "{}",
        reason(1)
    );
    assert!(
        reason(2).ends_with(
            "Root cause: SW-A Gi1/0/1 is err-disabled (udld). At this end: Gi1/0/24 on SW-B is err-disabled (udld)."
        ),
        "{}",
        reason(2)
    );
}

/// The lines written for a half-duplex port on AOS-CX are a change to how
/// that port behaves, and are ranked as one.
#[test]
fn setting_an_aos_cx_port_back_to_auto_is_a_change_of_medium_risk() {
    let lines = ["interface 1/1/5", " speed auto"];
    let mut r = report(vec![step(1, FixKind::Change, &lines)]);
    let read = DeviceInput {
        name: "SW1".into(),
        address: "192.0.2.1".into(),
        platform: "aruba_aoscx".into(),
        ..Default::default()
    };
    assess_plan(&mut r, &[read]);
    assert!(r.plan[0].risk.starts_with("Medium: "), "{}", r.plan[0].risk);
}
