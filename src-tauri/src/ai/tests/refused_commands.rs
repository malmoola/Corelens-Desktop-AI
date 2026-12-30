//! A command a device does not take, in a turn of the chat: the model is
//! handed the device's own words as a failure, the same line is not sent to
//! that device again, the device's help is a read, and another form goes
//! through. The device is a fake that answers what it is told to; the help
//! text is written here in the shape a command reference shows.

use super::*;
use crate::mcp::show;

const WRONG: &str = "show ip interfce brief";
const HELP: &str = "show ip ?";
const RIGHT: &str = "show ip interface brief";

fn provider(fake: &FakeProvider) -> anthropic::Anthropic {
    let mut p = anthropic::Anthropic::new(
        zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
        "claude-opus-5-5".into(),
    );
    p.base = fake.base.clone();
    p
}

fn reads(id: &str, command: &str) -> String {
    anthropic_calls(
        id,
        "run_show_command",
        json!({ "target": "SW1", "command": command }),
        10,
        5,
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_command_is_looked_into_and_another_form_goes_through() {
    let desk = desk().await;
    desk.dev.answer(
        WRONG,
        "                  ^\n% Invalid input detected at '^' marker.\n",
    );
    desk.dev.answer(
        HELP,
        "  arp        IP ARP table\n  interface  IP interface status and configuration\n\nSW1#show ip \n% Incomplete command.\n",
    );
    desk.dev.answer(
        RIGHT,
        "Interface  IP-Address  OK? Method Status Protocol\nVlan10     192.0.2.10  YES manual up     up\n",
    );
    let fake = fake_provider(
        "text/event-stream",
        vec![
            reads("toolu_1", WRONG),
            // The same line once more, spaced and shortened another way.
            reads("toolu_2", "sh ip  interfce brief"),
            reads("toolu_3", HELP),
            reads("toolu_4", RIGHT),
            anthropic_says("Vlan10 is up (SW1 \u{b7} show ip interface brief)."),
        ],
    )
    .await;
    desk.turn(&provider(&fake), "Is Vlan10 up on SW1?", 15)
        .await
        .unwrap();
    let events = desk.events.lock().unwrap().clone();
    let results: Vec<(bool, String)> = events
        .iter()
        .filter_map(|e| match e {
            ChatEvent::ToolResult {
                name,
                is_error,
                text,
                ..
            } if name == "run_show_command" => Some((*is_error, text.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(results.len(), 4, "{results:?}");
    // The refusal: a failure, in the device's words, with what to do.
    let (failed, said) = &results[0];
    assert!(*failed, "{said}");
    assert!(
        said.contains("Cisco IOS / IOS-XE 15.2(4)E7 did not take `show ip interfce brief`"),
        "{said}"
    );
    assert!(
        said.contains("% Invalid input detected at '^' marker.")
            && said.contains("Its `^` marker stands under `interfce`."),
        "{said}"
    );
    assert!(said.contains(show::TRY_ANOTHER_FORM), "{said}");
    // The same line: answered here, and the device not asked it twice.
    let (failed, said) = &results[1];
    assert!(
        *failed && said.starts_with("Not sent: SW1 was sent this exact line"),
        "{said}"
    );
    let asked = desk.dev.asked();
    assert_eq!(
        asked.iter().filter(|c| c.contains("interfce")).count(),
        1,
        "{asked:?}"
    );
    // Its help, and the form it takes.
    let (failed, said) = &results[2];
    assert!(
        !*failed && said.contains("interface  IP interface status"),
        "{said}"
    );
    let (failed, said) = &results[3];
    assert!(!*failed && said.contains("Vlan10     192.0.2.10"), "{said}");
    // Each of them went back to the model.
    let bodies = fake.bodies.lock().unwrap().clone();
    assert!(bodies[1].contains("did not take"), "{}", bodies[1]);
    assert!(
        bodies[2].contains("Not sent: SW1 was sent this exact line"),
        "{}",
        bodies[2]
    );
}

/// A model that goes on sending forms a device does not take is told to
/// stop, and then is no longer sent to that device in the answer.
#[tokio::test(flavor = "multi_thread")]
async fn forms_a_device_keeps_refusing_come_to_an_end() {
    let desk = desk().await;
    let many = crate::ai::tried::MAX_REFUSED + 2;
    let mut replies: Vec<String> = (1..=many)
        .map(|i| reads(&format!("toolu_{i}"), &format!("show bogus form{i}")))
        .collect();
    replies.push(anthropic_says("SW1 took none of the forms tried."));
    let fake = fake_provider("text/event-stream", replies).await;
    desk.turn(&provider(&fake), "What does SW1 say?", 30)
        .await
        .unwrap();
    let events = desk.events.lock().unwrap().clone();
    let results: Vec<String> = events
        .iter()
        .filter_map(|e| match e {
            ChatEvent::ToolResult {
                name,
                text,
                is_error: true,
                ..
            } if name == "run_show_command" => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(results.len(), many, "{results:?}");
    let told = crate::ai::tried::MAX_FORMS;
    assert!(
        !results[told - 2].contains("Stop trying forms"),
        "{}",
        results[told - 2]
    );
    assert!(
        results[told - 1].contains("Stop trying forms"),
        "{}",
        results[told - 1]
    );
    for stopped in &results[crate::ai::tried::MAX_REFUSED..] {
        assert!(
            stopped.contains("nothing more is sent to it now"),
            "{stopped}"
        );
    }
    let sent = desk
        .dev
        .asked()
        .iter()
        .filter(|c| c.starts_with("show bogus"))
        .count();
    assert_eq!(sent, crate::ai::tried::MAX_REFUSED);
}
