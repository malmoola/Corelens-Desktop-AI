//! The checks before and after a push, on the fake device: a change is
//! confirmed only when every planned check was read both times, compared
//! fact by fact, and only the facts of what it touched moved. Anything else
//! holds it: on a device with a revert timer nothing confirms it and the
//! device puts itself back at its deadline; on one without, it stays on the
//! device until the engineer rolls it back.

use super::*;

/// The spare port's description, with the device shutting its uplink too
/// as the line is typed: the plan expects Gi1/0/24's facts to move, not the
/// uplink's.
fn label_that_takes_the_uplink_down(lab: &Lab) -> Value {
    lab.dev.knock_on(
        "description lab-port",
        &["interface GigabitEthernet1/0/1", " shutdown"],
    );
    description_on_spare()
}

fn checks_of(t: &Target) -> &checks::Checks {
    t.checks
        .as_ref()
        .unwrap_or_else(|| panic!("no checks: {}", t.message))
}

fn regressed(t: &Target) -> Vec<&checks::Moved> {
    checks_of(t)
        .rows
        .iter()
        .flat_map(|r| r.moved.iter())
        .filter(|m| !m.expected)
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_clean_change_is_compared_before_and_after_and_confirmed() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    let (outcome, c) = lab.propose_and(description_on_spare(), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::Verified, "{}", outcome.text);
    // Planned at proposal, with no collection run: the commands every IOS
    // device answers, and the dialog's note says so.
    let plan = t.check_plan.as_ref().unwrap();
    assert_eq!(plan.gates, checks::Gates::NoRun);
    assert!(plan.note.contains("no collection run"), "{}", plan.note);
    let commands: Vec<&str> = plan.steps.iter().map(|s| s.command.as_str()).collect();
    assert!(
        commands.contains(&"show interfaces description")
            && commands.contains(&"show cdp neighbors detail")
            && commands.contains(&"show interfaces status"),
        "{commands:?}"
    );
    let c = checks_of(t);
    assert_eq!(
        (c.verdict, c.regressions, c.not_compared),
        (checks::Verdict::Clean, 0, 0),
        "{c:#?}"
    );
    // The description moved on Gi1/0/24, and only there; it was expected.
    let moved: Vec<&checks::Moved> = c.rows.iter().flat_map(|r| r.moved.iter()).collect();
    assert!(
        !moved.is_empty() && moved.iter().all(|m| m.expected && m.key.contains("1/0/24")),
        "{moved:#?}"
    );
    // Each row cites its device, its command and when each reply arrived.
    for r in &c.rows {
        let (b, a) = (r.before.as_ref().unwrap(), r.after.as_ref().unwrap());
        assert!(
            r.device == "SW1"
                && r.address == "127.0.0.1"
                && b.clock == "computed"
                && b.ran_ms <= a.ran_ms,
            "{r:?}"
        );
    }
    // Read after approval: the baseline before the flash copy, the
    // post-checks after the push, and the confirm after both.
    let asked = lab.dev.asked();
    let first = asked
        .iter()
        .position(|a| a == "show cdp neighbors detail")
        .unwrap();
    let last = asked
        .iter()
        .rposition(|a| a == "show cdp neighbors detail")
        .unwrap();
    let copy = asked
        .iter()
        .position(|a| a.starts_with("copy running-config flash:corelens-"))
        .unwrap();
    let end = asked.iter().position(|a| a == "end").unwrap();
    let confirm = asked
        .iter()
        .position(|a| a == "configure confirm")
        .expect("confirmed");
    assert!(first < copy && end < last && last < confirm, "{asked:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn on_a_timer_a_regression_holds_the_change_unconfirmed_and_the_device_reverts_at_its_deadline(
) {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    let before = lab.dev.running();
    let args = label_that_takes_the_uplink_down(&lab);
    let (_, c) = lab.propose_and(args, all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::DeviceRollingBack, "{}", t.message);
    assert!(
        t.message.starts_with("Held, not confirmed") && t.message.contains("not expected to move"),
        "{}",
        t.message
    );
    // The uplink went down and its neighbour was lost: regressions, listed first.
    let r = regressed(t);
    assert!(
        r.iter()
            .any(|m| m.table == "interface" && m.key.contains("1/0/1"))
            && r.iter()
                .any(|m| m.table == "neighbor" && m.change == "lost"),
        "{r:#?}"
    );
    let row = checks_of(t)
        .rows
        .iter()
        .find(|r| r.regressions() > 0)
        .unwrap();
    assert!(!row.moved[0].expected, "regressions first: {row:?}");
    assert!(
        !lab.dev.asked().iter().any(|a| a == "configure confirm"),
        "nothing confirmed it"
    );
    assert!(lab.dev.unconfirmed());
    // Its deadline, frozen at proposal, passes: the device puts itself
    // back, and Corelens reads it and records what it read.
    let minutes = t.timer.as_ref().expect("a timer sized at proposal").minutes;
    lab.dev
        .advance(Duration::from_secs(u64::from(minutes + 1) * 60));
    let read = lab.read_back(&c.id, 0).await;
    assert_eq!(
        read.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        read.targets[0].message
    );
    assert!(!read.targets[0].read_back.is_empty());
    assert_eq!(lab.dev.running(), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_timer_a_regression_is_held_and_the_change_stays_until_the_engineer_rolls_it_back(
) {
    let lab = lab().await;
    let before = lab.dev.running();
    let args = label_that_takes_the_uplink_down(&lab);
    let (_, c) = lab.propose_and(args, all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::VerifyFailed, "{}", t.message);
    assert!(
        t.message.starts_with("Held:") && t.message.contains("Rollback proposed: change"),
        "{}",
        t.message
    );
    assert!(!regressed(t).is_empty());
    // Nothing was undone that nobody approved.
    let running = lab.running_text();
    assert!(running.contains("description LAB-PORT") && running.contains("interface GigabitEthernet1/0/1\n description uplink to RTR1\n switchport mode trunk\n shutdown"), "{running}");
    assert!(
        !lab.dev
            .asked()
            .iter()
            .any(|a| a.starts_with("configure replace") || a.starts_with("configure revert")),
        "{:?}",
        lab.dev.asked()
    );
    // The rollback proposed beside it, approved, puts it back.
    let back = lab.rollback(&c.id, 0).await;
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        back.targets[0].message
    );
    assert_eq!(lab.dev.running(), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plan_with_a_check_read_only_as_text_is_held_not_confirmed() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    lab.dev
        .answer("show clock", "*14:30:00.000 UTC Thu Dec 3 2026\n");
    let mut args = description_on_spare();
    args["verify_commands"] = json!(["show clock"]);
    let (_, c) = lab.propose_and(args, all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::DeviceRollingBack, "{}", t.message);
    let c = checks_of(t);
    assert_eq!(
        (c.verdict, c.regressions, c.not_compared),
        (checks::Verdict::Incomplete, 0, 1)
    );
    let clock = c.rows.iter().find(|r| r.command == "show clock").unwrap();
    assert_eq!(clock.compared, checks::Compared::Text);
    assert!(
        clock.before.as_ref().unwrap().output.contains("14:30")
            && clock.after.as_ref().unwrap().output.contains("14:30"),
        "shown before and after: {clock:?}"
    );
    assert!(
        t.verification
            .iter()
            .any(|v| v.command == "show clock" && !v.ok && v.output.contains("not compared")),
        "{:?}",
        t.verification
    );
    assert!(!lab.dev.asked().iter().any(|a| a == "configure confirm"));
}

// With no collection run to say which commands the device answers, each
// planned check is asked once at proposal: one the device refuses is left
// out of the plan then, saying why, and is never read before or after the
// push, so it does not hold a change it could never have confirmed.
#[tokio::test(flavor = "multi_thread")]
async fn a_check_the_device_refuses_at_proposal_is_left_out_before_approval() {
    let lab = lab().await;
    lab.dev.refuse("show lldp neighbors detail");
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::Verified, "{}", t.message);
    let plan = t.check_plan.as_ref().unwrap();
    assert!(
        !plan
            .steps
            .iter()
            .any(|s| s.command == "show lldp neighbors detail"),
        "{plan:?}"
    );
    let left = plan
        .left_out
        .iter()
        .find(|l| l.command == "show lldp neighbors detail")
        .unwrap_or_else(|| panic!("{:?}", plan.left_out));
    assert!(
        left.why
            .contains("did not take it when the change was proposed"),
        "{}",
        left.why
    );
    let c = checks_of(t);
    assert_eq!(
        (c.verdict, c.regressions, c.not_compared),
        (checks::Verdict::Clean, 0, 0),
        "{c:#?}"
    );
    assert_eq!(
        lab.dev
            .asked()
            .iter()
            .filter(|a| *a == "show lldp neighbors detail")
            .count(),
        1,
        "asked at proposal only: {:?}",
        lab.dev.asked()
    );
}

// A check the device answered at proposal and refuses from then on is
// planned, not compared, and holds the change.
#[tokio::test(flavor = "multi_thread")]
async fn a_check_the_device_refuses_after_proposal_is_not_compared_and_holds_the_change() {
    let lab = lab().await;
    let (_, c) = lab
        .propose_and(description_on_spare(), |c| {
            lab.dev.refuse("show lldp neighbors detail");
            all(c)
        })
        .await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::VerifyFailed, "{}", t.message);
    let row = checks_of(t)
        .rows
        .iter()
        .find(|r| r.command == "show lldp neighbors detail")
        .unwrap();
    assert_eq!(row.compared, checks::Compared::NotCaptured);
    assert_eq!(row.before.as_ref().unwrap().status, "refused");
}

#[tokio::test(flavor = "multi_thread")]
async fn every_reading_is_a_ledger_record_citing_its_device_command_and_time() {
    let lab = lab().await;
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    let recs: Vec<(String, Value)> = crate::mcp::ledger::records(
        &lab.state.db.lock().unwrap(),
        &crate::mcp::ledger::project_chain("p1"),
    )
    .unwrap()
    .into_iter()
    .map(|(_, k, _, b)| (k, b))
    .filter(|(_, b)| b["change"] == c.id)
    .collect();
    let planned = c.targets[0].check_plan.as_ref().unwrap().steps.len();
    let baseline: Vec<&Value> = recs
        .iter()
        .filter(|(k, _)| k == "change.baseline")
        .map(|(_, b)| b)
        .collect();
    // The post-checks; the check that every line took effect is a record of
    // its own, with no comparison.
    let post: Vec<&Value> = recs
        .iter()
        .filter(|(k, b)| k == "change.check" && b.get("compared").is_some())
        .map(|(_, b)| b)
        .collect();
    assert_eq!(baseline.len(), planned, "{baseline:?}");
    assert_eq!(post.len(), planned, "{post:?}");
    for b in baseline.iter().chain(&post) {
        assert!(
            b["device"] == "SW1"
                && b["address"] == "127.0.0.1"
                && b["ranMs"].is_i64()
                && b["clock"] == "computed"
                && b["command"].is_string(),
            "{b}"
        );
    }
    let compared = recs
        .iter()
        .find(|(k, _)| k == "change.compared")
        .map(|(_, b)| b)
        .expect("the verdict is recorded");
    assert_eq!(compared["verdict"], "clean");
    // In order: the baseline before the push started writing, the verdict
    // before the confirm.
    let at = |k: &str| recs.iter().position(|(x, _)| x == k).unwrap();
    assert!(
        at("change.push_started") < at("change.baseline")
            && at("change.compared") < at("change.confirm")
    );
}

// A change its checks hold on a device with a revert timer is not put back
// or kept by Corelens: a rollback and a keep are each proposed for the
// engineer. The keep names every regression and every check not compared
// that keeping the change accepts, and its decision ends a minute before
// the device's own timer.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_held_by_its_checks_proposes_a_rollback_and_a_keep_that_lists_what_it_accepts() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    lab.dev
        .answer("show clock", "*14:30:00.000 UTC Thu Dec 3 2026\n");
    let mut args = label_that_takes_the_uplink_down(&lab);
    args["verify_commands"] = json!(["show clock"]);
    let (_, c) = lab.propose_and(args, all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::DeviceRollingBack, "{}", t.message);
    assert!(
        t.message.contains("Rollback proposed: change")
            && t.message.contains("Keep proposed: change"),
        "{}",
        t.message
    );
    assert_eq!(lab.proposed(&c.id, 0, Kind::Rollback).len(), 1);
    let keep = lab.proposed(&c.id, 0, Kind::Keep).remove(0);
    let said = &keep.targets[0].assessment.summary;
    assert!(
        said.contains("regression in interface") && said.contains("1/0/1"),
        "{said}"
    );
    assert!(said.contains("regression in neighbor"), "{said}");
    assert!(said.contains("not compared: `show clock`"), "{said}");
    let by = t.confirm_by_ms.expect("the device's own deadline");
    assert!(
        keep.deadline_ms <= by - 60_000,
        "{} vs {by}",
        keep.deadline_ms
    );
    // Nothing was confirmed or rolled back on its own.
    assert!(
        !lab.dev.asked().iter().any(|a| a == "configure confirm"
            || a.starts_with("configure revert")
            || a.starts_with("configure replace")),
        "{:?}",
        lab.dev.asked()
    );
    assert!(lab.dev.unconfirmed());
}
