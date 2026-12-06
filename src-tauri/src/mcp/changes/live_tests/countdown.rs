//! What the dialog's countdown is drawn from, all of it from the record:
//! the device's deadline, when Corelens reads the device back by itself,
//! and what the device does when its timer runs out. A read-back that is
//! no longer due is not shown as due: once the timer is settled, once the
//! schedule has read for the last time, and once the application that had
//! scheduled it has closed.

use super::*;
use crate::mcp::changes::safety as nets;

fn typed_name(c: &Change) -> (Vec<u32>, Vec<String>) {
    (vec![0], vec![c.targets[0].device.clone()])
}

fn ios_failing_verification() -> Value {
    let mut args = description_on_spare();
    args["verify_commands"] = json!(["show interfaces bogus"]);
    args
}

impl Lab {
    /// Read it now, as the window's button asks for it.
    async fn read_back_asked(&self, id: &str, seq: u32) -> Change {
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
        read_back_as(&host, id, seq, When::Asked).await.unwrap().0
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_held_device_says_when_it_is_read_back_and_what_its_timer_does_at_the_deadline() {
    for kind in [FakeKind::IosWithArchive, FakeKind::Junos] {
        let lab = lab_as(kind).await;
        let args = if kind == FakeKind::Junos {
            junos_label_failing_verification()
        } else {
            ios_failing_verification()
        };
        let (_, c) = lab.propose_and(args, all).await;
        let t = &c.targets[0];
        assert_eq!(
            t.status,
            TargetStatus::DeviceRollingBack,
            "{kind:?}: {}",
            t.message
        );
        let by = t.confirm_by_ms.expect("the device's own deadline");
        assert_eq!(
            t.read_back_at_ms,
            Some(by + nets::READ_BACK_GRACE_MS),
            "{kind:?}"
        );
        assert!(lab.hub.read_back_scheduled(&c.id, 0), "{kind:?}");
        let timer = t.timer.as_ref().expect("a timer sized at proposal");
        assert_eq!(
            timer.read_back_grace_ms,
            nets::READ_BACK_GRACE_MS,
            "{kind:?}"
        );
        let net = t.safety_net.as_ref().expect("the platform's safety net");
        assert!(
            net.at_expiry
                .as_deref()
                .is_some_and(|s| s.contains("by itself")),
            "{kind:?}: {net:?}"
        );
        // The timer runs out; the read-back finds the device as it was, and
        // no read-back is due any more.
        lab.dev.expire_confirm();
        assert_eq!(
            lab.read_back_when_due(&c.id, 0, now_ms()).await,
            Some(Reading::RolledBackByDevice),
            "{kind:?}"
        );
        let after = &lab.stored(&c.id).targets[0];
        assert_eq!(
            after.status,
            TargetStatus::RolledBack,
            "{kind:?}: {}",
            after.message
        );
        assert_eq!(
            (after.confirm_by_ms, after.read_back_at_ms),
            (None, None),
            "{kind:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_without_a_timer_has_no_deadline_and_no_read_back() {
    let lab = lab_as(FakeKind::Ios).await;
    let (_, c) = lab.propose_and(ios_failing_verification(), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::VerifyFailed, "{}", t.message);
    assert_eq!((t.confirm_by_ms, t.read_back_at_ms), (None, None));
    assert!(t.timer.is_none());
    // The platform has a timer, but this device runs none: the row says
    // what the timer would do, and the sentence says it does not run here.
    assert!(t.safety_net.as_ref().is_some_and(|n| n.at_expiry.is_some()));
    assert!(
        t.rollback_plan.contains("no revert timer"),
        "{}",
        t.rollback_plan
    );
    assert!(!lab.hub.read_back_scheduled(&c.id, 0));
}

// A due read that finds the timer still waiting reads once more when the
// new deadline is due; the last read does not, and neither does a read the
// engineer asked for change what the schedule will do.
#[tokio::test(flavor = "multi_thread")]
async fn the_read_back_follows_the_schedule_and_stops_with_it() {
    let lab = lab_as(FakeKind::Junos).await;
    let (_, c) = lab
        .propose_and(junos_label_failing_verification(), all)
        .await;
    let scheduled = c.targets[0].read_back_at_ms.expect("a read-back scheduled");
    // Read it now, while the timer still runs: the schedule stays.
    let asked = lab.read_back_asked(&c.id, 0).await;
    assert_eq!(
        asked.targets[0].status,
        TargetStatus::DeviceRollingBack,
        "{}",
        asked.targets[0].message
    );
    assert_eq!(asked.targets[0].read_back_at_ms, Some(scheduled));
    // The scheduled read finds it waiting: one more, when that is due.
    let due = lab.read_back(&c.id, 0).await;
    let t = &due.targets[0];
    assert_eq!(t.status, TargetStatus::DeviceRollingBack, "{}", t.message);
    // It reads again after the latest the timer can still run, and the
    // deadline a keep is measured against has not moved later.
    let (by, again) = (
        t.confirm_by_ms.expect("a deadline"),
        t.read_back_at_ms.expect("one more read"),
    );
    assert!(by <= c.targets[0].confirm_by_ms.unwrap(), "{t:?}");
    assert!(again >= by + nets::READ_BACK_GRACE_MS, "{t:?}");
    // The last read: nothing more is scheduled, and the record says so.
    lab.dev.answer("show system commit", "0   2026-12-03 14:30:00 UTC by reader via cli commit confirmed, rollback in 0mins\n    corelens\n");
    assert_eq!(
        lab.read_back_when_due(&c.id, 0, now_ms()).await,
        Some(Reading::StillPending)
    );
    let t = &lab.stored(&c.id).targets[0];
    assert!(
        t.confirm_by_ms.is_some() && t.read_back_at_ms.is_none(),
        "{t:?}"
    );
    assert!(
        t.message.contains("does not read it again by itself"),
        "{}",
        t.message
    );
}

// The schedule lives in the application that made it: opened again, no
// device's record says a read-back is due, though the device still waits
// and Read it now is offered.
#[tokio::test(flavor = "multi_thread")]
async fn opened_again_no_read_back_is_said_to_be_due() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    let (_, c) = lab.propose_and(ios_failing_verification(), all).await;
    assert!(c.targets[0].read_back_at_ms.is_some());
    store::close_interrupted(&lab.state.db.lock().unwrap()).unwrap();
    let t = &lab.stored(&c.id).targets[0];
    assert_eq!(t.status, TargetStatus::DeviceRollingBack, "{}", t.message);
    assert!(
        t.confirm_by_ms.is_some() && t.read_back_at_ms.is_none(),
        "{t:?}"
    );
}

// A read that finds the timer still waiting knows at best how long the
// device has left, never that it has longer than the record said: the
// deadline it records is never later than the one it had. On Junos the log
// gives whole minutes, rounded up, so with 20 seconds left on the device it
// says one minute; a keep approved then is too late to confirm, and nothing
// is confirmed.
#[tokio::test(flavor = "multi_thread")]
async fn a_read_that_finds_the_timer_waiting_never_moves_the_deadline_later() {
    for kind in [FakeKind::IosWithArchive, FakeKind::Junos] {
        let lab = lab_as(kind).await;
        let args = if kind == FakeKind::Junos {
            junos_label_failing_verification()
        } else {
            ios_failing_verification()
        };
        let (_, c) = lab.propose_and(args, all).await;
        assert_eq!(
            c.targets[0].status,
            TargetStatus::DeviceRollingBack,
            "{kind:?}: {}",
            c.targets[0].message
        );
        let by = c.targets[0]
            .confirm_by_ms
            .expect("the device's own deadline");
        let left = lab.dev.timer_left().expect("a timer waits");
        lab.dev.advance(left - Duration::from_secs(20));
        let asked = lab.read_back_asked(&c.id, 0).await;
        let t = &asked.targets[0];
        assert_eq!(
            t.status,
            TargetStatus::DeviceRollingBack,
            "{kind:?}: {}",
            t.message
        );
        let now_by = t.confirm_by_ms.expect("still a deadline");
        assert!(
            now_by <= by,
            "{kind:?}: the deadline moved {} ms later than the one recorded",
            now_by - by
        );
        if kind == FakeKind::Junos {
            assert!(
                now_by <= now_ms() + 20_000,
                "the device says under a minute is left, rounded up: {} ms recorded",
                now_by - now_ms()
            );
            let keep = lab.proposed(&c.id, 0, Kind::Keep).remove(0);
            let mark = lab.dev.asked().len();
            let kept = lab.settle(&keep.id, typed_name).await;
            assert_eq!(
                kept.targets[0].status,
                TargetStatus::KeepFailed,
                "{}",
                kept.targets[0].message
            );
            assert!(lab.dev.unconfirmed(), "nothing confirmed it");
            assert!(
                !lab.asked_since(mark)
                    .iter()
                    .any(|a| a.starts_with("commit")),
                "no commit went out: {:?}",
                lab.asked_since(mark)
            );
        }
    }
}

// Read it now, while the scheduled read is still due, fails to read the
// device: the record says that read still comes, not that nothing more is
// read.
#[tokio::test(flavor = "multi_thread")]
async fn read_it_now_that_fails_says_the_scheduled_read_still_comes() {
    let lab = lab_as(FakeKind::Junos).await;
    let (_, c) = lab
        .propose_and(junos_label_failing_verification(), all)
        .await;
    let scheduled = c.targets[0].read_back_at_ms.expect("a read-back scheduled");
    lab.dev.drop_on("show configuration");
    let asked = lab.read_back_asked(&c.id, 0).await;
    let t = &asked.targets[0];
    assert!(t.message.starts_with("Not read:"), "{}", t.message);
    assert_eq!(t.read_back_at_ms, Some(scheduled), "the schedule stays");
    assert!(
        !t.message.contains("does not read it again by itself"),
        "{}",
        t.message
    );
    assert!(
        t.message.contains("reads it back by itself"),
        "{}",
        t.message
    );
}

// What a read-back found is kept with the device, so the window says what
// it found and not what the status alone would suggest: rolled back by the
// device itself, or still changed and later rolled back on approval.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_read_back_found_is_kept_apart_from_what_came_after() {
    let lab = lab_as(FakeKind::Junos).await;
    let (_, c) = lab
        .propose_and(junos_label_failing_verification(), all)
        .await;
    lab.dev.expire_confirm();
    let (back, reading) = lab.read_back_with(&c.id, 0).await;
    assert_eq!(reading, Reading::RolledBackByDevice);
    assert_eq!(
        back.targets[0].read_back_found,
        Some(TimerFound::RolledBackByDevice)
    );

    let lab = lab_as(FakeKind::IosWithArchive).await;
    let (_, c) = lab.propose_and(ios_failing_verification(), all).await;
    lab.dev.commit_elsewhere();
    let (back, reading) = lab.read_back_with(&c.id, 0).await;
    assert_eq!(
        reading,
        Reading::StillChanged,
        "{}",
        back.targets[0].message
    );
    assert_eq!(
        back.targets[0].read_back_found,
        Some(TimerFound::StillChanged)
    );
    // The rollback raised by the read is approved: Corelens rolled it back,
    // and the record still says the read found it changed.
    let p = lab.proposed(&c.id, 0, Kind::Rollback).remove(0);
    let done = lab.settle(&p.id, typed_name).await;
    assert_eq!(
        done.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        done.targets[0].message
    );
    let parent = lab.stored(&c.id);
    assert_eq!(
        parent.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        parent.targets[0].message
    );
    assert_eq!(
        parent.targets[0].read_back_found,
        Some(TimerFound::StillChanged)
    );

    // A device still waiting has nothing found yet.
    let lab = lab_as(FakeKind::Junos).await;
    let (_, c) = lab
        .propose_and(junos_label_failing_verification(), all)
        .await;
    let asked = lab.read_back_asked(&c.id, 0).await;
    assert_eq!(asked.targets[0].read_back_found, None);
}

impl Lab {
    /// The first scheduled read-back, and what it found.
    async fn read_back_with(&self, id: &str, seq: u32) -> (Change, Reading) {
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
        read_back(&host, id, seq).await.unwrap()
    }
}

// The deadline a read records only moves earlier, and the next read waits
// for the latest the timer can still run.
#[test]
fn a_still_pending_read_bounds_the_deadline_from_both_sides() {
    let at = 1_000_000;
    // Junos says two minutes, rounded up: at least one is left, at most two.
    assert_eq!(
        still_pending_deadline(Some(at + 600_000), Some(2), 7, at),
        (Some(at + 60_000), at + 120_000)
    );
    // The record's deadline is earlier still: it stays.
    assert_eq!(
        still_pending_deadline(Some(at + 30_000), Some(2), 7, at),
        (Some(at + 30_000), at + 120_000)
    );
    // IOS gives no time left: the record's deadline stays, and the next read
    // waits the timer's whole length.
    assert_eq!(
        still_pending_deadline(Some(at + 20_000), None, 7, at),
        (Some(at + 20_000), at + 420_000)
    );
    // Past the record's deadline and still waiting: it stays passed.
    assert_eq!(
        still_pending_deadline(Some(at - 5_000), None, 7, at),
        (Some(at - 5_000), at + 420_000)
    );
    // No deadline recorded and none said: none is made up.
    assert_eq!(
        still_pending_deadline(None, None, 7, at),
        (None, at + 420_000)
    );
    assert_eq!(
        still_pending_deadline(None, Some(1), 7, at),
        (Some(at), at + 60_000)
    );
}
