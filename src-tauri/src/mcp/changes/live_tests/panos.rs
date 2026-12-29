//! PAN-OS on a fake of its own, whose candidate every administrator
//! shares: a change commits only this login's changes under a commit lock,
//! a refused line reverts only this login's, nothing is typed while this
//! login already has pending changes (or, on a release without a commit
//! limited to one administrator, while anyone has), and a rollback loads
//! the file saved before the change, reads the device's comparison, and
//! commits it for this login only, never while anyone has pending changes.

use crate::mcp::fake_device::panos::OTHER_ADMIN;

use super::*;

const OTHERS: &str = "set network interface ethernet ethernet1/3 comment fixture-other";

fn comment_on_spare(text: &str) -> Value {
    json!({ "target": "SW1", "commands": [format!("set network interface ethernet ethernet1/2 comment {text}")], "reason": "label the spare port" })
}

/// What was written to the candidate or committed among `asked`.
fn writes(asked: &[String]) -> Vec<String> {
    asked
        .iter()
        .filter(|a| {
            a.starts_with("set network")
                || a.starts_with("delete ")
                || a.starts_with("commit")
                || a.starts_with("load ")
                || a.starts_with("revert ")
        })
        .cloned()
        .collect()
}

fn others_pending() -> Vec<(String, String)> {
    vec![(OTHER_ADMIN.to_string(), OTHERS.to_string())]
}

#[tokio::test(flavor = "multi_thread")]
async fn panos_a_change_commits_only_this_login_s_changes_under_a_commit_lock() {
    let lab = lab_as(FakeKind::PanOs).await;
    lab.dev.pending_elsewhere(OTHER_ADMIN, &[OTHERS]);
    let (outcome, c) = lab.propose_and(comment_on_spare("LAB-PORT"), all).await;
    let t = &c.targets[0];
    assert_eq!(
        t.status,
        TargetStatus::Verified,
        "{} {:?}",
        t.message,
        lab.dev.asked()
    );
    assert!(!outcome.is_error, "{}", outcome.text);
    let running = lab.running_text();
    assert!(
        running.contains("ethernet1/2 comment LAB-PORT") && !running.contains("fixture-other"),
        "{running}"
    );
    assert_eq!(
        lab.dev.candidate_pending(),
        others_pending(),
        "the other administrator's change is neither committed nor discarded"
    );
    let asked = lab.dev.asked();
    let lock = asked
        .iter()
        .position(|a| *a == format!("request commit-lock add comment \"corelens {}\"", c.id))
        .unwrap_or_else(|| panic!("{asked:?}"));
    let line = asked
        .iter()
        .position(|a| a.ends_with("comment LAB-PORT"))
        .unwrap();
    let commit = asked
        .iter()
        .position(|a| a == "commit partial admin reader")
        .unwrap_or_else(|| panic!("{asked:?}"));
    assert!(lock < line && line < commit, "{asked:?}");
    assert!(
        !asked.iter().any(|a| a == "commit" || a == "revert config"),
        "{asked:?}"
    );
    assert_eq!(
        lab.dev.locks(),
        (None, None),
        "the commit gave the lock back"
    );
    assert_eq!(lab.dev.saved_files(), [format!("corelens-{}.xml", c.id)]);
    assert!(
        t.rollback_plan
            .contains("only this login's changes are committed"),
        "{}",
        t.rollback_plan
    );
}

// A refused line reverted the whole candidate with `revert config`, every
// administrator's pending changes with it.
#[tokio::test(flavor = "multi_thread")]
async fn panos_a_refused_line_leaves_another_administrator_s_candidate_as_it_was() {
    let lab = lab_as(FakeKind::PanOs).await;
    lab.dev.pending_elsewhere(OTHER_ADMIN, &[OTHERS]);
    lab.dev.refuse("LAB-BAD");
    let before = lab.dev.running();
    let args = json!({ "target": "SW1", "commands": ["set network interface ethernet ethernet1/2 comment LAB-PORT", "set network interface ethernet ethernet1/1 comment LAB-BAD"], "reason": "two labels" });
    let (_, c) = lab.propose_and(args, all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::PushFailed, "{}", t.message);
    assert_eq!(
        lab.dev.candidate_pending(),
        others_pending(),
        "only this login's line was reverted"
    );
    assert_eq!(lab.dev.running(), before, "nothing was committed");
    let asked = lab.dev.asked();
    assert!(
        asked
            .iter()
            .any(|a| a == "revert config partial admin reader"),
        "{asked:?}"
    );
    assert!(
        !asked
            .iter()
            .any(|a| a == "revert config" || a.starts_with("commit")),
        "{asked:?}"
    );
    assert!(
        t.message
            .contains("other administrators' pending changes were left"),
        "{}",
        t.message
    );
    assert_eq!(lab.dev.locks(), (None, None), "the lock is given back");
}

#[tokio::test(flavor = "multi_thread")]
async fn panos_with_pending_changes_of_its_own_nothing_is_saved_or_typed() {
    let lab = lab_as(FakeKind::PanOs).await;
    lab.dev.pending_elsewhere("reader", &[OTHERS]);
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(comment_on_spare("LAB-PORT"), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::PushFailed, "{}", t.message);
    assert!(
        t.message.contains("reader already has changes pending")
            && t.message.contains("Nothing was changed"),
        "{}",
        t.message
    );
    assert_eq!(lab.dev.running(), before);
    assert!(writes(&lab.dev.asked()).is_empty(), "{:?}", lab.dev.asked());
    assert!(
        lab.dev.saved_files().is_empty(),
        "no copy of a candidate holding them"
    );
    assert_eq!(
        lab.dev.candidate_pending(),
        vec![("reader".to_string(), OTHERS.to_string())]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn panos_another_administrator_s_commit_lock_stops_the_push_before_anything_is_typed() {
    let lab = lab_as(FakeKind::PanOs).await;
    lab.dev.hold_commit_lock(OTHER_ADMIN);
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(comment_on_spare("LAB-PORT"), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::PushFailed, "{}", t.message);
    assert!(
        t.message.contains("lock") && t.message.contains(OTHER_ADMIN),
        "{}",
        t.message
    );
    assert_eq!(lab.dev.running(), before);
    assert!(writes(&lab.dev.asked()).is_empty(), "{:?}", lab.dev.asked());
    assert_eq!(
        lab.dev.locks().0.as_deref(),
        Some(OTHER_ADMIN),
        "their lock is theirs still"
    );
}

// A release that cannot commit one administrator's changes alone commits
// the whole candidate: nothing is typed while anyone else has changes in
// it, and the configuration lock keeps anyone from adding some meanwhile.
#[tokio::test(flavor = "multi_thread")]
async fn panos_without_a_partial_commit_another_administrator_s_pending_changes_stop_the_push() {
    let lab = lab_as(FakeKind::PanOs).await;
    lab.dev.panos_release("7.1.0");
    lab.dev.pending_elsewhere(OTHER_ADMIN, &[OTHERS]);
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(comment_on_spare("LAB-PORT"), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::PushFailed, "{}", t.message);
    assert!(
        t.message
            .contains("cannot commit one administrator's changes alone")
            && t.message.contains(OTHER_ADMIN),
        "{}",
        t.message
    );
    assert_eq!(lab.dev.running(), before);
    assert_eq!(lab.dev.candidate_pending(), others_pending());
    assert!(writes(&lab.dev.asked()).is_empty(), "{:?}", lab.dev.asked());
    assert_eq!(
        lab.dev.locks(),
        (None, None),
        "the configuration lock is given back"
    );

    let lab = lab_as(FakeKind::PanOs).await;
    lab.dev.panos_release("7.1.0");
    let (_, c) = lab.propose_and(comment_on_spare("LAB-PORT"), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    let asked = lab.dev.asked();
    assert!(
        asked
            .iter()
            .any(|a| a.starts_with("request config-lock add"))
            && asked.iter().any(|a| a == "commit")
            && asked.iter().any(|a| a == "request config-lock remove"),
        "{asked:?}"
    );
    assert_eq!(lab.dev.locks(), (None, None));
}

#[tokio::test(flavor = "multi_thread")]
async fn panos_a_rollback_loads_the_saved_file_and_commits_only_this_login_s_changes() {
    let lab = lab_as(FakeKind::PanOs).await;
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(comment_on_spare("LAB-PORT"), all).await;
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
        "{} {asked:?}",
        back.targets[0].message
    );
    assert_eq!(
        back.targets[0].mechanism,
        Some(rollback::Mechanism::DeviceCopy)
    );
    assert_eq!(lab.dev.running(), before);
    let load = asked
        .iter()
        .position(|a| *a == format!("load config from corelens-{}.xml", c.id))
        .unwrap_or_else(|| panic!("{asked:?}"));
    // The one after the load; one before it reads that nothing is pending.
    let preview = asked
        .iter()
        .rposition(|a| a == "run show config diff")
        .unwrap_or_else(|| panic!("{asked:?}"));
    let commit = asked
        .iter()
        .position(|a| a == "commit")
        .unwrap_or_else(|| panic!("{asked:?}"));
    assert!(load < preview && preview < commit, "{asked:?}");
    assert!(lab.dev.candidate_pending().is_empty());
    assert_eq!(lab.dev.locks(), (None, None));
}

#[tokio::test(flavor = "multi_thread")]
async fn panos_a_rollback_while_another_administrator_has_pending_changes_loads_nothing() {
    let lab = lab_as(FakeKind::PanOs).await;
    let (_, c) = lab.propose_and(comment_on_spare("LAB-PORT"), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    lab.dev.pending_elsewhere(OTHER_ADMIN, &[OTHERS]);
    let changed = lab.dev.running();
    let mark = lab.dev.asked().len();
    let back = lab.rollback(&c.id, 0).await;
    let asked = lab.asked_since(mark);
    let t = &back.targets[0];
    assert_eq!(t.status, TargetStatus::RollbackFailed, "{}", t.message);
    assert!(
        t.message.contains(OTHER_ADMIN) && t.message.contains("nothing was loaded"),
        "{}",
        t.message
    );
    assert!(writes(&asked).is_empty(), "{asked:?}");
    assert_eq!(lab.dev.running(), changed);
    assert_eq!(
        lab.dev.candidate_pending(),
        others_pending(),
        "their pending change survives"
    );
    assert_eq!(lab.dev.locks(), (None, None));
}

#[tokio::test(flavor = "multi_thread")]
async fn panos_a_rollback_whose_comparison_shows_more_commits_nothing() {
    let lab = lab_as(FakeKind::PanOs).await;
    let (_, c) = lab.propose_and(comment_on_spare("LAB-PORT"), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    // Another administrator commits a line of their own after the change.
    lab.dev.edit_running(OTHERS);
    let changed = lab.dev.running();
    let mark = lab.dev.asked().len();
    let back = lab.rollback(&c.id, 0).await;
    let asked = lab.asked_since(mark);
    let t = &back.targets[0];
    assert_eq!(
        t.status,
        TargetStatus::RollbackFailed,
        "{} {asked:?}",
        t.message
    );
    assert!(
        t.message.contains("Nothing was written") && t.message.contains("ethernet1/3"),
        "{}",
        t.message
    );
    assert!(
        asked.iter().any(|a| a.starts_with("load config from")),
        "{asked:?}"
    );
    assert!(
        asked.iter().any(|a| a == "revert config"),
        "the load is reverted: {asked:?}"
    );
    assert!(!asked.iter().any(|a| a.starts_with("commit")), "{asked:?}");
    assert_eq!(lab.dev.running(), changed);
    assert!(lab.dev.candidate_pending().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn panos_lines_that_load_revert_or_run_are_not_proposed() {
    let lab = lab_as(FakeKind::PanOs).await;
    for line in [
        "revert config",
        "load config from other.xml",
        "run request restart system",
        "save config to other.xml",
    ] {
        let out = lab
            .call(
                "propose_config_change",
                json!({ "target": "SW1", "commands": [line], "reason": "fixture" }),
            )
            .await;
        assert!(
            out.is_error && out.text.contains("not a configuration line"),
            "{line}: {}",
            out.text
        );
    }
    assert!(writes(&lab.dev.asked()).is_empty(), "{:?}", lab.dev.asked());
}

// A rollback held by the device's comparison whose revert of the loaded
// file is refused: the file is still in the candidate, where the next
// commit on the device would commit it, so the record does not say nothing
// was written, and the lock that keeps anyone else from committing it is
// kept.
#[tokio::test(flavor = "multi_thread")]
async fn panos_a_rollback_whose_revert_of_the_loaded_file_fails_keeps_the_lock_and_says_so() {
    let lab = lab_as(FakeKind::PanOs).await;
    let (_, c) = lab.propose_and(comment_on_spare("LAB-PORT"), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    lab.dev.edit_running(OTHERS);
    lab.dev.refuse("revert config");
    let changed = lab.dev.running();
    let mark = lab.dev.asked().len();
    let back = lab.rollback(&c.id, 0).await;
    let asked = lab.asked_since(mark);
    let t = &back.targets[0];
    assert_eq!(
        t.status,
        TargetStatus::RollbackFailed,
        "{} {asked:?}",
        t.message
    );
    assert!(!t.message.contains("Nothing was written"), "{}", t.message);
    assert!(
        t.message.contains(&format!("corelens-{}.xml", c.id))
            && t.message.contains("still in the candidate"),
        "{}",
        t.message
    );
    assert!(!asked.iter().any(|a| a.starts_with("commit")), "{asked:?}");
    assert_eq!(lab.dev.running(), changed, "nothing was committed");
    assert_eq!(
        lab.dev.candidate_pending(),
        vec![("reader".to_string(), "load".to_string())],
        "the loaded file is what the record says is left"
    );
    assert!(
        !asked
            .iter()
            .any(|a| a.starts_with("request commit-lock remove")
                || a.starts_with("request config-lock remove")),
        "{asked:?}"
    );
    let (commit, config) = lab.dev.locks();
    assert_eq!(
        commit.as_deref(),
        Some("reader"),
        "no other administrator commits the loaded file"
    );
    assert_eq!(config.as_deref(), Some("reader"), "and nobody adds to it");
}

// Loading the saved file replaces the whole candidate: another
// administrator typing in between the read of whose changes are pending
// and the load would have their change discarded unseen. The configuration
// lock taken before the read keeps them from typing.
#[tokio::test(flavor = "multi_thread")]
async fn panos_a_rollback_holds_the_configuration_lock_while_it_replaces_the_candidate() {
    let lab = lab_as(FakeKind::PanOs).await;
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(comment_on_spare("LAB-PORT"), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    lab.dev
        .panos_typed_on("load config from", OTHER_ADMIN, OTHERS);
    let mark = lab.dev.asked().len();
    let back = lab.rollback(&c.id, 0).await;
    let asked = lab.asked_since(mark);
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RolledBack,
        "{} {asked:?}",
        back.targets[0].message
    );
    assert_eq!(lab.dev.running(), before);
    let kept = lab
        .dev
        .candidate_pending()
        .contains(&(OTHER_ADMIN.to_string(), OTHERS.to_string()));
    let refused = lab
        .dev
        .panos_refused_typing()
        .contains(&(OTHER_ADMIN.to_string(), OTHERS.to_string()));
    assert!(kept || refused, "the other administrator's line was discarded by the load without anyone being told: {asked:?}");
    let lock = asked
        .iter()
        .position(|a| a.starts_with("request config-lock add"))
        .unwrap_or_else(|| panic!("{asked:?}"));
    let read = asked
        .iter()
        .position(|a| a == "run show config list admins")
        .unwrap_or_else(|| panic!("{asked:?}"));
    let load = asked
        .iter()
        .position(|a| a.starts_with("load config from"))
        .unwrap_or_else(|| panic!("{asked:?}"));
    assert!(lock < read && read < load, "{asked:?}");
    assert_eq!(lab.dev.locks(), (None, None), "both locks are given back");
}

// `revert config partial admin` is in the CLI from 10.0 on. On a 9.x
// release a revert limited to this login is not there, so the push works
// as on a release without a partial commit: the configuration lock, nothing
// typed while anyone has pending changes, and the whole candidate reverted
// when a line is refused, which then holds only this login's lines.
#[tokio::test(flavor = "multi_thread")]
async fn panos_before_10_a_refused_line_is_reverted_without_the_partial_revert() {
    let lab = lab_as(FakeKind::PanOs).await;
    lab.dev.panos_release("9.1.0");
    lab.dev.refuse("LAB-BAD");
    let before = lab.dev.running();
    let args = json!({ "target": "SW1", "commands": ["set network interface ethernet ethernet1/2 comment LAB-PORT", "set network interface ethernet ethernet1/1 comment LAB-BAD"], "reason": "two labels" });
    let (_, c) = lab.propose_and(args, all).await;
    let t = &c.targets[0];
    let asked = lab.dev.asked();
    assert_eq!(
        t.status,
        TargetStatus::PushFailed,
        "{} {asked:?}",
        t.message
    );
    assert!(
        lab.dev.candidate_pending().is_empty(),
        "the typed line is not left in the candidate: {:?}",
        lab.dev.candidate_pending()
    );
    assert_eq!(lab.dev.running(), before);
    assert!(!asked.iter().any(|a| a.starts_with("revert config partial") || a.starts_with("request commit-lock")), "{asked:?}");
    assert!(
        asked
            .iter()
            .any(|a| a.starts_with("request config-lock add"))
            && asked.iter().any(|a| a == "revert config"),
        "{asked:?}"
    );
    assert_eq!(lab.dev.locks(), (None, None));

    // And another administrator's pending changes stop it before anything
    // is typed, since a whole revert or commit would take theirs too.
    let lab = lab_as(FakeKind::PanOs).await;
    lab.dev.panos_release("9.1.0");
    lab.dev.pending_elsewhere(OTHER_ADMIN, &[OTHERS]);
    let (_, c) = lab.propose_and(comment_on_spare("LAB-PORT"), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::PushFailed,
        "{}",
        c.targets[0].message
    );
    assert_eq!(lab.dev.candidate_pending(), others_pending());
    assert!(writes(&lab.dev.asked()).is_empty(), "{:?}", lab.dev.asked());
}

// A commit whose answer never comes may still be running on the device and
// commit the change after Corelens stopped waiting. Nothing is reverted
// into a session whose commit job may still be running, and the record does
// not say that nothing was committed.
#[tokio::test(flavor = "multi_thread")]
async fn panos_a_commit_without_an_answer_is_not_recorded_as_nothing_committed() {
    let lab = lab_as(FakeKind::PanOs).await;
    lab.dev.drop_unanswered("commit partial admin");
    let (_, c) = lab.propose_and(comment_on_spare("LAB-PORT"), all).await;
    let t = &c.targets[0];
    let asked = lab.dev.asked();
    assert!(
        lab.running_text().contains("comment LAB-PORT"),
        "the fake committed it"
    );
    assert_eq!(
        t.status,
        TargetStatus::RollbackFailed,
        "{} {asked:?}",
        t.message
    );
    assert!(
        !t.message.to_lowercase().contains("nothing was committed")
            && !t.message.contains("nothing was left changed"),
        "{}",
        t.message
    );
    assert!(t.message.contains("may"), "{}", t.message);
    let commit = asked
        .iter()
        .position(|a| a == "commit partial admin reader")
        .unwrap_or_else(|| panic!("{asked:?}"));
    assert!(
        !asked[commit..].iter().any(|a| a.starts_with("revert")),
        "{asked:?}"
    );
}

// A saved file another administrator loaded names nobody in the list of
// whose changes are pending: a load, a whole commit or a whole revert of
// ours would lose or commit theirs, so nothing is typed and nothing loaded.
#[tokio::test(flavor = "multi_thread")]
async fn panos_a_file_another_administrator_loaded_is_neither_lost_nor_committed() {
    for release in ["10.2.4", "9.1.0"] {
        let lab = lab_as(FakeKind::PanOs).await;
        lab.dev.panos_release(release);
        let (_, c) = lab.propose_and(comment_on_spare("LAB-PORT"), all).await;
        assert_eq!(
            c.targets[0].status,
            TargetStatus::Verified,
            "{release}: {}",
            c.targets[0].message
        );
        lab.dev.loaded_elsewhere(OTHER_ADMIN, OTHERS);
        let (running, theirs) = (lab.dev.running(), lab.dev.candidate_pending());
        let mark = lab.dev.asked().len();
        let back = lab.rollback(&c.id, 0).await;
        let asked = lab.asked_since(mark);
        assert_eq!(
            back.targets[0].status,
            TargetStatus::RollbackFailed,
            "{release}: {asked:?}"
        );
        let (_, pushed) = lab.propose_and(comment_on_spare("LAB-TWO"), all).await;
        assert_ne!(pushed.targets[0].status, TargetStatus::Verified);
        assert!(
            !asked.iter().any(|a| a.starts_with("load ")
                || a.starts_with("commit")
                || a.starts_with("revert ")),
            "{release}: {asked:?}"
        );
        assert_eq!(lab.dev.running(), running, "{release}");
        assert_eq!(lab.dev.candidate_pending(), theirs, "{release}");
        assert_eq!(lab.dev.locks(), (None, None), "{release}");
    }
}
