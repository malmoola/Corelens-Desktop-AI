//! How much a model can read and write, and what the chat does so that a
//! long job stays inside it.
//!
//! A conversation only grows: every tool result of a job is sent again
//! with each later request. Past the model's context window the provider
//! refuses the request, and since the conversation is kept, every later
//! question was refused too until the chat was cleared. So the chat keeps
//! count ([`Budget`]) and, well before the window is full, takes the
//! oldest tool results out of what is sent ([`make_room`]): each stays in
//! its place as one line that says it was removed and can be asked for
//! again, so every call still has its result.
//!
//! The sizes are the provider's own where it publishes them: Anthropic's
//! model list gives each model's `max_input_tokens` and `max_tokens`, kept
//! here whenever the list is read ([`learn_from_anthropic`]); the table
//! below is what its documentation gave for the models it listed when this
//! was written. A model in neither is given [`UNKNOWN_CONTEXT`], and a
//! provider that then says the request is too long is believed: the
//! budget is cut to what it refused and the request is sent again smaller.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use serde_json::Value;

use super::provider::{without_thinking, Message};

/// What a model takes in and gives out, in tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub context: u64,
    pub output: u64,
}

/// The context assumed for a model nothing is known of. Low on purpose:
/// too low costs old tool results a little early, too high costs the
/// request.
pub const UNKNOWN_CONTEXT: u64 = 128_000;

/// The output limit asked of a model whose own is not known, and of every
/// provider that is not told one per model.
pub const DEFAULT_OUTPUT: u32 = 16_000;

/// The output limit asked of a model known to allow it. Thinking counts
/// against it as the answer does, so a limit sized for an answer alone
/// cut tool calls in half on a model that thinks first. Anthropic's
/// documentation gives 64,000 as the size for a streamed request.
pub const STREAMED_OUTPUT: u32 = 64_000;

/// Anthropic's models as its documentation listed them (context window,
/// most output).
const ANTHROPIC: &[(&str, u64, u64)] = &[
    ("claude-fable-5-2", 1_000_000, 128_000),
    ("claude-mythos-5-2", 1_000_000, 128_000),
    ("claude-fable-5-1", 1_000_000, 128_000),
    ("claude-mythos-5-1", 1_000_000, 128_000),
    ("claude-fable-5", 1_000_000, 128_000),
    ("claude-opus-5-5", 1_000_000, 128_000),
    ("claude-opus-5", 1_000_000, 128_000),
    ("claude-opus-4-8", 1_000_000, 128_000),
    ("claude-opus-4-7", 1_000_000, 128_000),
    ("claude-opus-4-6", 1_000_000, 128_000),
    ("claude-sonnet-5-5", 1_000_000, 128_000),
    ("claude-sonnet-5", 1_000_000, 128_000),
    ("claude-sonnet-4-6", 1_000_000, 128_000),
    ("claude-haiku-5-5", 1_000_000, 128_000),
    ("claude-haiku-4-5", 200_000, 64_000),
];

fn learned() -> &'static Mutex<HashMap<(String, String), Limits>> {
    static L: OnceLock<Mutex<HashMap<(String, String), Limits>>> = OnceLock::new();
    L.get_or_init(Default::default)
}

/// Keeps what a provider said of one of its models.
pub fn learn(provider: &str, model: &str, limits: Limits) {
    if let Ok(mut l) = learned().lock() {
        l.insert((provider.to_string(), model.to_string()), limits);
    }
}

/// Keeps what Anthropic's model list (`GET /v1/models`) says of each model:
/// `max_input_tokens` and `max_tokens`. An entry without both is left out.
pub fn learn_from_anthropic(list: &Value) {
    for m in list["data"].as_array().into_iter().flatten() {
        if let (Some(id), Some(context), Some(output)) = (
            m["id"].as_str(),
            m["max_input_tokens"].as_u64(),
            m["max_tokens"].as_u64(),
        ) {
            learn("anthropic", id, Limits { context, output });
        }
    }
}

/// What is known of `model`: what the provider said, else the table.
pub fn known(provider: &str, model: &str) -> Option<Limits> {
    if let Some(l) = learned()
        .lock()
        .ok()
        .and_then(|l| l.get(&(provider.to_string(), model.to_string())).copied())
    {
        return Some(l);
    }
    if provider != "anthropic" {
        return None;
    }
    ANTHROPIC
        .iter()
        .find(|(id, _, _)| *id == model)
        .map(|(_, context, output)| Limits {
            context: *context,
            output: *output,
        })
}

/// The output limit a turn asks for. Only Anthropic's models are asked
/// for more than the default, and only one known to allow it: a limit
/// above a model's own is refused.
pub fn max_tokens(provider: &str, model: &str) -> u32 {
    match known(provider, model) {
        Some(l) if provider == "anthropic" && l.output >= u64::from(STREAMED_OUTPUT) => {
            STREAMED_OUTPUT
        }
        Some(l) if provider == "anthropic" => (l.output.min(u64::from(DEFAULT_OUTPUT))) as u32,
        _ => DEFAULT_OUTPUT,
    }
}

/// How full a request may be before room is made, and how full it is
/// afterwards. One large step, so that the conversation's beginning, which
/// a provider keeps ready between requests, changes seldom.
const FULL_PERCENT: u64 = 70;
const AFTER_PERCENT: u64 = 40;

/// The count the chat keeps of one conversation against its model.
#[derive(Debug, Clone)]
pub struct Budget {
    /// The model's context window, as far as is known.
    pub context: u64,
    /// Characters of a request's body to one token. It starts as a guess
    /// and is replaced by what the provider counted for the last request.
    chars_per_token: f64,
}

impl Budget {
    /// `chars_per_token` to start with: about 2.5 on Anthropic's current
    /// tokenizer for the mix of English, JSON and device output a request
    /// is; 4 is the usual rule of thumb elsewhere.
    pub fn new(context: u64, provider: &str) -> Self {
        Budget {
            context,
            chars_per_token: if provider == "anthropic" || provider == "snowflake" {
                2.5
            } else {
                4.0
            },
        }
    }

    /// A request of `chars` characters, in tokens.
    pub fn tokens(&self, chars: usize) -> u64 {
        (chars as f64 / self.chars_per_token).ceil() as u64
    }

    /// The provider counted `tokens` for a request of `chars` characters.
    pub fn measured(&mut self, chars: usize, tokens: u64) {
        if tokens > 0 && chars > 0 {
            self.chars_per_token = (chars as f64 / tokens as f64).clamp(1.0, 8.0);
        }
    }

    /// Whether a request of `chars` characters is due for room to be made.
    pub fn is_full(&self, chars: usize) -> bool {
        self.tokens(chars) > self.context * FULL_PERCENT / 100
    }

    /// How many characters a request should come to once room is made.
    pub fn room_chars(&self) -> usize {
        ((self.context * AFTER_PERCENT / 100) as f64 * self.chars_per_token) as usize
    }

    /// The provider refused a request of `chars` characters as too long:
    /// the window is smaller than was thought. Three quarters of what it
    /// refused is taken as the window from here on.
    pub fn refused(&mut self, chars: usize) {
        let refused = self.tokens(chars);
        self.context = (refused * 3 / 4).min(self.context * 3 / 4).max(1_024);
    }

    /// The most characters one tool result is sent with: `base` for a
    /// window of ordinary size, twice that where the window is large, and
    /// less in a small one, where a few results of `base` would fill it.
    pub fn result_chars(&self, base: usize) -> usize {
        if self.context >= 400_000 {
            return base * 2;
        }
        let share = ((self.context / 16) as f64 * self.chars_per_token) as usize;
        share.clamp(2_000.min(base), base)
    }
}

/// What stands in place of a tool result that was taken out.
pub const REMOVED: &str =
    "[Removed by Corelens to make room in the conversation: this is an older result";

/// What follows that line in the conversation as it is kept: the result
/// itself, which is no longer sent and is still what a later answer may
/// stand on.
pub const KEPT: &str = "[Kept on this computer and no longer sent to the model:]";

/// A message as it is kept once room was made in it: each result that
/// `after` replaced by its line keeps what it was (`before`) under the
/// line. The conversation that is sent holds the line alone
/// ([`as_sent`]); the check of an answer reads the result ([`as_read`]).
pub fn keeping(before: &Message, after: &Message) -> Message {
    let (Message::Tools { results: was }, Message::Tools { results: now }) = (before, after) else {
        return after.clone();
    };
    Message::Tools {
        results: now
            .iter()
            .zip(was)
            .map(|(n, w)| {
                let mut r = n.clone();
                if n.content.starts_with(REMOVED) && !w.content.starts_with(REMOVED) {
                    r.content = format!("{}\n{KEPT}\n{}", n.content, w.content);
                }
                r
            })
            .collect(),
    }
}

/// A kept message as the model is sent it: of a result taken out, the
/// line that says so and nothing under it.
pub fn as_sent(mut m: Message) -> Message {
    if let Message::Tools { results } = &mut m {
        for r in results
            .iter_mut()
            .filter(|r| r.content.starts_with(REMOVED))
        {
            if let Some(end) = r.content.find('\n') {
                r.content.truncate(end);
            }
        }
    }
    m
}

/// What a kept result held, whether or not it is still sent: the result
/// under the line of one taken out, the content itself of any other.
/// `None` for one taken out before its result was kept.
pub fn as_read(content: &str) -> Option<&str> {
    if !content.starts_with(REMOVED) {
        return Some(content);
    }
    let (_, rest) = content.split_once('\n')?;
    rest.strip_prefix(KEPT)?.strip_prefix('\n')
}

fn stub(name: &str, chars: usize) -> String {
    format!(
        "{REMOVED} of {name}, {chars} characters long. Call the tool again if it is still needed.]"
    )
}

/// A tool result shorter than this is left where it is: taking it out
/// would save less than the line that replaces it costs.
const WORTH_REMOVING: usize = 600;

/// How many of the newest rounds of tool results are never taken out: the
/// model is still working from them.
const KEPT_ROUNDS: usize = 2;

fn size(m: &Message) -> usize {
    match m {
        Message::User { text } => text.len(),
        Message::Assistant {
            text,
            calls,
            native,
            ..
        } => {
            text.len()
                + calls
                    .iter()
                    .map(|c| c.arguments.to_string().len() + c.name.len())
                    .sum::<usize>()
                + native.as_ref().map_or(0, |n| n.to_string().len())
        }
        Message::Tools { results } => results.iter().map(|r| r.content.len() + r.name.len()).sum(),
    }
}

/// `messages` with room made in them: the oldest tool results replaced by
/// a line each, oldest first, until the whole is `over` characters
/// smaller or only the newest rounds are left. Every call keeps its
/// result, so the conversation stays one a provider takes.
///
/// A provider that binds its thinking to everything before it (Anthropic)
/// refuses thinking that follows a changed message, so the thinking from
/// the first changed message on is left out, which is always accepted.
///
/// `None` when nothing could be taken out.
pub fn make_room(messages: &[Message], over: usize) -> Option<Vec<Message>> {
    let rounds: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, m)| matches!(m, Message::Tools { .. }))
        .map(|(i, _)| i)
        .collect();
    let open = rounds.len().saturating_sub(KEPT_ROUNDS);
    let mut out = messages.to_vec();
    let mut saved = 0usize;
    let mut first = None;
    for &i in &rounds[..open] {
        if saved >= over {
            break;
        }
        let Message::Tools { results } = &mut out[i] else {
            continue;
        };
        for r in results.iter_mut() {
            if r.content.len() < WORTH_REMOVING || r.content.starts_with(REMOVED) {
                continue;
            }
            let line = stub(&r.name, r.content.chars().count());
            saved += r.content.len() - line.len();
            r.content = line;
            first.get_or_insert(i);
        }
    }
    let first = first?;
    for m in &mut out[first..] {
        *m = without_thinking(m);
    }
    Some(out)
}

/// How much larger than `room` the conversation is, in characters.
pub fn over(messages: &[Message], fixed: usize, room: usize) -> usize {
    (fixed + messages.iter().map(size).sum::<usize>()).saturating_sub(room)
}

#[cfg(test)]
mod tests {
    use super::super::provider::{ToolCall, ToolResult};
    use super::*;
    use serde_json::json;

    fn round(n: usize, chars: usize) -> [Message; 2] {
        [
            Message::Assistant {
                text: String::new(),
                calls: vec![ToolCall {
                    id: format!("toolu_{n}"),
                    name: "run_show_command".into(),
                    arguments: json!({ "target": "SW1", "command": "show version" }),
                }],
                native: Some(json!([
                    { "type": "thinking", "thinking": "", "signature": "sig-fixture" },
                    { "type": "tool_use", "id": format!("toolu_{n}"), "name": "run_show_command", "input": { "target": "SW1", "command": "show version" } }
                ])),
                provider: "anthropic".into(),
            },
            Message::Tools {
                results: vec![ToolResult {
                    id: format!("toolu_{n}"),
                    name: "run_show_command".into(),
                    content: format!("result {n} {}", "x".repeat(chars)),
                    is_error: false,
                }],
            },
        ]
    }

    fn job(rounds: usize, chars: usize) -> Vec<Message> {
        let mut m = vec![Message::User {
            text: "Check every switch.".into(),
        }];
        for n in 0..rounds {
            m.extend(round(n, chars));
        }
        m
    }

    #[test]
    fn the_oldest_results_are_taken_out_and_every_call_keeps_a_result() {
        let before = job(10, 5_000);
        let after = make_room(&before, 20_000).expect("room was made");
        assert_eq!(after.len(), before.len(), "no message is dropped");
        let contents: Vec<&str> = after
            .iter()
            .filter_map(|m| match m {
                Message::Tools { results } => Some(results[0].content.as_str()),
                _ => None,
            })
            .collect();
        // Oldest first, and no more than was asked for.
        let removed = contents.iter().filter(|c| c.starts_with(REMOVED)).count();
        assert!((4..=5).contains(&removed), "{removed} removed");
        assert!(contents[..removed].iter().all(|c| c.starts_with(REMOVED)));
        assert!(contents[removed..].iter().all(|c| c.starts_with("result ")));
        assert!(
            contents[0].contains("run_show_command") && contents[0].contains("Call the tool again"),
            "{}",
            contents[0]
        );
        // Each result still answers the call before it.
        for pair in after[1..].chunks(2) {
            let (Message::Assistant { calls, .. }, Message::Tools { results }) =
                (&pair[0], &pair[1])
            else {
                panic!("a call and its result, in turn");
            };
            assert_eq!(calls[0].id, results[0].id);
        }
    }

    #[test]
    fn thinking_goes_from_the_first_changed_message_on_and_stays_before_it() {
        let mut before = job(6, 5_000);
        // The first round's result is short: it is left, and so is the
        // thinking of everything up to the first one taken out.
        if let Message::Tools { results } = &mut before[2] {
            results[0].content = "short".into();
        }
        let after = make_room(&before, usize::MAX).expect("room was made");
        let thinks = |m: &Message| m != &without_thinking(m);
        assert!(thinks(&after[1]) && thinks(&after[3]), "before the change");
        assert!(
            after[5..].iter().all(|m| !thinks(m)),
            "none after the first changed message"
        );
    }

    #[test]
    fn the_newest_rounds_are_never_taken_out_and_nothing_is_done_twice() {
        let before = job(5, 5_000);
        let after = make_room(&before, usize::MAX).unwrap();
        let kept: Vec<bool> = after
            .iter()
            .filter_map(|m| match m {
                Message::Tools { results } => Some(!results[0].content.starts_with(REMOVED)),
                _ => None,
            })
            .collect();
        assert_eq!(kept, [false, false, false, true, true]);
        assert_eq!(
            make_room(&after, usize::MAX),
            None,
            "nothing is left to take"
        );
    }

    #[test]
    fn the_budget_follows_what_the_provider_counted() {
        let mut b = Budget::new(200_000, "anthropic");
        assert_eq!(b.tokens(250_000), 100_000);
        assert!(!b.is_full(250_000));
        assert!(b.is_full(360_000));
        // The provider counted more tokens than the guess: the same
        // characters now come to more.
        b.measured(200_000, 100_000);
        assert_eq!(b.tokens(250_000), 125_000);
        assert_eq!(b.room_chars(), 160_000);
        // Refused at about 150,000 tokens: the window is taken as less.
        b.refused(300_000);
        assert_eq!(b.context, 112_500);
    }

    #[test]
    fn a_result_is_sized_for_the_window() {
        assert_eq!(
            Budget::new(1_000_000, "anthropic").result_chars(12_000),
            24_000
        );
        assert_eq!(Budget::new(128_000, "openai").result_chars(12_000), 12_000);
        assert_eq!(Budget::new(8_192, "ollama").result_chars(12_000), 2_048);
        assert_eq!(Budget::new(4_096, "ollama").result_chars(12_000), 2_000);
    }

    #[test]
    fn a_model_s_sizes_are_the_provider_s_own_where_it_gave_them() {
        assert_eq!(
            known("anthropic", "claude-haiku-4-5"),
            Some(Limits {
                context: 200_000,
                output: 64_000
            })
        );
        assert_eq!(known("anthropic", "claude-not-a-model"), None);
        assert_eq!(known("openai", "claude-opus-5-5"), None);
        assert_eq!(max_tokens("anthropic", "claude-opus-5-5"), STREAMED_OUTPUT);
        assert_eq!(
            max_tokens("anthropic", "claude-not-a-model"),
            DEFAULT_OUTPUT
        );
        assert_eq!(max_tokens("openai", "any"), DEFAULT_OUTPUT);
        learn_from_anthropic(&json!({ "data": [
            { "id": "claude-fixture-small", "max_input_tokens": 50_000, "max_tokens": 8_000 },
            { "id": "claude-fixture-unsized" }
        ] }));
        assert_eq!(
            known("anthropic", "claude-fixture-small"),
            Some(Limits {
                context: 50_000,
                output: 8_000
            })
        );
        assert_eq!(max_tokens("anthropic", "claude-fixture-small"), 8_000);
        assert_eq!(known("anthropic", "claude-fixture-unsized"), None);
    }
}
