//! The incident report of one investigation: what was asked, what was
//! found, what was changed and what is still not known.
//!
//! It is made from what Corelens already keeps, and asks no device and no
//! model:
//!
//! - the investigation itself, as the engineer approved it;
//! - its rows in the AI audit record, found by the investigation's id, so
//!   a call made outside it (the engineer's own, or another
//!   investigation's) is never among them;
//! - the diagnoses run inside it, each with every command it sent and when
//!   the reply arrived, and its causes with the answers they were read
//!   from;
//! - the changes those diagnoses proposed, each as its change record, made
//!   from the project's ledger, named by the SHA-256 of the record's JSON.
//!
//! **What is still unknown** is taken from the diagnoses' open hypotheses,
//! and **next steps** from the checks they would ask next and the plan
//! steps not carried out; both are labelled as recommendations.
//!
//! Every text in it has passed the redaction gate where it was kept; each
//! section passes it again on its own, so a section that still looks as if
//! it holds a secret is withheld and the others are not, and the whole
//! report passes it once more.

use corelens_diagnose::model::{HypothesisStatus, Report, StepStatus};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{json, Value};

use crate::mcp::changes::record;
use crate::mcp::investigations::{self, Investigation};
use crate::mcp::{audit, ledger, redact};

/// One command sent to a device inside the investigation, or one thing
/// that happened to it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub at_ms: i64,
    /// `show`: a command an assistant asked; `diagnosis`: a command a
    /// diagnosis inside it sent; `event`: the investigation proposed,
    /// decided, closed or expired, or a diagnosis asked for.
    pub kind: String,
    pub device: String,
    /// The command as sent; for an event, what happened.
    pub command: String,
    /// `ok`, `error` or `withheld` for a call; `answered` or the error for
    /// a diagnosis's command.
    pub outcome: String,
    /// The diagnosis that sent it, by its id.
    pub diagnosis: String,
    /// What the device answered as Corelens returned it, redacted; only a
    /// show command's.
    pub reply: String,
}

/// One answer a finding was read from.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Cited {
    pub device: String,
    pub command: String,
    pub at_ms: i64,
}

/// A finding behind a cause.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    pub title: String,
    pub device: String,
    pub says: String,
    /// The lines of the device's own answer that show it.
    pub lines: Vec<String>,
    pub cites: Vec<Cited>,
}

/// A cause a diagnosis named.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CauseOut {
    pub diagnosis: String,
    pub title: String,
    /// Whole per cent.
    pub confidence: u32,
    pub why: String,
    pub evidence: Vec<Evidence>,
}

/// One device of a change.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChangeDevice {
    pub device: String,
    pub risk: String,
    pub lines: Vec<String>,
    pub pushed: bool,
    pub status: String,
    pub message: String,
}

/// A change a diagnosis inside the investigation proposed, as its change
/// record holds it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChangeOut {
    pub id: String,
    pub diagnosis: String,
    pub reason: String,
    pub proposed_ms: i64,
    pub decided_by: String,
    pub os_account: String,
    pub decided_ms: Option<i64>,
    pub final_state: String,
    pub devices: Vec<ChangeDevice>,
    /// The SHA-256 of the change record's JSON as an export made at
    /// `record_ms` holds it; empty where no record could be made.
    pub record_sha256: String,
    pub record_ms: i64,
    /// Why there is no record, where there is none.
    pub no_record: String,
}

/// Something a diagnosis could not settle.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Open {
    pub diagnosis: String,
    pub title: String,
    pub why: String,
    /// Each device it could not be settled on, and why.
    pub devices: Vec<(String, String)>,
}

/// A recommendation: nothing here was run.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Next {
    pub diagnosis: String,
    pub what: String,
    pub devices: Vec<String>,
    pub commands: Vec<String>,
    pub why: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Incident {
    pub project_name: String,
    pub investigation: Investigation,
    pub generated_ms: i64,
    pub timeline: Vec<Step>,
    pub diagnoses: Vec<String>,
    pub causes: Vec<CauseOut>,
    pub changes: Vec<ChangeOut>,
    pub unknown: Vec<Open>,
    pub next: Vec<Next>,
}

/// The audit rows that are events of the investigation itself, and how
/// each reads.
fn event_text(tool: &str) -> Option<&'static str> {
    Some(match tool {
        "propose_investigation" => "proposed",
        "investigation_approved" => "approved by the engineer",
        "investigation_approved_live" => "approved inside the engineer's live session",
        "investigation_denied" => "denied by the engineer",
        "investigation_timed_out" => "not decided in time",
        "investigation_withdrawn" => "withdrawn",
        "investigation_closed" | "close_investigation" => "closed",
        "investigation_expired" => "expired unused",
        _ => return None,
    })
}

/// The incident of investigation `id` of `project_id`, from what Corelens
/// keeps; `now` is when it is made, which the change records are made at.
pub fn build(conn: &Connection, project_id: &str, id: &str, secrets: &redact::Secrets, now: i64) -> Result<Incident, String> {
    let inv = investigations::get(conn, id).map_err(|e| e.to_string())?.ok_or("There is no such investigation.")?;
    if inv.project_id != project_id {
        return Err("That investigation belongs to a project other than the one that is open.".into());
    }
    let project_name = crate::db::load_project(conn, project_id).map_err(|e| e.to_string())?.map(|p| p.meta.name).unwrap_or_default();
    let rows = audit::of_investigation(conn, project_id, id).map_err(|e| e.to_string())?;
    let reports = crate::diagnose::store::inside(conn, project_id, id, inv.created_ms).map_err(|e| e.to_string())?;

    let mut timeline: Vec<Step> = Vec::new();
    for e in &rows {
        if let Some(what) = event_text(&e.tool) {
            timeline.push(Step { at_ms: e.at_ms, kind: "event".into(), device: String::new(), command: format!("Investigation {what}"), outcome: e.outcome.clone(), diagnosis: String::new(), reply: String::new() });
        } else if e.tool == "run_show_command" {
            timeline.push(Step { at_ms: e.at_ms, kind: "show".into(), device: e.device.clone(), command: e.command.clone(), outcome: e.outcome.clone(), diagnosis: String::new(), reply: e.result.clone() });
        } else if e.tool == "run_diagnostic" {
            timeline.push(Step { at_ms: e.at_ms, kind: "event".into(), device: e.device.clone(), command: "Diagnosis asked for".into(), outcome: e.outcome.clone(), diagnosis: String::new(), reply: String::new() });
        }
    }

    let mut causes = Vec::new();
    let mut unknown = Vec::new();
    let mut next = Vec::new();
    let mut proposals: Vec<(String, String)> = Vec::new();
    for r in &reports {
        for a in &r.asked {
            timeline.push(Step {
                at_ms: a.at_ms,
                kind: "diagnosis".into(),
                device: a.device.clone(),
                command: a.command.clone(),
                outcome: a.error.clone().unwrap_or_else(|| "answered".into()),
                diagnosis: r.id.clone(),
                reply: String::new(),
            });
        }
        causes.extend(causes_of(r));
        unknown.extend(open_of(r));
        next.extend(next_of(r));
        for step in &r.plan {
            if let Some(p) = &step.proposal_id {
                if !proposals.iter().any(|(c, _)| c == p) {
                    proposals.push((p.clone(), r.id.clone()));
                }
            }
        }
    }
    // Oldest first; a command whose time is not known goes with its
    // diagnosis's first.
    timeline.sort_by_key(|s| s.at_ms);

    let mut changes = Vec::new();
    for (cid, diagnosis) in &proposals {
        changes.push(change_of(conn, project_id, cid, diagnosis, secrets, now));
    }
    Ok(Incident { project_name, investigation: inv, generated_ms: now, timeline, diagnoses: reports.iter().map(|r| r.id.clone()).collect(), causes, changes, unknown, next })
}

fn text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn causes_of(r: &Report) -> Vec<CauseOut> {
    r.causes
        .iter()
        .map(|c| {
            let evidence = c
                .findings
                .iter()
                .chain(&c.supporting)
                .filter_map(|fid| r.finding(fid))
                .map(|f| {
                    let mut cites: Vec<Cited> = f.cites.iter().map(|x| Cited { device: x.device.clone(), command: x.command.clone(), at_ms: x.at_ms }).collect();
                    if cites.is_empty() && !f.command.is_empty() {
                        cites.push(Cited { device: f.device.clone(), command: f.command.clone(), at_ms: f.asked_ms });
                    }
                    Evidence { title: f.title.clone(), device: f.device.clone(), says: f.says.clone(), lines: f.evidence.clone(), cites }
                })
                .fold(Vec::<Evidence>::new(), |mut acc, e| {
                    if !acc.contains(&e) {
                        acc.push(e);
                    }
                    acc
                });
            CauseOut { diagnosis: r.id.clone(), title: c.title.clone(), confidence: (c.confidence * 100.0).round().clamp(0.0, 100.0) as u32, why: c.why.clone(), evidence }
        })
        .collect()
}

/// What a diagnosis left open: each hypothesis it neither found nor ruled
/// out, and each it could not settle on every device.
fn open_of(r: &Report) -> Vec<Open> {
    let mut out: Vec<Open> = r
        .hypotheses
        .iter()
        .filter(|h| h.status == HypothesisStatus::NotChecked || !h.left.is_empty())
        .map(|h| Open {
            diagnosis: r.id.clone(),
            title: h.title.clone(),
            why: if h.note.is_empty() { h.why.clone() } else { format!("{} {}", h.why, h.note).trim().to_string() },
            devices: h.left.iter().map(|g| (g.device.clone(), g.why.clone())).collect(),
        })
        .collect();
    if let Some(inv) = &r.investigation {
        for u in &inv.unknown {
            if !out.iter().any(|o| o.title == u.title) {
                out.push(Open { diagnosis: r.id.clone(), title: u.title.clone(), why: u.why.clone(), devices: u.devices.iter().map(|g| (g.device.clone(), g.why.clone())).collect() });
            }
        }
    }
    out
}

/// What a diagnosis says to do next: the check it would ask next, what to
/// look at by hand, and each plan step not proposed.
fn next_of(r: &Report) -> Vec<Next> {
    let mut out = Vec::new();
    if let Some(inv) = &r.investigation {
        if let Some(n) = &inv.next {
            out.push(Next { diagnosis: r.id.clone(), what: n.title.clone(), devices: n.devices.clone(), commands: n.commands.clone(), why: n.why.clone() });
        }
        for b in &inv.by_hand {
            out.push(Next { diagnosis: r.id.clone(), what: b.clone(), devices: Vec::new(), commands: Vec::new(), why: String::new() });
        }
    }
    for s in r.plan.iter().filter(|s| matches!(s.status, StepStatus::Ready | StepStatus::Manual)) {
        out.push(Next { diagnosis: r.id.clone(), what: s.title.clone(), devices: vec![s.device.clone()], commands: Vec::new(), why: s.impact.clone() });
    }
    out
}

/// A change as its record holds it, with the record's hash.
fn change_of(conn: &Connection, project_id: &str, id: &str, diagnosis: &str, secrets: &redact::Secrets, now: i64) -> ChangeOut {
    let mut c = ChangeOut {
        id: id.to_string(),
        diagnosis: diagnosis.to_string(),
        reason: String::new(),
        proposed_ms: 0,
        decided_by: String::new(),
        os_account: String::new(),
        decided_ms: None,
        final_state: String::new(),
        devices: Vec::new(),
        record_sha256: String::new(),
        record_ms: now,
        no_record: String::new(),
    };
    let r = match record::build(conn, project_id, id, secrets, now) {
        Ok(r) => r,
        Err(e) => {
            c.no_record = e;
            return c;
        }
    };
    match record::json_bytes(&r) {
        Ok(bytes) => c.record_sha256 = ledger::sha256_hex(&bytes),
        Err(e) => c.no_record = e,
    }
    c.reason = text(&r["change"]["reason"]);
    c.proposed_ms = r["change"]["proposedMs"].as_i64().unwrap_or(0);
    c.final_state = match &r["change"]["finalState"] {
        Value::Null => text(&r["change"]["statusNow"]),
        v => text(v),
    };
    if !r["approver"].is_null() {
        c.decided_by = text(&r["approver"]["decidedBy"]);
        c.os_account = text(&r["approver"]["osAccount"]);
        c.decided_ms = r["approver"]["atMs"].as_i64();
    }
    c.devices = r["devices"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|d| ChangeDevice {
            device: text(&d["device"]),
            risk: text(&d["risk"]),
            lines: d["commands"].as_array().map(|a| a.iter().map(text).collect()).unwrap_or_default(),
            pushed: d["pushed"].as_bool().unwrap_or(false),
            status: text(&d["outcome"]["status"]),
            message: text(&d["outcome"]["message"]),
        })
        .collect();
    c
}

// ---- Writing it down ----

/// Who a report is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audience {
    /// Everything: replies, configuration lines, ids and addresses.
    Engineer,
    /// For an outside reader: no reply or configuration line, no internal
    /// id, no address; the customer's own device names stay.
    Customer,
}

impl Audience {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "engineer" => Ok(Audience::Engineer),
            "customer" => Ok(Audience::Customer),
            _ => Err("The audience is engineer or customer.".into()),
        }
    }
}

fn when(ms: i64) -> String {
    if ms <= 0 {
        "time not known".into()
    } else {
        audit::when(ms)
    }
}

fn cell(s: &str) -> String {
    s.replace('|', "\\|").replace(['\n', '\r'], " ")
}

fn fence(s: &str) -> String {
    s.replace("```", "'''")
}

/// How one answer is cited: device, command and time.
pub fn cite_text(device: &str, command: &str, at_ms: i64) -> String {
    format!("{device}, `{}`, {}", command.replace('`', "'"), when(at_ms))
}

/// The engineer's version: every command with its device, time and
/// outcome, each show command's reply, the causes with the lines that show
/// them, the changes with their lines and their records' hashes, and every
/// id; with a summary's section where one is given.
pub fn engineer_markdown(i: &Incident, secrets: &redact::Secrets, summary: Option<&str>) -> Result<String, String> {
    let inv = &i.investigation;
    let mut sections: Vec<(String, String)> = Vec::new();
    let mut head = format!(
        "# Incident report: {}\n\nInvestigation {} in project {}, made {} by Corelens from what it keeps: the investigation, its rows in the AI audit record, \
         the diagnoses run inside it and the change records of the changes they proposed. No device was asked to make it. \
         Each time is Corelens's clock when the device's reply arrived, or when the record was written. Passwords, keys and community strings are removed; \
         a section that still looked as if it held one is withheld.\n\n",
        cell(&inv.symptom),
        inv.id,
        cell(&i.project_name),
        when(i.generated_ms),
    );
    head.push_str(&format!(
        "- Complaint: {}\n- Proposed by: {} ({}) at {}\n- Decided: {}{}\n- State now: {:?}\n- Devices in scope: {}\n- Command budget: {} used of {}\n- Diagnoses inside it: {}\n",
        cell(&inv.symptom),
        cell(&inv.proposer),
        inv.source,
        when(inv.created_ms),
        inv.decided_ms.map(when).unwrap_or_else(|| "not decided".into()),
        if inv.note.is_empty() { String::new() } else { format!(" (note: {})", cell(&inv.note)) },
        inv.state,
        inv.devices.join(", "),
        inv.used,
        inv.budget,
        if i.diagnoses.is_empty() { "none".into() } else { i.diagnoses.join(", ") },
    ));
    sections.push(("Overview".into(), head));
    if let Some(s) = summary {
        sections.push(("Summary".into(), s.to_string()));
    }

    let mut t = String::from("## Timeline\n\nEvery command sent inside the investigation, oldest first.\n\n| Time | Device | Command | From | Outcome |\n|---|---|---|---|---|\n");
    for s in &i.timeline {
        let from = match s.kind.as_str() {
            "show" => "assistant".to_string(),
            "diagnosis" => format!("diagnosis {}", s.diagnosis),
            _ => "investigation".to_string(),
        };
        t.push_str(&format!("| {} | {} | {} | {} | {} |\n", when(s.at_ms), cell(&s.device), cell(&s.command), from, cell(&s.outcome)));
    }
    sections.push(("Timeline".into(), t));

    let mut replies = String::from("## Replies to the assistant's commands\n\n");
    let shows: Vec<&Step> = i.timeline.iter().filter(|s| s.kind == "show").collect();
    if shows.is_empty() {
        replies.push_str("The assistant asked no show command of its own.\n");
    }
    for s in shows {
        replies.push_str(&format!("### {}\n\n```text\n{}\n```\n\n", cite_text(&s.device, &s.command, s.at_ms), fence(s.reply.trim_end())));
    }
    sections.push(("Replies".into(), replies));

    let mut cause = String::from("## Cause\n\n");
    if i.causes.is_empty() {
        cause.push_str(if i.diagnoses.is_empty() { "No diagnosis was run inside this investigation, so no cause was named.\n" } else { "The diagnoses inside it named no cause.\n" });
    }
    for c in &i.causes {
        cause.push_str(&format!("### {} ({}% confidence; diagnosis {})\n\n{}\n\n", cell(&c.title), c.confidence, c.diagnosis, c.why));
        for e in &c.evidence {
            cause.push_str(&format!("- **{}** on {}: {}\n", cell(&e.title), e.device, e.says.replace('\n', " ")));
            for x in &e.cites {
                cause.push_str(&format!("  - Read from {}\n", cite_text(&x.device, &x.command, x.at_ms)));
            }
            if !e.lines.is_empty() {
                cause.push_str(&format!("\n  ```text\n{}\n  ```\n", e.lines.iter().map(|l| format!("  {}", fence(l))).collect::<Vec<_>>().join("\n")));
            }
        }
        cause.push('\n');
    }
    sections.push(("Cause".into(), cause));

    let mut ch = String::from("## Changes\n\n");
    if i.changes.is_empty() {
        ch.push_str("No change was proposed from a diagnosis inside this investigation.\n");
    }
    for c in &i.changes {
        ch.push_str(&format!("### Change {} (from diagnosis {})\n\n", c.id, c.diagnosis));
        if !c.no_record.is_empty() {
            ch.push_str(&format!("No change record could be made: {}\n\n", c.no_record));
            continue;
        }
        ch.push_str(&format!(
            "- Reason: {}\n- Proposed: {}\n- Decided by: {}{} at {}\n- Final state: {}\n- Change record: SHA-256 {} of its JSON as exported at {}\n",
            c.reason.replace('\n', " "),
            when(c.proposed_ms),
            if c.decided_by.is_empty() { "nobody" } else { &c.decided_by },
            if c.os_account.is_empty() { String::new() } else { format!(" (OS account {})", c.os_account) },
            c.decided_ms.map(when).unwrap_or_else(|| "no decision".into()),
            c.final_state,
            c.record_sha256,
            when(c.record_ms),
        ));
        for d in &c.devices {
            ch.push_str(&format!("- {}: risk {}, {}; outcome {} {}\n", d.device, d.risk, if d.pushed { "pushed" } else { "not pushed" }, d.status, d.message.replace('\n', " ")));
            if !d.lines.is_empty() {
                ch.push_str(&format!("\n```text\n{}\n```\n\n", fence(&d.lines.join("\n"))));
            }
        }
        ch.push('\n');
    }
    sections.push(("Changes".into(), ch));

    sections.push(("Unknown".into(), unknown_md(i, Audience::Engineer)));
    sections.push(("Next steps".into(), next_md(i, Audience::Engineer)));
    assemble(&sections, secrets)
}

fn unknown_md(i: &Incident, audience: Audience) -> String {
    let mut u = String::from("## What is still unknown\n\nFrom the diagnoses' hypotheses that were neither found nor ruled out.\n\n");
    if i.unknown.is_empty() {
        u.push_str(if i.diagnoses.is_empty() { "No diagnosis was run inside this investigation, so none is listed.\n" } else { "Nothing: every hypothesis was found or ruled out.\n" });
    }
    for o in &i.unknown {
        let from = if audience == Audience::Engineer { format!(" (diagnosis {})", o.diagnosis) } else { String::new() };
        u.push_str(&format!("- **{}**{from}: {}\n", cell(&o.title), o.why.replace('\n', " ")));
        for (d, why) in &o.devices {
            u.push_str(&format!("  - {d}: {why}\n"));
        }
    }
    u
}

fn next_md(i: &Incident, audience: Audience) -> String {
    let mut n = String::from("## Next steps (recommendations)\n\nRecommendations only: nothing below was run or changed.\n\n");
    if i.next.is_empty() {
        n.push_str("None.\n");
    }
    for x in &i.next {
        let on = if x.devices.is_empty() { String::new() } else { format!(" on {}", x.devices.join(", ")) };
        let ask = if x.commands.is_empty() { String::new() } else { format!(" Ask: {}.", x.commands.iter().map(|c| format!("`{}`", c.replace('`', "'"))).collect::<Vec<_>>().join(", ")) };
        let from = if audience == Audience::Engineer { format!(" (diagnosis {})", x.diagnosis) } else { String::new() };
        n.push_str(&format!("- {}{on}{from}.{ask} {}\n", x.what.trim_end_matches('.'), x.why.replace('\n', " ")));
    }
    n
}

/// Each section through the gate on its own, then the whole.
fn assemble(sections: &[(String, String)], secrets: &redact::Secrets) -> Result<String, String> {
    let refs: Vec<(&str, &str)> = sections.iter().map(|(l, t)| (l.as_str(), t.as_str())).collect();
    let mut out = String::new();
    for s in redact::gate_sections(&refs, secrets) {
        if s.withheld {
            out.push_str(&format!("## {}\n\n{}\n\n", s.label, s.text));
        } else {
            out.push_str(&s.text);
            if !s.text.ends_with("\n\n") {
                out.push('\n');
            }
        }
    }
    redact::gate(&out, secrets).map_err(|_| "The incident report still looked as if it held a secret after every section was cleaned, so it was not written.".to_string())
}

// ---- The tool ----

/// `write_report` with kind `incident`: the engineer's version of an
/// investigation of the open project, as Markdown in its reports folder.
pub(crate) fn report_tool(host: &crate::mcp::Host<'_>, project: &str, args: &Value) -> Result<String, String> {
    let obj = args.as_object().ok_or("write_report takes an object of arguments.")?;
    if let Some(k) = obj.keys().find(|k| !matches!(k.as_str(), "kind" | "investigation")) {
        return Err(format!("write_report of an incident takes kind and investigation only, not {k}. Corelens chooses where the report goes (the open project's reports folder) and its name."));
    }
    let id = match obj.get("investigation") {
        Some(Value::String(s)) if !s.trim().is_empty() => s.trim().to_string(),
        _ => return Err("write_report of an incident needs investigation: the id propose_investigation returned.".into()),
    };
    let secrets = crate::mcp::vault_secrets(host.state);
    let (incident, md) = {
        let conn = host.state.db.lock().map_err(|e| e.to_string())?;
        let incident = build(&conn, project, &id, &secrets, crate::mcp::now_ms())?;
        let md = engineer_markdown(&incident, &secrets, None)?;
        (incident, md)
    };
    let path = crate::asbuilt::write_file(&crate::asbuilt::reports_dir(project), "incident", &id, &md)?;
    let commands = incident.timeline.iter().filter(|s| s.kind != "event").count();
    Ok(format!(
        "Wrote the incident report of investigation {id} to {}.\nCommands: {commands}. Diagnoses: {}. Causes named: {}. Changes: {}. Still unknown: {}. Recommendations: {}.\n\
         Every command is listed with its device and time; each cause cites the device, command and time it was read from. No device was asked and no model wrote any of it.",
        path.display(),
        incident.diagnoses.len(),
        incident.causes.len(),
        incident.changes.len(),
        incident.unknown.len(),
        incident.next.len(),
    ))
}

/// An incident report's bytes: Markdown, or a PDF laid out from it.
pub fn export(i: &Incident, audience: Audience, format: &str, secrets: &redact::Secrets) -> Result<Vec<u8>, String> {
    let md = match audience {
        Audience::Engineer => engineer_markdown(i, secrets, None)?,
        Audience::Customer => return Err("The customer's version of an incident report is not available yet.".into()),
    };
    match format {
        "md" => Ok(md.into_bytes()),
        "pdf" => crate::diagnose::pdf::markdown_pdf_for(&md, "incident report"),
        _ => Err("The format is md or pdf.".into()),
    }
}

/// An investigation of the open project as an incident report for
/// `audience`, Markdown or PDF. Reading only: it contacts no device and
/// asks no model. Its hash is written to the project's ledger before the
/// bytes are handed over.
#[tauri::command(async)]
pub fn incident_report(state: tauri::State<'_, crate::commands::AppState>, investigation_id: String, audience: String, format: String) -> Result<Vec<u8>, String> {
    let audience = Audience::parse(&audience)?;
    let project = crate::commands::open_project(&state).ok_or("Open the project whose investigation you want first.")?;
    let secrets = crate::mcp::vault_secrets(&state);
    let incident = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        build(&conn, &project, investigation_id.trim(), &secrets, crate::mcp::now_ms())?
    };
    let bytes = export(&incident, audience, &format, &secrets)?;
    noted(&state, &secrets, &project, &incident, audience, &format, &bytes);
    Ok(bytes)
}

/// The export, in the project's ledger: which investigation, for whom, and
/// the hash of exactly the bytes handed over.
fn noted(state: &crate::commands::AppState, secrets: &redact::Secrets, project: &str, i: &Incident, audience: Audience, format: &str, bytes: &[u8]) {
    let body = json!({
        "investigation": i.investigation.id,
        "audience": if audience == Audience::Engineer { "engineer" } else { "customer" },
        "format": format,
        "sha256": ledger::sha256_hex(bytes),
        "length": bytes.len(),
        "changeRecords": i.changes.iter().map(|c| json!({ "change": c.id, "sha256": c.record_sha256 })).collect::<Vec<_>>(),
        "osAccount": ledger::os_account(),
    });
    ledger::note_logged(state, secrets, Some(project), "incident.report_exported", ledger::ENGINEER, body);
}

#[cfg(test)]
mod tests {
    /// Nothing here reaches a device, proposes a change or sends a
    /// question anywhere but through the one door for model calls.
    #[test]
    fn it_reads_only_what_is_kept() {
        let src = include_str!("incident.rs");
        let code = &src[..src.find("#[cfg(test)]").unwrap()];
        for never in ["run_show(", "mcp::run_show", "ssh_send", "Instruction", "terminal::", "diagnose::tool", "propose_as", "propose_step", "changes::propose", "reqwest", "execute(", "ai::"] {
            assert!(!code.contains(never), "incident.rs uses {never}");
        }
    }
}
