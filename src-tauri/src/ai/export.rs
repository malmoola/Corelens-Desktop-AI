//! The chat as a Markdown file: the whole conversation of the open project,
//! or one answer. Read-only: it reads the kept conversation, or the text of
//! an answer shown in the panel, and changes nothing. Every line passes the
//! same gate as everything sent to a provider, with the secrets the vault
//! holds now, so a message kept before a login was saved carries none out.

use super::chat::{CarryOn, CARRY_ON};
use super::provider::Message;
use super::transcript::Row;
use crate::mcp::redact::{self, Secrets};

/// What stands in for text the gate would not let through.
const WITHHELD: &str =
    "[Withheld: after removing passwords, keys and community strings it still looked as if it held one.]";

fn clean(text: &str, secrets: &Secrets) -> String {
    redact::gate(text, secrets).unwrap_or_else(|_| WITHHELD.to_string())
}

/// The answer's headings one level down, so they sit under the question's.
/// Lines inside a fenced block are left as they are.
fn demoted(text: &str) -> String {
    let mut fenced = false;
    text.lines()
        .map(|l| {
            if l.trim_start().starts_with("```") {
                fenced = !fenced;
            }
            if !fenced && l.starts_with('#') {
                format!("#{l}")
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn quoted(text: &str) -> String {
    text.lines()
        .map(|l| {
            if l.is_empty() {
                ">".to_string()
            } else {
                format!("> {l}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// One question, what it called, and its answer.
#[derive(Default)]
struct Exchange {
    question: String,
    /// Each call's id and its line.
    tools: Vec<(String, String)>,
    /// What was written since the last tools: the answer, each part with
    /// what goes before it.
    answer: Vec<(&'static str, String)>,
    /// The next part continues one cut at its length limit.
    continues: bool,
}

fn header(title: &str, project: &str, at_ms: i64) -> String {
    format!(
        "# {title}: {project}\n\nExported {} from Corelens Desktop AI. Values Corelens removed are shown as {}.\n",
        crate::tabular::iso_utc(at_ms),
        redact::MARK
    )
}

/// The conversation as Markdown: each question quoted, the tools it called
/// with the calls that failed and why, and its answer with the answer's own
/// sections. What Corelens sent on the engineer's behalf to have the
/// assistant carry on is not a question and is left out.
pub fn conversation(project: &str, rows: &[Row], secrets: &Secrets, at_ms: i64) -> String {
    let mut turns: Vec<Exchange> = Vec::new();
    for row in rows {
        match &row.message {
            Message::User { text } if text.starts_with(CARRY_ON) => {
                if let Some(t) = turns.last_mut() {
                    t.continues = *text == CarryOn::Cut.instruction();
                }
            }
            Message::User { text } => turns.push(Exchange {
                question: clean(text, secrets),
                ..Default::default()
            }),
            Message::Assistant { text, calls, .. } => {
                let Some(t) = turns.last_mut() else { continue };
                if !text.trim().is_empty() {
                    let joined = if t.continues { "" } else { "\n\n" };
                    t.answer.push((joined, clean(text, secrets)));
                }
                t.continues = false;
                if !calls.is_empty() {
                    // Written before a call: on the way, not the answer.
                    t.answer.clear();
                }
                for c in calls {
                    let (target, command) = super::chat::describe(c);
                    let (target, command) = (clean(&target, secrets), clean(&command, secrets));
                    let mut line = format!("- `{}`", c.name);
                    if !target.is_empty() {
                        line.push_str(&format!(" on {target}"));
                    }
                    if !command.is_empty() {
                        line.push_str(&format!(": `{}`", command.replace('`', "'")));
                    }
                    t.tools.push((c.id.clone(), line));
                }
            }
            Message::Tools { results } => {
                let Some(t) = turns.last_mut() else { continue };
                for r in results.iter().filter(|r| r.is_error) {
                    let why = r
                        .content
                        .lines()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or_default();
                    let why = clean(&redact::cut(why.trim(), 300), secrets);
                    if let Some((_, line)) = t.tools.iter_mut().rev().find(|(id, _)| *id == r.id) {
                        line.push_str(&format!(" (failed: {why})"));
                    }
                }
            }
        }
    }
    let mut out = header("Assistant conversation", &clean(project, secrets), at_ms);
    if turns.is_empty() {
        out.push_str("\nNo questions have been asked in this project.\n");
    }
    for (i, t) in turns.iter().enumerate() {
        out.push_str(&format!(
            "\n## Question {}\n\n{}\n",
            i + 1,
            quoted(&t.question)
        ));
        if !t.tools.is_empty() {
            out.push_str("\n**Tools used**\n\n");
            let lines: Vec<&str> = t.tools.iter().map(|(_, l)| l.as_str()).collect();
            out.push_str(&lines.join("\n"));
            out.push('\n');
        }
        out.push_str("\n**Answer**\n\n");
        // Each part passed the gate on its own; the whole is not gated again,
        // where one doubtful line would withhold every other.
        if t.answer.is_empty() {
            out.push_str("No answer was written: the turn was stopped or ended with tools only.\n");
        } else {
            let answer: String = t.answer.iter().map(|(j, a)| format!("{j}{a}")).collect();
            out.push_str(&demoted(answer.trim()));
            out.push('\n');
        }
    }
    out
}

/// One answer as Markdown, its sections as the assistant wrote them.
pub fn answer(project: &str, text: &str, secrets: &Secrets, at_ms: i64) -> String {
    let mut out = header("Assistant answer", &clean(project, secrets), at_ms);
    out.push('\n');
    out.push_str(clean(text, secrets).trim());
    out.push('\n');
    out
}
