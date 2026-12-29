//! One shape for every model provider: a conversation in, a streamed turn
//! out, with tool calls.
//!
//! A provider is a [`Provider`]: it builds the HTTP request for a turn
//! ([`Provider::request`], pure, so a test can read the exact body it
//! would send) and reads its own stream ([`StreamParser`]). Sending is
//! common ([`send`]): from Rust only, redirects refused, the key in a
//! header and nowhere else, every text in the conversation through the
//! redaction gate first ([`outbound`]). The page never sees a key, a
//! request or a provider's raw reply.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::mcp::redact;

/// A tool the model may call: the MCP tool list, as each provider spells
/// it.
#[derive(Debug, Clone)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    pub schema: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolResult {
    pub id: String,
    pub name: String,
    pub content: String,
    pub is_error: bool,
}

/// One message of a conversation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "role")]
pub enum Message {
    User {
        text: String,
    },
    /// What the model said. `native` is the provider's own form of it
    /// (Anthropic's content blocks with their thinking and signatures,
    /// OpenAI's output items with their reasoning), sent back as it came
    /// when the conversation goes on with the same provider.
    Assistant {
        text: String,
        calls: Vec<ToolCall>,
        native: Option<Value>,
        provider: String,
    },
    Tools {
        results: Vec<ToolResult>,
    },
}

/// What one turn asks for.
#[derive(Debug, Clone)]
pub struct Turn {
    pub system: String,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolDef>,
    pub max_tokens: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    /// Every prompt token, the cache's included.
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Of `input_tokens`, those read from the provider's prompt cache and
    /// those written to it.
    #[serde(default)]
    pub cache_read_tokens: u64,
    #[serde(default)]
    pub cache_write_tokens: u64,
    /// What it cost in millionths of a dollar, where the price is known.
    #[serde(default)]
    pub cost_micros: Option<u64>,
}

impl Usage {
    /// Two requests' usage together; the cost is known only if both are.
    pub fn add(&mut self, o: &Usage) {
        self.input_tokens += o.input_tokens;
        self.output_tokens += o.output_tokens;
        self.cache_read_tokens += o.cache_read_tokens;
        self.cache_write_tokens += o.cache_write_tokens;
        self.cost_micros = match (self.cost_micros, o.cost_micros) {
            (Some(a), Some(b)) => Some(a + b),
            _ => None,
        };
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    EndTurn,
    ToolUse,
    MaxTokens,
    /// The conversation and the answer together reached the end of the
    /// model's context window, and the answer was cut there.
    WindowFull,
    Refused(String),
    Other(String),
}

/// A turn, read to its end.
#[derive(Debug, Clone)]
pub struct TurnResult {
    pub text: String,
    pub calls: Vec<ToolCall>,
    pub native: Option<Value>,
    pub usage: Usage,
    pub stop: Stop,
}

/// Why a provider could not answer, in words a person can act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderError {
    BadKey(String),
    Billing(String),
    ModelNotFound(String),
    NotRunning(String),
    RateLimited {
        retry_after: Option<u64>,
        message: String,
    },
    Overloaded(String),
    NoTools(String),
    Network(String),
    /// The request is longer than the model reads at once.
    TooLong(String),
    Other(String),
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProviderError::BadKey(m) => write!(
                f,
                "The API key was refused: {m} Paste a working key in Settings → AI → AI providers."
            ),
            ProviderError::Billing(m) => {
                write!(f, "The provider account has no credit or quota left: {m}")
            }
            ProviderError::ModelNotFound(m) => write!(
                f,
                "That model is not available: {m} Choose another in Settings → AI."
            ),
            ProviderError::NotRunning(m) => write!(f, "{m}"),
            ProviderError::RateLimited {
                retry_after: Some(s),
                message,
            } => write!(f, "Rate limited: {message} Try again in {s} seconds."),
            ProviderError::RateLimited {
                retry_after: None,
                message,
            } => write!(f, "Rate limited: {message} Try again in a minute."),
            ProviderError::Overloaded(m) => write!(
                f,
                "The provider is overloaded or failing right now: {m} Try again shortly."
            ),
            ProviderError::NoTools(m) => write!(f, "{m}"),
            ProviderError::Network(m) => write!(f, "Could not reach the provider: {m}"),
            ProviderError::TooLong(m) => write!(
                f,
                "The conversation is longer than the model can read at once: {m} Clear the conversation (the bin above) and ask again."
            ),
            ProviderError::Other(m) => write!(f, "{m}"),
        }
    }
}

/// Something a turn's stream produced, for the panel as it arrives.
#[derive(Debug, Clone, PartialEq)]
pub enum Delta {
    Text(String),
    /// A tool call has started (its arguments may still be arriving).
    CallStarted(String),
}

/// A provider's own stream, read chunk by chunk.
pub trait StreamParser: Send {
    fn feed(&mut self, chunk: &[u8]) -> Result<Vec<Delta>, ProviderError>;
    fn finish(self: Box<Self>) -> Result<TurnResult, ProviderError>;
}

/// The request, as it would go on the wire.
#[derive(Debug, Clone)]
pub struct HttpRequest {
    pub url: String,
    /// Headers, the key's among them; never logged, never shown.
    pub headers: Vec<(String, String)>,
    pub body: Value,
}

pub trait Provider: Send + Sync {
    /// `anthropic`, `openai`, `ollama`.
    fn id(&self) -> &'static str;
    fn model(&self) -> &str;
    fn request(&self, turn: &Turn) -> HttpRequest;
    fn parser(&self) -> Box<dyn StreamParser>;
    /// What an HTTP error with this status and body means.
    fn error(&self, status: u16, retry_after: Option<u64>, body: &str) -> ProviderError;
    /// The request to send once more after this refusal, where the
    /// provider offers a way past it; asked once per request.
    fn recover(&self, _status: u16, _body: &str, _sent: &HttpRequest) -> Option<HttpRequest> {
        None
    }
    /// What failing to connect means (Ollama: it is not running).
    fn unreachable(&self, e: &str) -> ProviderError {
        ProviderError::Network(e.to_string())
    }
    /// How long the first byte of a reply may take. A model on this
    /// computer reads the whole request before it answers anything, which
    /// takes minutes on a slow one, and says so here.
    fn first_byte(&self) -> Duration {
        FIRST_BYTE
    }
}

/// Whether a provider's refusal says the request is longer than the
/// model's context. Anthropic documents the words "prompt is too long"
/// for it (a 400) and status 413 for a request too large in bytes;
/// OpenAI's code is `context_length_exceeded`; a local server says it in
/// its own words. A message taken for one by mistake costs one smaller
/// request, and the same refusal then ends the turn as it would have.
pub fn says_too_long(status: u16, code: &str, message: &str) -> bool {
    let m = message.to_ascii_lowercase();
    status == 413
        || code == "context_length_exceeded"
        || code == "request_too_large"
        || ((400..500).contains(&status)
            && [
                "prompt is too long",
                "context length",
                "context window",
                "maximum context",
                "too many tokens",
            ]
            .iter()
            .any(|w| m.contains(w)))
}

/// What a stream that closed before its end mark is reported as: the
/// connection was cut on the way, so the same request is worth sending
/// again. An answer taken from such a stream would be a sentence, or a
/// tool call, cut at whatever byte the connection died on.
pub fn ended_early(provider: &str) -> ProviderError {
    ProviderError::Network(format!(
        "{provider}'s answer stopped before its end, as a connection cut on the way does."
    ))
}

/// `turn` with everything in it through the redaction gate: what the
/// engineer typed, what tools returned (already gated once on their way
/// out of the tool; the second pass costs nothing and catches a secret
/// typed into the question), and what the model itself wrote, which goes
/// back whole at every question and to another provider after a change
/// of provider.
///
/// A call's arguments are gated value by value. The provider's own blocks
/// cannot be edited, since a thinking block is signed and a reasoning item
/// encrypted: they go back as they came while the gate finds nothing to
/// remove in what they say, and where it does the message goes in its
/// plain form instead, the gated text and calls.
pub fn outbound(turn: &Turn, secrets: &redact::Secrets) -> Turn {
    let messages = turn
        .messages
        .iter()
        .map(|m| gate_message(m, secrets))
        .collect();
    Turn {
        system: turn.system.clone(),
        messages,
        tools: turn.tools.clone(),
        max_tokens: turn.max_tokens,
    }
}

/// One message through the gate, as [`outbound`] sends it. A message the
/// chat keeps has been through it already, so this leaves it as it is
/// unless the gate has learnt something since (a login saved, the vault
/// unlocked).
///
/// Only what a tool returned is gated with `secrets` as they are, tags
/// included. What the engineer typed and what the model wrote, its calls'
/// arguments too, are gated with the mark alone: a tag on a value the
/// model guessed, compared with the tag on the device's, would tell the
/// model its guess was right.
pub fn gate_message(m: &Message, secrets: &redact::Secrets) -> Message {
    let written = secrets.untagged();
    let gate = |t: &str| redact::gate(t, &written).unwrap_or_else(|_| redact::WITHHELD.to_string());
    let gate_result =
        |t: &str| redact::gate(t, secrets).unwrap_or_else(|_| redact::WITHHELD.to_string());
    match m {
        Message::User { text } => Message::User { text: gate(text) },
        Message::Assistant {
            text,
            calls,
            native,
            provider,
        } => Message::Assistant {
            text: gate(text),
            calls: calls
                .iter()
                .map(|c| ToolCall {
                    arguments: gated(&c.arguments, &gate),
                    ..c.clone()
                })
                .collect(),
            native: native.as_ref().filter(|n| unchanged_by(n, &gate)).cloned(),
            provider: provider.clone(),
        },
        Message::Tools { results } => Message::Tools {
            results: results
                .iter()
                .map(|r| ToolResult {
                    content: gate_result(&r.content),
                    ..r.clone()
                })
                .collect(),
        },
    }
}

/// Anthropic's thinking blocks, which are bound to everything before them.
pub fn is_thinking(block: &Value) -> bool {
    matches!(
        block["type"].as_str(),
        Some("thinking" | "redacted_thinking")
    )
}

/// `m` without the thinking blocks of Anthropic's own form, where it has
/// any: what is left of the message is unchanged, and where nothing is
/// left the message goes in its plain form.
pub fn without_thinking(m: &Message) -> Message {
    match m {
        Message::Assistant {
            text,
            calls,
            native: Some(Value::Array(blocks)),
            provider,
        } if provider == "anthropic" && blocks.iter().any(is_thinking) => {
            let rest: Vec<Value> = blocks.iter().filter(|b| !is_thinking(b)).cloned().collect();
            Message::Assistant {
                text: text.clone(),
                calls: calls.clone(),
                native: (!rest.is_empty()).then_some(Value::Array(rest)),
                provider: provider.clone(),
            }
        }
        other => other.clone(),
    }
}

/// `value` with every text in it through `gate`. Names stay: they are the
/// tool's own parameter names.
fn gated(value: &Value, gate: &dyn Fn(&str) -> String) -> Value {
    match value {
        Value::String(s) => Value::String(gate(s)),
        Value::Array(items) => Value::Array(items.iter().map(|v| gated(v, gate)).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(k, v)| (k.clone(), gated(v, gate)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// What a provider's own block carries that is not something the model
/// said: a signature, encrypted reasoning, identifiers and the block's own
/// labels. Never read as text, so a signature that happens to hold the
/// letters of a saved login does not count as one.
const NOT_TEXT: &[&str] = &[
    "signature",
    "data",
    "encrypted_content",
    "id",
    "call_id",
    "tool_use_id",
    "type",
    "name",
    "role",
    "status",
];

/// Whether `gate` leaves every text in a provider's own blocks as it is.
/// Arguments that arrive as JSON written into a string (OpenAI's) are read
/// as the values they hold.
fn unchanged_by(native: &Value, gate: &dyn Fn(&str) -> String) -> bool {
    match native {
        Value::String(s) => gate(s) == *s,
        Value::Array(items) => items.iter().all(|v| unchanged_by(v, gate)),
        Value::Object(fields) => fields.iter().all(|(k, v)| {
            if NOT_TEXT.contains(&k.as_str()) {
                return true;
            }
            match (k.as_str(), v) {
                ("arguments", Value::String(s)) => match serde_json::from_str::<Value>(s) {
                    Ok(inner) => unchanged_by(&inner, gate),
                    Err(_) => gate(s) == *s,
                },
                _ => unchanged_by(v, gate),
            }
        }),
        _ => true,
    }
}

/// The request a provider would send for `turn`, after the gate. The only
/// way a request is built.
pub fn outbound_request(
    provider: &dyn Provider,
    turn: &Turn,
    secrets: &redact::Secrets,
) -> HttpRequest {
    provider.request(&outbound(turn, secrets))
}

/// Whether an address is this computer's own: `localhost`, 127.0.0.0/8 or
/// `::1`. The rule by which the page says "on this computer" when it asks
/// where questions may go; `fixtures/this-computer-cases.json` holds the
/// two to each other.
pub fn is_this_computer(address: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(address) else {
        return false;
    };
    match url.host_str() {
        Some("localhost") => true,
        Some(host) => host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback()),
        None => false,
    }
}

/// Whether a request to `address` is made with no proxy at all. A request
/// to this computer goes to this computer: a proxy set for the machine
/// exempts nothing by itself, and would be handed, in clear, the question
/// meant for an Ollama the person was told is here.
fn skips_proxies(address: &str) -> bool {
    is_this_computer(address)
}

/// The HTTP client a call to `address` goes through: no redirects, a
/// connect limit, rustls, and the system's proxy for every address but
/// this computer's own.
pub fn client(address: &str) -> Result<reqwest::Client, ProviderError> {
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .user_agent(concat!("corelens-desktop-ai/", env!("CARGO_PKG_VERSION")));
    if skips_proxies(address) {
        builder = builder.no_proxy();
    }
    builder
        .build()
        .map_err(|e| ProviderError::Other(format!("The HTTP client could not start: {e}")))
}

fn retry_after(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    headers
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<f64>().ok())
        .map(|s| s.ceil().max(1.0) as u64)
}

/// The last exchange with each provider, whatever the call — a turn, the
/// model list, a connection test — for Settings → AI → Show last request.
/// The key is replaced before anything is kept: header values that carry
/// it are shown as `<redacted>`, and the key's own text is cut out of
/// whatever came back.
fn exchanges() -> &'static Mutex<HashMap<String, Value>> {
    static L: OnceLock<Mutex<HashMap<String, Value>>> = OnceLock::new();
    L.get_or_init(Default::default)
}

/// How much of an answer is kept.
pub(super) const KEPT: usize = 20_000;

fn is_secret_header(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "authorization" | "api-key" | "x-api-key" | "proxy-authorization"
    )
}

/// One call, as Show last request lists it. `status` is `None` while no
/// answer has come.
pub fn record(
    provider: &str,
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&Value>,
    status: Option<u16>,
    response: &str,
) {
    let secrets: Vec<&str> = headers
        .iter()
        .filter(|(k, _)| is_secret_header(k))
        .map(|(_, v)| v.strip_prefix("Bearer ").unwrap_or(v).trim())
        .filter(|v| v.len() >= 4)
        .collect();
    let mut shown: Vec<Value> = headers
        .iter()
        .map(|(k, v)| {
            let v = if is_secret_header(k) {
                if v.starts_with("Bearer ") {
                    "Bearer <redacted>".to_string()
                } else {
                    "<redacted>".to_string()
                }
            } else {
                v.clone()
            };
            serde_json::json!([k.to_ascii_lowercase(), v])
        })
        .collect();
    if body.is_some() {
        shown.insert(0, serde_json::json!(["content-type", "application/json"]));
    }
    // Redacted whole and cut after: a key cut in two is no longer found.
    let mut whole = response.to_string();
    for s in &secrets {
        whole = whole.replace(s, "<redacted>");
    }
    let whole = redact::as_config(&whole);
    let answer = redact::cut(&whole, KEPT);
    let cut = answer.len() < whole.len();
    let entry = serde_json::json!({
        "method": method,
        "url": url,
        "headers": shown,
        "body": body.cloned().unwrap_or(Value::Null),
        "status": status,
        "response": if cut { format!("{answer}\n… (cut at {KEPT} characters)") } else { answer },
    });
    #[cfg(test)]
    if let Ok(mut l) = exchanges_by_url().lock() {
        l.insert(url.to_string(), entry.clone());
    }
    if let Ok(mut l) = exchanges().lock() {
        l.insert(provider.to_string(), entry);
    }
}

/// Tests run side by side in one process, and many record under the same
/// provider: each reads back its own call by its fake server's address.
#[cfg(test)]
fn exchanges_by_url() -> &'static Mutex<HashMap<String, Value>> {
    static L: OnceLock<Mutex<HashMap<String, Value>>> = OnceLock::new();
    L.get_or_init(Default::default)
}

/// The last call recorded to `url`, whichever provider made it.
#[cfg(test)]
pub fn last_exchange_to(url: &str) -> Option<Value> {
    exchanges_by_url()
        .lock()
        .ok()
        .and_then(|l| l.get(url).cloned())
}

/// The last call recorded for `provider`.
pub fn last_exchange(provider: &str) -> Option<Value> {
    exchanges()
        .lock()
        .ok()
        .and_then(|l| l.get(provider).cloned())
}

/// How long one chunk of a stream may take to arrive.
pub const IDLE: Duration = Duration::from_secs(180);

/// How long the first byte of a cloud provider's reply may take. Its
/// stream opens as soon as the request is read, long before the model has
/// thought, so a request with nothing back after this went nowhere.
pub const FIRST_BYTE: Duration = Duration::from_secs(120);

/// How long the first byte may take from a model on this computer, which
/// reads the whole request, and may have to be loaded, before it answers.
pub const LOCAL_FIRST_BYTE: Duration = Duration::from_secs(900);

/// How many times one request is sent before its failure is reported.
pub const TRIES: u32 = 7;

/// The longest wait a provider may ask for and still be waited for. One
/// that asks for longer is reported at once, with the time it named.
pub const LONGEST_WAIT: u64 = 120;

/// One second of waiting between tries. A test's is short, so the whole
/// policy runs in a fraction of a second there.
#[cfg(not(test))]
const BEAT: Duration = Duration::from_secs(1);
#[cfg(test)]
const BEAT: Duration = Duration::from_millis(2);

impl ProviderError {
    /// Whether the same request, sent again a little later, may be
    /// answered: a rate limit, an overload or a server error, and a
    /// connection or a stream that failed. A refused key, an account out
    /// of credit, a model that is not there and a request the provider
    /// will not take never are.
    pub fn passes(&self) -> bool {
        matches!(
            self,
            ProviderError::RateLimited { .. }
                | ProviderError::Overloaded(_)
                | ProviderError::Network(_)
        )
    }

    /// The same failure in a few words, for the line that says a request
    /// is being sent again.
    pub fn briefly(&self) -> &'static str {
        match self {
            ProviderError::RateLimited { .. } => "The provider's rate limit was reached",
            ProviderError::Overloaded(_) => "The provider is overloaded or failing",
            ProviderError::Network(_) => "The connection to the provider failed",
            _ => "The provider did not answer",
        }
    }
}

/// Seconds to wait before a request is sent for the `attempt`th time
/// again (from 1): what the provider asked for where it said, and
/// otherwise 2, 4, 8, 16, 32 and then 60.
pub fn wait_before(attempt: u32, told: Option<u64>) -> u64 {
    match told {
        Some(s) => s.clamp(1, LONGEST_WAIT),
        None => (1u64 << attempt.clamp(1, 6)).min(60),
    }
}

/// A request that failed and is about to be sent again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    /// Which sending comes next, from 2, of [`TRIES`].
    pub attempt: u32,
    pub of: u32,
    pub seconds: u64,
    pub why: ProviderError,
    /// Part of the answer had already been handed on when it failed; what
    /// comes next starts that answer again.
    pub shown: bool,
}

impl Waiting {
    /// The line the panel shows while it waits.
    pub fn says(&self) -> String {
        format!(
            "{}. Trying again in {} second{} (attempt {} of {}).{}",
            self.why.briefly(),
            self.seconds,
            if self.seconds == 1 { "" } else { "s" },
            self.attempt,
            self.of,
            if self.shown {
                " The part of the answer that had arrived is asked for again."
            } else {
                ""
            }
        )
    }
}

/// Up to a quarter more than `wait`, so several copies that failed at the
/// same moment do not all come back at the same one.
fn jittered(wait: Duration) -> Duration {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| u64::from(d.subsec_nanos()))
        .unwrap_or(0);
    let quarter = (wait.as_millis() as u64 / 4).max(1);
    wait + Duration::from_millis(nanos % quarter)
}

/// Whether a request that failed may be sent again, asked after each wait:
/// what was allowed when the first sending left may have been taken back
/// while the request waited (local only turned on, another project
/// opened). The reason it may not is what the sender is told.
pub type MaySend<'a> = &'a (dyn Fn() -> Result<(), String> + Send + Sync);

/// [`send_patiently`], telling nobody of the waits.
pub async fn send(
    provider: &dyn Provider,
    turn: &Turn,
    secrets: &redact::Secrets,
    on_delta: &(dyn Fn(Delta) + Send + Sync),
    last_body: &(dyn Fn(&Value) + Send + Sync),
    may_send: MaySend<'_>,
) -> Result<TurnResult, ProviderError> {
    send_patiently(
        provider,
        turn,
        secrets,
        on_delta,
        last_body,
        &|_| {},
        may_send,
    )
    .await
}

/// Sends a turn and reads its stream, handing each delta to `on_delta`.
///
/// One rule for every failure that sending again may cure
/// ([`ProviderError::passes`]): a rate limit, an overload, a server error,
/// a connection that could not be made, a reply whose first byte did not
/// come, a stream that stopped, broke, carried the provider's own error or
/// ended without its end mark. The request is sent again, up to [`TRIES`]
/// times in all, waiting as the provider said (never more than
/// [`LONGEST_WAIT`] seconds) or a little longer each time, and `on_wait`
/// is told before each wait. A stream that failed after part of it was
/// handed on is read again from its start; `on_wait` says so, and whoever
/// showed that part drops it.
///
/// The waits add up to minutes, so `may_send` is asked after each one and
/// before the request goes again: where it says no, nothing more is sent
/// and its reason is the error.
pub async fn send_patiently(
    provider: &dyn Provider,
    turn: &Turn,
    secrets: &redact::Secrets,
    on_delta: &(dyn Fn(Delta) + Send + Sync),
    last_body: &(dyn Fn(&Value) + Send + Sync),
    on_wait: &(dyn Fn(&Waiting) + Send + Sync),
    may_send: MaySend<'_>,
) -> Result<TurnResult, ProviderError> {
    let mut req = outbound_request(provider, turn, secrets);
    last_body(&req.body);
    record(
        provider.id(),
        "POST",
        &req.url,
        &req.headers,
        Some(&req.body),
        None,
        "(no answer yet)",
    );
    let http = client(&req.url)?;
    let started = std::time::Instant::now();
    let mut recovered = false;
    let mut attempt = 0u32;
    loop {
        let shown = std::sync::atomic::AtomicBool::new(false);
        let handed = |d: Delta| {
            shown.store(true, std::sync::atomic::Ordering::Relaxed);
            on_delta(d);
        };
        let (error, told) = match once(
            provider,
            &http,
            &mut req,
            &mut recovered,
            &handed,
            last_body,
        )
        .await
        {
            Ok(result) => {
                crate::applog::verbose_with("ai", || {
                    format!(
                            "{} {}: answered in {} ms after {} failed sending(s), {} in / {} out tokens, {} tool call(s)",
                            provider.id(),
                            provider.model(),
                            started.elapsed().as_millis(),
                            attempt,
                            result.usage.input_tokens,
                            result.usage.output_tokens,
                            result.calls.len()
                        )
                });
                return Ok(result);
            }
            Err(failed) => failed,
        };
        attempt += 1;
        let told = told.or(match &error {
            ProviderError::RateLimited { retry_after, .. } => *retry_after,
            _ => None,
        });
        if !error.passes() || attempt >= TRIES || told.is_some_and(|s| s > LONGEST_WAIT) {
            crate::applog::warn(
                "ai",
                &format!(
                    "{} failed after {attempt} sending(s): {}",
                    provider.id(),
                    error.briefly()
                ),
            );
            return Err(error);
        }
        let seconds = wait_before(attempt, told);
        on_wait(&Waiting {
            attempt: attempt + 1,
            of: TRIES,
            seconds,
            why: error,
            shown: shown.load(std::sync::atomic::Ordering::Relaxed),
        });
        tokio::time::sleep(jittered(BEAT * seconds as u32)).await;
        if let Err(why) = may_send() {
            crate::applog::warn(
                "ai",
                &format!(
                    "{} was not sent again after {attempt} sending(s): it may no longer be sent",
                    provider.id()
                ),
            );
            return Err(ProviderError::Other(why));
        }
    }
}

/// One sending of `req` and the reading of its answer. A refusal the
/// provider offers a way past is sent once more, changed as it allows,
/// before this comes back. An error comes with the wait the provider
/// asked for, where it named one.
async fn once(
    provider: &dyn Provider,
    http: &reqwest::Client,
    req: &mut HttpRequest,
    recovered: &mut bool,
    on_delta: &(dyn Fn(Delta) + Sync),
    last_body: &(dyn Fn(&Value) + Send + Sync),
) -> Result<TurnResult, (ProviderError, Option<u64>)> {
    let response = loop {
        let body = serde_json::to_vec(&req.body)
            .map_err(|e| (ProviderError::Other(e.to_string()), None))?;
        let mut rb = http
            .post(&req.url)
            .header("content-type", "application/json");
        for (k, v) in &req.headers {
            rb = rb.header(k.as_str(), v.as_str());
        }
        let patience = provider.first_byte();
        let r = match tokio::time::timeout(patience, rb.body(body).send()).await {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => {
                let why = clean_error(&e);
                record(
                    provider.id(),
                    "POST",
                    &req.url,
                    &req.headers,
                    Some(&req.body),
                    None,
                    &format!("(no answer: {why})"),
                );
                return Err((provider.unreachable(&why), None));
            }
            Err(_) => {
                record(
                    provider.id(),
                    "POST",
                    &req.url,
                    &req.headers,
                    Some(&req.body),
                    None,
                    "(no answer: nothing came back)",
                );
                return Err((
                    ProviderError::Network(format!(
                        "{} did not start to answer within {} seconds.",
                        provider.id(),
                        patience.as_secs()
                    )),
                    None,
                ));
            }
        };
        let status = r.status().as_u16();
        if (200..300).contains(&status) {
            break r;
        }
        let wait = retry_after(r.headers());
        let text = r.text().await.unwrap_or_default();
        record(
            provider.id(),
            "POST",
            &req.url,
            &req.headers,
            Some(&req.body),
            Some(status),
            &text,
        );
        if !*recovered {
            if let Some(again) = provider.recover(status, &text, req) {
                *recovered = true;
                crate::applog::warn(
                    "ai",
                    &format!(
                        "{} answered HTTP {status}; sent again as it allows",
                        provider.id()
                    ),
                );
                *req = again;
                last_body(&req.body);
                continue;
            }
        }
        crate::applog::warn("ai", &format!("{} answered HTTP {status}", provider.id()));
        return Err((provider.error(status, wait, &text), wait));
    };
    let status = response.status().as_u16();
    let mut parser = provider.parser();
    let mut response = response;
    // The start of the stream, for Show last request. Kept well past what
    // is shown: `record` redacts it whole and cuts it after, by characters,
    // so a key across the place it is shown to is still found whole, and
    // a character the bytes end inside lies past the cut.
    let room = 4 * KEPT
        + 4096
        + req
            .headers
            .iter()
            .filter(|(k, _)| is_secret_header(k))
            .map(|(_, v)| v.len())
            .max()
            .unwrap_or(0);
    let mut head: Vec<u8> = Vec::new();
    let keep = |head: &[u8], note: &str| {
        record(
            provider.id(),
            "POST",
            &req.url,
            &req.headers,
            Some(&req.body),
            Some(status),
            &format!("{}{note}", String::from_utf8_lossy(head)),
        )
    };
    loop {
        match tokio::time::timeout(IDLE, response.chunk()).await {
            Err(_) => {
                keep(&head, "\n(the stream stopped)");
                return Err((
                    ProviderError::Network(format!(
                        "{} stopped sending for {} seconds.",
                        provider.id(),
                        IDLE.as_secs()
                    )),
                    None,
                ));
            }
            Ok(Err(e)) => {
                keep(&head, "\n(the stream broke)");
                return Err((ProviderError::Network(clean_error(&e)), None));
            }
            Ok(Ok(None)) => {
                keep(&head, "");
                break;
            }
            Ok(Ok(Some(chunk))) => {
                if head.len() < room {
                    head.extend_from_slice(&chunk[..chunk.len().min(room - head.len())]);
                }
                for d in parser.feed(&chunk).map_err(|e| (e, None))? {
                    on_delta(d);
                }
            }
        }
    }
    parser.finish().map_err(|e| (e, None))
}

/// A reqwest error as a sentence a person can act on: what happened, in
/// plain words, without the library's own text. That text, with what lay
/// under it, goes to the app's log, without the address it was sent to:
/// a provider's host can name an account or a resource, and the log
/// travels in a diagnostic bundle. No key is ever in a URL here (they go
/// in headers), and the shapes of keys are removed all the same.
pub fn clean_error(e: &reqwest::Error) -> String {
    log_failed("ai", e);
    let plain = if e.is_timeout() {
        "it took too long to answer"
    } else if certificate_refused(e) {
        // The library calls this a failure to connect, like a server that
        // is not there. It is the opposite: something answered, with a
        // certificate of its own or that of a proxy inspecting the way.
        "it answered, but its certificate was not accepted by this computer"
    } else if e.is_connect() {
        "nothing answered at that address: it is not running there, or this computer cannot reach it"
    } else if e.is_redirect() {
        "it sent the request on to another address too many times"
    } else if e.is_body() || e.is_decode() {
        "its answer could not be read"
    } else {
        "the request could not be sent"
    };
    plain.to_string()
}

/// The library's own words for a failed request, and what lay under them, in
/// the app's log and nowhere else.
pub(crate) fn log_failed(area: &str, e: &reqwest::Error) {
    crate::applog::warn(area, &redact::shapes_only(&for_log(e)));
}

/// Whether what lay under a failed request is a certificate the TLS
/// library would not accept: its own error for that, or, from another TLS
/// library, an error that says so.
pub(crate) fn certificate_refused(e: &reqwest::Error) -> bool {
    let mut under = std::error::Error::source(e);
    while let Some(cause) = under {
        if matches!(
            cause.downcast_ref::<rustls::Error>(),
            Some(rustls::Error::InvalidCertificate(_))
        ) || cause.to_string().to_lowercase().contains("certificate")
        {
            return true;
        }
        under = cause.source();
    }
    false
}

/// What the log gets of a failed request: the library's words and what lay
/// under them, with the address reduced to its scheme and path. The host,
/// its port and any query are left out.
fn for_log(e: &reqwest::Error) -> String {
    let mut raw = e.to_string();
    if let Some(url) = e.url() {
        raw = raw.replace(
            url.as_str(),
            &format!("{}://<host>{}", url.scheme(), url.path()),
        );
    }
    let mut under = std::error::Error::source(e);
    while let Some(cause) = under {
        raw.push_str(&format!(": {cause}"));
        under = cause.source();
    }
    raw
}

/// A GET to a provider, for its model list or a health check.
pub async fn get(
    provider: &dyn Provider,
    url: &str,
    headers: &[(String, String)],
) -> Result<Value, ProviderError> {
    let http = client(url)?;
    let mut rb = http.get(url);
    for (k, v) in headers {
        rb = rb.header(k.as_str(), v.as_str());
    }
    let r = tokio::time::timeout(Duration::from_secs(20), rb.send())
        .await
        .map_err(|_| {
            record(
                provider.id(),
                "GET",
                url,
                headers,
                None,
                None,
                "(no answer within 20 seconds)",
            );
            ProviderError::Network("no answer within 20 seconds".into())
        })?
        .map_err(|e| {
            let why = clean_error(&e);
            record(
                provider.id(),
                "GET",
                url,
                headers,
                None,
                None,
                &format!("(no answer: {why})"),
            );
            provider.unreachable(&why)
        })?;
    let status = r.status().as_u16();
    let wait = retry_after(r.headers());
    let text = r.text().await.unwrap_or_default();
    record(
        provider.id(),
        "GET",
        url,
        headers,
        None,
        Some(status),
        &text,
    );
    if !(200..300).contains(&status) {
        return Err(provider.error(status, wait, &text));
    }
    serde_json::from_str(&text)
        .map_err(|e| ProviderError::Other(format!("The provider's answer was not JSON: {e}")))
}

/// A POST that is not a turn: Ollama's `/api/show`, a Snowflake plan
/// library search.
pub async fn post_json(
    provider: &dyn Provider,
    url: &str,
    headers: &[(String, String)],
    body: &Value,
) -> Result<Value, ProviderError> {
    post_json_within(provider, url, headers, body, Duration::from_secs(20)).await
}

/// [`post_json`] with `wait_for` as long as the answer may take: loading a
/// model reads all of it from the disk.
pub async fn post_json_within(
    provider: &dyn Provider,
    url: &str,
    headers: &[(String, String)],
    body: &Value,
    wait_for: Duration,
) -> Result<Value, ProviderError> {
    let http = client(url)?;
    let mut rb = http.post(url).header("content-type", "application/json");
    for (k, v) in headers {
        rb = rb.header(k.as_str(), v.as_str());
    }
    let r = tokio::time::timeout(wait_for, rb.body(body.to_string()).send())
        .await
        .map_err(|_| {
            record(
                provider.id(),
                "POST",
                url,
                headers,
                Some(body),
                None,
                &format!("(no answer within {} seconds)", wait_for.as_secs()),
            );
            ProviderError::Network(format!("no answer within {} seconds", wait_for.as_secs()))
        })?
        .map_err(|e| {
            let why = clean_error(&e);
            record(
                provider.id(),
                "POST",
                url,
                headers,
                Some(body),
                None,
                &format!("(no answer: {why})"),
            );
            provider.unreachable(&why)
        })?;
    let status = r.status().as_u16();
    let wait = retry_after(r.headers());
    let text = r.text().await.unwrap_or_default();
    record(
        provider.id(),
        "POST",
        url,
        headers,
        Some(body),
        Some(status),
        &text,
    );
    if !(200..300).contains(&status) {
        return Err(provider.error(status, wait, &text));
    }
    serde_json::from_str(&text)
        .map_err(|e| ProviderError::Other(format!("The provider's answer was not JSON: {e}")))
}

/// Server-sent events: `event:`/`data:` lines, a blank line between
/// events, split anywhere across chunks.
#[derive(Default)]
pub struct Sse {
    buffer: String,
    event: String,
    data: String,
}

impl Sse {
    /// The complete events in `chunk` and what came before it: `(event,
    /// data)`.
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<(String, String)> {
        self.buffer.push_str(&String::from_utf8_lossy(chunk));
        let mut out = Vec::new();
        while let Some(nl) = self.buffer.find('\n') {
            let line: String = self.buffer.drain(..=nl).collect();
            let line = line.trim_end_matches(['\n', '\r']);
            if line.is_empty() {
                if !self.data.is_empty() || !self.event.is_empty() {
                    out.push((
                        std::mem::take(&mut self.event),
                        std::mem::take(&mut self.data),
                    ));
                }
            } else if let Some(v) = line.strip_prefix("event:") {
                self.event = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("data:") {
                if !self.data.is_empty() {
                    self.data.push('\n');
                }
                self.data.push_str(v.strip_prefix(' ').unwrap_or(v));
            }
        }
        out
    }
}

/// Newline-delimited JSON (Ollama), split anywhere across chunks.
#[derive(Default)]
pub struct NdJson {
    buffer: String,
}

impl NdJson {
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<Value> {
        self.buffer.push_str(&String::from_utf8_lossy(chunk));
        let mut out = Vec::new();
        while let Some(nl) = self.buffer.find('\n') {
            let line: String = self.buffer.drain(..=nl).collect();
            if let Ok(v) = serde_json::from_str(line.trim()) {
                out.push(v);
            }
        }
        out
    }
}

/// A provider's error body's message, whatever its shape.
pub fn error_message(body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let m = v["error"]["message"]
        .as_str()
        .or_else(|| v["error"].as_str())
        .or_else(|| v["message"].as_str())
        .unwrap_or("");
    let m = if m.is_empty() { body.trim() } else { m };
    // The shapes are removed from the whole message before it is cut, so
    // that a key across the cut is still known by its shape.
    redact::cut(&redact::shapes_only(m), 300)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_provider_that_does_not_answer_is_said_in_plain_words() {
        // A port nothing listens on: the connection is refused.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let url = format!("http://127.0.0.1:{port}/api/tags");
        let e = reqwest::Client::new().get(&url).send().await.unwrap_err();
        let said = clean_error(&e);
        assert!(
            said.starts_with("nothing answered at that address"),
            "{said}"
        );
        assert!(
            !said.contains("error sending request") && !said.contains(&url),
            "{said}"
        );
        // The log keeps the library's words, and not where it was sent.
        let logged = for_log(&e);
        assert!(
            logged.contains("error sending request") && logged.contains("http://<host>/api/tags"),
            "{logged}"
        );
        assert!(
            !logged.contains("127.0.0.1") && !logged.contains(&port.to_string()),
            "{logged}"
        );
    }

    /// A server that answers with a certificate this computer does not
    /// accept (its own, or an inspecting proxy's) is not one that "is not
    /// running": the library reports both as a failure to connect.
    #[tokio::test]
    async fn a_certificate_that_is_not_accepted_is_not_a_server_that_is_not_running() {
        use std::io::Read;
        use std::sync::Arc;
        let key = rcgen::KeyPair::generate().unwrap();
        let cert = rcgen::CertificateParams::new(vec!["provider-test.invalid".to_string()])
            .unwrap()
            .self_signed(&key)
            .unwrap();
        let der = rustls_pki_types::CertificateDer::from(cert.der().to_vec());
        let key = rustls_pki_types::PrivateKeyDer::try_from(key.serialize_der()).unwrap();
        let config = Arc::new(
            rustls::ServerConfig::builder_with_provider(Arc::new(
                rustls::crypto::aws_lc_rs::default_provider(),
            ))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![der], key)
            .unwrap(),
        );
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for tcp in listener.incoming().flatten() {
                let Ok(conn) = rustls::ServerConnection::new(Arc::clone(&config)) else {
                    return;
                };
                let mut tls = rustls::StreamOwned::new(conn, tcp);
                let _ = tls.read(&mut [0u8; 64]);
            }
        });
        let url = format!("https://127.0.0.1:{port}/v1/models");
        let e = client(&url).unwrap().get(&url).send().await.unwrap_err();
        let said = clean_error(&e);
        assert!(
            said.starts_with("it answered, but its certificate was not accepted"),
            "{said}"
        );
    }

    #[test]
    fn the_wait_between_tries_grows_and_follows_what_the_provider_asked() {
        let waits: Vec<u64> = (1..TRIES).map(|a| wait_before(a, None)).collect();
        assert_eq!(waits, [2, 4, 8, 16, 32, 60]);
        assert_eq!(wait_before(1, Some(7)), 7);
        assert_eq!(wait_before(1, Some(0)), 1);
        assert_eq!(wait_before(3, Some(600)), LONGEST_WAIT);
        let w = Waiting {
            attempt: 2,
            of: TRIES,
            seconds: 1,
            why: ProviderError::Network("reset".into()),
            shown: true,
        };
        assert_eq!(
            w.says(),
            "The connection to the provider failed. Trying again in 1 second (attempt 2 of 7). The part of the answer that had arrived is asked for again."
        );
        for wait in [1u64, 40, 4_000] {
            let d = std::time::Duration::from_millis(wait);
            let j = jittered(d);
            assert!(j >= d && j <= d + d / 4 + std::time::Duration::from_millis(1));
        }
    }

    #[test]
    fn a_recorded_call_shows_everything_but_the_key() {
        let token = "FIXTURE-pat-not-a-real-token-0000";
        let headers = vec![
            ("authorization".to_string(), format!("Bearer {token}")),
            (
                "x-snowflake-authorization-token-type".to_string(),
                "PROGRAMMATIC_ACCESS_TOKEN".to_string(),
            ),
            ("accept".to_string(), "application/json".to_string()),
        ];
        record(
            "recorder-test-get",
            "GET",
            "https://a.snowflakecomputing.com/api/v2/cortex/models",
            &headers,
            None,
            Some(415),
            &format!("{{\"message\":\"Invalid input value. null\",\"echo\":\"{token}\"}}"),
        );
        let got = last_exchange("recorder-test-get").unwrap();
        let text = got.to_string();
        assert!(!text.contains(token), "the token was kept: {text}");
        assert_eq!(got["method"], "GET");
        assert_eq!(got["status"], 415);
        assert!(got["body"].is_null(), "a GET has no body");
        assert!(
            !text.contains("content-type"),
            "a GET has no content type: {text}"
        );
        assert!(
            text.contains("Bearer <redacted>")
                && text.contains("PROGRAMMATIC_ACCESS_TOKEN")
                && text.contains("Invalid input value. null"),
            "{text}"
        );

        record(
            "recorder-test-post",
            "POST",
            "https://a.snowflakecomputing.com/api/v2/cortex/v1/chat/completions",
            &headers,
            Some(&serde_json::json!({ "model": "m" })),
            None,
            "(no answer yet)",
        );
        let got = last_exchange("recorder-test-post").unwrap();
        assert!(got["status"].is_null() && got["body"]["model"] == "m");
        assert_eq!(
            got["headers"][0],
            serde_json::json!(["content-type", "application/json"])
        );
    }

    #[test]
    fn events_split_anywhere_come_back_whole() {
        let stream = b"event: a\ndata: {\"x\":1}\n\nevent: b\ndata: line one\ndata: line two\n\n";
        for cut in 1..stream.len() {
            let mut sse = Sse::default();
            let mut got = sse.feed(&stream[..cut]);
            got.extend(sse.feed(&stream[cut..]));
            assert_eq!(
                got,
                [
                    ("a".to_string(), "{\"x\":1}".to_string()),
                    ("b".to_string(), "line one\nline two".to_string())
                ],
                "cut at {cut}"
            );
        }
    }

    #[test]
    fn json_lines_split_anywhere_come_back_whole() {
        let stream = b"{\"a\":1}\n{\"b\":\"x\\ny\"}\n";
        for cut in 1..stream.len() {
            let mut nd = NdJson::default();
            let mut got = nd.feed(&stream[..cut]);
            got.extend(nd.feed(&stream[cut..]));
            assert_eq!(got.len(), 2, "cut at {cut}");
        }
    }

    #[test]
    fn this_computer_is_its_own_names_and_addresses_and_nothing_that_resembles_them() {
        // The cases the page's test reads too: where the question says "on
        // this computer", the request has to stay on it.
        let cases: Value =
            serde_json::from_str(include_str!("../../fixtures/this-computer-cases.json")).unwrap();
        for here in cases["here"].as_array().unwrap() {
            assert!(
                is_this_computer(here.as_str().unwrap()),
                "{here} is this computer"
            );
        }
        for away in cases["away"].as_array().unwrap() {
            assert!(
                !is_this_computer(away.as_str().unwrap()),
                "{away} is not this computer"
            );
        }
    }

    #[test]
    fn a_request_to_this_computer_is_kept_from_every_proxy() {
        assert!(skips_proxies("http://localhost:11434/api/chat"));
        assert!(skips_proxies("http://127.0.0.1:11434/api/tags"));
        // Everything else goes the way the system says, a proxy included.
        assert!(!skips_proxies("https://api.anthropic.com/v1/messages"));
        assert!(!skips_proxies("http://192.0.2.10:11434/api/chat"));
        assert!(
            client("http://localhost:11434/api/chat").is_ok()
                && client("https://api.anthropic.com/v1/messages").is_ok()
        );
    }

    #[test]
    fn an_error_message_never_carries_a_key() {
        let m = error_message(
            r#"{"error":{"type":"authentication_error","message":"invalid x-api-key sk-ant-api03-FIXTUREfixtureFIXTURE"}}"#,
        );
        assert!(!m.contains("sk-ant-api03"), "{m}");
    }

    /// A key across the place an error is cut: cut first, what is left of
    /// it is too short to be known by its shape.
    #[test]
    fn an_error_message_cut_short_never_carries_a_part_of_a_key() {
        let body = format!(
            r#"{{"error":{{"message":"{} sk-ant-api03-FIXTUREfixtureFIXTURE"}}}}"#,
            "e".repeat(289)
        );
        let m = error_message(&body);
        assert!(!m.contains("sk-ant-"), "{m}");
        assert!(m.chars().count() <= 300, "{m}");
    }

    /// What Show last request keeps of an answer, with the key and a key's
    /// shape across the place it is cut.
    #[test]
    fn a_kept_answer_cut_short_never_carries_a_part_of_a_key() {
        let key = "fixture-provider-key-0004";
        for (pad, secret) in [
            (KEPT - 8, key),
            (KEPT - 10, "sk-ant-api03-FIXTUREfixtureFIXTURE"),
        ] {
            let provider = format!("fixture-cut-{pad}");
            record(
                &provider,
                "POST",
                "https://api.example.invalid/v1",
                &[("x-api-key".into(), key.into())],
                None,
                Some(200),
                &format!("{}{secret} and more", "r".repeat(pad)),
            );
            let shown = last_exchange(&provider).expect("kept");
            let response = shown["response"].as_str().unwrap();
            let fragment: String = secret.chars().take(7).collect();
            assert!(
                !response.contains(&fragment),
                "{fragment} kept: {}",
                &response[response.len().saturating_sub(80)..]
            );
            assert!(response.ends_with(&format!("(cut at {KEPT} characters)")));
            assert!(!response.contains("<redacte") || response.contains("<redacted>"));
        }
    }
}
