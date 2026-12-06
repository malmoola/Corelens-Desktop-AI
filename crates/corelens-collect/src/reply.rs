//! A reply already in hand, read into table rows with no sidecar and no
//! device: an earlier run's stored replies read again, a simulated
//! network's replies, the replies a change's checks read before and after.
//!
//! It is the collection's own path, not a second one. What the sidecar does
//! to a reply before the collector sees it (a reply holding one of the
//! session's refusal markers is `unsupported` and read no further, JSON
//! decoded, XML carried whole, nothing for a configuration) is done here
//! the way the sidecar does it; every template is then read by the Rust engine through
//! `run::settle`, and the rows go through `tables::rows_of` and
//! `tables::rows_for_step` as a live run's do.

use std::collections::BTreeSet;

use corelens_catalog::{plan, Catalog, Command, Gate, Step};
use serde_json::Value;

use crate::capabilities::{apply_probe, initial_facts};
use crate::run::{
    settle_with, vrfs_found, CommandOutcome, DeviceRun, ProbeResult, RunOptions, StepResult,
};
use crate::tables::{rows_for_step, rows_of, Normalised};

/// What one reply became.
#[derive(Debug, Clone)]
pub struct ReplyRows {
    /// The reply as the collector keeps it: `ok`, `unsupported` (the device
    /// refused the command) or `parse_error`, the
    /// parser's rows, which engine read them, why it could not.
    pub outcome: CommandOutcome,
    /// The rows bound for each table the step feeds, tagged as a live
    /// run tags them. Not yet joined across commands
    /// (`tables::across_commands` does that for a whole device).
    pub rows: Vec<Normalised>,
    /// No template or reader turns this step's reply into facts (a
    /// configuration, a log, a step that feeds no table). Its reply can only
    /// be compared as text, never fact by fact; empty `rows` here means
    /// nothing about what the device holds.
    pub as_text: bool,
}

/// A catalog command as the step a plan would send for it, before any
/// placeholder or context is filled.
pub fn step_of(c: &Command) -> Step {
    Step {
        id: c.id.clone(),
        cmd: c.cmd.clone(),
        gate: c.gate.clone(),
        because: Vec::new(),
        parser: c.parser.clone(),
        feeds: c.feeds.clone(),
        weight: c.weight(),
        timeout: c.timeout(),
        verified: c.verified,
        context: None,
        scope: None,
    }
}

/// Whether `parser` turns a reply into rows at all.
fn reads_rows(parser: &str) -> bool {
    parser.starts_with("textfsm:")
        || parser.starts_with("reader:")
        || parser == "json"
        || parser == "xml"
}

/// Whether the device refused the command: the reply holds one of the
/// session's refusal markers (`failed_when_contains`), which the sidecar
/// checks before it hands a reply to any parser. A reply read without its
/// session cannot say which form of the OS gave it (an FTD under the ASA
/// catalog), so the markers of every form count.
pub fn refused(catalog: &Catalog, raw: &str) -> bool {
    catalog.refusal_markers().any(|m| raw.contains(m))
}

/// The sidecar's part, for a reply that never went through it: JSON
/// decoded (a list of objects is rows already, anything else one row under
/// `json`; nothing at all is no rows, as NX-OS prints for an empty table),
/// XML carried whole under `xml`, and nothing for a parser that reads no rows.
fn carried(parser: &str, raw: &str) -> Result<Vec<Value>, String> {
    match parser {
        "json" => {
            if raw.trim().is_empty() {
                return Ok(Vec::new());
            }
            let value: Value = serde_json::from_str(raw).map_err(|e| format!("json: {e}"))?;
            Ok(match value {
                Value::Array(items) if items.iter().all(Value::is_object) => items,
                other => vec![serde_json::json!({ "json": other })],
            })
        }
        "xml" => Ok(vec![serde_json::json!({ "xml": raw })]),
        _ => Ok(Vec::new()),
    }
}

/// The reply to `step` as a collection outcome, read the way a collection
/// whose catalog is on the Rust engine reads it. `finished_ms` is left at 0:
/// the caller knows when the reply was read.
pub fn outcome_from_reply(
    step: &Step,
    raw: &str,
    catalog: &Catalog,
    options: &RunOptions,
) -> CommandOutcome {
    let mut outcome = CommandOutcome {
        status: "ok".into(),
        raw: raw.to_string(),
        ..Default::default()
    };
    if refused(catalog, raw) {
        outcome.status = "unsupported".into();
        outcome.error = Some("rejected by device".into());
        return outcome;
    }
    if step.parser.starts_with("textfsm:") && options.engine.is_none() {
        outcome.status = "parse_error".into();
        outcome.error = Some("no template engine to read this reply with".into());
        return outcome;
    }
    match carried(&step.parser, raw) {
        Ok(rows) => outcome.rows = rows,
        Err(e) => {
            outcome.status = "parse_error".into();
            outcome.error = Some(e);
            return outcome;
        }
    }
    let also: Vec<String> = catalog
        .commands
        .iter()
        .chain(&catalog.live_path)
        .find(|c| c.id == step.id)
        .map(|c| c.also.clone())
        .unwrap_or_default();
    settle_with(&mut outcome, step, true, &also, options);
    outcome
}

/// One reply to one step, as the table rows a collection would store
/// from it.
pub fn rows_from_reply(
    step: &Step,
    raw: &str,
    catalog: &Catalog,
    options: &RunOptions,
) -> ReplyRows {
    let outcome = outcome_from_reply(step, raw, catalog, options);
    let rows = if outcome.status == "ok" {
        rows_for_step(step, &rows_of(&step.parser, &outcome))
    } else {
        Vec::new()
    };
    let as_text = !reads_rows(&step.parser) || step.feeds.is_empty();
    ReplyRows {
        outcome,
        rows,
        as_text,
    }
}

/// One device's collection made from replies already in hand, as
/// `run::collect_device` makes it from a device that answers them: the role
/// and capabilities from the version text and every capability probe
/// answered (a refused probe sets nothing), the plan those gates allow (and its second pass over VRFs the
/// first found), each planned command answered read by `outcome_from_reply`.
/// `reply_to` gives the reply to a command as it would be sent, or `None`
/// for one the device would not answer, which is left out of the run as a
/// refused command is. Every reply is stamped `ran_at` (ms since the epoch).
pub fn device_run_from_replies(
    catalog: &Catalog,
    host: &str,
    prompt: &str,
    reply_to: impl Fn(&str) -> Option<String>,
    options: &RunOptions,
    ran_at: u64,
) -> DeviceRun {
    let answered = |raw: String| CommandOutcome {
        status: "ok".into(),
        raw,
        finished_ms: ran_at,
        ..Default::default()
    };
    let mut run = DeviceRun {
        host: host.to_string(),
        os: Some(catalog.os.clone()),
        prompt: prompt.to_string(),
        ..Default::default()
    };
    if let Some(fp) = &catalog.fingerprint {
        run.version_text = reply_to(&fp.probe).unwrap_or_default();
    }
    let mut facts = initial_facts(catalog, &run.version_text, None);
    facts.api = options.api.clone();
    for probe in &catalog.caps_probe {
        if let Some(g) = &probe.gate {
            if !Gate::parse(g).map(|g| g.eval(&facts)).unwrap_or(false) {
                continue;
            }
        }
        let Some(raw) = reply_to(&probe.cmd) else {
            continue;
        };
        if refused(catalog, &raw) {
            let outcome = CommandOutcome {
                status: "unsupported".into(),
                error: Some("rejected by device".into()),
                ..answered(raw)
            };
            run.probes.push(ProbeResult {
                id: probe.id.clone(),
                cmd: probe.cmd.clone(),
                outcome,
                flags_set: Vec::new(),
            });
            continue;
        }
        let flags_set = apply_probe(catalog, &probe.id, &raw, &mut facts);
        run.probes.push(ProbeResult {
            id: probe.id.clone(),
            cmd: probe.cmd.clone(),
            outcome: answered(raw),
            flags_set,
        });
    }
    let mut ran: BTreeSet<(String, String)> = BTreeSet::new();
    for pass in 0..2 {
        let p = plan(catalog, &facts);
        if pass == 0 {
            run.plan = Some(p.clone());
        }
        for step in p.steps {
            if !ran.insert((step.id.clone(), step.cmd.clone())) {
                continue;
            }
            let Some(raw) = reply_to(&step.cmd) else {
                run.log.push(format!("no reply to `{}`", step.cmd));
                continue;
            };
            let mut outcome = outcome_from_reply(&step, &raw, catalog, options);
            outcome.finished_ms = ran_at;
            run.results.push(StepResult { step, outcome });
        }
        let found = vrfs_found(&run.results);
        if found.is_empty() || facts.contexts.get("vrf") == Some(&found) {
            break;
        }
        facts.contexts.insert("vrf".into(), found);
        facts.caps.insert("vrf".into());
    }
    run.role = facts.role.clone();
    run.caps = facts.caps.iter().cloned().collect();
    run
}
