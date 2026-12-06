//! A project is deleted only once nothing of its changes is still open: a
//! proposal waiting for its decision, a change under way, or a device
//! waiting on its timer. Its records are erased with it, and nothing that
//! was still waiting writes them again.

use super::*;

/// A data folder of the test's own: deleting a project removes its folder
/// there.
fn data() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("corelens-delete-open-{}", new_id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn rows_of(lab: &Lab, project: &str) -> i64 {
    lab.state
        .db
        .lock()
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM config_changes WHERE project_id = ?1",
            [project],
            |r| r.get(0),
        )
        .unwrap()
}

// A rollback proposed after a failed check waits for its decision while
// the project is deleted. When it ended, its record and the change it is
// about were written back under the deleted project, and the ledger's
// erased chain took a new record.
#[tokio::test(flavor = "multi_thread")]
async fn a_project_with_a_proposal_waiting_is_not_deleted() {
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
    let p = lab.proposed(&c.id, 0, Kind::Rollback).remove(0);
    // Deleted while the rollback waits, then denied.
    let refused = std::sync::Mutex::new(None);
    let denied = lab
        .settle(&p.id, |_| {
            *refused.lock().unwrap() = Some(crate::commands::delete_project_in(
                &lab.state,
                &data(),
                "p1",
            ));
            (Vec::new(), Vec::new())
        })
        .await;
    assert_eq!(denied.status, ChangeStatus::Denied);
    let gone = db::load_project(&lab.state.db.lock().unwrap(), "p1")
        .unwrap()
        .is_none();
    assert!(
        !(gone && rows_of(&lab, "p1") > 0),
        "the deleted project's records were written again"
    );
    let why = refused
        .lock()
        .unwrap()
        .take()
        .unwrap()
        .expect_err("refused while the rollback waits");
    assert!(why.contains(&p.id), "{why}");
    assert!(
        !gone && rows_of(&lab, "p1") > 0,
        "the project and its records are where they were"
    );
    // Once nothing waits, it is deleted, and its records with it.
    crate::commands::delete_project_in(&lab.state, &data(), "p1").unwrap();
    assert_eq!(rows_of(&lab, "p1"), 0);
}

// A device waiting on its confirm timer is held by the record of its
// change; deleted with the project, the record no longer held it.
#[tokio::test(flavor = "multi_thread")]
async fn a_project_with_a_device_waiting_on_its_timer_is_not_deleted() {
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
    // The rollback and the keep proposed beside it are denied: only the
    // device's timer is left.
    for k in [Kind::Rollback, Kind::Keep] {
        let p = lab.proposed(&c.id, 0, k).remove(0);
        lab.settle(&p.id, |_| (Vec::new(), Vec::new())).await;
    }
    let why = crate::commands::delete_project_in(&lab.state, &data(), "p1")
        .expect_err("refused while the device waits");
    assert!(why.contains(&c.id), "{why}");
    assert!(rows_of(&lab, "p1") > 0);
}
