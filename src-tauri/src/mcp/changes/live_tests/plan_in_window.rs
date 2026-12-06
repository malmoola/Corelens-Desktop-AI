//! Plan rollback in the window: a rollback is planned only from the
//! project the change was made in, reads and sends nothing, and says what
//! the device is asked first before a whole configuration is restored.

use super::*;

fn rollback_count(lab: &Lab) -> usize {
    store::list(&lab.state.db.lock().unwrap(), None, 1000)
        .unwrap()
        .into_iter()
        .filter(|c| c.kind == Kind::Rollback)
        .count()
}

// The window plans a rollback only of a change in the open project, as it
// decides only those: with another project open, nothing is planned.
#[tokio::test(flavor = "multi_thread")]
async fn a_rollback_is_planned_only_from_the_project_the_change_was_made_in() {
    let lab = lab().await;
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    assert_eq!(
        rollback_count(&lab),
        0,
        "a verified change raises no rollback by itself"
    );
    let mark = lab.dev.asked().len();
    *lab.state.open_project.lock().unwrap() = Some("another-project".into());
    let refused = lab.plan_rollback_result(&c.id, 0).unwrap_err();
    assert!(
        refused.contains("other than the one that is open"),
        "{refused}"
    );
    assert_eq!(rollback_count(&lab), 0, "nothing was planned");
    *lab.state.open_project.lock().unwrap() = None;
    assert!(
        lab.plan_rollback_result(&c.id, 0).is_err(),
        "nor with no project open"
    );
    assert_eq!(rollback_count(&lab), 0);
    assert!(lab.plan_rollback_result("no-such-change", 0).is_err());
    assert_eq!(lab.dev.asked().len(), mark, "nothing was read or sent");
}

// Planned from the window, the rollback is the engineer's proposal, naming
// its one mechanism and the preview the device is asked first. Planning it
// reaches no device; approved, the preview's reply is in its record under
// that command, read before the restore.
#[tokio::test(flavor = "multi_thread")]
async fn a_rollback_planned_in_the_window_names_its_preview_and_records_its_reply() {
    let lab = lab().await;
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    let mark = lab.dev.asked().len();
    let p = lab.plan_rollback(&c.id, 0);
    assert_eq!(
        lab.dev.asked().len(),
        mark,
        "planning reads and sends nothing"
    );
    assert_eq!(
        (p.kind, p.status, p.source.as_str()),
        (Kind::Rollback, ChangeStatus::Pending, "operator")
    );
    assert!(p.proposer.contains("Plan rollback"), "{}", p.proposer);
    assert_eq!(
        p.parent.as_ref().map(|x| (x.id.as_str(), x.seq)),
        Some((c.id.as_str(), 0))
    );
    let t = &p.targets[0];
    assert_eq!(t.mechanism, Some(rollback::Mechanism::DeviceCopy));
    let preview = t
        .preview
        .clone()
        .expect("a whole-configuration restore names its preview");
    assert!(
        preview.starts_with("show archive config differences flash:corelens-")
            && preview.ends_with(" system:running-config"),
        "{preview}"
    );
    // Asked again while it waits, the same proposal comes back.
    assert_eq!(lab.plan_rollback(&c.id, 0).id, p.id);
    let done = lab
        .settle(&p.id, |w| (vec![0], vec![w.targets[0].device.clone()]))
        .await;
    assert_eq!(
        done.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        done.targets[0].message
    );
    assert_eq!(lab.dev.running(), before);
    let rt = &done.targets[0];
    let read = rt
        .rollback
        .iter()
        .position(|e| e.command == preview)
        .expect("the preview's reply is recorded");
    let restored = rt
        .rollback
        .iter()
        .position(|e| e.command.starts_with("configure replace"))
        .expect("then the restore");
    assert!(
        read < restored,
        "{:?}",
        rt.rollback.iter().map(|e| &e.command).collect::<Vec<_>>()
    );
}

// Reverse lines restore nothing whole, so they name no preview.
#[tokio::test(flavor = "multi_thread")]
async fn reverse_lines_name_no_preview() {
    let lab = lab().await;
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    lab.without_a_copy(&c);
    let p = lab.plan_rollback(&c.id, 0);
    assert_eq!(
        p.targets[0].mechanism,
        Some(rollback::Mechanism::ReverseLines)
    );
    assert_eq!(p.targets[0].preview, None);
}
