//! A keep confirms the confirm timer its change started, and no other. A
//! timer started by someone else after it, which the device shows the same
//! way, is theirs to confirm or to let roll back.

use super::*;

fn typed_name(c: &Change) -> (Vec<u32>, Vec<String>) {
    (vec![0], vec![c.targets[0].device.clone()])
}

// On Junos another administrator's `commit confirmed` confirms the change
// and starts a timer of its own. Approving the keep committed, which
// confirmed theirs: their change lost its rollback and nobody was told.
#[tokio::test(flavor = "multi_thread")]
async fn junos_a_keep_confirms_no_commit_confirmed_of_someone_else() {
    let lab = lab_as(FakeKind::Junos).await;
    let (_, c) = lab
        .propose_and(junos_label_failing_verification(), all)
        .await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::DeviceRollingBack,
        "{}",
        c.targets[0].message
    );
    let keep = lab.proposed(&c.id, 0, Kind::Keep).remove(0);
    lab.dev.pending_confirm_elsewhere();
    let mark = lab.dev.asked().len();
    let done = lab.settle(&keep.id, typed_name).await;
    let asked = lab.asked_since(mark);
    assert!(
        !asked
            .iter()
            .any(|a| a == "commit" || a.starts_with("configure")),
        "only reads: {asked:?}"
    );
    assert!(lab.dev.unconfirmed(), "their timer still waits");
    let t = &done.targets[0];
    assert_eq!(t.status, TargetStatus::KeepFailed, "{}", t.message);
    assert!(
        t.message.contains("by admin"),
        "the record names whose it is: {}",
        t.message
    );
    assert_eq!(
        lab.stored(&c.id).targets[0].status,
        TargetStatus::DeviceRollingBack
    );
}

// On IOS the change's timer was confirmed elsewhere and someone started a
// revert timer of their own: `configure confirm` would confirm theirs.
#[tokio::test(flavor = "multi_thread")]
async fn ios_a_keep_confirms_no_revert_timer_of_someone_else() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    let mut args = description_on_spare();
    args["verify_commands"] = json!(["show interfaces bogus"]);
    let (_, c) = lab.propose_and(args, all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::DeviceRollingBack,
        "{}",
        c.targets[0].message
    );
    let keep = lab.proposed(&c.id, 0, Kind::Keep).remove(0);
    lab.dev.commit_elsewhere();
    lab.dev.pending_confirm_elsewhere();
    let mark = lab.dev.asked().len();
    let done = lab.settle(&keep.id, typed_name).await;
    let asked = lab.asked_since(mark);
    assert!(
        !asked.iter().any(|a| a.starts_with("configure")),
        "only reads: {asked:?}"
    );
    assert!(lab.dev.unconfirmed(), "their timer still waits");
    let t = &done.targets[0];
    assert_eq!(t.status, TargetStatus::KeepFailed, "{}", t.message);
    assert!(
        t.message.contains("show archive config rollback timer"),
        "{}",
        t.message
    );
}

// Roll back now while the timer runs is `configure revert now`, which puts
// back what the device archived when the timer waiting now was started:
// with someone else's timer, that is their change undone and this one kept.
#[tokio::test(flavor = "multi_thread")]
async fn ios_revert_now_reverts_no_revert_timer_of_someone_else() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    let mut args = description_on_spare();
    args["verify_commands"] = json!(["show interfaces bogus"]);
    let (_, c) = lab.propose_and(args, all).await;
    let roll = lab.proposed(&c.id, 0, Kind::Rollback).remove(0);
    assert_eq!(
        roll.targets[0].mechanism,
        Some(rollback::Mechanism::RevertNow)
    );
    lab.dev.commit_elsewhere();
    lab.dev.pending_confirm_elsewhere();
    let mark = lab.dev.asked().len();
    let done = lab.settle(&roll.id, typed_name).await;
    let asked = lab.asked_since(mark);
    assert!(
        !asked.iter().any(|a| a == "configure revert now"),
        "{asked:?}"
    );
    assert!(lab.dev.unconfirmed(), "their timer still waits");
    assert_eq!(
        done.targets[0].status,
        TargetStatus::RollbackFailed,
        "{}",
        done.targets[0].message
    );
}
