//! The chat against each provider's wire format, served from loopback: a
//! fake provider that answers a turn with a tool call and the next with
//! text, the real fake switch behind the tool, and every byte the
//! provider was sent read back.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::chat::{self, ChatConfig, ChatEvent};
use super::provider::*;
use super::{anthropic, ollama, openai, snowflake};
use crate::mcp::changes::{store, ChangeHub, ChangeStatus};
use crate::mcp::fake_device::{FakeDevice, COMMUNITY, ENABLE_SECRET, PASSWORD};
use crate::mcp::{redact, Activity, Host, Source};

mod probes;
mod refused_commands;
mod staying_power;

/// A provider that answers request N with `replies[N]` (the last one
/// again after that), and keeps every request body it was sent.
struct FakeProvider {
    base: String,
    bodies: Arc<Mutex<Vec<String>>>,
}

async fn fake_provider(content_type: &'static str, replies: Vec<String>) -> FakeProvider {
    fake_provider_held(content_type, replies, None).await
}

/// [`fake_provider`], keeping each reply back until `hold` is notified
/// when it is given.
async fn fake_provider_held(
    content_type: &'static str,
    replies: Vec<String>,
    hold: Option<Arc<tokio::sync::Notify>>,
) -> FakeProvider {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&bodies);
    let named = regex::Regex::new(r"investigation (i[0-9a-f]{7})\b").unwrap();
    tokio::spawn(async move {
        let mut n = 0usize;
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let mut buf = Vec::new();
            let mut chunk = [0u8; 8192];
            // Headers, then as much body as Content-Length says.
            let body = loop {
                let Ok(k) = sock.read(&mut chunk).await else {
                    break String::new();
                };
                if k == 0 {
                    break String::new();
                }
                buf.extend_from_slice(&chunk[..k]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some(end) = text.find("\r\n\r\n") {
                    let len = text[..end]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if buf.len() >= end + 4 + len {
                        break String::from_utf8_lossy(&buf[end + 4..end + 4 + len]).to_string();
                    }
                }
            };
            seen.lock().unwrap().push(body);
            if let Some(hold) = &hold {
                hold.notified().await;
            }
            let reply = replies
                .get(n)
                .or(replies.last())
                .cloned()
                .unwrap_or_default();
            // `{INV}` in a scripted reply is the investigation the latest
            // request names, as a model reads it from the tool's result.
            let reply = if reply.contains("{INV}") {
                let seen = seen.lock().unwrap();
                let id = named
                    .captures_iter(seen.last().map(String::as_str).unwrap_or_default())
                    .last()
                    .map(|c| c[1].to_string())
                    .unwrap_or_default();
                reply.replace("{INV}", &id)
            } else {
                reply
            };
            n += 1;
            // A reply that is a whole response, status line and all, goes as it is.
            let whole = if reply.starts_with("HTTP/1.1 ") {
                reply
            } else {
                format!("HTTP/1.1 200 OK\r\ncontent-type: {content_type}\r\nconnection: close\r\n\r\n{reply}")
            };
            let _ = sock.write_all(whole.as_bytes()).await;
            let _ = sock.shutdown().await;
        }
    });
    FakeProvider { base, bodies }
}

fn sse(events: &[Value]) -> String {
    events
        .iter()
        .map(|e| {
            format!(
                "event: {}\ndata: {e}\n\n",
                e["type"].as_str().unwrap_or("message")
            )
        })
        .collect()
}

/// Anthropic: a call to read the running configuration, then an answer.
fn anthropic_replies(tool: &str, input: Value) -> Vec<String> {
    vec![
        sse(&[
            json!({ "type": "message_start", "message": { "usage": { "input_tokens": 100 } } }),
            json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "tool_use", "id": "toolu_1", "name": tool, "input": {} } }),
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "input_json_delta", "partial_json": input.to_string() } }),
            json!({ "type": "content_block_stop", "index": 0 }),
            json!({ "type": "message_delta", "delta": { "stop_reason": "tool_use" }, "usage": { "output_tokens": 20 } }),
            json!({ "type": "message_stop" }),
        ]),
        sse(&[
            json!({ "type": "message_start", "message": { "usage": { "input_tokens": 300 } } }),
            json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }),
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "SW1 is fine." } }),
            json!({ "type": "content_block_stop", "index": 0 }),
            json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn" }, "usage": { "output_tokens": 5 } }),
        ]),
    ]
}

fn openai_replies(tool: &str, input: Value) -> Vec<String> {
    vec![
        sse(&[
            json!({ "type": "response.output_item.added", "output_index": 0, "item": { "type": "function_call", "call_id": "call_1", "name": tool, "arguments": "" } }),
            json!({ "type": "response.output_item.done", "output_index": 0, "item": { "type": "function_call", "call_id": "call_1", "name": tool, "arguments": input.to_string() } }),
            json!({ "type": "response.completed", "response": { "usage": { "input_tokens": 100, "output_tokens": 20 } } }),
        ]),
        sse(&[
            json!({ "type": "response.output_text.delta", "item_id": "m", "output_index": 0, "content_index": 0, "delta": "SW1 is fine." }),
            json!({ "type": "response.output_item.done", "output_index": 0, "item": { "type": "message", "role": "assistant", "content": [{ "type": "output_text", "text": "SW1 is fine." }] } }),
            json!({ "type": "response.completed", "response": { "usage": { "input_tokens": 300, "output_tokens": 5 } } }),
        ]),
    ]
}

fn chat_completions_replies(tool: &str, input: Value) -> Vec<String> {
    vec![
        format!(
            "data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
            json!({ "choices": [{ "index": 0, "delta": { "tool_calls": [{ "index": 0, "id": "call_1", "type": "function", "function": { "name": tool, "arguments": input.to_string() } }] }, "finish_reason": "tool_calls" }] }),
            json!({ "choices": [], "usage": { "prompt_tokens": 100, "completion_tokens": 20 } })
        ),
        format!(
            "data: {}\n\ndata: [DONE]\n\n",
            json!({ "choices": [{ "index": 0, "delta": { "content": "SW1 is fine." }, "finish_reason": "stop" }] })
        ),
    ]
}

fn ollama_replies(tool: &str, input: Value) -> Vec<String> {
    vec![
        format!(
            "{}\n{}\n",
            json!({ "message": { "role": "assistant", "content": "", "tool_calls": [{ "function": { "name": tool, "arguments": input } }] }, "done": false }),
            json!({ "message": { "role": "assistant", "content": "" }, "done": true, "done_reason": "stop", "prompt_eval_count": 100, "eval_count": 20 })
        ),
        format!(
            "{}\n{}\n",
            json!({ "message": { "role": "assistant", "content": "SW1 is fine." }, "done": false }),
            json!({ "message": { "role": "assistant", "content": "" }, "done": true, "prompt_eval_count": 300, "eval_count": 5 })
        ),
    ]
}

/// The collection's templates, which the application hands the chat's
/// host so a change's checks can read the device's replies fact by fact.
fn ntc() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../resources/templates/ntc")
}

struct Desk {
    dev: FakeDevice,
    state: crate::commands::AppState,
    hub: ChangeHub,
    events: Arc<Mutex<Vec<ChatEvent>>>,
}

async fn desk() -> Desk {
    Desk {
        dev: FakeDevice::start().await,
        state: crate::mcp::roundtrip::app_state_as("SW1", true),
        hub: ChangeHub::default(),
        events: Arc::new(Mutex::new(Vec::new())),
    }
}

impl Desk {
    async fn turn(
        &self,
        p: &dyn Provider,
        text: &str,
        max_tool_calls: usize,
    ) -> Result<(), String> {
        self.turn_within(p, text, max_tool_calls, None).await
    }

    /// [`Desk::turn`], with the model's context known to be `context`.
    async fn turn_within(
        &self,
        p: &dyn Provider,
        text: &str,
        max_tool_calls: usize,
        context: Option<chat::ContextLimit>,
    ) -> Result<(), String> {
        let activity = |_: &Activity| {};
        let hub = &self.hub;
        let emit_change = move |c: &crate::mcp::changes::Change| {
            if c.status == ChangeStatus::Pending && hub.is_waiting(&c.id) {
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
        let emit = move |e: ChatEvent| events.lock().unwrap().push(e);
        chat::run_turn(
            &host,
            "p1",
            &ChatConfig {
                provider: p,
                max_tool_calls,
                tool_output_chars: 12_000,
                copilot: None,
                context,
                resume: false,
            },
            text,
            &emit,
            &|_| {},
        )
        .await
    }
}

fn config_with_secrets() -> String {
    format!(
        "hostname SW1\nenable secret 9 $9$fixturefixturefixture\nusername reader privilege 15 password 0 {PASSWORD}\nsnmp-server community {COMMUNITY} RO\n description the old one was {ENABLE_SECRET}\ncrypto key\n-----BEGIN RSA PRIVATE KEY-----\nMIIfixturefixture\n-----END RSA PRIVATE KEY-----\nkey sk-ant-api03-FIXTUREfixtureFIXTUREfixture\n"
    )
}

const SECRETS: &[&str] = &[
    PASSWORD,
    COMMUNITY,
    ENABLE_SECRET,
    "$9$fixture",
    "MIIfixturefixture",
    "sk-ant-api03-FIXTURE",
];

#[test]
fn no_provider_request_builder_sends_a_secret_from_a_config_or_a_question() {
    let turn = Turn {
        system: chat::SYSTEM_PROMPT.into(),
        messages: vec![
            Message::User {
                text: format!("why does SW1 reject {PASSWORD}?"),
            },
            Message::Assistant {
                text: String::new(),
                calls: vec![ToolCall {
                    id: "c1".into(),
                    name: "get_config".into(),
                    arguments: json!({ "target": "SW1" }),
                }],
                native: None,
                provider: "x".into(),
            },
            Message::Tools {
                results: vec![ToolResult {
                    id: "c1".into(),
                    name: "get_config".into(),
                    content: config_with_secrets(),
                    is_error: false,
                }],
            },
        ],
        tools: chat::tool_defs(),
        max_tokens: 16_000,
    };
    let secrets = redact::Secrets::new(vec![PASSWORD.into(), ENABLE_SECRET.into()]);
    let key = || zeroize::Zeroizing::new("sk-proj-FIXTUREfixtureFIXTUREfixture0000".to_string());
    let providers: Vec<Box<dyn Provider>> = vec![
        Box::new(anthropic::Anthropic::new(
            zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
            "claude-opus-5-5".into(),
        )),
        Box::new(openai::OpenAi {
            id: "openai",
            key: key(),
            model: "gpt-6-astra".into(),
            base: openai::API.into(),
            style: openai::Style::Responses,
        }),
        Box::new(openai::OpenAi {
            id: "openai",
            key: key(),
            model: "a-compatible-model".into(),
            base: "http://127.0.0.1:8000/v1".into(),
            style: openai::Style::Chat,
        }),
        Box::new(ollama::Ollama {
            model: "qwen3".into(),
            base: ollama::DEFAULT_BASE.into(),
            num_ctx: ollama::DEFAULT_NUM_CTX,
        }),
        Box::new(snowflake::Snowflake::new(
            zeroize::Zeroizing::new("sk-proj-FIXTUREfixtureFIXTUREfixture0000".into()),
            "claude-sonnet-5-5".into(),
            "https://myorg-myaccount.snowflakecomputing.com",
        )),
    ];
    for p in &providers {
        let body = outbound_request(p.as_ref(), &turn, &secrets)
            .body
            .to_string();
        for s in SECRETS {
            assert!(!body.contains(s), "{}: {s} is in the request body", p.id());
        }
        assert!(
            body.contains("hostname SW1"),
            "{}: the configuration itself is still sent",
            p.id()
        );
        assert!(
            !body.contains("sk-proj-FIXTURE"),
            "{}: no key in a body",
            p.id()
        );
    }
}

/// One of each provider, with fixture keys.
pub(crate) fn every_provider() -> Vec<Box<dyn Provider>> {
    let key = || zeroize::Zeroizing::new("sk-proj-FIXTUREfixtureFIXTUREfixture0000".to_string());
    vec![
        Box::new(anthropic::Anthropic::new(
            zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
            "claude-opus-5-5".into(),
        )),
        Box::new(openai::OpenAi {
            id: "openai",
            key: key(),
            model: "gpt-6-astra".into(),
            base: openai::API.into(),
            style: openai::Style::Responses,
        }),
        Box::new(openai::OpenAi {
            id: "openai",
            key: key(),
            model: "a-compatible-model".into(),
            base: "http://127.0.0.1:8000/v1".into(),
            style: openai::Style::Chat,
        }),
        Box::new(ollama::Ollama {
            model: "qwen3".into(),
            base: ollama::DEFAULT_BASE.into(),
            num_ctx: ollama::DEFAULT_NUM_CTX,
        }),
        Box::new(snowflake::Snowflake::new(
            key(),
            "claude-sonnet-5-5".into(),
            "https://myorg-myaccount.snowflakecomputing.com",
        )),
    ]
}

/// A change a model proposed, with a community and a saved login's
/// password written into its commands.
fn a_call_with_secrets() -> ToolCall {
    ToolCall {
        id: "c1".into(),
        name: "propose_config_change".into(),
        arguments: json!({ "target": "SW1", "reason": "as asked", "commands": [format!("snmp-server community {COMMUNITY} RO"), format!("username ops secret {PASSWORD}"), "ntp server 192.0.2.1"] }),
    }
}

#[test]
fn what_a_model_wrote_into_a_call_passes_the_gate_before_it_is_sent_again() {
    // A conversation goes back to the provider whole at every question,
    // and to another provider after a change of provider: the arguments of
    // the calls in it are part of what is sent.
    let turn = Turn {
        system: chat::SYSTEM_PROMPT.into(),
        messages: vec![
            Message::User {
                text: "set the community and the ops user".into(),
            },
            Message::Assistant {
                text: String::new(),
                calls: vec![a_call_with_secrets()],
                native: None,
                provider: "x".into(),
            },
            Message::Tools {
                results: vec![ToolResult {
                    id: "c1".into(),
                    name: "propose_config_change".into(),
                    content: "Proposed as change 1.".into(),
                    is_error: false,
                }],
            },
        ],
        tools: chat::tool_defs(),
        max_tokens: 16_000,
    };
    let secrets = redact::Secrets::new(vec![PASSWORD.into()]);
    for p in &every_provider() {
        let body = outbound_request(p.as_ref(), &turn, &secrets)
            .body
            .to_string();
        for s in [COMMUNITY, PASSWORD] {
            assert!(
                !body.contains(s),
                "{}: {s} went back in a call's arguments",
                p.id()
            );
        }
        assert!(
            body.contains("ntp server 192.0.2.1") && body.contains("propose_config_change"),
            "{}: the call itself is still sent",
            p.id()
        );
        assert!(
            body.contains(redact::MARK),
            "{}: what was removed is marked",
            p.id()
        );
    }
}

/// Anthropic's own blocks for a turn, and OpenAI's own items: thinking
/// with its signature, reasoning with its encrypted content, and `call`.
fn own_blocks(provider: &str, call: &ToolCall) -> Value {
    match provider {
        "anthropic" => json!([
            { "type": "thinking", "thinking": "The engineer wants two lines added.", "signature": "FIXTUREsignatureAAAA" },
            { "type": "tool_use", "id": call.id, "name": call.name, "input": call.arguments },
        ]),
        _ => json!([
            { "type": "reasoning", "id": "rs_1", "summary": [], "encrypted_content": "FIXTUREencryptedAAAA" },
            { "type": "function_call", "id": "fc_1", "call_id": call.id, "name": call.name, "arguments": call.arguments.to_string() },
        ]),
    }
}

#[test]
fn a_provider_s_own_blocks_go_back_as_they_came_while_nothing_in_them_is_a_secret() {
    let call = ToolCall {
        id: "c1".into(),
        name: "get_device".into(),
        arguments: json!({ "target": "SW1" }),
    };
    for p in every_provider()
        .iter()
        .filter(|p| matches!(p.id(), "anthropic" | "openai"))
    {
        let native = own_blocks(p.id(), &call);
        let turn = Turn {
            system: String::new(),
            messages: vec![
                Message::User {
                    text: "what is SW1?".into(),
                },
                Message::Assistant {
                    text: String::new(),
                    calls: vec![call.clone()],
                    native: Some(native.clone()),
                    provider: p.id().into(),
                },
            ],
            tools: vec![],
            max_tokens: 1,
        };
        // A saved login whose text happens to be inside a signature: a
        // signature is not something the model said.
        let secrets = redact::Secrets::new(vec!["signatureAAAA".into(), "encryptedAAAA".into()]);
        let sent = outbound(&turn, &secrets);
        assert!(
            matches!(&sent.messages[1], Message::Assistant { native: Some(n), .. } if *n == native),
            "{}: {:?}",
            p.id(),
            sent.messages[1]
        );
    }
}

#[test]
fn a_provider_s_own_blocks_are_not_sent_back_where_the_gate_would_change_them() {
    // They cannot be edited: a thinking block is signed and a reasoning
    // item encrypted. So the message goes in its plain form, text and
    // calls, which is what the gate has been through.
    let call = a_call_with_secrets();
    let secrets = redact::Secrets::new(vec![PASSWORD.into()]);
    for p in every_provider()
        .iter()
        .filter(|p| matches!(p.id(), "anthropic" | "openai"))
    {
        let turn = Turn {
            system: String::new(),
            messages: vec![
                Message::User {
                    text: "set the community and the ops user".into(),
                },
                Message::Assistant {
                    text: String::new(),
                    calls: vec![call.clone()],
                    native: Some(own_blocks(p.id(), &call)),
                    provider: p.id().into(),
                },
                Message::Tools {
                    results: vec![ToolResult {
                        id: "c1".into(),
                        name: call.name.clone(),
                        content: "Proposed as change 1.".into(),
                        is_error: false,
                    }],
                },
            ],
            tools: vec![],
            max_tokens: 1,
        };
        assert!(
            matches!(
                &outbound(&turn, &secrets).messages[1],
                Message::Assistant { native: None, .. }
            ),
            "{}",
            p.id()
        );
        let body = outbound_request(p.as_ref(), &turn, &secrets)
            .body
            .to_string();
        for s in [COMMUNITY, PASSWORD] {
            assert!(
                !body.contains(s),
                "{}: {s} went back in the provider's own blocks",
                p.id()
            );
        }
        assert!(
            body.contains("ntp server 192.0.2.1"),
            "{}: the call is still sent, in the plain form",
            p.id()
        );
        assert!(
            !body.contains("FIXTUREsignature") && !body.contains("FIXTUREencrypted"),
            "{}: no part of the edited blocks is sent",
            p.id()
        );
    }
}

#[test]
fn a_secret_in_what_a_model_thought_keeps_its_blocks_from_going_back() {
    let call = ToolCall {
        id: "c1".into(),
        name: "get_device".into(),
        arguments: json!({ "target": "SW1" }),
    };
    let native = json!([
        { "type": "thinking", "thinking": format!("The login they gave is {PASSWORD}."), "signature": "FIXTUREsignatureAAAA" },
        { "type": "tool_use", "id": "c1", "name": "get_device", "input": { "target": "SW1" } },
    ]);
    let turn = Turn {
        system: String::new(),
        messages: vec![
            Message::User {
                text: "what is SW1?".into(),
            },
            Message::Assistant {
                text: String::new(),
                calls: vec![call],
                native: Some(native),
                provider: "anthropic".into(),
            },
        ],
        tools: vec![],
        max_tokens: 1,
    };
    let secrets = redact::Secrets::new(vec![PASSWORD.into()]);
    let body = outbound_request(every_provider()[0].as_ref(), &turn, &secrets)
        .body
        .to_string();
    assert!(!body.contains(PASSWORD), "{body}");
    assert!(body.contains("get_device"), "{body}");
}

async fn whole_turn(p: &dyn Provider, fake: &FakeProvider, desk: &Desk) {
    desk.turn(p, "Is SW1 configured sanely?", 15).await.unwrap();
    let bodies = fake.bodies.lock().unwrap().clone();
    assert_eq!(bodies.len(), 2, "{}: a call, then the answer", p.id());
    // What the vault holds and what the scrub recognises. (The fake's
    // description carries a fixture secret that is in neither, which no
    // gate can know to remove; the threat model says so.)
    for b in &bodies {
        for s in [PASSWORD, COMMUNITY, "$9$fixture"] {
            assert!(!b.contains(s), "{}: {s} reached the provider", p.id());
        }
    }
    assert!(
        bodies[1].contains("hostname SW1"),
        "{}: the tool's output went back to the model",
        p.id()
    );
    let events = desk.events.lock().unwrap().clone();
    assert!(events.iter().any(|e| matches!(e, ChatEvent::ToolCall { name, target, command, .. } if name == "run_show_command" && target == "SW1" && command == "show running-config")), "{events:?}");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ChatEvent::Text { text } if text.contains("SW1 is fine"))),
        "{events:?}"
    );
    assert!(
        matches!(events.last(), Some(ChatEvent::Done { .. })),
        "{events:?}"
    );
    let rows = super::transcript::list(&desk.state.db.lock().unwrap(), "p1", 100).unwrap();
    assert_eq!(
        rows.len(),
        4,
        "the question, the call, the result, the answer"
    );
    assert!(desk
        .dev
        .asked()
        .contains(&"show running-config".to_string()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_on_anthropic_reads_a_config_and_sends_back_nothing_secret() {
    let desk = desk().await;
    let fake = fake_provider("text/event-stream", anthropic_replies("run_show_command", json!({ "target": "SW1", "command": "show running-config", "investigation_id": crate::mcp::investigations::TEST_ID }))).await;
    let mut p = anthropic::Anthropic::new(
        zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
        "claude-opus-5-5".into(),
    );
    p.base = fake.base.clone();
    whole_turn(&p, &fake, &desk).await;
    let second: Value = serde_json::from_str(&fake.bodies.lock().unwrap()[1]).unwrap();
    assert_eq!(
        second["messages"][1]["content"][0]["type"], "tool_use",
        "its own blocks sent back"
    );
    assert_eq!(
        second["messages"][2]["content"][0]["tool_use_id"],
        "toolu_1"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_on_openai_responses_reads_a_config_and_sends_back_nothing_secret() {
    let desk = desk().await;
    let fake = fake_provider("text/event-stream", openai_replies("run_show_command", json!({ "target": "SW1", "command": "show running-config", "investigation_id": crate::mcp::investigations::TEST_ID }))).await;
    let p = openai::OpenAi {
        id: "openai",
        key: zeroize::Zeroizing::new("sk-proj-FIXTUREfixtureFIXTUREfixture0000".into()),
        model: "gpt-6-astra".into(),
        base: format!("{}/v1", fake.base),
        style: openai::Style::Responses,
    };
    whole_turn(&p, &fake, &desk).await;
    let second: Value = serde_json::from_str(&fake.bodies.lock().unwrap()[1]).unwrap();
    assert!(second["input"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["type"] == "function_call_output" && i["call_id"] == "call_1"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_on_an_openai_compatible_server_reads_a_config_and_sends_back_nothing_secret() {
    let desk = desk().await;
    let fake = fake_provider("text/event-stream", chat_completions_replies("run_show_command", json!({ "target": "SW1", "command": "show running-config", "investigation_id": crate::mcp::investigations::TEST_ID }))).await;
    let p = openai::OpenAi {
        id: "openai",
        key: zeroize::Zeroizing::new("sk-local-FIXTUREfixtureFIXTUREfixture".into()),
        model: "local".into(),
        base: format!("{}/v1", fake.base),
        style: openai::Style::Chat,
    };
    whole_turn(&p, &fake, &desk).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_on_snowflake_cortex_reads_a_config_and_sends_back_nothing_secret() {
    let desk = desk().await;
    let fake = fake_provider("text/event-stream", chat_completions_replies("run_show_command", json!({ "target": "SW1", "command": "show running-config", "investigation_id": crate::mcp::investigations::TEST_ID }))).await;
    let p = snowflake::Snowflake::new(
        zeroize::Zeroizing::new("FIXTURE-pat-not-a-real-token-0000".into()),
        "claude-sonnet-5-5".into(),
        &fake.base,
    );
    whole_turn(&p, &fake, &desk).await;
    let first = fake.bodies.lock().unwrap()[0].clone();
    assert!(
        first.contains("max_completion_tokens") && !first.contains("FIXTURE-pat"),
        "{first}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_on_ollama_reads_a_config_and_sends_back_nothing_secret() {
    let desk = desk().await;
    let fake = fake_provider("application/x-ndjson", ollama_replies("run_show_command", json!({ "target": "SW1", "command": "show running-config", "investigation_id": crate::mcp::investigations::TEST_ID }))).await;
    let p = ollama::Ollama {
        model: "qwen3".into(),
        base: fake.base.clone(),
        num_ctx: ollama::DEFAULT_NUM_CTX,
    };
    whole_turn(&p, &fake, &desk).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_stops_at_its_tool_call_limit() {
    let desk = desk().await;
    // A model that never stops asking.
    let fake = fake_provider(
        "application/x-ndjson",
        vec![ollama_replies("get_device", json!({ "target": "SW1" })).remove(0)],
    )
    .await;
    let p = ollama::Ollama {
        model: "qwen3".into(),
        base: fake.base.clone(),
        num_ctx: ollama::DEFAULT_NUM_CTX,
    };
    desk.turn(&p, "loop", 2).await.unwrap();
    let events = desk.events.lock().unwrap().clone();
    let ran = events
        .iter()
        .filter(|e| {
            matches!(
                e,
                ChatEvent::ToolResult {
                    is_error: false,
                    ..
                }
            )
        })
        .count();
    assert_eq!(ran, 2, "{events:?}");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ChatEvent::Notice { message } if message.contains("limit of 2"))),
        "{events:?}"
    );
    assert!(fake.bodies.lock().unwrap().len() <= 4, "bounded");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_proposed_in_the_chat_waits_for_the_same_approval_and_says_who_asked() {
    let desk = desk().await;
    let fake = fake_provider("text/event-stream", anthropic_replies("propose_config_change", json!({ "target": "SW1", "commands": ["interface Gi1/0/24", " description FROM-CHAT"], "reason": "label it" }))).await;
    let mut p = anthropic::Anthropic::new(
        zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
        "claude-opus-5-5".into(),
    );
    p.base = fake.base.clone();
    desk.turn(&p, "label the spare port", 15).await.unwrap();
    let changes = store::list(&desk.state.db.lock().unwrap(), None, 10).unwrap();
    assert_eq!(
        changes.len(),
        1,
        "verified by its checks, so no rollback or keep was proposed for it: {changes:?}"
    );
    assert_eq!(changes[0].source, "chat");
    assert_eq!(
        changes[0].proposer,
        "Corelens chat (anthropic, claude-opus-5-5)"
    );
    assert!(
        desk.dev.running().iter().any(|l| l.contains("FROM-CHAT")),
        "approved in the test the way the window approves"
    );
}

/// After a push failed, the chat may propose a corrected change, but not
/// one that types again a line the device refused in this answer.
#[tokio::test(flavor = "multi_thread")]
async fn after_a_failed_push_a_line_the_device_refused_is_not_proposed_again() {
    let desk = desk().await;
    desk.dev.refuse("REFUSED-LINE");
    let input = json!({ "target": "SW1", "commands": ["interface Gi1/0/24", " description REFUSED-LINE"], "reason": "label it" });
    let fixed = json!({ "target": "SW1", "commands": ["interface Gi1/0/24", " description FIXED-LINE"], "reason": "label it" });
    let mut replies = anthropic_replies("propose_config_change", input.clone());
    let again = replies[0].clone();
    let corrected = anthropic_replies("propose_config_change", fixed).remove(0);
    replies.insert(1, again);
    replies.insert(2, corrected);
    let fake = fake_provider("text/event-stream", replies).await;
    let mut p = anthropic::Anthropic::new(
        zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
        "claude-opus-5-5".into(),
    );
    p.base = fake.base.clone();
    desk.turn(&p, "label the spare port", 15).await.unwrap();
    let changes = store::list(&desk.state.db.lock().unwrap(), None, 10).unwrap();
    let proposed: Vec<_> = changes.iter().filter(|c| c.parent.is_none()).collect();
    assert_eq!(
        proposed.len(),
        2,
        "the failed one and the corrected one, not the refused line again: {changes:?}"
    );
    assert!(proposed.iter().any(|c| c.targets[0]
        .commands
        .iter()
        .any(|l| l.contains("FIXED-LINE"))));
    assert!(desk.dev.running().iter().any(|l| l.contains("FIXED-LINE")));
    let events = desk.events.lock().unwrap().clone();
    assert!(
        events.iter().any(|e| matches!(e, ChatEvent::ToolResult { is_error: true, text, .. } if text.contains("refused `description REFUSED-LINE` earlier in this answer"))),
        "{events:?}"
    );
}

#[test]
fn nothing_is_built_while_the_chat_is_off() {
    let mut s = super::settings_from(&Default::default(), Default::default());
    assert!(!s.chat_enabled, "off by default");
    assert!(super::build(&s, "ollama").err().unwrap().contains("off"));
    s.chat_enabled = true;
    assert!(super::build(&s, "ollama").is_ok());
    assert_eq!(s.provider, "anthropic");
    assert_eq!(s.models["anthropic"], "claude-opus-5-5");
    assert_eq!(s.max_tool_calls, 150);
}

/// A keychain that cannot be read says nothing about whether a key is
/// kept: the page would hold every question back for want of a key there is.
#[test]
fn a_keychain_that_cannot_be_read_is_not_a_key_that_is_missing() {
    let keys = super::kept_keys(|p| match p {
        "anthropic" => Err("The system keychain could not be read: fixture".into()),
        "openai" => Ok(true),
        _ => Ok(false),
    });
    assert_eq!(keys.get("anthropic"), None);
    assert_eq!(keys.get("openai"), Some(&true));
    assert_eq!(keys.get("snowflake"), Some(&false));
}

/// The tool limits are the code's and no setting's: the page cannot set
/// them, and a value stored some other way is not read.
#[test]
fn the_tool_limits_are_fixed() {
    let s = super::settings_from(
        &kept(&[("aiMaxToolCalls", "3"), ("aiToolOutputChars", "24000")]),
        Default::default(),
    );
    assert_eq!(s.max_tool_calls, chat::DEFAULT_MAX_TOOL_CALLS);
    assert_eq!(s.tool_output_chars, chat::DEFAULT_TOOL_OUTPUT_CHARS);
    let state = crate::mcp::roundtrip::app_state_as("unused", true);
    for key in ["aiMaxToolCalls", "aiToolOutputChars"] {
        let refused = super::set_setting(&state, key.into(), Some("3".into())).unwrap_err();
        assert!(refused.contains("is not an AI setting"), "{refused}");
    }
}

/// The settings as the database would hold them after these were set.
fn kept(pairs: &[(&str, &str)]) -> std::collections::HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn a_question_is_sent_only_where_the_person_agreed_to_send_it() {
    // On, and nobody was asked: an install from before the question
    // existed, or a setting put there some other way.
    let on = super::settings_from(&kept(&[("aiChatEnabled", "1")]), Default::default());
    assert!(on.chat_enabled && !on.agreed);
    let refused = super::may_send(&on).unwrap_err();
    assert!(
        refused.contains("Anthropic") && refused.contains("agree"),
        "{refused}"
    );

    // Agreed to the provider that is chosen: sent.
    let agreed = super::agreement(&on);
    let s = super::settings_from(
        &kept(&[("aiChatEnabled", "1"), ("aiChatAgreed", &agreed)]),
        Default::default(),
    );
    assert!(s.agreed);
    assert!(super::may_send(&s).is_ok());

    // Another provider chosen since: what was agreed was the first one.
    let s = super::settings_from(
        &kept(&[
            ("aiChatEnabled", "1"),
            ("aiChatAgreed", &agreed),
            ("aiProvider", "openai"),
        ]),
        Default::default(),
    );
    assert!(
        !s.agreed,
        "agreeing to one provider is not agreeing to the next"
    );
    assert!(super::may_send(&s).unwrap_err().contains("OpenAI"));
}

#[test]
fn an_agreement_is_to_an_address_and_a_new_address_is_asked_again() {
    for (provider, key, first, second) in [
        (
            "openai",
            "aiOpenAiBaseUrl",
            "https://api.openai.com/v1",
            "https://lab.example.test/v1",
        ),
        (
            "ollama",
            "aiOllamaBaseUrl",
            "http://127.0.0.1:11434",
            "http://192.0.2.10:11434",
        ),
        (
            "snowflake",
            "aiSnowflakeAccount",
            "myorg-myaccount",
            "myorg-other",
        ),
    ] {
        let at_first = super::settings_from(
            &kept(&[
                ("aiChatEnabled", "1"),
                ("aiProvider", provider),
                (key, first),
            ]),
            Default::default(),
        );
        let agreed = super::agreement(&at_first);
        let same = super::settings_from(
            &kept(&[
                ("aiChatEnabled", "1"),
                ("aiProvider", provider),
                (key, first),
                ("aiChatAgreed", &agreed),
            ]),
            Default::default(),
        );
        assert!(same.agreed, "{provider}");
        let moved = super::settings_from(
            &kept(&[
                ("aiChatEnabled", "1"),
                ("aiProvider", provider),
                (key, second),
                ("aiChatAgreed", &agreed),
            ]),
            Default::default(),
        );
        assert!(
            !moved.agreed,
            "{provider}: the address changed, so the question is asked again"
        );
        assert!(super::may_send(&moved).is_err());
    }
}

#[test]
fn an_agreement_is_kept_only_for_what_the_question_named() {
    // The question is drawn from what the page last read. Where an address
    // was saved, or another provider chosen, between that and the answer,
    // what the person agreed to is not what is chosen now: nothing is kept.
    let chosen = super::settings_from(
        &kept(&[
            ("aiProvider", "ollama"),
            ("aiOllamaBaseUrl", "http://192.0.2.10:11434"),
        ]),
        Default::default(),
    );
    assert_eq!(
        super::agreed_to("ollama http://192.0.2.10:11434", &chosen).unwrap(),
        "ollama http://192.0.2.10:11434"
    );
    for named in [
        "ollama http://localhost:11434",
        "anthropic",
        "ollama",
        "1",
        "",
    ] {
        let refused = super::agreed_to(named, &chosen).unwrap_err();
        assert!(refused.contains("nothing was agreed"), "{named}: {refused}");
    }
}

#[test]
fn the_page_and_the_backend_keep_an_agreement_as_the_same_text() {
    // The cases the page's own test reads: what it sends for a question
    // has to be what is kept here for the same settings.
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("../../fixtures/ai-agreement-cases.json")).unwrap();
    let cases = cases["cases"].as_array().unwrap();
    assert!(cases.len() >= 8);
    for c in cases {
        let text = |k: &str| c[k].as_str().unwrap().to_string();
        let mut pairs = vec![
            ("aiProvider", text("provider")),
            ("aiOpenAiBaseUrl", text("openaiBaseUrl")),
            ("aiOllamaBaseUrl", text("ollamaBaseUrl")),
        ];
        if !text("snowflakeAccount").is_empty() {
            pairs.push(("aiSnowflakeAccount", text("snowflakeAccount")));
        }
        if let Some(local) = c["localBaseUrl"].as_str() {
            pairs.push(("aiLocalBaseUrl", local.to_string()));
        }
        let settings = super::settings_from(
            &pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
            Default::default(),
        );
        assert_eq!(super::agreement(&settings), text("kept"), "{c}");
    }
}

#[test]
fn a_chat_that_is_off_is_said_to_be_off_and_not_to_lack_an_agreement() {
    let off = super::settings_from(&Default::default(), Default::default());
    assert!(!off.agreed);
    assert!(super::may_send(&off).unwrap_err().contains("off"));
}

#[test]
fn a_base_url_is_http_and_carries_no_credentials() {
    assert_eq!(
        super::check_url("https://lab.example.test/v1/").unwrap(),
        "https://lab.example.test/v1"
    );
    assert!(super::check_url("ftp://x").is_err());
    assert!(super::check_url("https://user:pass@lab.example.test").is_err());
}

// The log is one per process, so the tests that point it somewhere take
// turns, and this one holds its turn for the whole conversation.
#[allow(clippy::await_holding_lock)]
#[tokio::test(flavor = "multi_thread")]
async fn a_whole_turn_with_verbose_logging_on_leaves_no_secret_in_any_log() {
    let _turn = crate::applog::tests::TURN
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let logs = tempfile::tempdir().unwrap();
    crate::applog::tests::into(logs.path());
    crate::applog::set_verbose_until(i64::MAX);
    let key = "sk-ant-api03-FIXTURElogFIXTURElogFIXTURE";
    crate::applog::remember_secret(key);
    let desk = desk().await;
    let fake = fake_provider("text/event-stream", anthropic_replies("run_show_command", json!({ "target": "SW1", "command": "show running-config", "investigation_id": crate::mcp::investigations::TEST_ID }))).await;
    let mut p = anthropic::Anthropic::new(
        zeroize::Zeroizing::new(key.into()),
        "claude-opus-5-5".into(),
    );
    p.base = fake.base.clone();
    desk.turn(&p, &format!("is {PASSWORD} the problem?"), 15)
        .await
        .unwrap();
    // A failure, with the key and a secret in the error the code passes on.
    crate::applog::warn(
        "ai",
        &format!("request failed for key {key} and login {PASSWORD}"),
    );
    crate::applog::set_verbose_until(0);
    let all = crate::applog::tests::everything_written(logs.path());
    assert!(
        all.contains("anthropic claude-opus-5-5"),
        "verbose lines were written: {all}"
    );
    for s in [PASSWORD, COMMUNITY, "$9$fixture", key] {
        assert!(!all.contains(s), "{s} reached the log:\n{all}");
    }
}

/// A change of project ends every turn still being answered: a turn reads
/// and proposes against the project it was asked in.
#[tokio::test]
async fn every_turn_is_ended_when_the_project_changes() {
    let ai = super::AiState::default();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let handle = tauri::async_runtime::spawn(async move {
        let _keep = tx;
        std::future::pending::<()>().await;
    });
    ai.running
        .lock()
        .unwrap()
        .insert("project-a".into(), handle);
    let hub = ChangeHub::default();
    assert_eq!(ai.answering(), vec!["project-a".to_string()]);
    assert_eq!(ai.end_now(Some(&hub), "project-a"), Some(true));
    // The task is gone, and with it the sender it held.
    // The wait is on the turn's end; the limit only stops a turn that is
    // never ended from hanging the run.
    assert!(
        tokio::time::timeout(std::time::Duration::from_secs(120), rx)
            .await
            .expect("the turn did not end within two minutes")
            .is_err()
    );
    assert!(ai.answering().is_empty(), "and nothing is left to stop");
    assert_eq!(ai.end_now(Some(&hub), "project-a"), None);
}

/// Stop, and a change of project, ended a turn wherever it stood. One that
/// was carrying out an approved change had sent some of its lines: they
/// stayed on the device with nothing verified and nothing rolled back.
#[tokio::test]
async fn a_turn_carrying_out_an_approved_change_is_ended_only_when_the_change_has() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let ai = super::AiState::default();
    let hub = Arc::new(ChangeHub::default());
    let whole = Arc::new(AtomicBool::new(false));
    let (hub2, whole2) = (Arc::clone(&hub), Arc::clone(&whole));
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    // The push is under way once the turn says so, and lasts until the test
    // lets it end, however slowly either side runs.
    let (under_way, pushing_now) = tokio::sync::oneshot::channel::<()>();
    let (let_it_end, push_ends) = tokio::sync::oneshot::channel::<()>();
    let handle = tauri::async_runtime::spawn(async move {
        let _keep = tx;
        {
            // Approved: the lines are on their way to the device.
            let _pushing = hub2.pushing("project-a");
            let _ = under_way.send(());
            let _ = push_ends.await;
            whole2.store(true, Ordering::SeqCst);
        }
        // The rest of the turn, which Stop is free to end.
        std::future::pending::<()>().await;
    });
    ai.running
        .lock()
        .unwrap()
        .insert("project-a".into(), handle);
    pushing_now.await.expect("the turn started its push");
    assert!(hub.is_pushing("project-a"));
    assert_eq!(
        ai.end_now(Some(&hub), "project-a"),
        Some(false),
        "not ended in the middle of the push"
    );
    assert!(!whole.load(Ordering::SeqCst));
    // Another project's turn is no concern of this change.
    assert!(!hub.is_pushing("project-b"));
    // Stop waits for the push, which ends while it waits.
    let ((), _) = tokio::join!(ai.end_after_the_push(&hub, "project-a"), async {
        let_it_end.send(())
    });
    assert!(
        whole.load(Ordering::SeqCst),
        "the change was carried out whole before the turn was ended"
    );
    assert!(
        tokio::time::timeout(std::time::Duration::from_secs(120), rx)
            .await
            .expect("and then the turn ends, which it did not within two minutes")
            .is_err()
    );
    assert!(!hub.is_pushing("project-a"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_that_keeps_calling_a_tool_that_does_not_exist_is_stopped() {
    let desk = desk().await;
    // Every answer asks for the same name that is no tool.
    let fake = fake_provider(
        "text/event-stream",
        vec![chat_completions_replies(
            "run_show_commandrun_show_command",
            json!({ "target": "SW1", "command": "show clock" }),
        )
        .remove(0)],
    )
    .await;
    let p = openai::OpenAi {
        id: "openai",
        key: zeroize::Zeroizing::new("sk-local-FIXTUREfixtureFIXTUREfixture".into()),
        model: "local".into(),
        base: format!("{}/v1", fake.base),
        style: openai::Style::Chat,
    };
    // Three rounds against a fake provider and a fake device, which take a
    // while on a busy machine: the limit only tells a turn that never ends
    // from a slow one.
    let ended = tokio::time::timeout(
        std::time::Duration::from_secs(120),
        desk.turn(&p, "What is the time on SW1?", 1000),
    )
    .await;
    assert!(
        matches!(ended, Ok(Ok(()))),
        "the turn did not end on its own within two minutes: {ended:?}"
    );
    let asked = fake.bodies.lock().unwrap().len();
    assert_eq!(
        asked, 3,
        "three rounds of nothing but failed calls, then stopped"
    );
    let events = desk.events.lock().unwrap().clone();
    let told: Vec<&str> = events
        .iter()
        .filter_map(|e| {
            if let ChatEvent::ToolResult { text, .. } = e {
                Some(text.as_str())
            } else {
                None
            }
        })
        .collect();
    assert!(
        told.iter().all(|t| t
            .starts_with("There is no tool called run_show_commandrun_show_command.")
            && t.contains("run_show_command,")),
        "{told:?}"
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ChatEvent::Notice { message } if message.contains("Stopped"))),
        "{events:?}"
    );
    assert!(
        desk.dev.asked().iter().all(|c| c != "show clock"),
        "nothing was run"
    );
}

/// A Snowflake turn offers no search of a plan library, and a call to one
/// is refused as a tool Corelens does not have.
#[tokio::test(flavor = "multi_thread")]
async fn a_snowflake_turn_offers_no_plan_library() {
    let desk = desk().await;
    let fake = fake_provider(
        "text/event-stream",
        chat_completions_replies("search_plan_library", json!({ "query": "x" })),
    )
    .await;
    let p = snowflake::Snowflake::new(
        zeroize::Zeroizing::new("FIXTURE-pat-not-a-real-token-0000".into()),
        "claude-sonnet-5-5".into(),
        &fake.base,
    );
    desk.turn(&p, "write a plan", 15).await.unwrap();
    let bodies = fake.bodies.lock().unwrap().clone();
    assert!(!bodies[0].contains("search_plan_library"), "not offered");
    assert!(
        bodies[1].contains("There is no tool called search_plan_library"),
        "and refused if asked for anyway"
    );
}

/// An answer in words and nothing else, on Anthropic.
fn anthropic_says(text: &str) -> String {
    sse(&[
        json!({ "type": "message_start", "message": { "usage": { "input_tokens": 10 } } }),
        json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": text } }),
        json!({ "type": "content_block_stop", "index": 0 }),
        json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn" }, "usage": { "output_tokens": 5 } }),
    ])
}

/// What a request's messages must be for any provider to take them: the
/// first is the user's own words, and every result follows the message
/// that asked for it, with every call answered.
fn is_whole(body: &str) -> Result<(), String> {
    let body: Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
    let messages = body["messages"].as_array().ok_or("no messages")?;
    let blocks = |m: &Value, kind: &str, id: &str| -> Vec<String> {
        m["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|b| b["type"] == kind)
            .filter_map(|b| b[id].as_str().map(str::to_string))
            .collect()
    };
    let first = messages.first().ok_or("no messages")?;
    if first["role"] != "user" || !blocks(first, "tool_result", "tool_use_id").is_empty() {
        return Err(format!(
            "the first message is not the user's words: {first}"
        ));
    }
    for (i, m) in messages.iter().enumerate() {
        let asked = blocks(m, "tool_use", "id");
        let answered = messages
            .get(i + 1)
            .map(|n| blocks(n, "tool_result", "tool_use_id"))
            .unwrap_or_default();
        if !asked.is_empty() && asked != answered {
            return Err(format!(
                "message {i} asks for {asked:?} and the next answers {answered:?}"
            ));
        }
        let results = blocks(m, "tool_result", "tool_use_id");
        let before = if i == 0 {
            Vec::new()
        } else {
            blocks(&messages[i - 1], "tool_use", "id")
        };
        if !results.is_empty() && results != before {
            return Err(format!(
                "message {i} answers {results:?} and the one before asked for {before:?}"
            ));
        }
    }
    Ok(())
}

fn keep(desk: &Desk, m: &Message) {
    // Said just now: what is older than the chat is kept for is taken out
    // as a turn begins.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let c = desk.state.db.lock().unwrap();
    super::transcript::add(
        &c,
        "p1",
        now,
        "anthropic",
        "claude-opus-5-5",
        Usage::default(),
        m,
    )
    .unwrap();
}

fn asks(id: &str) -> Message {
    Message::Assistant {
        text: String::new(),
        calls: vec![ToolCall {
            id: id.into(),
            name: "get_device".into(),
            arguments: json!({ "target": "SW1" }),
        }],
        native: None,
        provider: "other".into(),
    }
}

fn answers(id: &str) -> Message {
    Message::Tools {
        results: vec![ToolResult {
            id: id.into(),
            name: "get_device".into(),
            content: "SW1".into(),
            is_error: false,
        }],
    }
}

// A turn stopped while a tool ran leaves a call with no result. The next
// question was sent with one made up for it, which was not kept: the
// question after that carried the call followed by the user's words, and
// every provider refuses that, for every question until the chat is cleared.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_stopped_in_a_tool_call_does_not_spoil_the_questions_after_it() {
    let desk = desk().await;
    keep(
        &desk,
        &Message::User {
            text: "first".into(),
        },
    );
    keep(&desk, &asks("toolu_stopped"));
    let fake = fake_provider("text/event-stream", vec![anthropic_says("Yes.")]).await;
    let mut p = anthropic::Anthropic::new(
        zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
        "claude-opus-5-5".into(),
    );
    p.base = fake.base.clone();
    desk.turn(&p, "next", 15).await.unwrap();
    desk.turn(&p, "again", 15).await.unwrap();
    let bodies = fake.bodies.lock().unwrap().clone();
    assert_eq!(bodies.len(), 2);
    for (n, body) in bodies.iter().enumerate() {
        is_whole(body).unwrap_or_else(|why| panic!("request {n}: {why}"));
    }
    assert!(
        bodies[1].contains("toolu_stopped") && bodies[1].contains("Stopped before this ran"),
        "the call is still there, answered"
    );
}

// The newest two hundred rows are sent, wherever that cuts: after an even
// number of them it cut between a call and its result, and the request
// began with a result nobody in it had asked for.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_conversation_is_sent_from_a_question_not_from_the_middle_of_a_turn() {
    let desk = desk().await;
    for n in 0..100 {
        let id = format!("toolu_{n}");
        keep(
            &desk,
            &Message::User {
                text: format!("question {n}"),
            },
        );
        keep(&desk, &asks(&id));
        keep(&desk, &answers(&id));
        keep(
            &desk,
            &Message::Assistant {
                text: "answer".into(),
                calls: Vec::new(),
                native: None,
                provider: "other".into(),
            },
        );
    }
    let fake = fake_provider("text/event-stream", vec![anthropic_says("Yes.")]).await;
    let mut p = anthropic::Anthropic::new(
        zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
        "claude-opus-5-5".into(),
    );
    p.base = fake.base.clone();
    // Twice: the first leaves the count odd and the second even, so the cut
    // falls in both places.
    desk.turn(&p, "one more", 15).await.unwrap();
    desk.turn(&p, "and another", 15).await.unwrap();
    for (n, body) in fake.bodies.lock().unwrap().iter().enumerate() {
        is_whole(body).unwrap_or_else(|why| panic!("request {n}: {why}"));
    }
}

/// An Anthropic key scoped to the whole organization names a workspace:
/// one typed as Anthropic shows them, kept, and anything else refused.
#[test]
fn an_anthropic_workspace_is_kept_only_in_the_form_anthropic_gives_it() {
    assert_eq!(
        super::check_workspace(" wrkspc_01AbCdEfGhJkLmNpQrStUvWx ").unwrap(),
        "wrkspc_01AbCdEfGhJkLmNpQrStUvWx"
    );
    for wrong in [
        "01AbCdEf",
        "wrkspc_",
        "wrkspc_01 Ab",
        "wrkspc_01Ab\r\nx-api-key: y",
        "default",
        "wrkspc_01Ab/../x",
    ] {
        assert!(super::check_workspace(wrong).is_err(), "{wrong:?}");
    }
    let s = super::settings_from(
        &kept(&[("aiAnthropicWorkspace", "wrkspc_01FIXTUREfixture")]),
        Default::default(),
    );
    assert_eq!(s.anthropic_workspace, "wrkspc_01FIXTUREfixture");
    assert_eq!(
        super::settings_from(&Default::default(), Default::default()).anthropic_workspace,
        ""
    );
    // Which workspace of the same organization does not change where a
    // question goes: the agreement to Anthropic still holds.
    let agreed = super::agreement(&super::settings_from(
        &kept(&[("aiChatEnabled", "1")]),
        Default::default(),
    ));
    let moved = super::settings_from(
        &kept(&[
            ("aiChatEnabled", "1"),
            ("aiChatAgreed", &agreed),
            ("aiAnthropicWorkspace", "wrkspc_01FIXTUREfixture"),
        ]),
        Default::default(),
    );
    assert!(moved.agreed);
}

/// Local only: nothing is built for a provider off this computer, Ollama
/// included when its address is elsewhere.
#[test]
fn local_only_sends_only_to_ollama_on_this_computer() {
    let mut s = super::settings_from(
        &kept(&[("aiChatEnabled", "1"), ("aiLocalOnly", "1")]),
        Default::default(),
    );
    assert!(
        s.local_only && s.ollama_base_url == "http://localhost:11434",
        "the default Ollama is this computer"
    );
    for p in ["anthropic", "openai", "snowflake"] {
        let why = super::build(&s, p).err().unwrap();
        assert!(
            why.contains("Local only") && why.contains("Nothing was sent"),
            "{p}: {why}"
        );
    }
    assert!(super::build(&s, "ollama").is_ok());
    for (url, here) in [
        ("http://localhost:11434", true),
        ("http://127.0.0.1:11434", true),
        ("http://[::1]:11434", true),
        ("http://LOCALHOST:1", true),
        ("http://10.0.0.5:11434", false),
        ("http://ollama.example.invalid:11434", false),
        ("http://localhost.example.invalid", false),
        ("not a url", false),
    ] {
        assert_eq!(super::on_this_computer(url), here, "{url}");
        s.ollama_base_url = url.into();
        assert_eq!(super::build(&s, "ollama").is_ok(), here, "{url}");
    }
    s.local_only = false;
    s.ollama_base_url = "http://10.0.0.5:11434".into();
    assert!(
        super::build(&s, "ollama").is_ok(),
        "off: any Ollama the person set"
    );
}

/// Local only accepts a local AI server of any make while its address is
/// this computer, and refuses it, like any other provider, elsewhere.
#[test]
fn local_only_accepts_a_local_ai_server_on_this_computer() {
    let mut s = super::settings_from(
        &kept(&[
            ("aiChatEnabled", "1"),
            ("aiLocalOnly", "1"),
            ("aiProvider", "local"),
        ]),
        Default::default(),
    );
    assert_eq!(s.provider, "local", "a local server chosen stays chosen");
    assert_eq!(s.local_base_url, super::LOCAL_DEFAULT_BASE);
    for (url, here) in [
        ("http://localhost:1234/v1", true),
        ("http://127.0.0.1:8080/v1", true),
        ("http://[::1]:1234/v1", true),
        ("http://192.0.2.10:1234/v1", false),
        ("https://api.openai.com/v1", false),
        ("http://localhost.example.invalid/v1", false),
    ] {
        s.local_base_url = url.into();
        assert_eq!(super::not_local(&s, "local").is_none(), here, "{url}");
    }
    s.local_base_url = "http://localhost:1234/v1".into();
    for p in ["anthropic", "openai", "snowflake"] {
        let why = super::not_local(&s, p).unwrap();
        assert!(why.contains("Nothing was sent"), "{p}: {why}");
    }
    // Any other stored provider still runs on Ollama under local only.
    let other = super::settings_from(
        &kept(&[("aiLocalOnly", "1"), ("aiProvider", "openai")]),
        Default::default(),
    );
    assert_eq!(other.provider, "ollama");
}

/// Turning local only on keeps a local AI server chosen and brings its
/// address back to this computer; while it is on, its address cannot be
/// set elsewhere.
#[test]
fn local_only_switched_on_keeps_a_local_ai_server_on_this_computer() {
    let state = crate::mcp::roundtrip::app_state_as("unused", true);
    super::set_setting(&state, "aiProvider".into(), Some("local".into())).unwrap();
    super::set_setting(
        &state,
        "aiLocalBaseUrl".into(),
        Some("http://192.0.2.10:1234/v1".into()),
    )
    .unwrap();
    let s = super::set_setting(&state, "aiLocalOnly".into(), Some("1".into())).unwrap();
    assert!(
        s.local_only && s.provider == "local" && s.local_base_url == super::LOCAL_DEFAULT_BASE,
        "{} {}",
        s.provider,
        s.local_base_url
    );
    assert!(super::set_setting(
        &state,
        "aiLocalBaseUrl".into(),
        Some("http://192.0.2.10:1234/v1".into())
    )
    .unwrap_err()
    .contains("this computer"));
    assert!(super::set_setting(
        &state,
        "aiLocalBaseUrl".into(),
        Some("http://127.0.0.1:8080/v1".into())
    )
    .is_ok());
    assert!(super::set_setting(&state, "aiProvider".into(), Some("ollama".into())).is_ok());
    assert!(super::set_setting(&state, "aiProvider".into(), Some("local".into())).is_ok());
    assert!(
        super::set_setting(&state, "aiProvider".into(), Some("openai".into()))
            .unwrap_err()
            .contains("Local only")
    );
}

/// A local server may take a short key or none; OpenAI's keeps its shape.
#[test]
fn a_local_server_takes_any_key_or_none() {
    assert!(super::keys::check("local", "lm").is_ok());
    assert!(super::keys::check("local", "two words").is_err());
    assert!(super::keys::check("openai", "lm-studio").is_err());
    let none = super::openai::OpenAi {
        id: "openai",
        key: Default::default(),
        model: "m".into(),
        base: "http://localhost:1234/v1".into(),
        style: super::openai::Style::Chat,
    };
    assert!(none.headers().is_empty(), "no key, no authorization header");
    assert_eq!(
        super::pricing::cost_micros("local", "any", &Default::default()),
        Some(0)
    );
}

/// Turning local only on moves the chat to Ollama on this computer, and
/// while it is on another provider or a remote Ollama cannot be chosen.
#[test]
fn local_only_switched_on_holds_in_the_settings() {
    let state = crate::mcp::roundtrip::app_state_as("unused", true);
    super::set_setting(&state, "aiProvider".into(), Some("anthropic".into())).unwrap();
    super::set_setting(
        &state,
        "aiOllamaBaseUrl".into(),
        Some("http://10.0.0.5:11434".into()),
    )
    .unwrap();
    let s = super::set_setting(&state, "aiLocalOnly".into(), Some("1".into())).unwrap();
    assert!(
        s.local_only && s.provider == "ollama" && super::on_this_computer(&s.ollama_base_url),
        "{} {}",
        s.provider,
        s.ollama_base_url
    );
    assert!(
        super::set_setting(&state, "aiProvider".into(), Some("openai".into()))
            .unwrap_err()
            .contains("Local only")
    );
    assert!(super::set_setting(
        &state,
        "aiOllamaBaseUrl".into(),
        Some("http://10.0.0.5:11434".into())
    )
    .unwrap_err()
    .contains("this computer"));
    assert!(super::set_setting(
        &state,
        "aiOllamaBaseUrl".into(),
        Some("http://127.0.0.1:11500".into())
    )
    .is_ok());
    let off = super::set_setting(&state, "aiLocalOnly".into(), None).unwrap();
    assert!(!off.local_only);
    assert_eq!(
        off.ollama_base_url, "http://127.0.0.1:11500",
        "an address typed while it was on is the one that stays"
    );
    assert!(
        super::set_setting(&state, "aiProvider".into(), Some("openai".into())).is_ok(),
        "off: any provider again"
    );
}

/// Local only is a switch, not a change of what was chosen: turned off, the
/// provider and the addresses are those from before it, and while it is on
/// the page can say which provider comes back.
#[test]
fn local_only_switched_off_gives_back_the_provider_and_the_addresses() {
    let state = crate::mcp::roundtrip::app_state_as("unused", true);
    let set = |k: &str, v: Option<&str>| {
        super::set_setting(&state, k.into(), v.map(str::to_string)).unwrap()
    };
    set("aiProvider", Some("anthropic"));
    set("aiOllamaBaseUrl", Some("http://192.0.2.10:11434"));
    set("aiLocalBaseUrl", Some("http://192.0.2.10:1234/v1"));
    let on = set("aiLocalOnly", Some("1"));
    assert_eq!(on.provider, "ollama");
    assert_eq!(on.provider_after.as_deref(), Some("anthropic"));
    assert!(
        super::on_this_computer(&on.ollama_base_url) && super::on_this_computer(&on.local_base_url)
    );
    // Pressed twice, it still knows what was there before.
    set("aiLocalOnly", Some("1"));
    let off = set("aiLocalOnly", None);
    assert_eq!(off.provider, "anthropic");
    assert_eq!(off.provider_after, None);
    assert_eq!(off.ollama_base_url, "http://192.0.2.10:11434");
    assert_eq!(off.local_base_url, "http://192.0.2.10:1234/v1");
    // A local provider chosen while it is on is a choice, and stays.
    set("aiLocalOnly", Some("1"));
    assert_eq!(set("aiProvider", Some("local")).provider_after, None);
    assert_eq!(set("aiLocalOnly", None).provider, "local");
}

/// With local only on, a call over the AI bridge is refused with its
/// reason and written down; the mode's changes are rows every project's
/// audit log lists; off, the bridge answers again.
#[test]
fn local_only_refuses_the_bridge_and_is_in_the_audit_log() {
    let state = crate::mcp::roundtrip::app_state_as("unused", true);
    assert!(
        crate::mcp::refusal(&state, "get_device").is_none(),
        "off: the call goes ahead"
    );
    super::set_setting(&state, "aiLocalOnly".into(), Some("1".into())).unwrap();
    let refused = crate::mcp::refusal(&state, "get_device").unwrap();
    assert!(
        refused.is_error && refused.text.contains("Local-only mode is on"),
        "{}",
        refused.text
    );
    {
        let conn = state.db.lock().unwrap();
        crate::mcp::audit::record(
            &conn,
            &crate::mcp::audit::Entry {
                at_ms: 1,
                tool: crate::mcp::audit::LOCAL_ONLY_TOOL.into(),
                arguments: "on".into(),
                outcome: "ok".into(),
                ..Default::default()
            },
        )
        .unwrap();
        crate::mcp::audit::record(
            &conn,
            &crate::mcp::audit::Entry {
                at_ms: 2,
                project_id: Some("other".into()),
                tool: "get_device".into(),
                outcome: "ok".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let listed = crate::mcp::audit::list(&conn, Some("p-any"), 50).unwrap();
        assert!(
            listed
                .iter()
                .any(|e| e.tool == "local_only" && e.arguments == "on"),
            "the mode's change is listed with any project"
        );
        assert!(
            !listed
                .iter()
                .any(|e| e.project_id.as_deref() == Some("other")),
            "another project's calls are not"
        );
    }
    super::set_setting(&state, "aiLocalOnly".into(), None).unwrap();
    assert!(
        crate::mcp::refusal(&state, "get_device").is_none(),
        "off again: the bridge answers"
    );
}

/// One answer on Anthropic that calls one tool, with the tokens it used.
fn anthropic_calls(id: &str, tool: &str, input: Value, tokens_in: u64, tokens_out: u64) -> String {
    sse(&[
        json!({ "type": "message_start", "message": { "usage": { "input_tokens": tokens_in } } }),
        json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "tool_use", "id": id, "name": tool, "input": {} } }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "input_json_delta", "partial_json": input.to_string() } }),
        json!({ "type": "content_block_stop", "index": 0 }),
        json!({ "type": "message_delta", "delta": { "stop_reason": "tool_use" }, "usage": { "output_tokens": tokens_out } }),
        json!({ "type": "message_stop" }),
    ])
}

/// Every answer of a turn that used an investigation is counted against
/// it: the one that proposed it, the ones before and after, until it is
/// closed. A turn that used two is counted against both in full and once
/// in the project's total, and closing one reports what it used, the
/// chat's cost and, for one proposed over the bridge, that its own provider
/// bills it; nothing is added to it after that, so the report is final.
/// The window is told each time an answer is counted against one.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_s_answers_are_counted_against_every_investigation_it_used() {
    use crate::mcp::investigation_cost::{self, CostKnown};
    use crate::mcp::investigations::{self as inv, TEST_ID};
    let desk = desk().await;
    let key = || zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".to_string());

    // Turn one: opens one (at once: the chat's reads need no approval),
    // then answers.
    let fake = fake_provider(
        "text/event-stream",
        vec![
            anthropic_calls(
                "toolu_1",
                "propose_investigation",
                json!({ "symptom": "slow", "devices": ["SW1"], "budget": 5 }),
                100,
                20,
            ),
            anthropic_says("Proposed."),
        ],
    )
    .await;
    let mut p = anthropic::Anthropic::new(key(), "claude-opus-5-5".into());
    p.base = fake.base.clone();
    desk.turn(&p, "why is SW1 slow?", 15).await.unwrap();
    let mine = {
        let conn = desk.state.db.lock().unwrap();
        inv::list(&conn, "p1", 10)
            .unwrap()
            .into_iter()
            .find(|i| i.source == "chat")
            .unwrap()
            .id
    };
    let first = investigation_cost::of(&desk.state.db.lock().unwrap(), &mine).unwrap();
    // Opus 5.5 at $4 in and $20 out per million: 110 × 4 + 25 × 20.
    assert_eq!(
        (
            first.answers,
            first.input_tokens,
            first.output_tokens,
            first.known,
            first.cost_micros,
            first.shared
        ),
        (2, 110, 25, CostKnown::Known, 940, 0),
        "the answer that proposed it and the one after"
    );
    assert_eq!(
        investigation_cost::of(&desk.state.db.lock().unwrap(), TEST_ID)
            .unwrap()
            .answers,
        0,
        "an investigation the turn did not use is not charged"
    );

    // Turn two: works in it, then closes the bridge's investigation.
    let fake = fake_provider(
        "text/event-stream",
        vec![
            anthropic_calls(
                "toolu_2",
                "run_show_command",
                json!({ "target": "SW1", "command": "show version", "investigation_id": mine }),
                1000,
                10,
            ),
            anthropic_calls(
                "toolu_3",
                "close_investigation",
                json!({ "investigation_id": TEST_ID }),
                2000,
                10,
            ),
            anthropic_says("Done."),
        ],
    )
    .await;
    p.base = fake.base.clone();
    desk.events.lock().unwrap().clear();
    // What the window is told about each investigation from here on.
    let told = Arc::new(Mutex::new(Vec::<(inv::What, String)>::new()));
    let kept = Arc::clone(&told);
    desk.hub.investigations.report_to(move |c| {
        if let Some(i) = &c.investigation {
            kept.lock().unwrap().push((c.what, i.id.clone()));
        }
    });
    let told_about = |id: &str| {
        told.lock()
            .unwrap()
            .iter()
            .filter(|(_, x)| x == id)
            .map(|(w, _)| *w)
            .collect::<Vec<_>>()
    };
    desk.turn(&p, "look, then tidy up", 15).await.unwrap();
    {
        let conn = desk.state.db.lock().unwrap();
        let (a, b) = (
            investigation_cost::of(&conn, &mine).unwrap(),
            investigation_cost::of(&conn, TEST_ID).unwrap(),
        );
        assert_eq!(
            (a.answers, a.input_tokens, a.shared),
            (5, 110 + 3010, 2),
            "both turns' answers"
        );
        assert_eq!(
            (b.answers, b.input_tokens, b.shared),
            (2, 3000, 2),
            "every answer of the turn up to its close, the one before it was named too; none after"
        );
        let total = investigation_cost::project_total(&conn, "p1").unwrap();
        assert_eq!(
            (total.answers, total.input_tokens, total.known),
            (5, 110 + 3010, CostKnown::Known),
            "a shared answer is counted once"
        );
        assert!(total.cost_micros < a.cost_micros + b.cost_micros);
        assert_eq!(
            inv::get(&conn, &mine).unwrap().unwrap().used,
            1,
            "one command of its budget"
        );
    }

    let closed = desk.events.lock().unwrap().iter().find_map(|e| match e {
        ChatEvent::ToolResult { name, text, .. } if name == "close_investigation" => {
            Some(text.clone())
        }
        _ => None,
    });
    let closed = closed.unwrap();
    assert!(closed.contains(&format!("Investigation {TEST_ID} is closed: no device is contacted in it any more. It used 0 commands of its budget of 2000.")), "{closed}");
    assert!(
        closed.contains(
            "In the Corelens chat it took 2 answers: 3,000 tokens in and 20 out, costing $0.01."
        ),
        "the answers up to the close, priced: {closed}"
    );
    assert!(
        closed.contains(
            "2 answers also worked on another investigation and are counted in full for each."
        ),
        "{closed}"
    );
    assert!(
        closed.contains(
            "that assistant's own provider bills the tokens it used, which Corelens cannot see"
        ),
        "{closed}"
    );
    assert_eq!(
        told_about(TEST_ID),
        [inv::What::Used, inv::What::Closed],
        "the chat's answers counted, then the close, and nothing after it"
    );
    assert_eq!(
        told_about(&mine),
        [inv::What::Used; 4],
        "each of its three answers in the turn, and its command"
    );

    // A later turn that names the closed one: its command runs all the
    // same (a read needs no investigation in the chat), and the closed
    // investigation is charged nothing more.
    let fake = fake_provider(
        "text/event-stream",
        vec![
            anthropic_calls(
                "toolu_4",
                "run_show_command",
                json!({ "target": "SW1", "command": "show version", "investigation_id": TEST_ID }),
                500,
                5,
            ),
            anthropic_says("It is closed."),
        ],
    )
    .await;
    p.base = fake.base.clone();
    told.lock().unwrap().clear();
    desk.events.lock().unwrap().clear();
    desk.turn(&p, "look again", 15).await.unwrap();
    let after = investigation_cost::of(&desk.state.db.lock().unwrap(), TEST_ID).unwrap();
    assert_eq!(
        (after.answers, after.input_tokens),
        (2, 3000),
        "what the close reported is what it keeps"
    );
    let events = desk.events.lock().unwrap().clone();
    assert!(
        events.iter().any(|e| matches!(e, ChatEvent::ToolResult { name, is_error: false, .. } if name == "run_show_command")),
        "the read itself was not held back: {events:?}"
    );
    assert!(told_about(TEST_ID).is_empty(), "{:?}", told_about(TEST_ID));
}

/// The chat's proposal waits for nobody: it is open at once, with no
/// dialog, kept and written down as opened by the assistant (never as
/// approved by the engineer), and the answer that proposed it is counted
/// against it.
#[tokio::test(flavor = "multi_thread")]
async fn the_chat_s_investigation_opens_at_once_with_no_dialog_and_keeps_its_cost() {
    use crate::mcp::investigation_cost;
    use crate::mcp::investigations as inv;
    let desk = desk().await;
    let key = || zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".to_string());
    let fake = fake_provider(
        "text/event-stream",
        vec![
            anthropic_calls(
                "toolu_1",
                "propose_investigation",
                json!({ "symptom": "slow", "devices": ["SW1"], "budget": 5 }),
                100,
                20,
            ),
            anthropic_says("Opened."),
        ],
    )
    .await;
    let mut p = anthropic::Anthropic::new(key(), "claude-opus-5-5".into());
    p.base = fake.base.clone();
    let waits = &desk.hub.investigations;
    // A dialog that opened would be seen here: nothing is waited for at
    // any moment of the turn.
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = Arc::clone(&asked);
    waits.report_to(move |c| {
        if c.what == inv::What::Proposed {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    });
    tokio::time::timeout(
        std::time::Duration::from_secs(20),
        desk.turn(&p, "why is SW1 slow?", 15),
    )
    .await
    .expect("the turn did not wait for anybody")
    .unwrap();
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert!(waits.waiting_ids().is_empty(), "nobody is asked");
    assert!(
        !desk
            .events
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, ChatEvent::Waiting { for_you: true, .. })),
        "and the panel does not say a dialog is waiting"
    );

    let bodies = fake.bodies.lock().unwrap().clone();
    let id = regex::Regex::new(r"Opened: investigation (i[0-9a-f]{7})\b")
        .unwrap()
        .captures(&bodies[1])
        .map(|c| c[1].to_string())
        .unwrap_or_else(|| panic!("{}", bodies[1]));
    let conn = desk.state.db.lock().unwrap();
    let kept = inv::get(&conn, &id).unwrap().unwrap();
    assert_eq!(
        kept.state,
        inv::State::Opened,
        "open, and never said to be approved"
    );
    assert!(kept.unasked && kept.decided_ms.is_none(), "{kept:?}");
    assert_eq!(kept.note, inv::OPENED_BY_CHAT);
    let kinds: Vec<String> =
        crate::mcp::ledger::records(&conn, &crate::mcp::ledger::project_chain("p1"))
            .unwrap()
            .into_iter()
            .map(|(_, kind, _, _)| kind)
            .filter(|k| k.starts_with("investigation."))
            .collect();
    assert!(
        kinds.contains(&"investigation.opened".to_string())
            && !kinds
                .iter()
                .any(|k| k.starts_with("investigation.approved")),
        "the ledger says who opened it, and never that the engineer approved: {kinds:?}"
    );
    let cost = investigation_cost::of(&conn, &id).unwrap();
    assert_eq!(
        (cost.answers, cost.input_tokens, cost.output_tokens),
        (2, 110, 25),
        "the answer that opened it and the one after, while it is open"
    );
}

/// A summary's facts leave as the chat's messages do: with personal
/// identifiers held back and the provider at another address, a person's
/// e-mail address goes out as the placeholder; a provider on this
/// computer is sent it as it is, and so is every provider while the
/// setting is off.
#[test]
fn a_summary_holds_personal_identifiers_back_from_a_provider_off_this_computer() {
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let person = "jo.fixture@example.test";
    let facts = vec![(
        FACT_A.to_string(),
        format!("Port Gi1/0/7 on SW1 is held for {person}."),
    )];
    let at = |base: &str| ollama::Ollama {
        model: "fixture-model".into(),
        base: base.into(),
        num_ctx: 8192,
    };
    let (away, here) = (at("http://192.0.2.10:11434"), at("http://127.0.0.1:11434"));
    // The request as it would be sent, built the only way one is.
    let body = |p: &ollama::Ollama| {
        let out = super::grounded::outbound(&state, p, &facts, "Summarise the access layer.")
            .expect("the fact can be sent");
        outbound_request(p, &out.turn, &out.secrets)
            .body
            .to_string()
    };
    assert!(body(&away).contains(person), "off unless ticked");
    crate::db::set_setting(&state.db.lock().unwrap(), super::HOLD_PERSONAL, Some("1")).unwrap();
    let sent = body(&away);
    assert!(
        !sent.contains(person) && sent.contains(&format!("{}#", redact::PERSON)),
        "{sent}"
    );
    assert!(
        sent.contains("Gi1/0/7"),
        "the rest of the fact goes: {sent}"
    );
    assert!(
        body(&here).contains(person),
        "nothing of it leaves this computer"
    );
    // The same placeholder the chat writes for the same person.
    let chat = redact::gate(person, &super::outbound_secrets(&state, &away)).unwrap();
    assert!(sent.contains(&chat), "{chat} in {sent}");
}

/// A run of the open project with one fact: SW1's ARP entry for
/// 192.0.2.50 on Vlan10, read by `show ip arp`. Returns its handle.
fn a_run_with_one_arp_entry(desk: &Desk) -> String {
    use crate::collection_db as cdb;
    let c = desk.state.db.lock().unwrap();
    cdb::open_run(&c, "col-1", "p1", "127.0.0.1", false, None, "live").unwrap();
    cdb::write_device(
        &c,
        "col-1",
        "dev-sw1",
        "127.0.0.1",
        Some("cisco_ios"),
        Some("switch"),
        &[],
        "",
        "SW1#",
        None,
        &[],
        None,
        &[],
        None,
    )
    .unwrap();
    let line = cdb::LogEntry {
        device_id: "dev-sw1".into(),
        seq: 3,
        step_id: "show_ip_arp".into(),
        cmd: "show ip arp".into(),
        kind: "command".into(),
        context_kind: None,
        context_name: None,
        gate: String::new(),
        parser: "textfsm:x".into(),
        feeds: vec!["arp".into()],
        status: "ok".into(),
        duration_ms: 5,
        rows: 1,
        raw_ref: Some("127.0.0.1/003-show-ip-arp.txt".into()),
        error: None,
        verified: None,
        shadow: None,
        shadow_detail: None,
        engine: None,
        ran_at: Some(1_796_000_000_003),
    };
    cdb::write_log(&c, "col-1", "dev-sw1", 3, &line).unwrap();
    cdb::write_raw(
        &c,
        "col-1",
        "127.0.0.1/003-show-ip-arp.txt",
        "SW1# show ip arp\nInternet  192.0.2.50  0  0200.0000.0050  ARPA  Vlan10\n",
    )
    .unwrap();
    let row = corelens_collect::tables::normalise(
        "arp",
        &json!({ "address": "192.0.2.50", "mac": "0200.0000.0050", "interface": "Vlan10" }),
    );
    cdb::write_row(
        &c,
        "col-1",
        "dev-sw1",
        cdb::Source {
            step_id: "show_ip_arp",
            seq: 3,
            ran_at: Some(1_796_000_000_003),
        },
        &row,
    )
    .unwrap();
    let rows = cdb::read_table(&c, "col-1", "arp", None).unwrap();
    crate::cite::row_handle("col-1", "arp", &rows[0]).unwrap()
}

/// The model opens a handle with get_evidence, then answers with a cited
/// sentence that holds, one citing a handle no tool returned, one naming
/// an address with no handle, and one citing the row for an interface it
/// does not hold: each is marked once, after the answer.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_s_handles_and_sentences_are_checked_against_what_the_tools_returned() {
    let desk = desk().await;
    let handle = a_run_with_one_arp_entry(&desk);
    let invented = "ev:col-1/dev-sw1/3/arp/ffffffffffff";
    let answer = format!(
        "SW1 learned 192.0.2.50 on Vlan10 [{handle}].\nThe entry was learned on Gi1/0/9 [{handle}].\nThe spare port is listed too [{invented}].\nThe gateway answers at 192.0.2.1."
    );
    let mut replies = anthropic_replies("get_evidence", json!({ "handle": handle }));
    replies[1] = anthropic_says(&answer);
    let fake = fake_provider("text/event-stream", replies).await;
    let mut p = anthropic::Anthropic::new(
        zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
        "claude-opus-5-5".into(),
    );
    p.base = fake.base.clone();
    desk.turn(&p, "Where is 192.0.2.50?", 15).await.unwrap();

    let events = desk.events.lock().unwrap().clone();
    let result = events.iter().find_map(|e| match e {
        ChatEvent::ToolResult {
            name,
            text,
            is_error: false,
            ..
        } if name == "get_evidence" => Some(text.clone()),
        _ => None,
    });
    let result = result.unwrap_or_else(|| panic!("get_evidence answered: {events:?}"));
    assert!(
        result.contains(&handle)
            && result.contains("show ip arp")
            && result.contains("command log line 3")
            && result.contains("Corelens's clock"),
        "{result}"
    );
    assert!(
        result.contains("0200.0000.0050  ARPA"),
        "the raw reply while it is kept: {result}"
    );

    let n = events.len();
    assert!(
        matches!(events[n - 1], ChatEvent::Done { .. }),
        "{events:?}"
    );
    let ChatEvent::Grounding {
        invented: inv,
        uncited_sentences,
        mismatched,
    } = &events[n - 2]
    else {
        panic!("the marks come just before the end: {events:?}")
    };
    assert_eq!(inv, &[invented.to_string()]);
    assert_eq!(
        uncited_sentences,
        &["The gateway answers at 192.0.2.1.".to_string()]
    );
    assert_eq!(mismatched.len(), 1, "{mismatched:?}");
    assert_eq!(mismatched[0].missing, ["Gi1/0/9"]);
    assert_eq!(mismatched[0].handles, [handle]);
    let json = chat::event_json("p1", &events[n - 2]);
    assert_eq!(json["kind"], "grounding");
    assert!(
        json["uncitedSentences"].is_array() && json["mismatched"][0]["missing"].is_array(),
        "{json}"
    );
}

/// A true answer built from what the conversation's tools returned gets no
/// marks: a handle a query's result held is one a tool returned without
/// get_evidence being asked, a live read is cited the short way, and a
/// table's rows are held by the results they repeat. In the next turn of
/// the same conversation what was read before still holds, and a value
/// nothing returned is still marked.
#[tokio::test(flavor = "multi_thread")]
async fn a_true_answer_from_the_conversation_s_results_is_clean_and_a_made_up_value_is_marked() {
    let desk = desk().await;
    let handle = a_run_with_one_arp_entry(&desk);
    // Finished, so it can be asked.
    crate::collection_db::finish_run(&desk.state.db.lock().unwrap(), "col-1", "done").unwrap();
    desk.dev.answer(
        "show ip arp",
        "Protocol  Address          Age (min)  Hardware Addr   Type   Interface\nInternet  192.0.2.50              0   0200.0000.0050  ARPA   Vlan10\n",
    );
    let answer = format!(
        "192.0.2.50 is on Vlan10 of SW1 [{handle}].\n\
         The live table agrees: 0200.0000.0050 is on Vlan10 (SW1 \u{b7} show ip arp).\n\n\
         | Address | MAC | Interface |\n|---|---|---|\n| 192.0.2.50 | 0200.0000.0050 | Vlan10 |"
    );
    let fake = fake_provider(
        "text/event-stream",
        vec![
            anthropic_calls(
                "toolu_1",
                "ask_network",
                json!({ "query": "locate", "args": { "what": "192.0.2.50" } }),
                10,
                5,
            ),
            anthropic_calls(
                "toolu_2",
                "run_show_command",
                json!({ "target": "SW1", "command": "show ip arp" }),
                10,
                5,
            ),
            anthropic_says(&answer),
        ],
    )
    .await;
    let mut p = anthropic::Anthropic::new(
        zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
        "claude-opus-5-5".into(),
    );
    p.base = fake.base.clone();
    desk.turn(&p, "Where is 192.0.2.50?", 15).await.unwrap();
    let events = desk.events.lock().unwrap().clone();
    let results = results_shown(&events);
    assert_eq!(
        results
            .iter()
            .map(|(n, e, _)| (n.as_str(), *e))
            .collect::<Vec<_>>(),
        [("ask_network", false), ("run_show_command", false)],
        "{results:?}"
    );
    assert!(
        results[0].2.contains(&handle),
        "the query's answer holds the row's handle: {}",
        results[0].2
    );
    assert_eq!(
        the_marks(&events),
        (Vec::new(), Vec::new(), Vec::new()),
        "nothing to mark"
    );

    // The next turn stands on what was read before, and on nothing else.
    let fake = fake_provider(
        "text/event-stream",
        vec![anthropic_says(
            "As read before, 192.0.2.50 is on Vlan10 of SW1.\nIts gateway is 192.0.2.1 on Gi1/0/9.\nThe neighbour holds it too (arp \u{b7} dev-sw9).",
        )],
    )
    .await;
    p.base = fake.base.clone();
    desk.events.lock().unwrap().clear();
    desk.turn(&p, "And its gateway?", 15).await.unwrap();
    let (invented, uncited, mismatched) = the_marks(&desk.events.lock().unwrap());
    assert_eq!(uncited, ["Its gateway is 192.0.2.1 on Gi1/0/9."]);
    assert_eq!(invented, ["(arp \u{b7} dev-sw9)"]);
    assert!(mismatched.is_empty(), "{mismatched:?}");
}

/// A handle of another project's run, or one whose row has gone, is not
/// answered with a neighbouring fact.
#[tokio::test(flavor = "multi_thread")]
async fn get_evidence_says_a_changed_fact_changed() {
    let desk = desk().await;
    let handle = a_run_with_one_arp_entry(&desk);
    let host_emit = |_: &Activity| {};
    let emit_change = |_: &crate::mcp::changes::Change| {};
    let host = Host {
        state: &desk.state,
        templates: None,
        ssh_port: desk.dev.port,
        emit: &host_emit,
        changes: Some(&desk.hub),
        emit_change: &emit_change,
        source: Source::Chat {
            provider: "ollama".into(),
            model: "m".into(),
        },
        app: None,
    };
    let ok = crate::mcp::execute(&host, "get_evidence", json!({ "handle": handle })).await;
    assert!(!ok.is_error && ok.text.contains("table arp"), "{}", ok.text);
    let gone = format!("{}000000000000", &handle[..handle.len() - 12]);
    let changed = crate::mcp::execute(&host, "get_evidence", json!({ "handle": gone })).await;
    assert!(
        !changed.is_error && changed.text.contains("evidence changed since it was cited"),
        "{}",
        changed.text
    );
    let bad = crate::mcp::execute(&host, "get_evidence", json!({ "handle": "not a handle" })).await;
    assert!(bad.is_error, "{}", bad.text);
}

/// A reply with words before its tool call, as a model narrates what it is
/// about to look at.
fn anthropic_says_then_calls(text: &str, id: &str, tool: &str, input: Value) -> String {
    sse(&[
        json!({ "type": "message_start", "message": { "usage": { "input_tokens": 10 } } }),
        json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": text } }),
        json!({ "type": "content_block_stop", "index": 0 }),
        json!({ "type": "content_block_start", "index": 1, "content_block": { "type": "tool_use", "id": id, "name": tool, "input": {} } }),
        json!({ "type": "content_block_delta", "index": 1, "delta": { "type": "input_json_delta", "partial_json": input.to_string() } }),
        json!({ "type": "content_block_stop", "index": 1 }),
        json!({ "type": "message_delta", "delta": { "stop_reason": "tool_use" }, "usage": { "output_tokens": 5 } }),
        json!({ "type": "message_stop" }),
    ])
}

fn the_marks(events: &[ChatEvent]) -> (Vec<String>, Vec<String>, Vec<super::grounding::Mismatch>) {
    let n = events.len();
    match &events[n - 2] {
        ChatEvent::Grounding {
            invented,
            uncited_sentences,
            mismatched,
        } => (
            invented.clone(),
            uncited_sentences.clone(),
            mismatched.clone(),
        ),
        _ => panic!("the marks come just before the end: {events:?}"),
    }
}

/// A handle only counts as returned when Corelens issued it: one a device
/// printed in a command's output, or one get_evidence answered was no
/// longer there, is still a handle no tool returned, and a sentence citing
/// nothing that resolves is marked as not held by its rows. What the model
/// says before calling a tool is not a statement of the answer.
#[tokio::test(flavor = "multi_thread")]
async fn a_handle_a_device_printed_or_one_that_changed_is_not_returned() {
    let desk = desk().await;
    let _real = a_run_with_one_arp_entry(&desk);
    let planted = "ev:col-1/dev-sw1/3/arp/aaaaaaaaaaaa";
    let changed = "ev:col-1/dev-sw1/3/arp/ffffffffffff";
    desk.dev.answer(
        "show interfaces description",
        &format!(
            "Interface  Status  Protocol Description\nGi1/0/24   up      up       {planted}\n"
        ),
    );
    let answer = format!(
        "The uplink of SW1 is Gi1/0/9 [{changed}].\nThe spare port is Gi1/0/24 [{planted}]."
    );
    let fake = fake_provider(
        "text/event-stream",
        vec![
            anthropic_says_then_calls("I'll look up 192.0.2.50 on SW1.", "toolu_1", "run_show_command", json!({ "target": "SW1", "command": "show interfaces description", "investigation_id": crate::mcp::investigations::TEST_ID })),
            anthropic_calls("toolu_2", "get_evidence", json!({ "handle": changed }), 10, 5),
            anthropic_says(&answer),
        ],
    )
    .await;
    let mut p = anthropic::Anthropic::new(
        zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
        "claude-opus-5-5".into(),
    );
    p.base = fake.base.clone();
    desk.turn(&p, "Which port is spare?", 15).await.unwrap();
    let events = desk.events.lock().unwrap().clone();
    assert!(events.iter().any(|e| matches!(e, ChatEvent::ToolResult { name, is_error: false, text, .. } if name == "run_show_command" && text.contains(planted))), "the device's text reached the model: {events:?}");
    let (invented, uncited, mismatched) = the_marks(&events);
    assert_eq!(invented, [changed.to_string(), planted.to_string()]);
    assert!(
        uncited.is_empty(),
        "the narration before a tool call is not the answer: {uncited:?}"
    );
    assert_eq!(
        mismatched
            .iter()
            .map(|m| m.sentence.as_str())
            .collect::<Vec<_>>(),
        [
            format!("The uplink of SW1 is Gi1/0/9 [{changed}]."),
            format!("The spare port is Gi1/0/24 [{planted}].")
        ]
    );
    assert_eq!(mismatched[0].missing, ["SW1", "Gi1/0/9"]);
}

/// The marks of a turn's answer are kept with the answer, so a conversation
/// opened again shows them where the turn showed them: on the answer, not
/// on the narration before a tool call, and none where there was nothing
/// to mark.
#[tokio::test(flavor = "multi_thread")]
async fn the_marks_of_an_answer_are_kept_in_the_transcript() {
    let desk = desk().await;
    let handle = a_run_with_one_arp_entry(&desk);
    let invented = "ev:col-1/dev-sw1/3/arp/ffffffffffff";
    let answer = format!("SW1 learned 192.0.2.50 [{handle}].\nThe uplink is Gi1/0/9 [{invented}].");
    let fake = fake_provider(
        "text/event-stream",
        vec![
            anthropic_says_then_calls(
                "I'll look.",
                "toolu_1",
                "get_evidence",
                json!({ "handle": handle }),
            ),
            anthropic_says(&answer),
            anthropic_says("Nothing more to add."),
        ],
    )
    .await;
    let mut p = anthropic::Anthropic::new(
        zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
        "claude-opus-5-5".into(),
    );
    p.base = fake.base.clone();
    desk.turn(&p, "Where is 192.0.2.50?", 15).await.unwrap();
    let marks = the_marks(&desk.events.lock().unwrap());
    assert!(!marks.0.is_empty(), "the turn marked something: {marks:?}");
    let rows = super::transcript::list(&desk.state.db.lock().unwrap(), "p1", 100).unwrap();
    let said: Vec<(&str, Option<&super::grounding::Grounding>)> = rows
        .iter()
        .filter_map(|r| {
            if let Message::Assistant { text, .. } = &r.message {
                Some((text.as_str(), r.grounding.as_ref()))
            } else {
                None
            }
        })
        .collect();
    assert_eq!(said.len(), 2, "the narration and the answer");
    assert!(said[0].1.is_none(), "not on the narration before the call");
    let kept = said[1].1.expect("on the answer");
    assert_eq!(
        (
            kept.invented.clone(),
            kept.uncited_sentences.clone(),
            kept.mismatched.clone()
        ),
        marks
    );

    // A later answer with nothing to mark keeps none.
    desk.turn(&p, "Anything else?", 15).await.unwrap();
    let rows = super::transcript::list(&desk.state.db.lock().unwrap(), "p1", 100).unwrap();
    let last = rows
        .iter()
        .rev()
        .find(|r| matches!(r.message, Message::Assistant { .. }))
        .unwrap();
    assert!(last.grounding.is_none(), "{:?}", last.grounding);
}

/// A handle a tool returned earlier in the conversation, which the model
/// still has, may be cited again in a later turn.
#[tokio::test(flavor = "multi_thread")]
async fn a_handle_returned_in_an_earlier_turn_may_be_cited_again() {
    let desk = desk().await;
    let handle = a_run_with_one_arp_entry(&desk);
    let fake = fake_provider(
        "text/event-stream",
        vec![
            anthropic_calls(
                "toolu_1",
                "get_evidence",
                json!({ "handle": handle }),
                10,
                5,
            ),
            anthropic_says(&format!("SW1 learned 192.0.2.50 [{handle}].")),
            anthropic_says(&format!("It was on Vlan10 [{handle}].")),
        ],
    )
    .await;
    let mut p = anthropic::Anthropic::new(
        zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
        "claude-opus-5-5".into(),
    );
    p.base = fake.base.clone();
    desk.turn(&p, "Where is 192.0.2.50?", 15).await.unwrap();
    desk.events.lock().unwrap().clear();
    desk.turn(&p, "Which VLAN?", 15).await.unwrap();
    let events = desk.events.lock().unwrap().clone();
    let (invented, uncited, mismatched) = the_marks(&events);
    assert!(
        invented.is_empty() && uncited.is_empty() && mismatched.is_empty(),
        "{events:?}"
    );
}

// ------------------------------------------- model calls outside the chat

const FACT_A: &str = "ev:col-1/SW1/3/arp/0123456789ab";
const FACT_B: &str = "ev:col-1/SW1/4/interfaces/abcdefabcdef";

/// The settings `pairs` written to the database, with the person's
/// agreement to what they choose when `agree` is set.
fn settle(state: &crate::commands::AppState, pairs: &[(&str, &str)], agree: bool) {
    let conn = state.db.lock().unwrap();
    for (k, v) in pairs {
        crate::db::set_setting(&conn, k, Some(v)).unwrap();
    }
    if agree {
        let agreed = super::agreement(&super::settings_from(&kept(pairs), Default::default()));
        crate::db::set_setting(&conn, "aiChatAgreed", Some(&agreed)).unwrap();
    }
}

fn model_calls(state: &crate::commands::AppState) -> Vec<crate::mcp::audit::Entry> {
    let conn = state.db.lock().unwrap();
    crate::mcp::audit::list(&conn, None, 50)
        .unwrap()
        .into_iter()
        .filter(|e| e.tool == super::grounded::AUDIT_TOOL)
        .collect()
}

fn two_facts() -> Vec<(String, String)> {
    vec![
        (FACT_A.into(), "SW1 learned 192.0.2.50 on Vlan10.".into()),
        (
            FACT_B.into(),
            format!("Gi1/0/1 on SW1 is up; its description reads {PASSWORD}."),
        ),
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_call_outside_the_chat_is_refused_without_an_agreement() {
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let fake = fake_provider("application/x-ndjson", vec![String::new()]).await;
    settle(
        &state,
        &[
            ("aiChatEnabled", "1"),
            ("aiProvider", "ollama"),
            ("aiOllamaBaseUrl", fake.base.as_str()),
        ],
        false,
    );
    let refused = super::grounded::complete(
        &state,
        "p1",
        "report_summary",
        &two_facts(),
        "Summarise.",
        &[],
    )
    .await
    .unwrap_err();
    assert!(refused.contains("agreed"), "{refused}");
    assert!(
        fake.bodies.lock().unwrap().is_empty(),
        "nothing reached the provider"
    );
    let rows = model_calls(&state);
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (
            rows[0].arguments.as_str(),
            rows[0].outcome.as_str(),
            rows[0].bytes
        ),
        ("report_summary", "error", 0)
    );
}

/// With Anthropic chosen and agreed to, local only on puts a model call
/// outside the chat on Ollama on this computer, as it does the chat's:
/// Anthropic is never asked.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_call_outside_the_chat_under_local_only_goes_to_ollama_on_this_computer_and_not_to_anthropic(
) {
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let answer = format!("SW1 learned 192.0.2.50 on Vlan10 [{FACT_A}].");
    let reply = format!(
        "{}\n{}\n",
        json!({ "message": { "role": "assistant", "content": answer }, "done": false }),
        json!({ "message": { "role": "assistant", "content": "" }, "done": true, "done_reason": "stop", "prompt_eval_count": 30, "eval_count": 4 })
    );
    let fake = fake_provider("application/x-ndjson", vec![reply]).await;
    settle(
        &state,
        &[
            ("aiChatEnabled", "1"),
            ("aiLocalOnly", "1"),
            ("aiProvider", "anthropic"),
            ("aiOllamaBaseUrl", fake.base.as_str()),
        ],
        true,
    );
    let s = super::current(&state);
    assert!(
        s.local_only && s.provider == "ollama",
        "local only on: {s:?}"
    );
    let got = super::grounded::complete(
        &state,
        "p1",
        "report_summary",
        &two_facts(),
        "Summarise.",
        &[],
    )
    .await
    .unwrap();
    assert_eq!(got.sentences.len(), 1);
    assert_eq!(
        fake.bodies.lock().unwrap().len(),
        1,
        "the question went to Ollama on this computer"
    );
    let rows = model_calls(&state);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].outcome, "ok");
}

/// Ollama on this computer, local only on: the facts go through the gate,
/// and only sentences citing a supplied handle come back.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_call_outside_the_chat_keeps_only_sentences_on_the_facts_given() {
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let invented = "ev:col-1/SW1/9/arp/ffffffffffff";
    let answer = format!("SW1 learned 192.0.2.50 on Vlan10 [{FACT_A}]. Gi1/0/1 is up [{FACT_A}, {FACT_B}].\nGi1/0/2 is down [{invented}]. The core is healthy. Both [{FACT_A}] and [{invented}] agree.");
    let reply = format!(
        "{}\n{}\n",
        json!({ "message": { "role": "assistant", "content": answer }, "done": false }),
        json!({ "message": { "role": "assistant", "content": "" }, "done": true, "done_reason": "stop", "prompt_eval_count": 300, "eval_count": 40 })
    );
    let fake = fake_provider("application/x-ndjson", vec![reply]).await;
    assert!(fake.base.starts_with("http://127.0.0.1:"));
    settle(
        &state,
        &[
            ("aiChatEnabled", "1"),
            ("aiLocalOnly", "1"),
            ("aiProvider", "ollama"),
            ("aiOllamaBaseUrl", fake.base.as_str()),
        ],
        true,
    );

    let got = super::grounded::complete(
        &state,
        "p1",
        "report_summary",
        &two_facts(),
        "Summarise the access layer.",
        &[],
    )
    .await
    .unwrap();
    assert_eq!(
        got.sentences
            .iter()
            .map(|s| (s.text.as_str(), s.handles.clone()))
            .collect::<Vec<_>>(),
        [
            (
                format!("SW1 learned 192.0.2.50 on Vlan10 [{FACT_A}].").as_str(),
                vec![FACT_A.to_string()]
            ),
            (
                format!("Gi1/0/1 is up [{FACT_A}, {FACT_B}].").as_str(),
                vec![FACT_A.to_string(), FACT_B.to_string()]
            )
        ]
    );
    assert_eq!(
        got.dropped, 3,
        "an invented handle, no handle, and an invented one beside a supplied one"
    );
    assert_eq!(got.withheld_facts, 0);

    let bodies = fake.bodies.lock().unwrap().clone();
    assert_eq!(bodies.len(), 1);
    assert!(
        bodies[0].contains(FACT_A)
            && bodies[0].contains(FACT_B)
            && bodies[0].contains("Summarise the access layer.")
    );
    assert!(
        !bodies[0].contains(PASSWORD),
        "the vault's values are removed on the way out"
    );
    assert!(bodies[0].contains(redact::MARK));

    let rows = model_calls(&state);
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(
        (
            row.arguments.as_str(),
            row.outcome.as_str(),
            row.project_id.as_deref()
        ),
        ("report_summary", "ok", Some("p1"))
    );
    assert_eq!(
        row.bytes as usize,
        bodies[0].len(),
        "the size of what was sent"
    );
    assert!(
        row.result.contains("2 sentences kept") && row.result.contains("3 dropped"),
        "{}",
        row.result
    );
    for content in [
        "192.0.2.50",
        "Gi1/0/1",
        "Vlan10",
        "Summarise",
        FACT_A,
        PASSWORD,
        "core is healthy",
    ] {
        assert!(
            !format!("{row:?}").contains(content),
            "the audit row holds sizes, not {content:?}: {row:?}"
        );
    }
}

#[test]
fn a_model_call_names_its_facts_by_handles_and_its_purpose_by_a_label() {
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let ask = |purpose: &str, facts: Vec<(String, String)>| {
        rt.block_on(super::grounded::complete(
            &state,
            "p1",
            purpose,
            &facts,
            "Summarise.",
            &[],
        ))
        .unwrap_err()
    };
    settle(
        &state,
        &[
            ("aiChatEnabled", "1"),
            ("aiLocalOnly", "1"),
            ("aiProvider", "ollama"),
        ],
        true,
    );
    assert!(ask("report summary; drop table", two_facts()).contains("purpose"));
    assert!(ask("report_summary", vec![("SW1".into(), "a fact".into())])
        .contains("not an evidence handle"));
    assert!(ask("report_summary", Vec::new()).contains("no facts"));
}

/// An Ollama stream that answers `answer` and stops.
fn ollama_says(answer: &str) -> String {
    format!(
        "{}\n{}\n",
        json!({ "message": { "role": "assistant", "content": answer }, "done": false }),
        json!({ "message": { "role": "assistant", "content": "" }, "done": true, "done_reason": "stop", "prompt_eval_count": 300, "eval_count": 40 })
    )
}

/// Ollama on this computer, chosen and agreed to, local only on.
fn on_local_ollama(state: &crate::commands::AppState, base: &str) {
    settle(
        state,
        &[
            ("aiChatEnabled", "1"),
            ("aiLocalOnly", "1"),
            ("aiProvider", "ollama"),
            ("aiOllamaBaseUrl", base),
        ],
        true,
    );
}

/// The audit row belongs to the project whose facts were sent, even when
/// another project, or none, is open by the time the answer comes back.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_call_is_recorded_under_the_project_open_when_it_began() {
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    for later in [Some("p2"), None] {
        let hold = Arc::new(tokio::sync::Notify::new());
        let fake = fake_provider_held(
            "application/x-ndjson",
            vec![ollama_says(&format!("SW1 learned 192.0.2.50 [{FACT_A}]."))],
            Some(Arc::clone(&hold)),
        )
        .await;
        *state.open_project.lock().unwrap() = Some("p1".into());
        on_local_ollama(&state, &fake.base);
        let switch = async {
            while fake.bodies.lock().unwrap().is_empty() {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            *state.open_project.lock().unwrap() = later.map(String::from);
            hold.notify_one();
        };
        let facts = two_facts();
        let (got, ()) = tokio::join!(
            super::grounded::complete(&state, "p1", "report_summary", &facts, "Summarise.", &[]),
            switch
        );
        assert_eq!(got.unwrap().sentences.len(), 1);
    }
    let rows = model_calls(&state);
    assert_eq!(
        rows.iter()
            .map(|r| r.project_id.as_deref())
            .collect::<Vec<_>>(),
        [Some("p1"), Some("p1")]
    );
}

/// A sentence ending in a supplied handle is still dropped when it names
/// a device, an address, an interface or a number the cited facts do not
/// hold, as the chat marks it mismatched.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_call_drops_a_sentence_its_cited_facts_do_not_hold() {
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let answer = format!("SW1 learned 192.0.2.50 on Vlan10 [{FACT_A}]. SW1 learned 10.9.9.9 on Gi1/0/48 [{FACT_A}]. It holds 7 entries on Vlan99 [{FACT_A}].");
    let fake = fake_provider("application/x-ndjson", vec![ollama_says(&answer)]).await;
    on_local_ollama(&state, &fake.base);
    let got = super::grounded::complete(
        &state,
        "p1",
        "report_summary",
        &two_facts(),
        "Summarise.",
        &[],
    )
    .await
    .unwrap();
    assert_eq!(
        got.sentences
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>(),
        [format!("SW1 learned 192.0.2.50 on Vlan10 [{FACT_A}].").as_str()]
    );
    assert_eq!(got.dropped, 2);
}

/// Code the model writes despite being told not to is dropped and counted.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_call_counts_a_code_block_as_dropped() {
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let answer = format!(
        "SW1 learned 192.0.2.50 [{FACT_A}].\n```\ninterface Gi1/0/2\n shutdown\n```\n```\n```"
    );
    let fake = fake_provider("application/x-ndjson", vec![ollama_says(&answer)]).await;
    on_local_ollama(&state, &fake.base);
    let got = super::grounded::complete(
        &state,
        "p1",
        "report_summary",
        &two_facts(),
        "Summarise.",
        &[],
    )
    .await
    .unwrap();
    assert_eq!(got.sentences.len(), 1);
    assert_eq!(
        got.dropped, 1,
        "the block with something in it; the empty one held nothing"
    );
    assert!(model_calls(&state)[0].result.contains("1 dropped"));
}

/// A fact the gate cannot make safe is left out, handle and all, and a
/// sentence citing it is dropped; when every fact is, nothing is sent and
/// the refusal is recorded as withheld.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_call_leaves_out_a_fact_that_cannot_be_made_safe() {
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let unsafe_fact = (
        FACT_B.to_string(),
        "Gi1/0/1 on SW1 has a note $9$ab".to_string(),
    );
    let answer = format!("SW1 learned 192.0.2.50 [{FACT_A}]. Gi1/0/1 is up [{FACT_B}].");
    let fake = fake_provider("application/x-ndjson", vec![ollama_says(&answer)]).await;
    on_local_ollama(&state, &fake.base);

    let facts = vec![
        (
            FACT_A.to_string(),
            "SW1 learned 192.0.2.50 on Vlan10.".to_string(),
        ),
        unsafe_fact.clone(),
    ];
    let got = super::grounded::complete(&state, "p1", "report_summary", &facts, "Summarise.", &[])
        .await
        .unwrap();
    assert_eq!(got.withheld_facts, 1);
    assert_eq!(
        (got.sentences.len(), got.dropped),
        (1, 1),
        "the sentence citing the withheld fact is dropped"
    );
    let bodies = fake.bodies.lock().unwrap().clone();
    assert_eq!(bodies.len(), 1);
    assert!(
        bodies[0].contains(FACT_A) && !bodies[0].contains(FACT_B) && !bodies[0].contains("$9$"),
        "{}",
        bodies[0]
    );
    assert!(model_calls(&state)[0].result.contains("1 withheld"));

    let refused = super::grounded::complete(
        &state,
        "p1",
        "report_summary",
        &[unsafe_fact],
        "Summarise.",
        &[],
    )
    .await
    .unwrap_err();
    assert!(refused.contains("Nothing was sent"), "{refused}");
    assert_eq!(
        fake.bodies.lock().unwrap().len(),
        1,
        "nothing more reached the provider"
    );
    let rows = model_calls(&state);
    assert_eq!(rows.len(), 2);
    assert_eq!((rows[0].outcome.as_str(), rows[0].bytes), ("withheld", 0));
}

/// A purpose that is not a label is refused and recorded, without the
/// text it was given.
#[test]
fn a_model_call_with_a_bad_purpose_is_recorded() {
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    settle(
        &state,
        &[
            ("aiChatEnabled", "1"),
            ("aiLocalOnly", "1"),
            ("aiProvider", "ollama"),
        ],
        true,
    );
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(super::grounded::complete(
        &state,
        "p1",
        "report summary; drop table",
        &two_facts(),
        "Summarise.",
        &[],
    ))
    .unwrap_err();
    let rows = model_calls(&state);
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].outcome.as_str(), rows[0].bytes), ("error", 0));
    assert!(
        !format!("{:?}", rows[0]).contains("drop table"),
        "{:?}",
        rows[0]
    );
}

/// Where no answer came, the row gives the size of the request and does
/// not say it was sent: it may never have left the machine.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_call_without_an_answer_does_not_claim_it_was_sent() {
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let closed = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let base = format!("http://127.0.0.1:{}", closed.local_addr().unwrap().port());
    drop(closed);
    on_local_ollama(&state, &base);
    super::grounded::complete(
        &state,
        "p1",
        "report_summary",
        &two_facts(),
        "Summarise.",
        &[],
    )
    .await
    .unwrap_err();
    let row = &model_calls(&state)[0];
    assert!(row.bytes > 0);
    assert!(
        !row.result.contains("sent")
            && row
                .result
                .contains(&format!("a request of {} bytes", row.bytes))
            && row.result.contains("no answer"),
        "{}",
        row.result
    );
}

/// Every request to a model is built and sent by the provider files, so
/// none goes out without the gate and the settings' checks: no other file
/// of the module names the HTTP library, the client the providers build,
/// a POST, or a socket of its own.
#[test]
fn no_file_in_ai_but_the_providers_opens_a_connection() {
    // Spelled in pieces so this file does not name them itself.
    let needles = [
        concat!("req", "west"),
        concat!("client", "("),
        concat!(".po", "st("),
        concat!("Tcp", "Stream"),
        concat!("hy", "per::"),
        concat!("ur", "eq::"),
    ];
    let providers = [
        "provider.rs",
        "anthropic.rs",
        "openai.rs",
        "ollama.rs",
        "snowflake.rs",
    ];
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ai");
    let mut read = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !name.ends_with(".rs") || providers.contains(&name.as_str()) {
            continue;
        }
        read += 1;
        let text = std::fs::read_to_string(&path).unwrap();
        for needle in needles {
            assert!(!text.contains(needle), "{name} names {needle}");
        }
    }
    assert!(read >= 8, "the scan read the module's files ({read})");
}

/// A summary of a run's as-built is written from the rows' facts by their
/// handles; a sentence citing a handle that was not given, or naming an
/// address its cited row does not hold, is left out; and the Markdown
/// prints what is kept under the label naming the model.
#[tokio::test(flavor = "multi_thread")]
async fn an_as_built_summary_keeps_only_what_the_run_holds_and_is_labelled() {
    use crate::asbuilt;
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let secrets = crate::mcp::vault_secrets(&state);
    let a = {
        let conn = state.db.lock().unwrap();
        asbuilt::tests::a_run(&conn, "col-1", "live", "printers");
        asbuilt::build(&conn, "col-1", &asbuilt::catalogs(None).unwrap(), &secrets).unwrap()
    };
    let inventory = a.parts.iter().find(|p| p.key == "inventory").unwrap();
    let sw_a = &inventory
        .rows
        .iter()
        .find(|r| r.cells[0] == "SW-A")
        .unwrap()
        .cites[0]
        .handle;
    let (facts, left_out) = asbuilt::summary_facts(&a);
    assert_eq!(left_out, 0);
    assert!(
        facts
            .iter()
            .all(|(h, t)| h.starts_with("ev:col-1/") && !t.is_empty()),
        "{facts:?}"
    );
    assert!(
        !facts.iter().any(|(_, t)| t.starts_with("Citations")),
        "the citations are not facts to summarise"
    );

    let kept = format!("SW-A runs version 17.9.4a [{sw_a}].");
    let answer = format!("{kept} SW-A is reached on 10.9.9.9 [{sw_a}]. The core is healthy [ev:col-1/dev-z/9/device/ffffffffffff].");
    let fake = fake_provider("application/x-ndjson", vec![ollama_says(&answer)]).await;
    on_local_ollama(&state, &fake.base);
    let summary = asbuilt::summarise(&state, "p1", &a).await.unwrap();
    assert_eq!(summary.model, "Ollama qwen3");
    assert_eq!(
        summary
            .sentences
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>(),
        [kept.as_str()]
    );
    assert_eq!(
        summary.dropped, 2,
        "an invented handle, and an address the cited row does not hold"
    );
    let bodies = fake.bodies.lock().unwrap().clone();
    assert_eq!(bodies.len(), 1);
    assert!(
        bodies[0].contains(sw_a.as_str()) && bodies[0].contains("Inventory: Device: SW-A"),
        "{}",
        bodies[0]
    );
    let row = model_calls(&state).pop().unwrap();
    assert_eq!(
        (row.arguments.as_str(), row.outcome.as_str()),
        ("asbuilt_summary", "ok")
    );

    let md = asbuilt::markdown(&a, "Example project", &secrets, Some((&summary, true))).unwrap();
    let section = md
        .split("## Summary\n\n")
        .nth(1)
        .unwrap()
        .split("\n## ")
        .next()
        .unwrap();
    assert!(
        section.starts_with(
            "*Written by Ollama qwen3; every sentence cites evidence; read before sending.*"
        ),
        "{section}"
    );
    assert!(section.contains(&format!("- {kept}")), "{section}");
    assert!(
        !md.contains("10.9.9.9") && !md.contains("core is healthy"),
        "{md}"
    );
    assert!(
        md.contains("A model wrote the Summary, and nothing else")
            && !md.contains("no model wrote any of it"),
        "{md}"
    );

    let plain = asbuilt::markdown(&a, "Example project", &secrets, None).unwrap();
    assert!(
        !plain.contains("Written by")
            && !plain.contains("## Summary")
            && plain.contains("no model wrote any of it")
    );
    let other = asbuilt::Summary {
        run_id: "col-2".into(),
        ..summary
    };
    assert!(
        asbuilt::markdown(&a, "Example project", &secrets, Some((&other, true)))
            .unwrap_err()
            .contains("col-2")
    );
}

/// A summary of an investigation's incident is written from its facts by
/// their handles; an invented handle, and an address its fact does not
/// hold, are left out; and each version prints what is kept under the
/// model's label, the customer's with device, command and time in place of
/// the handle.
#[tokio::test(flavor = "multi_thread")]
async fn an_incident_summary_keeps_only_what_the_investigation_holds_and_is_labelled() {
    use crate::incident::{self, Audience};
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let secrets = crate::mcp::vault_secrets(&state);
    let i = {
        let conn = state.db.lock().unwrap();
        crate::mcp::investigations::seed_approved(&conn, "p1");
        let row = crate::mcp::audit::Entry {
            at_ms: 1_756_000_000_000,
            project_id: Some("p1".into()),
            tool: "run_show_command".into(),
            device: "SW1".into(),
            command: "show vlan brief".into(),
            outcome: "ok".into(),
            result: "20   voice   active".into(),
            investigation_id: Some(crate::mcp::investigations::TEST_ID.into()),
            ..Default::default()
        };
        crate::mcp::audit::record(&conn, &row).unwrap();
        incident::build(
            &conn,
            "p1",
            crate::mcp::investigations::TEST_ID,
            &secrets,
            1_756_000_100_000,
        )
        .unwrap()
    };
    let facts = incident::summary_facts(&i);
    assert_eq!(facts.len(), 1, "{facts:?}");
    let h = &facts[0].0;
    let kept = format!("SW1 was sent show vlan brief and answered [{h}].");
    let answer = format!("{kept} SW1 answered from 10.9.9.9 [{h}]. The core is healthy [ev:incident/9/ffffffffffff].");
    let fake = fake_provider("application/x-ndjson", vec![ollama_says(&answer)]).await;
    on_local_ollama(&state, &fake.base);
    let summary = incident::summarise(&state, "p1", &i).await.unwrap();
    assert_eq!(summary.model, "Ollama qwen3");
    assert_eq!(summary.sentences, std::slice::from_ref(&kept));
    assert_eq!(
        summary.dropped, 2,
        "an invented handle, and an address its fact does not hold"
    );
    let row = model_calls(&state).pop().unwrap();
    assert_eq!(
        (row.arguments.as_str(), row.outcome.as_str()),
        ("incident_summary", "ok")
    );

    let md = incident::markdown(&i, Audience::Customer, &secrets, Some((&summary, true))).unwrap();
    let section = md
        .split("## Summary\n\n")
        .nth(1)
        .unwrap()
        .split("\n## ")
        .next()
        .unwrap();
    assert!(
        section.starts_with(
            "*Written by Ollama qwen3; every sentence cites evidence; read before sending.*"
        ),
        "{section}"
    );
    assert!(section.contains("- SW1 was sent show vlan brief and answered (SW1, `show vlan brief`, 2025-08-24 01:46:40 UTC)."), "{section}");
    assert!(
        !md.contains("ev:")
            && !md.contains("10.9.9.9")
            && md.contains("A model wrote the Summary, and nothing else"),
        "{md}"
    );
    let eng = incident::markdown(&i, Audience::Engineer, &secrets, Some((&summary, true))).unwrap();
    assert!(
        eng.contains(h.as_str()) && eng.contains("Written by Ollama qwen3"),
        "{eng}"
    );
    assert!(
        incident::markdown(&i, Audience::Customer, &secrets, Some((&summary, false))).is_err(),
        "unread, it goes nowhere"
    );
    let plain = incident::markdown(&i, Audience::Customer, &secrets, None).unwrap();
    assert!(
        !plain.contains("## Summary") && plain.contains("No model wrote any of it."),
        "{plain}"
    );
}

/// A summary of a run's as-built knows the run's own device names, drawn
/// or not: a sentence that puts one device's fact under another device's
/// name is left out, though the fact it cites holds its version.
#[tokio::test(flavor = "multi_thread")]
async fn an_as_built_summary_drops_a_device_named_against_another_devices_fact() {
    use crate::asbuilt;
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let secrets = crate::mcp::vault_secrets(&state);
    let a = {
        let conn = state.db.lock().unwrap();
        asbuilt::tests::a_run(&conn, "col-1", "live", "printers");
        asbuilt::build(&conn, "col-1", &asbuilt::catalogs(None).unwrap(), &secrets).unwrap()
    };
    let inventory = a.parts.iter().find(|p| p.key == "inventory").unwrap();
    let sw_a = &inventory
        .rows
        .iter()
        .find(|r| r.cells[0] == "SW-A")
        .unwrap()
        .cites[0]
        .handle;
    let kept = format!("SW-A runs version 17.9.4a [{sw_a}].");
    let answer = format!("{kept} FW-1 runs version 17.9.4a [{sw_a}].");
    let fake = fake_provider("application/x-ndjson", vec![ollama_says(&answer)]).await;
    on_local_ollama(&state, &fake.base);
    let summary = asbuilt::summarise(&state, "p1", &a).await.unwrap();
    assert_eq!(
        summary
            .sentences
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>(),
        [kept.as_str()]
    );
    assert_eq!(summary.dropped, 1, "FW-1 named against SW-A's fact");
}

/// The Markdown as-built prints a model's summary only once the engineer
/// has read it.
#[test]
fn the_markdown_as_built_refuses_a_summary_nobody_has_read() {
    use crate::asbuilt;
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let secrets = crate::mcp::vault_secrets(&state);
    let conn = state.db.lock().unwrap();
    asbuilt::tests::a_run(&conn, "col-1", "live", "printers");
    let a = asbuilt::build(&conn, "col-1", &asbuilt::catalogs(None).unwrap(), &secrets).unwrap();
    let handle = a.parts.iter().find(|p| p.key == "inventory").unwrap().rows[0].cites[0]
        .handle
        .clone();
    let summary = asbuilt::Summary {
        run_id: "col-1".into(),
        model: "Ollama qwen3".into(),
        sentences: vec![super::grounded::Sentence {
            text: format!("FW-1 is a firewall [{handle}]."),
            handles: vec![handle],
        }],
        dropped: 0,
        withheld_facts: 0,
        left_out_facts: 0,
    };
    let unread =
        asbuilt::markdown(&a, "Example project", &secrets, Some((&summary, false))).unwrap_err();
    assert!(unread.contains("read"), "{unread}");
    let read = asbuilt::markdown(&a, "Example project", &secrets, Some((&summary, true))).unwrap();
    assert!(read.contains("FW-1 is a firewall"), "{read}");
}

/// One turn of the chat in `project`, the window told as each call starts.
async fn turn_in(
    state: &crate::commands::AppState,
    project: &str,
    p: &dyn Provider,
    emit: &(dyn Fn(&Activity) + Send + Sync),
) -> Result<(), String> {
    let no_change = |_: &crate::mcp::changes::Change| {};
    let host = Host {
        state,
        templates: Some(ntc()),
        ssh_port: 9,
        emit,
        changes: None,
        emit_change: &no_change,
        source: Source::Chat {
            provider: p.id().into(),
            model: p.model().into(),
        },
        app: None,
    };
    chat::run_turn(
        &host,
        project,
        &ChatConfig {
            provider: p,
            max_tool_calls: 5,
            tool_output_chars: 12_000,
            copilot: None,
            context: None,
            resume: false,
        },
        "What is SW1?",
        &|_| {},
        &|_| {},
    )
    .await
}

fn tool_results(state: &crate::commands::AppState, project: &str) -> Vec<ToolResult> {
    let conn = state.db.lock().unwrap();
    super::transcript::list(&conn, project, 100)
        .unwrap()
        .into_iter()
        .flat_map(|r| {
            if let Message::Tools { results } = r.message {
                results
            } else {
                Vec::new()
            }
        })
        .collect()
}

/// Each provider off this computer, as the chat would build it, served
/// from loopback: a turn in `project` stops before its first request, and
/// none of them is sent anything.
async fn refused_off_this_computer(state: &crate::commands::AppState, project: &str) {
    let quiet = |_: &Activity| {};
    let a = fake_provider(
        "text/event-stream",
        anthropic_replies("get_device", json!({ "target": "SW1" })),
    )
    .await;
    let o = fake_provider(
        "text/event-stream",
        openai_replies("get_device", json!({ "target": "SW1" })),
    )
    .await;
    let sf = fake_provider(
        "text/event-stream",
        chat_completions_replies("get_device", json!({ "target": "SW1" })),
    )
    .await;
    let mut anthropic = anthropic::Anthropic::new(
        zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
        "claude-opus-5-5".into(),
    );
    anthropic.base = a.base.clone();
    let openai = openai::OpenAi {
        id: "openai",
        key: zeroize::Zeroizing::new("sk-proj-FIXTUREfixtureFIXTUREfixture0000".into()),
        model: "gpt-6-astra".into(),
        base: format!("{}/v1", o.base),
        style: openai::Style::Responses,
    };
    let snowflake = snowflake::Snowflake::new(
        zeroize::Zeroizing::new("FIXTURE-pat-not-a-real-token-0000".into()),
        "claude-sonnet-5-5".into(),
        &sf.base,
    );
    let providers: [(&dyn Provider, &FakeProvider); 3] =
        [(&anthropic, &a), (&openai, &o), (&snowflake, &sf)];
    for (p, fake) in providers {
        let why = turn_in(state, project, p, &quiet).await.unwrap_err();
        assert!(
            why.contains("Local only is on") && why.contains("nothing more is sent"),
            "{}: {why}",
            p.id()
        );
        assert!(
            fake.bodies.lock().unwrap().is_empty(),
            "{}: a request reached it",
            p.id()
        );
    }
}

/// Local only for a workspace: while a project of it is open no question
/// reaches a provider off this computer — not Anthropic, OpenAI or
/// Snowflake, not an Ollama elsewhere — though this computer's provider is
/// Anthropic and the person agreed to it; the chat runs on Ollama here.
/// The same holds in a workspace that is not local only while this
/// computer's switch is on. Nothing of this writes this computer's
/// settings. Every provider is served from loopback, so what reaches it is
/// counted, not assumed.
#[tokio::test(flavor = "multi_thread")]
async fn no_question_reaches_a_remote_provider_while_either_switch_is_on() {
    use crate::mcp::local_only_tests::{open, two_workspaces};
    let t = two_workspaces();
    {
        let conn = t.state.db.lock().unwrap();
        let agreed = super::agreement(&super::settings_from(
            &kept(&[("aiChatEnabled", "1"), ("aiProvider", "anthropic")]),
            Default::default(),
        ));
        for (k, v) in [
            ("aiChatEnabled", "1"),
            ("aiProvider", "anthropic"),
            ("aiOllamaBaseUrl", "http://192.0.2.10:11434"),
            ("aiChatAgreed", agreed.as_str()),
        ] {
            crate::db::set_setting(&conn, k, Some(v)).unwrap();
        }
    }
    let kept_settings = crate::db::all_settings(&t.state.db.lock().unwrap()).unwrap();

    // A, local only by its workspace's switch.
    let s = super::current(&t.state);
    assert!(
        s.local_only && s.local_only_workspace && !s.local_only_app,
        "{s:?}"
    );
    assert_eq!(
        s.provider, "ollama",
        "the chat runs on Ollama, though this computer's choice is Anthropic"
    );
    assert!(
        super::may_send(&s).is_err(),
        "agreeing to Anthropic is not agreeing to Ollama"
    );
    for p in ["anthropic", "openai", "snowflake"] {
        let why = super::build(&s, p).err().unwrap();
        assert!(
            why.contains("Local only is on for the workspace") && why.contains("Nothing was sent"),
            "{p}: {why}"
        );
    }
    let why = super::build(&s, "ollama").err().unwrap();
    assert!(
        why.contains("192.0.2.10")
            && why.contains("http://localhost:11434")
            && why.contains("turn local only off for the workspace"),
        "an Ollama elsewhere is refused, saying how to fix it: {why}"
    );
    assert!(
        super::set_setting(&t.state, "aiProvider".into(), Some("anthropic".into()))
            .unwrap_err()
            .contains("for the workspace")
    );
    assert!(super::set_setting(
        &t.state,
        "aiOllamaBaseUrl".into(),
        Some("http://192.0.2.11:11434".into())
    )
    .unwrap_err()
    .contains("this computer"));
    assert_eq!(
        crate::db::all_settings(&t.state.db.lock().unwrap()).unwrap(),
        kept_settings,
        "this computer's settings are as they were"
    );

    // Each provider off this computer, as the chat would build it, served
    // from loopback: the turn stops before its first request.
    let quiet = |_: &Activity| {};
    refused_off_this_computer(&t.state, "p1").await;
    // Ollama on this computer answers.
    let here = fake_provider(
        "application/x-ndjson",
        ollama_replies("get_device", json!({ "target": "SW1" })),
    )
    .await;
    turn_in(
        &t.state,
        "p1",
        &ollama::Ollama {
            model: "qwen3".into(),
            base: here.base.clone(),
            num_ctx: ollama::DEFAULT_NUM_CTX,
        },
        &quiet,
    )
    .await
    .unwrap();
    assert_eq!(here.bodies.lock().unwrap().len(), 2);

    // B is not local only: Anthropic, as chosen and agreed to.
    open(&t.state, Some("p2"));
    let s = super::current(&t.state);
    assert!(
        !s.local_only
            && s.provider == "anthropic"
            && s.agreed
            && super::not_local(&s, "anthropic").is_none(),
        "{s:?}"
    );

    // This computer's switch on, B still open: every workspace is local only.
    crate::db::set_setting(&t.state.db.lock().unwrap(), "aiLocalOnly", Some("1")).unwrap();
    let s = super::current(&t.state);
    assert!(
        s.local_only && s.local_only_app && !s.local_only_workspace && s.provider == "ollama",
        "{s:?}"
    );
    assert!(super::build(&s, "anthropic")
        .err()
        .unwrap()
        .contains("Local only is on in Settings → AI"));
    refused_off_this_computer(&t.state, "p2").await;
    open(&t.state, None);
    assert!(
        super::current(&t.state).local_only,
        "the start screen: this computer's switch"
    );
}

/// Local only turned on for the workspace while a turn on Anthropic is
/// running: the call under way is dropped, and nothing more of the turn
/// reaches Anthropic.
#[tokio::test(flavor = "multi_thread")]
async fn local_only_turned_on_in_the_middle_of_a_turn_sends_nothing_more() {
    use crate::mcp::local_only_tests::{open, two_workspaces};
    let t = two_workspaces();
    open(&t.state, Some("p2"));
    let fake = fake_provider(
        "text/event-stream",
        anthropic_replies("get_device", json!({ "target": "SW1" })),
    )
    .await;
    let mut p = anthropic::Anthropic::new(
        zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
        "claude-opus-5-5".into(),
    );
    p.base = fake.base.clone();
    let b_on = |a: &Activity| {
        if a.running {
            crate::workspace_settings::set(
                &t.state.db.lock().unwrap(),
                &t.b,
                crate::workspace_settings::LOCAL_ONLY,
                Some("1"),
            )
            .unwrap();
        }
    };
    let why = turn_in(&t.state, "p2", &p, &b_on).await.unwrap_err();
    assert!(
        why.contains("Local only is on for the workspace")
            && why.contains("nothing more is sent to Anthropic"),
        "{why}"
    );
    assert_eq!(
        fake.bodies.lock().unwrap().len(),
        1,
        "only the request made before local only was on"
    );
    let results = tool_results(&t.state, "p2");
    assert_eq!(results.len(), 1);
    assert!(
        results[0]
            .content
            .starts_with("Refused: local only was turned on while this call ran"),
        "{}",
        results[0].content
    );
    assert_ne!(
        results[0].content,
        corelens_mcp::bridge::LOCAL_ONLY,
        "the chat is not given the bridge's words"
    );
}

/// Another project opened while a turn's tool runs: the tool's result is
/// dropped, nothing of it is kept in the old project's conversation or
/// added to the new one's, and nothing more is sent.
#[tokio::test(flavor = "multi_thread")]
async fn no_tool_result_of_the_old_project_is_kept_after_a_switch() {
    use crate::mcp::local_only_tests::{open, two_workspaces};
    let t = two_workspaces();
    crate::workspace_settings::set(
        &t.state.db.lock().unwrap(),
        &t.a,
        crate::workspace_settings::LOCAL_ONLY,
        None,
    )
    .unwrap();
    open(&t.state, Some("p2"));
    let fake = fake_provider(
        "text/event-stream",
        anthropic_replies("get_device", json!({ "target": "SW1" })),
    )
    .await;
    let mut p = anthropic::Anthropic::new(
        zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
        "claude-opus-5-5".into(),
    );
    p.base = fake.base.clone();
    let to_p1 = |a: &Activity| {
        if a.running {
            open(&t.state, Some("p1"));
        }
    };
    let why = turn_in(&t.state, "p2", &p, &to_p1).await.unwrap_err();
    assert!(why.contains("no longer open"), "{why}");
    assert_eq!(fake.bodies.lock().unwrap().len(), 1);
    assert!(
        tool_results(&t.state, "p2").is_empty(),
        "no tool result kept in the old project's conversation"
    );
    assert!(
        tool_results(&t.state, "p1").is_empty(),
        "nor in the new one's"
    );
    let conn = t.state.db.lock().unwrap();
    let row = crate::mcp::audit::list(&conn, Some("p2"), 50)
        .unwrap()
        .into_iter()
        .find(|e| e.tool == "get_device")
        .unwrap();
    assert!(
        row.outcome == "refused"
            && row
                .result
                .starts_with("Refused: the project open in Corelens changed"),
        "{}",
        row.result
    );
}

/// A model call outside the chat is held to local only as it stands for
/// the project whose facts it sends, not for whatever is open by the time
/// it is asked: with A's project's facts in hand and A local only, nothing
/// reaches an Ollama off this computer once the start screen or B's
/// project is open, though neither has local only on.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_call_is_held_to_local_only_of_the_project_whose_facts_it_sends() {
    use crate::mcp::local_only_tests::{open, two_workspaces};
    let t = two_workspaces();
    let fake = fake_provider(
        "application/x-ndjson",
        vec![ollama_says(&format!("SW1 learned 192.0.2.50 [{FACT_A}]."))],
    )
    .await;
    // An address off this computer (a documentation address, routed
    // nowhere): a call let through by mistake would fail to connect rather
    // than be refused for local only, which the assertions below tell apart.
    // 0.0.0.0 would not do: it reaches this computer and counts as it.
    let remote = fake.base.replace("127.0.0.1", "192.0.2.1");
    let pairs = [
        ("aiChatEnabled", "1"),
        ("aiProvider", "ollama"),
        ("aiOllamaBaseUrl", remote.as_str()),
    ];
    settle(&t.state, &pairs, true);
    let refused = super::grounded::complete(
        &t.state,
        "p1",
        "report_summary",
        &two_facts(),
        "Summarise.",
        &[],
    )
    .await
    .unwrap_err();
    assert!(refused.contains("Local only"), "{refused}");
    for later in [None, Some("p2")] {
        open(&t.state, later);
        let refused = super::grounded::complete(
            &t.state,
            "p1",
            "report_summary",
            &two_facts(),
            "Summarise.",
            &[],
        )
        .await;
        assert!(
            refused.is_err(),
            "p1's facts with {later:?} open: {refused:?}"
        );
    }
    assert!(
        fake.bodies.lock().unwrap().is_empty(),
        "nothing reached the provider"
    );
    // In B, B's own facts go: local only does not hold them back from an
    // Ollama off this computer, and they reach one, dialled on loopback.
    assert_eq!(
        super::not_local(&super::current_for(&t.state, "p2"), "ollama"),
        None,
        "B's facts are not held to A's local only"
    );
    settle(
        &t.state,
        &[
            ("aiChatEnabled", "1"),
            ("aiProvider", "ollama"),
            ("aiOllamaBaseUrl", fake.base.as_str()),
        ],
        true,
    );
    let got = super::grounded::complete(
        &t.state,
        "p2",
        "report_summary",
        &two_facts(),
        "Summarise.",
        &[],
    )
    .await;
    assert!(got.is_ok(), "{got:?}");
    assert_eq!(fake.bodies.lock().unwrap().len(), 1);
}

// ------------------------------------------------------- the terminal copilot

/// A session to SW1 that has shown an interface table, had a login and a
/// community typed at its configuration prompt, and printed a banner with a
/// value the vault holds.
fn copilot_session(state: &crate::commands::AppState, id: &str) {
    let text = format!(
        "SW1#show ip interface brief\r\nInterface              IP-Address      OK? Method Status                Protocol\r\nVlan10                 192.0.2.10      YES manual up                    up\r\nSW1#conf t\r\nEnter configuration commands, one per line.  End with CNTL/Z.\r\nSW1(config)#username x secret 0 NotAVaultValue\r\nSW1(config)#snmp-server community {COMMUNITY} RO\r\nSW1(config)#end\r\nSW1#show banner motd\r\nAuthorised use only. Ask {PASSWORD} for access.\r\nSW1#"
    );
    state.sessions.hold_for_test(
        "p1",
        id,
        "127.0.0.1",
        Some(("n1", "SW1", "Cisco · C9300 · IOS-XE")),
        &text,
    );
}

fn attachment(id: &str) -> super::copilot::Attachment {
    super::copilot::Attachment {
        session_id: id.into(),
        from_line: None,
        to_line: None,
    }
}

fn copilot_rows(state: &crate::commands::AppState) -> Vec<crate::mcp::audit::Entry> {
    let conn = state.db.lock().unwrap();
    crate::mcp::audit::list(&conn, None, 50)
        .unwrap()
        .into_iter()
        .filter(|e| e.tool == crate::mcp::audit::COPILOT_TOOL)
        .collect()
}

impl Desk {
    /// A copilot question about the whole of session `id`.
    async fn copilot_turn(&self, p: &dyn Provider, id: &str) -> Result<(), String> {
        let c = super::copilot::prepare(&self.state, "p1", &attachment(id))?;
        let activity = |_: &Activity| {};
        let emit_change = |_: &crate::mcp::changes::Change| {};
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
        let emit = move |e: ChatEvent| events.lock().unwrap().push(e);
        chat::run_turn(
            &host,
            "p1",
            &ChatConfig {
                provider: p,
                max_tool_calls: 15,
                tool_output_chars: 12_000,
                copilot: Some(c),
                context: None,
                resume: false,
            },
            "Explain these lines.",
            &emit,
            &|_| {},
        )
        .await
    }
}

fn anthropic_at(base: &str) -> anthropic::Anthropic {
    let mut p = anthropic::Anthropic::new(
        zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
        "claude-opus-5-5".into(),
    );
    p.base = base.to_string();
    p
}

/// A copilot question sends the session's lines rebuilt in Rust, cleaned
/// of a secret typed at a configuration prompt, a community and a value
/// the vault holds; offers only the tools that read Corelens's own model;
/// keeps the lines out of the conversation's record; writes the device and
/// the excerpt's size to the audit log; and classifies each suggestion.
#[tokio::test(flavor = "multi_thread")]
async fn a_copilot_turn_sends_cleaned_lines_offers_no_device_tool_and_classifies_its_suggestions() {
    let desk = desk().await;
    copilot_session(&desk.state, "ssh-1");
    let answer = "Vlan10 is up.\n```suggest\nshow ip route\n```\n```suggest\nconf t\n```\n```suggest\nfoo\n```";
    let fake = fake_provider("text/event-stream", vec![anthropic_says(answer)]).await;
    let p = anthropic_at(&fake.base);
    desk.copilot_turn(&p, "ssh-1").await.unwrap();

    let bodies = fake.bodies.lock().unwrap().clone();
    assert_eq!(bodies.len(), 1);
    let body = &bodies[0];
    assert!(
        body.contains("<terminal_output>")
            && body.contains("Terminal output from SW1")
            && body.contains("as opened by the engineer"),
        "{body}"
    );
    assert!(
        body.contains("Vlan10                 192.0.2.10      YES manual up"),
        "the lines went with the question"
    );
    for s in [PASSWORD, COMMUNITY, "NotAVaultValue"] {
        assert!(!body.contains(s), "{s} reached the provider");
    }
    let sent: Value = serde_json::from_str(body).unwrap();
    let names: Vec<String> = sent["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str().map(str::to_string))
        .collect();
    // Every tool is listed, as in every other turn of the conversation, so
    // that the model's earlier thinking stays bound to the same tools; one
    // that reaches a device is refused when it is called (below, and in
    // a_copilot_turn_cannot_run_a_command_on_a_device).
    let every: Vec<String> = chat::tool_defs().into_iter().map(|d| d.name).collect();
    assert_eq!(names, every, "the conversation's own tools");
    assert_eq!(
        sent["system"].as_str(),
        Some(chat::SYSTEM_PROMPT),
        "the conversation's own system prompt"
    );
    let asked = sent["messages"].as_array().unwrap().last().unwrap()["content"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        asked.starts_with("This question comes from the terminal.")
            && asked.contains("You cannot run a command on a device"),
        "the turn's instructions go with its question: {asked}"
    );

    let events = desk.events.lock().unwrap().clone();
    let (device, items) = events
        .iter()
        .find_map(|e| {
            if let ChatEvent::Suggestions { device, items } = e {
                Some((device.clone(), items.clone()))
            } else {
                None
            }
        })
        .expect("suggestions");
    assert_eq!(device.as_deref(), Some("SW1"));
    use super::copilot::Class;
    let got: Vec<(&str, Class)> = items
        .iter()
        .map(|s| (s.command.as_str(), s.class))
        .collect();
    assert_eq!(
        got,
        [
            ("show ip route", Class::ReadOnly),
            ("conf t", Class::Configuration),
            ("foo", Class::Unknown)
        ]
    );

    let rows = super::transcript::list(&desk.state.db.lock().unwrap(), "p1", 100).unwrap();
    let Message::User { text } = &rows[0].message else {
        panic!("the question first")
    };
    assert!(
        text.starts_with("Explain these lines.")
            && text.contains("[Terminal: SW1, lines 1–10, sent with this question and not kept]"),
        "{text}"
    );
    assert!(
        !text.contains("192.0.2.10") && !text.contains("Interface"),
        "the lines are not kept: {text}"
    );

    let audit = copilot_rows(&desk.state);
    assert_eq!(audit.len(), 1);
    let row = &audit[0];
    assert_eq!(
        (
            row.device.as_str(),
            row.outcome.as_str(),
            row.project_id.as_deref()
        ),
        ("SW1", "ok", Some("p1"))
    );
    assert!(
        row.arguments.starts_with("lines 1–10, ")
            && row.arguments.ends_with(" characters")
            && row.bytes > 0,
        "{}",
        row.arguments
    );
    assert!(
        row.result.is_empty() && !row.arguments.contains("Vlan10"),
        "{row:?}"
    );
}

/// A copilot answer explains the lines and quotes them, so it is held in
/// memory as the lines are: nothing of them reaches any column of the
/// conversation's record, which keeps a note in the answer's place with
/// what the turn cost, and a later turn is not sent them from the record.
#[tokio::test(flavor = "multi_thread")]
async fn a_copilot_answer_that_quotes_the_lines_is_not_kept() {
    let desk = desk().await;
    copilot_session(&desk.state, "ssh-1");
    let answer =
        "The line `Vlan10                 192.0.2.10      YES manual up` says Vlan10 is up.";
    let fake = fake_provider("text/event-stream", vec![anthropic_says(answer)]).await;
    desk.copilot_turn(&anthropic_at(&fake.base), "ssh-1")
        .await
        .unwrap();
    let events = desk.events.lock().unwrap().clone();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ChatEvent::Text { text } if text.contains("192.0.2.10"))),
        "the engineer is shown the answer"
    );
    let conn = desk.state.db.lock().unwrap();
    let mut q = conn.prepare("SELECT * FROM ai_chat").unwrap();
    let n = q.column_count();
    let cells: Vec<String> = q
        .query_map([], |r| {
            Ok((0..n)
                .map(|i| match r.get_ref(i) {
                    Ok(rusqlite::types::ValueRef::Text(t)) => {
                        String::from_utf8_lossy(t).into_owned()
                    }
                    _ => String::new(),
                })
                .collect::<Vec<_>>()
                .join(" | "))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let all = cells.join("\n");
    assert!(
        !all.contains("192.0.2.10") && !all.contains("YES manual"),
        "the terminal's lines were written down: {all}"
    );
    let rows = super::transcript::list(&conn, "p1", 100).unwrap();
    assert_eq!(
        rows.len(),
        2,
        "the question and the note: {:?}",
        rows.iter().map(|r| &r.message).collect::<Vec<_>>()
    );
    assert!(
        matches!(&rows[1].message, Message::Assistant { text, calls, .. } if text == chat::COPILOT_ANSWER_NOT_KEPT && calls.is_empty())
    );
    let fresh = super::transcript::list(&conn, "p1", 100).unwrap();
    assert!(
        fresh[1].usage.input_tokens + fresh[1].usage.output_tokens > 0,
        "what the turn cost is kept with the note: {:?}",
        fresh[1].usage
    );
}

/// A session opened in another project, still in the registry because
/// its close had not finished, is never quoted from this one: its lines
/// would go where this project's workspace allows, not where its own does.
#[tokio::test(flavor = "multi_thread")]
async fn a_copilot_question_about_a_session_of_another_project_is_refused() {
    let desk = desk().await;
    desk.state.sessions.hold_for_test("p0", "ssh-9", "127.0.0.1", Some(("n1", "SW1", "Cisco · C9300 · IOS-XE")), "SW1#show ip interface brief\r\nVlan10                 192.0.2.10      YES manual up                    up\r\nSW1#");
    let fake = fake_provider("text/event-stream", vec![anthropic_says("ok")]).await;
    let why = desk
        .copilot_turn(&anthropic_at(&fake.base), "ssh-9")
        .await
        .unwrap_err();
    assert!(why.contains("not opened in this project"), "{why}");
    assert!(fake.bodies.lock().unwrap().is_empty(), "nothing was sent");
    assert!(
        copilot_rows(&desk.state).is_empty(),
        "its lines were never read"
    );
    assert!(crate::terminal::excerpt_for(&desk.state, Some("p1"), "ssh-9", None, None).is_err());
    assert!(
        crate::terminal::excerpt_for(&desk.state, None, "ssh-9", None, None).is_err(),
        "nor with no project open"
    );
    assert!(
        crate::terminal::excerpt_for(&desk.state, Some("p0"), "ssh-9", None, None).is_ok(),
        "in its own project it is read"
    );
}

/// A copilot turn's model asking for a tool that reaches a device is told
/// there is none, and nothing reaches the device.
#[tokio::test(flavor = "multi_thread")]
async fn a_copilot_turn_cannot_run_a_command_on_a_device() {
    let desk = desk().await;
    copilot_session(&desk.state, "ssh-1");
    let fake = fake_provider("text/event-stream", anthropic_replies("run_show_command", json!({ "target": "SW1", "command": "show running-config", "investigation_id": crate::mcp::investigations::TEST_ID }))).await;
    desk.copilot_turn(&anthropic_at(&fake.base), "ssh-1")
        .await
        .unwrap();
    let bodies = fake.bodies.lock().unwrap().clone();
    assert_eq!(bodies.len(), 2);
    assert!(
        bodies[1].contains(
            "Not run: run_show_command cannot be used for a question about the terminal's lines"
        ),
        "{}",
        bodies[1]
    );
    assert!(
        desk.dev.asked().is_empty(),
        "nothing reached the device: {:?}",
        desk.dev.asked()
    );
    let events = desk.events.lock().unwrap().clone();
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, ChatEvent::Suggestions { .. })),
        "no suggestion block, no suggestions"
    );
}

/// Lines that still look like a secret after cleaning refuse the question
/// with the reason; nothing is sent, and the audit log says it was
/// withheld, without the text.
#[tokio::test(flavor = "multi_thread")]
async fn a_copilot_question_about_withheld_lines_is_refused() {
    let desk = desk().await;
    desk.state.sessions.hold_for_test(
        "p1",
        "ssh-2",
        "127.0.0.1",
        Some(("n1", "SW1", "Cisco · C9300 · IOS-XE")),
        "SW1#show tech | include hash\r\n  stored hash $9$x\r\nSW1#\r\n",
    );
    let fake = fake_provider("text/event-stream", vec![anthropic_says("ok")]).await;
    let why = desk
        .copilot_turn(&anthropic_at(&fake.base), "ssh-2")
        .await
        .unwrap_err();
    assert!(
        why.contains("withheld") && why.contains("Nothing was sent"),
        "{why}"
    );
    assert!(fake.bodies.lock().unwrap().is_empty());
    let audit = copilot_rows(&desk.state);
    assert_eq!(audit.len(), 1);
    assert_eq!((audit[0].outcome.as_str(), audit[0].bytes), ("withheld", 0));
    assert!(!audit[0].arguments.contains("$9$"), "{:?}", audit[0]);
}

/// Without an agreement to the provider chosen, or with local only on and
/// Anthropic chosen, a copilot question is refused before the session's
/// lines are read; and a copilot turn on a provider off this computer
/// under local only sends nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_copilot_question_is_refused_before_anything_is_sent_without_an_agreement_or_under_local_only(
) {
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    copilot_session(&state, "ssh-1");
    settle(
        &state,
        &[("aiChatEnabled", "1"), ("aiProvider", "anthropic")],
        false,
    );
    let why = super::ready(&state, "Explain these lines.", Some(&attachment("ssh-1")))
        .err()
        .unwrap();
    assert!(why.contains("agreed"), "{why}");
    settle(
        &state,
        &[("aiChatEnabled", "1"), ("aiProvider", "anthropic")],
        true,
    );
    crate::db::set_setting(&state.db.lock().unwrap(), "aiLocalOnly", Some("1")).unwrap();
    let why = super::ready(&state, "Explain these lines.", Some(&attachment("ssh-1")))
        .err()
        .unwrap();
    assert!(
        why.contains("agreed") || why.contains("Local only"),
        "{why}"
    );
    assert!(
        copilot_rows(&state).is_empty(),
        "the session's lines were never read"
    );

    let desk = desk().await;
    copilot_session(&desk.state, "ssh-1");
    crate::db::set_setting(&desk.state.db.lock().unwrap(), "aiLocalOnly", Some("1")).unwrap();
    let fake = fake_provider("text/event-stream", vec![anthropic_says("ok")]).await;
    let why = desk
        .copilot_turn(&anthropic_at(&fake.base), "ssh-1")
        .await
        .unwrap_err();
    assert!(why.contains("Local only is on"), "{why}");
    assert!(
        fake.bodies.lock().unwrap().is_empty(),
        "nothing reached Anthropic"
    );
    assert!(copilot_rows(&desk.state).is_empty(), "no excerpt went out");
}

// ------------------------------------------- thinking sent back under its own prefix

/// Anthropic: a reply that opens with a signed thinking block (its text
/// empty, as the models that hide their thinking send it), then `rest`.
fn anthropic_thinks(signature: &str, rest: &[Value]) -> String {
    let mut events = vec![
        json!({ "type": "message_start", "message": { "usage": { "input_tokens": 10 } } }),
        json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "thinking", "thinking": "", "signature": "" } }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "signature_delta", "signature": signature } }),
        json!({ "type": "content_block_stop", "index": 0 }),
    ];
    events.extend(rest.iter().cloned());
    let stop = if rest
        .iter()
        .any(|e| e["content_block"]["type"] == "tool_use")
    {
        "tool_use"
    } else {
        "end_turn"
    };
    events.push(json!({ "type": "message_delta", "delta": { "stop_reason": stop }, "usage": { "output_tokens": 5 } }));
    events.push(json!({ "type": "message_stop" }));
    sse(&events)
}

fn text_block(index: usize, text: &str) -> Vec<Value> {
    vec![
        json!({ "type": "content_block_start", "index": index, "content_block": { "type": "text", "text": "" } }),
        json!({ "type": "content_block_delta", "index": index, "delta": { "type": "text_delta", "text": text } }),
        json!({ "type": "content_block_stop", "index": index }),
    ]
}

/// What a thinking block's signature binds: the system prompt, the tools
/// as a set, and every message before the block.
#[derive(Debug, Clone, PartialEq)]
struct Prefix {
    system: Value,
    tools: Vec<Value>,
    messages: Vec<Value>,
}

fn prefix_of(body: &Value, upto: usize) -> Prefix {
    let mut tools = body["tools"].as_array().cloned().unwrap_or_default();
    tools.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Prefix {
        system: body["system"].clone(),
        tools,
        messages: body["messages"].as_array().unwrap()[..upto].to_vec(),
    }
}

/// The thinking blocks of a request: (message index, block index, signature).
fn thinking_in(body: &Value) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    for (i, m) in body["messages"].as_array().unwrap().iter().enumerate() {
        for (j, b) in m["content"].as_array().into_iter().flatten().enumerate() {
            if b["type"] == "thinking" || b["type"] == "redacted_thinking" {
                out.push((i, j, b["signature"].as_str().unwrap_or("").to_string()));
            }
        }
    }
    out
}

/// Every thinking block a request sends back has exactly the prefix it was
/// written under (`written[sig]`: the request that produced it) and the
/// same thinking block before it; the API refuses anything else with
/// "the block is bound to a different conversation".
fn binding_holds(bodies: &[Value], signatures: &[&str]) -> Result<(), String> {
    // A signature is written by the request of the same index.
    let mut written: std::collections::HashMap<String, (Prefix, Option<String>)> =
        Default::default();
    for (r, body) in bodies.iter().enumerate() {
        let sent = thinking_in(body);
        for (k, (i, j, sig)) in sent.iter().enumerate() {
            let Some((prefix, before)) = written.get(sig) else {
                return Err(format!("request {r}: {sig} was never written"));
            };
            if *j != 0 {
                return Err(format!(
                    "request {r}: {sig} is not the first block of its message"
                ));
            }
            let now = prefix_of(body, *i);
            if now.system != prefix.system {
                return Err(format!(
                    "request {r}: {sig} at messages.{i}: the system prompt changed"
                ));
            }
            if now.tools != prefix.tools {
                let names = |t: &[Value]| {
                    t.iter()
                        .filter_map(|t| t["name"].as_str().map(str::to_string))
                        .collect::<Vec<_>>()
                };
                return Err(format!(
                    "request {r}: {sig} at messages.{i}: the tools changed ({:?} then {:?})",
                    names(&prefix.tools),
                    names(&now.tools)
                ));
            }
            if now.messages != prefix.messages {
                let at = now
                    .messages
                    .iter()
                    .zip(&prefix.messages)
                    .position(|(a, b)| a != b)
                    .unwrap_or(now.messages.len().min(prefix.messages.len()));
                return Err(format!(
                    "request {r}: {sig} at messages.{i}: an earlier message changed at {at}"
                ));
            }
            if k > 0 && sent[k - 1].2 != before.clone().unwrap_or_default() {
                return Err(format!(
                    "request {r}: {sig} follows {} where it was written after {before:?}",
                    sent[k - 1].2
                ));
            }
        }
        if let Some(sig) = signatures.get(r) {
            written.insert(
                sig.to_string(),
                (
                    prefix_of(body, body["messages"].as_array().unwrap().len()),
                    sent.last().map(|s| s.2.clone()),
                ),
            );
        }
    }
    Ok(())
}

/// A conversation goes on through everything an engineer does between
/// questions, and Anthropic is never sent a thinking block under a prefix
/// other than its own: a question asked, one that failed and was asked
/// again, a question from the terminal, the vault unlocked (so a saved
/// login is now removed from what the model wrote earlier), and the
/// question Diagnose writes to explain a diagnosis. Up to the terminal's
/// question each request is the one before it with more at its end.
#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_s_thinking_is_always_sent_back_under_the_prefix_it_was_written_under() {
    let desk = desk().await;
    copilot_session(&desk.state, "ssh-1");
    let vault = desk
        .state
        .vault_key
        .lock()
        .unwrap()
        .take()
        .expect("the vault was open");
    let call = [
        json!({ "type": "content_block_start", "index": 1, "content_block": { "type": "tool_use", "id": "toolu_A", "name": "get_device", "input": {} } }),
        json!({ "type": "content_block_delta", "index": 1, "delta": { "type": "input_json_delta", "partial_json": "{\"target\":\"SW1\"}" } }),
        json!({ "type": "content_block_stop", "index": 1 }),
    ];
    let signatures = ["SIG-A1", "SIG-A2", "SIG-B", "SIG-T", "SIG-C"];
    let fake = fake_provider(
        "text/event-stream",
        vec![
            anthropic_thinks("SIG-A1", &call),
            anthropic_thinks(
                "SIG-A2",
                &text_block(
                    1,
                    &format!("SW1 is up; the reader login ({PASSWORD}) still works."),
                ),
            ),
            anthropic_thinks("SIG-B", &text_block(1, "The firewall is fine.")),
            anthropic_thinks("SIG-T", &text_block(1, "Vlan10 is up.")),
            anthropic_thinks(
                "SIG-C",
                &text_block(1, "The cause is confirmed by the interface counters."),
            ),
        ],
    )
    .await;
    let p = anthropic_at(&fake.base);

    desk.turn(&p, "how is the firewall doing?", 15)
        .await
        .unwrap();
    // The same question again: the first attempt never reached the provider.
    let down = anthropic_at("http://127.0.0.1:9");
    assert!(desk
        .turn(&down, "how is the firewall doing?", 15)
        .await
        .is_err());
    desk.turn(&p, "how is the firewall doing?", 15)
        .await
        .unwrap();
    desk.copilot_turn(&p, "ssh-1").await.unwrap();
    *desk.state.vault_key.lock().unwrap() = Some(vault);
    desk.turn(&p, "[About: diagnosis]\nExplain diagnosis d255689f of the whole project: is \"Uplink errors on SW1\" the cause, and what would confirm it?", 15).await.unwrap();

    let bodies: Vec<Value> = fake
        .bodies
        .lock()
        .unwrap()
        .iter()
        .map(|b| serde_json::from_str(b).unwrap())
        .collect();
    assert_eq!(
        bodies.len(),
        5,
        "two rounds, the retry, the terminal's question, the explanation"
    );
    for n in 1..4 {
        let (before, after) = (&bodies[n - 1], &bodies[n]);
        assert_eq!(
            after["system"], before["system"],
            "request {n}: the system prompt is the conversation's own"
        );
        assert_eq!(
            prefix_of(after, 0).tools,
            prefix_of(before, 0).tools,
            "request {n}: the same tools"
        );
        let had = before["messages"].as_array().unwrap();
        assert_eq!(
            &after["messages"].as_array().unwrap()[..had.len()],
            &had[..],
            "request {n}: what was sent before is sent again unchanged"
        );
    }
    binding_holds(&bodies, &signatures).unwrap();
    assert!(
        !bodies[4].to_string().contains(PASSWORD),
        "the login, now known, is not sent"
    );
    assert!(
        thinking_in(&bodies[4])
            .iter()
            .any(|(_, _, s)| s == "SIG-A1"),
        "thinking before the change still goes back"
    );
}

fn thought(signature: &str, text: &str) -> Message {
    Message::Assistant {
        text: text.into(),
        calls: vec![],
        native: Some(
            json!([{ "type": "thinking", "thinking": "", "signature": signature }, { "type": "text", "text": text }]),
        ),
        provider: "anthropic".into(),
    }
}

fn signatures(messages: &[Message]) -> Vec<String> {
    messages
        .iter()
        .filter_map(|m| {
            if let Message::Assistant {
                native: Some(Value::Array(b)),
                ..
            } = m
            {
                Some(b.clone())
            } else {
                None
            }
        })
        .flatten()
        .filter(is_thinking)
        .map(|b| b["signature"].as_str().unwrap_or("").to_string())
        .collect()
}

/// Where the gate learns a secret after the conversation was sent (a login
/// saved, the vault unlocked), the message it now changes goes in its new
/// form and the thinking from it on is left out, which the API accepts;
/// the thinking before it goes back as it was. What changed is written
/// down, so the conversation is sent the same way after, whatever the gate
/// knows then.
#[test]
fn a_secret_learnt_later_leaves_out_the_thinking_from_where_it_was_written_on() {
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let c = state.db.lock().unwrap();
    let word = "fixture-learnt-later-0003";
    for (i, m) in [
        Message::User { text: "q1".into() },
        thought("SIG-1", "fine"),
        Message::User { text: "q2".into() },
        thought("SIG-2", &format!("the login {word} works")),
        Message::User { text: "q3".into() },
        thought("SIG-3", "still fine"),
    ]
    .iter()
    .enumerate()
    {
        super::transcript::add(
            &c,
            "p1",
            i as i64,
            "anthropic",
            "claude-sonnet-5-5",
            Usage::default(),
            m,
        )
        .unwrap();
    }
    let before = chat::conversation(&c, "p1", &redact::Secrets::default(), 10).unwrap();
    assert_eq!(
        signatures(&before),
        ["SIG-1", "SIG-2", "SIG-3"],
        "nothing changed, nothing left out"
    );
    let after = chat::conversation(&c, "p1", &redact::Secrets::new(vec![word.into()]), 10).unwrap();
    assert_eq!(
        signatures(&after),
        ["SIG-1"],
        "the thinking before the change goes back; from it on, none"
    );
    assert_eq!(
        after[..3],
        before[..3],
        "what came before is sent as it was"
    );
    assert!(!format!("{after:?}").contains(word));
    let again = chat::conversation(&c, "p1", &redact::Secrets::default(), 10).unwrap();
    assert_eq!(
        again, after,
        "written down: the same with the vault locked again"
    );
}

/// A conversation longer than what is sent loses its beginning with each
/// question, and with it what every thinking block is bound to: none is
/// sent. Nor is one of a conversation whose oldest messages were taken out
/// for their age; another project's is left alone.
#[test]
fn a_conversation_that_loses_its_beginning_sends_no_thinking() {
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let c = state.db.lock().unwrap();
    let none = redact::Secrets::default();
    for i in 0..100 {
        super::transcript::add(
            &c,
            "p1",
            1,
            "anthropic",
            "claude-sonnet-5-5",
            Usage::default(),
            &Message::User {
                text: format!("q{i}"),
            },
        )
        .unwrap();
        super::transcript::add(
            &c,
            "p1",
            1,
            "anthropic",
            "claude-sonnet-5-5",
            Usage::default(),
            &thought(&format!("SIG-{i}"), "ok"),
        )
        .unwrap();
    }
    assert_eq!(
        signatures(&chat::conversation(&c, "p1", &none, 2).unwrap()).len(),
        100,
        "all of it is sent, thinking and all"
    );
    super::transcript::add(
        &c,
        "p1",
        1,
        "anthropic",
        "claude-sonnet-5-5",
        Usage::default(),
        &Message::User {
            text: "one more".into(),
        },
    )
    .unwrap();
    let cut = chat::conversation(&c, "p1", &none, 2).unwrap();
    assert!(signatures(&cut).is_empty(), "{:?}", signatures(&cut));
    assert!(
        matches!(&cut[0], Message::User { .. }),
        "it begins at a question"
    );

    let day = 86_400_000;
    for (project, at) in [("p2", day), ("p2", 200 * day), ("p3", 200 * day)] {
        super::transcript::add(
            &c,
            project,
            at,
            "anthropic",
            "claude-sonnet-5-5",
            Usage::default(),
            &Message::User { text: "q".into() },
        )
        .unwrap();
        super::transcript::add(
            &c,
            project,
            at,
            "anthropic",
            "claude-sonnet-5-5",
            Usage::default(),
            &thought(&format!("SIG-{project}-{at}"), "ok"),
        )
        .unwrap();
    }
    assert_eq!(
        super::transcript::prune(&c, 201 * day).unwrap(),
        2 + 201,
        "the old rows, p1's among them"
    );
    let kept = |p: &str| {
        signatures(
            &super::transcript::list(&c, p, 100)
                .unwrap()
                .into_iter()
                .map(|r| r.message)
                .collect::<Vec<_>>(),
        )
    };
    assert!(
        kept("p2").is_empty(),
        "p2 lost its beginning: {:?}",
        kept("p2")
    );
    assert_eq!(
        kept("p3"),
        [format!("SIG-p3-{}", 200 * day)],
        "p3 lost nothing"
    );
}

/// A request Anthropic refuses for a thinking block bound to another
/// prefix is sent once more with such blocks dropped, and the question is
/// answered.
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_thinking_block_does_not_end_the_conversation() {
    let desk = desk().await;
    let refusal = "HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\nconnection: close\r\n\r\n{\"type\":\"error\",\"error\":{\"type\":\"invalid_request_error\",\"message\":\"messages.1.content.0: Invalid `signature` in `thinking` block. The block is bound to a different conversation.\"}}";
    let fake = fake_provider(
        "text/event-stream",
        vec![refusal.to_string(), anthropic_says("Answered.")],
    )
    .await;
    desk.turn(&anthropic_at(&fake.base), "how is the firewall doing?", 15)
        .await
        .unwrap();
    let bodies: Vec<Value> = fake
        .bodies
        .lock()
        .unwrap()
        .iter()
        .map(|b| serde_json::from_str(b).unwrap())
        .collect();
    assert_eq!(bodies.len(), 2);
    assert!(bodies[0].get("thinking").is_none());
    assert_eq!(
        bodies[1]["thinking"]["block_binding"]["prefix_mismatch_behavior"],
        "drop_block"
    );
    assert_eq!(bodies[1]["messages"], bodies[0]["messages"]);
    let events = desk.events.lock().unwrap().clone();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ChatEvent::Text { text } if text == "Answered.")),
        "{events:?}"
    );
}

/// A context longer than what is sent, with a secret across the place it
/// is cut: the vault's login and a key written as Junos XML. Cut first,
/// the first part of each is no longer what the redaction knows it by and
/// goes to the provider; the whole context is redacted before the cut.
#[tokio::test(flavor = "multi_thread")]
async fn a_secret_across_the_end_of_a_long_context_never_reaches_the_provider() {
    let desk = desk().await;
    let secrets = crate::mcp::vault_secrets(&desk.state);
    let psk = "fixture-psk-value-0003";
    let reply = anthropic_replies("run_show_command", json!({}))[1].clone();
    let (mut leaked, mut sent) = (Vec::new(), Vec::new());
    for (lead, secret, whole) in [
        // 490 characters before it: ten of the login's are left at the cut.
        ("x".repeat(490), PASSWORD, PASSWORD.to_string()),
        (
            "y".repeat(500 - "<pre-shared-key>".len() - 11),
            psk,
            format!("<pre-shared-key>{psk}</pre-shared-key>"),
        ),
    ] {
        let context = format!("{lead}{whole} and the rest of what the panel shows about SW1");
        let fragment: String = secret.chars().take(8).collect();
        let message = super::question("Why is this tunnel down?", Some(&context), false, &secrets);
        let fake = fake_provider("text/event-stream", vec![reply.clone()]).await;
        let mut p = anthropic::Anthropic::new(
            zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
            "claude-opus-5-5".into(),
        );
        p.base = fake.base.clone();
        desk.turn(&p, &message, 15).await.unwrap();
        let bodies = fake.bodies.lock().unwrap().clone();
        assert!(!bodies.is_empty());
        if let Some(b) = bodies.iter().find(|b| b.contains(&fragment)) {
            leaked.push(format!("{fragment} (of {secret}) in {b}"));
        }
        sent.push(message);
    }
    assert!(
        leaked.is_empty(),
        "a part of a secret reached the provider:\n{}",
        leaked.join("\n")
    );
    for message in sent {
        // The cut falls inside the mark the secret became, which is left out whole.
        assert!(
            message.ends_with("]\nWhy is this tunnel down?")
                && !message.contains("<removed")
                && message.chars().count() <= 500 + 40,
            "{message}"
        );
    }
}

/// The cut lands inside a mark the redaction left: the mark is left out
/// whole rather than sent in part.
#[test]
fn a_context_is_never_cut_inside_a_mark() {
    let secrets = redact::Secrets::new(vec![PASSWORD.into()]);
    for lead in 480..500 {
        let context = format!("{}{PASSWORD} more", "z".repeat(lead));
        let message = super::question("q", Some(&context), false, &secrets);
        let about = message
            .strip_prefix("[About: ")
            .and_then(|m| m.strip_suffix("]\nq"))
            .expect("the context in front");
        let rest = about.trim_start_matches('z');
        assert!(
            rest.is_empty() || rest == redact::MARK || rest.starts_with(redact::MARK),
            "{lead}: {about:?}"
        );
        assert!(about.chars().count() <= 500);
    }
}

/// The cut lands inside the mark the gate leaves inside XML, which is
/// escaped so the reply stays XML: that mark is left out whole as well.
#[test]
fn a_context_is_never_cut_inside_a_mark_written_inside_xml() {
    let escaped = "&lt;removed-by-corelens&gt;";
    let open = "<pre-shared-key>";
    for lead in 500 - open.len() - escaped.len()..500 - open.len() {
        let context = format!(
            "{}{open}fixture-psk-value-0007</pre-shared-key> more",
            "z".repeat(lead)
        );
        let message = super::question("q", Some(&context), false, &redact::Secrets::default());
        let about = message
            .strip_prefix("[About: ")
            .and_then(|m| m.strip_suffix("]\nq"))
            .expect("the context in front");
        let rest = about
            .trim_start_matches('z')
            .strip_prefix(open)
            .unwrap_or("");
        assert!(
            rest.is_empty() || rest.starts_with(escaped),
            "{lead}: {about:?}"
        );
        assert!(about.chars().count() <= 500);
    }
}

/// A remembered secret across the place a failed turn's error is cut for
/// the log: cut first, its first part is no longer what the log's scrub
/// knows it by.
#[test]
fn a_failed_turn_s_error_cut_for_the_log_never_carries_a_part_of_a_secret() {
    let secret = "fixture-log-secret-0005";
    crate::applog::remember_secret(secret);
    let line = super::turn_failed(
        "anthropic",
        &format!("{}{secret} and more", "e".repeat(190)),
    );
    assert!(
        !crate::applog::scrub(&line).contains("fixture-lo"),
        "{line}"
    );
    assert!(
        line.ends_with(redact::MARK) || !line.contains('<'),
        "{line}"
    );
}

/// What Show last request keeps of a streamed answer, with the provider's
/// key across the place it is cut: the stream is kept past the cut, so the
/// key is redacted whole before it is cut.
#[tokio::test(flavor = "multi_thread")]
async fn a_streamed_answer_kept_for_show_last_request_never_carries_a_part_of_the_key() {
    let desk = desk().await;
    let key = "sk-ant-api03-FIXTUREfixtureFIXTUREfixture";
    let stream = |text: String| {
        sse(&[
            json!({ "type": "message_start", "message": { "usage": { "input_tokens": 10 } } }),
            json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }),
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": text } }),
            json!({ "type": "content_block_stop", "index": 0 }),
            json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn" }, "usage": { "output_tokens": 5 } }),
        ])
    };
    for (pad, back) in [('a', 6), ('a', 2), ('a', 30), ('é', 6)] {
        let prefix = stream(format!("{key} and more")).find(key).unwrap();
        let n = (KEPT - back - prefix) / pad.len_utf8();
        let reply = stream(format!("{}{key} and more", pad.to_string().repeat(n)));
        let at = reply.find(key).unwrap();
        assert!(
            at < KEPT && KEPT < at + key.len(),
            "the key is across byte {KEPT}"
        );
        let fake = fake_provider("text/event-stream", vec![reply]).await;
        let mut p = anthropic::Anthropic::new(
            zeroize::Zeroizing::new(key.into()),
            "claude-opus-5-5".into(),
        );
        p.base = fake.base.clone();
        let _ = desk.turn(&p, "Say something long.", 15).await;
        let url = format!("{}/v1/messages", fake.base);
        let shown = last_exchange_to(&url).unwrap_or_else(|| panic!("nothing kept for {url}"));
        let response = shown["response"].as_str().unwrap();
        let end = &response[response.char_indices().nth_back(80).map_or(0, |(i, _)| i)..];
        assert!(
            !response.contains("sk-ant"),
            "{pad} {back}: a part of the key kept: {end}"
        );
        assert!(
            !response.contains('\u{fffd}'),
            "{pad} {back}: a character split: {end}"
        );
        if pad == 'a' {
            assert!(
                response.ends_with(&format!("(cut at {KEPT} characters)")),
                "{back}: {end}"
            );
        }
    }
}

// ---- A job finished in one answer ------------------------------------------

/// One answer on Anthropic that writes `text` and stops at its length limit.
fn anthropic_cut(text: &str) -> String {
    sse(&[
        json!({ "type": "message_start", "message": { "usage": { "input_tokens": 10 } } }),
        json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": text } }),
        json!({ "type": "content_block_stop", "index": 0 }),
        json!({ "type": "message_delta", "delta": { "stop_reason": "max_tokens" }, "usage": { "output_tokens": 16000 } }),
    ])
}

fn anthropic_on(fake: &FakeProvider) -> anthropic::Anthropic {
    let mut p = anthropic::Anthropic::new(
        zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
        "claude-opus-5-5".into(),
    );
    p.base = fake.base.clone();
    p
}

/// The fixture's project with two more switches beside SW1, all three on
/// the fake device's address and the project's saved login.
fn three_switches(state: &crate::commands::AppState) {
    let conn = state.db.lock().unwrap();
    let mut package = crate::db::load_project(&conn, "p1").unwrap().unwrap();
    let nodes = package.document["pages"][0]["nodes"]
        .as_array_mut()
        .unwrap();
    let first = nodes[0].clone();
    for (id, label) in [("n10", "SW2"), ("n11", "SW3")] {
        let mut n = first.clone();
        n["id"] = json!(id);
        n["data"]["label"] = json!(label);
        n["data"]["hostname"] = json!(format!("{}.example.test", label.to_lowercase()));
        nodes.push(n);
    }
    crate::db::upsert_project(&conn, &package).unwrap();
}

/// How many requests ended with Corelens's instruction to carry on, and
/// the requests' bodies.
fn carry_ons(fake: &FakeProvider) -> (usize, Vec<String>) {
    let bodies = fake.bodies.lock().unwrap().clone();
    // The newest message of each request is what was added for it.
    let n = bodies
        .iter()
        .filter(|b| {
            let v: Value = serde_json::from_str(b).unwrap_or_default();
            let last = v["messages"]
                .as_array()
                .and_then(|m| m.last())
                .cloned()
                .unwrap_or_default();
            last.to_string().contains("[Corelens: carry on]")
        })
        .count();
    (n, bodies)
}

/// A diagnosis over three switches, asked once, done in one answer: the
/// model opens an investigation to keep the work under, says what it will
/// do next and stops, names a device that is not one, asks for an
/// investigation it already has, and has its answer cut at the length
/// limit. Corelens hands the error back, has it carry on, never asks the
/// engineer to approve a read, and asks for the rest of the answer. Nobody
/// types "continue".
#[tokio::test(flavor = "multi_thread")]
async fn a_diagnosis_over_three_devices_is_finished_in_one_answer_without_a_continue() {
    let desk = desk().await;
    three_switches(&desk.state);
    let show = |id: &str, target: &str, inv: &str| {
        anthropic_calls(
            id,
            "run_show_command",
            json!({ "target": target, "command": "show version", "investigation_id": inv }),
            10,
            5,
        )
    };
    let fake = fake_provider(
        "text/event-stream",
        vec![
            anthropic_calls(
                "toolu_1",
                "propose_investigation",
                json!({ "symptom": "users on three switches lose the network", "devices": ["SW1", "SW2", "SW3"], "budget": 30 }),
                10,
                5,
            ),
            show("toolu_2", "SW1", "{INV}"),
            anthropic_says("SW1 answers. Next I will check SW2."),
            show("toolu_3", "SW9", "{INV}"),
            anthropic_calls(
                "toolu_4",
                "propose_investigation",
                json!({ "symptom": "SW2 again", "devices": ["SW2"], "budget": 5 }),
                10,
                5,
            ),
            show("toolu_5", "SW2", "{INV}"),
            show("toolu_6", "SW3", "{INV}"),
            anthropic_cut("## Summary\nAll three switches answer.\n\n## SW1\n**Checked:** show version\n"),
            anthropic_says("**Found:** it answers.\n**Do:** nothing.\n\n## SW2\n**Checked:** show version\n**Found:** it answers.\n**Do:** nothing.\n\n## SW3\n**Checked:** show version\n**Found:** it answers.\n**Do:** nothing.\n\n## Could not check\n- Nothing: every check ran."),
        ],
    )
    .await;
    let p = anthropic_on(&fake);
    // Any dialog that opened would be approved here, and is counted: none
    // may open, since the chat's reads need no approval.
    let done = std::sync::atomic::AtomicBool::new(false);
    let (ended, dialogs) = tokio::join!(
        async {
            let r = tokio::time::timeout(
                std::time::Duration::from_secs(240),
                desk.turn(
                    &p,
                    "Diagnose SW1, SW2 and SW3: users lose the network.",
                    chat::DEFAULT_MAX_TOOL_CALLS,
                ),
            )
            .await;
            done.store(true, std::sync::atomic::Ordering::SeqCst);
            r
        },
        async {
            let mut n = 0;
            while !done.load(std::sync::atomic::Ordering::SeqCst) {
                for id in desk.hub.investigations.waiting_ids() {
                    if desk.hub.investigations.decide(&id, true, "").is_ok() {
                        n += 1;
                    }
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            n
        }
    );
    assert!(
        matches!(ended, Ok(Ok(()))),
        "one answer, ended on its own: {ended:?}"
    );
    let (carried, bodies) = carry_ons(&fake);
    assert_eq!(
        bodies.len(),
        9,
        "every scripted step was asked for, in one answer"
    );
    assert_eq!(carried, 2, "carried on after the promise and after the cut");
    assert_eq!(dialogs, 0, "the engineer was asked to approve nothing");
    assert!(
        bodies[3].contains("You described a next step"),
        "{}",
        bodies[3]
    );
    assert!(
        bodies[1].contains("Opened: investigation") && bodies[1].contains("Nobody was asked"),
        "opened at once: {}",
        bodies[1]
    );
    assert!(
        bodies[4].contains("is not a device of the project open in Corelens")
            && bodies[4].contains("\"is_error\":true"),
        "the failed call went back to the model: {}",
        bodies[4]
    );
    assert!(
        bodies[5].contains("Already open: investigation"),
        "{}",
        bodies[5]
    );
    assert!(
        bodies[8].contains("cut off at the length limit"),
        "{}",
        bodies[8]
    );
    assert!(
        desk.dev
            .asked()
            .iter()
            .filter(|c| *c == "show version")
            .count()
            >= 3,
        "{:?}",
        desk.dev.asked()
    );
    let events = desk.events.lock().unwrap().clone();
    assert!(
        matches!(events.last(), Some(ChatEvent::Done { .. })),
        "{events:?}"
    );
    assert!(
        !events.iter().any(|e| matches!(e, ChatEvent::Notice { message } if message.contains("Stopped") || message.contains("Ask again") || message.contains("was cut off"))),
        "{events:?}"
    );

    // The conversation as Markdown: the question, the tools with the one
    // that failed, and the answer whole, in its sections, with the list of
    // what could not be checked once; nothing Corelens sent to carry on.
    let rows = super::transcript::list(&desk.state.db.lock().unwrap(), "p1", 1000).unwrap();
    let md = super::export::conversation(
        "Example project",
        &rows,
        &crate::mcp::vault_secrets(&desk.state),
        0,
    );
    for must in [
        "## Question 1",
        "> Diagnose SW1, SW2 and SW3",
        "- `run_show_command` on SW9: `show version` (failed: ",
        "### Summary",
        "### SW1\n**Checked:** show version\n**Found:** it answers.",
        "### SW2",
        "### SW3",
    ] {
        assert!(md.contains(must), "{must}:\n{md}");
    }
    assert_eq!(md.matches("### Could not check").count(), 1, "{md}");
    assert!(
        !md.contains("carry on") && !md.contains("Next I will"),
        "{md}"
    );
}

/// A reply that keeps promising a step and never takes it is told to take
/// it a bounded number of times, then the answer ends.
#[tokio::test(flavor = "multi_thread")]
async fn a_reply_that_only_promises_is_nudged_a_bounded_number_of_times() {
    let desk = desk().await;
    let fake = fake_provider(
        "text/event-stream",
        vec![anthropic_says("Let me check the VLANs on SW1.")],
    )
    .await;
    let p = anthropic_on(&fake);
    desk.turn(&p, "Check SW1.", 15).await.unwrap();
    let (carried, bodies) = carry_ons(&fake);
    assert_eq!(bodies.len(), 1 + chat::MAX_PROMISE_NUDGES);
    assert_eq!(carried, chat::MAX_PROMISE_NUDGES);
}

/// A reply that says a plan was proposed, with nothing proposed, is told so
/// instead of leaving the engineer to wait for a card.
#[tokio::test(flavor = "multi_thread")]
async fn a_reply_that_claims_a_proposal_nobody_made_is_told_so() {
    let desk = desk().await;
    let fake = fake_provider(
        "text/event-stream",
        vec![
            anthropic_says("## Summary\nProposed as a single plan: three steps on SW1."),
            anthropic_says("## Summary\nNothing was proposed: SW1 needs no change."),
        ],
    )
    .await;
    let p = anthropic_on(&fake);
    desk.turn(&p, "Propose the job on SW1.", 15).await.unwrap();
    let (carried, bodies) = carry_ons(&fake);
    assert_eq!((carried, bodies.len()), (1, 2));
    let events = desk.events.lock().unwrap().clone();
    assert!(
        events.iter().any(|e| matches!(e, ChatEvent::Notice { message } if message.contains("said it had proposed"))),
        "{events:?}"
    );
}

/// An answer cut at its length limit is asked for the rest a bounded
/// number of times, and says so plainly when it stays cut.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_cut_at_its_length_limit_is_continued_a_bounded_number_of_times() {
    let desk = desk().await;
    let fake = fake_provider("text/event-stream", vec![anthropic_cut("## Summary\nSW1 ")]).await;
    let p = anthropic_on(&fake);
    desk.turn(&p, "Check SW1.", 15).await.unwrap();
    let (carried, bodies) = carry_ons(&fake);
    assert_eq!(bodies.len(), 1 + chat::MAX_CONTINUATIONS);
    assert_eq!(carried, chat::MAX_CONTINUATIONS);
    let events = desk.events.lock().unwrap().clone();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ChatEvent::Notice { message } if message.contains("was cut off"))),
        "{events:?}"
    );
}

/// A call that failed is in the answer's list of what could not be checked:
/// an answer without that list is asked once to add it, with the call.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_that_leaves_out_a_failed_call_is_asked_once_for_the_list() {
    let desk = desk().await;
    let fake = fake_provider(
        "text/event-stream",
        vec![
            anthropic_calls(
                "toolu_1",
                "run_show_command",
                json!({ "target": "SW9", "command": "show version" }),
                10,
                5,
            ),
            anthropic_says("## Summary\nSW9 could not be read."),
            anthropic_says(
                "## Could not check\n- SW9: it is not a device of the project. Next: add it.",
            ),
            anthropic_says("## Could not check\n- asked twice"),
        ],
    )
    .await;
    let p = anthropic_on(&fake);
    desk.turn(&p, "Check SW9.", 15).await.unwrap();
    let (carried, bodies) = carry_ons(&fake);
    assert_eq!(bodies.len(), 3, "asked once, and the list ended it");
    assert_eq!(carried, 1);
    assert!(
        bodies[2].contains("These calls failed") && bodies[2].contains("run_show_command on SW9"),
        "{}",
        bodies[2]
    );
    let rows = super::transcript::list(&desk.state.db.lock().unwrap(), "p1", 100).unwrap();
    let md = super::export::conversation(
        "Example project",
        &rows,
        &crate::mcp::vault_secrets(&desk.state),
        0,
    );
    assert!(
        md.contains("SW9 could not be read.\n\n### Could not check\n- SW9"),
        "{md}"
    );
}

/// A call that failed and was then made good (the same tool answering for
/// the same device) is not something the answer could not check: a short
/// answer without that list is left as it is, and nobody is asked for one.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_call_made_good_on_the_same_device_is_not_asked_for_in_the_list() {
    let desk = desk().await;
    let fake = fake_provider(
        "text/event-stream",
        vec![
            // Refused: a read cannot carry a second command.
            anthropic_calls(
                "toolu_1",
                "run_show_command",
                json!({ "target": "SW1", "command": "show version ; show clock" }),
                10,
                5,
            ),
            anthropic_calls(
                "toolu_2",
                "run_show_command",
                json!({ "target": "SW1", "command": "show version" }),
                10,
                5,
            ),
            anthropic_says("SW1 answers."),
            anthropic_says("## Could not check\n- asked for nothing"),
        ],
    )
    .await;
    let p = anthropic_on(&fake);
    desk.turn(&p, "Is SW1 up? One line.", 15).await.unwrap();
    let events = desk.events.lock().unwrap().clone();
    let results = results_shown(&events);
    assert_eq!(
        results
            .iter()
            .map(|(n, e, _)| (n.as_str(), *e))
            .collect::<Vec<_>>(),
        [("run_show_command", true), ("run_show_command", false)],
        "{results:?}"
    );
    let (carried, bodies) = carry_ons(&fake);
    assert_eq!(carried, 0, "nobody was asked for a list: {bodies:?}");
    assert_eq!(bodies.len(), 3, "the short answer ended the turn");
}

/// The export passes every part through the gate with the vault's secrets
/// as they are now: a message kept before a login was saved carries none
/// out, and nothing else of the conversation is withheld for it.
#[tokio::test(flavor = "multi_thread")]
async fn the_markdown_export_masks_secrets_kept_in_the_conversation() {
    let desk = desk().await;
    {
        let conn = desk.state.db.lock().unwrap();
        for m in [
            Message::User {
                text: format!("why does SW1 refuse {PASSWORD}?"),
            },
            Message::Assistant {
                text: format!("## Summary\nThe login {PASSWORD} is refused.\n\n## Could not check\n- Nothing: every check ran."),
                calls: vec![],
                native: None,
                provider: "anthropic".into(),
            },
        ] {
            super::transcript::add(&conn, "p1", 1, "anthropic", "m", Usage::default(), &m)
                .unwrap();
        }
    }
    let rows = super::transcript::list(&desk.state.db.lock().unwrap(), "p1", 100).unwrap();
    let secrets = crate::mcp::vault_secrets(&desk.state);
    let md = super::export::conversation("Example project", &rows, &secrets, 0);
    assert!(!md.contains(PASSWORD), "{md}");
    assert!(
        md.contains("### Could not check") && md.contains(redact::MARK),
        "{md}"
    );
    let one = super::export::answer(
        "Example project",
        &format!("## Summary\n{PASSWORD}"),
        &secrets,
        0,
    );
    assert!(
        !one.contains(PASSWORD) && one.contains("## Summary"),
        "{one}"
    );
}

// ------------------------------------------- diagnose only, per provider

/// The tools that ask for a change, as the registry marks them.
const CHANGE_TOOLS: [&str; 6] = [
    "propose_plan",
    "repair_plan",
    "propose_config_change",
    "propose_save_config",
    "propose_device_command",
    "propose_api_change",
];

/// The names of the tools a request offered, in Anthropic's form or in
/// the function form the others use.
fn offered(body: &str) -> Vec<String> {
    let v: Value = serde_json::from_str(body).unwrap();
    v["tools"]
        .as_array()
        .map(|ts| {
            ts.iter()
                .filter_map(|t| t["name"].as_str().or(t["function"]["name"].as_str()))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// A host for the in-app chat on `provider`, as the window builds it.
fn chat_host<'a>(
    desk: &'a Desk,
    provider: &str,
    activity: &'a (dyn Fn(&Activity) + Send + Sync),
    emit_change: &'a (dyn Fn(&crate::mcp::changes::Change) + Send + Sync),
) -> Host<'a> {
    Host {
        state: &desk.state,
        templates: Some(ntc()),
        ssh_port: desk.dev.port,
        emit: activity,
        changes: Some(&desk.hub),
        emit_change,
        source: Source::Chat {
            provider: provider.into(),
            model: "m".into(),
        },
        app: None,
    }
}

#[test]
fn the_change_tools_are_the_ones_the_registry_marks_and_no_other_tool_leads_to_a_push() {
    let marked: Vec<&str> = corelens_mcp::tools::TOOLS
        .iter()
        .filter(|t| t.changes)
        .map(|t| t.name)
        .collect();
    assert_eq!(marked, CHANGE_TOOLS);
    // The other proposals ask for reads and discovery runs.
    for t in corelens_mcp::tools::TOOLS
        .iter()
        .filter(|t| t.name.starts_with("propose_") && !t.changes)
    {
        assert!(
            ["propose_investigation", "propose_discovery"].contains(&t.name),
            "{} proposes something: is it a change?",
            t.name
        );
    }
    let diagnose_only: Vec<String> = chat::tool_defs_for(false)
        .into_iter()
        .map(|d| d.name)
        .collect();
    for t in CHANGE_TOOLS {
        assert!(!diagnose_only.iter().any(|o| o == t), "{t}");
    }
    assert_eq!(
        diagnose_only.len() + CHANGE_TOOLS.len(),
        chat::tool_defs().len(),
        "nothing else is taken away"
    );
    assert_eq!(chat::tool_defs_for(true).len(), chat::tool_defs().len());
}

#[test]
fn a_model_on_this_computer_is_diagnose_only_until_the_person_chooses() {
    let none = kept(&[]);
    assert!(!super::may_change_in(&none, "ollama"));
    assert!(
        !super::may_change_in(&none, "local"),
        "its default address is this computer"
    );
    for cloud in ["anthropic", "openai", "snowflake"] {
        assert!(super::may_change_in(&none, cloud), "{cloud}");
    }
    let mut here = vec![
        "http://localhost:8080/v1".to_string(),
        "http://127.0.0.9:1234/v1".into(),
        "http://[::1]:1234/v1".into(),
    ];
    if let Some(name) = super::machine_name() {
        here.push(format!("http://{name}:1234/v1"));
        here.push(format!("http://{}:1234/v1", name.to_uppercase()));
    }
    for url in &here {
        assert!(
            !super::may_change_in(&kept(&[("aiOpenAiBaseUrl", url)]), "openai"),
            "{url}"
        );
        assert!(
            !super::may_change_in(&kept(&[("aiLocalBaseUrl", url)]), "local"),
            "{url}"
        );
    }
    let away = "http://192.0.2.10:1234/v1";
    assert!(
        !super::may_change_in(&kept(&[("aiLocalBaseUrl", away)]), "local"),
        "the local AI server is diagnose only wherever it runs, until chosen"
    );
    assert!(super::may_change_in(
        &kept(&[("aiOpenAiBaseUrl", away)]),
        "openai"
    ));
    assert!(
        !super::may_change_in(&kept(&[("aiOllamaBaseUrl", away)]), "ollama"),
        "Ollama is diagnose only wherever it runs, until chosen"
    );
    // A choice is kept, whichever way it goes.
    assert!(super::may_change_in(
        &kept(&[("aiMayChange.ollama", "1")]),
        "ollama"
    ));
    assert!(!super::may_change_in(
        &kept(&[("aiMayChange.anthropic", "0")]),
        "anthropic"
    ));
    let s = super::settings_from(&none, Default::default());
    assert!(!s.may_change["ollama"] && !s.may_change["local"]);
    assert!(s.may_change["anthropic"] && s.may_change["openai"] && s.may_change["snowflake"]);
}

#[test]
fn every_spelling_of_this_computer_is_this_computer() {
    for url in [
        "http://localhost.:1234/v1",
        "http://LocalHost.:1234/v1",
        "http://0.0.0.0:1234/v1",
        "http://[::]:1234/v1",
        "http://[::ffff:127.0.0.1]:1234/v1",
        "http://127.1.2.3:1234/v1",
    ] {
        assert!(super::on_this_computer(url), "{url}");
        assert!(
            !super::may_change_in(&kept(&[("aiOpenAiBaseUrl", url)]), "openai"),
            "{url}"
        );
    }
    // A name under .localhost is this computer for the default, which errs
    // towards diagnose only; local only still asks for a plain loopback.
    assert!(super::on_this_machine("http://models.localhost:1234/v1"));
    assert!(!super::may_change_in(
        &kept(&[("aiOpenAiBaseUrl", "http://models.localhost:1234/v1")]),
        "openai"
    ));
    for url in [
        "http://localhost.example.invalid:1234/v1",
        "http://[::ffff:192.0.2.1]:1234/v1",
        "http://192.0.2.10:1234/v1",
    ] {
        assert!(!super::on_this_computer(url), "{url}");
    }
    // This computer's own address on its network.
    if let Some(i) = corelens_probe::localnet::local_networks()
        .interfaces
        .first()
    {
        let url = format!("http://{}:1234/v1", i.address);
        assert!(super::on_this_machine(&url), "{url}");
        assert!(
            !super::may_change_in(&kept(&[("aiOpenAiBaseUrl", &url)]), "openai"),
            "{url}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_local_model_is_offered_no_change_tool_and_one_called_by_name_is_refused() {
    let desk = desk().await;
    let fake = fake_provider("application/x-ndjson", ollama_replies("propose_config_change", json!({ "target": "SW1", "commands": ["interface Gi1/0/24", " description FROM-CHAT"], "reason": "label it" }))).await;
    let p = ollama::Ollama {
        model: "qwen3".into(),
        base: fake.base.clone(),
        num_ctx: ollama::DEFAULT_NUM_CTX,
    };
    desk.turn(&p, "label the spare port", 15).await.unwrap();
    let bodies = fake.bodies.lock().unwrap().clone();
    let tools = offered(&bodies[0]);
    for read in [
        "run_diagnostic",
        "run_show_command",
        "load_tools",
        "get_device",
    ] {
        assert!(tools.iter().any(|t| t == read), "{read} is still offered");
    }
    for t in CHANGE_TOOLS {
        assert!(!tools.iter().any(|o| o == t), "{t} was offered");
    }
    assert!(bodies[0].contains("set to diagnose only"), "and told so");
    assert!(
        bodies[1].contains(super::DIAGNOSE_ONLY),
        "called by name all the same, it is refused: {}",
        bodies[1]
    );
    assert!(store::list(&desk.state.db.lock().unwrap(), None, 10)
        .unwrap()
        .is_empty());
    assert!(!desk.dev.running().iter().any(|l| l.contains("FROM-CHAT")));
    let conn = desk.state.db.lock().unwrap();
    let refused = crate::mcp::ledger::records(&conn, &crate::mcp::ledger::project_chain("p1"))
        .unwrap()
        .into_iter()
        .any(|r| r.1 == "refused" && r.3["tool"] == "propose_config_change");
    assert!(refused, "the refusal is in the ledger");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tool_layer_refuses_a_change_to_an_ai_set_to_diagnose_only() {
    let desk = desk().await;
    let activity = |_: &Activity| {};
    let emit_change = |_: &crate::mcp::changes::Change| {};
    let host = chat_host(&desk, "ollama", &activity, &emit_change);
    for (tool, args) in [
        (
            "propose_config_change",
            json!({ "target": "SW1", "commands": ["interface Gi1/0/24", " description FROM-CHAT"], "reason": "label it" }),
        ),
        (
            "propose_save_config",
            json!({ "target": "SW1", "reason": "keep it" }),
        ),
        (
            "propose_device_command",
            json!({ "target": "SW1", "commands": ["clear counters"], "reason": "x" }),
        ),
        (
            "propose_api_change",
            json!({ "target": "SW1", "reason": "x" }),
        ),
    ] {
        let out = crate::mcp::execute(&host, tool, args).await;
        assert_eq!(
            out,
            corelens_mcp::Outcome::error(super::DIAGNOSE_ONLY),
            "{tool}"
        );
    }
    assert!(store::list(&desk.state.db.lock().unwrap(), None, 10)
        .unwrap()
        .is_empty());
    // A read goes on as before.
    let read = crate::mcp::execute(&host, "get_device", json!({ "target": "SW1" })).await;
    assert!(!read.is_error, "{}", read.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn turned_on_a_local_model_is_offered_the_change_tools_and_the_choice_is_in_the_ledger() {
    let desk = desk().await;
    let s = super::set_setting(&desk.state, "aiMayChange.ollama".into(), Some("1".into())).unwrap();
    assert!(s.may_change["ollama"]);
    let fake = fake_provider("application/x-ndjson", ollama_replies("propose_config_change", json!({ "target": "SW1", "commands": ["interface Gi1/0/24", " description FROM-CHAT"], "reason": "label it" }))).await;
    let p = ollama::Ollama {
        model: "qwen3".into(),
        base: fake.base.clone(),
        num_ctx: ollama::DEFAULT_NUM_CTX,
    };
    desk.turn(&p, "label the spare port", 15).await.unwrap();
    let bodies = fake.bodies.lock().unwrap().clone();
    let tools = offered(&bodies[0]);
    // Those of a controller come with its group of tools.
    for t in CHANGE_TOOLS
        .into_iter()
        .filter(|t| *t != "propose_api_change")
    {
        assert!(tools.iter().any(|o| o == t), "{t} is offered");
    }
    assert!(!bodies[0].contains("set to diagnose only"));
    assert!(
        desk.dev.running().iter().any(|l| l.contains("FROM-CHAT")),
        "approved the way the window approves"
    );
    {
        let conn = desk.state.db.lock().unwrap();
        let noted: Vec<_> = crate::mcp::ledger::records(&conn, crate::mcp::ledger::APP_CHAIN)
            .unwrap()
            .into_iter()
            .filter(|r| r.1 == "ai.may_change")
            .collect();
        assert_eq!(noted.len(), 1, "{noted:?}");
        assert_eq!(noted[0].2, crate::mcp::ledger::ENGINEER);
        assert_eq!(
            noted[0].3,
            json!({ "provider": "ollama", "mayChange": true, "chosen": true })
        );
    }
    // Cleared, it is the provider's default again.
    let s = super::set_setting(&desk.state, "aiMayChange.ollama".into(), None).unwrap();
    assert!(!s.may_change["ollama"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cloud_model_keeps_the_change_tools_until_it_is_set_to_diagnose_only() {
    let desk = desk().await;
    let fake = fake_provider("text/event-stream", vec![anthropic_says("Done.")]).await;
    let p = anthropic_on(&fake);
    desk.turn(&p, "anything to fix?", 15).await.unwrap();
    super::set_setting(
        &desk.state,
        "aiMayChange.anthropic".into(),
        Some("0".into()),
    )
    .unwrap();
    desk.turn(&p, "and now?", 15).await.unwrap();
    let bodies = fake.bodies.lock().unwrap().clone();
    let first = offered(&bodies[0]);
    for t in CHANGE_TOOLS {
        assert!(first.iter().any(|o| o == t), "{t} offered by default");
    }
    assert!(!bodies[0].contains("set to diagnose only"));
    let last = offered(bodies.last().unwrap());
    for t in CHANGE_TOOLS {
        assert!(!last.iter().any(|o| o == t), "{t} offered once off");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn no_tool_changes_whether_an_ai_may_propose_changes() {
    let desk = desk().await;
    let activity = |_: &Activity| {};
    let emit_change = |_: &crate::mcp::changes::Change| {};
    let host = chat_host(&desk, "ollama", &activity, &emit_change);
    let asks = json!({
        "key": "aiMayChange.ollama",
        "value": "1",
        "aiMayChange.ollama": "1",
        "setting": "aiMayChange.ollama",
        "provider": "ollama",
        "target": "SW1",
    });
    // Every tool that answers at once, and every change tool.
    for t in corelens_mcp::tools::TOOLS
        .iter()
        .filter(|t| t.changes || (!t.long_running && !t.open_world))
    {
        let _ = crate::mcp::execute(&host, t.name, asks.clone()).await;
    }
    let kept = crate::db::all_settings(&desk.state.db.lock().unwrap()).unwrap();
    assert!(
        !kept.keys().any(|k| k.starts_with(super::MAY_CHANGE_PREFIX)),
        "{kept:?}"
    );
    assert!(!super::may_change(&desk.state, "ollama"));
    // Nothing the tools or the chat run names the setting or the command
    // that changes it: only the window's command does.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = vec![
        root.join("src/ai/chat.rs"),
        root.join("src/ai/copilot.rs"),
        root.join("../crates/corelens-mcp/src/tools.rs"),
        root.join("../crates/corelens-mcp/src/server.rs"),
        root.join("../crates/corelens-mcp/src/bridge.rs"),
    ];
    let mut dirs = vec![root.join("src/mcp")];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "rs")
                && !path.to_string_lossy().ends_with("tests.rs")
            {
                files.push(path);
            }
        }
    }
    assert!(
        files.len() > 20,
        "the scan read the tool layer ({})",
        files.len()
    );
    for path in files {
        let text = std::fs::read_to_string(&path).unwrap();
        // What a module's own tests do is not what it ships.
        let shipped = text.split("\n#[cfg(test)]\nmod ").next().unwrap_or("");
        for never in [
            concat!("aiMay", "Change"),
            concat!("MAY_CHANGE", "_PREFIX"),
            concat!("ai::set", "_setting"),
            concat!("ai_setting", "_set"),
        ] {
            assert!(!shipped.contains(never), "{} names {never}", path.display());
        }
    }
}

/// The context length set for Ollama goes with every request as
/// `options.num_ctx`; without it Ollama runs with its own small default and
/// cuts the start of the request without a word.
#[tokio::test(flavor = "multi_thread")]
async fn an_ollama_request_asks_for_the_context_length_set() {
    let desk = desk().await;
    let fake = fake_provider(
        "application/x-ndjson",
        ollama_replies("get_device", json!({ "target": "SW1" })),
    )
    .await;
    settle(
        &desk.state,
        &[
            ("aiChatEnabled", "1"),
            ("aiProvider", "ollama"),
            ("aiOllamaBaseUrl", fake.base.as_str()),
        ],
        true,
    );
    let s = super::current(&desk.state);
    assert_eq!(
        s.context_tokens.get("ollama"),
        Some(&ollama::DEFAULT_NUM_CTX),
        "the default until another is set"
    );
    super::set_setting(&desk.state, "aiContext.ollama".into(), Some("65536".into())).unwrap();
    for bad in ["12", "lots", "99999999"] {
        assert!(
            super::set_setting(&desk.state, "aiContext.ollama".into(), Some(bad.into()))
                .unwrap_err()
                .contains("whole number of tokens"),
            "{bad}"
        );
    }
    let s = super::current(&desk.state);
    let p = super::build(&s, "ollama").unwrap();
    desk.turn(p.as_ref(), "Is SW1 up?", 15).await.unwrap();
    let bodies = fake.bodies.lock().unwrap().clone();
    assert_eq!(bodies.len(), 2);
    for b in &bodies {
        let v: Value = serde_json::from_str(b).unwrap();
        assert_eq!(v["options"]["num_ctx"], 65536);
    }
}

/// A local AI server that is LM Studio says what the chosen model was
/// loaded with; that is the context the chat holds requests to, and Settings
/// says how to reload it when it is too small.
#[tokio::test(flavor = "multi_thread")]
async fn lm_studio_s_loaded_context_is_read_and_too_small_says_how_to_reload() {
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let list = json!({ "models": [
        { "type": "llm", "key": "example/model-a", "max_context_length": 131072,
          "loaded_instances": [{ "id": "example/model-a", "config": { "context_length": 4096 } }] }
    ] })
    .to_string();
    let fake = fake_provider("application/json", vec![list]).await;
    let base = format!("{}/v1", fake.base);
    settle(
        &state,
        &[
            ("aiChatEnabled", "1"),
            ("aiProvider", "local"),
            ("aiLocalBaseUrl", base.as_str()),
            ("aiModel.local", "example/model-a"),
        ],
        true,
    );
    let s = super::current(&state);
    let (loaded, max) = super::local_context_with(&s, Default::default())
        .await
        .unwrap();
    assert_eq!((loaded, max), (Some(4096), Some(131072)));
    assert_eq!(fake.bodies.lock().unwrap().len(), 1, "one list asked for");
    let limit = super::context_limit(&s, "local", loaded).unwrap();
    assert_eq!(limit.tokens, 4096);
    assert!(
        limit
            .fix
            .contains("lms load example/model-a --context-length 65536"),
        "{}",
        limit.fix
    );
    let check = super::context_check(&s, "local", loaded, max).unwrap();
    assert!(
        check.needed > 4096 && check.fix.contains("lms load"),
        "{check:?}"
    );
    // Loaded with enough, nothing to fix.
    let check = super::context_check(&s, "local", Some(131072), max).unwrap();
    assert!(check.fix.is_empty(), "{check:?}");
    // The setting is what holds where the server does not say.
    assert_eq!(
        super::context_limit(&s, "local", None).unwrap().tokens,
        32_768
    );
}

/// Load in Settings: the copy LM Studio has is unloaded, then the model is
/// loaded with the context length set; more than the model holds is refused
/// with nothing unloaded.
#[tokio::test(flavor = "multi_thread")]
async fn lm_studio_loads_the_model_with_the_context_set() {
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let list = json!({ "models": [
        { "type": "llm", "key": "example/model-a", "max_context_length": 131072,
          "loaded_instances": [{ "id": "example/model-a", "config": { "context_length": 4096 } }] }
    ] })
    .to_string();
    let unloaded = json!({ "instance_id": "example/model-a" }).to_string();
    let loaded = json!({ "type": "llm", "instance_id": "example/model-a", "status": "loaded",
        "load_config": { "context_length": 131072 } })
    .to_string();
    let fake = fake_provider(
        "application/json",
        vec![list.clone(), unloaded, loaded, list],
    )
    .await;
    let base = format!("{}/v1", fake.base);
    let set = |tokens: &str| {
        settle(
            &state,
            &[
                ("aiChatEnabled", "1"),
                ("aiProvider", "local"),
                ("aiLocalBaseUrl", base.as_str()),
                ("aiModel.local", "example/model-a"),
                ("aiContext.local", tokens),
            ],
            true,
        );
        super::current(&state)
    };
    let got = super::load_with_context(&set("131072"), Default::default()).await;
    assert_eq!(got, Ok((Some(131072), Some(131072))));
    let sent = fake.bodies.lock().unwrap().clone();
    assert_eq!(sent.len(), 3, "{sent:?}");
    assert!(sent[1].contains("instance_id"), "{sent:?}");
    let asked: serde_json::Value = serde_json::from_str(&sent[2]).unwrap();
    assert_eq!(asked["model"], "example/model-a");
    assert_eq!(asked["context_length"], 131072);

    let why = super::load_with_context(&set("262144"), Default::default())
        .await
        .unwrap_err();
    assert!(why.contains("at most 131072"), "{why}");
    assert_eq!(fake.bodies.lock().unwrap().len(), 4, "only the list asked");
}

/// The context a chat with the whole tool list needs fits in the default,
/// and not in the few thousand tokens a local server starts with.
#[test]
fn the_whole_tool_list_fits_in_the_default_context_and_not_in_a_small_one() {
    let p = ollama::Ollama {
        model: "qwen3".into(),
        base: ollama::DEFAULT_BASE.into(),
        num_ctx: ollama::DEFAULT_NUM_CTX,
    };
    for may_change in [true, false] {
        let needed = chat::tokens_needed(&p, may_change);
        assert!(
            needed > 8_192 && needed < u64::from(ollama::DEFAULT_NUM_CTX),
            "{needed}"
        );
    }
}

/// A request larger than the model's context is not sent: the chat says
/// so plainly, where the model would drop part of it without a word.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_larger_than_the_model_s_context_is_not_sent_and_says_so() {
    let desk = desk().await;
    let fake = fake_provider(
        "application/x-ndjson",
        ollama_replies("get_device", json!({ "target": "SW1" })),
    )
    .await;
    let p = ollama::Ollama {
        model: "qwen3".into(),
        base: fake.base.clone(),
        num_ctx: 4096,
    };
    let limit = chat::ContextLimit {
        tokens: 4096,
        fix: "Raise it.".into(),
    };
    let why = desk
        .turn_within(&p, "Is SW1 up?", 15, Some(limit))
        .await
        .unwrap_err();
    assert!(
        why.contains("about ")
            && why.contains("qwen3 has room for 4096 tokens of context")
            && why.contains("Nothing was sent")
            && why.ends_with("Raise it."),
        "{why}"
    );
    assert!(fake.bodies.lock().unwrap().is_empty(), "nothing reached it");
    // Room enough: the turn goes ahead.
    let roomy = chat::ContextLimit {
        tokens: 1_000_000,
        fix: String::new(),
    };
    desk.turn_within(&p, "Is SW1 up?", 15, Some(roomy))
        .await
        .unwrap();
    assert_eq!(fake.bodies.lock().unwrap().len(), 2);
}

#[test]
fn an_ollama_cloud_model_is_known_by_its_name() {
    for cloud in ["gemma4:cloud", "gpt-oss:120b-cloud", "Example:CLOUD "] {
        assert!(ollama::is_cloud_model(cloud), "{cloud}");
    }
    for here in ["qwen3", "qwen3:8b", "cloudy:7b", "cloud-model:latest", ""] {
        assert!(!ollama::is_cloud_model(here), "{here}");
    }
}

/// Under local only, a model Ollama runs in its own cloud is refused, with
/// how to turn Ollama's cloud off, and nothing reaches Ollama: not from the
/// chat, not from a model call outside it, and the model cannot be chosen.
#[tokio::test(flavor = "multi_thread")]
async fn local_only_refuses_an_ollama_cloud_model_and_sends_nothing() {
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    let fake = fake_provider("application/x-ndjson", vec![ollama_says("ok")]).await;
    settle(
        &state,
        &[
            ("aiChatEnabled", "1"),
            ("aiLocalOnly", "1"),
            ("aiProvider", "ollama"),
            ("aiOllamaBaseUrl", fake.base.as_str()),
            ("aiModel.ollama", "gpt-oss:120b-cloud"),
        ],
        true,
    );
    let s = super::current(&state);
    assert!(s.local_only && s.agreed, "{s:?}");
    let why = super::ready(&state, "Is SW1 up?", None).err().unwrap();
    assert!(
        why.contains("gpt-oss:120b-cloud runs in Ollama's cloud")
            && why.contains("disable_ollama_cloud")
            && why.contains("OLLAMA_NO_CLOUD=1")
            && why.contains("Nothing was sent"),
        "{why}"
    );
    let got = super::grounded::complete(
        &state,
        "p1",
        "report_summary",
        &two_facts(),
        "Summarise.",
        &[],
    )
    .await;
    assert!(
        got.err().unwrap().contains("Ollama's cloud"),
        "a model call outside the chat is refused too"
    );
    assert!(
        super::set_setting(&state, "aiModel.ollama".into(), Some("gemma4:cloud".into()))
            .unwrap_err()
            .contains("runs in Ollama's cloud")
    );
    assert!(
        fake.bodies.lock().unwrap().is_empty(),
        "nothing reached Ollama"
    );
    // Not local only: the person's choice stands.
    crate::db::set_setting(&state.db.lock().unwrap(), "aiLocalOnly", None).unwrap();
    assert!(super::not_local(&super::current(&state), "ollama").is_none());
}

/// A tag tells the model that two values a device printed are the same.
/// A value the model wrote itself, or one typed into the question, is no
/// device's: tagged, it could be compared with the device's tag and a
/// guess confirmed (a type 7 form is read back to its value first, so a
/// guess written in clear would match it). Only what a tool returned is
/// tagged.
#[test]
fn a_value_the_model_or_the_question_wrote_gets_no_tag() {
    let tag = regex::Regex::new(r"<removed-by-corelens>#([0-9a-f]{6})").unwrap();
    let guess = "router bgp 65000\n neighbor 192.0.2.2 password canary-bgp-key\nsnmp-server community canary-guess-1 RO\n";
    let device = "router bgp 65000\n neighbor 192.0.2.2 password 7 08224D40080B1C5A100C1C49212E3D\nsnmp-server community canary-guess-1 RO\n";
    let turn = Turn {
        system: String::new(),
        messages: vec![
            Message::User { text: guess.into() },
            Message::Assistant {
                text: guess.into(),
                calls: vec![ToolCall {
                    id: "c1".into(),
                    name: "run_show_command".into(),
                    arguments: json!({ "target": "SW1", "command": guess }),
                }],
                native: None,
                provider: "anthropic".into(),
            },
            Message::Tools {
                results: vec![ToolResult {
                    id: "c1".into(),
                    name: "run_show_command".into(),
                    content: device.into(),
                    is_error: false,
                }],
            },
        ],
        tools: vec![],
        max_tokens: 1,
    };
    let secrets = redact::Secrets::default().tagged();
    let sent = outbound(&turn, &secrets);
    let Message::Tools { results } = &sent.messages[2] else {
        panic!("{:?}", sent.messages[2])
    };
    let device_tags: Vec<String> = tag
        .captures_iter(&results[0].content)
        .map(|c| c[1].to_string())
        .collect();
    assert_eq!(device_tags.len(), 2, "{}", results[0].content);
    let written = match (&sent.messages[0], &sent.messages[1]) {
        (Message::User { text: u }, Message::Assistant { text: a, calls, .. }) => {
            vec![u.clone(), a.clone(), calls[0].arguments.to_string()]
        }
        other => panic!("{other:?}"),
    };
    for w in &written {
        assert!(!w.contains("canary-"), "a value went out: {w}");
        assert!(w.contains(redact::MARK), "{w}");
        assert!(!tag.is_match(w), "a written value was tagged: {w}");
        for t in &device_tags {
            assert!(!w.contains(t.as_str()), "the device's tag {t} in {w}");
        }
    }
    // The same through each provider's request.
    for p in every_provider() {
        let body = outbound_request(p.as_ref(), &turn, &secrets)
            .body
            .to_string();
        for t in &device_tags {
            assert_eq!(body.matches(t.as_str()).count(), 1, "{}: {t}", p.id());
        }
    }
}

/// The tool results a turn showed: the tool, whether an error, the text.
fn results_shown(events: &[ChatEvent]) -> Vec<(String, bool, String)> {
    events
        .iter()
        .filter_map(|e| match e {
            ChatEvent::ToolResult {
                name,
                is_error,
                text,
                ..
            } => Some((name.clone(), *is_error, text.clone())),
            _ => None,
        })
        .collect()
}

/// The window, for a turn that draws: answers the first diagram request
/// that arrives and hands it back.
async fn the_window_answers(hub: &ChangeHub, ok: bool, text: &str) -> crate::mcp::diagram::Request {
    loop {
        if let Some(r) = hub.diagrams.list().into_iter().next() {
            hub.diagrams
                .done(
                    &r.id,
                    crate::mcp::diagram::Answer {
                        ok,
                        text: text.into(),
                    },
                )
                .unwrap();
            return r;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
}

/// Asked to draw, the chat reads the diagram and changes it in the same
/// answer, with no dialog and no approval: the edit reaches the window
/// with its devices resolved, the window's answer goes back to the model,
/// and the turn ends with the model's own words.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_reads_the_diagram_and_draws_on_it_without_an_approval() {
    let desk = desk().await;
    let edit = json!({
        "new_page": "Server ports",
        "place": ["SW1"],
        "add": [{ "name": "SRV-1", "kind": "server", "address": "198.51.100.21", "mac": "0200.5e00.5301" }],
        "connect": [{ "a": "SRV-1", "a_port": "eth0", "b": "SW1", "b_port": "Gi1/0/5" }]
    });
    let fake = fake_provider(
        "text/event-stream",
        vec![
            anthropic_calls("toolu_1", "get_diagram", json!({}), 100, 20),
            anthropic_calls("toolu_2", "edit_diagram", edit, 100, 20),
            anthropic_says("## Summary\nDrew SRV-1 on SW1 Gi1/0/5 on the new page Server ports.\n\n## Could not check\n- Nothing: every check ran."),
        ],
    )
    .await;
    let mut p = anthropic::Anthropic::new(
        zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
        "claude-opus-5-5".into(),
    );
    p.base = fake.base.clone();
    let drawn = "Page \"Server ports\" (new, now in front): placed 1 device of the project, added 1, drew 1 link, removed 0.";
    let (turn, asked) = tokio::join!(
        desk.turn(&p, "draw SRV-1 on its switch on a new page", 15),
        the_window_answers(&desk.hub, true, drawn)
    );
    turn.unwrap();
    assert_eq!(asked.tool, "edit_diagram");
    assert_eq!(asked.project_id, "p1");
    assert_eq!(
        asked.known.get("SW1").map(String::as_str),
        Some("n1"),
        "the device is the project's own: {:?}",
        asked.known
    );
    assert!(!asked.known.contains_key("SRV-1"), "what is added is new");
    assert_eq!(asked.args["add"][0]["mac"], "02:00:5e:00:53:01");
    assert_eq!(asked.args["connect"][0]["bPort"], "Gi1/0/5");
    let events = desk.events.lock().unwrap().clone();
    let results = results_shown(&events);
    assert_eq!(
        results
            .iter()
            .map(|(n, e, _)| (n.as_str(), *e))
            .collect::<Vec<_>>(),
        [("get_diagram", false), ("edit_diagram", false)],
        "{results:?}"
    );
    assert!(
        results[0].2.contains("- Core (open in the window)"),
        "{}",
        results[0].2
    );
    assert!(results[1].2.contains(drawn), "{}", results[1].2);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, ChatEvent::Waiting { for_you: true, .. })),
        "no dialog waits for the engineer: {events:?}"
    );
    // The model was sent what the window answered.
    let last = fake.bodies.lock().unwrap().last().cloned().unwrap();
    assert!(last.contains("placed 1 device of the project"), "{last}");
    // Recorded like any other tool call.
    let logged: i64 = desk
        .state
        .db
        .lock()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM mcp_audit WHERE tool = 'edit_diagram' AND outcome = 'ok'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(logged, 1);
    // And once each in the ledger, as every tool call is.
    let conn = desk.state.db.lock().unwrap();
    let chain = crate::mcp::ledger::project_chain("p1");
    let calls: Vec<String> = crate::mcp::ledger::records(&conn, &chain)
        .unwrap()
        .into_iter()
        .filter(|(_, kind, _, _)| kind == "tool.call")
        .filter_map(|(_, _, _, body)| body["tool"].as_str().map(str::to_string))
        .collect();
    assert_eq!(calls, ["get_diagram", "edit_diagram"], "{calls:?}");
    assert!(crate::mcp::ledger::verify(&conn, &chain).unwrap().ok());
}

/// What the window could not do is the tool's error, in the window's own
/// words, and the model answers from it.
#[tokio::test(flavor = "multi_thread")]
async fn a_drawing_the_window_refuses_is_an_error_the_model_is_told() {
    let desk = desk().await;
    let fake = fake_provider(
        "text/event-stream",
        vec![
            anthropic_calls("toolu_1", "edit_diagram", json!({ "place": ["SW1"], "diagram_page": "Attic" }), 100, 20),
            anthropic_says("## Summary\nThere is no page called Attic.\n\n## Could not check\n- Nothing: every check ran."),
        ],
    )
    .await;
    let mut p = anthropic::Anthropic::new(
        zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
        "claude-opus-5-5".into(),
    );
    p.base = fake.base.clone();
    let why = "The diagram has no page called \"Attic\". Its pages: \"Core\", \"Branch\".";
    let (turn, _) = tokio::join!(
        desk.turn(&p, "put SW1 on the attic page", 15),
        the_window_answers(&desk.hub, false, why)
    );
    turn.unwrap();
    let results = results_shown(&desk.events.lock().unwrap());
    assert_eq!(results.len(), 1, "{results:?}");
    assert!(
        results[0].1 && results[0].2.contains("no page called"),
        "{results:?}"
    );
    let last = fake.bodies.lock().unwrap().last().cloned().unwrap();
    assert!(last.contains("no page called"), "{last}");
}
