//! FortiOS on a fake of its own: a change runs in a configuration
//! transaction, a refused line aborts it, a unit that saves only by hand is
//! saved only by a save approved for it, a unit that reboots to its saved
//! configuration unless saved in time takes no change, lines a transaction
//! cannot hold are refused before anything is typed, and no rollback is
//! ever a revision restore.

use super::*;

fn label_port5(text: &str) -> Value {
    json!({ "target": "SW1", "commands": ["config system interface", "edit \"port5\"", &format!("set description \"{text}\""), "next", "end"], "reason": "label the spare port" })
}

/// What was typed into the configuration among `asked`: the transaction's
/// framing and every configuration line.
fn typed(asked: &[String]) -> Vec<String> {
    asked
        .iter()
        .filter(|a| {
            a.starts_with("execute ")
                || a.starts_with("config ")
                || a.starts_with("set ")
                || a.starts_with("edit ")
        })
        .cloned()
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn fortios_a_change_runs_in_a_transaction_and_is_committed() {
    let lab = lab_as(FakeKind::FortiOs).await;
    let (outcome, c) = lab.propose_and(label_port5("LAB-PORT"), all).await;
    let t = &c.targets[0];
    assert_eq!(
        t.status,
        TargetStatus::Verified,
        "{} {:?}",
        t.message,
        lab.dev.asked()
    );
    assert!(!outcome.is_error, "{}", outcome.text);
    assert_eq!(t.platform, Platform::FortiOs);
    assert!(
        lab.running_text().contains("set description \"LAB-PORT\""),
        "{}",
        lab.running_text()
    );
    // Saved as it was committed: the unit's default.
    assert_eq!(lab.dev.startup(), lab.dev.running());
    let asked = lab.dev.asked();
    let start = asked
        .iter()
        .position(|a| a == "execute config-transaction start")
        .unwrap_or_else(|| panic!("{asked:?}"));
    let line = asked
        .iter()
        .position(|a| a == "set description \"LAB-PORT\"")
        .unwrap();
    let commit = asked
        .iter()
        .position(|a| a == "execute config-transaction commit")
        .unwrap();
    assert!(start < line && line < commit, "{asked:?}");
    assert!(
        !asked
            .iter()
            .any(|a| a == "execute cfg save" || a.starts_with("execute restore")),
        "{asked:?}"
    );
    assert!(
        t.rollback_plan.contains("revision restore"),
        "{}",
        t.rollback_plan
    );
    assert_eq!(t.safety_net.as_ref().and_then(|n| n.save.clone()), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn fortios_a_refused_line_aborts_the_transaction_and_commits_nothing() {
    let lab = lab_as(FakeKind::FortiOs).await;
    lab.dev.refuse("LAB-BAD");
    let before = lab.dev.running();
    let (_, c) = lab.propose_and(label_port5("LAB-BAD"), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::PushFailed, "{}", t.message);
    assert!(
        t.message.contains("nothing was left changed"),
        "{}",
        t.message
    );
    assert_eq!(lab.dev.running(), before);
    let asked = lab.dev.asked();
    let refused = asked
        .iter()
        .position(|a| a == "set description \"LAB-BAD\"")
        .unwrap();
    let abort = asked
        .iter()
        .position(|a| a == "execute config-transaction abort")
        .unwrap_or_else(|| panic!("{asked:?}"));
    assert_eq!(
        asked[refused + 1..abort],
        ["end"],
        "the open block is left before the abort: {asked:?}"
    );
    assert!(
        !asked
            .iter()
            .any(|a| a == "execute config-transaction commit"),
        "{asked:?}"
    );
}

// Lines that leave their block open are closed before the commit, which
// FortiOS takes only outside every block.
#[tokio::test(flavor = "multi_thread")]
async fn fortios_a_block_the_lines_leave_open_is_closed_before_the_commit() {
    let lab = lab_as(FakeKind::FortiOs).await;
    let args = json!({ "target": "SW1", "commands": ["config system interface", "edit \"port5\"", "set description \"LAB-PORT\""], "reason": "label" });
    let (_, c) = lab.propose_and(args, all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{} {:?}",
        c.targets[0].message,
        lab.dev.asked()
    );
    let asked = lab.dev.asked();
    let line = asked
        .iter()
        .position(|a| a == "set description \"LAB-PORT\"")
        .unwrap();
    assert_eq!(
        asked[line + 1..line + 3],
        ["end", "execute config-transaction commit"],
        "{asked:?}"
    );
    assert!(lab.running_text().contains("LAB-PORT"));
}

// A unit in `cfg-save manual` mode keeps a committed change only until it
// restarts. Corelens never saved one: FortiOS had no save of its own, so a
// save proposal said there was nothing to save and the change was lost at
// the next restart.
#[tokio::test(flavor = "multi_thread")]
async fn fortios_in_manual_mode_a_change_is_saved_only_by_a_save_approved_for_it() {
    let lab = lab_as(FakeKind::FortiOs).await;
    lab.dev.fortios_save_mode("manual", None);
    let saved = lab.dev.startup();
    let (_, c) = lab.propose_and(label_port5("LAB-PORT"), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::Verified, "{}", t.message);
    assert!(
        t.message.contains("Not saved") && t.message.contains("cfg-save manual"),
        "{}",
        t.message
    );
    assert!(
        t.rollback_plan.contains("saves only by hand")
            && t.rollback_plan.contains("separate approval"),
        "the card says so before approval: {}",
        t.rollback_plan
    );
    assert_eq!(
        t.safety_net
            .as_ref()
            .and_then(|n| n.save.clone())
            .as_deref(),
        Some("execute cfg save")
    );
    assert_eq!(lab.dev.startup(), saved, "the commit alone saves nothing");
    assert!(
        !lab.dev.asked().iter().any(|a| a == "execute cfg save"),
        "{:?}",
        lab.dev.asked()
    );
    let (out, id) = lab
        .when_shown(
            lab.call(
                "propose_save_config",
                json!({ "target": "SW1", "reason": "keep the label" }),
            ),
            |p| {
                assert_eq!(p.targets[0].commands, ["execute cfg save"]);
                decide_as_operator(&lab.state, &lab.hub, &p.id, vec![0], &[], None).unwrap();
                p.id
            },
        )
        .await;
    let s = &lab.stored(&id).targets[0];
    assert_eq!(s.status, TargetStatus::Saved, "{} {}", s.message, out.text);
    assert_eq!(
        lab.dev.startup(),
        lab.dev.running(),
        "saved once the save was approved"
    );
    assert!(lab.dev.asked().iter().any(|a| a == "execute cfg save"));
}

// A unit in `cfg-save revert` mode reboots to its saved configuration when
// a change is not saved in time. Corelens pushed to it as to any other, and
// the unit rebooted.
#[tokio::test(flavor = "multi_thread")]
async fn fortios_in_revert_mode_takes_no_change_and_says_why() {
    let lab = lab_as(FakeKind::FortiOs).await;
    lab.dev.fortios_save_mode("revert", Some(600));
    let before = lab.dev.running();
    let out = lab
        .call("propose_config_change", label_port5("LAB-PORT"))
        .await;
    assert!(out.is_error, "{}", out.text);
    assert!(
        out.text.contains("cfg-save revert")
            && out.text.contains("reboots")
            && out.text.contains("600 seconds"),
        "{}",
        out.text
    );
    assert!(
        typed(&lab.dev.asked()).is_empty(),
        "nothing typed: {:?}",
        lab.dev.asked()
    );
    assert!(lab.shown.lock().unwrap().is_empty(), "nothing was proposed");
    lab.dev.advance(Duration::from_secs(3600));
    assert_eq!(lab.dev.running(), before);
    // Nor is a save proposed on it.
    let save = lab
        .call(
            "propose_save_config",
            json!({ "target": "SW1", "reason": "save it" }),
        )
        .await;
    assert!(
        save.is_error && save.text.contains("cfg-save revert"),
        "{}",
        save.text
    );
    assert!(!lab.dev.asked().iter().any(|a| a == "execute cfg save"));
}

#[tokio::test(flavor = "multi_thread")]
async fn fortios_lines_a_transaction_cannot_hold_are_refused_before_anything_is_typed() {
    let lab = lab_as(FakeKind::FortiOs).await;
    for (commands, says) in [
        (
            json!(["config system console", "set output standard", "end"]),
            "config system console",
        ),
        (
            json!(["config system global", "set management-vdom root", "end"]),
            "management-vdom",
        ),
        (
            json!(["config system global", "set cfg-save revert", "end"]),
            "saves its configuration",
        ),
        (json!(["execute reboot"]), "runs a command"),
    ] {
        let out = lab
            .call(
                "propose_config_change",
                json!({ "target": "SW1", "commands": commands, "reason": "fixture" }),
            )
            .await;
        assert!(
            out.is_error && out.text.contains(says),
            "{says}: {}",
            out.text
        );
    }
    assert!(
        typed(&lab.dev.asked()).is_empty(),
        "nothing typed: {:?}",
        lab.dev.asked()
    );
}

// FortiOS keeps nothing Corelens restores once a transaction is committed,
// so no rollback was offered at all: the change had to be taken out by
// hand. Its counter-change, worked out from the blocks read before and
// after the push, is offered instead; a revision restore never is.
#[tokio::test(flavor = "multi_thread")]
async fn fortios_offers_its_counter_change_and_never_a_revision_restore() {
    let lab = lab_as(FakeKind::FortiOs).await;
    let (_, c) = lab.propose_and(label_port5("LAB-PORT"), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    let mark = lab.dev.asked().len();
    let p = lab.plan_rollback(&c.id, 0);
    let t = &p.targets[0];
    assert_eq!(t.mechanism, Some(rollback::Mechanism::ReverseLines));
    assert!(
        t.commands
            .iter()
            .any(|l| l.trim() == "set description \"spare\""),
        "{:?}",
        t.commands
    );
    assert!(
        !t.commands
            .iter()
            .any(|l| l.contains("execute") || l.contains("revision")),
        "{:?}",
        t.commands
    );
    assert!(
        lab.asked_since(mark).is_empty(),
        "planning reads nothing: {:?}",
        lab.asked_since(mark)
    );
    assert!(lab.dev.running().join("\n").contains("LAB-PORT"));
}

/// A route-based tunnel the unit was set up with long ago, its key in the
/// unit's own encrypted form.
const TUNNELS: &[&str] = &[
    "config vpn ipsec phase1-interface",
    "    edit \"TU1\"",
    "        set interface \"port1\"",
    "        set keylife 28800",
    "        set peertype any",
    "        set remote-gw 198.51.100.7",
    "        set psksecret ENC FIXTUREstoredPSKform0001==",
    "    next",
    "    edit \"TU2\"",
    "        set interface \"port1\"",
    "        set remote-gw 198.51.100.8",
    "    next",
    "    edit \"TU3\"",
    "        set interface \"port1\"",
    "    next",
    "end",
];

fn on_tu1(lines: &[&str]) -> Value {
    let mut commands = vec!["config vpn ipsec phase1-interface", "edit \"TU1\""];
    commands.extend_from_slice(lines);
    commands.extend_from_slice(&["next", "end"]);
    json!({ "target": "SW1", "commands": commands, "reason": "fix the tunnel" })
}

/// The tunnels' block as the unit shows it now.
fn tunnels_block(lab: &Lab) -> String {
    let running = lab.dev.running();
    let start = running
        .iter()
        .position(|l| l.trim() == "config vpn ipsec phase1-interface")
        .unwrap();
    let end = start
        + running[start..]
            .iter()
            .position(|l| l.trim() == "end")
            .unwrap();
    running[start..=end].join("\n")
}

// An assistant asked to fix a memory problem proposed a new pre-shared key
// on a tunnel instead. It cannot know the key (Corelens takes secrets out
// of everything it is shown), so the value was made up, and once approved
// it broke the tunnel. Such a line is refused before anything is typed.
#[tokio::test(flavor = "multi_thread")]
async fn fortios_a_made_up_pre_shared_key_is_refused_and_nothing_is_typed() {
    let lab = lab_as(FakeKind::FortiOs).await;
    lab.dev.fortios_load(TUNNELS);
    let before = lab.dev.running();
    let out = lab
        .call(
            "propose_config_change",
            on_tu1(&["set keylife 3600", "set psksecret fixture-made-up-psk"]),
        )
        .await;
    assert!(
        out.is_error && out.text.contains("may be made up"),
        "{}",
        out.text
    );
    assert!(!out.text.contains("fixture-made-up-psk"), "{}", out.text);
    assert!(typed(&lab.dev.asked()).is_empty(), "{:?}", lab.dev.asked());
    assert!(lab.shown.lock().unwrap().is_empty(), "nothing was proposed");
    assert_eq!(lab.dev.running(), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn fortios_the_mark_given_back_as_a_key_is_refused() {
    let lab = lab_as(FakeKind::FortiOs).await;
    lab.dev.fortios_load(TUNNELS);
    for line in [
        "set psksecret <removed-by-corelens>",
        "set psksecret ENC <removed-by-corelens>",
    ] {
        let out = lab
            .call("propose_config_change", on_tu1(&["set keylife 3600", line]))
            .await;
        assert!(
            out.is_error && out.text.contains("the mark"),
            "{line}: {}",
            out.text
        );
    }
    assert!(typed(&lab.dev.asked()).is_empty(), "{:?}", lab.dev.asked());
    assert!(lab.shown.lock().unwrap().is_empty(), "nothing was proposed");
}

#[tokio::test(flavor = "multi_thread")]
async fn fortios_the_units_own_encrypted_key_is_taken() {
    let lab = lab_as(FakeKind::FortiOs).await;
    lab.dev.fortios_load(TUNNELS);
    let args = json!({ "target": "SW1", "commands": [
        "config vpn ipsec phase1-interface",
        "edit \"TU2\"",
        "set psksecret ENC FIXTUREstoredPSKform0001==",
        "next",
        "end",
    ], "reason": "give TU2 the key TU1 has" });
    let (_, c) = lab.propose_and(args, all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::Verified, "{}", t.message);
    assert!(t.touches_secret);
    let block = tunnels_block(&lab);
    assert_eq!(
        block
            .matches("set psksecret ENC FIXTUREstoredPSKform0001==")
            .count(),
        2,
        "{block}"
    );
    assert!(!serde_json::to_string(&c)
        .unwrap()
        .contains("FIXTUREstoredPSKform0001"));
}

// The engineer types the key in the dialog: the proposal says only where
// it goes, the line is completed with it as it is typed into the unit, and
// nothing given back to the assistant, recorded or logged holds it.
#[tokio::test(flavor = "multi_thread")]
async fn fortios_a_key_typed_in_the_dialog_is_sent_and_kept_nowhere() {
    const TYPED: &str = "Fixture-Typed-Psk-7";
    let lab = lab_as(FakeKind::FortiOs).await;
    lab.dev.fortios_load(TUNNELS);
    let slot = format!("set psksecret {}", secret_lines::SLOT);
    let (out, c) = lab.propose_typing(on_tu1(&[&slot]), &[(0, 2, TYPED)]).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::Verified, "{}", t.message);
    assert_eq!(t.secret_slots, [2]);
    assert_eq!(t.commands[2], slot, "the dialog shows where the value goes");
    assert!(
        lab.dev
            .asked()
            .iter()
            .any(|a| a == &format!("set psksecret {TYPED}")),
        "{:?}",
        lab.dev.asked()
    );
    assert!(!tunnels_block(&lab).contains("FIXTUREstoredPSKform0001"));
    let bodies: Vec<String> = {
        let conn = lab.state.db.lock().unwrap();
        let mut q = conn.prepare("SELECT body FROM ledger_body").unwrap();
        let rows = q.query_map([], |r| r.get::<_, String>(0)).unwrap();
        rows.map(Result::unwrap).collect()
    };
    let shown = serde_json::to_string(&*lab.shown.lock().unwrap()).unwrap();
    for (what, text) in [
        ("the assistant's result", out.text.clone()),
        (
            "the record",
            serde_json::to_string(&lab.stored(&c.id)).unwrap(),
        ),
        ("the page", shown),
        ("the ledger", bodies.join("\n")),
        ("the log", crate::applog::recent_lines().join("\n")),
    ] {
        assert!(!text.contains(TYPED), "{what} holds the key: {text}");
    }
}

// The incident's own change, taken back by its counter-change: the block
// reads exactly as it did, the key in the unit's encrypted form included,
// typed in a transaction, with no reboot and no revision restore.
#[tokio::test(flavor = "multi_thread")]
async fn fortios_a_phase1_change_is_undone_exactly_by_its_counter_change() {
    let lab = lab_as(FakeKind::FortiOs).await;
    lab.dev.fortios_load(TUNNELS);
    let before = tunnels_block(&lab);
    let slot = format!("set psksecret {}", secret_lines::SLOT);
    let (_, c) = lab
        .propose_typing(
            on_tu1(&["set keylife 3600", &slot, "set dpd on-idle"]),
            &[(0, 3, "Fixture-Typed-Psk-8")],
        )
        .await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::Verified, "{}", t.message);
    // Said before approval, the key masked.
    let undo = t.undo.as_ref().expect("the dialog says how it is undone");
    assert!(undo.automatic, "{undo:?}");
    let said: Vec<&str> = undo.lines.iter().map(|l| l.trim()).collect();
    assert!(
        said.contains(&"set keylife 28800") && said.contains(&"unset dpd"),
        "{said:?}"
    );
    assert!(
        said.iter()
            .any(|l| l.starts_with("set psksecret") && l.contains(redact::MARK)),
        "{said:?}"
    );
    assert_ne!(tunnels_block(&lab), before);
    let mark = lab.dev.asked().len();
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
    assert_eq!(
        tunnels_block(&lab),
        before,
        "the block reads exactly as before"
    );
    let asked = lab.asked_since(mark);
    let start = asked
        .iter()
        .position(|a| a == "execute config-transaction start")
        .unwrap_or_else(|| panic!("{asked:?}"));
    let key = asked
        .iter()
        .position(|a| a == "set psksecret ENC FIXTUREstoredPSKform0001==")
        .unwrap_or_else(|| panic!("{asked:?}"));
    let commit = asked
        .iter()
        .position(|a| a == "execute config-transaction commit")
        .unwrap_or_else(|| panic!("{asked:?}"));
    assert!(start < key && key < commit, "{asked:?}");
    assert!(
        !asked.iter().any(|a| a.starts_with("execute restore")
            || a.contains("revision")
            || a.contains("reboot")),
        "{asked:?}"
    );
    assert!(!serde_json::to_string(&back)
        .unwrap()
        .contains("FIXTUREstoredPSKform0001"));
}

#[tokio::test(flavor = "multi_thread")]
async fn fortios_an_entry_deleted_and_one_created_are_put_back_in_their_place() {
    let lab = lab_as(FakeKind::FortiOs).await;
    lab.dev.fortios_load(TUNNELS);
    let before = tunnels_block(&lab);
    let args = json!({ "target": "SW1", "commands": [
        "config vpn ipsec phase1-interface",
        "delete \"TU2\"",
        "edit \"TU9\"",
        "set interface \"port1\"",
        "next",
        "end",
    ], "reason": "replace a tunnel" });
    let (_, c) = lab.propose_and(args, all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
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
    assert_eq!(tunnels_block(&lab), before);
}

// What Corelens cannot work out the reverse of is said before the push, and
// approving it needs the engineer's own tick, never given for them.
#[tokio::test(flavor = "multi_thread")]
async fn fortios_a_change_corelens_cannot_undo_needs_the_engineers_tick() {
    let lab = lab_as(FakeKind::FortiOs).await;
    lab.dev.fortios_load(&[
        "config firewall addrgrp",
        "    edit \"G1\"",
        "        set member \"A1\"",
        "    next",
        "end",
    ]);
    let args = json!({ "target": "SW1", "commands": ["config firewall addrgrp", "edit \"G1\"", "append member \"A2\"", "next", "end"], "reason": "add A2" });
    let (_, (refused, id)) = lab
        .when_shown(lab.call("propose_config_change", args), |c| {
            let t = &c.targets[0];
            let undo = t.undo.clone().expect("said before approval");
            assert!(!undo.automatic && undo.how.contains("append"), "{undo:?}");
            let (approve, typed) = all(&c);
            let refused =
                decide_as_operator(&lab.state, &lab.hub, &c.id, approve.clone(), &typed, None)
                    .unwrap_err();
            assert!(lab.hub.is_waiting(&c.id));
            decide_with_extras(
                &lab.state,
                &lab.hub,
                &c.id,
                approve,
                &typed,
                decide::Extras {
                    values: Vec::new(),
                    accepted: vec![0],
                },
            )
            .unwrap();
            (refused, c.id)
        })
        .await;
    assert!(
        refused.contains("I accept this cannot be undone by Corelens"),
        "{refused}"
    );
    let c = lab.stored(&id);
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    assert!(lab.running_text().contains("set member \"A1\" \"A2\""));
}

// After a failed push the assistant is told what was sent, what the unit
// said and what state it is in, so it reports that instead of guessing.
#[tokio::test(flavor = "multi_thread")]
async fn fortios_a_failed_push_says_what_was_sent_what_the_unit_said_and_its_state() {
    let lab = lab_as(FakeKind::FortiOs).await;
    lab.dev.fortios_load(TUNNELS);
    lab.dev.refuse("set keylife 3600");
    let (out, c) = lab.propose_and(on_tu1(&["set keylife 3600"]), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::PushFailed,
        "{}",
        c.targets[0].message
    );
    for said in [
        "state of the device now:",
        "lines sent to the device",
        "set keylife 3600",
        "Command parse error",
        "do not guess",
    ] {
        assert!(out.text.contains(said), "{said}: {}", out.text);
    }
}

// A FortiGate's whole `show` runs to tens of thousands of lines and takes
// most of a minute; a change reads, before and after, only the blocks its
// lines are in, and the one that holds the save mode.
#[tokio::test(flavor = "multi_thread")]
async fn fortios_a_change_reads_only_the_blocks_its_lines_touch() {
    let lab = lab_as(FakeKind::FortiOs).await;
    let (_, c) = lab.propose_and(label_port5("LAB-PORT"), all).await;
    let t = &c.targets[0];
    assert_eq!(
        t.status,
        TargetStatus::Verified,
        "{} {:?}",
        t.message,
        lab.dev.asked()
    );
    let asked = lab.dev.asked();
    assert!(
        !asked.iter().any(|a| a == "show"),
        "the whole configuration was read: {asked:?}"
    );
    assert!(
        asked
            .iter()
            .filter(|a| *a == "show system interface")
            .count()
            >= 3,
        "read for the proposal, before and after the push: {asked:?}"
    );
    assert!(asked.iter().any(|a| a == "show system global"), "{asked:?}");
    assert!(
        !asked.iter().any(|a| a.starts_with("show system snmp")),
        "{asked:?}"
    );
    // The diff over those blocks is the change and nothing else.
    let changed: Vec<(String, String)> = t
        .actual
        .iter()
        .filter(|d| d.mark != " ")
        .map(|d| (d.mark.clone(), d.text.trim().to_string()))
        .collect();
    assert_eq!(
        changed,
        [
            ("-".to_string(), "set description \"spare\"".to_string()),
            ("+".to_string(), "set description \"LAB-PORT\"".to_string()),
        ],
        "{:?}",
        t.actual
    );
    assert!(
        t.snapshot.contains("config system interface"),
        "{}",
        t.snapshot
    );
    assert!(!t.snapshot.contains("snmp community"), "{}", t.snapshot);
}

// The save mode is read from its own block, so a unit that saves only by
// hand is still known as one when the whole configuration is not read.
#[tokio::test(flavor = "multi_thread")]
async fn fortios_the_save_mode_is_known_from_the_blocks_read() {
    let lab = lab_as(FakeKind::FortiOs).await;
    lab.dev.fortios_save_mode("manual", None);
    let (_, c) = lab.propose_and(label_port5("LAB-PORT"), all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::Verified, "{}", t.message);
    assert!(!lab.dev.asked().iter().any(|a| a == "show"));
    assert_eq!(
        t.safety_net
            .as_ref()
            .and_then(|n| n.save.clone())
            .as_deref(),
        Some("execute cfg save")
    );
}

// A block that cannot be read on its own is read as part of the whole
// configuration, before and after alike.
#[tokio::test(flavor = "multi_thread")]
async fn fortios_a_block_that_cannot_be_read_alone_falls_back_to_the_whole_configuration() {
    let lab = lab_as(FakeKind::FortiOs).await;
    lab.dev.refuse("show system global");
    let (_, c) = lab.propose_and(label_port5("LAB-PORT"), all).await;
    let t = &c.targets[0];
    assert_eq!(
        t.status,
        TargetStatus::Verified,
        "{} {:?}",
        t.message,
        lab.dev.asked()
    );
    assert!(
        lab.dev.asked().iter().any(|a| a == "show"),
        "{:?}",
        lab.dev.asked()
    );
    assert!(t.snapshot.contains("snmp community"), "{}", t.snapshot);
    assert!(
        t.actual
            .iter()
            .any(|d| d.mark == "+" && d.text.contains("LAB-PORT")),
        "{:?}",
        t.actual
    );
}
