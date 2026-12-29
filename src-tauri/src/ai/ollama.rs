//! Ollama, on this machine or the engineer's network: `POST
//! {base}/api/chat`, streamed as one JSON object a line, with tools.
//!
//! As documented (checked 2026-10-25): tools in the `function` shape, tool
//! calls arriving whole in `message.tool_calls` (arguments as an object,
//! no id — one is made here), results sent back as `role: tool` with the
//! `tool_name`, the last line `done: true` with `prompt_eval_count` and
//! `eval_count`. Models from `GET /api/tags`; whether one calls tools from
//! `POST /api/show`, whose `capabilities` lists `tools`. No key. The
//! context window is `options.num_ctx`; without it Ollama uses its own
//! default (4096 tokens in its FAQ) and cuts what does not fit.

use serde_json::{json, Value};

use super::provider::*;
use crate::mcp::redact;

pub const DEFAULT_BASE: &str = "http://localhost:11434";

/// Models known to call tools well, to suggest when the chosen one cannot.
pub const TOOL_MODELS: &str = "qwen3, llama3.1, mistral-small3.1 or gpt-oss";

/// The context window asked of Ollama, in tokens, until another is set.
/// Ollama's own default is a few thousand tokens, which the system prompt
/// and the tool list alone exceed; it then drops the start of the request
/// without saying so.
pub const DEFAULT_NUM_CTX: u32 = 65_536;

/// The smallest and largest context length the setting accepts.
pub const MIN_NUM_CTX: u32 = 2_048;
pub const MAX_NUM_CTX: u32 = 1_048_576;

/// How to turn Ollama's cloud off, as Ollama documents it (its FAQ,
/// checked 2026-12-17): `disable_ollama_cloud` in `~/.ollama/server.json`
/// or `OLLAMA_NO_CLOUD=1`, then a restart. That also turns off its cloud
/// models and its web search.
pub const CLOUD_OFF: &str = "To keep Ollama itself on this computer, turn its cloud off: set \"disable_ollama_cloud\": true in ~/.ollama/server.json (or start Ollama with OLLAMA_NO_CLOUD=1) and restart Ollama. That also turns off its cloud models and its web search.";

/// Whether a model name marks a model Ollama runs in its own cloud rather
/// than on the computer it is asked on: a tag of `cloud`, or one ending
/// `-cloud` (`gpt-oss:120b-cloud`).
pub fn is_cloud_model(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    n.ends_with(":cloud") || n.ends_with("-cloud")
}

pub struct Ollama {
    pub model: String,
    pub base: String,
    /// The context window asked for with every request (`options.num_ctx`).
    pub num_ctx: u32,
}

impl Ollama {
    fn base(&self) -> &str {
        self.base.trim_end_matches('/')
    }

    /// Where the address is the unspecified one (`0.0.0.0` or `[::]`), the
    /// same address on loopback, to suggest in its place.
    fn listening_address_instead(&self) -> Option<String> {
        let mut url = reqwest::Url::parse(self.base()).ok()?;
        let host = url
            .host_str()?
            .trim_start_matches('[')
            .trim_end_matches(']');
        let loopback = match host.parse::<std::net::IpAddr>().ok()? {
            std::net::IpAddr::V4(ip) if ip.is_unspecified() => "127.0.0.1",
            std::net::IpAddr::V6(ip) if ip.is_unspecified() => "[::1]",
            _ => return None,
        };
        url.set_host(Some(loopback)).ok()?;
        Some(url.as_str().trim_end_matches('/').to_string())
    }

    pub fn tags_url(&self) -> String {
        format!("{}/api/tags", self.base())
    }

    pub fn show_url(&self) -> String {
        format!("{}/api/show", self.base())
    }
}

impl Provider for Ollama {
    fn id(&self) -> &'static str {
        "ollama"
    }

    fn first_byte(&self) -> std::time::Duration {
        LOCAL_FIRST_BYTE
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn request(&self, turn: &Turn) -> HttpRequest {
        let mut messages = vec![json!({ "role": "system", "content": turn.system })];
        for m in &turn.messages {
            match m {
                Message::User { text } => messages.push(json!({ "role": "user", "content": text })),
                Message::Assistant { text, calls, .. } => {
                    let mut msg = json!({ "role": "assistant", "content": text });
                    if !calls.is_empty() {
                        msg["tool_calls"] = Value::Array(calls.iter().map(|c| json!({ "function": { "name": c.name, "arguments": c.arguments } })).collect());
                    }
                    messages.push(msg);
                }
                Message::Tools { results } => {
                    for r in results {
                        messages.push(
                            json!({ "role": "tool", "content": r.content, "tool_name": r.name }),
                        );
                    }
                }
            }
        }
        HttpRequest {
            url: format!("{}/api/chat", self.base()),
            headers: Vec::new(),
            body: json!({
                "model": self.model,
                "messages": messages,
                "tools": turn.tools.iter().map(|t| json!({ "type": "function", "function": { "name": t.name, "description": t.description, "parameters": t.schema } })).collect::<Vec<_>>(),
                "stream": true,
                "options": { "num_predict": turn.max_tokens, "num_ctx": self.num_ctx },
            }),
        }
    }

    fn parser(&self) -> Box<dyn StreamParser> {
        Box::new(Parser::default())
    }

    fn error(&self, status: u16, _retry_after: Option<u64>, body: &str) -> ProviderError {
        let message = error_message(body);
        let lower = message.to_ascii_lowercase();
        if lower.contains("does not support tools") {
            return ProviderError::NoTools(format!("The Ollama model {} cannot call tools, which the chat needs to read your project. Pull a model that can — {TOOL_MODELS} — and choose it in Settings → AI.", self.model));
        }
        match status {
            404 => ProviderError::ModelNotFound(format!(
                "{} is not on this Ollama ({message}). Run `ollama pull {}` first.",
                self.model, self.model
            )),
            429 => ProviderError::RateLimited {
                retry_after: None,
                message,
            },
            500..=599 => ProviderError::Overloaded(message),
            _ => ProviderError::Other(format!("Ollama answered {status}: {message}")),
        }
    }

    fn unreachable(&self, e: &str) -> ProviderError {
        match self.listening_address_instead() {
            Some(instead) => ProviderError::NotRunning(format!(
                "Ollama is not answering at {} ({e}). That is the address Ollama listens on, not one to reach it at, and not every system connects to it: for an Ollama on this computer use {instead} in Settings → AI.",
                self.base()
            )),
            None => ProviderError::NotRunning(format!("Ollama is not answering at {} ({e}). Start it (the Ollama app, or `ollama serve`) and try again.", self.base())),
        }
    }
}

#[derive(Default)]
struct Parser {
    nd: NdJson,
    text: String,
    calls: Vec<ToolCall>,
    usage: Usage,
    done_reason: Option<String>,
    failed: Option<ProviderError>,
    /// The line with `done: true` arrived: the answer was sent whole.
    done: bool,
}

impl StreamParser for Parser {
    fn feed(&mut self, chunk: &[u8]) -> Result<Vec<Delta>, ProviderError> {
        let mut out = Vec::new();
        for line in self.nd.feed(chunk) {
            if let Some(e) = line["error"].as_str() {
                self.failed = Some(ProviderError::Other(redact::shapes_only(e)));
                continue;
            }
            if let Some(t) = line["message"]["content"]
                .as_str()
                .filter(|t| !t.is_empty())
            {
                self.text.push_str(t);
                out.push(Delta::Text(t.to_string()));
            }
            for tc in line["message"]["tool_calls"]
                .as_array()
                .into_iter()
                .flatten()
            {
                let name = tc["function"]["name"].as_str().unwrap_or("").to_string();
                out.push(Delta::CallStarted(name.clone()));
                let arguments = match &tc["function"]["arguments"] {
                    Value::String(s) => serde_json::from_str(s)
                        .unwrap_or_else(|_| json!({ "__invalid_json": true })),
                    v => v.clone(),
                };
                let id = format!("call_{}", self.calls.len());
                self.calls.push(ToolCall {
                    id,
                    name,
                    arguments,
                });
            }
            if line["done"] == true {
                self.done = true;
                self.usage = Usage {
                    input_tokens: line["prompt_eval_count"].as_u64().unwrap_or(0),
                    output_tokens: line["eval_count"].as_u64().unwrap_or(0),
                    ..Default::default()
                };
                self.done_reason = line["done_reason"].as_str().map(str::to_string);
            }
        }
        Ok(out)
    }

    fn finish(self: Box<Self>) -> Result<TurnResult, ProviderError> {
        if let Some(e) = self.failed {
            return Err(e);
        }
        if !self.done {
            return Err(ended_early("ollama"));
        }
        let stop = match self.done_reason.as_deref() {
            Some("length") => Stop::MaxTokens,
            _ if !self.calls.is_empty() => Stop::ToolUse,
            _ => Stop::EndTurn,
        };
        Ok(TurnResult {
            text: self.text,
            calls: self.calls,
            native: None,
            usage: self.usage,
            stop,
        })
    }
}

/// The model names `/api/tags` lists.
pub fn models_from(v: &Value) -> Vec<(String, String)> {
    v["models"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| {
                    Some((
                        m["name"].as_str()?.to_string(),
                        m["details"]["parameter_size"]
                            .as_str()
                            .unwrap_or("")
                            .to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The most context a model can hold, from what Ollama says of it
/// (`model_info`, under the name of the model's own architecture).
pub fn most_context(show: &Value) -> Option<u64> {
    show["model_info"]
        .as_object()?
        .iter()
        .find(|(k, _)| k.ends_with(".context_length"))
        .and_then(|(_, v)| v.as_u64())
}

/// Whether the model calls tools, as Ollama's own listing says.
pub fn calls_tools(show: &Value) -> Option<bool> {
    show["capabilities"]
        .as_array()
        .map(|c| c.iter().any(|x| x == "tools"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // The last line of an answer says it is done; a stream that closes
    // before it was cut on the way.
    #[test]
    fn a_stream_that_closes_before_done_is_a_connection_cut_not_an_answer() {
        let mut p = Parser::default();
        p.feed(b"{\"message\":{\"role\":\"assistant\",\"content\":\"SW1 is\"},\"done\":false}\n")
            .unwrap();
        let cut = Box::new(p).finish().unwrap_err();
        assert!(
            matches!(cut, ProviderError::Network(_)) && cut.passes(),
            "{cut:?}"
        );
        let mut p = Parser::default();
        p.feed(b"{\"message\":{\"role\":\"assistant\",\"content\":\"SW1.\"},\"done\":false}\n{\"message\":{\"role\":\"assistant\",\"content\":\"\"},\"done\":true}\n")
            .unwrap();
        assert_eq!(Box::new(p).finish().unwrap().text, "SW1.");
    }

    #[test]
    fn a_request_is_the_documented_shape() {
        let p = Ollama {
            model: "qwen3".into(),
            base: "http://localhost:11434/".into(),
            num_ctx: DEFAULT_NUM_CTX,
        };
        let turn = Turn {
            system: "sys".into(),
            messages: vec![
                Message::User { text: "hi".into() },
                Message::Assistant {
                    text: String::new(),
                    calls: vec![ToolCall {
                        id: "call_0".into(),
                        name: "get_device".into(),
                        arguments: json!({ "target": "SW1" }),
                    }],
                    native: None,
                    provider: "ollama".into(),
                },
                Message::Tools {
                    results: vec![ToolResult {
                        id: "call_0".into(),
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
            max_tokens: 4000,
        };
        let r = p.request(&turn);
        assert_eq!(r.url, "http://localhost:11434/api/chat");
        assert!(r.headers.is_empty());
        assert_eq!(
            r.body["messages"][2]["tool_calls"][0]["function"]["arguments"]["target"],
            "SW1"
        );
        assert_eq!(
            r.body["messages"][3],
            json!({ "role": "tool", "content": "ok", "tool_name": "get_device" })
        );
    }

    #[test]
    fn a_stream_with_a_call_and_the_closing_counts_reads_back_whole() {
        let stream = b"{\"message\":{\"role\":\"assistant\",\"content\":\"Let me check.\"},\"done\":false}\n{\"message\":{\"role\":\"assistant\",\"content\":\"\",\"tool_calls\":[{\"function\":{\"name\":\"get_device\",\"arguments\":{\"target\":\"SW1\"}}}]},\"done\":false}\n{\"message\":{\"role\":\"assistant\",\"content\":\"\"},\"done\":true,\"done_reason\":\"stop\",\"prompt_eval_count\":169,\"eval_count\":15}\n";
        let mut p: Box<dyn StreamParser> = Box::new(Parser::default());
        for chunk in stream.chunks(7) {
            p.feed(chunk).unwrap();
        }
        let r = p.finish().unwrap();
        assert_eq!(r.text, "Let me check.");
        assert_eq!(r.calls[0].arguments["target"], "SW1");
        assert_eq!(r.stop, Stop::ToolUse);
        assert_eq!(
            r.usage,
            Usage {
                input_tokens: 169,
                output_tokens: 15,
                ..Default::default()
            }
        );
    }

    /// `0.0.0.0` is where an Ollama started with `OLLAMA_HOST=0.0.0.0`
    /// listens, and is often copied into the address to reach it. Windows
    /// refuses to connect to it, so the failure says what to use instead.
    #[test]
    fn an_address_ollama_listens_on_is_said_to_be_one_to_listen_on_only() {
        for (base, instead) in [
            ("http://0.0.0.0:11434", "http://127.0.0.1:11434"),
            ("http://[::]:11434/", "http://[::1]:11434"),
        ] {
            let p = Ollama {
                model: "llama2".into(),
                base: base.into(),
                num_ctx: DEFAULT_NUM_CTX,
            };
            let said = p
                .unreachable("The requested address is not valid in its context.")
                .to_string();
            assert!(
                said.contains("Ollama is not answering")
                    && said.contains(&format!("use {instead}")),
                "{said}"
            );
        }
    }

    #[test]
    fn a_model_without_tools_and_one_not_pulled_are_said_plainly() {
        let p = Ollama {
            model: "llama2".into(),
            base: DEFAULT_BASE.into(),
            num_ctx: DEFAULT_NUM_CTX,
        };
        assert!(p
            .error(
                400,
                None,
                r#"{"error":"registry.ollama.ai/library/llama2:latest does not support tools"}"#
            )
            .to_string()
            .contains("cannot call tools"));
        assert!(p
            .error(
                404,
                None,
                r#"{"error":"model \"llama2\" not found, try pulling it first"}"#
            )
            .to_string()
            .contains("ollama pull llama2"));
        assert!(p
            .unreachable("connection refused")
            .to_string()
            .contains("Ollama is not answering"));
        assert!(
            !p.unreachable("connection refused")
                .to_string()
                .contains("listens on"),
            "an address to reach is not questioned"
        );
        assert_eq!(
            calls_tools(&json!({ "capabilities": ["completion", "tools"] })),
            Some(true)
        );
        assert_eq!(
            calls_tools(&json!({ "capabilities": ["completion"] })),
            Some(false)
        );
    }
}
