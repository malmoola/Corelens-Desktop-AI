//! A ping or a traceroute from a device, sent by the chat as a read: at
//! once, with no dialog and no change proposed, in the platform's bounded
//! form; any other form is answered with a refusal and never sent. The
//! device here is a fake that answers what it is told to, and every
//! address is invented.

use super::*;
use crate::mcp::investigations as inv;

const PING: &str = "ping 192.0.2.1 repeat 5 timeout 2";
const REPLY: &str = "Type escape sequence to abort.
Sending 5, 100-byte ICMP Echos to 192.0.2.1, timeout is 2 seconds:
!!!!!
Success rate is 100 percent (5/5), round-trip min/avg/max = 1/2/4 ms
";

fn provider(fake: &FakeProvider) -> anthropic::Anthropic {
    let mut p = anthropic::Anthropic::new(
        zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
        "claude-opus-5-5".into(),
    );
    p.base = fake.base.clone();
    p
}

/// How many investigations were put to the engineer during a turn.
fn dialogs(desk: &Desk) -> Arc<std::sync::atomic::AtomicUsize> {
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = Arc::clone(&asked);
    desk.hub.investigations.report_to(move |c| {
        if c.what == inv::What::Proposed {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    });
    asked
}

#[tokio::test(flavor = "multi_thread")]
async fn the_chat_pings_from_a_device_at_once_and_reads_the_reply() {
    let desk = desk().await;
    desk.dev.answer(PING, REPLY);
    let asked = dialogs(&desk);
    let fake = fake_provider(
        "text/event-stream",
        anthropic_replies(
            "run_show_command",
            json!({ "target": "SW1", "command": PING }),
        ),
    )
    .await;
    desk.turn(&provider(&fake), "Can SW1 reach 192.0.2.1?", 15)
        .await
        .unwrap();
    let events = desk.events.lock().unwrap().clone();
    assert!(
        events.iter().any(|e| matches!(e, ChatEvent::ToolResult { name, is_error: false, text, .. } if name == "run_show_command" && text.contains("Success rate is 100 percent (5/5)"))),
        "{events:?}"
    );
    assert!(
        desk.dev.asked().contains(&PING.to_string()),
        "{:?}",
        desk.dev.asked()
    );
    // The reply went back to the model, and nothing waited for a person.
    let bodies = fake.bodies.lock().unwrap().clone();
    assert!(
        bodies[1].contains("Success rate is 100 percent"),
        "{}",
        bodies[1]
    );
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert!(store::list(&desk.state.db.lock().unwrap(), None, 10)
        .unwrap()
        .is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ping_the_chat_asks_for_in_another_form_is_refused_and_never_sent() {
    for command in [
        "ping 192.0.2.1 repeat 100000",
        "ping 192.0.2.1 repeat 5 timeout 0",
        "ping 192.0.2.0/24",
        "ping 192.0.2.1 sweep 100 1500 100",
        "ping",
        // Another platform's form, refused once the switch is known.
        "ping 192.0.2.1 count 5",
    ] {
        let desk = desk().await;
        let fake = fake_provider(
            "text/event-stream",
            anthropic_replies(
                "run_show_command",
                json!({ "target": "SW1", "command": command }),
            ),
        )
        .await;
        desk.turn(&provider(&fake), "Can SW1 reach 192.0.2.1?", 15)
            .await
            .unwrap();
        let events = desk.events.lock().unwrap().clone();
        assert!(
            events.iter().any(|e| matches!(e, ChatEvent::ToolResult { name, is_error: true, text, .. } if name == "run_show_command" && text.contains("was refused"))),
            "{command}: {events:?}"
        );
        assert!(
            !desk.dev.asked().iter().any(|c| c.starts_with("ping")),
            "{command} reached the device: {:?}",
            desk.dev.asked()
        );
    }
}
