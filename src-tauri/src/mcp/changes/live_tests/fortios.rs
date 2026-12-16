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

#[tokio::test(flavor = "multi_thread")]
async fn fortios_offers_no_rollback_and_never_a_revision_restore() {
    let lab = lab_as(FakeKind::FortiOs).await;
    let (_, c) = lab.propose_and(label_port5("LAB-PORT"), all).await;
    assert_eq!(
        c.targets[0].status,
        TargetStatus::Verified,
        "{}",
        c.targets[0].message
    );
    let mark = lab.dev.asked().len();
    let why = lab.plan_rollback_result(&c.id, 0).unwrap_err();
    assert!(
        why.contains("revision restore") && why.contains("never proposes"),
        "{why}"
    );
    assert!(
        lab.asked_since(mark).is_empty(),
        "planning reads nothing: {:?}",
        lab.asked_since(mark)
    );
    assert!(lab.dev.running().join("\n").contains("LAB-PORT"));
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
