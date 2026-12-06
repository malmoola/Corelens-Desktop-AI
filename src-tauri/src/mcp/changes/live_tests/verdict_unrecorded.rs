//! The readings a change is judged by and the verdict that lets it be
//! confirmed are written to the ledger, or the change goes no further: a
//! baseline that cannot be recorded stops it before anything is written,
//! and a check or a verdict that cannot be recorded leaves it unconfirmed,
//! for the device's timer to put back.

use super::*;

fn refuse_ledger(lab: &Lab, kind: &str) {
    lab.state.db.lock().unwrap().execute_batch(&format!("CREATE TRIGGER fixture_ledger_refuses_verdict BEFORE INSERT ON ledger WHEN NEW.kind = '{kind}' BEGIN SELECT RAISE(ABORT, 'fixture: no verdict'); END;")).unwrap();
}

// The comparison's record could not be appended, which was only logged, and
// `configure confirm` made the change permanent with no verdict recorded.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_whose_checks_or_verdict_cannot_be_recorded_is_not_confirmed() {
    for kind in ["change.compared", "change.check"] {
        let lab = lab_as(FakeKind::IosWithArchive).await;
        let (_, c) = lab
            .propose_and(description_on_spare(), |c| {
                refuse_ledger(&lab, kind);
                all(c)
            })
            .await;
        let t = &c.targets[0];
        assert_eq!(
            t.status,
            TargetStatus::DeviceRollingBack,
            "{kind}: {}",
            t.message
        );
        assert!(
            t.message.contains("fixture: no verdict"),
            "{kind}: {}",
            t.message
        );
        assert!(lab.dev.unconfirmed(), "{kind}: nothing confirmed it");
        assert!(
            !lab.dev.asked().iter().any(|a| a == "configure confirm"),
            "{kind}: {:?}",
            lab.dev.asked()
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_whose_baseline_cannot_be_recorded_is_not_pushed() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    let before = lab.dev.running();
    let (_, c) = lab
        .propose_and(description_on_spare(), |c| {
            refuse_ledger(&lab, "change.baseline");
            all(c)
        })
        .await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::PushFailed, "{}", t.message);
    assert!(
        t.message.starts_with("Nothing was changed") && t.message.contains("fixture: no verdict"),
        "{}",
        t.message
    );
    assert!(
        !lab.dev
            .asked()
            .iter()
            .any(|a| a.starts_with("configure") || a.starts_with("copy")),
        "{:?}",
        lab.dev.asked()
    );
    assert_eq!(lab.dev.running(), before);
}
