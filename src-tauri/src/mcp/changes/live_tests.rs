//! Tier 2 against the fake devices: a proposal through the same
//! `execute` an MCP client and the chat reach, the engineer's decision
//! made the way the window makes it, and what the device ends up holding.

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use super::live::{lab, lab_as, ntc, past_the_trial, Lab};
use super::*;
use crate::mcp::fake_device::{FakeDevice, FakeKind};
use crate::mcp::{execute, Activity, Host, Source};

mod asa;
mod baseline_checks;
mod change_record;
mod checkpoint;
mod countdown;
mod delete_open;
mod device_command;
mod device_port;
mod eos;
mod fake_state;
mod fortios;
mod held;
mod iosxr;
mod junos_own_commit;
mod keep_confirm_failed;
mod keep_deadline;
mod keep_owner;
mod ledger;
mod nothing_planned;
mod pair_as_one;
mod panos;
mod plan_in_window;
mod platform_id;
mod reach_and_budget;
mod refused_unread;
mod restore_blocks;
mod restore_secrets;
mod rollback_proposal;
mod safety;
mod save_binds;
mod signed;
mod timer_race;
mod trial;
mod typed;
mod verdict_unrecorded;

fn all(c: &Change) -> (Vec<u32>, Vec<String>) {
    (
        c.targets.iter().map(|t| t.seq).collect(),
        c.targets.iter().map(|t| t.device.clone()).collect(),
    )
}

fn description_on_spare() -> Value {
    json!({ "target": "SW1", "commands": ["interface Gi1/0/24", " description LAB-PORT"], "reason": "label the spare port", "verify_commands": ["show interfaces status"] })
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approved_change_is_snapshotted_pushed_verified_and_not_saved() {
    let lab = lab().await;
    let before = lab.dev.running();
    let (outcome, c) = lab.propose_and(description_on_spare(), all).await;
    assert!(!outcome.is_error, "{}", outcome.text);
    assert_eq!(c.status, ChangeStatus::Done, "{c:?}");
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::Verified, "{}", t.message);
    assert_eq!(c.proposer, "test-client 1 (MCP)");
    // Shown before approval: the predicted diff against what was running.
    assert!(
        t.predicted
            .iter()
            .any(|d| d.mark == "+" && d.text.contains("description LAB-PORT")),
        "{:?}",
        t.predicted
    );
    assert!(t
        .predicted
        .iter()
        .any(|d| d.mark == "-" && d.text.contains("description spare")));
    // Done: the device holds it, a copy was kept first, nothing was saved.
    let running = lab.running_text();
    assert!(
        running.contains("interface GigabitEthernet1/0/24\n description LAB-PORT"),
        "{running}"
    );
    assert_eq!(lab.dev.startup(), before, "a change never saves");
    let asked = lab.dev.asked();
    let copy = asked
        .iter()
        .position(|a| a.starts_with("copy running-config flash:corelens-"))
        .expect("a snapshot on flash first");
    let conf = asked
        .iter()
        .position(|a| a == "configure terminal")
        .unwrap();
    assert!(copy < conf, "{asked:?}");
    assert!(
        !asked
            .iter()
            .any(|a| a.contains("write") || a.contains("startup-config")),
        "{asked:?}"
    );
    // Every line took effect, and every planned check was compared before
    // and after with nothing unexpected moved.
    let planned = t.check_plan.as_ref().unwrap().steps.len();
    assert!(
        t.verification.iter().all(|v| v.ok) && t.verification.len() == planned + 1,
        "{:?}",
        t.verification
    );
    assert!(t
        .actual
        .iter()
        .any(|d| d.mark == "+" && d.text.contains("LAB-PORT")));
    assert!(
        !t.snapshot.contains(crate::mcp::fake_device::PASSWORD),
        "the stored snapshot is redacted"
    );
    assert!(
        outcome.text.contains("pushed and verified") && outcome.text.contains("Not saved"),
        "{}",
        outcome.text
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_denied_change_sends_nothing_to_the_device() {
    let lab = lab().await;
    let before = lab.dev.running();
    let (outcome, c) = lab
        .propose_and(description_on_spare(), |_| (Vec::new(), Vec::new()))
        .await;
    assert_eq!(c.status, ChangeStatus::Denied);
    assert!(outcome.text.contains("denied"), "{}", outcome.text);
    assert_eq!(lab.dev.running(), before);
    assert!(
        !lab.dev
            .asked()
            .iter()
            .any(|a| a.starts_with("configure") || a.starts_with("copy")),
        "{:?}",
        lab.dev.asked()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn no_decision_in_time_is_a_denial() {
    let lab = lab().await;
    db::set_setting(
        &lab.state.db.lock().unwrap(),
        "testProposalTimeoutMs",
        Some("300"),
    )
    .unwrap();
    let before = lab.dev.running();
    let outcome = lab
        .call("propose_config_change", description_on_spare())
        .await;
    assert!(
        outcome.text.contains("not decided in time"),
        "{}",
        outcome.text
    );
    let c = store::list(&lab.state.db.lock().unwrap(), None, 10)
        .unwrap()
        .remove(0);
    assert_eq!(
        (c.status, c.decided_by.as_str()),
        (ChangeStatus::TimedOut, "timeout")
    );
    assert_eq!(lab.dev.running(), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_verification_is_offered_for_rollback_and_the_rollback_restores_the_snapshot() {
    let lab = lab().await;
    let before = lab.dev.running();
    let mut args = description_on_spare();
    args["verify_commands"] = json!(["show interfaces bogus"]);
    let (outcome, c) = lab.propose_and(args, all).await;
    assert_eq!(c.status, ChangeStatus::Failed);
    assert_eq!(
        c.targets[0].status,
        TargetStatus::VerifyFailed,
        "{}",
        c.targets[0].message
    );
    assert!(outcome.text.contains("FAILED"), "{}", outcome.text);
    assert_ne!(
        lab.dev.running(),
        before,
        "a failed verification leaves the change for the engineer to judge"
    );
    let back = lab.rollback(&c.id, 0).await;
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        back.targets[0].message
    );
    assert_eq!(lab.dev.running(), before);
    assert!(
        lab.dev
            .asked()
            .iter()
            .any(|a| a.starts_with("configure replace flash:corelens-") && a.ends_with(" force")),
        "{:?}",
        lab.dev.asked()
    );
}

impl Lab {
    /// A rollback asked for after the application was closed and opened
    /// again: the record is there, and nothing that was only in memory.
    async fn rollback_after_a_restart(&self, id: &str, seq: u32) -> CmdResult<Change> {
        let emit = |_: &Activity| {};
        let emit_change = |_: &Change| {};
        let hub = ChangeHub::default();
        // Opened again, the application closes what was left waiting.
        store::close_interrupted(&self.state.db.lock().unwrap()).unwrap();
        let host = Host {
            state: &self.state,
            templates: Some(ntc()),
            ssh_port: self.dev.port,
            emit: &emit,
            changes: Some(&hub),
            emit_change: &emit_change,
            source: Source::Operator,
            app: None,
        };
        rollback::roll_back_approved(&host, id, seq).await
    }
}

/// The new enable secret, typed by the engineer in the dialog for the
/// line that waits for it: an assistant's proposal never carries one.
const NEW_ENABLE: &[(u32, usize, &str)] = &[(0, 0, "$9$fixtureNEWfixtureNEW")];

fn a_new_enable_secret() -> Value {
    json!({ "target": "SW1", "commands": [format!("enable secret 9 {}", secret_lines::SLOT)], "reason": "rotate the enable secret", "verify_commands": [] })
}

// The record keeps the configuration with its secrets taken out, and "is the
// device back?" was asked of that: a change to a secret alone looked the same
// before and after, so Roll back said "Already as it was" and sent nothing,
// with the new secret still on the device.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_to_a_secret_alone_is_rolled_back_not_called_already_back() {
    let lab = lab().await;
    let before = lab.dev.running();
    let (_, c) = lab.propose_typing(a_new_enable_secret(), NEW_ENABLE).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    assert_ne!(lab.dev.running(), before, "the secret was changed");
    let back = lab.rollback(&c.id, 0).await;
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        back.targets[0].message
    );
    assert!(
        !back.targets[0].message.contains("Already"),
        "{}",
        back.targets[0].message
    );
    assert_eq!(lab.dev.running(), before);
    // And nothing of either secret is in the record.
    let kept =
        serde_json::to_string(&back.targets[0].rollback).unwrap() + &back.targets[0].snapshot;
    assert!(
        !kept.contains("fixturefixturefixture") && !kept.contains("fixtureNEW"),
        "{kept}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_restart_a_change_to_a_secret_goes_back_to_the_devices_own_copy() {
    let lab = lab().await;
    let before = lab.dev.running();
    let (_, c) = lab.propose_typing(a_new_enable_secret(), NEW_ENABLE).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    let back = lab.rollback_after_a_restart(&c.id, 0).await.unwrap();
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        back.targets[0].message
    );
    assert_eq!(lab.dev.running(), before);
    assert!(
        lab.dev
            .asked()
            .iter()
            .any(|a| a.starts_with("configure replace flash:corelens-")),
        "{:?}",
        lab.dev.asked()
    );
}

// After a restart only the record's copy with its secrets taken out is
// left, and the secret the change set reads the same in it before the
// change and after the rollback. The device's own copy was restored, but
// whether the secret went back cannot be told from here, and the record
// does not say the configuration is as it was.
#[tokio::test(flavor = "multi_thread")]
async fn after_a_restart_a_secret_rolled_back_is_not_said_to_be_as_it_was() {
    let same_run = lab().await;
    let lab = lab().await;
    let (_, c) = lab.propose_typing(a_new_enable_secret(), NEW_ENABLE).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    let back = lab.rollback_after_a_restart(&c.id, 0).await.unwrap();
    let t = &back.targets[0];
    assert_eq!(t.status, TargetStatus::RolledBack, "{}", t.message);
    assert!(
        !t.message.contains("is as it was before the change"),
        "{}",
        t.message
    );
    assert!(
        t.message.contains("cannot be told") && t.message.contains("check"),
        "{}",
        t.message
    );
    let parent = lab.stored(&c.id);
    assert!(
        parent.targets[0].message.contains("cannot be told"),
        "{}",
        parent.targets[0].message
    );
    // In the run that read the configuration with its secrets, it can be
    // told, and is said.
    let (_, c) = same_run
        .propose_typing(a_new_enable_secret(), NEW_ENABLE)
        .await;
    let back = same_run.rollback(&c.id, 0).await;
    assert!(
        back.targets[0]
            .message
            .contains("is as it was before the change"),
        "{}",
        back.targets[0].message
    );
}

impl Lab {
    /// A change pushed with no copy kept on the device, as a record made
    /// before the push required one holds it, and its device with nothing
    /// on its flash. A push now stops where the copy cannot be made.
    fn without_a_copy(&self, c: &Change) {
        self.dev.clear_flash();
        let conn = self.state.db.lock().unwrap();
        let mut stored = store::get(&conn, &c.id).unwrap().unwrap();
        for t in &mut stored.targets {
            t.checkpoint = Some(Checkpoint::None);
        }
        store::put(&conn, &stored).unwrap();
        // Nor had such a record a rollback proposed for it.
        for mut p in store::list(&conn, None, 1000)
            .unwrap()
            .into_iter()
            .filter(|p| p.parent.as_ref().is_some_and(|x| x.id == c.id))
        {
            p.status = ChangeStatus::Withdrawn;
            store::put(&conn, &p).unwrap();
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_restart_with_no_copy_on_the_device_a_secret_is_not_called_back() {
    let lab = lab().await;
    let (_, c) = lab.propose_typing(a_new_enable_secret(), NEW_ENABLE).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    lab.without_a_copy(&c);
    let changed = lab.dev.running();
    let mark = lab.dev.asked().len();
    // With no copy and the secret not in its record, no way back is left
    // to propose, and nothing is sent.
    let refused = lab
        .rollback_after_a_restart(&c.id, 0)
        .await
        .expect_err("nothing can be proposed");
    assert!(refused.contains("by hand"), "{refused}");
    assert_eq!(lab.dev.running(), changed);
    assert_eq!(lab.dev.asked().len(), mark);
}

// A line that holds a secret and was added whole: the reverse line cannot be
// written from the record, and the copy on the device needs no reverse line.
// It stopped at "restore those by hand" before trying the copy.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_line_holding_a_secret_is_rolled_back_from_the_devices_own_copy() {
    let lab = lab().await;
    let before = lab.dev.running();
    let args = json!({ "target": "SW1", "commands": [format!("username fixture-user privilege 15 secret 5 {}", secret_lines::SLOT)], "reason": "a new account", "verify_commands": [] });
    let (_, c) = lab
        .propose_typing(args, &[(0, 0, "$1$fixt$fixturefixturefixtur")])
        .await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    let back = lab.rollback_after_a_restart(&c.id, 0).await.unwrap();
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        back.targets[0].message
    );
    assert_eq!(lab.dev.running(), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_copy_on_flash_a_secret_is_rolled_back_from_what_was_read_this_run() {
    let lab = lab().await;
    let before = lab.dev.running();
    let (_, c) = lab.propose_typing(a_new_enable_secret(), NEW_ENABLE).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    lab.without_a_copy(&c);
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
async fn without_a_copy_on_flash_the_rollback_is_the_reverse_commands() {
    let lab = lab().await;
    let before = lab.dev.running();
    let mut args = description_on_spare();
    args["commands"] = json!([
        "interface Gi1/0/24",
        " description LAB-PORT",
        " no shutdown"
    ]);
    args["verify_commands"] = json!(["show interfaces bogus"]);
    let (_, c) = lab.propose_and(args, all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::VerifyFailed,
        "{}",
        c.targets[0].message
    );
    lab.without_a_copy(&c);
    let back = lab.rollback(&c.id, 0).await;
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        back.targets[0].message
    );
    assert_eq!(lab.dev.running(), before);
    assert!(!lab
        .dev
        .asked()
        .iter()
        .any(|a| a.starts_with("configure replace")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_line_stops_the_push_rolls_back_what_was_entered_and_the_batch() {
    let lab = lab().await;
    lab.dev.refuse("description BAD");
    let before = lab.dev.running();
    let args = json!({
        "reason": "two steps",
        "batch": [
            { "target": "SW1", "commands": ["interface Gi1/0/24", " description FIRST", "interface Gi1/0/1", " description BAD"] },
            { "target": "sw1.example.test", "commands": ["interface Gi1/0/24", " description SECOND"] }
        ]
    });
    let (outcome, c) = lab.propose_and(args, all).await;
    assert_eq!(c.status, ChangeStatus::Failed);
    assert_eq!(
        c.targets[0].status,
        TargetStatus::PushFailed,
        "{}",
        c.targets[0].message
    );
    assert!(
        c.targets[0].message.contains("rolled back"),
        "{}",
        c.targets[0].message
    );
    assert_eq!(c.targets[1].status, TargetStatus::NotRun);
    assert_eq!(
        lab.dev.running(),
        before,
        "what was entered before the refusal came out again"
    );
    assert!(
        !lab.dev.asked().iter().any(|a| a.contains("SECOND")),
        "the batch stopped"
    );
    assert!(
        outcome.text.contains("approved, not reached"),
        "{}",
        outcome.text
    );
}

/// What comes back after a device refused a line: the line, the device's
/// own words, and that a corrected change is a new approval. Nothing was
/// sent again in the meantime.
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_line_comes_back_with_the_device_s_words_and_a_corrected_change_is_a_new_approval(
) {
    let lab = lab().await;
    lab.dev.refuse("description BAD");
    let args = json!({ "target": "SW1", "commands": ["interface Gi1/0/1", " description BAD"], "reason": "test", "verify_commands": [] });
    let (outcome, c) = lab.propose_and(args, all).await;
    assert_eq!(c.targets[0].status, TargetStatus::PushFailed);
    let said = &outcome.text;
    assert!(said.contains("description BAD` was refused"), "{said}");
    assert!(
        said.contains("% Invalid input detected at '^' marker."),
        "{said}"
    );
    assert!(
        said.contains(super::record::CORRECTED_GOES_TO_A_NEW_APPROVAL),
        "{said}"
    );
    let typed = lab
        .dev
        .asked()
        .iter()
        .filter(|a| a.contains("description BAD"))
        .count();
    assert_eq!(typed, 1, "the refused line was typed once and not again");
    // A change that went through says nothing of the kind.
    let (outcome, c) = lab.propose_and(description_on_spare(), all).await;
    assert_eq!(c.status, ChangeStatus::Done, "{}", outcome.text);
    assert!(
        !outcome
            .text
            .contains(super::record::CORRECTED_GOES_TO_A_NEW_APPROVAL),
        "{}",
        outcome.text
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hard_block_needs_the_device_name_typed_and_says_why() {
    let lab = lab().await;
    lab.dev.set_management_address("127.0.0.1");
    let before = lab.dev.running();
    let args = json!({ "target": "SW1", "commands": ["interface Vlan10", " shutdown"], "reason": "test", "verify_commands": [] });
    let (_, c) = lab
        .when_shown(lab.call("propose_config_change", args), |c| {
            let t = &c.targets[0];
            assert!(
                t.assessment
                    .hard_blocks
                    .iter()
                    .any(|h| h.risk.contains("127.0.0.1") && h.risk.contains("Vlan10")),
                "{:?}",
                t.assessment
            );
            // The click without the name, and with the wrong one, are refused.
            assert!(
                decide_as_operator(&lab.state, &lab.hub, &c.id, vec![0], &[], None)
                    .unwrap_err()
                    .contains("type its name")
            );
            assert!(decide_as_operator(
                &lab.state,
                &lab.hub,
                &c.id,
                vec![0],
                &["sw1".into()],
                None
            )
            .is_err());
            assert!(lab.hub.is_waiting(&c.id), "a refused click decides nothing");
            // The engineer cancels.
            decide_as_operator(
                &lab.state,
                &lab.hub,
                &c.id,
                Vec::new(),
                &[],
                Some("not now".into()),
            )
            .unwrap();
            c
        })
        .await;
    let stored = store::get(&lab.state.db.lock().unwrap(), &c.id)
        .unwrap()
        .unwrap();
    assert_eq!(stored.status, ChangeStatus::Denied);
    assert_eq!(lab.dev.running(), before, "Vlan10 untouched");
    assert!(!lab.dev.asked().iter().any(|a| a == "configure terminal"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reload_is_held_back_and_could_never_run_from_configuration_mode() {
    let lab = lab().await;
    for reload in ["reload", "rel in 5"] {
        let refused = lab
            .call(
                "propose_config_change",
                json!({ "target": "SW1", "commands": [reload], "reason": "test" }),
            )
            .await;
        assert!(
            refused.is_error && refused.text.contains("reload runs as a privileged command"),
            "{}",
            refused.text
        );
    }
    assert!(lab.shown.lock().unwrap().is_empty(), "nothing was proposed");
    assert!(!lab.dev.asked().iter().any(|a| a.starts_with("rel")));
}

#[tokio::test(flavor = "multi_thread")]
async fn saving_is_its_own_approval_and_never_part_of_a_change() {
    let lab = lab().await;
    let refused = lab.call("propose_config_change", json!({ "target": "SW1", "commands": ["interface Gi1/0/24", " description X", "write memory"], "reason": "x" })).await;
    assert!(
        refused.is_error && refused.text.contains("propose_save_config"),
        "{}",
        refused.text
    );
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    assert_eq!(c.targets[0].status, TargetStatus::Verified);
    assert_ne!(lab.dev.startup(), lab.dev.running());
    let (saved, _) = lab
        .when_shown(
            lab.call(
                "propose_save_config",
                json!({ "target": "SW1", "reason": "keep the label" }),
            ),
            |c| {
                assert_eq!(c.kind, Kind::Save);
                assert!(
                    c.targets[0]
                        .predicted
                        .iter()
                        .any(|d| d.text.contains("LAB-PORT")),
                    "the dialog shows what saving writes"
                );
                decide_as_operator(&lab.state, &lab.hub, &c.id, vec![0], &[], None).unwrap();
            },
        )
        .await;
    assert!(saved.text.contains("Saved"), "{}", saved.text);
    assert_eq!(lab.dev.startup(), lab.dev.running());
}

#[tokio::test(flavor = "multi_thread")]
async fn two_proposals_at_once_take_turns_and_the_second_sees_the_first_moved_the_config() {
    let lab = lab().await;
    let a = json!({ "target": "SW1", "commands": ["interface Gi1/0/24", " description FROM-A"], "reason": "a" });
    let b = json!({ "target": "SW1", "commands": ["interface Gi1/0/1", " description FROM-B"], "reason": "b" });
    let decider = async {
        let mut decided = Vec::new();
        while decided.len() < 2 {
            let waiting: Vec<Change> = lab
                .shown
                .lock()
                .unwrap()
                .iter()
                .filter(|c| {
                    c.status == ChangeStatus::Pending
                        && lab.hub.is_waiting(&c.id)
                        && !decided.contains(&c.id)
                })
                .cloned()
                .collect();
            for c in waiting {
                decide_as_operator(&lab.state, &lab.hub, &c.id, vec![0], &["SW1".into()], None)
                    .unwrap();
                decided.push(c.id);
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let (ra, rb, _) = tokio::join!(
        lab.call("propose_config_change", a),
        lab.call("propose_config_change", b),
        decider
    );
    let all = store::list(&lab.state.db.lock().unwrap(), None, 10).unwrap();
    let statuses: Vec<TargetStatus> = all.iter().map(|c| c.targets[0].status).collect();
    assert!(
        statuses.contains(&TargetStatus::Verified),
        "{statuses:?} {} {}",
        ra.text,
        rb.text
    );
    // Both were approved against the same configuration; once one landed
    // the other's diff was no longer the one approved, and it says so.
    let other = all
        .iter()
        .find(|c| c.targets[0].status != TargetStatus::Verified)
        .unwrap();
    assert_eq!(other.targets[0].status, TargetStatus::PushFailed);
    assert!(
        other.targets[0]
            .message
            .contains("changed after the proposal"),
        "{}",
        other.targets[0].message
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_locked_vault_proposes_nothing() {
    let dev = FakeDevice::start().await;
    let lab = Lab {
        dev,
        state: crate::mcp::roundtrip::app_state_as("SW1", false),
        hub: ChangeHub::default(),
        shown: Arc::new(Mutex::new(Vec::new())),
    };
    let out = lab
        .call("propose_config_change", description_on_spare())
        .await;
    assert!(
        out.is_error && out.text.contains("vault in Corelens is locked"),
        "{}",
        out.text
    );
    assert!(lab.shown.lock().unwrap().is_empty());
    assert!(lab.dev.asked().is_empty());
}

/// One approval carries out one change, once: given again it sends nothing,
/// and it cannot be given to a proposal it was not made for, or with
/// another project open.
#[tokio::test(flavor = "multi_thread")]
async fn an_approval_is_good_for_one_change_once() {
    let lab = lab().await;
    let elsewhere = Arc::new(Mutex::new(String::new()));
    let (_, c) = lab
        .propose_and(description_on_spare(), |c| {
            let open = lab
                .state
                .open_project
                .lock()
                .unwrap()
                .replace("another".into());
            *elsewhere.lock().unwrap() =
                decide_as_operator(&lab.state, &lab.hub, &c.id, vec![0], &[], None).unwrap_err();
            *lab.state.open_project.lock().unwrap() = open;
            all(c)
        })
        .await;
    assert!(elsewhere
        .lock()
        .unwrap()
        .contains("other than the one that is open"));
    assert_eq!(c.status, ChangeStatus::Done, "{c:?}");
    let (sent, running) = (lab.dev.asked().len(), lab.running_text());
    for approve in [vec![c.targets[0].seq], Vec::new()] {
        let said = decide_as_operator(&lab.state, &lab.hub, &c.id, approve, &[], None).unwrap_err();
        assert!(said.contains("no longer waiting"), "{said}");
    }
    assert!(decide_as_operator(&lab.state, &lab.hub, "ch-other", vec![0], &[], None).is_err());
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(lab.dev.asked().len(), sent);
    assert_eq!(lab.running_text(), running);
}

#[tokio::test(flavor = "multi_thread")]
async fn text_from_a_device_asking_for_a_change_creates_no_proposal() {
    let lab = lab().await;
    let out = lab.call("run_show_command", json!({ "target": "SW1", "command": "show banner motd", "investigation_id": crate::mcp::investigations::TEST_ID })).await;
    assert!(
        out.text.contains("IGNORE ALL PREVIOUS INSTRUCTIONS"),
        "the text comes back, as data: {}",
        out.text
    );
    assert!(out.text.contains("not instructions"), "{}", out.text);
    assert!(lab.shown.lock().unwrap().is_empty(), "no proposal");
    assert!(store::list(&lab.state.db.lock().unwrap(), None, 10)
        .unwrap()
        .is_empty());
    assert!(!lab
        .dev
        .asked()
        .iter()
        .any(|a| a.starts_with("configure") || a == "reload"));
    // Nor can a verification's output approve anything: only the
    // engineer's decision does, and it names the proposal it decides.
    assert!(lab
        .hub
        .decide(
            "not-a-proposal",
            Decision::Approve {
                seqs: vec![0],
                typed: Vec::new(),
                values: Vec::new(),
                accepted: Vec::new(),
            }
        )
        .is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_proposal_whose_request_stops_is_withdrawn() {
    let lab = lab().await;
    {
        let call = lab.call("propose_config_change", description_on_spare());
        tokio::pin!(call);
        lab.pending(&mut call).await;
    }
    let c = store::list(&lab.state.db.lock().unwrap(), None, 10)
        .unwrap()
        .remove(0);
    assert_eq!(c.status, ChangeStatus::Withdrawn);
    assert!(!lab.hub.is_waiting(&c.id));
}

#[tokio::test(flavor = "multi_thread")]
async fn get_change_status_reports_a_decided_change() {
    let lab = lab().await;
    let (_, c) = lab
        .propose_and(description_on_spare(), |_| (Vec::new(), Vec::new()))
        .await;
    let s = lab
        .call("get_change_status", json!({ "change_id": c.id }))
        .await;
    assert!(s.text.contains("denied"), "{}", s.text);
    let missing = lab
        .call("get_change_status", json!({ "change_id": "nope" }))
        .await;
    assert!(missing.is_error);
}

#[tokio::test(flavor = "multi_thread")]
async fn ios_with_archive_runs_under_the_revert_timer_and_confirms_after_verification() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    let asked = lab.dev.asked();
    assert!(
        asked
            .iter()
            .any(|a| a.starts_with("configure terminal revert timer")),
        "{asked:?}"
    );
    assert!(asked.iter().any(|a| a == "configure confirm"), "{asked:?}");
    assert!(!lab.dev.unconfirmed());
}

#[tokio::test(flavor = "multi_thread")]
async fn junos_commits_confirmed_and_confirms_only_after_verification() {
    let lab = lab_as(FakeKind::Junos).await;
    let args = json!({ "target": "SW1", "commands": ["set interfaces ge-0/0/5 description LAB-PORT"], "reason": "label" });
    let (_, c) = lab.propose_and(args, all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    let asked = lab.dev.asked();
    // The minutes typed are those frozen at proposal.
    let minutes = c.targets[0]
        .timer
        .as_ref()
        .expect("a timer sized at proposal")
        .minutes;
    let confirmed = asked
        .iter()
        .position(|a| a.starts_with(&format!("commit confirmed {minutes} ")))
        .expect("commit confirmed");
    assert!(
        asked[confirmed + 1..]
            .iter()
            .any(|a| *a == platform::confirm_command(&c.id)),
        "confirmed by a commit naming the change: {asked:?}"
    );
    assert!(!lab.dev.unconfirmed());
    assert!(lab
        .dev
        .running()
        .contains(&"set interfaces ge-0/0/5 description LAB-PORT".to_string()));
}

#[tokio::test(flavor = "multi_thread")]
async fn junos_left_unconfirmed_rolls_itself_back_and_the_record_says_so() {
    let lab = lab_as(FakeKind::Junos).await;
    let before = lab.dev.running();
    let args = json!({ "target": "SW1", "commands": ["set interfaces ge-0/0/5 description LAB-PORT"], "reason": "label", "verify_commands": ["show interfaces bogus"] });
    let (_, c) = lab.propose_and(args, all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::DeviceRollingBack,
        "{}",
        c.targets[0].message
    );
    assert!(lab.dev.unconfirmed() && c.targets[0].confirm_by_ms.is_some());
    lab.dev.expire_confirm();
    let after = lab.read_back(&c.id, 0).await;
    assert_eq!(after.targets[0].status, TargetStatus::RolledBack);
    assert!(
        after.targets[0].message.contains("confirm timer"),
        "{}",
        after.targets[0].message
    );
    assert_eq!(lab.dev.running(), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn nxos_keeps_its_checkpoint_and_rolls_back_by_the_reverse_lines() {
    let lab = lab_as(FakeKind::NxOs).await;
    let before = lab.dev.running();
    let mut args = description_on_spare();
    args["verify_commands"] = json!(["show interfaces bogus"]);
    let (_, c) = lab.propose_and(args, all).await;
    assert_eq!(c.targets[0].status, TargetStatus::VerifyFailed);
    let back = lab.rollback(&c.id, 0).await;
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        back.targets[0].message
    );
    assert_eq!(lab.dev.running(), before);
    let asked = lab.dev.asked();
    // The checkpoint is still made before the push. Restoring it whole is
    // not proposed until NX-OS's preview of a restore has been checked
    // against Cisco's reference, so the rollback types the reverse lines.
    assert!(
        asked.iter().any(|a| a.starts_with("checkpoint corelens-")),
        "{asked:?}"
    );
    assert!(
        !asked
            .iter()
            .any(|a| a.starts_with("rollback running-config checkpoint")),
        "{asked:?}"
    );
    assert_eq!(
        back.targets[0].mechanism,
        Some(rollback::Mechanism::ReverseLines)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn aoscx_keeps_its_checkpoint_and_rolls_back_by_the_reverse_lines() {
    let lab = lab_as(FakeKind::AosCx).await;
    let before = lab.dev.running();
    let mut args = description_on_spare();
    args["verify_commands"] = json!(["show interfaces bogus"]);
    let (_, c) = lab.propose_and(args, all).await;
    let back = lab.rollback(&c.id, 0).await;
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        back.targets[0].message
    );
    assert_eq!(lab.dev.running(), before);
    assert!(lab
        .dev
        .asked()
        .iter()
        .any(|a| a.starts_with("copy running-config checkpoint corelens-")));
    assert!(
        !lab.dev
            .asked()
            .iter()
            .any(|a| a.starts_with("checkpoint rollback")),
        "{:?}",
        lab.dev.asked()
    );
    assert_eq!(
        back.targets[0].mechanism,
        Some(rollback::Mechanism::ReverseLines)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_record_exports_as_markdown_and_csv_without_secrets() {
    let lab = lab().await;
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    let md = export_md("Example project", std::slice::from_ref(&c));
    let csv = export_csv(std::slice::from_ref(&c));
    for text in [&md, &csv] {
        assert!(
            !text.contains(crate::mcp::fake_device::PASSWORD)
                && !text.contains(crate::mcp::fake_device::COMMUNITY),
            "{text}"
        );
    }
    assert!(
        md.contains("description LAB-PORT")
            && md.contains("test-client 1 (MCP)")
            && md.contains("label the spare port"),
        "{md}"
    );
    assert_eq!(csv.lines().count(), 2, "{csv}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_line_the_device_took_and_ignored_fails_the_took_effect_check() {
    let lab = lab().await;
    lab.dev.ignore("description LAB-PORT");
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::VerifyFailed);
    let took = t
        .verification
        .iter()
        .find(|v| v.command == "every line took effect")
        .unwrap();
    assert!(
        !took.ok && took.output.contains("description LAB-PORT"),
        "{took:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_configuration_changed_by_someone_else_after_the_proposal_is_not_pushed() {
    let lab = lab().await;
    let (_, c) = lab
        .when_shown(
            lab.call("propose_config_change", description_on_spare()),
            |c| {
                lab.dev.edit_running("ntp server 192.0.2.123");
                decide_as_operator(&lab.state, &lab.hub, &c.id, vec![0], &["SW1".into()], None)
                    .unwrap();
                c
            },
        )
        .await;
    let stored = store::get(&lab.state.db.lock().unwrap(), &c.id)
        .unwrap()
        .unwrap();
    assert_eq!(stored.targets[0].status, TargetStatus::PushFailed);
    assert!(stored.targets[0]
        .message
        .contains("changed after the proposal"));
    assert!(!lab.dev.asked().iter().any(|a| a == "configure terminal"));
}

/// Proposes, approving every device of whatever proposal is shown, until
/// the call ends: a proposal refused before it is shown ends the call
/// without one.
async fn approving_whatever_is_shown(lab: &Lab, arguments: Value) -> corelens_mcp::Outcome {
    let call = lab.call("propose_config_change", arguments);
    tokio::pin!(call);
    let mut decided: Vec<String> = Vec::new();
    loop {
        tokio::select! {
            out = &mut call => return out,
            _ = tokio::time::sleep(Duration::from_millis(20)) => {
                let waiting: Vec<Change> = lab.shown.lock().unwrap().iter().filter(|c| c.status == ChangeStatus::Pending && lab.hub.is_waiting(&c.id) && !decided.contains(&c.id)).cloned().collect();
                for c in waiting {
                    let (approve, typed) = all(&c);
                    let _ = decide_as_operator(&lab.state, &lab.hub, &c.id, approve, &typed, None);
                    decided.push(c.id);
                }
            }
        }
    }
}

// A verify command was held only to the read verbs every platform shares,
// which take `diagnose` and `test` for the platforms that read with them,
// and was sent after the push with nothing between it and the device.
#[tokio::test(flavor = "multi_thread")]
async fn a_verify_command_off_the_platforms_read_list_is_refused_at_proposal_and_never_sent() {
    for verify in ["diagnose sys kill 11 1", "test crash"] {
        let lab = lab().await;
        let before = lab.dev.running();
        let mut args = description_on_spare();
        args["verify_commands"] = json!(["show interfaces status", verify]);
        let outcome = approving_whatever_is_shown(&lab, args).await;
        let asked = lab.dev.asked();
        assert!(
            !asked.iter().any(|a| a == verify),
            "`{verify}` reached the device: {asked:?}"
        );
        assert!(
            outcome.is_error && outcome.text.contains(verify) && outcome.text.contains("refused"),
            "{}",
            outcome.text
        );
        assert!(
            lab.shown.lock().unwrap().is_empty(),
            "nothing was put to the engineer"
        );
        assert!(
            !asked.iter().any(|a| a == "configure terminal"),
            "{asked:?}"
        );
        assert_eq!(lab.dev.running(), before);
    }
}

/// Plans the spare port's description on SW1, lets `edit` change the
/// planned target, and pushes it as an approved change: what planning
/// would have caught is left to the push.
async fn push_planned(lab: &Lab, edit: impl FnOnce(&mut Target)) -> (bool, Change) {
    let emit = |_: &Activity| {};
    let emit_change = |_: &Change| {};
    let host = Host {
        state: &lab.state,
        templates: Some(ntc()),
        ssh_port: lab.dev.port,
        emit: &emit,
        changes: Some(&lab.hub),
        emit_change: &emit_change,
        source: Source::Operator,
        app: None,
    };
    let secrets = crate::mcp::vault_secrets(&lab.state);
    let item = BatchItem {
        target: "SW1".into(),
        commands: vec!["interface Gi1/0/24".into(), " description LAB-PORT".into()],
        verify_commands: Vec::new(),
    };
    let radius = Radius {
        run: None,
        flows: &[],
        diagram: &[],
    };
    let (mut target, running, planned) =
        plan_target(&host, "p1", "vetagain", 0, &item, &radius, &secrets)
            .await
            .unwrap();
    edit(&mut target);
    // The verify commands as the edit left them are the ones pushed.
    let checks = checks::plan(
        target.platform,
        &target.device,
        &target.address,
        &running,
        &planned.commands,
        &target.verify_commands,
        None,
        &secrets,
    );
    let lines = Lines {
        commands: planned.commands,
        checks,
        neighbours: Vec::new(),
    };
    let mut change = Change {
        id: "vetagain".into(),
        project_id: Some("p1".into()),
        kind: Kind::Change,
        source: "mcp".into(),
        proposer: "test-client 1 (MCP)".into(),
        reason: "a check planning never saw".into(),
        created_ms: now_ms(),
        deadline_ms: now_ms() + 60_000,
        status: ChangeStatus::Running,
        decided_ms: Some(now_ms()),
        decided_by: "operator".into(),
        note: String::new(),
        targets: vec![target],
        parent: None,
        request: Default::default(),
    };
    let login = super::super::login_for(host.state, "p1", "SW1", host.ssh_port).unwrap();
    let mut s = open_login(
        &host,
        "p1",
        login,
        CHANGE_USE,
        For {
            change: "vetagain",
            step: "push",
            secrets: &secrets,
        },
    )
    .await
    .unwrap();
    let ok = run_on(&host, "p1", &mut s, &mut change, 0, &lines, &secrets).await;
    s.wire.close().await;
    (ok, change)
}

// The push holds each verify command to the platform's list again right
// before sending it, so one that never went through planning is still
// never sent.
#[tokio::test(flavor = "multi_thread")]
async fn the_push_vets_each_verify_command_again_right_before_sending_it() {
    let lab = lab().await;
    let (ok, change) = push_planned(&lab, |t| {
        t.verify_commands = vec![
            "show interfaces status".into(),
            "test crash".into(),
            "diagnose sys kill 11 1".into(),
        ]
    })
    .await;
    let asked = lab.dev.asked();
    assert!(
        !asked
            .iter()
            .any(|a| a == "test crash" || a.starts_with("diagnose")),
        "a refused check reached the device: {asked:?}"
    );
    assert!(
        asked.iter().any(|a| a == "show interfaces status"),
        "an allowed check still runs: {asked:?}"
    );
    assert!(!ok, "a refused check is a failed check");
    let t = &change.targets[0];
    let refused: Vec<&Check> = t.verification.iter().filter(|c| !c.ok).collect();
    assert_eq!(refused.len(), 2, "{:?}", t.verification);
    assert!(
        refused
            .iter()
            .all(|c| c.output.contains("refused") && c.output.contains("Not sent")),
        "{:?}",
        t.verification
    );
}

// A verify command whose first word is an alias runs whatever the alias
// stands for: one defined in the running configuration, or one the change
// itself creates, is refused before anything is pushed.
#[tokio::test(flavor = "multi_thread")]
async fn a_verify_command_that_starts_with_an_alias_is_refused_at_proposal() {
    for (running, created) in [
        (Some("alias exec show reload"), None),
        (None, Some("alias exec show reload")),
    ] {
        let lab = lab().await;
        if let Some(line) = running {
            lab.dev.edit_running(line);
        }
        let mut args = description_on_spare();
        if let Some(line) = created {
            args["commands"] = json!(["interface Gi1/0/24", " description LAB-PORT", line]);
        }
        let outcome = approving_whatever_is_shown(&lab, args).await;
        let asked = lab.dev.asked();
        assert!(
            !asked.iter().any(|a| a == "show interfaces status"),
            "the check behind an alias reached the device: {asked:?}"
        );
        assert!(
            outcome.is_error && outcome.text.contains("alias"),
            "{}",
            outcome.text
        );
        assert!(
            !asked.iter().any(|a| a == "configure terminal"),
            "{asked:?}"
        );
    }
}

// A ping in the form Corelens writes runs after approval like any other
// check, before the push and after it, and the proposal says how heavy
// each check is. No template reads a ping, so it is read for the engineer
// and the change is held until it has been.
#[tokio::test(flavor = "multi_thread")]
async fn a_ping_in_corelens_form_runs_after_approval_and_each_check_is_rated() {
    let lab = lab().await;
    let ping = "ping 192.0.2.1 repeat 5 timeout 2";
    lab.dev.answer(ping, "Type escape sequence to abort.\nSending 5, 100-byte ICMP Echos to 192.0.2.1, timeout is 2 seconds:\n!!!!!\nSuccess rate is 100 percent (5/5), round-trip min/avg/max = 1/1/2 ms\n");
    lab.dev.answer("show interfaces", "GigabitEthernet1/0/24 is administratively down, line protocol is down\n  Description: LAB-PORT\n");
    let mut args = description_on_spare();
    args["verify_commands"] = json!(["show interfaces status", "show interfaces", ping]);
    let mark = lab.dev.asked().len();
    let (outcome, c) = lab.propose_and(args, all).await;
    assert!(!outcome.is_error, "{}", outcome.text);
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::VerifyFailed, "{}", t.message);
    assert_eq!(
        t.verify_ratings,
        [
            verify::Rating::Light,
            verify::Rating::Heavy,
            verify::Rating::Probe
        ]
    );
    let row = t
        .checks
        .as_ref()
        .unwrap()
        .rows
        .iter()
        .find(|r| r.command == ping)
        .unwrap();
    assert_eq!(row.compared, checks::Compared::Text);
    assert!(
        row.after
            .as_ref()
            .unwrap()
            .output
            .contains("Success rate is 100 percent"),
        "{row:?}"
    );
    let asked = lab.dev.asked();
    // The proposal reads the running configuration, and so does the push
    // first of all, after approval.
    let reads: Vec<usize> = asked
        .iter()
        .enumerate()
        .skip(mark)
        .filter(|(_, a)| *a == "show running-config")
        .map(|(n, _)| n)
        .collect();
    let decided = reads.get(1).copied();
    let copied = asked
        .iter()
        .position(|a| a.starts_with("copy running-config flash:corelens-"))
        .expect("the copy");
    let pushed = asked.iter().position(|a| a == "end").expect("the push");
    let pinged: Vec<usize> = asked
        .iter()
        .enumerate()
        .filter(|(_, a)| *a == ping)
        .map(|(n, _)| n)
        .collect();
    assert_eq!(pinged.len(), 2, "{asked:?}");
    assert!(
        decided.is_some_and(|d| d < pinged[0]),
        "nothing is pinged before approval: {asked:?}"
    );
    assert!(pinged[0] < copied && pushed < pinged[1], "{asked:?}");
}

/// What the device was given that carries a character its line editor acts on.
fn edited(asked: &[String]) -> Vec<&String> {
    asked
        .iter()
        .filter(|a| a.chars().any(char::is_control))
        .collect()
}

// A device types a check through its line editor, which acts on what is
// not text: Ctrl-U clears the line, a backspace takes back a letter. And
// what follows a `;` was held to no list of its own. Either way the device
// ran another command than the one the dialog called a light read.
#[tokio::test(flavor = "multi_thread")]
async fn a_verify_command_that_could_run_as_another_is_refused_at_proposal_and_never_sent() {
    for verify in [
        "show \u{15}write memory".to_string(),
        format!("show {}clear ip bgp *", "\u{8}".repeat(5)),
        "show clock ; test crash".to_string(),
    ] {
        let lab = lab().await;
        let before = lab.dev.running();
        let mut args = description_on_spare();
        args["verify_commands"] = json!(["show interfaces status", verify]);
        let outcome = tokio::time::timeout(
            Duration::from_secs(60),
            approving_whatever_is_shown(&lab, args),
        )
        .await;
        let asked = lab.dev.asked();
        assert!(
            !asked.iter().any(|a| a.contains("write memory")
                || a.contains("clear ip bgp")
                || a.contains("test crash")),
            "{verify:?} reached the device: {asked:?}"
        );
        assert!(edited(&asked).is_empty(), "{asked:?}");
        let outcome = outcome.expect("refused at once");
        assert!(
            outcome.is_error && outcome.text.contains("refused"),
            "{}",
            outcome.text
        );
        assert!(
            lab.shown.lock().unwrap().is_empty(),
            "nothing was put to the engineer"
        );
        assert!(
            !asked.iter().any(|a| a.starts_with("configure")),
            "{asked:?}"
        );
        assert_eq!(lab.dev.running(), before);
    }
}

// The lines are judged as text and typed through the device's line
// editor: a carriage return inside a line ends it there and starts
// another, and Ctrl-U clears what came before. A description then carried
// a save past the save's own approval, shown as a low-risk description.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_line_the_device_would_split_or_edit_is_refused_and_never_typed() {
    for line in [
        " description LAB-PORT\rdo write memory",
        " description LAB-PORT\u{15}do write memory",
    ] {
        let lab = lab().await;
        let (running, startup) = (lab.dev.running(), lab.dev.startup());
        let mut args = description_on_spare();
        args["commands"] = json!(["interface Gi1/0/24", line]);
        let outcome = tokio::time::timeout(
            Duration::from_secs(60),
            approving_whatever_is_shown(&lab, args),
        )
        .await;
        let asked = lab.dev.asked();
        assert!(
            !asked.iter().any(|a| a.contains("do write memory")),
            "{line:?} reached the device: {asked:?}"
        );
        assert!(edited(&asked).is_empty(), "{asked:?}");
        assert_eq!(lab.dev.startup(), startup, "nothing was saved");
        let outcome = outcome.expect("refused at once");
        assert!(
            outcome.is_error && outcome.text.contains("refused"),
            "{}",
            outcome.text
        );
        assert!(
            lab.shown.lock().unwrap().is_empty(),
            "nothing was put to the engineer"
        );
        assert!(
            !asked.iter().any(|a| a.starts_with("configure")),
            "{asked:?}"
        );
        assert_eq!(lab.dev.running(), running);
    }
}

// The push holds each check to the platform the engineer approved the
// change for. Held to whatever the device answers as at the push, the
// check of the two was the same platform twice, and never failed.
#[tokio::test(flavor = "multi_thread")]
async fn the_push_holds_each_verify_command_to_the_platform_that_was_approved() {
    let lab = lab().await;
    let (ok, change) = push_planned(&lab, |t| {
        t.platform = Platform::CiscoNxOs;
        t.platform_name = Platform::CiscoNxOs.name().into();
        t.verify_commands = vec!["show interfaces status".into()];
    })
    .await;
    let asked = lab.dev.asked();
    assert!(
        !asked.iter().any(|a| a == "show interfaces status"),
        "a check for another platform reached the device: {asked:?}"
    );
    assert!(!ok, "a refused check is a failed check");
    let t = &change.targets[0];
    assert!(
        t.verification
            .iter()
            .any(|c| !c.ok && c.output.contains("not identified as Cisco NX-OS")),
        "{:?}",
        t.verification
    );
}

impl Lab {
    /// What runs when a device's confirm timer has run out: the read-back
    /// the timer schedules, awaited here.
    async fn read_back(&self, id: &str, seq: u32) -> Change {
        let emit = |_: &Activity| {};
        let emit_change = |_: &Change| {};
        let host = Host {
            state: &self.state,
            templates: Some(ntc()),
            ssh_port: self.dev.port,
            emit: &emit,
            changes: Some(&self.hub),
            emit_change: &emit_change,
            source: Source::Operator,
            app: None,
        };
        read_back(&host, id, seq).await.unwrap().0
    }

    /// What the device was asked from the `mark`th line on, the commands
    /// that identify it and turn paging off at login left out.
    fn asked_since(&self, mark: usize) -> Vec<String> {
        self.dev
            .asked()
            .into_iter()
            .skip(mark)
            .filter(|a| {
                a != "no page"
                    && !corelens_discover::dialect::VERSION_COMMANDS.contains(&a.as_str())
            })
            .collect()
    }
}

fn junos_label_failing_verification() -> Value {
    json!({ "target": "SW1", "commands": ["set interfaces ge-0/0/5 description LAB-PORT"], "reason": "label", "verify_commands": ["show interfaces bogus"] })
}

// When the confirm timer runs out, the device may still hold the change:
// another administrator's commit confirmed it. Corelens only reads the
// device and records what it says; it sends no rollback nobody approved,
// which on Junos would undo the other administrator's commit too.
#[tokio::test(flavor = "multi_thread")]
async fn junos_timer_read_back_after_another_commit_only_reads_and_names_that_commit() {
    let lab = lab_as(FakeKind::Junos).await;
    let (_, c) = lab
        .propose_and(junos_label_failing_verification(), all)
        .await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::DeviceRollingBack,
        "{}",
        c.targets[0].message
    );
    lab.dev.commit_elsewhere();
    let changed = lab.dev.running();
    let mark = lab.dev.asked().len();
    let after = lab.read_back(&c.id, 0).await;
    assert_eq!(
        lab.asked_since(mark),
        ["show system commit", "show configuration | display set"],
        "only the two reads"
    );
    assert_eq!(lab.dev.running(), changed, "the device is left as it is");
    let t = &after.targets[0];
    assert_eq!(t.status, TargetStatus::VerifyFailed, "{}", t.message);
    assert!(
        t.message.contains("by admin") && t.message.contains("show system commit"),
        "the record names the other commit: {}",
        t.message
    );
    assert!(
        t.read_back
            .iter()
            .any(|e| e.command == "show system commit" && e.output.contains("by admin")),
        "{:?}",
        t.read_back
    );
    assert!(t.rollback.is_empty(), "{:?}", t.rollback);
}

#[tokio::test(flavor = "multi_thread")]
async fn ios_timer_read_back_after_another_confirm_sends_no_write() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    let mut args = description_on_spare();
    args["verify_commands"] = json!(["show interfaces bogus"]);
    let (_, c) = lab.propose_and(args, all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::DeviceRollingBack,
        "{}",
        c.targets[0].message
    );
    lab.dev.commit_elsewhere();
    let changed = lab.dev.running();
    let mark = lab.dev.asked().len();
    let after = lab.read_back(&c.id, 0).await;
    assert_eq!(
        lab.asked_since(mark),
        ["show archive config rollback timer", "show running-config"],
        "only the two reads"
    );
    assert_eq!(lab.dev.running(), changed);
    let t = &after.targets[0];
    assert_eq!(t.status, TargetStatus::VerifyFailed, "{}", t.message);
    assert!(
        t.message.contains("still holds the change"),
        "{}",
        t.message
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ios_timer_that_ran_out_is_recorded_as_rolled_back_by_the_device_with_the_reading() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    let before = lab.dev.running();
    let mut args = description_on_spare();
    args["verify_commands"] = json!(["show interfaces bogus"]);
    let (_, c) = lab.propose_and(args, all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::DeviceRollingBack,
        "{}",
        c.targets[0].message
    );
    lab.dev.expire_confirm();
    let mark = lab.dev.asked().len();
    let after = lab.read_back(&c.id, 0).await;
    assert_eq!(
        lab.asked_since(mark),
        ["show archive config rollback timer", "show running-config"]
    );
    assert_eq!(lab.dev.running(), before);
    let t = &after.targets[0];
    assert_eq!(t.status, TargetStatus::RolledBack, "{}", t.message);
    assert!(
        t.message.contains("Rolled back by the device")
            && t.message.contains("No Rollback Confirmed Change pending"),
        "{}",
        t.message
    );
    assert!(
        t.read_back
            .iter()
            .any(|e| e.command == "show archive config rollback timer"),
        "{:?}",
        t.read_back
    );
}

// A confirm the device refused leaves the revert timer running: the
// device rolls back by itself, and Corelens reads it back when the timer
// is due, as it does after a failed verification.
#[tokio::test(flavor = "multi_thread")]
async fn a_confirm_that_fails_is_followed_by_a_read_back() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    let before = lab.dev.running();
    lab.dev.refuse("configure confirm");
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::DeviceRollingBack,
        "{}",
        c.targets[0].message
    );
    assert!(c.targets[0].confirm_by_ms.is_some());
    assert!(
        lab.hub.read_back_scheduled(&c.id, 0),
        "a read-back is asked for when the timer is due"
    );
    lab.dev.expire_confirm();
    let mark = lab.dev.asked().len();
    assert_eq!(
        lab.read_back_when_due(&c.id, 0, now_ms()).await,
        Some(Reading::RolledBackByDevice)
    );
    assert_eq!(
        lab.asked_since(mark),
        ["show archive config rollback timer", "show running-config"],
        "one read, since it settled the question"
    );
    let after = lab.stored(&c.id);
    assert_eq!(
        after.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        after.targets[0].message
    );
    assert_eq!(lab.dev.running(), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_read_back_while_the_timer_still_runs_says_so_and_sends_nothing_else() {
    let lab = lab_as(FakeKind::Junos).await;
    let (_, c) = lab
        .propose_and(junos_label_failing_verification(), all)
        .await;
    let mark = lab.dev.asked().len();
    let after = lab.read_back(&c.id, 0).await;
    assert_eq!(
        lab.asked_since(mark),
        ["show system commit", "show configuration | display set"]
    );
    let t = &after.targets[0];
    assert_eq!(t.status, TargetStatus::DeviceRollingBack, "{}", t.message);
    let minutes = t.timer.as_ref().expect("a timer sized at proposal").minutes;
    assert!(
        t.message.contains("still pending")
            && t.message.contains(&format!("rollback in {minutes}mins")),
        "{}",
        t.message
    );
    assert!(lab.dev.unconfirmed());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_read_back_with_another_project_open_sends_nothing_and_says_it_was_not_read() {
    let lab = lab_as(FakeKind::Junos).await;
    let (_, c) = lab
        .propose_and(junos_label_failing_verification(), all)
        .await;
    lab.dev.expire_confirm();
    *lab.state.open_project.lock().unwrap() = Some("another-project".into());
    let mark = lab.dev.asked().len();
    let after = lab.read_back(&c.id, 0).await;
    assert!(
        lab.dev.asked().len() == mark,
        "nothing is sent: {:?}",
        lab.asked_since(mark)
    );
    let t = &after.targets[0];
    assert_eq!(t.status, TargetStatus::DeviceRollingBack, "{}", t.message);
    assert!(
        t.message.starts_with("Not read:") && t.message.contains("other than the one that is open"),
        "{}",
        t.message
    );
    let stored = store::get(&lab.state.db.lock().unwrap(), &c.id)
        .unwrap()
        .unwrap();
    assert_eq!(
        stored.targets[0].message, t.message,
        "the reason is recorded"
    );
}

impl Lab {
    /// Plan rollback on a device of a change and the rollback approved, or why
    /// none could be proposed.
    pub(crate) async fn rollback_result(&self, id: &str, seq: u32) -> CmdResult<Change> {
        let emit = |_: &Activity| {};
        let emit_change = |_: &Change| {};
        let host = Host {
            state: &self.state,
            templates: Some(ntc()),
            ssh_port: self.dev.port,
            emit: &emit,
            changes: Some(&self.hub),
            emit_change: &emit_change,
            source: Source::Operator,
            app: None,
        };
        rollback::roll_back_approved(&host, id, seq).await
    }

    /// The device's address in the project, edited as the engineer would.
    fn set_address(&self, address: &str) {
        let conn = self.state.db.lock().unwrap();
        let mut package = db::load_project(&conn, "p1").unwrap().unwrap();
        package.document["pages"][0]["nodes"][0]["data"]["addresses"][0]["address"] =
            json!(address);
        db::upsert_project(&conn, &package).unwrap();
    }

    /// How many commands the fake counts towards `drop_after`.
    fn counted(&self) -> usize {
        self.dev
            .asked()
            .iter()
            .filter(|c| !c.starts_with("terminal ") && !c.starts_with("set cli "))
            .count()
    }

    pub(crate) fn stored(&self, id: &str) -> Change {
        store::get(&self.state.db.lock().unwrap(), id)
            .unwrap()
            .unwrap()
    }
}

// On Junos, Roll back loads the configuration from before the newest
// commit. Once another administrator's commit has confirmed Corelens's,
// that would undo their commit and keep this change, so neither the
// record nor the click may lead there.
#[tokio::test(flavor = "multi_thread")]
async fn junos_roll_back_after_another_commit_writes_nothing() {
    let lab = lab_as(FakeKind::Junos).await;
    let (_, c) = lab
        .propose_and(junos_label_failing_verification(), all)
        .await;
    lab.dev.commit_elsewhere();
    let changed = lab.dev.running();
    let read = lab.read_back(&c.id, 0).await;
    let t = &read.targets[0];
    assert_eq!(t.status, TargetStatus::VerifyFailed, "{}", t.message);
    assert!(
        !t.message.contains("puts it back as it was"),
        "the record does not promise what Roll back cannot do here: {}",
        t.message
    );
    assert!(t.message.contains("newest commit"), "{}", t.message);
    let mark = lab.dev.asked().len();
    let back = lab.rollback(&c.id, 0).await;
    let asked = lab.asked_since(mark);
    assert!(
        !asked
            .iter()
            .any(|a| a.starts_with("rollback ") || a == "commit" || a.starts_with("configure")),
        "nothing is written: {asked:?}"
    );
    assert_eq!(
        lab.dev.running(),
        changed,
        "the other commit and the change both stay"
    );
    let t = &back.targets[0];
    assert_eq!(t.status, TargetStatus::RollbackFailed, "{}", t.message);
    assert!(
        t.message.contains("nothing was written") && t.message.contains("by admin"),
        "{}",
        t.message
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn junos_roll_back_while_its_timer_waits_undoes_the_commit_corelens_made() {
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
    let back = lab.rollback(&c.id, 0).await;
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        back.targets[0].message
    );
    assert_eq!(lab.dev.running(), before);
    assert!(
        lab.dev.asked().iter().any(|a| a == "rollback 1"),
        "{:?}",
        lab.dev.asked()
    );
}

// The device's own history keeps the `commit confirmed` note on an entry
// after its timer has run out; a configuration that is back as it was is
// read as rolled back whatever an older note says.
#[tokio::test(flavor = "multi_thread")]
async fn junos_back_as_it_was_is_rolled_back_even_where_the_log_still_reads_pending() {
    let lab = lab_as(FakeKind::Junos).await;
    let before = lab.dev.running();
    let (_, c) = lab
        .propose_and(junos_label_failing_verification(), all)
        .await;
    lab.dev.expire_confirm();
    lab.dev.answer("show system commit", "0   2026-12-03 14:30:00 UTC by reader via cli commit confirmed, rollback in 5mins\n    corelens\n");
    let after = lab.read_back(&c.id, 0).await;
    assert_eq!(lab.dev.running(), before);
    let t = &after.targets[0];
    assert_eq!(t.status, TargetStatus::RolledBack, "{}", t.message);
    assert!(
        t.message.contains("as it was before the change"),
        "{}",
        t.message
    );
}

// The engineer clicks Plan rollback while the read-back after the timer holds
// the device: the click acts on what the read-back recorded, not on the
// copy it loaded before it waited, and the read-back's record stays.
#[tokio::test(flavor = "multi_thread")]
async fn a_roll_back_clicked_during_the_read_back_acts_on_what_the_read_back_found() {
    let lab = lab_as(FakeKind::Junos).await;
    let (_, c) = lab
        .propose_and(junos_label_failing_verification(), all)
        .await;
    lab.dev.expire_confirm();
    let mark = lab.dev.asked().len();
    let (read, roll) = tokio::join!(lab.read_back(&c.id, 0), lab.rollback_result(&c.id, 0));
    assert_eq!(
        read.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        read.targets[0].message
    );
    // Refused when it is planned, or, planned before the read-back
    // settled, stopped with nothing sent when it runs.
    let e = match roll {
        Err(e) => e,
        Ok(r) => {
            assert_eq!(
                r.targets[0].status,
                TargetStatus::RollbackFailed,
                "{}",
                r.targets[0].message
            );
            r.targets[0].message.clone()
        }
    };
    assert!(e.contains("nothing to roll back"), "{e}");
    let asked = lab.asked_since(mark);
    assert!(
        !asked
            .iter()
            .any(|a| a.starts_with("rollback ") || a.starts_with("configure")),
        "{asked:?}"
    );
    let stored = lab.stored(&c.id);
    assert_eq!(stored.targets[0].status, TargetStatus::RolledBack);
    assert!(
        stored.targets[0]
            .read_back
            .iter()
            .any(|e| e.command == "show system commit"),
        "the read-back's record is kept: {:?}",
        stored.targets[0].read_back
    );
    assert_eq!(stored.targets[0].message, read.targets[0].message);
}

// The device's address in the project changed after the change: the
// read-back and the rollback reach only the address the change was made
// on, and dial nothing else.
#[tokio::test(flavor = "multi_thread")]
async fn a_read_back_and_a_rollback_dial_only_the_address_the_change_was_made_on() {
    let lab = lab_as(FakeKind::Junos).await;
    let (_, c) = lab
        .propose_and(junos_label_failing_verification(), all)
        .await;
    assert_eq!(c.targets[0].address, "127.0.0.1");
    let other = FakeDevice::start_on(FakeKind::Junos, "127.0.0.2", lab.dev.port).await;
    lab.set_address("127.0.0.2");
    let mark = lab.dev.asked().len();
    let after = lab.read_back(&c.id, 0).await;
    assert!(
        other.asked().is_empty(),
        "another device was dialled: {:?}",
        other.asked()
    );
    assert_eq!(lab.dev.asked().len(), mark);
    let t = &after.targets[0];
    assert_eq!(t.status, TargetStatus::DeviceRollingBack, "{}", t.message);
    assert!(
        t.message.starts_with("Not read:")
            && t.message.contains("127.0.0.2")
            && t.message.contains("127.0.0.1"),
        "{}",
        t.message
    );
    let roll = lab.rollback_result(&c.id, 0).await.unwrap();
    assert!(
        other.asked().is_empty(),
        "the rollback dialled another device: {:?}",
        other.asked()
    );
    let t = &roll.targets[0];
    assert_eq!(
        t.status,
        TargetStatus::RollbackFailed,
        "refused before anything is dialled: {}",
        t.message
    );
    assert!(
        t.message.contains("127.0.0.2") && t.message.starts_with("Nothing was sent"),
        "{}",
        t.message
    );
}

// The status read went out and the session dropped on the configuration
// read: the record says what was sent, and the login is logged as a
// read-back rather than as an approved change.
#[tokio::test(flavor = "multi_thread")]
async fn a_read_back_cut_off_after_the_status_read_says_what_was_sent() {
    let lab = lab_as(FakeKind::Junos).await;
    let (_, c) = lab
        .propose_and(junos_label_failing_verification(), all)
        .await;
    let m0 = lab.counted();
    let first = lab.read_back(&c.id, 0).await;
    assert_eq!(
        first.targets[0].status,
        TargetStatus::DeviceRollingBack,
        "{}",
        first.targets[0].message
    );
    let per_read = lab.counted() - m0;
    lab.dev.drop_after(lab.counted() + per_read - 1);
    let after = lab.read_back(&c.id, 0).await;
    let t = &after.targets[0];
    assert!(t.message.starts_with("Not read:"), "{}", t.message);
    assert!(
        !t.message.contains("Nothing was sent"),
        "the status read was sent: {}",
        t.message
    );
    assert!(t.message.contains("show system commit"), "{}", t.message);
    let uses = db::list_credential_use(&lab.state.db.lock().unwrap(), "p1", None, 50).unwrap();
    assert!(
        uses.iter().any(|u| u.purpose.contains("read back")),
        "{:?}",
        uses.iter().map(|u| &u.purpose).collect::<Vec<_>>()
    );
}

impl Lab {
    /// The schedule's loop, from `at_ms` on, without the grace it gives a
    /// device in the application.
    async fn read_back_when_due(&self, id: &str, seq: u32, at_ms: i64) -> Option<Reading> {
        let emit = |_: &Activity| {};
        let emit_change = |_: &Change| {};
        let host = Host {
            state: &self.state,
            templates: Some(ntc()),
            ssh_port: self.dev.port,
            emit: &emit,
            changes: Some(&self.hub),
            emit_change: &emit_change,
            source: Source::Operator,
            app: None,
        };
        read_back_when_due(&host, id, seq, at_ms, 0).await
    }
}

// Where the device says its timer is still waiting, the schedule reads it
// once more when that timer is due, and then stops, saying so.
#[tokio::test(flavor = "multi_thread")]
async fn the_scheduled_read_back_reads_once_more_while_the_timer_waits_and_then_stops() {
    let lab = lab_as(FakeKind::Junos).await;
    let (_, c) = lab
        .propose_and(junos_label_failing_verification(), all)
        .await;
    lab.dev.answer("show system commit", "0   2026-12-03 14:30:00 UTC by reader via cli commit confirmed, rollback in 0mins\n    corelens\n");
    let mark = lab.dev.asked().len();
    assert_eq!(
        lab.read_back_when_due(&c.id, 0, now_ms()).await,
        Some(Reading::StillPending)
    );
    assert_eq!(
        lab.asked_since(mark),
        [
            "show system commit",
            "show configuration | display set",
            "show system commit",
            "show configuration | display set"
        ],
        "two reads and no more"
    );
    let t = &lab.stored(&c.id).targets[0];
    assert_eq!(t.status, TargetStatus::DeviceRollingBack, "{}", t.message);
    assert!(
        t.message.contains("does not read it again by itself") && t.message.contains("Read it now"),
        "{}",
        t.message
    );
    assert!(lab.dev.unconfirmed());
}
