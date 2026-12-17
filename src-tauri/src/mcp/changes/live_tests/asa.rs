//! Cisco ASA on a fake of its own: a copy on disk0 before the push,
//! `configure terminal` … `end`, every access list checked in its order, a
//! rollback by the reverse lines that puts an entry back at its line, a key
//! the ASA shows only as `*****` never typed back, and the units Corelens
//! does not change refused before anything is written.

use super::*;
use crate::mcp::fake_device::{ASA_AAA_KEY, ASA_PSK};

fn on_fw(commands: &[&str], reason: &str) -> Value {
    json!({ "target": "SW1", "commands": commands, "reason": reason })
}

/// Nothing the ASA was asked sets a value to its mask.
fn never_typed_the_mask(lab: &Lab) {
    let asked = lab.dev.asked();
    assert!(!asked.iter().any(|a| a.contains("*****")), "{asked:?}");
    assert!(
        !lab.running_text().contains("*****"),
        "{}",
        lab.running_text()
    );
}

fn entries(lab: &Lab, list: &str) -> Vec<String> {
    lab.dev
        .running()
        .into_iter()
        .filter(|l| l.starts_with(&format!("access-list {list} ")))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_asa_access_list_entry_inserted_at_its_line_is_pushed_checked_and_rolled_back_in_order()
{
    let lab = lab_as(FakeKind::Asa).await;
    let before = lab.dev.running();
    let (outcome, c) = lab
        .propose_and(
            on_fw(
                &["access-list OUTSIDE-IN line 2 extended permit tcp any host 192.0.2.81 eq 443"],
                "publish a second web server",
            ),
            all,
        )
        .await;
    let t = &c.targets[0];
    assert_eq!(
        t.status,
        TargetStatus::Verified,
        "{}: {}",
        t.message,
        outcome.text
    );
    assert_eq!(t.platform, Platform::CiscoAsa);
    assert_eq!(
        t.assessment.class,
        risk::Class::High,
        "an access list can stop traffic"
    );
    // The unit was read for its mode and failover, a copy was kept on
    // disk0 before configuration mode, and nothing was saved.
    let asked = lab.dev.asked();
    let at = |what: &str| {
        asked
            .iter()
            .position(|a| a.starts_with(what))
            .unwrap_or_else(|| panic!("{what}: {asked:?}"))
    };
    assert!(
        at("show mode") < at("copy running-config disk0:/corelens-")
            && at("show failover") < at("copy running-config disk0:/corelens-")
    );
    assert!(
        at("copy running-config disk0:/corelens-") < at("configure terminal"),
        "{asked:?}"
    );
    assert!(
        !asked
            .iter()
            .any(|a| a.contains("write") || a.contains("startup-config") || a.contains("reload")),
        "{asked:?}"
    );
    assert!(
        matches!(&t.checkpoint, Some(Checkpoint::AsaDisk(f)) if f.starts_with("disk0:/corelens-")),
        "{:?}",
        t.checkpoint
    );
    // The device prints the port by its name, at the line asked for, and
    // that is the entry approved.
    assert_eq!(
        entries(&lab, "OUTSIDE-IN")[1],
        "access-list OUTSIDE-IN extended permit tcp any host 192.0.2.81 eq https"
    );
    let took = t
        .verification
        .iter()
        .find(|v| v.command == "every line took effect")
        .unwrap();
    assert!(took.ok, "{}", took.output);
    // Every planned check compared, the list's own rows expected to move.
    let checks = t.checks.as_ref().unwrap();
    assert!(
        checks
            .rows
            .iter()
            .any(|r| r.command == "show running-config access-list"),
        "{:?}",
        checks.rows
    );
    assert_eq!(checks.verdict, checks::Verdict::Clean, "{checks:?}");
    // Rolled back by the reverse line, and the list is in its old order.
    let back = lab.rollback(&c.id, 0).await;
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        back.targets[0].message
    );
    assert_eq!(
        back.targets[0].mechanism,
        Some(rollback::Mechanism::ReverseLines)
    );
    assert!(
        lab.dev
            .asked()
            .iter()
            .any(|a| a
                == "no access-list OUTSIDE-IN extended permit tcp any host 192.0.2.81 eq https"),
        "{:?}",
        lab.dev.asked()
    );
    assert_eq!(lab.dev.running(), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_asa_entry_taken_out_is_put_back_at_its_line() {
    let lab = lab_as(FakeKind::Asa).await;
    let before = lab.dev.running();
    let (_, c) = lab
        .propose_and(
            on_fw(
                &["no access-list OUTSIDE-IN extended permit tcp any host 192.0.2.80 eq https"],
                "close https",
            ),
            all,
        )
        .await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    assert_eq!(entries(&lab, "OUTSIDE-IN").len(), 3);
    let back = lab.rollback(&c.id, 0).await;
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        back.targets[0].message
    );
    assert!(
        lab.dev.asked().iter().any(|a| a
            == "access-list OUTSIDE-IN line 2 extended permit tcp any host 192.0.2.80 eq https"),
        "{:?}",
        lab.dev.asked()
    );
    assert_eq!(
        lab.dev.running(),
        before,
        "the entry is back where it stood"
    );
}

/// A change that moves an entry of a list ahead of another cannot be
/// undone by reverse lines in the list's order: it is not proposed, and
/// nothing past the reads reaches the unit.
#[tokio::test(flavor = "multi_thread")]
async fn an_asa_change_whose_order_could_not_be_put_back_is_not_proposed() {
    let lab = lab_as(FakeKind::Asa).await;
    let before = lab.dev.running();
    let outcome = lab
        .call(
            "propose_config_change",
            on_fw(
                &[
                    "no access-list OUTSIDE-IN extended deny ip any any log",
                    "access-list OUTSIDE-IN line 1 extended deny ip any any log",
                ],
                "deny first",
            ),
        )
        .await;
    assert!(
        outcome.is_error && outcome.text.contains("order"),
        "{}",
        outcome.text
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

#[tokio::test(flavor = "multi_thread")]
async fn an_asa_pre_shared_key_change_is_checked_masked_and_never_typed_back() {
    let lab = lab_as(FakeKind::Asa).await;
    // The new key is typed by the engineer in the dialog.
    let new_psk = "fixture-new-psk-0005";
    let (_, c) = lab
        .propose_typing(
            on_fw(
                &[
                    "tunnel-group 198.51.100.7 ipsec-attributes",
                    &format!(" ikev1 pre-shared-key {}", secret_lines::SLOT),
                ],
                "rotate the VPN key",
            ),
            &[(0, 1, new_psk)],
        )
        .await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::Verified, "{}", t.message);
    assert!(
        lab.running_text()
            .contains(&format!(" ikev1 pre-shared-key {new_psk}")),
        "the unit holds the new key"
    );
    let took = t
        .verification
        .iter()
        .find(|v| v.command == "every line took effect")
        .unwrap();
    assert!(
        took.ok && took.output.contains("cannot be read back"),
        "{}",
        took.output
    );
    // The card said before approval that the old key cannot be typed back.
    assert!(
        t.rollback_plan.contains("*****") && t.rollback_plan.contains("by hand"),
        "{}",
        t.rollback_plan
    );
    // The record keeps neither key.
    let kept = serde_json::to_string(&c).unwrap();
    assert!(
        !kept.contains(new_psk) && !kept.contains(ASA_PSK) && !kept.contains(ASA_AAA_KEY),
        "{kept}"
    );
    // No rollback by reverse lines is proposed: it would type the mask.
    let why = lab.plan_rollback_result(&c.id, 0).unwrap_err();
    assert!(why.contains("*****") && why.contains("by hand"), "{why}");
    never_typed_the_mask(&lab);
}

/// A line refused after a line that set a key: the configuration reads the
/// same either way, since the unit masks the key, so nothing is called back
/// as it was and nothing is typed to take it out.
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_line_after_an_asa_key_types_nothing_back_and_says_restore_it_by_hand() {
    let lab = lab_as(FakeKind::Asa).await;
    lab.dev.refuse("logging host");
    let slot = format!(" ikev1 pre-shared-key {}", secret_lines::SLOT);
    let (_, c) = lab
        .propose_typing(
            on_fw(
                &[
                    "tunnel-group 198.51.100.7 ipsec-attributes",
                    &slot,
                    "logging host inside 192.0.2.99",
                ],
                "rotate the key and log",
            ),
            &[(0, 1, "fixture-new-psk-0006")],
        )
        .await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::RollbackFailed, "{}", t.message);
    assert!(
        t.message.contains("*****")
            && t.message.contains("by hand")
            && !t.message.contains("nothing was left changed"),
        "{}",
        t.message
    );
    let asked = lab.dev.asked();
    assert_eq!(
        asked.iter().filter(|a| *a == "configure terminal").count(),
        1,
        "no reverse was typed: {asked:?}"
    );
    never_typed_the_mask(&lab);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_line_after_an_asa_entry_takes_the_entry_out_again() {
    let lab = lab_as(FakeKind::Asa).await;
    let before = lab.dev.running();
    lab.dev.refuse("logging host");
    let (_, c) = lab
        .propose_and(
            on_fw(
                &[
                    "access-list OUTSIDE-IN line 1 extended permit tcp any host 192.0.2.81 eq 8443",
                    "logging host inside 192.0.2.99",
                ],
                "publish and log",
            ),
            all,
        )
        .await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::PushFailed, "{}", t.message);
    assert!(
        lab.dev
            .asked()
            .iter()
            .any(|a| a
                == "no access-list OUTSIDE-IN extended permit tcp any host 192.0.2.81 eq 8443"),
        "{:?}",
        lab.dev.asked()
    );
    assert_eq!(lab.dev.running(), before);
}

/// A unit in multiple-context mode, the standby of a failover pair, or a
/// Threat Defense image is refused right after it is identified: nothing
/// past those reads is sent, not even the running configuration.
#[tokio::test(flavor = "multi_thread")]
async fn an_asa_in_multiple_context_mode_a_standby_unit_and_threat_defense_are_refused() {
    for (set, says) in [
        (
            FakeDevice::asa_multiple_context as fn(&FakeDevice),
            "multiple-context",
        ),
        (|d: &FakeDevice| d.asa_failover("Standby Ready"), "standby"),
        (FakeDevice::asa_threat_defense, "Threat Defense"),
    ] {
        let lab = lab_as(FakeKind::Asa).await;
        set(&lab.dev);
        let outcome = lab
            .call(
                "propose_config_change",
                on_fw(
                    &["interface GigabitEthernet1/2", " description inside users"],
                    "label",
                ),
            )
            .await;
        assert!(
            outcome.is_error && outcome.text.contains(says),
            "{says}: {}",
            outcome.text
        );
        let asked = lab.dev.asked();
        assert!(
            asked
                .iter()
                .all(|a| ["show version", "show mode", "show failover", "enable"]
                    .iter()
                    .any(|r| a.starts_with(r))
                    || a.starts_with("terminal")
                    || a.is_empty()
                    || a == "no page"),
            "{says}: {asked:?}"
        );
    }
    // The active unit of a pair is changed.
    let lab = lab_as(FakeKind::Asa).await;
    lab.dev.asa_failover("Active");
    let (_, c) = lab
        .propose_and(
            on_fw(
                &["interface GigabitEthernet1/2", " description inside users"],
                "label",
            ),
            all,
        )
        .await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_asa_with_a_full_disk_pushes_nothing_and_its_save_is_its_own_approval() {
    let lab = lab_as(FakeKind::Asa).await;
    lab.dev.fill_flash();
    let before = lab.dev.running();
    let (_, c) = lab
        .propose_and(
            on_fw(
                &["interface GigabitEthernet1/2", " description inside users"],
                "label",
            ),
            all,
        )
        .await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::PushFailed, "{}", t.message);
    assert!(
        t.message.contains("disk0") && t.message.contains("No space left on device"),
        "{}",
        t.message
    );
    assert!(
        !lab.dev.asked().iter().any(|a| a.starts_with("configure")),
        "{:?}",
        lab.dev.asked()
    );
    assert_eq!(lab.dev.running(), before);

    let lab = lab_as(FakeKind::Asa).await;
    let (_, c) = lab
        .propose_and(
            on_fw(
                &["interface GigabitEthernet1/2", " description inside users"],
                "label",
            ),
            all,
        )
        .await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    assert_ne!(lab.dev.startup(), lab.dev.running(), "a change never saves");
    let (_, id) = lab
        .when_shown(
            lab.call(
                "propose_save_config",
                json!({ "target": "SW1", "reason": "keep the label" }),
            ),
            |c| {
                decide_as_operator(&lab.state, &lab.hub, &c.id, vec![0], &["SW1".into()], None)
                    .unwrap();
                c.id
            },
        )
        .await;
    assert_eq!(
        lab.stored(&id).targets[0].status,
        TargetStatus::Saved,
        "{}",
        lab.stored(&id).targets[0].message
    );
    assert!(lab.dev.asked().iter().any(|a| a == "write memory"));
    assert_eq!(lab.dev.startup(), lab.dev.running());
}
