//! A keep is confirmed only while there is time left before the device's
//! own deadline, as a change's confirm is: a commit or a confirm that
//! could arrive after the device has begun to roll back is never sent.

use super::*;

// Approved in its last seconds, the keep logged in and read the timer's
// status, which on Junos is given in whole minutes, and committed: had the
// device rolled back in the meantime, the commit kept nothing and the
// record said the change was kept.
#[tokio::test(flavor = "multi_thread")]
async fn a_keep_too_close_to_the_devices_deadline_is_not_confirmed() {
    for (kind, args) in [
        (FakeKind::Junos, junos_label_failing_verification()),
        (FakeKind::IosWithArchive, {
            let mut a = description_on_spare();
            a["verify_commands"] = json!(["show interfaces bogus"]);
            a
        }),
    ] {
        let lab = lab_as(kind).await;
        let (_, c) = lab.propose_and(args, all).await;
        assert_eq!(
            c.targets[0].status,
            TargetStatus::DeviceRollingBack,
            "{kind:?}: {}",
            c.targets[0].message
        );
        let keep = lab.proposed(&c.id, 0, Kind::Keep).remove(0);
        // The time has gone by: the device's deadline is twenty seconds
        // away when the keep is carried out.
        {
            let conn = lab.state.db.lock().unwrap();
            let mut parent = store::get(&conn, &c.id).unwrap().unwrap();
            parent.targets[0].confirm_by_ms = Some(now_ms() + 20_000);
            store::put(&conn, &parent).unwrap();
        }
        let mark = lab.dev.asked().len();
        let done = lab
            .settle(&keep.id, |k| (vec![0], vec![k.targets[0].device.clone()]))
            .await;
        let asked = lab.asked_since(mark);
        assert!(
            !asked
                .iter()
                .any(|a| a == "commit" || a.starts_with("configure")),
            "{kind:?}: {asked:?}"
        );
        assert!(lab.dev.unconfirmed(), "{kind:?}");
        let t = &done.targets[0];
        assert_eq!(
            t.status,
            TargetStatus::KeepFailed,
            "{kind:?}: {}",
            t.message
        );
        assert!(t.message.contains("deadline"), "{kind:?}: {}", t.message);
        assert_eq!(
            lab.stored(&c.id).targets[0].status,
            TargetStatus::DeviceRollingBack,
            "{kind:?}"
        );
    }
}
