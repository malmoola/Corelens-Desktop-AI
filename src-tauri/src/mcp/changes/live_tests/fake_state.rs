//! Changes pushed to a fake device whose answers follow its configuration
//! and whose confirm timers run on the clock the test moves.

use super::*;

const MINUTE: Duration = Duration::from_secs(60);

#[tokio::test(flavor = "multi_thread")]
async fn a_pushed_shutdown_shows_in_show_ip_interface_brief() {
    let lab = lab().await;
    let args = json!({ "target": "SW1", "commands": ["interface Gi1/0/1", " shutdown"], "reason": "take the port out", "verify_commands": ["show ip interface brief"] });
    let (_, c) = lab.propose_and(args, all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::Verified, "{}", t.message);
    let brief = t
        .verification
        .iter()
        .find(|v| v.command == "show ip interface brief")
        .expect("the check ran");
    assert!(
        brief.output.contains(
            "GigabitEthernet1/0/1   unassigned      YES unset  administratively down down"
        ),
        "{}",
        brief.output
    );
    // The port the change did not touch is still up.
    assert!(
        brief
            .output
            .contains("Vlan10                 192.0.2.10      YES manual up"),
        "{}",
        brief.output
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ios_confirmed_after_verification_is_kept_past_its_revert_timer() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    // The push ran under a revert timer, and the confirm stopped it.
    let asked = lab.dev.asked();
    let minutes = c.targets[0]
        .timer
        .as_ref()
        .expect("a timer sized at proposal")
        .minutes;
    let timer = asked
        .iter()
        .position(|a| *a == format!("configure terminal revert timer {minutes}"))
        .expect("the push started a revert timer");
    let confirm = asked
        .iter()
        .position(|a| a == "configure confirm")
        .expect("the change was confirmed");
    assert!(timer < confirm, "{asked:?}");
    assert_eq!(lab.dev.timer_left(), None);
    lab.dev.advance(60 * MINUTE);
    assert!(
        lab.running_text()
            .contains("interface GigabitEthernet1/0/24\n description LAB-PORT"),
        "{}",
        lab.running_text()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn junos_left_unconfirmed_rolls_back_only_when_its_clock_reaches_the_deadline() {
    let lab = lab_as(FakeKind::Junos).await;
    let before = lab.dev.running();
    let args = json!({ "target": "SW1", "commands": ["set interfaces ge-0/0/5 disable"], "reason": "take the port out", "verify_commands": ["show interfaces bogus"] });
    let (_, c) = lab.propose_and(args, all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::DeviceRollingBack,
        "{}",
        c.targets[0].message
    );
    let minutes = c.targets[0]
        .timer
        .as_ref()
        .expect("a timer sized at proposal")
        .minutes;
    assert_eq!(
        lab.dev.timer_left(),
        Some(minutes * MINUTE),
        "the timer is the minutes frozen at proposal"
    );
    lab.dev.advance((minutes - 1) * MINUTE);
    assert!(lab.dev.unconfirmed());
    assert_ne!(lab.dev.running(), before);
    lab.dev.advance(MINUTE);
    assert!(!lab.dev.unconfirmed());
    assert_eq!(lab.dev.running(), before);
    let after = lab.read_back(&c.id, 0).await;
    assert_eq!(
        after.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        after.targets[0].message
    );
}
