//! The confirm timer is the device's, not Corelens's: someone else can
//! leave a change waiting on it at any moment. A commit or a revert timer
//! sent while theirs waits keeps their change, which nobody approved here,
//! so the push asks again right before the line that starts its own timer;
//! and the timer confirmed after the checks is the one this push started,
//! told apart from any other Corelens push by the change it carries.

use super::*;

fn junos_label() -> Value {
    json!({ "target": "SW1", "commands": ["set interfaces ge-0/0/5 description LAB-PORT"], "reason": "label" })
}

// Nothing waits when the push begins; another administrator's `commit
// confirmed` lands while the checks are read, before Corelens's own
// commit. That commit would confirm theirs.
#[tokio::test(flavor = "multi_thread")]
async fn junos_a_timer_started_elsewhere_after_the_first_read_stops_the_commit() {
    let lab = lab_as(FakeKind::Junos).await;
    let running = lab.dev.running();
    lab.dev
        .pending_confirm_elsewhere_on("configure exclusive", false, "maintenance");
    let (_, c) = lab.propose_and(junos_label(), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::PushFailed, "{}", t.message);
    assert!(
        t.message.starts_with("Nothing was changed") && t.message.contains("show system commit"),
        "{}",
        t.message
    );
    let asked = lab.dev.asked();
    assert!(
        !asked.iter().any(|a| a.starts_with("commit")),
        "nothing committed: {asked:?}"
    );
    assert_eq!(lab.dev.running(), running);
    assert!(lab.dev.unconfirmed(), "theirs still waits");
    assert_eq!(
        lab.dev.timer_left(),
        Some(Duration::from_secs(5 * 60)),
        "on their own timer"
    );
}

// The same on IOS: a revert timer started elsewhere while the checks and
// the copy on flash are made is reset by `configure terminal revert
// timer`, which keeps their change as the configuration to go back to.
#[tokio::test(flavor = "multi_thread")]
async fn ios_a_timer_started_elsewhere_after_the_first_read_stops_the_push() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    let running = lab.dev.running();
    lab.dev
        .pending_confirm_elsewhere_on("copy running-config flash:", true, "");
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::PushFailed, "{}", t.message);
    assert!(
        t.message.starts_with("Nothing was changed")
            && t.message.contains("show archive config rollback timer"),
        "{}",
        t.message
    );
    let asked = lab.dev.asked();
    assert!(
        !asked.iter().any(|a| a.starts_with("configure")),
        "nothing entered or confirmed: {asked:?}"
    );
    assert_eq!(lab.dev.running(), running);
    assert!(lab.dev.unconfirmed(), "theirs still waits");
    assert_eq!(
        lab.dev.timer_left(),
        Some(Duration::from_secs(5 * 60)),
        "on their own timer"
    );
}

// Another copy of Corelens commits confirmed on top of this change while
// its checks run, with the comment every copy once wrote. The newest
// commit then reads as Corelens's, but it is not this change's: confirming
// it would keep the other change before its own checks ran.
#[tokio::test(flavor = "multi_thread")]
async fn junos_a_commit_confirmed_by_another_corelens_is_not_taken_for_this_one() {
    let lab = lab_as(FakeKind::Junos).await;
    lab.dev
        .pending_confirm_elsewhere_on("commit confirmed", true, platform::COMMIT_COMMENT);
    let (_, c) = lab.propose_and(junos_label(), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::DeviceRollingBack, "{}", t.message);
    assert!(
        t.message.contains("not the one this push started"),
        "{}",
        t.message
    );
    let asked = lab.dev.asked();
    let ours = asked
        .iter()
        .position(|a| a.starts_with("commit confirmed"))
        .expect("this change's commit confirmed");
    assert!(
        !asked[ours + 1..].iter().any(|a| a.starts_with("commit")),
        "nothing confirmed: {asked:?}"
    );
    assert!(lab.dev.unconfirmed(), "the other timer still waits");
}
// This change's own commit is told apart by the change it names.
#[tokio::test(flavor = "multi_thread")]
async fn junos_this_change_s_commit_names_the_change() {
    let lab = lab_as(FakeKind::Junos).await;
    let (_, c) = lab.propose_and(junos_label(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    let asked = lab.dev.asked();
    assert!(
        asked.iter().any(|a| a.starts_with("commit confirmed ")
            && a.ends_with(&format!("comment \"{}\"", platform::commit_comment(&c.id)))),
        "{asked:?}"
    );
}
