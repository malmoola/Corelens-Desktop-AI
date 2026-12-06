//! Where a fact of a collection run came from, and why a table is empty.
//!
//! A fact is cited by its run, its device, the table it is a row of, the
//! command as sent, that command's line in the device's command log, and
//! when the reply arrived by this computer's clock (or, for a run read from
//! files, when they were imported). Its evidence handle names it by what
//! it says, never by where it is stored:
//! `ev:<run>/<device>/<seq>/<table>/<h12>`, `h12` being the first 12 hex
//! digits of the SHA-256 of the row's columns and extra as canonical JSON.
//! The application resolves handles against its database; these are the
//! types and the hash it shares with the questions asked here, and the
//! cite and coverage types intent checks carry in their verdicts.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// What a time on a cite means: Corelens's clock when the reply arrived,
/// or, for a run read from files, when they were imported.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum AtKind {
    Reply,
    Import,
}

impl AtKind {
    /// The kind of time a run opened from `source` gives its facts.
    pub fn of_source(source: &str) -> AtKind {
        if source == "import" {
            AtKind::Import
        } else {
            AtKind::Reply
        }
    }

    /// What the times of such a run are, in words.
    pub fn times(self) -> &'static str {
        match self {
            AtKind::Reply => "Corelens's clock when each reply arrived",
            AtKind::Import => "when the files were imported, not when the device answered",
        }
    }
}

/// Where one fact came from.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub struct Cite {
    pub run: String,
    /// `live` or `import`, as the run was opened.
    pub run_source: String,
    /// The device's id in the run.
    pub device: String,
    /// The device's name as the run knows it, where the cite carries it
    /// (an intent verdict's cites do; a question's facts name the device
    /// beside them instead).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub table: String,
    /// The command as sent; `None` for a fact no command log line stands
    /// behind, and for what Corelens derived.
    pub command: Option<String>,
    /// The row's line in the device's command log.
    pub seq: Option<i64>,
    /// When the reply arrived (`reply`) or the files were imported
    /// (`import`), in ms since the epoch by this computer's clock.
    pub at: Option<i64>,
    pub at_kind: AtKind,
    /// The row's evidence handle. Empty, and then left out of the JSON,
    /// only for a row an intent check was handed without its hash.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub handle: String,
}

/// Why a table holds what it does for one device of one run.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "state"
)]
pub enum Coverage {
    Collected {
        rows: i64,
    },
    /// Asked, answered, and nothing in the answer.
    RanEmpty {
        command: String,
        at: Option<i64>,
        at_kind: AtKind,
    },
    /// Asked and not answered: an error or a timeout.
    Failed {
        command: String,
        status: String,
        error: Option<String>,
    },
    /// Not asked. `status` is the command log's (`skipped`, `refused`,
    /// `unsupported`), or `planSkipped` (the plan left it out, `reason`
    /// says why), `notSent` (planned, and the run ended first),
    /// `notCaptured` (planned, and an import's files hold no reply to it) or
    /// `deviceFailed` (the device was not collected; `reason` is why).
    NotRun {
        command: Option<String>,
        status: String,
        reason: Option<String>,
    },
    /// No command feeds this table on this device's platform.
    NotPlanned,
}

impl Coverage {
    /// How it reads in an answer: each of the five states in its own words,
    /// none of them a pass.
    pub fn says(&self) -> String {
        match self {
            Coverage::Collected { rows } => format!("{rows} collected"),
            Coverage::RanEmpty {
                command,
                at,
                at_kind,
            } => format!("none found by `{command}` at {}", when_of(*at, *at_kind)),
            Coverage::Failed {
                command,
                status,
                error,
            } => format!(
                "`{command}` failed ({status}){}",
                error
                    .as_deref()
                    .map(|e| format!(": {e}"))
                    .unwrap_or_default()
            ),
            Coverage::NotRun {
                command,
                status,
                reason,
            } => {
                let what = match status.as_str() {
                    "skipped" => "skipped",
                    "refused" => "refused by the read-only allowlist",
                    "unsupported" => "not supported by the device",
                    "planSkipped" => "left out of the plan",
                    "notSent" => "planned, and the run ended before it was sent",
                    "notCaptured" => "not among the imported files",
                    "deviceFailed" => "the device was not collected",
                    other => other,
                };
                let cmd = command
                    .as_deref()
                    .map(|c| format!("`{c}` "))
                    .unwrap_or_default();
                format!(
                    "not asked: {cmd}{what}{}",
                    reason
                        .as_deref()
                        .map(|r| format!(" ({r})"))
                        .unwrap_or_default()
                )
            }
            Coverage::NotPlanned => "not collected: no command collects it on this platform".into(),
        }
    }
}

/// A time as a person reads it, in UTC: `2026-01-01 00:00:00 UTC`.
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

/// A cite's time in words, saying when it is an import's.
pub fn when_of(at: Option<i64>, kind: AtKind) -> String {
    match (at, kind) {
        (Some(ms), AtKind::Import) => format!("imported {}", when(ms)),
        (Some(ms), AtKind::Reply) => when(ms),
        (None, _) => "no time recorded".into(),
    }
}

/// JSON with every object's keys in order and nulls left out, so the same
/// fact always reads the same however it was stored, and a column added
/// to a table later does not change what older rows hash to.
fn canonical(v: &Value, out: &mut String) {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m
                .iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, _)| k)
                .collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String((*k).clone()).to_string());
                out.push(':');
                canonical(&m[k.as_str()], out);
            }
            out.push('}');
        }
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(x, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// The first 12 hex digits of the SHA-256 of `v` as canonical JSON.
pub fn h12(v: &Value) -> String {
    let mut text = String::new();
    canonical(v, &mut text);
    Sha256::digest(text.as_bytes())
        .iter()
        .take(6)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A typed row's hash, from its columns (as stored, `None` for NULL) and its extra.
pub fn row_hash(columns: &[(&str, Option<String>)], extra: &Value) -> String {
    let cols: serde_json::Map<String, Value> = columns
        .iter()
        .filter_map(|(c, v)| {
            v.as_ref()
                .map(|v| ((*c).to_string(), Value::String(v.clone())))
        })
        .collect();
    h12(&serde_json::json!({ "columns": cols, "extra": extra }))
}

/// The key under which a row read for a question keeps its stored hash
/// beside its extra (`_h`, as the run's tables return it).
pub const HASH: &str = "_h";

/// A row's hash as its evidence handle names it: the one it was read with
/// (`_h`), or else worked out from its columns and extra as they were
/// stored, leaving out what the reader added beside them (`_cmd`, `_seq`,
/// `_h`: keys no parser returns).
pub fn hash_of(r: &corelens_topology::Row) -> String {
    if let Some(h) = r.extra.get(HASH).and_then(Value::as_str) {
        return h.to_string();
    }
    let columns: Vec<(&str, Option<String>)> = r
        .columns
        .iter()
        .filter(|(k, _)| !k.starts_with('_'))
        .map(|(k, v)| (k.as_str(), Some(v.clone())))
        .collect();
    let extra: serde_json::Map<String, Value> = r
        .extra
        .iter()
        .filter(|(k, _)| !k.starts_with('_'))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    row_hash(&columns, &Value::Object(extra))
}

/// The handle of a typed row: its run, device, command log line (0 for a
/// row no line stands behind), table and hash.
pub fn row_handle(run: &str, device: &str, seq: Option<i64>, table: &str, hash: &str) -> String {
    format!("ev:{run}/{device}/{}/{table}/{hash}", seq.unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_coverage_state_reads_in_its_own_words() {
        assert_eq!(Coverage::Collected { rows: 3 }.says(), "3 collected");
        assert_eq!(
            Coverage::RanEmpty {
                command: "show ip arp".into(),
                at: Some(0),
                at_kind: AtKind::Reply
            }
            .says(),
            "none found by `show ip arp` at 1970-01-01 00:00:00 UTC"
        );
        assert_eq!(
            Coverage::RanEmpty {
                command: "show ip arp".into(),
                at: Some(0),
                at_kind: AtKind::Import
            }
            .says(),
            "none found by `show ip arp` at imported 1970-01-01 00:00:00 UTC"
        );
        assert_eq!(
            Coverage::Failed {
                command: "show lldp neighbors".into(),
                status: "timeout".into(),
                error: None
            }
            .says(),
            "`show lldp neighbors` failed (timeout)"
        );
        assert_eq!(
            Coverage::NotRun {
                command: Some("show vlan".into()),
                status: "refused".into(),
                reason: None
            }
            .says(),
            "not asked: `show vlan` refused by the read-only allowlist"
        );
        assert_eq!(
            Coverage::NotPlanned.says(),
            "not collected: no command collects it on this platform"
        );
    }

    #[test]
    fn a_cite_and_each_coverage_state_keep_their_json() {
        let cite = Cite {
            run: "col-1".into(),
            run_source: "live".into(),
            device: "dev-a".into(),
            table: "arp".into(),
            command: Some("show ip arp".into()),
            seq: Some(3),
            at: Some(1_767_225_600_000),
            at_kind: AtKind::Reply,
            name: None,
            handle: "ev:col-1/dev-a/3/arp/0123456789ab".into(),
        };
        assert_eq!(
            serde_json::to_string(&cite).unwrap(),
            r#"{"run":"col-1","runSource":"live","device":"dev-a","table":"arp","command":"show ip arp","seq":3,"at":1767225600000,"atKind":"reply","handle":"ev:col-1/dev-a/3/arp/0123456789ab"}"#
        );
        let bare = Cite {
            run_source: "import".into(),
            command: None,
            seq: None,
            at: None,
            at_kind: AtKind::Import,
            handle: "ev:col-1/dev-a/0/arp/0123456789ab".into(),
            ..cite
        };
        assert_eq!(
            serde_json::to_string(&bare).unwrap(),
            r#"{"run":"col-1","runSource":"import","device":"dev-a","table":"arp","command":null,"seq":null,"at":null,"atKind":"import","handle":"ev:col-1/dev-a/0/arp/0123456789ab"}"#
        );
        let cases = [
            (
                Coverage::Collected { rows: 3 },
                r#"{"state":"collected","rows":3}"#,
            ),
            (
                Coverage::RanEmpty {
                    command: "show ip arp".into(),
                    at: Some(5),
                    at_kind: AtKind::Import,
                },
                r#"{"state":"ranEmpty","command":"show ip arp","at":5,"atKind":"import"}"#,
            ),
            (
                Coverage::Failed {
                    command: "show vlan".into(),
                    status: "timeout".into(),
                    error: None,
                },
                r#"{"state":"failed","command":"show vlan","status":"timeout","error":null}"#,
            ),
            (
                Coverage::NotRun {
                    command: None,
                    status: "deviceFailed".into(),
                    reason: Some("auth".into()),
                },
                r#"{"state":"notRun","command":null,"status":"deviceFailed","reason":"auth"}"#,
            ),
            (Coverage::NotPlanned, r#"{"state":"notPlanned"}"#),
        ];
        for (c, want) in cases {
            assert_eq!(serde_json::to_string(&c).unwrap(), want);
        }
    }

    #[test]
    fn a_handle_names_its_row_by_what_it_says() {
        assert_eq!(
            row_handle("col-1", "dev-a", Some(3), "arp", "0123456789ab"),
            "ev:col-1/dev-a/3/arp/0123456789ab"
        );
        assert_eq!(
            row_handle("col-1", "dev-a", None, "arp", "0123456789ab"),
            "ev:col-1/dev-a/0/arp/0123456789ab"
        );
        assert_eq!(when(1_767_225_600_000), "2026-01-01 00:00:00 UTC");
    }
}
