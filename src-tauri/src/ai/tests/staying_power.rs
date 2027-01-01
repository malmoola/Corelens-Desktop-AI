//! A turn that does not stop in the middle: a provider that is busy, a
//! stream that is cut, a reply with nothing in it, a conversation that
//! has grown past what the model reads, a result longer than one message
//! takes, and what is kept of a turn that does end early.

use super::*;
use crate::ai::transcript;

/// How a turn of these tests is run.
#[derive(Clone, Copy)]
struct How {
    resume: bool,
    /// Approve every dialog the turn raises, as the other tests' desk does.
    approve: bool,
    max_tool_calls: usize,
}

const PLAIN: How = How {
    resume: false,
    approve: true,
    max_tool_calls: 15,
};

impl Desk {
    async fn run(&self, p: &dyn Provider, text: &str, how: How) -> Result<(), String> {
        self.run_seeing(p, text, how, &|_| {}).await
    }

    /// [`Desk::run`], with each event shown to `see` as it comes.
    async fn run_seeing(
        &self,
        p: &dyn Provider,
        text: &str,
        how: How,
        see: &(dyn Fn(&ChatEvent) + Send + Sync),
    ) -> Result<(), String> {
        let activity = |_: &Activity| {};
        let hub = &self.hub;
        let emit_change = move |c: &crate::mcp::changes::Change| {
            if how.approve && c.status == ChangeStatus::Pending && hub.is_waiting(&c.id) {
                let _ = crate::mcp::changes::decide_as_operator(
                    &self.state,
                    hub,
                    &c.id,
                    vec![0],
                    &[c.targets[0].device.clone()],
                    None,
                );
            }
        };
        let host = Host {
            state: &self.state,
            templates: Some(ntc()),
            ssh_port: self.dev.port,
            emit: &activity,
            changes: Some(&self.hub),
            emit_change: &emit_change,
            source: Source::Chat {
                provider: p.id().into(),
                model: p.model().into(),
            },
            app: None,
        };
        let events = Arc::clone(&self.events);
        let emit = move |e: ChatEvent| {
            see(&e);
            events.lock().unwrap().push(e)
        };
        chat::run_turn(
            &host,
            "p1",
            &ChatConfig {
                provider: p,
                max_tool_calls: how.max_tool_calls,
                tool_output_chars: 12_000,
                copilot: None,
                context: None,
                resume: how.resume,
            },
            text,
            &emit,
            &|_| {},
        )
        .await
    }

    fn events(&self) -> Vec<ChatEvent> {
        self.events.lock().unwrap().clone()
    }

    fn notices(&self) -> Vec<String> {
        self.events()
            .into_iter()
            .filter_map(|e| match e {
                ChatEvent::Notice { message } => Some(message),
                _ => None,
            })
            .collect()
    }

    fn rows(&self) -> Vec<Message> {
        transcript::list(&self.state.db.lock().unwrap(), "p1", 500)
            .unwrap()
            .into_iter()
            .map(|r| r.message)
            .collect()
    }

    fn notes(&self) -> Vec<(String, String)> {
        transcript::notes(&self.state.db.lock().unwrap(), "p1", 0)
            .unwrap()
            .into_iter()
            .map(|n| (n.kind, n.text))
            .collect()
    }
}

fn refusal(status: &str, body: Value) -> String {
    format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\nconnection: close\r\n\r\n{body}"
    )
}

fn overloaded() -> String {
    refusal(
        "529 Overloaded",
        json!({ "type": "error", "error": { "type": "overloaded_error", "message": "Overloaded" } }),
    )
}

/// The requests a fake provider was sent, read as JSON.
fn sent(fake: &FakeProvider) -> Vec<Value> {
    fake.bodies
        .lock()
        .unwrap()
        .iter()
        .map(|b| serde_json::from_str(b).unwrap_or_default())
        .collect()
}

/// The newest message of a request.
fn newest(body: &Value) -> String {
    body["messages"]
        .as_array()
        .and_then(|m| m.last())
        .map(Value::to_string)
        .unwrap_or_default()
}

// A provider that is overloaded for a while: the turn waits and asks
// again, and the engineer is told it is waiting. The turn used to end on
// the third refusal, two seconds and four seconds after the first.
#[tokio::test(flavor = "multi_thread")]
async fn a_busy_provider_is_asked_again_until_it_answers() {
    let desk = desk().await;
    let mut replies = vec![overloaded(); 5];
    replies.push(anthropic_says("SW1 is fine."));
    let fake = fake_provider("text/event-stream", replies).await;
    desk.run(&anthropic_on(&fake), "How is SW1?", PLAIN)
        .await
        .expect("the turn outlasts five refusals");
    assert_eq!(sent(&fake).len(), 6);
    let waits: Vec<String> = desk
        .events()
        .into_iter()
        .filter_map(|e| match e {
            ChatEvent::Waiting {
                message,
                discard,
                for_you,
            } => {
                assert!(!discard && !for_you, "nothing had been shown");
                Some(message)
            }
            _ => None,
        })
        .collect();
    assert_eq!(waits.len(), 5, "{waits:?}");
    assert!(
        waits[0].contains("overloaded") && waits[0].contains("attempt 2 of 7"),
        "{}",
        waits[0]
    );
    assert!(
        matches!(desk.rows().last(), Some(Message::Assistant { text, .. }) if text == "SW1 is fine.")
    );
    assert!(desk.notes().is_empty(), "nothing ended this turn early");
}

// Local only turned on while the turn waits for a busy provider: the
// request is not sent again when the wait is over. It used to go up to
// six more times, over minutes, on the word of a check made before the
// first sending.
#[tokio::test(flavor = "multi_thread")]
async fn local_only_turned_on_while_a_busy_provider_is_waited_for_ends_the_sending() {
    let desk = desk().await;
    let mut replies = vec![overloaded(); 3];
    replies.push(anthropic_says("SW1 is fine."));
    let fake = fake_provider("text/event-stream", replies).await;
    let state = &desk.state;
    let turned = std::sync::atomic::AtomicBool::new(false);
    let see = |e: &ChatEvent| {
        if matches!(e, ChatEvent::Waiting { .. })
            && !turned.swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            crate::db::set_setting(&state.db.lock().unwrap(), "aiLocalOnly", Some("1")).unwrap();
        }
    };
    let why = desk
        .run_seeing(&anthropic_on(&fake), "How is SW1?", PLAIN, &see)
        .await
        .unwrap_err();
    assert!(why.contains("Local only is on"), "{why}");
    assert_eq!(sent(&fake).len(), 1, "nothing was sent after the switch");
}

// The same for any sender: asked after each wait, and its no is final.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_may_no_longer_be_sent_is_not_sent_again_after_its_wait() {
    let mut replies = vec![overloaded(); 3];
    replies.push(anthropic_says("SW1 is fine."));
    let fake = fake_provider("text/event-stream", replies).await;
    let turn = Turn {
        system: String::new(),
        messages: vec![Message::User {
            text: "How is SW1?".into(),
        }],
        tools: Vec::new(),
        max_tokens: 64,
    };
    let asked = std::sync::atomic::AtomicUsize::new(0);
    // Allowed after the first wait, not after the second.
    let may_send = || match asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
        0 => Ok(()),
        _ => Err("no longer allowed".to_string()),
    };
    let out = send(
        &anthropic_on(&fake),
        &turn,
        &redact::Secrets::default(),
        &|_| {},
        &|_| {},
        &may_send,
    )
    .await;
    assert!(
        matches!(&out, Err(ProviderError::Other(why)) if why == "no longer allowed"),
        "{out:?}"
    );
    assert_eq!(sent(&fake).len(), 2, "one sending, one more while allowed");
}

// Every status that says "later" is one: Anthropic's 502, 503 and 504
// ended the turn at once, as any refusal of the request itself does.
#[tokio::test(flavor = "multi_thread")]
async fn a_gateway_error_is_asked_again_and_a_refused_key_is_not() {
    let desk = desk().await;
    let fake = fake_provider(
        "text/event-stream",
        vec![
            refusal("503 Service Unavailable", json!({ "type": "error", "error": { "type": "api_error", "message": "upstream connect error" } })),
            refusal("504 Gateway Timeout", json!({})),
            anthropic_says("SW1 is fine."),
        ],
    )
    .await;
    desk.run(&anthropic_on(&fake), "How is SW1?", PLAIN)
        .await
        .expect("a gateway error passes");
    assert_eq!(sent(&fake).len(), 3);

    let desk = super::desk().await;
    let fake = fake_provider(
        "text/event-stream",
        vec![refusal("401 Unauthorized", json!({ "type": "error", "error": { "type": "authentication_error", "message": "invalid x-api-key" } }))],
    )
    .await;
    let why = desk
        .run(&anthropic_on(&fake), "How is SW1?", PLAIN)
        .await
        .unwrap_err();
    assert!(why.contains("API key was refused"), "{why}");
    assert_eq!(sent(&fake).len(), 1, "a refused key is not tried again");
    // The reason is kept with the conversation, for a panel opened later.
    assert_eq!(desk.notes(), [("error".to_string(), why)]);
}

// A stream cut on the way (it closes with no stop reason) is not an
// answer: what had been shown of it is dropped and it is asked for again.
// It used to be kept as the whole answer, a sentence ending anywhere.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_cut_on_the_way_is_asked_for_again_from_its_start() {
    let desk = desk().await;
    let cut = sse(&[
        json!({ "type": "message_start", "message": { "usage": { "input_tokens": 10 } } }),
        json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "SW1 is the access" } }),
    ]);
    let fake = fake_provider(
        "text/event-stream",
        vec![cut, anthropic_says("SW1 is the access switch of rack 4.")],
    )
    .await;
    desk.run(&anthropic_on(&fake), "What is SW1?", PLAIN)
        .await
        .expect("the answer is asked for again");
    assert_eq!(sent(&fake).len(), 2);
    assert_eq!(sent(&fake)[0], sent(&fake)[1], "the same request, again");
    let events = desk.events();
    let dropped = events
        .iter()
        .position(|e| matches!(e, ChatEvent::Waiting { discard: true, .. }))
        .expect("the panel is told to drop what it showed");
    let shown_before = events[..dropped]
        .iter()
        .any(|e| matches!(e, ChatEvent::Text { text } if text == "SW1 is the access"));
    assert!(shown_before, "the cut part had been shown: {events:?}");
    let kept: Vec<Message> = desk
        .rows()
        .into_iter()
        .filter(|m| matches!(m, Message::Assistant { .. }))
        .collect();
    assert!(
        matches!(&kept[..], [Message::Assistant { text, .. }] if text == "SW1 is the access switch of rack 4."),
        "only the whole answer is kept: {kept:?}"
    );
}

// A tool call cut on the way is never run: half an argument list would
// have been run as if it were whole.
#[tokio::test(flavor = "multi_thread")]
async fn a_tool_call_cut_on_the_way_is_not_run() {
    let desk = desk().await;
    let cut = sse(&[
        json!({ "type": "message_start", "message": { "usage": { "input_tokens": 10 } } }),
        json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "tool_use", "id": "toolu_1", "name": "get_device", "input": {} } }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "input_json_delta", "partial_json": "{\"target\": \"SW1\"}" } }),
        json!({ "type": "content_block_stop", "index": 0 }),
    ]);
    let fake = fake_provider(
        "text/event-stream",
        vec![cut, anthropic_says("SW1 is a switch.")],
    )
    .await;
    desk.run(&anthropic_on(&fake), "What is SW1?", PLAIN)
        .await
        .unwrap();
    assert!(
        !desk
            .events()
            .iter()
            .any(|e| matches!(e, ChatEvent::ToolCall { .. })),
        "nothing of a cut stream is acted on"
    );
}

// When every try is used up the turn ends with the reason, which is kept,
// and carrying on sends the conversation as it was left: the question is
// not asked a second time and nothing is added to it.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_ran_out_of_tries_says_why_and_is_carried_on_from_where_it_stopped() {
    let desk = desk().await;
    let mut replies = vec![anthropic_calls(
        "toolu_1",
        "get_device",
        json!({ "target": "SW1" }),
        10,
        5,
    )];
    replies.extend(vec![overloaded(); TRIES as usize]);
    replies.push(anthropic_says("SW1 is a switch."));
    let fake = fake_provider("text/event-stream", replies).await;
    let p = anthropic_on(&fake);
    let why = desk.run(&p, "What is SW1?", PLAIN).await.unwrap_err();
    assert!(why.contains("overloaded"), "{why}");
    assert_eq!(sent(&fake).len(), 1 + TRIES as usize);
    assert_eq!(desk.notes(), [("error".to_string(), why)]);

    desk.run(
        &p,
        "(carry on)",
        How {
            resume: true,
            ..PLAIN
        },
    )
    .await
    .expect("carried on");
    let bodies = sent(&fake);
    let last = bodies.last().unwrap();
    assert_eq!(
        last["messages"], bodies[1]["messages"],
        "the conversation as it was left: the question, the call, its result"
    );
    assert!(newest(last).contains("tool_result"), "{}", newest(last));
    let questions = desk
        .rows()
        .into_iter()
        .filter(|m| matches!(m, Message::User { .. }))
        .count();
    assert_eq!(questions, 1, "nothing was added as a question");
    assert!(
        matches!(desk.rows().last(), Some(Message::Assistant { text, .. }) if text == "SW1 is a switch.")
    );
}

/// A provider whose reply may take no longer than `0` to begin.
struct Impatient(anthropic::Anthropic, std::time::Duration);

impl Provider for Impatient {
    fn id(&self) -> &'static str {
        self.0.id()
    }
    fn model(&self) -> &str {
        self.0.model()
    }
    fn request(&self, turn: &Turn) -> HttpRequest {
        self.0.request(turn)
    }
    fn parser(&self) -> Box<dyn StreamParser> {
        self.0.parser()
    }
    fn error(&self, status: u16, retry_after: Option<u64>, body: &str) -> ProviderError {
        self.0.error(status, retry_after, body)
    }
    fn first_byte(&self) -> std::time::Duration {
        self.1
    }
}

// A request that is taken and never answered (the path died after it went
// out) does not leave the turn waiting until Stop: the wait for the first
// byte has an end, and then the request is sent again.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_is_never_answered_is_given_up_and_sent_again() {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let taken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = Arc::clone(&taken);
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((sock, _)) = listener.accept().await {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            // Taken, and never answered.
            held.push(sock);
        }
    });
    let desk = desk().await;
    let mut inner = anthropic::Anthropic::new(
        zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
        "claude-opus-5-5".into(),
    );
    inner.base = base;
    let p = Impatient(inner, std::time::Duration::from_millis(150));
    let ended = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        desk.run(&p, "How is SW1?", PLAIN),
    )
    .await
    .expect("the turn ends by itself");
    let why = ended.unwrap_err();
    assert!(why.contains("did not start to answer"), "{why}");
    assert_eq!(
        taken.load(std::sync::atomic::Ordering::SeqCst),
        TRIES as usize,
        "sent again each time, as any failure that may pass"
    );
}

fn anthropic_empty(stop: &str) -> String {
    sse(&[
        json!({ "type": "message_start", "message": { "usage": { "input_tokens": 40 } } }),
        json!({ "type": "message_delta", "delta": { "stop_reason": stop }, "usage": { "output_tokens": 3 } }),
        json!({ "type": "message_stop" }),
    ])
}

// A reply with nothing in it after the tools have run is asked once for
// the answer. The turn used to end there in silence, and the empty reply
// was kept and sent back, which the provider refuses.
#[tokio::test(flavor = "multi_thread")]
async fn a_reply_with_nothing_in_it_is_asked_for_the_answer_and_is_never_kept() {
    let desk = desk().await;
    let fake = fake_provider(
        "text/event-stream",
        vec![
            anthropic_calls("toolu_1", "get_device", json!({ "target": "SW1" }), 10, 5),
            anthropic_empty("end_turn"),
            anthropic_says("SW1 is a switch."),
        ],
    )
    .await;
    desk.run(&anthropic_on(&fake), "What is SW1?", PLAIN)
        .await
        .unwrap();
    let bodies = sent(&fake);
    assert_eq!(bodies.len(), 3, "asked again for the answer");
    assert!(
        newest(&bodies[2]).contains("[Corelens: carry on]"),
        "{}",
        newest(&bodies[2])
    );
    for m in bodies[2]["messages"].as_array().unwrap() {
        assert!(
            m["content"] != json!([]) && m["content"] != json!(""),
            "no message with nothing in it is sent: {m}"
        );
    }
    assert!(
        !desk.rows().iter().any(
            |m| matches!(m, Message::Assistant { text, calls, .. } if text.is_empty() && calls.is_empty())
        ),
        "an empty reply is not kept"
    );
    assert!(desk.notices().iter().any(|n| n.contains("nothing in it")));
    // What the empty reply cost is still counted.
    let total = transcript::totals(&desk.state.db.lock().unwrap(), "p1").unwrap();
    assert_eq!(total.input_tokens, 10 + 40 + 10);
}

// Still nothing the second time: the turn ends and says so, the notice is
// kept, and the next question is answered (the conversation holds nothing
// the provider would refuse).
#[tokio::test(flavor = "multi_thread")]
async fn a_model_that_stays_silent_ends_the_turn_with_a_reason_and_spoils_nothing() {
    let desk = desk().await;
    let fake = fake_provider(
        "text/event-stream",
        vec![
            anthropic_empty("end_turn"),
            anthropic_empty("end_turn"),
            anthropic_says("SW1 is a switch."),
        ],
    )
    .await;
    let p = anthropic_on(&fake);
    desk.run(&p, "What is SW1?", PLAIN).await.unwrap();
    assert_eq!(sent(&fake).len(), 2);
    let said = desk.notes();
    assert!(
        said.iter()
            .any(|(kind, text)| kind == "notice" && text.contains("ended without an answer")),
        "{said:?}"
    );
    assert!(matches!(desk.events().last(), Some(ChatEvent::Done { .. })));
    desk.run(&p, "And now?", PLAIN).await.unwrap();
    let third = &sent(&fake)[2];
    for m in third["messages"].as_array().unwrap() {
        assert!(m["content"] != json!([]), "{m}");
    }
    assert!(
        matches!(desk.rows().last(), Some(Message::Assistant { text, .. }) if text == "SW1 is a switch.")
    );
}

// A stop reason the chat does not know is said, with the reason.
#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_stop_reason_is_said_and_kept() {
    let desk = desk().await;
    let fake = fake_provider(
        "text/event-stream",
        vec![anthropic_empty("pause_turn"), anthropic_empty("pause_turn")],
    )
    .await;
    desk.run(&anthropic_on(&fake), "What is SW1?", PLAIN)
        .await
        .unwrap();
    let said = desk.notes();
    assert!(
        said.iter().any(|(_, text)| text.contains("pause_turn")),
        "{said:?}"
    );
}

fn anthropic_cut_call(tool: &str, partial: &str) -> String {
    sse(&[
        json!({ "type": "message_start", "message": { "usage": { "input_tokens": 10 } } }),
        json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "tool_use", "id": "toolu_cut", "name": tool, "input": {} } }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "input_json_delta", "partial_json": partial } }),
        json!({ "type": "message_delta", "delta": { "stop_reason": "max_tokens" }, "usage": { "output_tokens": 64000 } }),
        json!({ "type": "message_stop" }),
    ])
}

// A tool call cut at the output limit: the model is told to split it,
// since the same call again is cut again; three in a row end the turn
// with a notice that names the limit, not one about a tool that does not
// exist.
#[tokio::test(flavor = "multi_thread")]
async fn a_tool_call_cut_at_the_output_limit_is_asked_for_in_smaller_calls() {
    let desk = desk().await;
    let fake = fake_provider(
        "text/event-stream",
        vec![anthropic_cut_call(
            "run_show_command",
            "{\"target\": \"SW1\", \"command\": \"show ver",
        )],
    )
    .await;
    desk.run(&anthropic_on(&fake), "Check SW1.", PLAIN)
        .await
        .unwrap();
    let bodies = sent(&fake);
    assert_eq!(bodies.len(), 3, "three cut calls, and no fourth request");
    let back = newest(&bodies[1]);
    assert!(
        back.contains("cut off at the output limit") && back.contains("smaller calls"),
        "{back}"
    );
    assert!(!back.contains("call it again"), "{back}");
    let said = desk.notes();
    assert!(
        said.iter()
            .any(|(_, text)| text.starts_with("Stopped") && text.contains("length limit")),
        "{said:?}"
    );
    assert!(
        !said.iter().any(|(_, text)| text.contains("does not exist")),
        "{said:?}"
    );
}

/// The fixture's project with `n` switches whose lines are long.
fn many_switches(state: &crate::commands::AppState, n: usize) -> Vec<String> {
    let conn = state.db.lock().unwrap();
    let mut package = crate::db::load_project(&conn, "p1").unwrap().unwrap();
    let nodes = package.document["pages"][0]["nodes"]
        .as_array_mut()
        .unwrap();
    let first = nodes[0].clone();
    let mut names = Vec::new();
    for i in 0..n {
        let label = format!(
            "ACCESS-SWITCH-BUILDING-{:02}-FLOOR-{:02}-RACK-ROW-{i:03}",
            i % 7,
            i % 5
        );
        let mut node = first.clone();
        node["id"] = json!(format!("m{i}"));
        node["data"]["label"] = json!(label);
        node["data"]["hostname"] = json!(format!(
            "{}.distribution.campus.example.test",
            label.to_lowercase()
        ));
        nodes.push(node);
        names.push(label);
    }
    crate::db::upsert_project(&conn, &package).unwrap();
    names
}

// A result longer than one message takes is read in parts of whole
// lines, each with the call that returns the next. Its middle used to be
// left out, with advice no tool could follow: in a project of 200
// devices the ones in the middle of the list were in no result at all.
#[tokio::test(flavor = "multi_thread")]
async fn every_line_of_a_long_result_can_be_reached_by_following_its_parts() {
    let desk = desk().await;
    // With the fixture's own two devices, one page of the tool: 200.
    let names = many_switches(&desk.state, 198);
    let part =
        |id: &str, n: u64| anthropic_calls(id, "list_devices", json!({ "result_part": n }), 10, 5);
    let fake = fake_provider(
        "text/event-stream",
        vec![
            anthropic_calls("toolu_1", "list_devices", json!({}), 10, 5),
            part("toolu_2", 2),
            part("toolu_3", 3),
            part("toolu_4", 4),
            part("toolu_5", 5),
            part("toolu_6", 6),
            anthropic_says("That is every device."),
        ],
    )
    .await;
    desk.run(&anthropic_on(&fake), "List every device.", PLAIN)
        .await
        .unwrap();
    let results: Vec<String> = desk
        .events()
        .into_iter()
        .filter_map(|e| match e {
            ChatEvent::ToolResult { text, .. } => Some(text),
            _ => None,
        })
        .collect();
    assert!(
        results[0].contains("Part 1 of ")
            && results[0]
                .contains("call list_devices again with the same arguments and \"result_part\": 2"),
        "the first part says how to read on: {}",
        &results[0][results[0].len().saturating_sub(300)..]
    );
    assert!(
        !results.iter().any(|r| r.contains("characters not sent")),
        "nothing is left out of the middle"
    );
    let all = results.join("\n");
    let missing: Vec<&String> = names.iter().filter(|n| !all.contains(n.as_str())).collect();
    assert!(missing.is_empty(), "in no part: {missing:?}");
    assert!(
        results.iter().any(|r| r.contains("the end of this result")),
        "the last part says it is the last"
    );
    // No part is longer than a result may be, and none ends inside a line.
    for r in results.iter().filter(|r| r.contains("[Part ")) {
        assert!(r.chars().count() <= 24_000, "{}", r.chars().count());
    }
}

/// A round of the conversation as it is kept: a call and a long result.
fn kept_round(desk: &Desk, n: usize, chars: usize) {
    keep(
        desk,
        &Message::Assistant {
            text: String::new(),
            calls: vec![ToolCall {
                id: format!("toolu_k{n}"),
                name: "run_show_command".into(),
                arguments: json!({ "target": "SW1", "command": format!("show interface {n}") }),
            }],
            native: None,
            provider: "anthropic".into(),
        },
    );
    keep(
        desk,
        &Message::Tools {
            results: vec![ToolResult {
                id: format!("toolu_k{n}"),
                name: "run_show_command".into(),
                content: format!("interface {n}\n{}", "line of output\n".repeat(chars / 15)),
                is_error: false,
            }],
        },
    );
}

fn small_model(fake: &FakeProvider, context: u64) -> anthropic::Anthropic {
    let model = format!("claude-fixture-{context}");
    crate::ai::window::learn(
        "anthropic",
        &model,
        crate::ai::window::Limits {
            context,
            output: 8_000,
        },
    );
    let mut p = anthropic::Anthropic::new(
        zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
        model,
    );
    p.base = fake.base.clone();
    p
}

// A long job's results fill the model's context. Before that happens the
// oldest are taken out of what is sent, and out of what is kept, so the
// request goes through and so does every later one. Nothing bounded it:
// the provider refused the request and every question after it.
#[tokio::test(flavor = "multi_thread")]
async fn old_tool_results_make_way_before_the_conversation_outgrows_the_model() {
    let desk = desk().await;
    keep(
        &desk,
        &Message::User {
            text: "Check every interface.".into(),
        },
    );
    for n in 0..10 {
        kept_round(&desk, n, 80_000);
    }
    let fake = fake_provider(
        "text/event-stream",
        vec![
            anthropic_says("All interfaces are up."),
            anthropic_says("Yes."),
        ],
    )
    .await;
    // 400,000 tokens: about a million characters, and 800,000 are kept.
    let p = small_model(&fake, 400_000);
    desk.run(&p, "Which are down?", PLAIN).await.unwrap();
    let first = &fake.bodies.lock().unwrap()[0].clone();
    assert!(
        first.len() < 600_000,
        "room was made before sending: {} characters",
        first.len()
    );
    assert!(first.contains("Removed by Corelens to make room"));
    assert!(
        first.contains("interface 9\\n") && first.contains("interface 8\\n"),
        "the newest results are sent as they were"
    );
    assert!(!first.contains("interface 0\\n"), "the oldest is not");
    // Every call still has a result.
    let v: Value = serde_json::from_str(first).unwrap();
    let text = v["messages"].to_string();
    assert_eq!(
        text.matches("\"tool_use\"").count(),
        text.matches("\"tool_result\"").count()
    );
    assert!(desk
        .notes()
        .iter()
        .any(|(kind, text)| kind == "notice" && text.contains("oldest tool results")));
    // What is kept was changed the same way, so the next question is sent
    // the same beginning and needs no room made again.
    let kept = desk.rows();
    let removed = kept
        .iter()
        .filter(|m| matches!(m, Message::Tools { results } if results[0].content.starts_with(crate::ai::window::REMOVED)))
        .count();
    assert!(removed >= 5, "{removed} kept results were replaced");
    let before = desk.notes().len();
    desk.run(&p, "Sure?", PLAIN).await.unwrap();
    assert_eq!(desk.notes().len(), before, "no room had to be made again");
    let second = &fake.bodies.lock().unwrap()[1].clone();
    assert!(second.len() < 600_000);
}

/// A round as it is kept: one port of SW1 read with a show command, in a
/// result `chars` long.
fn port_round(desk: &Desk, n: usize, chars: usize) {
    keep(
        desk,
        &Message::Assistant {
            text: String::new(),
            calls: vec![ToolCall {
                id: format!("toolu_p{n}"),
                name: "run_show_command".into(),
                arguments: json!({ "target": "SW1", "command": "show interfaces status" }),
            }],
            native: None,
            provider: "anthropic".into(),
        },
    );
    keep(
        desk,
        &Message::Tools {
            results: vec![ToolResult {
                id: format!("toolu_p{n}"),
                name: "run_show_command".into(),
                content: format!(
                    "SW1 (192.0.2.10) \u{b7} cisco_ios \u{b7} `show interfaces status`\nGi1/0/{n}  srv{n}  connected  {}  a-full  a-1000\n{}",
                    100 + n,
                    "line of output\n".repeat(chars / 15)
                ),
                is_error: false,
            }],
        },
    );
}

fn marks(desk: &Desk) -> Vec<Vec<String>> {
    desk.events()
        .into_iter()
        .filter_map(|e| match e {
            ChatEvent::Grounding {
                uncited_sentences, ..
            } => Some(uncited_sentences),
            _ => None,
        })
        .collect()
}

// A result taken out of what is sent is still something the conversation
// read: a later answer that repeats it is not marked as resting on
// nothing. What was kept of the result used to be the one line that
// replaced it, so every value of a follow-up ("put that in a table") was
// marked. The result is kept under the line, and the line alone is sent.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_may_stand_on_a_result_taken_out_to_make_room() {
    let desk = desk().await;
    keep(
        &desk,
        &Message::User {
            text: "Check every interface.".into(),
        },
    );
    for n in 0..10 {
        port_round(&desk, n, 80_000);
    }
    let fake = fake_provider(
        "text/event-stream",
        vec![
            anthropic_says("All of them are connected."),
            anthropic_says(
                "Gi1/0/0 on SW1 is connected in VLAN 100.\nGi1/0/1 on SW1 is in VLAN 999.",
            ),
        ],
    )
    .await;
    let p = small_model(&fake, 400_000);
    desk.run(&p, "Which are down?", PLAIN).await.unwrap();
    let first = fake.bodies.lock().unwrap()[0].clone();
    assert!(first.contains("Removed by Corelens to make room"));
    assert!(!first.contains("srv0"), "the oldest result is not sent");
    let kept = desk.rows();
    let oldest = kept
        .iter()
        .find_map(|m| match m {
            Message::Tools { results } => Some(results[0].content.clone()),
            _ => None,
        })
        .unwrap();
    assert!(
        oldest.starts_with(crate::ai::window::REMOVED),
        "{}",
        &oldest[..200]
    );
    assert!(
        oldest.contains(crate::ai::window::KEPT) && oldest.contains("Gi1/0/0  srv0"),
        "what it held is kept under the line"
    );
    desk.run(&p, "Put that in a line each.", PLAIN)
        .await
        .unwrap();
    let second = fake.bodies.lock().unwrap()[1].clone();
    assert!(
        !second.contains("srv0") && !second.contains("Kept on this computer"),
        "the line alone is sent"
    );
    assert!(second.len() < 600_000);
    // The follow-up's true sentence stands on the result taken out; the
    // one with a value nothing returned is still marked.
    assert_eq!(
        marks(&desk).last(),
        Some(&vec!["Gi1/0/1 on SW1 is in VLAN 999.".to_string()]),
    );
}

// In a small window room is made at every round of a turn, since the
// instructions and the tool list alone nearly fill it: that is said once,
// and was shown and kept again at each round.
#[tokio::test(flavor = "multi_thread")]
async fn room_made_at_every_round_of_a_turn_is_said_once() {
    let desk = desk().await;
    keep(
        &desk,
        &Message::User {
            text: "Check every interface.".into(),
        },
    );
    for n in 0..6 {
        port_round(&desk, n, 2_000);
    }
    let call = |id: &str| anthropic_calls(id, "get_device", json!({ "target": "SW1" }), 38_000, 20);
    let fake = fake_provider(
        "text/event-stream",
        vec![
            call("toolu_a"),
            call("toolu_b"),
            anthropic_says("SW1 is a switch."),
        ],
    )
    .await;
    // 40,000 tokens: the instructions and the tools are most of it.
    let p = small_model(&fake, 40_000);
    desk.run(&p, "What is SW1?", PLAIN).await.unwrap();
    assert_eq!(sent(&fake).len(), 3);
    // Room was made at each of the three requests: the round that had just
    // left the newest two went each time.
    let gone = |body: &Value| {
        body.to_string()
            .matches("Removed by Corelens to make room")
            .count()
    };
    let bodies = sent(&fake);
    assert!(
        gone(&bodies[0]) < gone(&bodies[1]) && gone(&bodies[1]) < gone(&bodies[2]),
        "{} {} {}",
        gone(&bodies[0]),
        gone(&bodies[1]),
        gone(&bodies[2])
    );
    let said = |all: &[String]| all.iter().filter(|t| t.as_str() == chat::MADE_ROOM).count();
    assert_eq!(said(&desk.notices()), 1, "shown once");
    let kept: Vec<String> = desk.notes().into_iter().map(|(_, t)| t).collect();
    assert_eq!(said(&kept), 1, "kept once");
}

// A turn ended because another project was opened leaves the reason in
// its conversation, as every other early end does: the panel shows why it
// stops where it does and offers to carry on.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_ended_by_opening_another_project_leaves_the_reason() {
    let desk = desk().await;
    keep(
        &desk,
        &Message::User {
            text: "Check every interface.".into(),
        },
    );
    let ai = crate::ai::AiState::default();
    let turn = tauri::async_runtime::spawn(std::future::pending::<()>());
    ai.running.lock().unwrap().insert("p1".into(), turn);
    ai.follow(
        "p1",
        &ChatEvent::Text {
            text: "So far".into(),
        },
    );
    // What opening another project does to each turn being answered.
    assert_eq!(ai.end_now(None, "p1"), Some(true));
    assert!(desk.notes().is_empty(), "nothing said why, until now");
    crate::ai::note_left(&desk.state, Some(&ai), &["p1".to_string()]);
    assert_eq!(
        desk.notes(),
        [("error".to_string(), crate::ai::LEFT.to_string())]
    );
    assert!(
        ai.live("p1").text.is_empty(),
        "nothing is shown as still being written"
    );
}

// A question asked from the terminal went with the terminal's lines, which
// are not kept. Carried on, it was sent again without them, as an ordinary
// question: the model answered about lines it never saw.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_from_the_terminal_is_not_carried_on_without_its_lines() {
    let resume = How {
        resume: true,
        ..PLAIN
    };
    let desk = desk().await;
    keep(
        &desk,
        &Message::User {
            text: "Explain these lines\n[Terminal: SW1, lines 10\u{2013}42, sent with this question and not kept]".into(),
        },
    );
    let fake = fake_provider("text/event-stream", vec![anthropic_says("They are fine.")]).await;
    let why = desk
        .run(&anthropic_on(&fake), "(carry on)", resume)
        .await
        .unwrap_err();
    assert_eq!(why, crate::ai::copilot::NOT_CARRIED_ON);
    assert!(sent(&fake).is_empty(), "nothing was sent");
    // An ordinary question that stopped the same way is carried on.
    let other = super::desk().await;
    keep(
        &other,
        &Message::User {
            text: "How is SW1? I read that its lines are sent with this question and not kept."
                .into(),
        },
    );
    other
        .run(&anthropic_on(&fake), "(carry on)", resume)
        .await
        .unwrap();
    assert_eq!(sent(&fake).len(), 1);
}

// The provider says the request is too long (the window is smaller than
// was thought): room is made and the request is sent again, smaller.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_refused_as_too_long_is_made_smaller_and_sent_again() {
    let desk = desk().await;
    keep(
        &desk,
        &Message::User {
            text: "Check every interface.".into(),
        },
    );
    for n in 0..8 {
        kept_round(&desk, n, 40_000);
    }
    let fake = fake_provider(
        "text/event-stream",
        vec![
            refusal("400 Bad Request", json!({ "type": "error", "error": { "type": "invalid_request_error", "message": "prompt is too long: 250000 tokens > 200000 maximum" } })),
            anthropic_says("All interfaces are up."),
        ],
    )
    .await;
    desk.run(&anthropic_on(&fake), "Which are down?", PLAIN)
        .await
        .expect("sent again, smaller");
    let bodies = fake.bodies.lock().unwrap().clone();
    assert_eq!(bodies.len(), 2);
    assert!(
        bodies[1].len() + 100_000 < bodies[0].len(),
        "{} then {}",
        bodies[0].len(),
        bodies[1].len()
    );
    assert!(bodies[1].contains("Removed by Corelens to make room"));
    assert!(matches!(desk.events().last(), Some(ChatEvent::Done { .. })));
}

// Stopped while the second of two calls waits: the first call's result is
// kept as it was returned. Both used to be kept as "Stopped before this
// ran", the one that ran included.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_stopped_among_its_calls_keeps_the_results_of_those_that_ran() {
    let desk = desk().await;
    let two = sse(&[
        json!({ "type": "message_start", "message": { "usage": { "input_tokens": 10 } } }),
        json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "tool_use", "id": "toolu_1", "name": "get_device", "input": {} } }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "input_json_delta", "partial_json": "{\"target\": \"SW1\"}" } }),
        json!({ "type": "content_block_stop", "index": 0 }),
        json!({ "type": "content_block_start", "index": 1, "content_block": { "type": "tool_use", "id": "toolu_2", "name": "propose_config_change", "input": {} } }),
        json!({ "type": "content_block_delta", "index": 1, "delta": { "type": "input_json_delta", "partial_json": json!({ "target": "SW1", "commands": ["interface Gi1/0/24", " description fixture spare"], "reason": "label the spare port" }).to_string() } }),
        json!({ "type": "content_block_stop", "index": 1 }),
        json!({ "type": "message_delta", "delta": { "stop_reason": "tool_use" }, "usage": { "output_tokens": 5 } }),
        json!({ "type": "message_stop" }),
    ]);
    let fake = fake_provider("text/event-stream", vec![two]).await;
    let p = anthropic_on(&fake);
    // Nobody decides the change, which is the one thing the chat waits
    // for, and the engineer presses Stop.
    // Stop comes once the panel was told that the answer waits for them.
    let waiting = async {
        while !desk.events().iter().any(
            |e| matches!(e, ChatEvent::Waiting { message, .. } if message == chat::WAITING_FOR_YOU),
        ) {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    };
    tokio::select! {
        ended = desk.run(
            &p,
            "Why do users lose the network?",
            How {
                approve: false,
                ..PLAIN
            },
        ) => panic!("the turn was waiting when it was stopped: {ended:?}"),
        told = tokio::time::timeout(std::time::Duration::from_secs(60), waiting) => {
            told.expect("the turn never came to wait");
        }
    }
    let kept = desk.rows();
    let Some(Message::Tools { results }) = kept.last() else {
        panic!("the results so far are kept: {kept:?}");
    };
    assert_eq!(results.len(), 1);
    assert!(
        results[0].id == "toolu_1" && !results[0].is_error && results[0].content.contains("SW1"),
        "{results:?}"
    );
    // The panel was told what the answer was waiting for.
    assert!(desk.events().iter().any(
        |e| matches!(e, ChatEvent::Waiting { message, discard: false, for_you: true } if message == chat::WAITING_FOR_YOU)
    ));
    // As it is sent with the next question: the call that ran has its own
    // result, and only the one that did not is said to have been stopped.
    let c = desk.state.db.lock().unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let again = chat::conversation(&c, "p1", &redact::Secrets::default(), now).unwrap();
    let Some(Message::Tools { results }) = again.last() else {
        panic!("{again:?}");
    };
    assert!(!results[0].is_error && results[1].content == "Stopped before this ran.");
}

// A turn on the local AI server is the local provider's: with local only
// on it runs, and the same server named as OpenAI does not. Both were
// taken for OpenAI, so a local server never answered while local only
// was on.
#[tokio::test(flavor = "multi_thread")]
async fn a_local_ai_server_answers_while_local_only_is_on() {
    let desk = desk().await;
    crate::db::set_setting(&desk.state.db.lock().unwrap(), "aiLocalOnly", Some("1")).unwrap();
    let fake = fake_provider(
        "text/event-stream",
        chat_completions_replies("get_device", json!({ "target": "SW1" })),
    )
    .await;
    let server = |id: &'static str| openai::OpenAi {
        id,
        key: Default::default(),
        model: "fixture-model".into(),
        base: format!("{}/v1", fake.base),
        style: openai::Style::Chat,
    };
    desk.run(&server("local"), "What is SW1?", PLAIN)
        .await
        .expect("a server on this computer, as the local provider");
    assert_eq!(sent(&fake).len(), 2);
    let why = desk
        .run(&server("openai"), "What is SW1?", PLAIN)
        .await
        .unwrap_err();
    assert!(why.contains("Local only is on"), "{why}");
    assert_eq!(sent(&fake).len(), 2, "nothing more was sent");
}

// A failure elsewhere while the database lock was held left it marked,
// and every question after it was answered "busy" until a restart.
#[tokio::test(flavor = "multi_thread")]
async fn a_lock_left_marked_by_a_failure_elsewhere_does_not_end_the_chat() {
    let desk = desk().await;
    std::thread::scope(|s| {
        let _ = s
            .spawn(|| {
                let _held = desk.state.db.lock().unwrap();
                panic!("a failure elsewhere, on purpose");
            })
            .join();
    });
    assert!(desk.state.db.is_poisoned());
    let fake = fake_provider("text/event-stream", vec![anthropic_says("SW1 is fine.")]).await;
    desk.run(&anthropic_on(&fake), "How is SW1?", PLAIN)
        .await
        .expect("the chat goes on");
    assert!(!desk.state.db.is_poisoned(), "and so does everything else");
}

// What the panel is handed when it opens in the middle of a reply: the
// text so far, once.
#[test]
fn a_panel_opened_during_a_reply_is_handed_the_text_so_far_once() {
    let ai = crate::ai::AiState::default();
    let text = |t: &str| ChatEvent::Text { text: t.into() };
    ai.follow("p1", &ChatEvent::Started);
    ai.follow("p1", &text("SW1 is the access switch in rack 4, "));
    ai.follow("p1", &text("uplinked to CORE1."));
    let live = ai.live("p1");
    assert_eq!(
        live.text,
        "SW1 is the access switch in rack 4, uplinked to CORE1."
    );
    let h = crate::ai::shown(Vec::new(), Vec::new(), Usage::default(), true, live.clone());
    assert_eq!(h.streaming, live.text);
    // Kept meanwhile: the row is the reply, and it is not handed twice.
    let row = transcript::Row {
        id: 1,
        at_ms: 0,
        provider: "anthropic".into(),
        model: "m".into(),
        usage: Usage::default(),
        message: Message::Assistant {
            text: live.text.clone(),
            calls: Vec::new(),
            native: None,
            provider: "anthropic".into(),
        },
        grounding: None,
    };
    let h = crate::ai::shown(vec![row], Vec::new(), Usage::default(), true, live);
    assert_eq!(h.streaming, "");
    // A wait is said, a part asked for again is dropped, and a tool call
    // starts the next reply afresh.
    ai.follow(
        "p1",
        &ChatEvent::Waiting {
            message: "Trying again".into(),
            discard: true,
            for_you: false,
        },
    );
    assert_eq!(
        ai.live("p1"),
        crate::ai::Live {
            text: String::new(),
            waiting: Some("Trying again".into())
        }
    );
    ai.follow("p1", &text("SW1"));
    ai.follow(
        "p1",
        &ChatEvent::ToolCall {
            id: "c".into(),
            name: "get_device".into(),
            target: String::new(),
            command: String::new(),
        },
    );
    assert_eq!(ai.live("p1"), crate::ai::Live::default());
}

// A fault inside a turn is reported; the task used to end without a word.
#[tokio::test(flavor = "multi_thread")]
async fn a_fault_inside_a_turn_is_reported() {
    let faulty = std::sync::atomic::AtomicBool::new(true);
    let why = crate::ai::guarded(async move {
        if faulty.load(std::sync::atomic::Ordering::Relaxed) {
            panic!("a fault inside a turn, on purpose");
        }
    })
    .await
    .unwrap_err();
    assert!(why.contains("fault inside Corelens"), "{why}");
    assert_eq!(crate::ai::guarded(async {}).await, Ok(()));
}

// Three approved changes failed in this answer, so no more are proposed.
// A model that goes on proposing is told so twice and then stopped: each
// such round was a paid request with the whole conversation, counted by
// no limit, and went on until the engineer pressed Stop.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_that_goes_on_proposing_after_its_changes_failed_is_stopped() {
    let desk = desk().await;
    let propose = |id: &str, line: &str| {
        anthropic_calls(
            id,
            "propose_config_change",
            json!({ "target": "SW1", "commands": ["interface Gi1/0/24", format!(" description {line}")], "reason": "label it" }),
            10,
            5,
        )
    };
    for line in ["REFUSED-A", "REFUSED-B", "REFUSED-C"] {
        desk.dev.refuse(line);
    }
    let fake = fake_provider(
        "text/event-stream",
        vec![
            propose("toolu_1", "REFUSED-A"),
            propose("toolu_2", "REFUSED-B"),
            propose("toolu_3", "REFUSED-C"),
            // And again, for as long as it is asked.
            propose("toolu_4", "ANOTHER-TRY"),
        ],
    )
    .await;
    let ended = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        desk.run(&anthropic_on(&fake), "label the spare port", PLAIN),
    )
    .await
    .expect("the turn ends by itself");
    ended.unwrap();
    assert_eq!(
        sent(&fake).len(),
        5,
        "three failures, and two rounds told to stop"
    );
    let changes = store::list(&desk.state.db.lock().unwrap(), None, 20).unwrap();
    assert_eq!(
        changes.iter().filter(|c| c.parent.is_none()).count(),
        3,
        "nothing more reached the engineer"
    );
    let said = desk.notes();
    assert!(
        said.iter().any(|(kind, text)| kind == "notice"
            && text.starts_with("Stopped: 3 changes")
            && text.contains("went on proposing")),
        "{said:?}"
    );
    assert!(
        !said.iter().any(|(_, text)| text.contains("does not exist")),
        "not the notice about tools that do not exist: {said:?}"
    );
}
