//! IOS XR runs its own procedure on a fake of its own: the newest commit
//! recorded and the inconsistency alarms read before the push; the lines
//! under `configure exclusive`, previewed, and committed with `commit
//! confirmed` within the 30 to 300 seconds XR takes; the checks read in
//! that same session, which the trial commit belongs to, and `commit`
//! there to confirm. A rollback goes back from the change's own commit to
//! the one recorded, only where no other commit came after it.

use super::*;
use crate::mcp::changes::safety as nets;

// A line no planned check reads a fact of: XR's lines are not mapped to
// the objects they touch, so any fact that moved would be a regression.
fn label() -> Value {
    json!({ "target": "SW1", "commands": ["domain name LAB-PORT.example"], "reason": "name the lab domain" })
}

fn label_failing() -> Value {
    json!({ "target": "SW1", "commands": ["domain name LAB-PORT.example"], "reason": "name the lab domain", "verify_commands": ["show interfaces bogus"] })
}

/// What wrote to the configuration among `asked`.
fn writes(asked: &[String]) -> Vec<String> {
    asked
        .iter()
        .filter(|a| {
            a.starts_with("commit")
                || a.starts_with("rollback ")
                || a.starts_with("load ")
                || a.starts_with("domain ")
                || a.starts_with("interface ")
        })
        .cloned()
        .collect()
}

fn at(asked: &[String], what: &str) -> usize {
    asked
        .iter()
        .position(|a| a == what)
        .unwrap_or_else(|| panic!("{what:?} was not sent: {asked:?}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn ios_xr_is_driven_with_the_xr_procedure_and_confirmed_in_its_own_session() {
    let lab = lab_as(FakeKind::IosXr).await;
    let recorded = lab.dev.xr_commit_ids().last().unwrap().to_string();
    let (_, c) = lab.propose_and(label(), all).await;
    let t = &c.targets[0];
    assert_eq!(t.platform, Platform::CiscoIosXr);
    assert_eq!(t.status, TargetStatus::Verified, "{}", t.message);
    let asked = past_the_trial(&lab.dev.asked(), &c);
    // Nothing of IOS's procedure.
    assert!(
        !asked.iter().any(|a| a.starts_with("configure terminal")
            || a.starts_with("copy ")
            || a == "write memory"),
        "{asked:?}"
    );
    let timer = t.timer.as_ref().expect("a timer sized at proposal");
    let seconds = timer.minutes * 60;
    let order = [
        at(&asked, "show configuration sessions"),
        at(&asked, "show configuration history alarm"),
        at(&asked, "show configuration commit list 1"),
        at(&asked, "configure exclusive"),
        at(&asked, "do show configuration commit list 1"),
        at(&asked, "domain name LAB-PORT.example"),
        at(&asked, "show commit changes diff"),
        at(&asked, &format!("commit confirmed {seconds}")),
        at(&asked, "commit"),
        at(&asked, "end"),
    ];
    assert!(
        order.windows(2).all(|w| w[0] < w[1]),
        "in this order: {order:?} {asked:?}"
    );
    // Between the trial commit and its confirm, every read goes through
    // `do`: the session never leaves configuration mode.
    let between = &asked[order[7] + 1..order[8]];
    assert!(
        !between.is_empty() && between.iter().all(|a| a.starts_with("do ")),
        "{between:?}"
    );
    assert!(!lab.dev.unconfirmed());
    assert!(lab.running_text().contains("domain name LAB-PORT.example"));
    let Some(Checkpoint::XrCommit {
        before,
        ours,
        confirmed,
    }) = &t.checkpoint
    else {
        panic!("{:?}", t.checkpoint)
    };
    assert_eq!(before.as_deref(), Some(recorded.as_str()));
    assert!(
        *confirmed && !ours.is_empty() && !ours.contains(&recorded),
        "{ours:?}"
    );
    // The card says what undoes it.
    assert_eq!(
        t.rollback_plan,
        nets::sentence(Platform::CiscoIosXr, t.timer.as_ref())
    );
    assert!(
        t.rollback_plan.contains("load") && t.rollback_plan.contains("configure exclusive"),
        "{}",
        t.rollback_plan
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ios_xr_s_timer_stays_within_the_seconds_the_platform_takes() {
    let lab = lab_as(FakeKind::IosXr).await;
    let (_, c) = lab.propose_and(label(), all).await;
    let t = &c.targets[0];
    let timer = t.timer.as_ref().expect("a timer");
    let (least, most) = platform::XR_CONFIRM_SECONDS;
    assert!((least..=most).contains(&(timer.minutes * 60)), "{timer:?}");
    assert_eq!(
        timer.command,
        format!("commit confirmed {}", timer.minutes * 60)
    );
    assert!(
        lab.dev.asked().contains(&timer.command),
        "the number shown is the number typed"
    );
    // The work and the margin fit; the time to decide is what is left.
    assert!(
        i64::from(timer.minutes) * 60_000
            >= timer.estimate_ms + timer.decision_ms + timer.margin_ms,
        "{timer:?}"
    );
    assert!(
        timer.decision_ms <= nets::DECISION_ALLOWANCE_MS,
        "{timer:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ios_xr_a_rollback_restores_the_commit_recorded_before_the_push() {
    let lab = lab_as(FakeKind::IosXr).await;
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(label(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    let Some(Checkpoint::XrCommit { ours, .. }) = &c.targets[0].checkpoint else {
        panic!()
    };
    let own = ours[0].clone();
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
        lab.dev.running(),
        before,
        "the configuration of the commit recorded before the push"
    );
    // Previewed, then loaded and committed under `configure exclusive`,
    // the list read again there.
    let order = [
        at(
            &asked,
            &format!("show configuration rollback changes to {own}"),
        ),
        at(&asked, "configure exclusive"),
        at(&asked, "do show configuration commit list"),
        at(&asked, &format!("load rollback changes to {own}")),
        at(&asked, "show commit changes diff"),
        at(&asked, "commit"),
        at(&asked, "end"),
    ];
    assert!(
        order.windows(2).all(|w| w[0] < w[1]),
        "in this order: {order:?} {asked:?}"
    );
    assert_eq!(
        writes(&asked),
        [
            format!("load rollback changes to {own}"),
            "commit".to_string()
        ],
        "{asked:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ios_xr_another_commit_after_the_change_s_stops_the_rollback() {
    let lab = lab_as(FakeKind::IosXr).await;
    let (_, c) = lab.propose_and(label(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    lab.dev.xr_commit_elsewhere(&[
        "interface GigabitEthernet0/0/0/0",
        " description fixture-other",
    ]);
    let theirs = lab.dev.running();
    let mark = lab.dev.asked().len();
    let back = lab.rollback(&c.id, 0).await;
    let asked = lab.asked_since(mark);
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RollbackFailed,
        "{}",
        back.targets[0].message
    );
    assert!(
        back.targets[0].message.contains("another"),
        "{}",
        back.targets[0].message
    );
    assert!(writes(&asked).is_empty(), "nothing was written: {asked:?}");
    assert_eq!(lab.dev.running(), theirs);
}

// Another administrator commits right after the last read of the commit
// list that comes before the rollback writes anything. Rolling back to the
// change's own commit then undoes theirs too, and the read afterwards still
// matches the configuration from before the change. The rollback has to be
// loaded and committed under `configure exclusive`, where their commit is
// refused, and the list read there.
#[tokio::test(flavor = "multi_thread")]
async fn ios_xr_a_commit_after_the_last_list_read_is_never_undone_by_the_rollback() {
    let lab = lab_as(FakeKind::IosXr).await;
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(label(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    // The list is read twice: once before the preview, and once more
    // right before anything is written.
    lab.dev.xr_commit_elsewhere_after_list_read(
        2,
        &[
            "interface GigabitEthernet0/0/0/0",
            " description fixture-other",
        ],
    );
    let mark = lab.dev.asked().len();
    let back = lab.rollback(&c.id, 0).await;
    let asked = lab.asked_since(mark);
    let t = &back.targets[0];
    match lab.dev.xr_commit_elsewhere_landed() {
        Some(true) => {
            assert!(
                lab.running_text().contains("description fixture-other"),
                "their commit was undone: {} {asked:?}",
                t.message
            );
            assert_ne!(t.status, TargetStatus::RolledBack, "{}", t.message);
        }
        Some(false) => {
            assert_eq!(
                t.status,
                TargetStatus::RolledBack,
                "{} {asked:?}",
                t.message
            );
            assert_eq!(lab.dev.running(), before);
        }
        None => panic!("the list was not read twice: {asked:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn ios_xr_an_inconsistency_alarm_refuses_the_push_and_a_cleared_one_does_not() {
    let lab = lab_as(FakeKind::IosXr).await;
    let before = lab.dev.running();
    let ids = lab.dev.xr_commit_ids();
    lab.dev
        .raise_inconsistency_alarm("Thu Dec  3 14:20:00 2026");
    let (_, c) = lab.propose_and(label(), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::PushFailed, "{}", t.message);
    assert!(
        t.message.contains("inconsistency alarm") && t.message.starts_with("Nothing was changed"),
        "{}",
        t.message
    );
    let asked = past_the_trial(&lab.dev.asked(), &c);
    assert!(
        !asked.iter().any(|a| a.starts_with("configure")),
        "{asked:?}"
    );
    assert_eq!(lab.dev.running(), before);
    assert_eq!(lab.dev.xr_commit_ids(), ids);

    lab.dev
        .clear_inconsistency_alarm("Thu Dec  3 14:25:00 2026");
    let (_, c) = lab.propose_and(label(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
}

// A check that cannot be compared holds the change: nothing confirms it,
// and leaving the session that made the trial commit reverts it. Nothing
// is proposed to keep it or roll it back, since neither can reach a commit
// that belongs to a session that has ended.
#[tokio::test(flavor = "multi_thread")]
async fn ios_xr_a_held_change_is_never_confirmed_and_the_device_puts_it_back() {
    let lab = lab_as(FakeKind::IosXr).await;
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(label_failing(), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::DeviceRollingBack, "{}", t.message);
    let asked = lab.dev.asked();
    let trial = asked
        .iter()
        .position(|a| a.starts_with("commit confirmed"))
        .expect("a trial commit");
    assert!(
        !asked[trial + 1..]
            .iter()
            .any(|a| a == "commit" || a == "end" || a == "abort"),
        "nothing confirmed or left it: {asked:?}"
    );
    assert!(
        lab.proposed(&c.id, 0, Kind::Keep).is_empty()
            && lab.proposed(&c.id, 0, Kind::Rollback).is_empty()
    );
    assert!(t.message.contains("cannot be kept"), "{}", t.message);
    // The session's end reaches the fake a moment later.
    let reverted = tokio::time::timeout(
        Duration::from_secs(120),
        crate::test_wait::until(|| (!lab.dev.unconfirmed()).then_some(())),
    )
    .await;
    assert!(
        reverted.is_ok(),
        "the session's end never reverted the trial commit"
    );
    assert_eq!(lab.dev.running(), before, "the session ended unconfirmed");
    let after = lab.read_back(&c.id, 0).await;
    assert_eq!(
        after.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        after.targets[0].message
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ios_xr_a_refused_line_is_aborted_and_nothing_is_committed() {
    let lab = lab_as(FakeKind::IosXr).await;
    let before = lab.dev.running();
    let ids = lab.dev.xr_commit_ids();
    // Taken in the trial at proposal, refused at the push.
    let (_, c) = lab
        .propose_and(label(), |c| {
            lab.dev.refuse("LAB-PORT");
            all(c)
        })
        .await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::PushFailed, "{}", t.message);
    let asked = past_the_trial(&lab.dev.asked(), &c);
    assert!(asked.iter().any(|a| a == "abort"), "{asked:?}");
    assert!(!asked.iter().any(|a| a.starts_with("commit")), "{asked:?}");
    assert_eq!(lab.dev.running(), before);
    assert_eq!(lab.dev.xr_commit_ids(), ids);
}

#[tokio::test(flavor = "multi_thread")]
async fn ios_xr_another_configuration_session_open_stops_the_push_before_anything_is_written() {
    let lab = lab_as(FakeKind::IosXr).await;
    lab.dev.xr_session_elsewhere();
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(label(), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::PushFailed, "{}", t.message);
    assert!(t.message.contains("configuration session"), "{}", t.message);
    let asked = past_the_trial(&lab.dev.asked(), &c);
    assert!(
        !asked.iter().any(|a| a.starts_with("configure")),
        "{asked:?}"
    );
    assert_eq!(lab.dev.running(), before);
}
