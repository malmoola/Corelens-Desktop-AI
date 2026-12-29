//! The chat's transcript: one row per message, per project, in the
//! project database.
//!
//! Kept so a conversation is still there when the project is opened again
//! and so the model can be sent what was said; separate from the audit
//! record (which is what tools returned), with its own retention and a
//! *Clear all*. Every text in it is what was sent or shown — already
//! through the redaction gate. Deleted with its project.

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use super::grounding::Grounding;
use super::provider::{Message, Usage};

pub const RETENTION_SETTING: &str = "aiChatRetentionDays";
pub const DEFAULT_RETENTION_DAYS: i64 = 90;

/// Schema 10, with the change record.
pub fn tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ai_chat (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            project_id TEXT NOT NULL,
            at_ms INTEGER NOT NULL,
            provider TEXT NOT NULL DEFAULT '',
            model TEXT NOT NULL DEFAULT '',
            input_tokens INTEGER NOT NULL DEFAULT 0,
            output_tokens INTEGER NOT NULL DEFAULT 0,
            body TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS ai_chat_project ON ai_chat (project_id, id);",
    )
}

/// Schema 15: what each message's request read from and wrote to the
/// provider's prompt cache, and what it cost where the price is known.
/// Safe to run twice: a column already there is left alone.
pub fn cost_columns(conn: &Connection) -> rusqlite::Result<()> {
    let have: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('ai_chat')")?
        .query_map([], |r| r.get(0))?
        .filter_map(Result::ok)
        .collect();
    for (name, kind) in [
        ("cache_read_tokens", "INTEGER NOT NULL DEFAULT 0"),
        ("cache_write_tokens", "INTEGER NOT NULL DEFAULT 0"),
        ("cost_micros", "INTEGER"),
    ] {
        if !have.iter().any(|h| h == name) {
            conn.execute_batch(&format!("ALTER TABLE ai_chat ADD COLUMN {name} {kind};"))?;
        }
    }
    Ok(())
}

/// Schema 31: the marks of an answer, checked when its turn ended, kept
/// with its row so a conversation opened again shows them. Safe to run
/// twice: a column already there is left alone.
pub fn grounding_column(conn: &Connection) -> rusqlite::Result<()> {
    let have = conn
        .prepare("SELECT name FROM pragma_table_info('ai_chat')")?
        .query_map([], |r| r.get::<_, String>(0))?
        .filter_map(Result::ok)
        .any(|n| n == "grounding");
    if !have {
        conn.execute_batch("ALTER TABLE ai_chat ADD COLUMN grounding TEXT;")?;
    }
    Ok(())
}

/// Keeps an answer's marks with its row; nothing is written where there is
/// nothing to mark.
pub fn set_grounding(conn: &Connection, id: i64, marks: &Grounding) -> rusqlite::Result<()> {
    if marks.invented.is_empty()
        && marks.uncited_sentences.is_empty()
        && marks.mismatched.is_empty()
    {
        return Ok(());
    }
    conn.execute(
        "UPDATE ai_chat SET grounding = ?2 WHERE id = ?1",
        params![id, serde_json::to_string(marks).unwrap_or_default()],
    )?;
    Ok(())
}

/// One message as the panel shows it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: i64,
    pub at_ms: i64,
    pub provider: String,
    pub model: String,
    pub usage: Usage,
    pub message: Message,
    /// What the answer rested on, checked when its turn ended; none for a
    /// message that was not an answer, an answer with nothing marked and a
    /// message written before the marks were kept.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grounding: Option<Grounding>,
}

pub fn add(
    conn: &Connection,
    project_id: &str,
    at_ms: i64,
    provider: &str,
    model: &str,
    usage: Usage,
    message: &Message,
) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO ai_chat (project_id, at_ms, provider, model, input_tokens, output_tokens, body, cache_read_tokens, cache_write_tokens, cost_micros) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![project_id, at_ms, provider, model, usage.input_tokens as i64, usage.output_tokens as i64, serde_json::to_string(message).unwrap_or_default(), usage.cache_read_tokens as i64, usage.cache_write_tokens as i64, usage.cost_micros.map(|c| c as i64)],
    )?;
    Ok(conn.last_insert_rowid())
}

/// What ended or interrupted a turn, in the words the panel showed: the
/// provider's error, an answer cut at its limit, a turn stopped at the
/// tool limit or by the engineer. Kept in the conversation's own table,
/// between the messages it happened among, so that it is still there when
/// the panel is opened again; never a message, so no provider is sent it
/// ([`list`] leaves it out).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: i64,
    pub at_ms: i64,
    /// `error`, `notice` or `stopped`.
    pub kind: String,
    pub text: String,
}

/// How a note's body begins: what tells it from a message.
const NOTE_BODY: &str = r#"{"role":"note","#;

#[derive(Serialize, Deserialize)]
struct NoteBody {
    role: String,
    kind: String,
    text: String,
}

/// Keeps a note at the end of the conversation.
pub fn add_note(
    conn: &Connection,
    project_id: &str,
    at_ms: i64,
    kind: &str,
    text: &str,
) -> rusqlite::Result<i64> {
    add_note_spent(
        conn,
        project_id,
        at_ms,
        kind,
        text,
        ("", "", Usage::default()),
    )
}

/// [`add_note`], for a note that stands where a reply would have: what
/// the request cost (`spent`: the provider, the model, the usage) is
/// counted with it, since no message is kept for it.
pub fn add_note_spent(
    conn: &Connection,
    project_id: &str,
    at_ms: i64,
    kind: &str,
    text: &str,
    spent: (&str, &str, Usage),
) -> rusqlite::Result<i64> {
    let body = serde_json::to_string(&NoteBody {
        role: "note".into(),
        kind: kind.into(),
        text: text.into(),
    })
    .unwrap_or_default();
    debug_assert!(body.starts_with(NOTE_BODY));
    let (provider, model, usage) = spent;
    conn.execute(
        "INSERT INTO ai_chat (project_id, at_ms, provider, model, input_tokens, output_tokens, body, cache_read_tokens, cache_write_tokens, cost_micros) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![project_id, at_ms, provider, model, usage.input_tokens as i64, usage.output_tokens as i64, body, usage.cache_read_tokens as i64, usage.cache_write_tokens as i64, usage.cost_micros.map(|c| c as i64)],
    )?;
    Ok(conn.last_insert_rowid())
}

/// The project's notes from row `from` on, oldest first.
pub fn notes(conn: &Connection, project_id: &str, from: i64) -> rusqlite::Result<Vec<Note>> {
    let mut stmt = conn.prepare(
        "SELECT id, at_ms, body FROM ai_chat WHERE project_id = ?1 AND id >= ?2 AND substr(body, 1, 15) = ?3 ORDER BY id ASC",
    )?;
    let rows = stmt.query_map(params![project_id, from, NOTE_BODY], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    Ok(rows
        .filter_map(Result::ok)
        .filter_map(|(id, at_ms, body)| {
            let b: NoteBody = serde_json::from_str(&body).ok()?;
            Some(Note {
                id,
                at_ms,
                kind: b.kind,
                text: b.text,
            })
        })
        .collect())
}

/// The newest message of the project's conversation, notes aside.
pub fn last_id(conn: &Connection, project_id: &str) -> rusqlite::Result<i64> {
    conn.query_row(
        "SELECT COALESCE(MAX(id), 0) FROM ai_chat WHERE project_id = ?1 AND substr(body, 1, 15) <> '{\"role\":\"note\",'",
        [project_id],
        |r| r.get(0),
    )
}

/// The project's messages, oldest first; the last `limit`. Notes are not
/// messages and are not among them.
pub fn list(conn: &Connection, project_id: &str, limit: i64) -> rusqlite::Result<Vec<Row>> {
    let mut stmt = conn.prepare(
        "SELECT id, at_ms, provider, model, input_tokens, output_tokens, body, cache_read_tokens, cache_write_tokens, cost_micros, grounding FROM (
            SELECT * FROM ai_chat WHERE project_id = ?1 AND substr(body, 1, 15) <> '{\"role\":\"note\",' ORDER BY id DESC LIMIT ?2
         ) ORDER BY id ASC",
    )?;
    let rows = stmt.query_map(params![project_id, limit], |r| {
        let body: String = r.get(6)?;
        let usage = Usage {
            input_tokens: r.get::<_, i64>(4)? as u64,
            output_tokens: r.get::<_, i64>(5)? as u64,
            cache_read_tokens: r.get::<_, i64>(7)? as u64,
            cache_write_tokens: r.get::<_, i64>(8)? as u64,
            cost_micros: r.get::<_, Option<i64>>(9)?.map(|c| c as u64),
        };
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            usage,
            body,
            r.get::<_, Option<String>>(10)?,
        ))
    })?;
    Ok(rows
        .filter_map(Result::ok)
        .filter_map(|(id, at_ms, provider, model, usage, body, marks)| {
            Some(Row {
                id,
                at_ms,
                provider,
                model,
                usage,
                message: serde_json::from_str(&body).ok()?,
                grounding: marks.and_then(|m| serde_json::from_str(&m).ok()),
            })
        })
        .collect())
}

/// The tokens a project's conversation has used, as the providers counted,
/// and what they cost: known only when every message that used tokens has
/// a price.
pub fn totals(conn: &Connection, project_id: &str) -> rusqlite::Result<Usage> {
    conn.query_row(
        "SELECT COALESCE(SUM(input_tokens), 0), COALESCE(SUM(output_tokens), 0), COALESCE(SUM(cache_read_tokens), 0), COALESCE(SUM(cache_write_tokens), 0),
                COALESCE(SUM(cost_micros), 0), COUNT(*) FILTER (WHERE cost_micros IS NULL AND input_tokens + output_tokens > 0)
         FROM ai_chat WHERE project_id = ?1",
        params![project_id],
        |r| {
            let unpriced: i64 = r.get(5)?;
            Ok(Usage {
                input_tokens: r.get::<_, i64>(0)? as u64,
                output_tokens: r.get::<_, i64>(1)? as u64,
                cache_read_tokens: r.get::<_, i64>(2)? as u64,
                cache_write_tokens: r.get::<_, i64>(3)? as u64,
                cost_micros: (unpriced == 0).then_some(r.get::<_, i64>(4)? as u64),
            })
        },
    )
}

/// One project's transcript, or every project's.
pub fn clear(conn: &Connection, project_id: Option<&str>) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM ai_chat WHERE (?1 IS NULL OR project_id = ?1)",
        params![project_id],
    )
}

pub fn retention_days(conn: &Connection) -> i64 {
    crate::db::all_settings(conn)
        .ok()
        .and_then(|s| s.get(RETENTION_SETTING).and_then(|v| v.parse::<i64>().ok()))
        .filter(|d| [30, 90, 365].contains(d))
        .unwrap_or(DEFAULT_RETENTION_DAYS)
}

/// Takes out what is older than the retention. A conversation that loses
/// its oldest messages so loses what Anthropic's thinking blocks are bound
/// to, so the thinking of what is left of it is taken out with them.
pub fn prune(conn: &Connection, now_ms: i64) -> rusqlite::Result<usize> {
    let before = now_ms - retention_days(conn) * 86_400_000;
    let cut: Vec<String> = conn
        .prepare("SELECT DISTINCT project_id FROM ai_chat WHERE at_ms < ?1")?
        .query_map(params![before], |r| r.get(0))?
        .filter_map(Result::ok)
        .collect();
    let n = conn.execute("DELETE FROM ai_chat WHERE at_ms < ?1", params![before])?;
    for project in &cut {
        strip_thinking(conn, project)?;
    }
    Ok(n)
}

/// Writes a message's new form in place of its old one.
pub fn set_message(conn: &Connection, id: i64, message: &Message) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE ai_chat SET body = ?2 WHERE id = ?1",
        params![id, serde_json::to_string(message).unwrap_or_default()],
    )?;
    Ok(())
}

/// Takes every thinking block out of a project's conversation: what a
/// conversation sends once it can no longer send what came first.
/// Removing all of them is always accepted, and nothing else is changed.
pub fn strip_thinking(conn: &Connection, project_id: &str) -> rusqlite::Result<usize> {
    let rows: Vec<(i64, String)> = conn
        .prepare("SELECT id, body FROM ai_chat WHERE project_id = ?1 AND body LIKE '%thinking%'")?
        .query_map(params![project_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .filter_map(Result::ok)
        .collect();
    let mut n = 0;
    for (id, body) in rows {
        let Ok(message) = serde_json::from_str::<Message>(&body) else {
            continue;
        };
        let plain = super::provider::without_thinking(&message);
        if plain != message {
            set_message(conn, id, &plain)?;
            n += 1;
        }
    }
    Ok(n)
}

pub fn purge_orphans(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM ai_chat WHERE project_id NOT IN (SELECT id FROM projects)",
        [],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_is_kept_among_the_messages_and_is_never_one_of_them() {
        let conn = Connection::open_in_memory().unwrap();
        tables(&conn).unwrap();
        cost_columns(&conn).unwrap();
        grounding_column(&conn).unwrap();
        let said = |t: &str| Message::User { text: t.into() };
        let first = add(
            &conn,
            "p1",
            1,
            "anthropic",
            "m",
            Usage::default(),
            &said("one"),
        )
        .unwrap();
        let note = add_note(
            &conn,
            "p1",
            2,
            "error",
            "Could not reach the provider: \"reset\"",
        )
        .unwrap();
        add(
            &conn,
            "p1",
            3,
            "anthropic",
            "m",
            Usage::default(),
            &said("two"),
        )
        .unwrap();
        add_note(&conn, "p2", 4, "notice", "another project's").unwrap();
        // No provider is sent it, and it does not count against the limit.
        let listed = list(&conn, "p1", 2).unwrap();
        assert_eq!(
            listed.iter().map(|r| r.message.clone()).collect::<Vec<_>>(),
            [said("one"), said("two")]
        );
        // The panel is: in its place, in its words.
        assert_eq!(
            notes(&conn, "p1", first).unwrap(),
            [Note {
                id: note,
                at_ms: 2,
                kind: "error".into(),
                text: "Could not reach the provider: \"reset\"".into()
            }]
        );
        assert!(notes(&conn, "p1", note + 1).unwrap().is_empty());
        // It costs nothing and goes with its conversation.
        assert_eq!(totals(&conn, "p1").unwrap().input_tokens, 0);
        assert_eq!(clear(&conn, Some("p1")).unwrap(), 3);
    }

    #[test]
    fn a_transcript_reads_back_in_order_counts_its_tokens_and_is_pruned_and_cleared() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        let day = 86_400_000;
        add(
            &c,
            "p1",
            100 * day,
            "anthropic",
            "claude-opus-5-5",
            Usage::default(),
            &Message::User { text: "old".into() },
        )
        .unwrap();
        add(
            &c,
            "p1",
            200 * day,
            "anthropic",
            "claude-opus-5-5",
            Usage {
                input_tokens: 10,
                output_tokens: 3,
                ..Default::default()
            },
            &Message::User { text: "new".into() },
        )
        .unwrap();
        add(
            &c,
            "p2",
            200 * day,
            "openai",
            "gpt-6-astra",
            Usage {
                input_tokens: 1,
                output_tokens: 1,
                ..Default::default()
            },
            &Message::User {
                text: "other".into(),
            },
        )
        .unwrap();
        assert_eq!(
            list(&c, "p1", 10)
                .unwrap()
                .iter()
                .map(|r| r.message.clone())
                .collect::<Vec<_>>(),
            [
                Message::User { text: "old".into() },
                Message::User { text: "new".into() }
            ]
        );
        assert_eq!(
            totals(&c, "p1").unwrap(),
            Usage {
                input_tokens: 10,
                output_tokens: 3,
                ..Default::default()
            }
        );
        assert_eq!(prune(&c, 201 * day).unwrap(), 1, "90 days by default");
        crate::db::set_setting(&c, RETENTION_SETTING, Some("30")).unwrap();
        assert_eq!(retention_days(&c), 30);
        assert_eq!(clear(&c, Some("p1")).unwrap(), 1);
        assert_eq!(
            clear(&c, None).unwrap(),
            1,
            "Clear all takes every project's"
        );
    }

    /// A project's cost is the sum of its messages' where every message
    /// that used tokens has a price, and not known otherwise; a database
    /// from before the cost columns gains them.
    #[test]
    fn a_conversation_s_cost_is_known_only_when_every_turn_is_priced() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        let priced = |cost| Usage {
            input_tokens: 100,
            output_tokens: 10,
            cache_read_tokens: 80,
            cache_write_tokens: 5,
            cost_micros: Some(cost),
        };
        add(
            &c,
            "p1",
            1,
            "anthropic",
            "claude-opus-5-5",
            Usage::default(),
            &Message::User { text: "q".into() },
        )
        .unwrap();
        add(
            &c,
            "p1",
            2,
            "anthropic",
            "claude-opus-5-5",
            priced(700),
            &Message::User { text: "a".into() },
        )
        .unwrap();
        add(
            &c,
            "p1",
            3,
            "anthropic",
            "claude-opus-5-5",
            priced(300),
            &Message::User { text: "b".into() },
        )
        .unwrap();
        let t = totals(&c, "p1").unwrap();
        assert_eq!(
            (
                t.input_tokens,
                t.cache_read_tokens,
                t.cache_write_tokens,
                t.cost_micros
            ),
            (200, 160, 10, Some(1000))
        );
        assert_eq!(
            list(&c, "p1", 10).unwrap()[1].usage,
            priced(700),
            "read back as written"
        );
        add(
            &c,
            "p1",
            4,
            "openai",
            "gpt-anything",
            Usage {
                input_tokens: 5,
                output_tokens: 5,
                ..Default::default()
            },
            &Message::User { text: "c".into() },
        )
        .unwrap();
        assert_eq!(
            totals(&c, "p1").unwrap().cost_micros,
            None,
            "one turn with no price makes the total unknown"
        );

        // A schema-14 table, as an installed copy has it, gains the columns.
        let old = Connection::open_in_memory().unwrap();
        tables(&old).unwrap();
        old.execute("INSERT INTO ai_chat (project_id, at_ms, input_tokens, output_tokens, body) VALUES ('p', 1, 3, 4, '{}')", []).unwrap();
        cost_columns(&old).unwrap();
        cost_columns(&old).unwrap();
        let (read, cost): (i64, Option<i64>) = old
            .query_row(
                "SELECT cache_read_tokens, cost_micros FROM ai_chat",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((read, cost), (0, None), "old rows: no cache, no price");
    }

    /// The marks of an answer are kept with its row and read back with it;
    /// a row with none reads as none, and a database from before the column
    /// gains it.
    #[test]
    fn the_marks_of_an_answer_are_kept_with_its_row() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        let said = |t: &str| Message::Assistant {
            text: t.into(),
            calls: vec![],
            native: None,
            provider: "anthropic".into(),
        };
        let one = add(
            &c,
            "p1",
            1,
            "anthropic",
            "m",
            Usage::default(),
            &said("An answer."),
        )
        .unwrap();
        let two = add(
            &c,
            "p1",
            2,
            "anthropic",
            "m",
            Usage::default(),
            &said("Another."),
        )
        .unwrap();
        let marks = super::super::grounding::Grounding {
            invented: vec!["ev:col-1/dev-a/3/arp/ffffffffffff".into()],
            uncited_sentences: vec!["The gateway is 192.0.2.1.".into()],
            mismatched: vec![super::super::grounding::Mismatch {
                sentence: "On Gi1/0/9.".into(),
                handles: vec!["ev:col-1/dev-a/3/arp/0123456789ab".into()],
                missing: vec!["Gi1/0/9".into()],
            }],
        };
        set_grounding(&c, one, &marks).unwrap();
        let rows = list(&c, "p1", 10).unwrap();
        assert_eq!(rows[0].grounding.as_ref(), Some(&marks));
        assert_eq!(rows[1].id, two);
        assert!(
            rows[1].grounding.is_none(),
            "an answer with nothing marked has no marks"
        );
        // Nothing to mark is not written.
        set_grounding(&c, two, &Default::default()).unwrap();
        assert!(list(&c, "p1", 10).unwrap()[1].grounding.is_none());

        let old = Connection::open_in_memory().unwrap();
        tables(&old).unwrap();
        cost_columns(&old).unwrap();
        old.execute("INSERT INTO ai_chat (project_id, at_ms, input_tokens, output_tokens, body) VALUES ('p', 1, 3, 4, '{\"role\":\"user\",\"text\":\"q\"}')", []).unwrap();
        grounding_column(&old).unwrap();
        grounding_column(&old).unwrap();
        assert!(
            list(&old, "p", 10).unwrap()[0].grounding.is_none(),
            "old rows: none"
        );
    }
}
