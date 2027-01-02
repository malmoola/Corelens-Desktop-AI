//! A record of everything a client asked of Corelens and was given.
//!
//! One row per tool call: when, which project, which tool and arguments,
//! the device and address it touched, the command sent to a device, how it
//! ended, and the result **as returned** — after redaction, so this table
//! holds nothing the client was not given. It is the record of what left
//! Corelens, which is why it keeps the text a debug log never would. In the
//! database, deleted with its project, never in a project export or the
//! shared folder; read, cleared and exported from Settings as a change
//! record, as JSON lines or as CSV.

use corelens_diagnose::report::counted;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use super::redact;

/// Schema 9.
pub fn tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS mcp_audit (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            at_ms INTEGER NOT NULL,
            project_id TEXT,
            tool TEXT NOT NULL,
            arguments TEXT NOT NULL DEFAULT '{}',
            device TEXT NOT NULL DEFAULT '',
            address TEXT NOT NULL DEFAULT '',
            command TEXT NOT NULL DEFAULT '',
            outcome TEXT NOT NULL,
            result TEXT NOT NULL DEFAULT '',
            bytes INTEGER NOT NULL DEFAULT 0,
            duration_ms INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS mcp_audit_time ON mcp_audit (at_ms DESC);",
    )
}

/// Schema 27: each row says which investigation it was part of. A row
/// written before this has NULL there, read as [`NOT_RECORDED`]; a row
/// written since has the investigation's id, or an empty string where the
/// call was part of none. A column already there is left alone.
pub fn investigation_column(conn: &Connection) -> rusqlite::Result<()> {
    let has = conn
        .prepare("PRAGMA table_info(mcp_audit)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .filter_map(|r| r.ok())
        .any(|name| name == "investigation_id");
    if !has {
        conn.execute("ALTER TABLE mcp_audit ADD COLUMN investigation_id TEXT", [])?;
    }
    conn.execute(
        "CREATE INDEX IF NOT EXISTS mcp_audit_investigation ON mcp_audit (investigation_id, at_ms)",
        [],
    )?;
    Ok(())
}

/// What a row written before rows carried their investigation says of it.
pub const NOT_RECORDED: &str = "not recorded";

/// One call, as it is written down.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: i64,
    pub at_ms: i64,
    pub project_id: Option<String>,
    pub tool: String,
    pub arguments: String,
    pub device: String,
    pub address: String,
    pub command: String,
    /// `ok`, `error` or `withheld`.
    pub outcome: String,
    pub result: String,
    pub bytes: i64,
    pub duration_ms: i64,
    /// The investigation the call was part of. Written as an empty string
    /// when it was part of none; read back as `None` only from a row written
    /// before the record kept it.
    pub investigation_id: Option<String>,
}

impl Entry {
    /// The investigation as the record shows it: its id, nothing where the
    /// call was part of none, or [`NOT_RECORDED`] for an older row.
    pub fn investigation(&self) -> &str {
        self.investigation_id.as_deref().unwrap_or(NOT_RECORDED)
    }
}

/// The tool name an audit row of a local-only change carries; such a row
/// belongs to no project and is listed with every project's.
pub const LOCAL_ONLY_TOOL: &str = "local_only";

/// The tool name an audit row of a terminal copilot question carries: the
/// device, its address, the lines and their size, never their text.
pub const COPILOT_TOOL: &str = "copilot";

/// The most characters kept of each text of a row but its result, which is
/// capped before it is returned: the caller wrote them, at any length.
const KEPT: usize = 16_000;

/// `text` on one line, as a field of a Markdown record holds it: a line
/// break in it would begin a heading or an entry of its own, and markup in
/// it would be drawn.
pub(crate) fn one_line(text: &str) -> String {
    let flat: String = text
        .chars()
        .map(|c| match c {
            '\u{2028}' | '\u{2029}' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    flat.replace('<', "&lt;").replace("](", "] (")
}

pub fn record(conn: &Connection, e: &Entry) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO mcp_audit (at_ms, project_id, tool, arguments, device, address, command, outcome, result, bytes, duration_ms, investigation_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![e.at_ms, e.project_id, redact::cut(&e.tool, 200), redact::cut(&e.arguments, KEPT), redact::cut(&e.device, 1_000), redact::cut(&e.address, 1_000), redact::cut(&e.command, KEPT), e.outcome, e.result, e.bytes, e.duration_ms, e.investigation_id.as_deref().unwrap_or("")],
    )?;
    Ok(conn.last_insert_rowid())
}

const COLUMNS: &str = "id, at_ms, project_id, tool, arguments, device, address, command, outcome, result, bytes, duration_ms, investigation_id";

fn entry(r: &rusqlite::Row<'_>) -> rusqlite::Result<Entry> {
    Ok(Entry {
        id: r.get(0)?,
        at_ms: r.get(1)?,
        project_id: r.get(2)?,
        tool: r.get(3)?,
        arguments: r.get(4)?,
        device: r.get(5)?,
        address: r.get(6)?,
        command: r.get(7)?,
        outcome: r.get(8)?,
        result: r.get(9)?,
        bytes: r.get(10)?,
        duration_ms: r.get(11)?,
        investigation_id: r.get(12)?,
    })
}

/// Newest first; one project's when named.
pub fn list(
    conn: &Connection,
    project_id: Option<&str>,
    limit: i64,
) -> rusqlite::Result<Vec<Entry>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM mcp_audit WHERE (?1 IS NULL OR project_id = ?1 OR (project_id IS NULL AND tool = 'local_only')) ORDER BY at_ms DESC, id DESC LIMIT ?2"
    ))?;
    let rows = stmt.query_map(params![project_id, limit], entry)?;
    rows.collect()
}

/// The rows of one investigation of a project, oldest first: the calls
/// made inside it and what happened to it. Nothing else written in the
/// same minutes is among them.
pub fn of_investigation(
    conn: &Connection,
    project_id: &str,
    investigation_id: &str,
) -> rusqlite::Result<Vec<Entry>> {
    if investigation_id.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(&format!("SELECT {COLUMNS} FROM mcp_audit WHERE investigation_id = ?1 AND project_id = ?2 ORDER BY at_ms, id"))?;
    let rows = stmt.query_map(params![investigation_id, project_id], entry)?;
    rows.collect()
}

/// The app setting for how many days the record is kept: 30, 90 or 365.
pub const RETENTION_SETTING: &str = "aiAuditRetentionDays";
pub const DEFAULT_RETENTION_DAYS: i64 = 90;
/// The most the record may hold, as five files of 10 MB would: past it,
/// the oldest calls go first.
pub const SIZE_CAP: i64 = 5 * 10 * 1024 * 1024;

pub fn retention_days(conn: &Connection) -> i64 {
    crate::db::all_settings(conn)
        .ok()
        .and_then(|s| s.get(RETENTION_SETTING).and_then(|v| v.parse::<i64>().ok()))
        .filter(|d| [30, 90, 365].contains(d))
        .unwrap_or(DEFAULT_RETENTION_DAYS)
}

/// Keeps the record inside its retention and its size: calls older than
/// the retention are removed, then the oldest until what is left fits
/// [`SIZE_CAP`]. The change record follows the same retention. The ledger
/// is pruned at the same retention but never to fit a size, and only when
/// its anchors can be signed ([`super::ledger_sign::prune`]), so a flood of
/// calls never pushes a change's records out of it.
pub fn prune(conn: &Connection, now_ms: i64) -> rusqlite::Result<usize> {
    let days = retention_days(conn);
    let before = now_ms - days * 86_400_000;
    let mut removed = conn.execute("DELETE FROM mcp_audit WHERE at_ms < ?1", params![before])?;
    let total: i64 = conn.query_row(
        "SELECT COALESCE(SUM(LENGTH(result) + LENGTH(arguments) + LENGTH(command) + LENGTH(device) + LENGTH(address) + 256), 0) FROM mcp_audit",
        [],
        |r| r.get(0),
    )?;
    if total > SIZE_CAP {
        // The newest rows that fit, by a running total from the newest.
        removed += conn.execute(
            "DELETE FROM mcp_audit WHERE id IN (
                SELECT id FROM (
                    SELECT id, SUM(LENGTH(result) + LENGTH(arguments) + LENGTH(command) + LENGTH(device) + LENGTH(address) + 256) OVER (ORDER BY at_ms DESC, id DESC) AS kept
                    FROM mcp_audit
                ) WHERE kept > ?1
            )",
            params![SIZE_CAP],
        )?;
    }
    removed += crate::mcp::changes::store::prune(conn, now_ms, days)?;
    Ok(removed)
}

/// Empties the activity list of one project, or of every project. Only
/// the list: the ledger keeps its records of the same calls.
pub fn clear(conn: &Connection, project_id: Option<&str>) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM mcp_audit WHERE (?1 IS NULL OR project_id = ?1)",
        params![project_id],
    )
}

/// Rows of projects that no longer exist.
pub fn purge_orphans(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute("DELETE FROM mcp_audit WHERE project_id IS NOT NULL AND project_id NOT IN (SELECT id FROM projects)", [])
}

/// A time as the record shows it, in UTC.
pub fn when(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// `text` inside a pair of backticks: one line, no backtick of its own.
fn code(text: &str) -> String {
    text.replace('`', "'")
        .replace(|c: char| c.is_control(), " ")
}

/// The rows, oldest first, as a change record a person can read and file.
pub fn change_record(project: &str, entries: &[Entry]) -> String {
    let mut out = format!(
        "# Change record — {}\n\nWhat an AI assistant asked Corelens Desktop AI to do, and what Corelens returned to it, \
         with passwords, keys and community strings removed. Oldest first. {}.\n\n",
        one_line(project),
        counted(entries.len(), "call", "calls")
    );
    for e in entries.iter().rev() {
        out.push_str(&format!(
            "## {} — {}{}\n\n",
            when(e.at_ms),
            one_line(&e.tool),
            if e.device.is_empty() {
                String::new()
            } else {
                format!(" on {}", one_line(&e.device))
            }
        ));
        if !e.address.is_empty() {
            out.push_str(&format!("- Address: {}\n", one_line(&e.address)));
        }
        if !e.command.is_empty() {
            out.push_str(&format!("- Command: `{}`\n", code(&e.command)));
        }
        if !e.investigation().is_empty() {
            out.push_str(&format!("- Investigation: {}\n", e.investigation()));
        }
        out.push_str(&format!(
            "- Arguments: `{}`\n- Outcome: {} ({} bytes, {} ms)\n\n",
            code(&e.arguments),
            e.outcome,
            e.bytes,
            e.duration_ms
        ));
        if !e.result.is_empty() {
            out.push_str("```text\n");
            out.push_str(&e.result.replace("```", "'''"));
            if !e.result.ends_with('\n') {
                out.push('\n');
            }
            out.push_str("```\n\n");
        }
    }
    out
}

/// The columns of [`export_csv`], in order.
pub const CSV_COLUMNS: [&str; 14] = [
    "id",
    "time",
    "at_ms",
    "project_id",
    "tool",
    "arguments",
    "device",
    "address",
    "command",
    "outcome",
    "result",
    "bytes",
    "duration_ms",
    "investigation",
];

/// One line of [`export_jsonl`]: the row as the record keeps it, and its
/// time as ISO 8601.
#[derive(Serialize)]
struct Line<'a> {
    time: String,
    #[serde(flatten)]
    entry: &'a Entry,
}

/// The rows, oldest first, one JSON object to a line, for a program to read.
pub fn export_jsonl(entries: &[Entry]) -> String {
    let mut out = String::new();
    for e in entries.iter().rev() {
        let line = serde_json::to_string(&Line {
            time: crate::tabular::iso_utc(e.at_ms),
            entry: e,
        })
        .unwrap_or_default();
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// The rows, oldest first, as CSV with a header row. A result keeps its
/// line breaks inside its cell; the investigation column is as the record
/// shows it ([`Entry::investigation`]).
pub fn export_csv(entries: &[Entry]) -> String {
    let mut rows: Vec<Vec<String>> = vec![CSV_COLUMNS.iter().map(|c| c.to_string()).collect()];
    for e in entries.iter().rev() {
        rows.push(vec![
            e.id.to_string(),
            crate::tabular::iso_utc(e.at_ms),
            e.at_ms.to_string(),
            e.project_id.clone().unwrap_or_default(),
            e.tool.clone(),
            e.arguments.clone(),
            e.device.clone(),
            e.address.clone(),
            e.command.clone(),
            e.outcome.clone(),
            e.result.clone(),
            e.bytes.to_string(),
            e.duration_ms.to_string(),
            e.investigation().to_string(),
        ]);
    }
    crate::tabular::to_csv(&rows)
}

#[cfg(test)]
mod retention_tests {
    use super::*;

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&c);
        c
    }

    fn row(at_ms: i64, result: &str) -> Entry {
        Entry {
            at_ms,
            tool: "get_device".into(),
            outcome: "ok".into(),
            result: result.into(),
            ..Default::default()
        }
    }

    #[test]
    fn calls_past_the_retention_go_and_the_setting_chooses_it() {
        let c = conn();
        let now = 400 * 86_400_000;
        record(&c, &row(now - 100 * 86_400_000, "old")).unwrap();
        record(&c, &row(now - 40 * 86_400_000, "middle")).unwrap();
        record(&c, &row(now - 86_400_000, "new")).unwrap();
        prune(&c, now).unwrap();
        let left: Vec<String> = list(&c, None, 10)
            .unwrap()
            .into_iter()
            .map(|e| e.result)
            .collect();
        assert_eq!(left, ["new", "middle"], "90 days by default");
        crate::db::set_setting(&c, RETENTION_SETTING, Some("30")).unwrap();
        prune(&c, now).unwrap();
        assert_eq!(list(&c, None, 10).unwrap().len(), 1);
        crate::db::set_setting(&c, RETENTION_SETTING, Some("7")).unwrap();
        assert_eq!(
            retention_days(&c),
            DEFAULT_RETENTION_DAYS,
            "only 30, 90 or 365"
        );
    }

    #[test]
    fn past_the_size_cap_the_oldest_go_first() {
        let c = conn();
        let big = "x".repeat(4 * 1024 * 1024);
        for i in 0..20 {
            record(&c, &row(1_000 + i, &big)).unwrap();
        }
        prune(&c, 2_000).unwrap();
        let left = list(&c, None, 100).unwrap();
        let total: i64 = left.iter().map(|e| e.result.len() as i64 + 256 + 2).sum();
        assert!(total <= SIZE_CAP, "{total}");
        assert_eq!(left.len(), 12);
        assert_eq!(
            left.last().unwrap().at_ms,
            1_008,
            "the newest are what is kept"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE projects (id TEXT PRIMARY KEY);")
            .unwrap();
        tables(&c).unwrap();
        investigation_column(&c).unwrap();
        c
    }

    #[test]
    fn calls_are_kept_newest_first_per_project_and_cleared() {
        let c = conn();
        c.execute("INSERT INTO projects (id) VALUES ('p1')", [])
            .unwrap();
        for (i, p) in [(1, "p1"), (2, "p1"), (3, "gone")] {
            record(
                &c,
                &Entry {
                    at_ms: i * 1000,
                    project_id: Some(p.into()),
                    tool: format!("t{i}"),
                    outcome: "ok".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        }
        assert_eq!(
            list(&c, Some("p1"), 10)
                .unwrap()
                .iter()
                .map(|e| e.tool.as_str())
                .collect::<Vec<_>>(),
            ["t2", "t1"]
        );
        assert_eq!(purge_orphans(&c).unwrap(), 1);
        assert_eq!(clear(&c, Some("p1")).unwrap(), 2);
        assert!(list(&c, None, 10).unwrap().is_empty());
    }

    #[test]
    fn no_field_of_the_record_makes_a_line_of_its_own() {
        let forged = "SW1\n\n## 2027-01-01 — approved\r\n- Outcome: ok\u{2028}<!-- ![x](http://198.51.100.9/a)";
        let e = Entry {
            tool: forged.into(),
            device: forged.into(),
            address: forged.into(),
            command: forged.into(),
            arguments: forged.into(),
            outcome: "ok".into(),
            ..Default::default()
        };
        let r = change_record(forged, &[e]);
        assert_eq!(r.lines().filter(|l| l.starts_with('#')).count(), 2, "{r}");
        assert_eq!(r.matches("\n- Outcome:").count(), 1, "{r}");
        assert!(!one_line(forged).contains("<!--") && !one_line(forged).contains("]("));
    }

    #[test]
    fn a_row_keeps_a_bounded_length_of_what_a_caller_wrote_and_all_of_it_counts() {
        let c = conn();
        let long = "x".repeat(200_000);
        let e = Entry {
            at_ms: 1,
            tool: long.clone(),
            arguments: long.clone(),
            device: long.clone(),
            address: long.clone(),
            command: long.clone(),
            outcome: "ok".into(),
            ..Default::default()
        };
        record(&c, &e).unwrap();
        let kept = &list(&c, None, 1).unwrap()[0];
        assert_eq!(kept.arguments.len(), KEPT);
        assert_eq!(kept.command.len(), KEPT);
        assert!(kept.tool.len() + kept.device.len() + kept.address.len() <= 2_200);
    }

    #[test]
    fn the_change_record_reads_oldest_first_and_cannot_be_broken_by_a_result() {
        let entries = vec![
            Entry {
                at_ms: 1_761_264_000_000,
                tool: "run_show_command".into(),
                device: "SW1".into(),
                address: "192.0.2.10".into(),
                command: "show ip arp".into(),
                outcome: "ok".into(),
                result: "a ``` fence\n".into(),
                arguments: "{}".into(),
                ..Default::default()
            },
            Entry {
                at_ms: 1_761_260_400_000,
                tool: "list_devices".into(),
                outcome: "ok".into(),
                arguments: "{}".into(),
                ..Default::default()
            },
        ];
        let md = change_record("Example project", &entries);
        assert!(md.find("list_devices").unwrap() < md.find("run_show_command").unwrap());
        assert!(
            md.contains("## 2025-10-24 00:00:00 UTC — run_show_command on SW1"),
            "{md}"
        );
        assert!(md.contains("- Command: `show ip arp`"));
        assert_eq!(
            md.matches("```").count(),
            2,
            "a fence in a result does not end the block: {md}"
        );
    }

    /// Rows of two projects and a local-only change, in the database.
    fn three_rows() -> Connection {
        let c = conn();
        c.execute("INSERT INTO projects (id) VALUES ('p1'), ('p2')", [])
            .unwrap();
        let rows = [
            Entry {
                at_ms: 1_761_260_400_000,
                project_id: Some("p1".into()),
                tool: "run_show_command".into(),
                arguments: r#"{"device":"SW1","command":"show run, brief"}"#.into(),
                device: "SW1".into(),
                address: "192.0.2.10".into(),
                command: "show running-config".into(),
                outcome: "ok".into(),
                result: "hostname SW1\ninterface Gi1/0/1\n description \"uplink, to core\"\n=1+1\n"
                    .into(),
                bytes: 64,
                duration_ms: 120,
                ..Default::default()
            },
            Entry {
                at_ms: 1_761_260_500_000,
                project_id: Some("p2".into()),
                tool: "list_devices".into(),
                device: "OTHER-CUSTOMER".into(),
                outcome: "ok".into(),
                result: "OTHER-CUSTOMER".into(),
                ..Default::default()
            },
            Entry {
                at_ms: 1_761_260_600_000,
                project_id: None,
                tool: LOCAL_ONLY_TOOL.into(),
                outcome: "ok".into(),
                result: "Local only turned on".into(),
                ..Default::default()
            },
            Entry {
                at_ms: 1_761_264_000_000,
                project_id: Some("p1".into()),
                tool: "get_device".into(),
                arguments: "{}".into(),
                device: "-SW2".into(),
                address: "@host".into(),
                outcome: "error".into(),
                result: "+no such device".into(),
                ..Default::default()
            },
        ];
        for e in &rows {
            record(&c, e).unwrap();
        }
        c
    }

    #[test]
    fn json_lines_round_trip_oldest_first_and_hold_only_the_projects_rows() {
        let c = three_rows();
        let entries = list(&c, Some("p1"), 100).unwrap();
        let text = export_jsonl(&entries);
        assert!(
            !text.contains("OTHER-CUSTOMER"),
            "another project's row is not exported: {text}"
        );
        let back: Vec<Entry> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let mut expected = entries.clone();
        expected.reverse();
        assert_eq!(back, expected, "every field of every row comes back");
        assert_eq!(
            back.iter().map(|e| e.tool.as_str()).collect::<Vec<_>>(),
            ["run_show_command", LOCAL_ONLY_TOOL, "get_device"]
        );
        let first: serde_json::Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
        assert_eq!(first["time"], "2025-10-23T23:00:00Z");
        assert_eq!(
            text.lines().count(),
            3,
            "one line per row, a result's line breaks escaped"
        );
    }

    #[test]
    fn csv_round_trips_line_breaks_commas_and_cells_a_spreadsheet_would_evaluate() {
        let c = three_rows();
        let entries = list(&c, Some("p1"), 100).unwrap();
        let text = export_csv(&entries);
        assert!(
            !text.contains("OTHER-CUSTOMER"),
            "another project's row is not exported: {text}"
        );
        // A spreadsheet reads only the start of a cell as a formula; a line
        // inside a quoted cell is left as it was.
        assert!(
            text.contains(",'-SW2,'@host,")
                && text.contains(",'+no such device,")
                && text.contains("\n=1+1\n"),
            "{text}"
        );
        for line in text.split("\r\n") {
            for cell in line.split(',') {
                assert!(
                    !cell.starts_with(['=', '+', '-', '@']),
                    "a formula cell {cell:?} in {line:?}"
                );
            }
        }
        let rows = crate::tabular::parse_csv(&text);
        assert_eq!(rows[0], CSV_COLUMNS);
        let back: Vec<Entry> = rows[1..]
            .iter()
            .map(|r| Entry {
                id: r[0].parse().unwrap(),
                at_ms: r[2].parse().unwrap(),
                project_id: Some(r[3].clone()).filter(|p| !p.is_empty()),
                tool: r[4].clone(),
                arguments: r[5].clone(),
                device: r[6].clone(),
                address: r[7].clone(),
                command: r[8].clone(),
                outcome: r[9].clone(),
                result: r[10].clone(),
                bytes: r[11].parse().unwrap(),
                duration_ms: r[12].parse().unwrap(),
                investigation_id: Some(r[13].clone()),
            })
            .collect();
        let mut expected = entries.clone();
        expected.reverse();
        assert_eq!(back, expected);
        assert_eq!(rows[1][1], "2025-10-23T23:00:00Z");
    }

    /// An investigation's rows are found by its id, oldest first; a call
    /// outside it in the same minutes, another project's row that names the
    /// same id, and a row from before the record kept investigations are not.
    #[test]
    fn an_investigations_rows_are_found_by_its_id_and_nothing_else_is() {
        let c = conn();
        let at = |i: i64| 1_761_264_000_000 + i * 1_000;
        let write = |i: i64, project: &str, tool: &str, inv: Option<&str>| {
            record(
                &c,
                &Entry {
                    at_ms: at(i),
                    project_id: Some(project.into()),
                    tool: tool.into(),
                    outcome: "ok".into(),
                    investigation_id: inv.map(String::from),
                    ..Default::default()
                },
            )
            .unwrap()
        };
        write(1, "p1", "propose_investigation", Some("inv-a"));
        write(2, "p1", "run_show_command", None);
        write(3, "p1", "run_show_command", Some("inv-a"));
        write(4, "p1", "run_show_command", Some("inv-b"));
        write(5, "p2", "run_show_command", Some("inv-a"));
        write(6, "p1", "close_investigation", Some("inv-a"));
        c.execute("INSERT INTO mcp_audit (at_ms, project_id, tool, outcome) VALUES (?1, 'p1', 'run_show_command', 'ok')", params![at(7)]).unwrap();

        let found = of_investigation(&c, "p1", "inv-a").unwrap();
        assert_eq!(
            found
                .iter()
                .map(|e| (e.at_ms, e.tool.as_str()))
                .collect::<Vec<_>>(),
            [
                (at(1), "propose_investigation"),
                (at(3), "run_show_command"),
                (at(6), "close_investigation")
            ]
        );
        assert!(
            of_investigation(&c, "p1", "").unwrap().is_empty(),
            "no id finds no rows, not every row outside one"
        );

        let all = list(&c, Some("p1"), 10).unwrap();
        let by_time = |i: i64| all.iter().find(|e| e.at_ms == at(i)).unwrap();
        assert_eq!(
            by_time(2).investigation(),
            "",
            "a call outside every investigation says so"
        );
        assert_eq!(
            by_time(7).investigation(),
            NOT_RECORDED,
            "an older row says it was not recorded"
        );
        let md = change_record("Example project", &all);
        assert!(
            md.contains("- Investigation: inv-a") && md.contains("- Investigation: not recorded"),
            "{md}"
        );
        assert_eq!(
            md.matches("- Investigation:").count(),
            5,
            "a row outside every investigation names none: {md}"
        );
    }
}
