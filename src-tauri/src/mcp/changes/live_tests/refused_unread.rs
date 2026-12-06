//! A push that stops part way reads the running configuration again to
//! learn what it left. Where that read fails, what the device holds is not
//! known: it is never taken for the configuration from before the push,
//! and nothing is confirmed on it.

use super::*;

fn two_ports() -> Value {
    json!({ "target": "SW1", "commands": ["interface Gi1/0/24", " description FIRST", "interface Gi1/0/1", " description SECOND"], "reason": "two ports", "verify_commands": [] })
}

// The session goes while the second port's line is typed: the first port's
// line is on the device. The read after it failed with the session, the
// configuration from before the push was put in its place, and the record
// said nothing was left changed, with no rollback to offer.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_that_drops_mid_push_is_not_recorded_as_leaving_nothing_changed() {
    let lab = lab().await;
    lab.dev.drop_on("description SECOND");
    let (_, c) = lab.propose_and(two_ports(), all).await;
    assert!(
        lab.running_text().contains("description FIRST"),
        "the line typed before the drop is on the device"
    );
    let t = &c.targets[0];
    assert!(
        !t.message.contains("nothing was left changed"),
        "{}",
        t.message
    );
    assert_eq!(t.status, TargetStatus::RollbackFailed, "{}", t.message);
    assert!(
        t.message.contains("could not be read") && t.message.contains("not known"),
        "{}",
        t.message
    );
    // The device may hold part of the change, so Plan rollback is offered.
    let p = lab.plan_rollback(&c.id, 0);
    assert_eq!(p.status, ChangeStatus::Pending);
}

// With the revert timer running, a configuration that could not be read is
// never confirmed: the timer is left to put the configuration from before
// the push back.
#[tokio::test(flavor = "multi_thread")]
async fn with_a_revert_timer_an_unread_configuration_is_left_to_the_timer() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    lab.dev.drop_on("description SECOND");
    let (_, c) = lab.propose_and(two_ports(), all).await;
    let t = &c.targets[0];
    assert!(
        !t.message.contains("nothing was left changed"),
        "{}",
        t.message
    );
    assert_eq!(t.status, TargetStatus::DeviceRollingBack, "{}", t.message);
    assert!(t.message.contains("could not be read"), "{}", t.message);
    assert!(lab.dev.unconfirmed(), "the timer still runs");
    assert!(
        !lab.dev.asked().iter().any(|a| a == "configure confirm"),
        "{:?}",
        lab.dev.asked()
    );
}
