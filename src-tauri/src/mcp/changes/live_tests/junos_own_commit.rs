//! On Junos a rollback goes back to the commit before the one the change
//! made, found by that commit's comment in `show system commit`, whether or
//! not the device logged the confirm as an entry of its own. Where another
//! commit came after it, where it is not in the log, or where the log moved
//! before the session could lock the configuration, nothing is written.

use super::*;

fn junos_label_passing() -> Value {
    json!({ "target": "SW1", "commands": ["set interfaces ge-0/0/5 description LAB-PORT"], "reason": "label" })
}

fn typed_name(c: &Change) -> (Vec<u32>, Vec<String>) {
    (vec![0], vec![c.targets[0].device.clone()])
}

/// What was written to the device's configuration among `asked`: anything
/// but reads and the discard of a session's own candidate.
fn writes(asked: &[String]) -> Vec<String> {
    asked
        .iter()
        .filter(|a| {
            a.starts_with("commit")
                || (a.starts_with("rollback ") && a.as_str() != "rollback 0")
                || a.starts_with("set ")
                || a.starts_with("delete ")
        })
        .cloned()
        .collect()
}

// A confirm that changes nothing is logged as an entry of its own on some
// devices: there `rollback 1` loads the configuration of the change's own
// commit and undoes nothing. The rollback goes to the entry before the
// change's commit, wherever that is.
#[tokio::test(flavor = "multi_thread")]
async fn junos_a_verified_change_is_rolled_back_whether_or_not_its_confirm_was_logged() {
    for every in [false, true] {
        let lab = lab_as(FakeKind::Junos).await;
        if every {
            lab.dev.log_every_commit();
        }
        let before = lab.dev.running();
        let (_, c) = lab.propose_and(junos_label_passing(), all).await;
        assert_eq!(
            c.targets[0].status,
            TargetStatus::Verified,
            "{}",
            c.targets[0].message
        );
        let mark = lab.dev.asked().len();
        let back = lab.rollback(&c.id, 0).await;
        let asked = lab.asked_since(mark);
        assert_eq!(
            back.targets[0].status,
            TargetStatus::RolledBack,
            "logged every commit: {every}: {} {asked:?}",
            back.targets[0].message
        );
        assert_eq!(lab.dev.running(), before, "logged every commit: {every}");
        let n = if every { 2 } else { 1 };
        let preview = asked
            .iter()
            .position(|a| *a == format!("show | compare rollback {n}"))
            .unwrap_or_else(|| {
                panic!("the preview against the entry before the change's commit: {asked:?}")
            });
        let load = asked
            .iter()
            .position(|a| *a == format!("rollback {n}"))
            .unwrap_or_else(|| panic!("{asked:?}"));
        assert!(preview < load, "previewed before it is loaded: {asked:?}");
        assert_eq!(
            writes(&asked),
            [format!("rollback {n}"), "commit".to_string()],
            "{asked:?}"
        );
    }
}

// The engineer kept a change whose checks failed, which confirms it, and
// later rolls it back: the keep's confirm is the change's own and is rolled
// past, where the device logged it.
#[tokio::test(flavor = "multi_thread")]
async fn junos_a_kept_change_is_rolled_back_past_the_keep_s_own_confirm() {
    let lab = lab_as(FakeKind::Junos).await;
    lab.dev.log_every_commit();
    let before = lab.dev.running();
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
    let kept = lab.settle(&keep.id, typed_name).await;
    assert_eq!(
        kept.targets[0].status,
        TargetStatus::Kept,
        "{}",
        kept.targets[0].message
    );
    assert!(!lab.dev.unconfirmed());
    let mark = lab.dev.asked().len();
    let back = lab.rollback(&c.id, 0).await;
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RolledBack,
        "{} {:?}",
        back.targets[0].message,
        lab.asked_since(mark)
    );
    assert_eq!(lab.dev.running(), before);
    assert!(
        lab.asked_since(mark).iter().any(|a| a == "rollback 2"),
        "{:?}",
        lab.asked_since(mark)
    );
}

// Another administrator commits lines of their own after the change's
// commit, which on Junos also confirms it. Going back to the entry before
// the change's commit would undo theirs too: their commit and its lines are
// named, read from the device's own comparison, and nothing is written.
#[tokio::test(flavor = "multi_thread")]
async fn junos_another_commit_after_the_change_s_stops_the_rollback_and_names_what_it_would_undo() {
    for args in [junos_label_passing(), junos_label_failing_verification()] {
        let lab = lab_as(FakeKind::Junos).await;
        let (_, c) = lab.propose_and(args, all).await;
        lab.dev
            .commit_elsewhere_lines(&["set interfaces ge-0/0/7 description fixture-other"]);
        let changed = lab.dev.running();
        let mark = lab.dev.asked().len();
        let back = lab.rollback(&c.id, 0).await;
        let asked = lab.asked_since(mark);
        assert!(
            writes(&asked).is_empty() && !asked.iter().any(|a| a.starts_with("configure")),
            "nothing is written: {asked:?}"
        );
        assert!(
            asked
                .iter()
                .any(|a| a == "show configuration | compare rollback 2"),
            "the device's own comparison is read: {asked:?}"
        );
        assert_eq!(
            lab.dev.running(),
            changed,
            "the other commit and the change both stay"
        );
        let t = &back.targets[0];
        assert_eq!(t.status, TargetStatus::RollbackFailed, "{}", t.message);
        assert!(
            t.message.contains("nothing was written") && t.message.contains("by admin"),
            "{}",
            t.message
        );
        assert!(
            t.message.contains("ge-0/0/7") && t.message.contains("fixture-other"),
            "what else it would undo: {}",
            t.message
        );
    }
}

// An administrator confirms the change on the device by hand while
// Corelens is closed, typing the comment the keep dialog shows for the
// change's own confirm, with lines of their own in the same commit.
// Corelens never sent that confirm, so the entry is another commit: going
// back would undo it too, and nothing is written.
#[tokio::test(flavor = "multi_thread")]
async fn junos_a_commit_typed_with_the_confirm_s_comment_is_not_taken_for_the_change_s_own() {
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
    lab.dev.commit_elsewhere_lines_commented(
        &["set interfaces ge-0/0/7 description fixture-other"],
        &platform::confirm_comment(&c.id),
    );
    let changed = lab.dev.running();
    let mark = lab.dev.asked().len();
    let back = lab.rollback(&c.id, 0).await;
    let asked = lab.asked_since(mark);
    assert!(
        writes(&asked).is_empty() && !asked.iter().any(|a| a.starts_with("configure")),
        "nothing is written or locked: {asked:?}"
    );
    assert_eq!(
        lab.dev.running(),
        changed,
        "the other commit and the change both stay"
    );
    let t = &back.targets[0];
    assert_eq!(t.status, TargetStatus::RollbackFailed, "{}", t.message);
    assert!(
        t.message.contains("by admin") && t.message.contains("nothing was written"),
        "the other commit is named: {}",
        t.message
    );
    let again = lab.proposed(&c.id, 0, Kind::Rollback);
    assert!(
        !again.iter().any(|p| p.targets[0]
            .also_undoes
            .iter()
            .any(|d| d.text.contains("ge-0/0/7"))),
        "no rollback is proposed again that would undo their commit: {:?}",
        again
            .iter()
            .map(|p| &p.targets[0].also_undoes)
            .collect::<Vec<_>>()
    );
}

// The device's log holds no commit commented with this change: whatever
// `rollback 1` would load, it is not known to be the configuration from
// before the change, and nothing is written.
#[tokio::test(flavor = "multi_thread")]
async fn junos_a_rollback_whose_commit_is_not_in_the_log_writes_nothing() {
    let lab = lab_as(FakeKind::Junos).await;
    let (_, c) = lab.propose_and(junos_label_passing(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    lab.dev.answer("show system commit", "0   2026-12-03 14:31:00 UTC by reader via cli\n1   2026-12-03 14:30:00 UTC by reader via cli commit confirmed, rollback in 5mins\n    corelens\n");
    let changed = lab.dev.running();
    let mark = lab.dev.asked().len();
    let back = lab.rollback(&c.id, 0).await;
    let asked = lab.asked_since(mark);
    assert!(
        writes(&asked).is_empty() && !asked.iter().any(|a| a.starts_with("configure")),
        "nothing is written: {asked:?}"
    );
    assert_eq!(lab.dev.running(), changed);
    let t = &back.targets[0];
    assert_eq!(t.status, TargetStatus::RollbackFailed, "{}", t.message);
    assert!(
        t.message.contains(&platform::commit_comment(&c.id))
            && t.message.contains("nothing was written"),
        "{}",
        t.message
    );
}

// Another administrator commits between the read of the log and the lock
// the rollback takes: the log read again under the lock no longer puts the
// change's commit where it was, and nothing is loaded or committed.
#[tokio::test(flavor = "multi_thread")]
async fn junos_a_commit_between_the_log_read_and_the_lock_stops_the_rollback() {
    let lab = lab_as(FakeKind::Junos).await;
    let (_, c) = lab.propose_and(junos_label_passing(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    let mark = lab.dev.asked().len();
    lab.dev
        .pending_confirm_elsewhere_on("configure exclusive", false, "maintenance");
    let changed = lab.dev.running();
    let back = lab.rollback(&c.id, 0).await;
    let asked = lab.asked_since(mark);
    assert!(
        asked.iter().any(|a| a == "configure exclusive"),
        "{asked:?}"
    );
    assert!(
        writes(&asked).is_empty(),
        "nothing is loaded or committed: {asked:?}"
    );
    assert_eq!(lab.dev.running(), changed);
    let t = &back.targets[0];
    assert_eq!(t.status, TargetStatus::RollbackFailed, "{}", t.message);
    assert!(t.message.contains("by admin"), "{}", t.message);
}
