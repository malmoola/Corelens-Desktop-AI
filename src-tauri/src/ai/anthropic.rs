//! Anthropic's Messages API, streamed, with tools.
//!
//! Written against the API as documented for `anthropic-version:
//! 2026-10-21` (checked 2026-10-25): `POST /v1/messages` with `stream:
//! true`, the key in `x-api-key`; server-sent events `message_start`,
//! `content_block_start` / `_delta` / `_stop`, `message_delta` (the stop
//! reason and the output tokens), `message_stop`, `ping`, `error`. No
//! sampling parameters (that version refuses them). Tools carry
//! `eager_input_streaming`, so their arguments arrive as they are written
//! and are checked here before anything runs. The assistant's content
//! blocks — thinking blocks and their signatures included — are kept and
//! sent back exactly as they came, as the API asks, or not at all: where
//! the redaction gate would change one, the message goes in its plain form
//! (`provider::outbound`). On the models that
//! have it, the server-side fallback is on (`fallbacks: "default"`), so a
//! request one model declines is answered by another rather than stopping.

use serde_json::{json, Value};

use super::provider::*;
use crate::mcp::redact;

pub const API: &str = "https://api.anthropic.com";
pub const VERSION: &str = "2026-10-21";
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
/// Adds `thinking.block_binding` to a request and `input_transformations`
/// to the answer.
pub const BINDING_BETA: &str = "thinking-binding-controls-2026-08-01";

/// The models the documented server-side fallback applies to.
fn has_fallback(model: &str) -> bool {
    [
        "claude-fable-5-2",
        "claude-mythos-5-2",
        "claude-fable-5-1",
        "claude-opus-5-5",
        "claude-opus-5",
        "claude-sonnet-5-5",
    ]
    .contains(&model)
}

/// The models that check each thinking block sent back against what came
/// before it when it was written (preserved thinking), all of which take
/// `thinking: {type: "adaptive"}`.
fn checks_thinking(model: &str) -> bool {
    [
        "claude-fable-5-2",
        "claude-mythos-5-2",
        "claude-fable-5-1",
        "claude-mythos-5-1",
        "claude-opus-5-5",
        "claude-sonnet-5-5",
        "claude-haiku-5-5",
    ]
    .contains(&model)
}

/// Whether a refusal is the one for a thinking block sent back under a
/// prefix other than its own.
fn is_bound_elsewhere(status: u16, body: &str) -> bool {
    status == 400
        && error_message(body)
            .to_ascii_lowercase()
            .contains("bound to a different conversation")
}

pub struct Anthropic {
    pub key: zeroize::Zeroizing<String>,
    pub model: String,
    /// `API`, or a test's own server.
    pub base: String,
    /// The workspace a key scoped to the whole organization names on each
    /// request (`anthropic-workspace-id`); none for a key scoped to one.
    pub workspace: Option<String>,
    /// Set once a request of this turn was refused for a thinking block
    /// bound elsewhere: the turn's later requests ask for such blocks to be
    /// dropped from the start.
    drop_mismatched: std::sync::atomic::AtomicBool,
}

impl Anthropic {
    pub fn new(key: zeroize::Zeroizing<String>, model: String) -> Anthropic {
        Anthropic {
            key,
            model,
            base: API.into(),
            workspace: None,
            drop_mismatched: Default::default(),
        }
    }

    /// The same, naming this workspace on every request; a blank one is none.
    pub fn in_workspace(mut self, workspace: &str) -> Anthropic {
        let workspace = workspace.trim();
        self.workspace = (!workspace.is_empty()).then(|| workspace.to_string());
        self
    }

    pub fn headers(&self) -> Vec<(String, String)> {
        let mut out = vec![
            ("x-api-key".into(), self.key.to_string()),
            ("anthropic-version".into(), VERSION.into()),
        ];
        if let Some(w) = &self.workspace {
            out.push(("anthropic-workspace-id".into(), w.clone()));
        }
        out
    }
}

/// What to do about a refusal that is about the workspace, where it is one.
fn about_workspace(message: &str) -> Option<String> {
    let m = message.to_ascii_lowercase();
    if m.contains("not scoped to a workspace") {
        return Some("This API key belongs to the whole organization, so each request has to name a workspace. Fill in Workspace ID under Anthropic in Settings → AI → AI providers (the ID column at platform.claude.com/settings/workspaces; it starts wrkspc_), or use a key scoped to one workspace.".into());
    }
    if m.contains("anthropic-workspace-id") || (m.contains("workspace") && m.contains("not found"))
    {
        return Some(format!("Anthropic did not accept the Workspace ID set under Anthropic in Settings → AI → AI providers: {message} Check it against the ID column at platform.claude.com/settings/workspaces (it starts wrkspc_), and that this key may use that workspace."));
    }
    None
}

fn messages(turn: &Turn) -> Vec<Value> {
    let mut out = Vec::new();
    for m in &turn.messages {
        match m {
            Message::User { text } => out.push(json!({ "role": "user", "content": text })),
            Message::Assistant { text, calls, native, provider } => {
                let content = match native {
                    // Its own blocks, unchanged, when this provider wrote them.
                    // An empty list is no turn the API takes (an answer
                    // that ended with nothing in it): that one goes in its
                    // plain form below.
                    Some(Value::Array(blocks)) if provider == "anthropic" && !blocks.is_empty() => Value::Array(blocks.clone()),
                    _ => {
                        let mut blocks = Vec::new();
                        if !text.is_empty() {
                            blocks.push(json!({ "type": "text", "text": text }));
                        }
                        for c in calls {
                            blocks.push(json!({ "type": "tool_use", "id": c.id, "name": c.name, "input": c.arguments }));
                        }
                        // An answer with nothing in it (one that was only
                        // thinking, its thinking since left out) is still a
                        // turn; the API refuses an empty one.
                        if blocks.is_empty() {
                            blocks.push(json!({ "type": "text", "text": "(no answer)" }));
                        }
                        Value::Array(blocks)
                    }
                };
                out.push(json!({ "role": "assistant", "content": content }));
            }
            // Every result of a turn in one message.
            Message::Tools { results } => out.push(json!({
                "role": "user",
                "content": results.iter().map(|r| json!({ "type": "tool_result", "tool_use_id": r.id, "content": r.content, "is_error": r.is_error })).collect::<Vec<_>>()
            })),
        }
    }
    out
}

impl Provider for Anthropic {
    fn id(&self) -> &'static str {
        "anthropic"
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn request(&self, turn: &Turn) -> HttpRequest {
        let tools: Vec<Value> = turn.tools.iter().map(|t| json!({ "name": t.name, "description": t.description, "input_schema": t.schema, "eager_input_streaming": true })).collect();
        let mut body = json!({
            "model": self.model,
            "max_tokens": turn.max_tokens,
            "stream": true,
            "system": turn.system,
            "messages": messages(turn),
            "tools": tools,
            "tool_choice": { "type": "auto" },
            // Automatic prompt caching: the tools, the system prompt and the
            // conversation so far are read from the cache on the next round
            // of the turn and the next turn, at a fraction of the input price.
            "cache_control": { "type": "ephemeral" },
        });
        let mut headers = self.headers();
        if has_fallback(&self.model) {
            body["fallbacks"] = json!("default");
            headers.push(("anthropic-beta".into(), FALLBACK_BETA.into()));
        }
        if checks_thinking(&self.model) {
            // The answer then says which thinking blocks sent back did not
            // match what came before them, which the log keeps.
            headers.push(("anthropic-beta".into(), BINDING_BETA.into()));
            if self
                .drop_mismatched
                .load(std::sync::atomic::Ordering::Relaxed)
            {
                body["thinking"] = drop_mismatched();
            }
        }
        HttpRequest {
            url: format!("{}/v1/messages", self.base),
            headers,
            body,
        }
    }

    /// A request refused for a thinking block bound to another prefix is
    /// sent once more asking the API to drop such blocks, so that the
    /// conversation goes on; so is every later request of the turn. The
    /// conversation is kept so that this does not happen (see
    /// `chat::conversation`): the log says when it did.
    fn recover(&self, status: u16, body: &str, sent: &HttpRequest) -> Option<HttpRequest> {
        if !checks_thinking(&self.model)
            || !is_bound_elsewhere(status, body)
            || sent.body["thinking"] == drop_mismatched()
        {
            return None;
        }
        self.drop_mismatched
            .store(true, std::sync::atomic::Ordering::Relaxed);
        crate::applog::warn("ai", &format!("anthropic {}: a thinking block sent back was bound to another prefix; sent again with such blocks dropped", self.model));
        let mut again = sent.clone();
        again.body["thinking"] = drop_mismatched();
        Some(again)
    }

    fn parser(&self) -> Box<dyn StreamParser> {
        Box::new(Parser::default())
    }

    fn error(&self, status: u16, retry_after: Option<u64>, body: &str) -> ProviderError {
        let kind = serde_json::from_str::<Value>(body)
            .ok()
            .and_then(|v| v["error"]["type"].as_str().map(str::to_string))
            .unwrap_or_default();
        let message = error_message(body);
        if let Some(said) = about_workspace(&message) {
            return ProviderError::Other(said);
        }
        if says_too_long(status, &kind, &message) {
            return ProviderError::TooLong(message);
        }
        match (status, kind.as_str()) {
            (401, _) | (_, "authentication_error") => ProviderError::BadKey(message),
            (402, _) | (_, "billing_error") => ProviderError::Billing(message),
            (_, _) if message.to_ascii_lowercase().contains("credit balance") => {
                ProviderError::Billing(message)
            }
            (403, _) | (_, "permission_error") => {
                ProviderError::Other(format!("This key is not allowed to do that: {message}"))
            }
            (404, _) | (_, "not_found_error") => {
                ProviderError::ModelNotFound(format!("{} ({message})", self.model))
            }
            // The organization's own monthly spend limit answers 429 as a
            // rate limit does, and no wait this side of next month ends it.
            (429, _) if spend_limit(body) => ProviderError::Billing(message),
            (429, _) | (_, "rate_limit_error") => ProviderError::RateLimited {
                retry_after,
                message,
            },
            (529, _)
            | (500, _)
            | (502..=504, _)
            | (_, "overloaded_error")
            | (_, "api_error")
            | (_, "timeout_error") => ProviderError::Overloaded(message),
            _ => ProviderError::Other(format!("Anthropic answered {status}: {message}")),
        }
    }
}

/// Whether a 429's body says the organization's spend limit was reached.
fn spend_limit(body: &str) -> bool {
    serde_json::from_str::<Value>(body)
        .ok()
        .is_some_and(|v| v["error"]["details"]["error_code"] == "enforced_spend_limit_reached")
}

/// Adaptive thinking, which these models use by default, with a thinking
/// block bound to another prefix dropped rather than refused.
fn drop_mismatched() -> Value {
    json!({ "type": "adaptive", "block_binding": { "prefix_mismatch_behavior": "drop_block" } })
}

/// What `input_transformations` says the API did to the request, as the log
/// keeps it: each entry's kind, where and why, never what it held.
fn transformations(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .map(|t| {
                    format!(
                        "{} at {} ({})",
                        t["type"].as_str().unwrap_or("?"),
                        t["path"].as_str().unwrap_or("?"),
                        t["reason"].as_str().unwrap_or("?")
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The blocks of one message as they stream in.
#[derive(Default)]
struct Parser {
    sse: Sse,
    blocks: Vec<Value>,
    /// Tool arguments as they arrive, by block index.
    partial: std::collections::HashMap<usize, String>,
    usage: Usage,
    stop: Option<String>,
    refusal: Option<String>,
    failed: Option<ProviderError>,
    /// What the API said it changed in the request.
    transformed: Vec<String>,
}

impl StreamParser for Parser {
    fn feed(&mut self, chunk: &[u8]) -> Result<Vec<Delta>, ProviderError> {
        let mut out = Vec::new();
        for (_, data) in self.sse.feed(chunk) {
            let Ok(ev) = serde_json::from_str::<Value>(&data) else {
                continue;
            };
            match ev["type"].as_str().unwrap_or("") {
                "message_start" => {
                    let u = &ev["message"]["usage"];
                    self.usage.cache_read_tokens =
                        u["cache_read_input_tokens"].as_u64().unwrap_or(0);
                    self.usage.cache_write_tokens =
                        u["cache_creation_input_tokens"].as_u64().unwrap_or(0);
                    self.usage.input_tokens = u["input_tokens"].as_u64().unwrap_or(0)
                        + self.usage.cache_read_tokens
                        + self.usage.cache_write_tokens;
                    let mut changed = transformations(&ev["message"]["input_transformations"]);
                    changed.extend(transformations(&ev["input_transformations"]));
                    if !changed.is_empty() {
                        crate::applog::warn(
                            "ai",
                            &format!(
                                "anthropic changed the request before reading it: {}",
                                changed.join("; ")
                            ),
                        );
                    }
                    self.transformed.extend(changed);
                }
                "content_block_start" => {
                    let i = ev["index"].as_u64().unwrap_or(self.blocks.len() as u64) as usize;
                    let block = ev["content_block"].clone();
                    if block["type"] == "tool_use" {
                        out.push(Delta::CallStarted(
                            block["name"].as_str().unwrap_or("").to_string(),
                        ));
                        self.partial.insert(i, String::new());
                    }
                    while self.blocks.len() <= i {
                        self.blocks.push(Value::Null);
                    }
                    self.blocks[i] = block;
                }
                "content_block_delta" => {
                    let i = ev["index"].as_u64().unwrap_or(0) as usize;
                    let d = &ev["delta"];
                    let Some(block) = self.blocks.get_mut(i) else {
                        continue;
                    };
                    match d["type"].as_str().unwrap_or("") {
                        "text_delta" => {
                            let t = d["text"].as_str().unwrap_or("");
                            let now = format!("{}{t}", block["text"].as_str().unwrap_or(""));
                            block["text"] = Value::String(now);
                            out.push(Delta::Text(t.to_string()));
                        }
                        "input_json_delta" => {
                            if let Some(p) = self.partial.get_mut(&i) {
                                p.push_str(d["partial_json"].as_str().unwrap_or(""));
                            }
                        }
                        "thinking_delta" => {
                            let now = format!(
                                "{}{}",
                                block["thinking"].as_str().unwrap_or(""),
                                d["thinking"].as_str().unwrap_or("")
                            );
                            block["thinking"] = Value::String(now);
                        }
                        "signature_delta" => {
                            let now = format!(
                                "{}{}",
                                block["signature"].as_str().unwrap_or(""),
                                d["signature"].as_str().unwrap_or("")
                            );
                            block["signature"] = Value::String(now);
                        }
                        _ => {}
                    }
                }
                "content_block_stop" => {
                    let i = ev["index"].as_u64().unwrap_or(0) as usize;
                    if let (Some(json), Some(block)) =
                        (self.partial.remove(&i), self.blocks.get_mut(i))
                    {
                        // An argument stream that is not JSON (cut off by
                        // max_tokens) is left as invalid and refused later.
                        block["input"] = if json.trim().is_empty() {
                            json!({})
                        } else {
                            serde_json::from_str(&json)
                                .unwrap_or_else(|_| json!({ "__invalid_json": true }))
                        };
                    }
                }
                "message_delta" => {
                    if let Some(s) = ev["delta"]["stop_reason"].as_str() {
                        self.stop = Some(s.to_string());
                    }
                    if let Some(d) = ev["delta"]["stop_details"].as_object() {
                        self.refusal = d
                            .get("explanation")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                            .or_else(|| {
                                d.get("category")
                                    .and_then(Value::as_str)
                                    .map(str::to_string)
                            });
                    }
                    if let Some(n) = ev["usage"]["output_tokens"].as_u64() {
                        self.usage.output_tokens = n;
                    }
                }
                "error" => {
                    let t = ev["error"]["type"].as_str().unwrap_or("");
                    let m = redact::shapes_only(
                        ev["error"]["message"]
                            .as_str()
                            .unwrap_or("the stream ended with an error"),
                    );
                    self.failed = Some(match t {
                        "overloaded_error" | "api_error" | "timeout_error" => {
                            ProviderError::Overloaded(m)
                        }
                        "rate_limit_error" => ProviderError::RateLimited {
                            retry_after: None,
                            message: m,
                        },
                        _ => ProviderError::Other(m),
                    });
                }
                _ => {}
            }
        }
        Ok(out)
    }

    fn finish(self: Box<Self>) -> Result<TurnResult, ProviderError> {
        if let Some(e) = self.failed {
            return Err(e);
        }
        // Every message ends with the reason it stopped. A stream that
        // closed without one was cut on the way, whatever it had carried.
        if self.stop.is_none() {
            return Err(ended_early("anthropic"));
        }
        let mut blocks = self.blocks;
        // A tool call whose block never closed has arguments that end
        // wherever the answer was cut.
        for i in self.partial.keys() {
            if let Some(block) = blocks.get_mut(*i) {
                block["input"] = json!({ "__invalid_json": true });
            }
        }
        let blocks: Vec<Value> = blocks.into_iter().filter(|b| !b.is_null()).collect();
        let mut text = String::new();
        let mut calls = Vec::new();
        for b in &blocks {
            match b["type"].as_str().unwrap_or("") {
                "text" => text.push_str(b["text"].as_str().unwrap_or("")),
                "tool_use" => calls.push(ToolCall {
                    id: b["id"].as_str().unwrap_or("").into(),
                    name: b["name"].as_str().unwrap_or("").into(),
                    arguments: b["input"].clone(),
                }),
                _ => {}
            }
        }
        let stop = match self.stop.as_deref() {
            Some("tool_use") => Stop::ToolUse,
            Some("max_tokens") => Stop::MaxTokens,
            Some("refusal") => Stop::Refused(
                self.refusal
                    .unwrap_or_else(|| "declined by the model's safeguards".into()),
            ),
            Some("model_context_window_exceeded") => Stop::WindowFull,
            Some("end_turn") | Some("stop_sequence") | None => {
                if calls.is_empty() {
                    Stop::EndTurn
                } else {
                    Stop::ToolUse
                }
            }
            Some(other) => Stop::Other(other.to_string()),
        };
        Ok(TurnResult {
            text,
            calls,
            // Nothing at all is kept as nothing: an empty list of blocks
            // is a message the API refuses when it is sent back.
            native: (!blocks.is_empty()).then_some(Value::Array(blocks)),
            usage: self.usage,
            stop,
        })
    }
}

/// The model ids `GET /v1/models` lists, newest first as it returns them.
pub fn models_from(v: &Value) -> Vec<(String, String)> {
    v["data"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| {
                    Some((
                        m["id"].as_str()?.to_string(),
                        m["display_name"].as_str().unwrap_or("").to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn models_url(base: &str) -> String {
    format!("{base}/v1/models?limit=100")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn() -> Turn {
        Turn {
            system: "sys".into(),
            messages: vec![
                Message::User { text: "hi".into() },
                Message::Assistant {
                    text: "".into(),
                    calls: vec![ToolCall {
                        id: "toolu_1".into(),
                        name: "get_device".into(),
                        arguments: json!({ "target": "SW1" }),
                    }],
                    native: None,
                    provider: "openai".into(),
                },
                Message::Tools {
                    results: vec![ToolResult {
                        id: "toolu_1".into(),
                        name: "get_device".into(),
                        content: "ok".into(),
                        is_error: false,
                    }],
                },
            ],
            tools: vec![ToolDef {
                name: "get_device".into(),
                description: "d".into(),
                schema: json!({ "type": "object" }),
            }],
            max_tokens: 16000,
        }
    }

    #[test]
    fn the_request_is_the_documented_shape() {
        let p = Anthropic::new(
            zeroize::Zeroizing::new("sk-ant-fixture".into()),
            "claude-opus-5-5".into(),
        );
        let r = p.request(&turn());
        assert_eq!(r.url, "https://api.anthropic.com/v1/messages");
        assert!(r
            .headers
            .contains(&("anthropic-version".into(), "2026-10-21".into())));
        assert!(r
            .headers
            .contains(&("anthropic-beta".into(), FALLBACK_BETA.into())));
        assert_eq!(r.body["fallbacks"], "default");
        assert_eq!(r.body["stream"], true);
        assert!(r.body.get("temperature").is_none() && r.body.get("top_p").is_none());
        assert_eq!(r.body["tools"][0]["eager_input_streaming"], true);
        assert_eq!(r.body["messages"][1]["content"][0]["type"], "tool_use");
        assert_eq!(
            r.body["messages"][2]["content"][0]["tool_use_id"],
            "toolu_1"
        );
        assert!(
            !r.body.to_string().contains("sk-ant-fixture"),
            "the key is a header, never the body"
        );
        assert_eq!(
            r.body["cache_control"],
            json!({ "type": "ephemeral" }),
            "automatic prompt caching"
        );
        let haiku = Anthropic::new(
            zeroize::Zeroizing::new("k".into()),
            "claude-haiku-5-5".into(),
        )
        .request(&turn());
        assert!(
            haiku.body.get("fallbacks").is_none(),
            "no fallback where the model has none"
        );
    }

    /// `input_tokens` in the stream is only what came after the cache; the
    /// prompt is all three, and the cache's part is kept apart for its price.
    #[test]
    fn the_cache_s_tokens_are_counted_in_the_prompt_and_kept_apart() {
        let stream = concat!(
            "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":50,\"cache_read_input_tokens\":9000,\"cache_creation_input_tokens\":700}}}\n\n",
            "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":12}}\n\n",
            "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
        );
        let mut p = Box::new(Parser::default());
        p.feed(stream.as_bytes()).unwrap();
        let r = p.finish().unwrap();
        assert_eq!(
            r.usage,
            Usage {
                input_tokens: 9750,
                output_tokens: 12,
                cache_read_tokens: 9000,
                cache_write_tokens: 700,
                cost_micros: None
            }
        );
    }

    #[test]
    fn a_streamed_turn_with_thinking_text_and_a_tool_call_reads_back_whole() {
        let stream = concat!(
            "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":120}}}\n\n",
            "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"signature_delta\",\"signature\":\"sig\"}}\n\n",
            "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
            "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"Checking \"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"SW1.\"}}\n\n",
            "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":1}\n\n",
            "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":2,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_9\",\"name\":\"get_device\",\"input\":{}}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"target\\\": \"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"\\\"SW1\\\"}\"}}\n\n",
            "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":2}\n\n",
            "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"},\"usage\":{\"output_tokens\":42}}\n\n",
            "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
        );
        let mut p = Box::new(Parser::default());
        let mut deltas = Vec::new();
        for chunk in stream.as_bytes().chunks(17) {
            deltas.extend(p.feed(chunk).unwrap());
        }
        let r = p.finish().unwrap();
        assert_eq!(r.text, "Checking SW1.");
        assert_eq!(
            r.calls,
            [ToolCall {
                id: "toolu_9".into(),
                name: "get_device".into(),
                arguments: json!({ "target": "SW1" })
            }]
        );
        assert_eq!(r.stop, Stop::ToolUse);
        assert_eq!(
            r.usage,
            Usage {
                input_tokens: 120,
                output_tokens: 42,
                ..Default::default()
            }
        );
        assert_eq!(
            r.native.as_ref().unwrap()[0]["signature"],
            "sig",
            "the thinking block is kept to send back"
        );
        assert!(deltas.contains(&Delta::CallStarted("get_device".into())));
    }

    /// A key scoped to the whole organization names a workspace on every
    /// request, or Anthropic refuses it with a 400.
    #[test]
    fn a_workspace_is_named_on_every_request_where_one_is_set() {
        let key = || zeroize::Zeroizing::new("k".to_string());
        let plain = Anthropic::new(key(), "claude-opus-5-5".into());
        assert!(
            !plain
                .headers()
                .iter()
                .any(|(h, _)| h == "anthropic-workspace-id"),
            "none unless one is set"
        );
        let scoped =
            Anthropic::new(key(), "claude-opus-5-5".into()).in_workspace("wrkspc_01FIXTUREfixture");
        assert!(scoped.headers().contains(&(
            "anthropic-workspace-id".into(),
            "wrkspc_01FIXTUREfixture".into()
        )));
        assert!(scoped.request(&turn()).headers.contains(&(
            "anthropic-workspace-id".into(),
            "wrkspc_01FIXTUREfixture".into()
        )));
        let blank = Anthropic::new(key(), "claude-opus-5-5".into()).in_workspace("  ");
        assert!(!blank
            .headers()
            .iter()
            .any(|(h, _)| h == "anthropic-workspace-id"));
    }

    #[test]
    fn a_key_that_needs_a_workspace_says_where_to_set_one() {
        let p = Anthropic::new(
            zeroize::Zeroizing::new("k".into()),
            "claude-opus-5-5".into(),
        );
        let said = p
            .error(400, None, r#"{"type":"error","error":{"type":"invalid_request_error","message":"This API key is not scoped to a workspace, so this request must include the anthropic-workspace-id header with the ID of the workspace to use. Add the header, or use an API key that is scoped to a workspace."}}"#)
            .to_string();
        assert!(
            said.contains("Workspace ID")
                && said.contains("wrkspc_")
                && said.contains("scoped to one workspace"),
            "{said}"
        );
        // A workspace the key cannot reach is not a missing model.
        let gone = p.error(404, None, r#"{"type":"error","error":{"type":"not_found_error","message":"workspace 00000000-0000-0000-0000-000000000000 not found"}}"#);
        assert!(!matches!(gone, ProviderError::ModelNotFound(_)), "{gone}");
        assert!(gone.to_string().contains("Workspace ID"), "{gone}");
        let bad = p.error(400, None, r#"{"type":"error","error":{"type":"invalid_request_error","message":"anthropic-workspace-id header must be a valid workspace ID."}}"#);
        assert!(bad.to_string().contains("Workspace ID"), "{bad}");
    }

    /// The models that check thinking blocks sent back are asked to say what
    /// they changed; a refusal for a block bound to another prefix is sent
    /// once more with such blocks dropped, and the turn's later requests
    /// ask for that from the start. Nothing of it reaches another model.
    #[test]
    fn a_thinking_block_bound_elsewhere_is_dropped_on_a_second_attempt_and_never_ends_the_conversation(
    ) {
        let refusal = r#"{"type":"error","error":{"type":"invalid_request_error","message":"messages.7.content.0: Invalid `signature` in `thinking` block. The block is bound to a different conversation. Remove the block, or set `thinking.block_binding.prefix_mismatch_behavior` to \"drop_block\"."}}"#;
        let p = Anthropic::new(
            zeroize::Zeroizing::new("k".into()),
            "claude-sonnet-5-5".into(),
        );
        let first = p.request(&turn());
        assert!(
            first
                .headers
                .contains(&("anthropic-beta".into(), BINDING_BETA.into())),
            "the answer says what was changed"
        );
        assert!(
            first.body.get("thinking").is_none(),
            "the model's own thinking settings until a block is refused"
        );
        assert!(p.recover(400, r#"{"type":"error","error":{"type":"invalid_request_error","message":"max_tokens: too large"}}"#, &first).is_none(), "another refusal is not sent again");
        let again = p.recover(400, refusal, &first).expect("sent again");
        assert_eq!(
            again.body["thinking"],
            json!({ "type": "adaptive", "block_binding": { "prefix_mismatch_behavior": "drop_block" } })
        );
        assert!(
            again
                .headers
                .contains(&("anthropic-beta".into(), BINDING_BETA.into())),
            "block_binding needs its beta header"
        );
        assert_eq!(
            again.body["messages"], first.body["messages"],
            "nothing else is changed"
        );
        assert!(p.recover(400, refusal, &again).is_none(), "once");
        assert_eq!(
            p.request(&turn()).body["thinking"],
            again.body["thinking"],
            "the turn's later requests drop such blocks from the start"
        );

        let older = Anthropic::new(zeroize::Zeroizing::new("k".into()), "claude-opus-5".into());
        let r = older.request(&turn());
        assert!(
            !r.headers.iter().any(|(_, v)| v == BINDING_BETA) && r.body.get("thinking").is_none(),
            "a model that checks nothing is sent nothing of it"
        );
        assert!(older.recover(400, refusal, &r).is_none());
        assert!(
            p.error(400, None, refusal)
                .to_string()
                .contains("bound to a different conversation"),
            "said as it was, should the second attempt fail too"
        );
    }

    /// What the API changed in the request is read from the start of the
    /// stream and kept for the log: where and why, never what.
    #[test]
    fn what_the_api_changed_in_the_request_is_read_from_the_stream() {
        let stream = concat!(
            "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":5},\"input_transformations\":[{\"type\":\"thinking_block_dropped\",\"path\":\"messages.7.content.0\",\"reason\":\"prefix_binding_mismatch\"}]}}\n\n",
            "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":1}}\n\n",
        );
        let mut p = Parser::default();
        p.feed(stream.as_bytes()).unwrap();
        assert_eq!(
            p.transformed,
            ["thinking_block_dropped at messages.7.content.0 (prefix_binding_mismatch)"]
        );
        let mut quiet = Parser::default();
        quiet.feed(b"event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":5},\"input_transformations\":[]}}\n\n").unwrap();
        assert!(quiet.transformed.is_empty());
    }

    /// An answer kept with nothing left in it is still sent as a turn.
    #[test]
    fn an_empty_answer_is_sent_as_a_turn_the_api_takes() {
        let mut t = turn();
        t.messages = vec![
            Message::User { text: "hi".into() },
            Message::Assistant {
                text: String::new(),
                calls: vec![],
                native: None,
                provider: "anthropic".into(),
            },
            Message::User {
                text: "again".into(),
            },
        ];
        let r = Anthropic::new(
            zeroize::Zeroizing::new("k".into()),
            "claude-opus-5-5".into(),
        )
        .request(&t);
        assert_eq!(
            r.body["messages"][1]["content"],
            json!([{ "type": "text", "text": "(no answer)" }])
        );
    }

    // An empty list of blocks, kept from a reply that had nothing in it,
    // is sent as a turn the API takes: sent as it was, the API refused the
    // request and every question after it until the chat was cleared.
    #[test]
    fn an_answer_kept_with_no_blocks_at_all_is_sent_as_a_turn_the_api_takes() {
        let p = Anthropic::new(
            zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
            "claude-opus-5-5".into(),
        );
        let turn = Turn {
            system: String::new(),
            messages: vec![
                Message::User { text: "hi".into() },
                Message::Assistant {
                    text: String::new(),
                    calls: Vec::new(),
                    native: Some(json!([])),
                    provider: "anthropic".into(),
                },
                Message::User {
                    text: "again".into(),
                },
            ],
            tools: Vec::new(),
            max_tokens: 100,
        };
        let body = p.request(&turn).body;
        assert_eq!(
            body["messages"][1]["content"],
            json!([{ "type": "text", "text": "(no answer)" }])
        );
        // And a reply with nothing in it is not kept as an empty list.
        let mut parser = p.parser();
        parser
            .feed(b"event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":1}}}\n\nevent: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"}}\n\n")
            .unwrap();
        let r = parser.finish().unwrap();
        assert_eq!(r.native, None);
        assert!(r.text.is_empty() && r.calls.is_empty());
    }

    // A stream is whole only when it gave its stop reason.
    #[test]
    fn a_stream_that_closes_without_a_stop_reason_is_a_connection_cut_not_an_answer() {
        let p = Anthropic::new(
            zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
            "claude-opus-5-5".into(),
        );
        let mut parser = p.parser();
        parser
            .feed(b"event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\nevent: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"SW1 is\"}}\n\n")
            .unwrap();
        let cut = parser.finish().unwrap_err();
        assert!(
            matches!(cut, ProviderError::Network(_)) && cut.passes(),
            "{cut:?}"
        );
        // The window's end is a stop reason of its own.
        let mut parser = p.parser();
        parser
            .feed(b"event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"model_context_window_exceeded\"}}\n\n")
            .unwrap();
        assert_eq!(parser.finish().unwrap().stop, Stop::WindowFull);
    }

    #[test]
    fn what_may_pass_is_told_from_what_will_not() {
        let p = Anthropic::new(
            zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
            "claude-opus-5-5".into(),
        );
        for status in [500, 502, 503, 504, 529] {
            let e = p.error(status, None, "{}");
            assert!(
                matches!(e, ProviderError::Overloaded(_)) && e.passes(),
                "{status}: {e:?}"
            );
        }
        assert!(p.error(429, Some(3), "{\"type\":\"error\",\"error\":{\"type\":\"rate_limit_error\",\"message\":\"slow down\"}}").passes());
        // The organization's spend limit answers 429 too, and no wait ends it.
        let spent = p.error(429, None, "{\"type\":\"error\",\"error\":{\"type\":\"rate_limit_error\",\"message\":\"limit reached\",\"details\":{\"error_code\":\"enforced_spend_limit_reached\"}}}");
        assert!(
            matches!(spent, ProviderError::Billing(_)) && !spent.passes(),
            "{spent:?}"
        );
        let long = p.error(400, None, "{\"type\":\"error\",\"error\":{\"type\":\"invalid_request_error\",\"message\":\"prompt is too long: 250000 tokens > 200000 maximum\"}}");
        assert!(
            matches!(long, ProviderError::TooLong(_)) && !long.passes(),
            "{long:?}"
        );
        assert!(matches!(
            p.error(413, None, "{}"),
            ProviderError::TooLong(_)
        ));
        assert!(!p.error(401, None, "{}").passes() && !p.error(400, None, "{}").passes());
    }

    // The fallback past a declined answer is asked for on every model the
    // documentation gives one, the newest included, and on no other.
    #[test]
    fn the_fallback_is_asked_for_where_the_model_has_one() {
        let with = |model: &str| {
            let p = Anthropic::new(
                zeroize::Zeroizing::new("sk-ant-api03-FIXTUREfixtureFIXTUREfixture".into()),
                model.into(),
            );
            let turn = Turn {
                system: String::new(),
                messages: vec![Message::User { text: "hi".into() }],
                tools: Vec::new(),
                max_tokens: 100,
            };
            p.request(&turn).body["fallbacks"].clone()
        };
        for model in [
            "claude-fable-5-2",
            "claude-mythos-5-2",
            "claude-fable-5-1",
            "claude-opus-5-5",
            "claude-opus-5",
            "claude-sonnet-5-5",
        ] {
            assert_eq!(with(model), json!("default"), "{model}");
        }
        for model in ["claude-haiku-5-5", "claude-haiku-4-5", "claude-opus-4-8"] {
            assert_eq!(with(model), Value::Null, "{model}");
        }
    }

    #[test]
    fn errors_are_said_in_words() {
        let p = Anthropic::new(
            zeroize::Zeroizing::new("k".into()),
            "claude-opus-5-5".into(),
        );
        assert!(matches!(p.error(401, None, r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#), ProviderError::BadKey(_)));
        assert!(matches!(p.error(400, None, r#"{"type":"error","error":{"type":"invalid_request_error","message":"Your credit balance is too low"}}"#), ProviderError::Billing(_)));
        assert!(matches!(
            p.error(
                404,
                None,
                r#"{"type":"error","error":{"type":"not_found_error","message":"model: x"}}"#
            ),
            ProviderError::ModelNotFound(_)
        ));
        assert_eq!(
            p.error(
                429,
                Some(12),
                r#"{"type":"error","error":{"type":"rate_limit_error","message":"slow down"}}"#
            )
            .to_string(),
            "Rate limited: slow down Try again in 12 seconds."
        );
        assert!(matches!(
            p.error(
                529,
                None,
                r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#
            ),
            ProviderError::Overloaded(_)
        ));
    }
}
