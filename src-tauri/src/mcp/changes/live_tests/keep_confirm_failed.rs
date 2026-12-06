//! A keep whose confirm fails records what the device holds afterwards, as
//! a change's own confirm that fails does: the timer and the running
//! configuration are read in the same session and nothing else is sent.

use super::*;

/// A change on an IOS switch with an archive path whose checks fail, held
/// on the device's timer, and the keep Corelens proposed for it.
async fn held_with_keep(lab: &Lab) -> (Change, Change) {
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
    (c, keep)
}

// A keep whose confirm the device refused said the device "rolls back by
// itself when its timer runs out" without reading anything: the timer may
// already have run out, or still wait. It is read and recorded instead.
#[tokio::test(flavor = "multi_thread")]
async fn a_keep_whose_confirm_fails_records_what_the_timer_read_says() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    let (c, keep) = held_with_keep(&lab).await;
    lab.dev.refuse("configure confirm");
    let mark = lab.dev.asked().len();
    let done = lab
        .settle(&keep.id, |k| (vec![0], vec![k.targets[0].device.clone()]))
        .await;
    let asked = lab.asked_since(mark);
    let confirm = asked
        .iter()
        .position(|a| a == "configure confirm")
        .expect("the confirm was sent");
    assert!(
        asked[confirm + 1..]
            .iter()
            .any(|a| a == "show archive config rollback timer"),
        "the timer is read after the confirm failed: {asked:?}"
    );
    assert!(
        asked[confirm + 1..]
            .iter()
            .all(|a| !a.starts_with("configure") && a != "write memory"),
        "only reads follow: {asked:?}"
    );
    let t = &done.targets[0];
    assert_eq!(t.status, TargetStatus::KeepFailed, "{}", t.message);
    assert!(
        !t.message
            .contains("rolls back by itself when its timer runs out, and Corelens reads it then"),
        "unread: {}",
        t.message
    );
    assert!(
        t.message.contains("Confirming failed")
            && t.message.contains("show archive config rollback timer")
            && t.message.contains("Timer type"),
        "{}",
        t.message
    );
    assert!(lab.dev.unconfirmed(), "the device's timer still waits");
    let parent = lab.stored(&c.id);
    assert_eq!(
        parent.targets[0].status,
        TargetStatus::DeviceRollingBack,
        "{}",
        parent.targets[0].message
    );
    assert!(parent.targets[0].confirm_by_ms.is_some());
}

// The device's timer ran out while the keep's confirm was on its way: the
// device put the configuration from before back by itself, and the record
// says so from what was read, for the keep and for the change it was for.
#[tokio::test(flavor = "multi_thread")]
async fn a_keep_whose_confirm_fails_as_the_timer_runs_out_records_the_device_rolled_back() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    let before = lab.dev.running();
    let (c, keep) = held_with_keep(&lab).await;
    lab.dev.refuse("configure confirm");
    // The refusal is made as the confirm arrives and held back; meanwhile
    // the device's timer runs out.
    lab.dev.hold("configure confirm");
    let expire = async {
        let waited = tokio::time::timeout(
            Duration::from_secs(120),
            crate::test_wait::until(|| (lab.dev.held("configure confirm") > 0).then_some(())),
        )
        .await;
        waited.expect("the keep never sent its confirm");
        lab.dev.expire_confirm();
        lab.dev.unhold("configure confirm");
    };
    let (done, ()) = tokio::join!(
        lab.settle(&keep.id, |k| (vec![0], vec![k.targets[0].device.clone()])),
        expire
    );
    assert_eq!(lab.dev.running(), before, "the device put itself back");
    let t = &done.targets[0];
    assert_eq!(t.status, TargetStatus::KeepFailed, "{}", t.message);
    assert!(
        t.message.contains("Rolled back by the device")
            && t.message.contains("No Rollback Confirmed Change pending"),
        "{}",
        t.message
    );
    let parent = lab.stored(&c.id);
    let p = &parent.targets[0];
    assert_eq!(p.status, TargetStatus::RolledBack, "{}", p.message);
    assert!(p.confirm_by_ms.is_none());
    assert!(
        p.message.contains("Rolled back by the device"),
        "{}",
        p.message
    );
}
