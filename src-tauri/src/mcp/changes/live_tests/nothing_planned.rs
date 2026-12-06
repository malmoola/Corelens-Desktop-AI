//! A change is confirmed only when its checks were compared. Where no
//! check could be planned for what it touches, nothing was compared, and
//! that holds it as a check that could not be compared does.

use super::*;

// With no collection run, IOS's commands that read routes are all gated on
// what a run finds, so a static route's change had no check at all: the
// verdict was clean with nothing compared, and the timer was confirmed.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_with_no_check_planned_is_not_confirmed() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    let args = json!({ "target": "SW1", "commands": ["ip route 198.51.100.0 255.255.255.0 192.0.2.99"], "reason": "a route to the lab", "verify_commands": [] });
    let (_, c) = lab.propose_and(args, all).await;
    let t = &c.targets[0];
    assert!(
        t.check_plan.as_ref().is_some_and(|p| p.steps.is_empty()),
        "{:?}",
        t.check_plan
    );
    assert_ne!(t.status, TargetStatus::Verified, "{}", t.message);
    assert_eq!(t.status, TargetStatus::DeviceRollingBack, "{}", t.message);
    assert!(lab.dev.unconfirmed(), "nothing confirmed it");
    assert!(
        !lab.dev.asked().iter().any(|a| a == "configure confirm"),
        "{:?}",
        lab.dev.asked()
    );
    let checks = t.checks.as_ref().unwrap();
    assert_ne!(checks.verdict, checks::Verdict::Clean, "{checks:?}");
    assert!(t.message.contains("no check"), "{}", t.message);
}
