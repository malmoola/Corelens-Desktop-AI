//! A command that acts on a device without being configuration: shown
//! whole, sent only once approved, and nothing beside it.

use super::*;

impl Lab {
    /// Proposes commands and decides them as the engineer would.
    async fn command_and(
        &self,
        commands: &[&str],
        decide: impl FnOnce(&Change) -> (Vec<u32>, Vec<String>),
    ) -> (corelens_mcp::Outcome, Change) {
        let args = json!({ "target": "SW1", "commands": commands, "reason": "fixture" });
        let (out, id) = self
            .when_shown(self.call("propose_device_command", args), |c| {
                let (approve, typed) = decide(&c);
                decide_as_operator(&self.state, &self.hub, &c.id, approve, &typed, None).unwrap();
                c.id
            })
            .await;
        (out, self.stored(&id))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approved_command_is_sent_and_what_it_printed_comes_back() {
    let lab = lab().await;
    lab.dev.answer("clear counters", "Cleared 24 counters\n");
    let before = lab.dev.running();
    let (out, c) = lab
        .command_and(&["clear counters"], |c| {
            assert_eq!(c.kind, Kind::Command);
            assert_eq!(c.targets[0].commands, ["clear counters"]);
            assert!(!lab.dev.asked().iter().any(|a| a.starts_with("clear")));
            // Light: a tick is enough.
            (vec![0], Vec::new())
        })
        .await;
    assert!(!out.is_error, "{}", out.text);
    assert_eq!(c.status, ChangeStatus::Done, "{}", c.targets[0].message);
    assert_eq!(c.targets[0].status, TargetStatus::CommandSent);
    assert!(out.text.contains("Cleared 24 counters"), "{}", out.text);
    let sent = lab.dev.asked();
    assert_eq!(sent.iter().filter(|a| *a == "clear counters").count(), 1);
    assert!(
        !sent
            .iter()
            .any(|a| a.starts_with("conf") || a.starts_with("copy") || a.starts_with("write")),
        "{sent:?}"
    );
    assert_eq!(lab.dev.running(), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_denied_command_is_never_sent() {
    let lab = lab().await;
    let (out, c) = lab
        .command_and(&["reload"], |_| (Vec::new(), Vec::new()))
        .await;
    assert_eq!(c.status, ChangeStatus::Denied);
    assert!(out.text.contains("denied"), "{}", out.text);
    assert!(!lab.dev.asked().iter().any(|a| a == "reload"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reload_needs_the_name_typed_and_its_question_is_answered() {
    let lab = lab().await;
    lab.dev
        .stall("reload in 5", "Proceed with reload? [confirm]");
    let (out, c) = lab
        .command_and(&["reload in 5"], |c| {
            assert_eq!(c.targets[0].assessment.hard_blocks.len(), 1);
            let refused =
                decide_as_operator(&lab.state, &lab.hub, &c.id, vec![0], &[], None).unwrap_err();
            assert!(refused.contains("type its name"), "{refused}");
            (vec![0], vec!["SW1".into()])
        })
        .await;
    assert_eq!(c.status, ChangeStatus::Done, "{}", c.targets[0].message);
    assert!(out.text.contains("Proceed with reload?"), "{}", out.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reload_that_takes_the_session_with_it_is_not_a_failure() {
    let lab = lab().await;
    lab.dev.drop_unanswered("reload");
    let (_, c) = lab.command_and(&["reload"], all).await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::CommandSent, "{}", t.message);
    assert!(t.message.contains("not checked"), "{}", t.message);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_command_stops_the_rest_but_debugging_is_still_turned_off() {
    let lab = lab().await;
    lab.dev
        .answer("debug ip ospf adj", "OSPF adjacency debugging is on\n");
    lab.dev.answer(
        "undebug all",
        "All possible debugging has been turned off\n",
    );
    lab.dev.refuse("clear nonsense");
    let (out, c) = lab
        .command_and(
            &[
                "debug ip ospf adj",
                "clear nonsense",
                "clear counters",
                "undebug all",
            ],
            all,
        )
        .await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::CommandFailed, "{}", t.message);
    assert!(
        t.message
            .contains("Not sent or not taken: `clear counters`"),
        "{}",
        t.message
    );
    let sent = lab.dev.asked();
    assert!(!sent.iter().any(|a| a == "clear counters"), "{sent:?}");
    assert!(sent.iter().any(|a| a == "undebug all"), "{sent:?}");
    assert!(out.text.contains("refused"), "{}", out.text);
}

// The session that held the debug died before it was turned off, and
// nothing said the debugging was still on.
#[tokio::test(flavor = "multi_thread")]
async fn debugging_whose_session_died_is_turned_off_in_a_new_one_or_said_to_be_on() {
    let lab = lab().await;
    lab.dev
        .answer("debug ip packet", "IP packet debugging is on\n");
    lab.dev.drop_unanswered("undebug");
    let (_, c) = lab
        .command_and(&["debug ip packet", "undebug all"], all)
        .await;
    let t = &c.targets[0];
    assert_eq!(t.status, TargetStatus::CommandFailed, "{}", t.message);
    assert!(
        t.message.contains("debugging may still be on"),
        "{}",
        t.message
    );
    let tries = lab
        .dev
        .asked()
        .iter()
        .filter(|a| *a == "undebug all")
        .count();
    assert_eq!(tries, 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shortened_configuration_word_on_a_fortigate_is_refused_before_it_is_shown() {
    let lab = lab_as(FakeKind::FortiOs).await;
    let out = lab
        .call(
            "propose_device_command",
            json!({ "target": "SW1", "commands": ["c firewall policy", "delete 5", "end"], "reason": "x" }),
        )
        .await;
    assert!(
        out.is_error && out.text.contains("propose_config_change"),
        "{}",
        out.text
    );
    assert!(lab.shown.lock().unwrap().is_empty());
    assert!(!lab.dev.asked().iter().any(|a| a.contains("firewall")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_a_debug_prints_is_in_neither_the_answer_the_record_nor_the_ledger() {
    let lab = lab().await;
    lab.dev.answer(
        "debug crypto fixture",
        "peer 192.0.2.1\npre-shared key: fixture-not-a-key-0\n",
    );
    let (out, c) = lab
        .command_and(&["debug crypto fixture", "undebug all"], all)
        .await;
    let ledger = {
        let conn = lab.state.db.lock().unwrap();
        crate::mcp::ledger::records(&conn, &crate::mcp::ledger::project_chain("p1"))
            .unwrap()
            .into_iter()
            .map(|r| r.3.to_string())
            .collect::<String>()
    };
    let record = serde_json::to_string(&c).unwrap();
    for (place, text) in [
        ("answer", &out.text),
        ("record", &record),
        ("ledger", &ledger),
    ] {
        assert!(!text.contains("fixture-not-a-key-0"), "{place}: {text}");
    }
    assert!(ledger.contains("debug crypto fixture"));
}

#[tokio::test(flavor = "multi_thread")]
async fn configuration_and_a_secret_are_refused_before_the_device_is_reached() {
    let lab = lab().await;
    for commands in [
        json!(["configure terminal", "no ip routing"]),
        json!(["write memory"]),
        json!(["show version"]),
        json!([format!(
            "clear x password {}",
            crate::mcp::fake_device::PASSWORD
        )]),
    ] {
        let out = lab
            .call(
                "propose_device_command",
                json!({ "target": "SW1", "commands": commands, "reason": "x" }),
            )
            .await;
        assert!(out.is_error, "{commands}: {}", out.text);
        assert!(!out.text.contains(crate::mcp::fake_device::PASSWORD));
    }
    assert!(lab.dev.asked_all().is_empty(), "{:?}", lab.dev.asked_all());
}
