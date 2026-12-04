//! The ledger signed at a change's decision and at its final state, with
//! the key the vault opened.

use super::*;
use crate::mcp::{ledger, ledger_sign};

#[tokio::test(flavor = "multi_thread")]
async fn an_approved_change_is_signed_at_its_decision_and_its_final_state() {
    let lab = lab().await;
    let (outcome, c) = lab.propose_and(description_on_spare(), all).await;
    assert_eq!(c.targets[0].status, TargetStatus::Verified, "{}", outcome.text);
    let conn = lab.state.db.lock().unwrap();
    let chain = ledger::project_chain("p1");
    let pinned = vec![ledger_sign::current_fingerprint(&conn).unwrap().expect("the key was made with the open vault")];
    let v = ledger_sign::verify(&conn, &chain, &pinned).unwrap();
    assert!(v.ok(), "{v:?}");
    let reasons: Vec<String> = conn.prepare("SELECT reason FROM ledger_checkpoint WHERE chain = ?1 ORDER BY id").unwrap().query_map([&chain], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(reasons, ["decision", "final state"], "{reasons:?}");
    // The decision's checkpoint signs the decision itself, before the push.
    let decided: i64 = conn.query_row("SELECT seq FROM ledger WHERE chain = ?1 AND kind = 'change.decision'", [&chain], |r| r.get(0)).unwrap();
    let first: i64 = conn.query_row("SELECT head_seq FROM ledger_checkpoint WHERE chain = ?1 ORDER BY id LIMIT 1", [&chain], |r| r.get(0)).unwrap();
    assert_eq!(first, decided);
}
