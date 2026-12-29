//! A rollback and a keep are proposals the engineer approves, each naming
//! one mechanism; nothing falls through from one mechanism to another, and
//! a line refused during a push takes out only the lines that session typed.

use super::*;

// A refused line was undone by the same rollback a failed verification
// gets, which on IOS restores the copy on flash with `configure replace …
// force`: anything else changed on the device since that copy went too.
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_line_takes_out_only_the_lines_typed_and_never_replaces_the_configuration() {
    let lab = lab().await;
    lab.dev.refuse("description BAD");
    let before = lab.dev.running();
    let args = json!({ "target": "SW1", "commands": ["interface Gi1/0/24", " description FIRST", "interface Gi1/0/1", " description BAD"], "reason": "two ports", "verify_commands": [] });
    let (_, c) = lab.propose_and(args, all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::PushFailed,
        "{}",
        c.targets[0].message
    );
    let asked = lab.dev.asked();
    assert!(
        !asked
            .iter()
            .any(|a| a.starts_with("configure replace") || a.starts_with("configure revert")),
        "{asked:?}"
    );
    assert_eq!(
        lab.dev.running(),
        before,
        "the line typed before the refusal is taken out again"
    );
}

// The rollback tried the device's own copy and, when that was refused,
// went on to type reverse lines nobody had been shown.
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_restore_stops_and_sends_no_reverse_line() {
    let lab = lab().await;
    let mut args = description_on_spare();
    args["verify_commands"] = json!(["show interfaces bogus"]);
    let (_, c) = lab.propose_and(args, all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::VerifyFailed,
        "{}",
        c.targets[0].message
    );
    lab.dev.refuse("configure replace");
    let changed = lab.dev.running();
    let mark = lab.dev.asked().len();
    let _ = lab.rollback(&c.id, 0).await;
    let asked = lab.dev.asked()[mark..].to_vec();
    assert!(
        !asked
            .iter()
            .any(|a| a == "configure terminal" || a.contains("description")),
        "no reverse line after the restore was refused: {asked:?}"
    );
    assert_eq!(lab.dev.running(), changed);
}

fn failing_on_spare() -> Value {
    let mut args = description_on_spare();
    args["verify_commands"] = json!(["show interfaces bogus"]);
    args
}

fn typed_name(c: &Change) -> (Vec<u32>, Vec<String>) {
    (vec![0], vec![c.targets[0].device.clone()])
}

// A failed check leaves the change on the device. A rollback is proposed
// beside it, naming one mechanism and the inverse of the change's diff, and
// the device is touched only once that proposal is approved.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_verification_leaves_the_device_changed_until_the_rollback_proposal_is_approved() {
    let lab = lab().await;
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(failing_on_spare(), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::VerifyFailed, "{}", t.message);
    let changed = lab.dev.running();
    assert_ne!(changed, before, "the change stays on the device");
    let mark = lab.dev.asked().len();
    let proposed = lab.proposed(&c.id, 0, Kind::Rollback);
    assert_eq!(proposed.len(), 1, "one rollback is proposed");
    let p = &proposed[0];
    assert!(
        t.message.contains(&p.id),
        "the device's record names the proposal: {}",
        t.message
    );
    let rt = &p.targets[0];
    assert_eq!(rt.mechanism, Some(rollback::Mechanism::DeviceCopy));
    assert_eq!(rt.commands.len(), 1, "{:?}", rt.commands);
    assert!(
        rt.commands[0].starts_with("configure replace flash:corelens-")
            && rt.commands[0].ends_with(" force"),
        "{:?}",
        rt.commands
    );
    assert_eq!(
        rt.assessment.class,
        risk::Class::High,
        "a whole configuration restored is high risk"
    );
    assert!(
        rt.rollback_plan.contains("show archive config differences")
            && rt.rollback_plan.contains("nothing else is tried"),
        "{}",
        rt.rollback_plan
    );
    // Its predicted diff is the inverse of the change's own.
    let marked = |d: &[diff::DiffLine]| {
        let mut v: Vec<(String, String)> = d
            .iter()
            .filter(|l| l.mark != " " && l.text != "…")
            .map(|l| (l.mark.clone(), l.text.trim().to_string()))
            .collect();
        v.sort();
        v
    };
    let inverse: Vec<diff::DiffLine> = t
        .actual
        .iter()
        .map(|d| diff::DiffLine {
            mark: if d.mark == "+" {
                "-".into()
            } else if d.mark == "-" {
                "+".into()
            } else {
                d.mark.clone()
            },
            text: d.text.clone(),
        })
        .collect();
    assert_eq!(marked(&rt.predicted), marked(&inverse));
    assert!(!marked(&rt.predicted).is_empty());
    assert!(rt.also_undoes.is_empty(), "{:?}", rt.also_undoes);
    assert_eq!(
        p.parent.as_ref().map(|x| (x.id.as_str(), x.seq)),
        Some((c.id.as_str(), 0))
    );
    // Proposing it read nothing and sent nothing.
    assert_eq!(lab.dev.asked().len(), mark);
    assert_eq!(lab.dev.running(), changed);
    // A whole-configuration restore needs the name typed, in Rust.
    let settled = lab
        .settle(&p.id, |w| {
            let refused =
                decide_as_operator(&lab.state, &lab.hub, &w.id, vec![0], &[], None).unwrap_err();
            assert!(refused.contains("type its name"), "{refused}");
            assert!(lab.hub.is_waiting(&w.id));
            typed_name(w)
        })
        .await;
    assert_eq!(
        settled.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        settled.targets[0].message
    );
    assert_eq!(lab.dev.running(), before);
    let asked = lab.asked_since(mark);
    let preview = asked
        .iter()
        .position(|a| {
            a.starts_with("show archive config differences flash:corelens-")
                && a.ends_with(" system:running-config")
        })
        .expect("the preview is read first");
    let replace = asked
        .iter()
        .position(|a| a.starts_with("configure replace flash:corelens-"))
        .expect("then the copy is restored");
    assert!(preview < replace, "{asked:?}");
    assert!(
        !asked.iter().any(|a| a == "configure terminal"),
        "one mechanism: {asked:?}"
    );
    let parent = lab.stored(&c.id);
    assert_eq!(
        parent.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        parent.targets[0].message
    );
    assert!(
        parent.targets[0].message.contains(&settled.id),
        "{}",
        parent.targets[0].message
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn denying_the_rollback_writes_a_record_and_leaves_the_device_changed() {
    let lab = lab().await;
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(failing_on_spare(), all).await;
    let changed = lab.dev.running();
    let p = lab.proposed(&c.id, 0, Kind::Rollback).remove(0);
    let mark = lab.dev.asked().len();
    let denied = lab.settle(&p.id, |_| (Vec::new(), Vec::new())).await;
    assert_eq!(denied.status, ChangeStatus::Denied);
    assert_eq!(denied.targets[0].status, TargetStatus::Denied);
    assert_eq!(lab.dev.asked().len(), mark, "nothing was sent");
    assert_eq!(lab.dev.running(), changed);
    let decided: i64 = lab
        .state
        .db
        .lock()
        .unwrap()
        .query_row("SELECT COUNT(*) FROM ledger l JOIN ledger_body b ON b.chain = l.chain AND b.seq = l.seq WHERE l.kind = 'change.decision' AND b.body LIKE ?1", [format!("%{}%", p.id)], |r| r.get(0))
        .unwrap();
    assert_eq!(decided, 1, "the denial is a record of its own");
    // The device is still changed, and Plan rollback proposes it again.
    assert_eq!(
        lab.stored(&c.id).targets[0].status,
        TargetStatus::VerifyFailed
    );
    let back = lab.rollback(&c.id, 0).await;
    assert_ne!(back.id, p.id);
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        back.targets[0].message
    );
    assert_eq!(lab.dev.running(), before);
}

// Restoring the copy would also undo a line another administrator added
// after it was made: the preview shows it, nothing is restored, and the
// rollback is proposed again saying what else it would undo.
#[tokio::test(flavor = "multi_thread")]
async fn a_preview_showing_another_administrators_line_stops_the_restore_and_proposes_it_again() {
    let lab = lab().await;
    let (_, c) = lab.propose_and(failing_on_spare(), all).await;
    let p = lab.proposed(&c.id, 0, Kind::Rollback).remove(0);
    lab.dev.edit_running("ip domain name other-admin.example");
    let changed = lab.dev.running();
    let mark = lab.dev.asked().len();
    let stopped = lab.settle(&p.id, typed_name).await;
    let t = &stopped.targets[0];
    assert_eq!(t.status, TargetStatus::RollbackFailed, "{}", t.message);
    assert!(
        t.message.starts_with("Nothing was written")
            && t.message.contains("ip domain name other-admin.example"),
        "{}",
        t.message
    );
    let asked = lab.asked_since(mark);
    assert!(
        asked
            .iter()
            .any(|a| a.starts_with("show archive config differences")),
        "{asked:?}"
    );
    assert!(
        !asked.iter().any(|a| a.starts_with("configure")),
        "nothing is restored and nothing else is tried: {asked:?}"
    );
    assert_eq!(lab.dev.running(), changed);
    let again = lab.proposed(&c.id, 0, Kind::Rollback);
    assert_eq!(again.len(), 1, "proposed again");
    let at = &again[0].targets[0];
    assert!(t.message.contains(&again[0].id), "{}", t.message);
    assert_eq!(
        at.mechanism,
        Some(rollback::Mechanism::DeviceCopy),
        "the same mechanism, now saying what else it undoes"
    );
    assert!(
        at.also_undoes
            .iter()
            .any(|d| d.mark == "-" && d.text.contains("ip domain name other-admin.example")),
        "{:?}",
        at.also_undoes
    );
    assert!(
        at.predicted
            .iter()
            .any(|d| d.mark == "-" && d.text.contains("other-admin")),
        "{:?}",
        at.predicted
    );
    // Approved as it now reads, it restores the copy, the other line with it.
    let done = lab.settle(&again[0].id, typed_name).await;
    assert_eq!(
        done.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        done.targets[0].message
    );
    assert!(
        !lab.running_text().contains("other-admin"),
        "{}",
        lab.running_text()
    );
}

// The restore is refused: the run stops there, and the rollback is
// proposed again without that mechanism; nothing else was tried.
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_restore_is_proposed_again_without_it() {
    let lab = lab().await;
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(failing_on_spare(), all).await;
    lab.dev.refuse("configure replace");
    let p = lab.proposed(&c.id, 0, Kind::Rollback).remove(0);
    let failed = lab.settle(&p.id, typed_name).await;
    assert_eq!(failed.status, ChangeStatus::Failed);
    assert_eq!(
        failed.targets[0].status,
        TargetStatus::RollbackFailed,
        "{}",
        failed.targets[0].message
    );
    assert!(
        failed.targets[0].message.contains("Nothing else was tried"),
        "{}",
        failed.targets[0].message
    );
    let again = lab.proposed(&c.id, 0, Kind::Rollback).remove(0);
    let at = &again.targets[0];
    assert_eq!(at.mechanism, Some(rollback::Mechanism::ReverseLines));
    assert_eq!(at.failed_mechanisms, [rollback::Mechanism::DeviceCopy]);
    assert!(
        at.commands.iter().any(|l| l.contains("description spare")),
        "{:?}",
        at.commands
    );
    let done = lab
        .settle(&again.id, |c| {
            (
                vec![0],
                if needs_typed_name(&c.targets[0]) {
                    vec![c.targets[0].device.clone()]
                } else {
                    Vec::new()
                },
            )
        })
        .await;
    assert_eq!(
        done.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        done.targets[0].message
    );
    assert_eq!(lab.dev.running(), before);
}

// Reverse lines are typed only while the device holds what they were
// worked out from.
#[tokio::test(flavor = "multi_thread")]
async fn reverse_lines_are_not_typed_on_a_device_that_moved_and_are_proposed_again() {
    let lab = lab().await;
    let (_, c) = lab.propose_and(failing_on_spare(), all).await;
    lab.without_a_copy(&c);
    let p = lab.plan_rollback(&c.id, 0);
    assert_eq!(
        p.targets[0].mechanism,
        Some(rollback::Mechanism::ReverseLines)
    );
    lab.dev.edit_running("ip domain name other-admin.example");
    let changed = lab.dev.running();
    let mark = lab.dev.asked().len();
    let stopped = lab
        .settle(&p.id, |c| (vec![0], vec![c.targets[0].device.clone()]))
        .await;
    assert_eq!(
        stopped.targets[0].status,
        TargetStatus::RollbackFailed,
        "{}",
        stopped.targets[0].message
    );
    assert!(
        stopped.targets[0]
            .message
            .contains("changed after this rollback was proposed"),
        "{}",
        stopped.targets[0].message
    );
    assert!(
        !lab.asked_since(mark)
            .iter()
            .any(|a| a.starts_with("configure")),
        "{:?}",
        lab.asked_since(mark)
    );
    assert_eq!(lab.dev.running(), changed);
    let again = lab.proposed(&c.id, 0, Kind::Rollback).remove(0);
    assert_eq!(
        again.targets[0].mechanism,
        Some(rollback::Mechanism::ReverseLines)
    );
    assert!(
        again.targets[0]
            .also_undoes
            .iter()
            .any(|d| d.text.contains("other-admin")),
        "what else the new lines undo is listed: {:?}",
        again.targets[0].also_undoes
    );
}

// Keeping a change whose checks failed needs the device's name typed,
// checked in Rust; kept, the timer is confirmed and the rollback proposed
// beside it is withdrawn.
#[tokio::test(flavor = "multi_thread")]
async fn a_keep_needs_the_name_typed_and_confirms_the_timer() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    let (_, c) = lab.propose_and(failing_on_spare(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::DeviceRollingBack,
        "{}",
        c.targets[0].message
    );
    let changed = lab.dev.running();
    let keep = lab.proposed(&c.id, 0, Kind::Keep).remove(0);
    let roll = lab.proposed(&c.id, 0, Kind::Rollback).remove(0);
    assert_eq!(
        roll.targets[0].mechanism,
        Some(rollback::Mechanism::RevertNow),
        "while the timer runs, revert now"
    );
    let at = c.targets[0].confirm_by_ms.unwrap();
    assert!(
        keep.deadline_ms <= at - 60_000 && roll.deadline_ms <= at - 60_000,
        "decided before the device's own timer, with time to act"
    );
    assert_eq!(keep.targets[0].assessment.class, risk::Class::High);
    let kept = lab
        .settle(&keep.id, |k| {
            for typed in [Vec::new(), vec![String::new()], vec!["sw1".to_string()]] {
                let refused =
                    decide_as_operator(&lab.state, &lab.hub, &k.id, vec![0], &typed, None)
                        .unwrap_err();
                assert!(
                    refused.contains("Keeping") && refused.contains("type"),
                    "{refused}"
                );
            }
            assert!(lab.hub.is_waiting(&k.id));
            assert!(
                lab.dev.unconfirmed(),
                "nothing was confirmed by a refused click"
            );
            typed_name(k)
        })
        .await;
    assert_eq!(
        kept.targets[0].status,
        TargetStatus::Kept,
        "{}",
        kept.targets[0].message
    );
    assert!(!lab.dev.unconfirmed());
    assert_eq!(lab.dev.running(), changed);
    let parent = lab.stored(&c.id);
    assert_eq!(parent.targets[0].status, TargetStatus::Kept);
    assert_eq!(parent.targets[0].confirm_by_ms, None, "no longer held");
    assert_eq!(
        lab.stored(&roll.id).status,
        ChangeStatus::Withdrawn,
        "the rollback beside it is withdrawn"
    );
}

// Roll back now while the timer runs is the device's revert, after its
// preview; the keep beside it is withdrawn.
#[tokio::test(flavor = "multi_thread")]
async fn roll_back_now_reverts_after_its_preview_and_withdraws_the_keep() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(failing_on_spare(), all).await;
    let keep = lab.proposed(&c.id, 0, Kind::Keep).remove(0);
    let roll = lab.proposed(&c.id, 0, Kind::Rollback).remove(0);
    let mark = lab.dev.asked().len();
    let done = lab.settle(&roll.id, typed_name).await;
    assert_eq!(
        done.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        done.targets[0].message
    );
    assert_eq!(lab.dev.running(), before);
    let asked = lab.asked_since(mark);
    let preview = asked
        .iter()
        .position(|a| a.starts_with("show archive config differences"))
        .expect("the preview first");
    let revert = asked
        .iter()
        .position(|a| a == "configure revert now")
        .expect("then the revert");
    assert!(
        preview < revert && !asked.iter().any(|a| a.starts_with("configure replace")),
        "{asked:?}"
    );
    assert_eq!(lab.stored(&keep.id).status, ChangeStatus::Withdrawn);
    assert!(!lab.dev.unconfirmed());
}

// The device read back after its timer still holds the change: a rollback
// is proposed, and the read-back itself sent only reads.
#[tokio::test(flavor = "multi_thread")]
async fn a_read_back_that_finds_the_device_still_changed_proposes_a_rollback() {
    let lab = lab_as(FakeKind::IosWithArchive).await;
    let (_, c) = lab.propose_and(failing_on_spare(), all).await;
    let first = lab.proposed(&c.id, 0, Kind::Rollback).remove(0);
    let keep = lab.proposed(&c.id, 0, Kind::Keep).remove(0);
    lab.dev.commit_elsewhere();
    let mark = lab.dev.asked().len();
    let after = lab.read_back(&c.id, 0).await;
    assert_eq!(
        lab.asked_since(mark),
        ["show archive config rollback timer", "show running-config"],
        "only the two reads"
    );
    assert_eq!(
        after.targets[0].status,
        TargetStatus::VerifyFailed,
        "{}",
        after.targets[0].message
    );
    // What was proposed against the timer is withdrawn; a new rollback,
    // no longer the revert, is proposed.
    assert_eq!(lab.stored(&first.id).status, ChangeStatus::Withdrawn);
    assert_eq!(lab.stored(&keep.id).status, ChangeStatus::Withdrawn);
    let again = lab.proposed(&c.id, 0, Kind::Rollback).remove(0);
    assert_eq!(
        again.targets[0].mechanism,
        Some(rollback::Mechanism::DeviceCopy)
    );
    assert!(
        after.targets[0].message.contains(&again.id),
        "{}",
        after.targets[0].message
    );
    assert!(lab.proposed(&c.id, 0, Kind::Keep).is_empty());
}

// A change that had been saved is rolled back; saving the configuration
// as it is now is offered, never done.
#[tokio::test(flavor = "multi_thread")]
async fn rolling_back_a_saved_change_offers_a_save() {
    let lab = lab().await;
    let (_, c) = lab.propose_and(description_on_spare(), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    let (_, _) = lab
        .when_shown(
            lab.call(
                "propose_save_config",
                json!({ "target": "SW1", "reason": "keep it" }),
            ),
            |s| {
                decide_as_operator(&lab.state, &lab.hub, &s.id, vec![0], &[], None).unwrap();
            },
        )
        .await;
    let saved = lab.dev.startup();
    let back = lab.rollback(&c.id, 0).await;
    assert_eq!(
        back.targets[0].status,
        TargetStatus::RolledBack,
        "{}",
        back.targets[0].message
    );
    assert!(
        back.targets[0]
            .message
            .contains("saving the configuration as it is now is proposed"),
        "{}",
        back.targets[0].message
    );
    let offered = lab.hub.saves_offered.lock().unwrap().clone();
    assert_eq!(offered.len(), 1, "{offered:?}");
    assert!(offered[0].1.contains(&c.id), "{offered:?}");
    assert_eq!(
        lab.dev.startup(),
        saved,
        "nothing is saved without its own approval"
    );
}

// No tool an assistant can call approves, confirms, keeps or rolls back:
// those decisions are made only in the window.
#[test]
fn no_tool_can_approve_confirm_keep_or_roll_back() {
    let names: Vec<&str> = corelens_mcp::tools::TOOLS.iter().map(|t| t.name).collect();
    for name in &names {
        let n = name.to_ascii_lowercase();
        for word in [
            "approve",
            "decide",
            "confirm",
            "keep",
            "rollback",
            "roll_back",
            "revert",
            "settle",
        ] {
            assert!(!n.contains(word), "tool {name} names {word}");
        }
    }
    // What each tool runs: none of them reaches a decision, a rollback's
    // run or a keep.
    let source = crate::source_scan::text(include_str!("../../mod.rs"));
    let from = source
        .find("pub(crate) async fn execute_in(")
        .expect("the tools' dispatch");
    let body = &source[from..from + source[from..].find("\n}\n").expect("its end")];
    for reached in [
        "decide",
        "settle",
        "rollback::",
        "plan_rollback",
        "confirm(",
        "Decision::",
    ] {
        assert!(
            !body.contains(reached),
            "the tools' dispatch reaches {reached}"
        );
    }
    // The Meraki, FMC and ISE tools are dispatched by their modules' lists.
    assert!(body.contains("meraki_tools::TOOLS.contains(&tool)"));
    assert!(body.contains("crate::managers::TOOLS.contains(&tool)"));
    // The two that change the diagram are handed to the window by theirs:
    // a page of the project is changed there, and no device.
    assert!(body.contains("diagram::TOOLS.contains(&tool)"));
    // A plan's steps are decided by its runner, under an approval that only
    // the window gives: the proposal waits for it, and a repair is taken
    // only for a plan that has it.
    assert!(body.contains("crate::plan::TOOLS.contains(&tool)"));
    let plan = crate::source_scan::text(include_str!("../../../plan/mod.rs"));
    assert_eq!(
        plan.matches("Answer::Approve(held)").count(),
        1,
        "one place approves a plan"
    );
    assert_eq!(
        plan.matches(" decide(").count(),
        2,
        "the approval is defined once, and the window's command alone calls it"
    );
    let command = plan
        .find("pub fn plan_decide(")
        .expect("the window's command");
    assert!(plan[command..].starts_with("pub fn plan_decide(\n    app: AppHandle"));
    let repair = &plan[plan.find("async fn repair(").expect("the repair")..];
    let held = repair
        .find("PlanStatus::Stopped")
        .expect("only a stopped plan");
    let bounded = repair.find("rules::covered(").expect("held to it");
    let runs = repair.find("go(host, hub").expect("runs it");
    assert!(held < bounded && bounded < runs);
    assert!(body.contains("crate::ai::job::TOOL"));
    for tool in &names {
        assert!(
            body.contains(&format!("\"{tool}\""))
                || crate::plan::TOOLS.contains(tool)
                || crate::ai::job::TOOL == *tool
                || crate::mcp::meraki_tools::TOOLS.contains(tool)
                || crate::managers::TOOLS.contains(tool)
                || crate::mcp::diagram::TOOLS.contains(tool)
                || [
                    "corelens_status",
                    "list_devices",
                    "search",
                    "get_device",
                    "get_topology",
                    "get_diagram",
                    "get_discovery_results",
                    "get_config",
                    "get_findings",
                    "list_documents",
                    "search_library",
                    "read_document",
                    "get_runbook",
                    "record_step"
                ]
                .contains(tool),
            "a tool the dispatch does not name: {tool}"
        );
    }
}
