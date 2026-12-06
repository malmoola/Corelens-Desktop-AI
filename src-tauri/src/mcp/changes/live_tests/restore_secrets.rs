//! A device's preview of a restore marks each line it lists with `+` or
//! `-` in front of it, where the rules that know a secret by the keyword
//! starting its line did not look. What it showed of a secret reached the
//! record, the ledger, the message of a rollback held by it and the
//! rollback proposed again.

use super::*;

const OTHER_COMMUNITY: &str = "FIXTURE-OTHER-COMMUNITY";

fn every_ledger_body(lab: &Lab) -> String {
    let conn = lab.state.db.lock().unwrap();
    let mut stmt = conn.prepare("SELECT body FROM ledger_body").unwrap();
    let rows = stmt.query_map([], |r| r.get::<_, String>(0)).unwrap();
    rows.map(Result::unwrap).collect::<Vec<_>>().join("\n")
}

fn every_record(lab: &Lab) -> String {
    store::list(&lab.state.db.lock().unwrap(), None, 1000)
        .unwrap()
        .iter()
        .map(|c| serde_json::to_string(c).unwrap())
        .collect::<Vec<_>>()
        .join("\n")
}

fn failing_on_spare() -> Value {
    let mut args = description_on_spare();
    args["verify_commands"] = json!(["show interfaces bogus"]);
    args
}

// Read in the run that made the change: the preview's reply is kept in
// the rollback's transcript and in the ledger.
#[tokio::test(flavor = "multi_thread")]
async fn a_secret_in_a_restore_preview_reaches_no_record() {
    let lab = lab().await;
    let (_, c) = lab.propose_and(failing_on_spare(), all).await;
    let p = lab.proposed(&c.id, 0, Kind::Rollback).remove(0);
    lab.dev
        .edit_running(&format!("snmp-server community {OTHER_COMMUNITY} RO"));
    let stopped = lab
        .settle(&p.id, |w| (vec![0], vec![w.targets[0].device.clone()]))
        .await;
    assert_eq!(
        stopped.targets[0].status,
        TargetStatus::RollbackFailed,
        "{}",
        stopped.targets[0].message
    );
    assert!(
        stopped.targets[0]
            .rollback
            .iter()
            .any(|e| e.command.starts_with("show archive config differences")),
        "{:?}",
        stopped.targets[0].rollback
    );
    for (what, text) in [
        ("the record", every_record(&lab)),
        ("the ledger", every_ledger_body(&lab)),
    ] {
        assert!(
            !text.contains(OTHER_COMMUNITY),
            "{what} holds the community: {text}"
        );
    }
}

// After a restart, what was read in that run is gone, and the preview is
// compared through the gate: what it showed became the held message and
// the rollback proposed again.
#[tokio::test(flavor = "multi_thread")]
async fn after_a_restart_a_secret_in_a_restore_preview_reaches_no_message_and_no_proposal() {
    let lab = lab().await;
    let (_, c) = lab.propose_and(failing_on_spare(), all).await;
    lab.dev
        .edit_running(&format!("snmp-server community {OTHER_COMMUNITY} RO"));
    let back = lab.rollback_after_a_restart(&c.id, 0).await.unwrap();
    let t = &back.targets[0];
    assert_eq!(t.status, TargetStatus::RollbackFailed, "{}", t.message);
    assert!(
        t.message.contains("snmp-server community"),
        "the line is named, without its value: {}",
        t.message
    );
    assert!(!t.message.contains(OTHER_COMMUNITY), "{}", t.message);
    let again = lab.proposed(&c.id, 0, Kind::Rollback).remove(0);
    assert!(
        again.targets[0]
            .also_undoes
            .iter()
            .any(|d| d.text.contains("snmp-server community")),
        "{:?}",
        again.targets[0].also_undoes
    );
    for (what, text) in [
        ("the record", every_record(&lab)),
        ("the ledger", every_ledger_body(&lab)),
    ] {
        assert!(
            !text.contains(OTHER_COMMUNITY),
            "{what} holds the community: {text}"
        );
    }
}
