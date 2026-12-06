//! A whole configuration is restored only where the device's preview of
//! the restore shows nothing beyond what the rollback names, and a line is
//! the line of its block: the same words under another interface are
//! another line.

use super::*;

fn access_vlan_on_spare() -> Value {
    json!({ "target": "SW1", "commands": ["interface Gi1/0/24", " switchport access vlan 30"], "reason": "the spare port into VLAN 30", "verify_commands": ["show interfaces bogus"] })
}

// After the rollback was proposed, another administrator puts a second
// port into the same VLAN with the same words. The preview shows that line
// under both ports; read without its block, the second looked like the
// change's own, and restoring the copy took the other port out of its VLAN.
#[tokio::test(flavor = "multi_thread")]
async fn the_same_line_under_another_block_stops_the_restore() {
    let lab = lab().await;
    let (_, c) = lab.propose_and(access_vlan_on_spare(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::VerifyFailed,
        "{}",
        c.targets[0].message
    );
    let p = lab.proposed(&c.id, 0, Kind::Rollback).remove(0);
    assert_eq!(
        p.targets[0].mechanism,
        Some(rollback::Mechanism::DeviceCopy)
    );
    assert!(
        p.targets[0].also_undoes.is_empty(),
        "{:?}",
        p.targets[0].also_undoes
    );
    lab.dev.configure(&[
        "interface GigabitEthernet1/0/1",
        " switchport access vlan 30",
    ]);
    let changed = lab.dev.running();
    let mark = lab.dev.asked().len();
    let stopped = lab
        .settle(&p.id, |w| (vec![0], vec![w.targets[0].device.clone()]))
        .await;
    let t = &stopped.targets[0];
    assert!(
        !lab.asked_since(mark)
            .iter()
            .any(|a| a.starts_with("configure")),
        "nothing is restored: {:?}",
        lab.asked_since(mark)
    );
    assert_eq!(lab.dev.running(), changed, "the other port keeps its VLAN");
    assert_eq!(t.status, TargetStatus::RollbackFailed, "{}", t.message);
    assert!(
        t.message.starts_with("Nothing was written") && t.message.contains("GigabitEthernet1/0/1"),
        "{}",
        t.message
    );
    // Proposed again, saying what else it would undo, under its block.
    let again = lab.proposed(&c.id, 0, Kind::Rollback).remove(0);
    let also = &again.targets[0].also_undoes;
    let at = also
        .iter()
        .position(|d| d.mark == "-" && d.text.trim() == "switchport access vlan 30")
        .unwrap_or_else(|| panic!("{also:?}"));
    assert!(
        also[..at]
            .iter()
            .rev()
            .find(|d| !d.text.starts_with(' '))
            .is_some_and(|d| d.text == "interface GigabitEthernet1/0/1"),
        "listed under the port it is on: {also:?}"
    );
    // Approved as it now reads, it restores the copy, the other line with it.
    let done = lab
        .settle(&again.id, |w| (vec![0], vec![w.targets[0].device.clone()]))
        .await;
    assert_eq!(
        done.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        done.targets[0].message
    );
}

// The same, with the application opened again in between: what was read
// in the run that made the change is gone, and the preview is compared
// with the record's copies.
#[tokio::test(flavor = "multi_thread")]
async fn after_a_restart_the_same_line_under_another_block_stops_the_restore() {
    let lab = lab().await;
    let (_, c) = lab.propose_and(access_vlan_on_spare(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::VerifyFailed,
        "{}",
        c.targets[0].message
    );
    lab.dev.configure(&[
        "interface GigabitEthernet1/0/1",
        " switchport access vlan 30",
    ]);
    let changed = lab.dev.running();
    let back = lab.rollback_after_a_restart(&c.id, 0).await.unwrap();
    assert_eq!(lab.dev.running(), changed, "the other port keeps its VLAN");
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RollbackFailed,
        "{}",
        back.targets[0].message
    );
    assert!(
        back.targets[0].message.contains("GigabitEthernet1/0/1"),
        "{}",
        back.targets[0].message
    );
}

// Before the other port moved, the restore goes ahead: the preview's lines
// are the change's own, under the block they are in.
#[tokio::test(flavor = "multi_thread")]
async fn a_preview_of_the_changes_own_lines_under_their_block_restores() {
    let lab = lab().await;
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(access_vlan_on_spare(), all).await;
    let back = lab.rollback_after_a_restart(&c.id, 0).await.unwrap();
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        back.targets[0].message
    );
    assert_eq!(lab.dev.running(), before);
}

// Junos prints `show | compare` under the `[edit …]` line of the hierarchy
// each statement is in, and the rollback is approved against the
// configuration as `set` lines. Compared without the hierarchy, no
// statement of the preview was ever the change's own, and `rollback 1` was
// never committed.
#[tokio::test(flavor = "multi_thread")]
async fn junos_rollback_one_is_committed_when_its_compare_shows_only_the_change() {
    let lab = lab_as(FakeKind::Junos).await;
    let before = lab.dev.running();
    let (_, c) = lab
        .propose_and(junos_label_failing_verification(), all)
        .await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::DeviceRollingBack,
        "{}",
        c.targets[0].message
    );
    let p = lab.proposed(&c.id, 0, Kind::Rollback).remove(0);
    assert_eq!(
        p.targets[0].mechanism,
        Some(rollback::Mechanism::DeviceCopy)
    );
    let mark = lab.dev.asked().len();
    let done = lab
        .settle(&p.id, |w| (vec![0], vec![w.targets[0].device.clone()]))
        .await;
    assert_eq!(
        done.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        done.targets[0].message
    );
    let asked = lab.asked_since(mark);
    assert!(
        asked.iter().any(|a| a == "show | compare") && asked.iter().any(|a| a == "commit"),
        "{asked:?}"
    );
    assert_eq!(lab.dev.running(), before);
}
