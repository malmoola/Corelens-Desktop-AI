//! What an investigation cost: the commands it sent against its budget
//! and, for the in-app chat, the tokens of the answers that worked on it
//! and what they cost where the price is known.
//!
//! **Which answers.** A chat answer (one assistant message, one request to
//! the provider) belongs to every investigation its turn used: one the
//! turn proposed (from the moment it is recorded, before the engineer
//! decides), or one a tool call of the turn named. Every answer of that
//! turn is attributed, the ones before the investigation was named
//! included, since they were the work that led to it. An investigation
//! that has ended (closed, expired, denied, lapsed or withdrawn) is given
//! no more answers, so what `close_investigation` reports is what it keeps.
//!
//! **No double counting.** A turn that used two investigations has its
//! answers attributed to both, in full: the answer worked on both and
//! there is nothing to split it by that would not be a guess. So each
//! investigation's figures are exactly what was spent on it, and two
//! investigations' figures may share answers. A total over several
//! investigations ([`project_total`]) therefore counts each answer once,
//! never the sum of their figures, and each investigation says how many of
//! its answers it shares with another ([`ChatCost::shared`]).
//!
//! **Kept with the investigation.** An answer's figures are copied when it
//! is attributed, so an investigation keeps its cost when the conversation
//! is cleared or ages out.
//!
//! **Prices.** The cost is known only when every attributed answer that
//! used tokens has a price; where some have none it is partly known, and
//! only the priced answers' part is given; where none has a price it is not
//! known. Nothing is estimated.
//!
//! An assistant over the AI bridge pays its own provider: Corelens never
//! sees its tokens and says so, for every investigation such an assistant
//! proposed or had a call admitted in, rather than showing a figure.

use rusqlite::{params, Connection};
use serde::Serialize;

use super::investigations::{self, Investigation, State};
use crate::ai::provider::Usage;

/// Schema 18: one row per investigation and chat answer attributed to it,
/// with that answer's figures.
pub fn tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS investigation_answers (
            investigation_id TEXT NOT NULL,
            message_id INTEGER NOT NULL,
            project_id TEXT NOT NULL,
            at_ms INTEGER NOT NULL,
            input_tokens INTEGER NOT NULL DEFAULT 0,
            output_tokens INTEGER NOT NULL DEFAULT 0,
            cache_read_tokens INTEGER NOT NULL DEFAULT 0,
            cache_write_tokens INTEGER NOT NULL DEFAULT 0,
            cost_micros INTEGER,
            PRIMARY KEY (investigation_id, message_id)
        );
        CREATE INDEX IF NOT EXISTS investigation_answers_message ON investigation_answers (project_id, message_id);",
    )
}

/// One chat answer: its row in the transcript, when it was given, and what
/// its request used.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Answer {
    pub message_id: i64,
    pub at_ms: i64,
    pub usage: Usage,
}

/// Attributes answers to an investigation of this project that is waiting
/// for a decision or open. Returns whether it was: an id that names no
/// investigation, another project's, or one that has ended is given
/// nothing. An answer already attributed to it is left as it was.
pub fn attribute(
    conn: &Connection,
    project_id: &str,
    investigation_id: &str,
    answers: &[Answer],
) -> rusqlite::Result<bool> {
    let open = investigations::get(conn, investigation_id)?.is_some_and(|i| {
        i.project_id == project_id
            && matches!(i.state, State::Proposed | State::Approved | State::Opened)
    });
    if !open {
        return Ok(false);
    }
    let mut insert = conn.prepare(
        "INSERT OR IGNORE INTO investigation_answers (investigation_id, message_id, project_id, at_ms, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, cost_micros)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )?;
    for a in answers {
        let u = &a.usage;
        insert.execute(params![
            investigation_id,
            a.message_id,
            project_id,
            a.at_ms,
            u.input_tokens as i64,
            u.output_tokens as i64,
            u.cache_read_tokens as i64,
            u.cache_write_tokens as i64,
            u.cost_micros.map(|c| c as i64)
        ])?;
    }
    Ok(true)
}

/// How much of a cost is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CostKnown {
    /// Every answer that used tokens has a price.
    Known,
    /// Some do: `cost_micros` is theirs, and the rest is not known.
    Partly,
    /// None of the answers that used tokens does.
    Unknown,
}

/// The chat's answers for one investigation, or for several counted once
/// each.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatCost {
    pub answers: u32,
    /// Of those, the ones whose cost is known (an answer that used no
    /// tokens cost nothing, and counts as known).
    pub priced: u32,
    /// Every prompt token, the cache's included.
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    /// In millionths of a dollar: the whole cost when `known` is `Known`,
    /// the priced answers' part when `Partly`, 0 when `Unknown`.
    pub cost_micros: u64,
    pub known: CostKnown,
    /// Answers also attributed to another investigation, which a total
    /// over both counts once.
    pub shared: u32,
}

/// Sums over a set of answer rows, each counted once by `message_id`.
/// `rows` is a query yielding one row per answer.
fn sum(conn: &Connection, rows: &str, args: &[&dyn rusqlite::ToSql]) -> rusqlite::Result<ChatCost> {
    let sql = format!(
        "SELECT COUNT(*), COALESCE(SUM(input_tokens), 0), COALESCE(SUM(output_tokens), 0), COALESCE(SUM(cache_read_tokens), 0), COALESCE(SUM(cache_write_tokens), 0),
                COALESCE(SUM(cost_micros), 0), COUNT(*) FILTER (WHERE cost_micros IS NULL AND input_tokens + output_tokens > 0),
                COUNT(*) FILTER (WHERE input_tokens + output_tokens > 0)
         FROM ({rows})"
    );
    conn.query_row(&sql, args, |r| {
        let answers = r.get::<_, i64>(0)? as u32;
        let unpriced = r.get::<_, i64>(6)? as u32;
        // Only an answer that used tokens can have cost anything: whether a
        // price is known at all is decided among those.
        let spent = r.get::<_, i64>(7)? as u32;
        let known = if unpriced == 0 {
            CostKnown::Known
        } else if unpriced < spent {
            CostKnown::Partly
        } else {
            CostKnown::Unknown
        };
        Ok(ChatCost {
            answers,
            priced: answers - unpriced,
            input_tokens: r.get::<_, i64>(1)? as u64,
            output_tokens: r.get::<_, i64>(2)? as u64,
            cache_read_tokens: r.get::<_, i64>(3)? as u64,
            cache_write_tokens: r.get::<_, i64>(4)? as u64,
            cost_micros: r.get::<_, i64>(5)? as u64,
            known,
            shared: 0,
        })
    })
}

/// How many of an investigation's answers another investigation shares.
/// An answer belongs to one project, so its other copies are looked up
/// through the (project, message) index rather than by scanning the table.
const SHARED: &str = "SELECT COUNT(*) FROM investigation_answers a WHERE a.investigation_id = ?1
     AND EXISTS (SELECT 1 FROM investigation_answers b WHERE b.project_id = a.project_id AND b.message_id = a.message_id AND b.investigation_id <> a.investigation_id)";

/// One investigation's chat answers, every one in full.
pub fn of(conn: &Connection, investigation_id: &str) -> rusqlite::Result<ChatCost> {
    let mut cost = sum(
        conn,
        "SELECT * FROM investigation_answers WHERE investigation_id = ?1",
        &[&investigation_id],
    )?;
    cost.shared = conn.query_row(SHARED, params![investigation_id], |r| r.get::<_, i64>(0))? as u32;
    Ok(cost)
}

/// Every chat answer that worked on any investigation of a project, each
/// counted once however many investigations it is attributed to.
pub fn project_total(conn: &Connection, project_id: &str) -> rusqlite::Result<ChatCost> {
    // Every copy of an answer carries the same figures; one per message.
    sum(
        conn,
        "SELECT message_id, MAX(input_tokens) AS input_tokens, MAX(output_tokens) AS output_tokens, MAX(cache_read_tokens) AS cache_read_tokens,
                MAX(cache_write_tokens) AS cache_write_tokens, MAX(cost_micros) AS cost_micros
         FROM investigation_answers WHERE project_id = ?1 GROUP BY message_id",
        &[&project_id],
    )
}

/// What an investigation has used, as the window lists it and as
/// `close_investigation` reports it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub id: String,
    pub used: u32,
    pub budget: u32,
    /// The in-app chat's answers that worked on it; `None` when there are
    /// none.
    pub chat: Option<ChatCost>,
    /// An assistant over the AI bridge proposed it or had a call admitted
    /// in it; that assistant's own provider bills those tokens, which
    /// Corelens cannot see.
    pub external: bool,
}

pub fn summary(conn: &Connection, inv: &Investigation) -> rusqlite::Result<Summary> {
    let chat = of(conn, &inv.id)?;
    Ok(Summary {
        id: inv.id.clone(),
        used: inv.used,
        budget: inv.budget,
        chat: (chat.answers > 0).then_some(chat),
        external: inv.source == "mcp" || inv.bridge,
    })
}

/// A count with its thousands grouped: 12,345.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Dollars from millionths of one, as the chat shows them: to the cent from
/// a cent up, to a hundredth of a cent below.
pub fn dollars(micros: u64) -> String {
    match micros {
        0 => "$0".into(),
        m if m >= 10_000 => format!("${:.2}", m as f64 / 1e6),
        m => format!("${:.4}", m as f64 / 1e6),
    }
}

fn plural(n: u64, one: &str, other: &str) -> String {
    format!("{} {}", grouped(n), if n == 1 { one } else { other })
}

/// The summary in words, for an assistant: commands used of the budget,
/// the chat's tokens and cost where it has any, and who bills an assistant
/// over the bridge.
pub fn describe(s: &Summary) -> String {
    let mut out = format!(
        "It used {} of its budget of {}.",
        plural(s.used as u64, "command", "commands"),
        s.budget
    );
    if let Some(c) = &s.chat {
        let cache = match (c.cache_read_tokens, c.cache_write_tokens) {
            (0, 0) => String::new(),
            (r, w) => format!(
                " ({} read from the prompt cache, {} written to it)",
                grouped(r),
                grouped(w)
            ),
        };
        let cost = match c.known {
            CostKnown::Known => format!("costing {}", dollars(c.cost_micros)),
            CostKnown::Partly => format!(
                "costing at least {}: {} of {} have no known price",
                dollars(c.cost_micros),
                c.answers - c.priced,
                c.answers
            ),
            CostKnown::Unknown => "whose price is not known".into(),
        };
        out.push_str(&format!(
            " In the Corelens chat it took {}: {} tokens in{cache} and {} out, {cost}.",
            plural(c.answers as u64, "answer", "answers"),
            grouped(c.input_tokens),
            grouped(c.output_tokens)
        ));
        if c.shared > 0 {
            out.push_str(&format!(
                " {} also worked on another investigation and {} counted in full for each.",
                plural(c.shared as u64, "answer", "answers"),
                if c.shared == 1 { "is" } else { "are" }
            ));
        }
    }
    if s.external {
        out.push_str(" An assistant over the AI bridge worked on it: that assistant's own provider bills the tokens it used, which Corelens cannot see.");
    }
    out
}

/// What a deleted project's investigations left.
pub fn purge_orphans(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute("DELETE FROM investigation_answers WHERE project_id NOT IN (SELECT id FROM projects) OR investigation_id NOT IN (SELECT id FROM investigations)", [])
}

pub fn clear(conn: &Connection, project_id: &str) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM investigation_answers WHERE project_id = ?1",
        params![project_id],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inv(id: &str, project: &str, source: &str) -> Investigation {
        Investigation {
            id: id.into(),
            project_id: project.into(),
            proposer: "x".into(),
            source: source.into(),
            symptom: "s".into(),
            devices: vec!["SW1".into()],
            device_ids: Vec::new(),
            places: Vec::new(),
            budget: 40,
            used: 7,
            state: State::Approved,
            created_ms: 1,
            deadline_ms: 2,
            decided_ms: None,
            last_used_ms: 1,
            note: String::new(),
            live: None,
            bridge: false,
            unasked: false,
        }
    }

    fn answer(
        message_id: i64,
        input: u64,
        output: u64,
        read: u64,
        write: u64,
        cost: Option<u64>,
    ) -> Answer {
        Answer {
            message_id,
            at_ms: message_id,
            usage: Usage {
                input_tokens: input,
                output_tokens: output,
                cache_read_tokens: read,
                cache_write_tokens: write,
                cost_micros: cost,
            },
        }
    }

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        for (id, p, s) in [
            ("ia", "p1", "chat"),
            ("ib", "p1", "chat"),
            ("ix", "p1", "mcp"),
            ("io", "p2", "chat"),
        ] {
            investigations::put(&c, &inv(id, p, s)).unwrap();
        }
        c
    }

    /// An answer goes to an investigation of its own project only, once,
    /// and keeps its figures.
    #[test]
    fn an_answer_is_attributed_once_and_only_to_its_project_s_investigation() {
        let c = db();
        let a = answer(10, 1000, 50, 800, 100, Some(1234));
        assert!(attribute(&c, "p1", "ia", &[a]).unwrap());
        assert!(
            attribute(&c, "p1", "ia", &[a]).unwrap(),
            "again: still its project's"
        );
        assert!(
            !attribute(&c, "p1", "io", &[a]).unwrap(),
            "another project's investigation is given nothing"
        );
        assert!(
            !attribute(&c, "p1", "i-none", &[a]).unwrap(),
            "nor is an id that names none"
        );
        let cost = of(&c, "ia").unwrap();
        assert_eq!(
            (
                cost.answers,
                cost.input_tokens,
                cost.output_tokens,
                cost.cache_read_tokens,
                cost.cache_write_tokens,
                cost.cost_micros,
                cost.known
            ),
            (1, 1000, 50, 800, 100, 1234, CostKnown::Known),
            "counted once"
        );
        assert_eq!(of(&c, "io").unwrap().answers, 0);
    }

    /// A turn that worked on two investigations is in each in full and in
    /// a total over both once; each says how many answers it shares.
    #[test]
    fn an_answer_shared_by_two_investigations_is_counted_once_in_a_total() {
        let c = db();
        let shared = [
            answer(1, 1000, 100, 0, 0, Some(5000)),
            answer(2, 2000, 200, 0, 0, Some(7000)),
        ];
        attribute(&c, "p1", "ia", &shared).unwrap();
        attribute(&c, "p1", "ib", &shared).unwrap();
        attribute(&c, "p1", "ib", &[answer(3, 10, 1, 0, 0, Some(1))]).unwrap();
        let (a, b) = (of(&c, "ia").unwrap(), of(&c, "ib").unwrap());
        assert_eq!(
            (a.answers, a.input_tokens, a.cost_micros, a.shared),
            (2, 3000, 12_000, 2)
        );
        assert_eq!(
            (b.answers, b.input_tokens, b.cost_micros, b.shared),
            (3, 3010, 12_001, 2)
        );
        let total = project_total(&c, "p1").unwrap();
        assert_eq!(
            (
                total.answers,
                total.input_tokens,
                total.output_tokens,
                total.cost_micros,
                total.known
            ),
            (3, 3010, 301, 12_001, CostKnown::Known)
        );
        assert!(
            total.cost_micros < a.cost_micros + b.cost_micros,
            "not the sum of the two"
        );
        assert_eq!(
            project_total(&c, "p2").unwrap().answers,
            0,
            "another project's total is its own"
        );
    }

    /// The cost is known only when every answer that used tokens has a
    /// price; partly known gives the priced part; none priced is not known.
    #[test]
    fn a_cost_with_an_unpriced_answer_is_partly_known_and_never_guessed() {
        let c = db();
        attribute(
            &c,
            "p1",
            "ia",
            &[
                answer(1, 100, 10, 0, 0, Some(400)),
                answer(2, 0, 0, 0, 0, None),
            ],
        )
        .unwrap();
        let known = of(&c, "ia").unwrap();
        assert_eq!(
            (known.known, known.priced, known.cost_micros),
            (CostKnown::Known, 2, 400),
            "an answer that used no tokens cost nothing"
        );
        attribute(&c, "p1", "ia", &[answer(3, 100, 10, 0, 0, None)]).unwrap();
        let partly = of(&c, "ia").unwrap();
        assert_eq!(
            (
                partly.known,
                partly.priced,
                partly.answers,
                partly.cost_micros,
                partly.input_tokens
            ),
            (CostKnown::Partly, 2, 3, 400, 200)
        );
        attribute(&c, "p1", "ib", &[answer(3, 100, 10, 0, 0, None)]).unwrap();
        let none = of(&c, "ib").unwrap();
        assert_eq!(
            (none.known, none.priced, none.cost_micros),
            (CostKnown::Unknown, 0, 0)
        );
        assert_eq!(
            project_total(&c, "p1").unwrap().known,
            CostKnown::Partly,
            "a total with an unpriced answer is partly known"
        );
        let words = describe(&summary(&c, &inv("ia", "p1", "chat")).unwrap());
        assert!(
            words.contains("costing at least $0.0004: 1 of 3 have no known price"),
            "{words}"
        );
        let words = describe(&summary(&c, &inv("ib", "p1", "chat")).unwrap());
        assert!(
            words.contains("whose price is not known") && !words.contains('$'),
            "{words}"
        );
    }

    /// The summary in words: commands of the budget, the chat's tokens and
    /// cost, and who bills an assistant over the bridge.
    #[test]
    fn a_summary_says_commands_tokens_cost_and_who_bills_the_bridge() {
        let c = db();
        let none = describe(&summary(&c, &inv("ix", "p1", "mcp")).unwrap());
        assert_eq!(none, "It used 7 commands of its budget of 40. An assistant over the AI bridge worked on it: that assistant's own provider bills the tokens it used, which Corelens cannot see.");
        attribute(
            &c,
            "p1",
            "ia",
            &[
                answer(1, 12_345, 678, 10_000, 1_000, Some(23_400)),
                answer(2, 5, 1, 0, 0, Some(0)),
            ],
        )
        .unwrap();
        let s = summary(&c, &inv("ia", "p1", "chat")).unwrap();
        assert!(!s.external && s.chat.is_some());
        assert_eq!(
            describe(&s),
            "It used 7 commands of its budget of 40. In the Corelens chat it took 2 answers: 12,350 tokens in (10,000 read from the prompt cache, 1,000 written to it) and 679 out, costing $0.02."
        );
        assert!(
            summary(&c, &inv("ib", "p1", "chat"))
                .unwrap()
                .chat
                .is_none(),
            "no answers: no chat figures"
        );
        assert_eq!(
            (
                dollars(0),
                dollars(400),
                dollars(23_400),
                grouped(1_234_567)
            ),
            (
                "$0".into(),
                "$0.0004".into(),
                "$0.02".into(),
                "1,234,567".into()
            )
        );
    }

    /// An investigation that has ended is given no more answers, whoever
    /// asks; one waiting for a decision or open is.
    #[test]
    fn an_ended_investigation_is_given_no_more_answers() {
        let c = db();
        let a = answer(1, 100, 10, 0, 0, Some(400));
        for state in [
            State::Closed,
            State::Expired,
            State::Denied,
            State::TimedOut,
            State::Withdrawn,
        ] {
            let mut i = inv("ia", "p1", "chat");
            i.state = state;
            investigations::put(&c, &i).unwrap();
            assert!(!attribute(&c, "p1", "ia", &[a]).unwrap(), "{state:?}");
        }
        assert_eq!(of(&c, "ia").unwrap().answers, 0);
        for state in [State::Proposed, State::Approved] {
            let mut i = inv("ib", "p1", "chat");
            i.state = state;
            investigations::put(&c, &i).unwrap();
            assert!(attribute(&c, "p1", "ib", &[a]).unwrap(), "{state:?}");
        }
        assert_eq!(of(&c, "ib").unwrap().answers, 1);
    }

    /// Where no answer that used tokens has a price the cost is not known,
    /// however many answers that used none are among them.
    #[test]
    fn a_cost_is_not_known_when_no_answer_that_used_tokens_has_a_price() {
        let c = db();
        attribute(
            &c,
            "p1",
            "ia",
            &[answer(1, 0, 0, 0, 0, None), answer(2, 100, 10, 0, 0, None)],
        )
        .unwrap();
        let cost = of(&c, "ia").unwrap();
        assert_eq!(
            (cost.known, cost.cost_micros, cost.answers),
            (CostKnown::Unknown, 0, 2)
        );
        assert_eq!(project_total(&c, "p1").unwrap().known, CostKnown::Unknown);
        let words = describe(&summary(&c, &inv("ia", "p1", "chat")).unwrap());
        assert!(
            words.contains("whose price is not known") && !words.contains('$'),
            "{words}"
        );
    }

    /// The count of shared answers is read through indexes, never a scan of
    /// every answer for each answer: the table is kept for as long as the
    /// investigations are, and the window reads it after every change.
    #[test]
    fn the_shared_count_is_read_through_an_index() {
        let c = db();
        let mut stmt = c.prepare(&format!("EXPLAIN QUERY PLAN {SHARED}")).unwrap();
        let plan: Vec<String> = stmt
            .query_map(["ia"], |r| r.get::<_, String>(3))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(
            !plan.is_empty() && plan.iter().all(|step| !step.starts_with("SCAN")),
            "{plan:?}"
        );
    }

    /// The figures stay with the investigation when the conversation is
    /// cleared, and go with its project.
    #[test]
    fn an_investigation_keeps_its_cost_when_the_chat_is_cleared() {
        let c = db();
        crate::db::upsert_project(
            &c,
            &serde_json::from_value(serde_json::json!({ "meta": { "id": "p1", "name": "Example", "created_at": 1, "updated_at": 1 }, "document_version": 1, "document": {} })).unwrap(),
        )
        .unwrap();
        let row = crate::ai::transcript::add(
            &c,
            "p1",
            5,
            "anthropic",
            "claude-opus-5-5",
            Usage {
                input_tokens: 9,
                ..Default::default()
            },
            &crate::ai::provider::Message::User { text: "q".into() },
        )
        .unwrap();
        attribute(&c, "p1", "ia", &[answer(row, 9, 0, 0, 0, Some(36))]).unwrap();
        crate::ai::transcript::clear(&c, Some("p1")).unwrap();
        assert_eq!(of(&c, "ia").unwrap().input_tokens, 9);
        crate::db::delete_project(&c, "p1").unwrap();
        assert_eq!(of(&c, "ia").unwrap().answers, 0, "gone with its project");
    }
}
