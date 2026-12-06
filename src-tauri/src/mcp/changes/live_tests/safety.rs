//! Each platform's safety net reaches its device's part of a change; the
//! device's timer is the one sized and frozen at proposal; before a
//! confirm the timer is read, and nothing is confirmed once the device has
//! rolled back or inside the margin before its deadline.

use super::*;
use crate::mcp::changes::safety as nets;

fn junos_label() -> Value {
    json!({ "target": "SW1", "commands": ["set interfaces ge-0/0/5 description LAB-PORT"], "reason": "label" })
}

fn clean(kind: FakeKind) -> Value {
    if kind == FakeKind::Junos {
        junos_label()
    } else {
        description_on_spare()
    }
}

fn running_command(kind: FakeKind) -> &'static str {
    if kind == FakeKind::Junos {
        "show configuration | display set"
    } else {
        "show running-config"
    }
}

/// Whether a confirm was sent after the push started the timer: IOS's
/// `configure confirm`, or on Junos any commit after the `commit
/// confirmed`, which confirms it.
fn confirmed(asked: &[String]) -> bool {
    let start = asked
        .iter()
        .position(|a| {
            a.starts_with("commit confirmed") || a.starts_with("configure terminal revert timer")
        })
        .expect("the push started a timer");
    asked[start + 1..]
        .iter()
        .any(|a| a == "configure confirm" || a.starts_with("commit"))
}

#[tokio::test(flavor = "multi_thread")]
async fn every_platforms_row_reaches_its_target_and_the_push_types_the_frozen_timer() {
    for kind in [
        FakeKind::Ios,
        FakeKind::IosWithArchive,
        FakeKind::NxOs,
        FakeKind::AosCx,
        FakeKind::Junos,
    ] {
        let lab = lab_as(kind).await;
        let (_, c) = lab.propose_and(clean(kind), all).await;
        let t = &c.targets[0];
        let row = nets::net(t.platform);
        assert_eq!(t.safety_net.as_ref(), Some(&row), "{kind:?}");
        assert_eq!(
            t.rollback_plan,
            nets::sentence(t.platform, t.timer.as_ref()),
            "{kind:?}"
        );
        assert_eq!(
            t.timer.is_some(),
            matches!(kind, FakeKind::IosWithArchive | FakeKind::Junos),
            "{kind:?}: {:?}",
            t.timer
        );
        let Some(timer) = &t.timer else { continue };
        let range = row.timer.expect("a platform with a timer");
        assert!(
            range.min <= timer.minutes && timer.minutes <= range.max,
            "{kind:?}: {timer:?}"
        );
        // Sized from the plan: every planned check at its allowance, and
        // the decision and the margin on top.
        let checks = t.check_plan.as_ref().unwrap().steps.len() as i64;
        assert!(
            timer.estimate_ms >= checks * nets::LIGHT_MS,
            "{kind:?}: {timer:?}"
        );
        assert!(
            i64::from(timer.minutes) * 60_000
                >= timer.estimate_ms + nets::DECISION_ALLOWANCE_MS + nets::MARGIN_MS,
            "{kind:?}: {timer:?}"
        );
        assert!(
            t.rollback_plan
                .contains(&format!("{} minute(s)", timer.minutes)),
            "{kind:?}: {}",
            t.rollback_plan
        );
        // The number shown is the number typed.
        let asked = lab.dev.asked();
        assert!(
            asked.contains(&timer.command),
            "{kind:?}: {} not in {asked:?}",
            timer.command
        );
        assert_eq!(t.status, TargetStatus::Verified, "{kind:?}: {}", t.message);
    }
}

// The checks ran on while the device's own clock ran past its deadline:
// the device put the configuration from before back by itself. The confirm
// that followed was sent to a device holding nothing of the change, and the
// change was recorded as verified and confirmed.
#[tokio::test(flavor = "multi_thread")]
async fn a_verification_slower_than_the_timer_is_recorded_as_rolled_back_by_the_device() {
    for kind in [FakeKind::IosWithArchive, FakeKind::Junos] {
        let lab = lab_as(kind).await;
        let before = lab.dev.running();
        let read = running_command(kind);
        lab.dev.hold(read);
        // The read of the running configuration after the push is the
        // third: the proposal's, the push's before it, and this one. Its
        // reply is made as it arrives and then held back; meanwhile the
        // device's clock reaches the deadline. The reads before it go on
        // as they are held.
        let slow = async {
            let held = async {
                for n in 1..3 {
                    crate::test_wait::until(|| (lab.dev.held(read) >= n).then_some(())).await;
                    lab.dev.release(read, n);
                }
                crate::test_wait::until(|| {
                    (lab.dev.held(read) >= 3 && lab.dev.unconfirmed()).then_some(())
                })
                .await;
            };
            tokio::time::timeout(Duration::from_secs(120), held)
                .await
                .unwrap_or_else(|_| {
                    panic!("{kind:?}: the push never read the configuration back under its timer")
                });
            let left = lab.dev.timer_left().expect("the timer still waits");
            lab.dev.advance(left);
            lab.dev.unhold(read);
        };
        let ((_, c), ()) = tokio::join!(lab.propose_and(clean(kind), all), slow);
        assert!(!lab.dev.unconfirmed(), "{kind:?}");
        assert_eq!(
            lab.dev.running(),
            before,
            "{kind:?}: the device put itself back"
        );
        let t = &c.targets[0];
        assert_eq!(
            t.status,
            TargetStatus::RolledBack,
            "{kind:?}: {}",
            t.message
        );
        assert!(
            t.message.contains("Rolled back by the device"),
            "{kind:?}: {}",
            t.message
        );
        assert!(
            !t.message
                .contains("rolls back by itself when its timer runs out"),
            "{kind:?}: {}",
            t.message
        );
        let status = if kind == FakeKind::Junos {
            "by root via other"
        } else {
            "No Rollback Confirmed Change pending"
        };
        assert!(
            t.message.contains(status),
            "{kind:?}: the reading is in the record: {}",
            t.message
        );
        let asked = lab.dev.asked();
        assert!(
            !confirmed(&asked),
            "{kind:?}: no confirm after the device rolled back: {asked:?}"
        );
        assert!(t.confirm_by_ms.is_none(), "{kind:?}");
        assert!(
            !lab.hub.read_back_scheduled(&c.id, 0),
            "{kind:?}: settled, so nothing is left to read back"
        );
    }
}

// Corelens's clock says the device's deadline is a second past the margin
// when the push starts; the checks (on IOS) or the timer's own read (on
// Junos) take longer than that, so nothing is confirmed.
#[tokio::test(flavor = "multi_thread")]
async fn no_confirm_is_sent_past_the_deadline_less_the_margin() {
    for (kind, slow) in [
        (FakeKind::IosWithArchive, "show running-config"),
        (FakeKind::Junos, "show system commit"),
    ] {
        let lab = lab_as(kind).await;
        db::set_setting(
            &lab.state.db.lock().unwrap(),
            "testDeviceDeadlineMs",
            Some(&(nets::MARGIN_MS + 3_000).to_string()),
        )
        .unwrap();
        lab.dev.delay(slow, 4_000);
        let (_, c) = lab.propose_and(clean(kind), all).await;
        let asked = lab.dev.asked();
        assert!(!confirmed(&asked), "{kind:?}: {asked:?}");
        assert!(
            lab.dev.unconfirmed(),
            "{kind:?}: the device's timer still waits"
        );
        let t = &c.targets[0];
        assert_eq!(
            t.status,
            TargetStatus::DeviceRollingBack,
            "{kind:?}: {}",
            t.message
        );
        assert!(t.message.contains("deadline"), "{kind:?}: {}", t.message);
        assert!(lab.hub.read_back_scheduled(&c.id, 0), "{kind:?}");
    }
}

// A confirm the device refused said the device "rolls back by itself when
// its timer runs out" without reading it: the timer may already have run
// out. What the device says is read and recorded instead.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_confirm_is_recorded_with_what_the_timer_read_says() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    lab.dev.refuse("configure confirm");
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::DeviceRollingBack, "{}", t.message);
    assert!(
        !t.message
            .contains("rolls back by itself when its timer runs out"),
        "{}",
        t.message
    );
    assert!(
        t.message.contains("confirming failed")
            && t.message.contains("show archive config rollback timer")
            && t.message.contains("Timer type"),
        "{}",
        t.message
    );
    let confirm = t
        .push
        .iter()
        .rposition(|e| e.command == "configure confirm")
        .expect("the confirm was sent");
    assert!(
        t.push[confirm + 1..]
            .iter()
            .any(|e| e.command == "show archive config rollback timer"),
        "the timer is read after the confirm failed: {:?}",
        t.push
    );
}
