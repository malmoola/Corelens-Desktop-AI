//! The ledger signed at a change's decision and at its final state, with
//! the key the vault opened.

use super::*;
use crate::mcp::{ledger, ledger_sign};

#[tokio::test(flavor = "multi_thread")]
async fn an_approved_change_is_signed_at_its_decision_and_its_final_state() {
    let lab = lab().await;
    let (outcome, c) = lab.propose_and(description_on_spare(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        outcome.text
    );
    let conn = lab.state.db.lock().unwrap();
    let chain = ledger::project_chain("p1");
    let pinned = vec![ledger_sign::current_fingerprint(&conn)
        .unwrap()
        .expect("the key was made with the open vault")];
    let v = ledger_sign::verify(&conn, &chain, &pinned).unwrap();
    assert!(v.ok(), "{v:?}");
    let reasons: Vec<String> = conn
        .prepare("SELECT reason FROM ledger_checkpoint WHERE chain = ?1 ORDER BY id")
        .unwrap()
        .query_map([&chain], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(reasons, ["decision", "final state"], "{reasons:?}");
    // The decision's checkpoint signs the decision itself, before the push.
    let decided: i64 = conn
        .query_row(
            "SELECT seq FROM ledger WHERE chain = ?1 AND kind = 'change.decision'",
            [&chain],
            |r| r.get(0),
        )
        .unwrap();
    let first: i64 = conn
        .query_row(
            "SELECT head_seq FROM ledger_checkpoint WHERE chain = ?1 ORDER BY id LIMIT 1",
            [&chain],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(first, decided);
}

/// The project's chain is signed to its last record, and that record is
/// `kind`: where the device ended is covered by a final state's checkpoint.
fn signed_to_its_end(lab: &Lab, kind: &str) {
    let conn = lab.state.db.lock().unwrap();
    let chain = ledger::project_chain("p1");
    let last: String = conn
        .query_row(
            "SELECT kind FROM ledger WHERE chain = ?1 ORDER BY seq DESC LIMIT 1",
            [&chain],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(last, kind);
    let pinned = vec![ledger_sign::current_fingerprint(&conn)
        .unwrap()
        .expect("a key")];
    let v = ledger_sign::verify(&conn, &chain, &pinned).unwrap();
    assert!(v.ok(), "{v:?}");
    assert_eq!(
        (v.unsigned_after, v.last_signed.map(|l| l.reason)),
        (0, Some("final state".to_string())),
        "{kind} is signed"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rollback_is_signed_at_the_devices_final_state() {
    let lab = lab().await;
    let mut args = description_on_spare();
    args["verify_commands"] = json!(["show interfaces bogus"]);
    let (_, c) = lab.propose_and(args, all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::VerifyFailed,
        "{}",
        c.targets[0].message
    );
    let back = lab.rollback(&c.id, 0).await;
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        back.targets[0].message
    );
    // A rollback is a proposal of its own, and ends as a change does.
    signed_to_its_end(&lab, "change.finished");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_read_back_after_the_timer_is_signed_at_the_devices_final_state() {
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
    lab.dev.expire_confirm();
    let after = lab.read_back(&c.id, 0).await;
    assert_eq!(
        after.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        after.targets[0].message
    );
    signed_to_its_end(&lab, "change.read_back");
}
