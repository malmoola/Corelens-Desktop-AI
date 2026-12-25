//! One device's checks: its outputs read, its playbook's rules applied.

use std::collections::BTreeMap;

use regex::Regex;
use serde_json::Value;

use crate::analyses::port_order;
use crate::model::{DeviceInput, Finding, NotChecked};
use crate::parse::{self, Row, Templates};
use crate::playbook::{CheckSpec, Condition, Depth, Op, Playbook, Rule};

/// Device output on its way into a report: every piece passes this.
pub type Redact<'a> = &'a (dyn Fn(&str) -> String + Sync);

/// What one device's run came to.
#[derive(Debug, Default)]
pub struct DeviceEval {
    pub findings: Vec<Finding>,
    /// The checks that ran and found nothing.
    pub passed: Vec<String>,
    pub not_checked: Vec<NotChecked>,
    /// Table name → rows, in the tables' own field names.
    pub tables: BTreeMap<String, Vec<BTreeMap<String, String>>>,
    /// Command id → the rows it parsed into.
    pub rows: BTreeMap<String, Vec<Row>>,
    /// Table name → the answers that filled it, each with its rows.
    pub sources: Sources,
    /// Each command, as sent, that came back with an answer that said
    /// nothing, with why: refused, or not to be read.
    pub unread: BTreeMap<String, String>,
}

pub use crate::model::{Source, Sources};

/// The answer that filled row `row` of `table`.
pub fn source_of<'a>(sources: &'a Sources, table: &str, row: usize) -> Option<&'a Source> {
    sources.get(table)?.iter().find(|s| s.rows.contains(&row))
}

fn holds(cond: &Condition, row: &Row) -> bool {
    let v = parse::text(row, &cond.field);
    let want = cond.value.as_ref();
    let want_s = || {
        want.map(|w| match w {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        })
    };
    let want_n = || want.and_then(|w| w.as_f64().or_else(|| w.as_str().and_then(parse::number)));
    match cond.op {
        Op::Eq => want_s().is_some_and(|w| v.eq_ignore_ascii_case(&w)),
        Op::Ne => want_s().is_some_and(|w| !v.eq_ignore_ascii_case(&w)),
        Op::In | Op::NotIn => {
            let list: Vec<String> = want
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_lowercase)
                        .collect()
                })
                .unwrap_or_default();
            let found = list.contains(&v.to_lowercase());
            if cond.op == Op::In {
                found
            } else {
                !found
            }
        }
        Op::Matches | Op::NotMatches => {
            let Some(re) = want_s().and_then(|p| Regex::new(&p).ok()) else {
                return false;
            };
            re.is_match(&v) == (cond.op == Op::Matches)
        }
        Op::Gt | Op::Ge | Op::Lt | Op::Le => {
            let (Some(n), Some(w)) = (parse::number(&v), want_n()) else {
                return false;
            };
            match cond.op {
                Op::Gt => n > w,
                Op::Ge => n >= w,
                Op::Lt => n < w,
                _ => n <= w,
            }
        }
        Op::Empty => v.trim().is_empty(),
        Op::NotEmpty => !v.trim().is_empty(),
        Op::PctGt | Op::PctLt => {
            let of = cond
                .of
                .as_deref()
                .map(|f| parse::text(row, f))
                .and_then(|t| parse::number(&t));
            match (parse::number(&v), of, want_n()) {
                (Some(n), Some(d), Some(w)) if d > 0.0 => {
                    let pct = n / d * 100.0;
                    if cond.op == Op::PctGt {
                        pct > w
                    } else {
                        pct < w
                    }
                }
                _ => false,
            }
        }
        Op::MinutesLt => match (parse::minutes(&v), want_n()) {
            (Some(m), Some(w)) => m < w,
            _ => false,
        },
        Op::PerHourGt | Op::PerHourNotGt => {
            let above = match (per_hour(row, &cond.field, cond.of.as_deref()), want_n()) {
                (Some(r), Some(w)) => r > w,
                _ => false,
            };
            above == (cond.op == Op::PerHourGt)
        }
        Op::GtField => {
            let of = cond
                .of
                .as_deref()
                .map(|f| parse::text(row, f))
                .and_then(|t| parse::number(&t));
            matches!((parse::number(&v), of), (Some(n), Some(o)) if n > o)
        }
    }
}

/// A counter that only grows from boot as an average an hour over `of`,
/// the device's uptime: `None` when either cannot be read or no time has
/// passed.
fn per_hour(row: &Row, field: &str, of: Option<&str>) -> Option<f64> {
    let n = parse::number(&parse::text(row, field))?;
    let minutes = parse::minutes(&parse::text(row, of?))?;
    (minutes > 0.0).then_some(n / (minutes / 60.0))
}

/// The rows a check reads: its command's, each with the fields of the
/// commands it reads `with` (a row's own field wins), and, for each rate
/// it compares, that rate as `<field>_per_hour` so that what it says can
/// name it.
fn rows_for(check: &CheckSpec, rows: &[Row], all: &BTreeMap<String, Vec<Row>>) -> Vec<Row> {
    let mut joined = Row::new();
    for id in &check.with {
        for r in all.get(id).into_iter().flatten() {
            for (k, v) in r {
                if !joined.contains_key(k) && !parse::text(r, k).trim().is_empty() {
                    joined.insert(k.clone(), v.clone());
                }
            }
        }
    }
    let rates: Vec<&Condition> = crate::playbook::rule_conditions(&check.rule)
        .iter()
        .filter(|c| matches!(c.op, Op::PerHourGt | Op::PerHourNotGt))
        .collect();
    rows.iter()
        .map(|r| {
            let mut row = r.clone();
            for (k, v) in &joined {
                if !row.contains_key(k) {
                    row.insert(k.clone(), v.clone());
                }
            }
            for c in &rates {
                if let Some(rate) = per_hour(&row, &c.field, c.of.as_deref()) {
                    let shown = if rate >= 10.0 {
                        format!("{rate:.0}")
                    } else {
                        format!("{rate:.1}")
                    };
                    row.insert(format!("{}_per_hour", c.field), Value::String(shown));
                }
            }
            row
        })
        .collect()
}

fn all_hold(when: &[Condition], row: &Row) -> bool {
    when.iter().all(|c| holds(c, row))
}

/// `{name}` replaced by the field, `{device}` by the device. A field the
/// device did not give is `?`, or, written `{name|words}`, those words.
pub fn fill(template: &str, device: &str, fields: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let (name, without) = rest[start + 1..start + end]
            .split_once('|')
            .unwrap_or((&rest[start + 1..start + end], "?"));
        let value = if name == "device" {
            device
        } else {
            fields.get(name).map_or("", String::as_str)
        };
        out.push_str(if value.is_empty() { without } else { value });
        rest = &rest[start + end + 1..];
    }
    out.push_str(rest);
    out
}

/// A sentence for a person: the template filled, then each noun written
/// `noun(s)` given the form its count asks for. Commands, paths and
/// request bodies are filled with [`fill`] and are never passed here.
pub fn say(template: &str, device: &str, fields: &BTreeMap<String, String>) -> String {
    counted_nouns(&fill(template, device, fields))
}

/// `3 connection(s)` as `3 connections`, `1 CRC error(s)` as `1 CRC error`.
/// The count is the nearest whole number in the three words before the
/// noun; where there is none (the count was not read) the text stays as it
/// was written, since neither form would be known to be true.
pub fn counted_nouns(text: &str) -> String {
    const MARK: &str = "(s)";
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(MARK) {
        let before = &rest[..at];
        let noun_at = before
            .rfind(|c: char| !(c.is_alphanumeric() || c == '-'))
            .map(|i| i + before[i..].chars().next().map_or(1, char::len_utf8))
            .unwrap_or(0);
        // What was already written counts too: the number may be in it.
        let lead = format!("{out}{}", &before[..noun_at]);
        let count = lead
            .split_whitespace()
            .rev()
            .take(3)
            .map(|w| w.trim_start_matches(['(', '"', '\'']))
            .find(|w| {
                w.chars().any(|c| c.is_ascii_digit())
                    && w.chars().all(|c| c.is_ascii_digit() || c == ',')
            });
        out.push_str(before);
        match count {
            _ if noun_at == before.len() => out.push_str(MARK),
            Some("1") => {}
            Some(_) => out.push('s'),
            None => out.push_str(MARK),
        }
        rest = &rest[at + MARK.len()..];
    }
    out.push_str(rest);
    out
}

pub fn finding_id(
    check: &str,
    device: &str,
    key: &[String],
    fields: &BTreeMap<String, String>,
) -> String {
    let mut parts = vec![check.to_string(), device.to_lowercase()];
    for k in key {
        parts.push(fields.get(k).map(|v| v.to_lowercase()).unwrap_or_default());
    }
    parts.join("|")
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// Minutes since the start of the year, from a month's name, a day and
/// `hh:mm[:ss]`.
fn minute_of_year(month: &str, day: &str, time: &str) -> Option<i64> {
    let m = MONTHS
        .iter()
        .position(|x| month.to_ascii_lowercase().starts_with(x))? as i64;
    let d: i64 = day.trim().parse().ok()?;
    let mut hm = time.trim().trim_start_matches('*').split(':');
    let h: i64 = hm.next()?.parse().ok()?;
    let mi: i64 = hm.next()?.parse().ok()?;
    const DAYS: [i64; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    Some(((DAYS[m as usize] + d - 1) * 24 + h) * 60 + mi)
}

fn evidence_lines(text: &str, needle: &str, redact: Redact<'_>) -> Vec<String> {
    if needle.trim().is_empty() {
        return Vec::new();
    }
    text.lines()
        .filter(|l| l.contains(needle))
        .take(3)
        .map(|l| redact(l.trim_end()))
        .collect()
}

fn row_fields(row: &Row) -> BTreeMap<String, String> {
    row.keys()
        .map(|k| (k.clone(), parse::text(row, k)))
        .collect()
}

fn finding(
    pb: &Playbook,
    check: &CheckSpec,
    device: &str,
    fields: BTreeMap<String, String>,
    evidence: Vec<String>,
    asked: &(String, i64),
    redact: Redact<'_>,
) -> Finding {
    let mut fields: BTreeMap<String, String> =
        fields.into_iter().map(|(k, v)| (k, redact(&v))).collect();
    let given = |fields: &BTreeMap<String, String>, name: &str| {
        fields.get(name).is_some_and(|v| !v.trim().is_empty())
    };
    let shared: Vec<(String, String)> = check
        .names
        .iter()
        .filter(|(name, words)| {
            !given(&fields, name)
                && crate::playbook::placeholders(words)
                    .iter()
                    .all(|own| given(&fields, own))
        })
        .map(|(name, words)| (name.clone(), fill(words, device, &fields)))
        .collect();
    fields.extend(shared);
    let mut ev: Vec<String> = check
        .evidence
        .iter()
        .filter_map(|f| {
            fields
                .get(f)
                .filter(|v| !v.is_empty())
                .map(|v| format!("{f}: {v}"))
        })
        .collect();
    ev.extend(evidence);
    let _ = pb;
    Finding {
        id: finding_id(&check.id, device, &check.key, &fields),
        check: check.id.clone(),
        title: check.title.clone(),
        layer: check.layer,
        severity: check.severity,
        device: device.to_string(),
        says: say(&check.says, device, &fields),
        fields,
        evidence: ev,
        fix: check.fix.clone(),
        command: asked.0.clone(),
        asked_ms: asked.1,
        cites: Vec::new(),
    }
}

/// Reads one device's outputs with its playbook. `targeted`: the run asked
/// only what its hypotheses needed, so a command with no answer was not
/// meant to be asked and is not reported as missing; one that was refused
/// or failed still is.
pub fn evaluate(
    pb: &Playbook,
    dev: &DeviceInput,
    templates: Option<&Templates>,
    depth: Depth,
    path: bool,
    targeted: bool,
    redact: Redact<'_>,
) -> DeviceEval {
    let mut eval = DeviceEval::default();
    let mut texts: BTreeMap<String, String> = BTreeMap::new();
    let mut unread: BTreeMap<String, String> = BTreeMap::new();
    // The commands the device has no such feature to answer.
    let mut absent: std::collections::BTreeSet<String> = Default::default();
    // Command id → the command as sent and when it was answered.
    let mut asked: BTreeMap<String, (String, i64)> = BTreeMap::new();
    for spec in pb.commands_for(depth, path) {
        let Some(out) = dev.outputs.iter().find(|o| o.command_id == spec.id) else {
            if !targeted {
                unread.insert(
                    spec.id.clone(),
                    "it was not asked: the run stopped before it".into(),
                );
            }
            continue;
        };
        let Some(text) = &out.text else {
            unread.insert(
                spec.id.clone(),
                out.error.clone().unwrap_or_else(|| "no answer".into()),
            );
            continue;
        };
        if parse::refused(text) {
            if spec.optional {
                absent.insert(spec.id.clone());
            }
            let why = if spec.optional {
                format!("this device does not have `{}`", out.command)
            } else {
                format!("the device refused `{}`", out.command)
            };
            eval.unread.insert(out.command.clone(), why.clone());
            unread.insert(spec.id.clone(), why);
            continue;
        }
        let rows = match parse::rows(&spec.parser, templates, &pb.platform, &out.command, text) {
            Ok(r) => r,
            Err(e) => {
                let why = format!("the output of `{}` could not be read: {e}", out.command);
                eval.unread.insert(out.command.clone(), why.clone());
                unread.insert(spec.id.clone(), why);
                continue;
            }
        };
        for map in &spec.tables {
            let table = eval.tables.entry(map.name.clone()).or_default();
            let first = table.len();
            // A pattern that does not compile was refused when the playbook
            // was checked; here it would only leave the table without rows.
            let capture: BTreeMap<&String, Option<Regex>> = map
                .capture
                .iter()
                .map(|(field, p)| (field, Regex::new(p).ok()))
                .collect();
            'rows: for row in &rows {
                let mut t = BTreeMap::new();
                for (to, from) in &map.fields {
                    // `a b` is two of the row's fields, joined by a space.
                    let mut v = from
                        .split_whitespace()
                        .map(|f| parse::text(row, f))
                        .collect::<Vec<_>>()
                        .join(" ");
                    if let Some(re) = capture.get(to) {
                        // A row the pattern does not match is not one of
                        // this table's.
                        match re
                            .as_ref()
                            .and_then(|re| re.captures(&v))
                            .and_then(|c| c.get(1))
                        {
                            Some(m) => v = m.as_str().trim().to_string(),
                            None => continue 'rows,
                        }
                    }
                    if let Some(vals) = map.values.get(to) {
                        let squeezed = v.split_whitespace().collect::<Vec<_>>().join(" ");
                        if let Some(n) = vals
                            .iter()
                            .find(|(k, _)| k.eq_ignore_ascii_case(&squeezed))
                            .map(|(_, n)| n.clone())
                        {
                            v = n;
                        }
                    }
                    t.insert(to.clone(), redact(&v));
                }
                table.push(t);
            }
            eval.sources
                .entry(map.name.clone())
                .or_default()
                .push(Source {
                    command: out.command.clone(),
                    asked_ms: out.at_ms,
                    rows: first..table.len(),
                });
        }
        asked.insert(spec.id.clone(), (out.command.clone(), out.at_ms));
        texts.insert(spec.id.clone(), text.replace("\r\n", "\n"));
        eval.rows.insert(spec.id.clone(), rows);
    }
    // The device's clock, for "in the last 24 hours".
    let now = eval
        .rows
        .get("clock")
        .and_then(|r| r.first())
        .and_then(|r| {
            minute_of_year(
                &parse::text(r, "month"),
                &parse::text(r, "day"),
                &parse::text(r, "time"),
            )
        });
    for check in &pb.checks {
        let Some(spec) = pb.command(&check.command) else {
            continue;
        };
        if spec.depth > depth || (spec.path && !path) {
            continue;
        }
        if let Some(why) = unread.get(&check.command) {
            eval.not_checked.push(NotChecked {
                device: dev.name.clone(),
                check: check.id.clone(),
                why: why.clone(),
                absent: absent.contains(&check.command),
                ..Default::default()
            });
            continue;
        }
        let (Some(rows), Some(text), Some(asked)) = (
            eval.rows.get(&check.command),
            texts.get(&check.command),
            asked.get(&check.command),
        ) else {
            continue;
        };
        let before = eval.findings.len();
        let rows = &rows_for(check, rows, &eval.rows);
        match &check.rule {
            Rule::Each { when } => {
                for row in rows.iter().filter(|r| all_hold(when, r)) {
                    let fields = row_fields(row);
                    let needle = check
                        .key
                        .first()
                        .and_then(|k| fields.get(k))
                        .cloned()
                        .unwrap_or_default();
                    let ev = evidence_lines(text, &needle, redact);
                    eval.findings
                        .push(finding(pb, check, &dev.name, fields, ev, asked, redact));
                }
            }
            Rule::None { when } => {
                if !rows.iter().any(|r| all_hold(when, r)) {
                    let ev = if rows.is_empty() {
                        text.lines()
                            .filter(|l| !l.trim().is_empty())
                            .take(3)
                            .map(redact)
                            .collect()
                    } else {
                        Vec::new()
                    };
                    eval.findings.push(finding(
                        pb,
                        check,
                        &dev.name,
                        BTreeMap::new(),
                        ev,
                        asked,
                        redact,
                    ));
                }
            }
            Rule::Text {
                pattern,
                within_hours,
                when,
                min_count,
                either_way,
            } => {
                let Ok(re) = Regex::new(pattern) else {
                    continue;
                };
                let mut hits = 0;
                // Finding id → how many matched, the first one's fields, up to three lines.
                type Counted = (u32, BTreeMap<String, String>, Vec<String>);
                let mut counted: BTreeMap<String, Counted> = BTreeMap::new();
                for line in text.lines() {
                    let Some(c) = re.captures(line) else { continue };
                    let mut row = Row::new();
                    for name in re.capture_names().flatten() {
                        if let Some(m) = c.name(name) {
                            row.insert(
                                name.to_string(),
                                Value::String(m.as_str().trim().to_string()),
                            );
                        }
                    }
                    if !all_hold(when, &row) {
                        continue;
                    }
                    let mut fields = row_fields(&row);
                    if let Some([a, b]) = either_way {
                        if let (Some(x), Some(y)) = (fields.get(a).cloned(), fields.get(b).cloned())
                        {
                            if port_order(&y) < port_order(&x) {
                                fields.extend([(a.clone(), y), (b.clone(), x)]);
                            }
                        }
                    }
                    if let (Some(hours), Some(now)) = (within_hours, now) {
                        let at = minute_of_year(
                            fields.get("month").map(String::as_str).unwrap_or(""),
                            fields.get("day").map(String::as_str).unwrap_or(""),
                            fields.get("time").map(String::as_str).unwrap_or(""),
                        );
                        let Some(at) = at else { continue };
                        let mut age = now - at;
                        if age < 0 {
                            age += 365 * 24 * 60;
                        }
                        if age > i64::from(*hours) * 60 {
                            continue;
                        }
                    }
                    hits += 1;
                    if min_count.is_some() {
                        let key = finding_id(&check.id, &dev.name, &check.key, &fields);
                        let e = counted
                            .entry(key)
                            .or_insert_with(|| (0, fields.clone(), Vec::new()));
                        e.0 += 1;
                        if e.2.len() < 3 {
                            e.2.push(redact(line.trim_end()));
                        }
                        continue;
                    }
                    if hits > 20 {
                        break;
                    }
                    eval.findings.push(finding(
                        pb,
                        check,
                        &dev.name,
                        fields,
                        vec![redact(line.trim_end())],
                        asked,
                        redact,
                    ));
                }
                if let Some(min) = min_count {
                    for (_, (n, mut fields, ev)) in counted {
                        if n >= *min {
                            fields.insert("count".into(), n.to_string());
                            eval.findings
                                .push(finding(pb, check, &dev.name, fields, ev, asked, redact));
                        }
                    }
                }
                if within_hours.is_some() && now.is_none() && hits > 0 {
                    eval.not_checked.push(NotChecked { device: dev.name.clone(), check: format!("{} (time window)", check.id), why: "the device's clock could not be read, so every matching line in its buffer counted, not only the last day's".into(), ..Default::default() });
                }
            }
        }
        // Several rows saying the same thing are one finding.
        let mut seen = std::collections::BTreeSet::new();
        let mut i = before;
        while i < eval.findings.len() {
            if !seen.insert(eval.findings[i].id.clone()) {
                eval.findings.remove(i);
            } else {
                i += 1;
            }
        }
        if eval.findings.len() == before {
            eval.passed.push(check.id.clone());
        }
    }
    eval
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Output;

    /// A sentence's `noun(s)` takes the form of the count written before
    /// it; a count that is not known leaves it as written, and a number
    /// that is not the count (an address, a VLAN) is not taken for it.
    #[test]
    fn a_counted_noun_in_a_sentence_agrees_with_its_count() {
        let with = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        let template = "{count} connection(s) to SSID {ssid} on {device} failed, across {aps} access point(s).";
        assert_eq!(
            say(
                template,
                "MR-1",
                &with(&[("count", "12"), ("ssid", "Staff"), ("aps", "1")])
            ),
            "12 connections to SSID Staff on MR-1 failed, across 1 access point."
        );
        assert_eq!(
            say(
                template,
                "MR-1",
                &with(&[("count", "1"), ("ssid", "Staff"), ("aps", "3")])
            ),
            "1 connection to SSID Staff on MR-1 failed, across 3 access points."
        );
        assert_eq!(
            say(
                "The port reports {errors} with {crc} CRC error(s).",
                "SW1",
                &with(&[("errors", "input errors"), ("crc", "1,024")])
            ),
            "The port reports input errors with 1,024 CRC errors."
        );
        assert_eq!(
            say(
                "{device} logged {count} 802.1X/RADIUS rejection(s) ({type}).",
                "MR-1",
                &with(&[("count", "1"), ("type", "8021x_deauth")])
            ),
            "MR-1 logged 1 802.1X/RADIUS rejection (8021x_deauth)."
        );
        // The count was not read: nothing is claimed either way.
        assert_eq!(
            say("differs in {lines} line(s)", "SW1", &with(&[])),
            "differs in ? line(s)"
        );
        // The number before the noun is the count, not one further back.
        assert_eq!(
            say(
                "VLAN {vlan} relays DHCP to {relay}, and {failures} wireless client(s) failed.",
                "MX-1",
                &with(&[("vlan", "30"), ("relay", "192.0.2.1"), ("failures", "1")])
            ),
            "VLAN 30 relays DHCP to 192.0.2.1, and 1 wireless client failed."
        );
        // A command is filled as it is written, whatever it holds.
        assert_eq!(
            fill(
                "show log | include {count} drop(s)",
                "SW1",
                &with(&[("count", "1")])
            ),
            "show log | include 1 drop(s)"
        );
    }

    /// A path's commands are written with placeholders for its addresses:
    /// what could not be read names the command as it was sent, whether the
    /// device refused it, has no such command or answered with something
    /// no reader takes.
    #[test]
    fn what_could_not_be_read_names_the_command_as_it_was_sent() {
        let lib = crate::Library::embedded();
        let path = crate::playbook::PathValues {
            src: "192.0.2.10".into(),
            dst: "198.51.100.20".into(),
            port: "443".into(),
            proto: "6".into(),
        };
        let mut said = 0;
        for pb in &lib.playbooks {
            let outputs: Vec<Output> = pb
                .commands_for(Depth::Full, true)
                .filter(|c| c.path)
                .filter_map(|c| {
                    Some(Output {
                        command_id: c.id.clone(),
                        command: c.line(Some(&path))?,
                        text: Some("% Invalid input detected at '^' marker.".into()),
                        ..Default::default()
                    })
                })
                .collect();
            let dev = DeviceInput {
                name: "SW1".into(),
                platform: pb.platform.clone(),
                outputs,
                ..Default::default()
            };
            let eval = evaluate(pb, &dev, None, Depth::Full, true, true, &|s| s.to_string());
            for why in eval
                .unread
                .values()
                .chain(eval.not_checked.iter().map(|n| &n.why))
            {
                said += 1;
                assert!(!why.contains('{'), "{}: {why}", pb.platform);
            }
        }
        assert!(said > 0, "no path command was refused");
    }

    /// No sentence a playbook, an analysis or a cause can say is left with
    /// a noun whose count is known and whose form was not chosen.
    #[test]
    fn every_sentence_written_with_a_counted_noun_has_its_count_before_it() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../resources/diagnose");
        let mut seen = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("yaml") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for line in text.lines().filter(|l| l.contains("(s)")) {
                seen += 1;
                // The sentence itself, without its key and its quotes.
                let line = line
                    .split_once(": ")
                    .map_or(line, |(_, said)| said)
                    .trim()
                    .trim_matches('"');
                // Every placeholder filled with 1: no `(s)` may be left.
                let mut filled = String::new();
                let mut rest = line;
                while let Some(a) = rest.find('{') {
                    let Some(b) = rest[a..].find('}') else { break };
                    filled.push_str(&rest[..a]);
                    filled.push('1');
                    rest = &rest[a + b + 1..];
                }
                filled.push_str(rest);
                let said = counted_nouns(&filled);
                assert!(!said.contains("(s)"), "{}: {said}", path.display());
            }
        }
        assert!(seen > 10, "{seen} sentences with a counted noun were read");
    }

    /// A switch names the two ports an address moves between in whichever
    /// order it moved: the pair is one finding, counted whole.
    #[test]
    fn two_ports_named_in_either_order_are_one_pair() {
        let lib = crate::Library::load().unwrap();
        let found = |platform: &str, lines: &[String]| -> Vec<(String, String, String)> {
            let pb = lib.playbook(platform).unwrap();
            let line = pb.command("logging").unwrap().command.clone();
            let dev = DeviceInput {
                name: "SW1".into(),
                platform: platform.into(),
                outputs: vec![Output {
                    command_id: "logging".into(),
                    command: line,
                    text: Some(lines.join("\n")),
                    error: None,
                    at_ms: 0,
                }],
                ..Default::default()
            };
            let same = |s: &str| s.to_string();
            evaluate(pb, &dev, None, Depth::Full, false, true, &same)
                .findings
                .into_iter()
                .filter(|f| f.check == "l2.mac_flapping")
                .map(|f| {
                    let of = |k: &str| f.fields.get(k).cloned().unwrap_or_default();
                    (of("port"), of("other"), of("count"))
                })
                .collect()
        };
        let ios = |a: &str, b: &str| {
            format!("Oct 25 09:41:10.101 UTC: %SW_MATM-4-MACFLAP_NOTIF: Host 0000.5e00.5301 in vlan 10 is flapping between port {a} and port {b}")
        };
        let (x, y) = ("Gi0/2", "Gi0/10");
        // Two each way are four moves of one pair, and three each way six.
        assert_eq!(
            found("cisco_ios", &[ios(x, y), ios(y, x), ios(x, y), ios(y, x)]),
            [(x.to_string(), y.to_string(), "4".to_string())]
        );
        assert_eq!(
            found(
                "cisco_ios",
                &[
                    ios(y, x),
                    ios(x, y),
                    ios(y, x),
                    ios(x, y),
                    ios(y, x),
                    ios(x, y)
                ]
            ),
            [(x.to_string(), y.to_string(), "6".to_string())]
        );
        assert!(found("cisco_ios", &[ios(x, y), ios(y, x)]).is_empty());
        let nx = |a: &str, b: &str| {
            format!("2026 Oct 25 09:41:23 NX1 %FWM-2-STM_LOOP_DETECT: Loops detected in the network among ports {a} and {b} vlan 20 - Disabling dynamic learn notifications for 180 seconds")
        };
        assert_eq!(
            found("cisco_nxos", &[nx("Po10", "Eth1/1"), nx("Eth1/1", "Po10")]),
            [("Eth1/1".to_string(), "Po10".to_string(), "2".to_string())]
        );
    }

    /// A run that asked only what its hypotheses needed does not list the
    /// commands it never meant to ask, and still lists the ones a device
    /// refused or failed.
    #[test]
    fn a_targeted_run_reports_only_what_failed() {
        let lib = crate::Library::load().unwrap();
        let pb = lib.playbook("cisco_ios").unwrap();
        let out = |id: &str, text: Option<&str>, error: Option<&str>| Output {
            command_id: id.into(),
            command: pb.command(id).unwrap().command.clone(),
            text: text.map(String::from),
            error: error.map(String::from),
            at_ms: 0,
        };
        let dev = DeviceInput {
            name: "SW1".into(),
            platform: "cisco_ios".into(),
            outputs: vec![
                out("aaa", Some("% Invalid input detected at '^' marker."), None),
                out("ntp", None, Some("the session ended")),
            ],
            ..Default::default()
        };
        let same = |s: &str| s.to_string();
        let targeted = evaluate(pb, &dev, None, Depth::Full, false, true, &same);
        let checks: Vec<&str> = targeted
            .not_checked
            .iter()
            .map(|n| n.check.as_str())
            .collect();
        assert!(
            checks.contains(&"services.aaa_down") && checks.contains(&"services.ntp_unsynced"),
            "{checks:?}"
        );
        assert!(
            !targeted
                .not_checked
                .iter()
                .any(|n| n.why.contains("not asked")),
            "{:#?}",
            targeted.not_checked
        );
        assert_eq!(targeted.not_checked.len(), 2, "{:#?}", targeted.not_checked);
        let whole = evaluate(pb, &dev, None, Depth::Full, false, false, &same);
        assert!(
            whole
                .not_checked
                .iter()
                .any(|n| n.check == "l3.ospf_not_full" && n.why.contains("run stopped before it")),
            "{:#?}",
            whole.not_checked
        );
    }
}
