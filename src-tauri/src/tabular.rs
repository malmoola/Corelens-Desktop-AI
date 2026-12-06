//! Text a spreadsheet or another program reads: CSV cells and times.
//!
//! A cell is quoted when it holds a comma, a quote or a line break, so a
//! device's multi-line reply stays one cell. A cell a spreadsheet would
//! evaluate — one that begins with `=`, `+`, `-` or `@`, or with a tab or a
//! carriage return — is written with a `'` in front so it is shown as text.
//! A cell that already begins with apostrophes before one of those gets one
//! more, which keeps the guard reversible: [`unguard`] takes exactly one off
//! wherever [`csv_cell`] put one on, and nothing else.

/// The characters that make a spreadsheet read a cell as a formula.
const FORMULA_START: [char; 6] = ['=', '+', '-', '@', '\t', '\r'];

fn needs_guard(s: &str) -> bool {
    s.trim_start_matches('\'').starts_with(FORMULA_START)
}

/// One cell, guarded and quoted as needed.
pub fn csv_cell(value: &str) -> String {
    let guarded = if needs_guard(value) {
        format!("'{value}")
    } else {
        value.to_string()
    };
    if guarded.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

/// Rows of cells as CSV, lines ended with CRLF as RFC 4180 has them.
pub fn to_csv<R: AsRef<[String]>>(rows: &[R]) -> String {
    let mut out = String::new();
    for row in rows {
        let cells: Vec<String> = row.as_ref().iter().map(|c| csv_cell(c)).collect();
        out.push_str(&cells.join(","));
        out.push_str("\r\n");
    }
    out
}

/// A cell as [`csv_cell`] was given it, once the CSV quoting is undone.
#[cfg(test)]
pub fn unguard(cell: &str) -> &str {
    match cell.strip_prefix('\'') {
        Some(rest) if needs_guard(rest) => rest,
        _ => cell,
    }
}

/// A time as ISO 8601 in UTC, to the second: `2025-10-24T00:00:00Z`.
pub fn iso_utc(ms: i64) -> String {
    let w = crate::mcp::audit_time(ms);
    // `YYYY-MM-DD HH:MM:SS UTC`
    format!("{}T{}Z", &w[..10], &w[11..19])
}

/// Reads CSV as [`to_csv`] writes it: quoted cells with doubled quotes,
/// commas and line breaks inside them, CRLF between rows.
#[cfg(test)]
pub fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cell.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                cell.push(c);
            }
        } else {
            match c {
                '"' => quoted = true,
                ',' => row.push(std::mem::take(&mut cell)),
                '\r' if chars.peek() == Some(&'\n') => {}
                '\n' => {
                    row.push(std::mem::take(&mut cell));
                    rows.push(std::mem::take(&mut row));
                }
                _ => cell.push(c),
            }
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows.into_iter()
        .map(|r| r.iter().map(|c| unguard(c).to_string()).collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commas_quotes_and_line_breaks_stay_inside_one_cell() {
        let row = vec![
            "a,b".to_string(),
            "say \"hi\"".into(),
            "line one\nline two\r\nthree".into(),
            "plain".into(),
        ];
        let csv = to_csv(std::slice::from_ref(&row));
        assert_eq!(
            csv,
            "\"a,b\",\"say \"\"hi\"\"\",\"line one\nline two\r\nthree\",plain\r\n"
        );
        assert_eq!(parse_csv(&csv), vec![row]);
    }

    #[test]
    fn a_cell_a_spreadsheet_would_evaluate_is_written_as_text() {
        for (given, written) in [
            ("=1+1", "'=1+1"),
            ("+44 20", "'+44 20"),
            ("-5", "'-5"),
            ("@SUM(A1)", "'@SUM(A1)"),
            ("\tx", "'\tx"),
            ("'=already", "''=already"),
            ("it's", "it's"),
            ("a=b", "a=b"),
        ] {
            assert_eq!(csv_cell(given), written, "{given:?}");
            assert_eq!(unguard(written), given, "{written:?} reads back");
        }
        assert_eq!(
            csv_cell("=HYPERLINK(\"x\",\"y\")"),
            "\"'=HYPERLINK(\"\"x\"\",\"\"y\"\")\""
        );
        assert_eq!(csv_cell("\rx"), "\"'\rx\"");
    }

    #[test]
    fn times_are_iso_8601_in_utc() {
        assert_eq!(iso_utc(1_761_264_000_000), "2025-10-24T00:00:00Z");
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
    }
}
