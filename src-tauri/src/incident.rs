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
//! - the changes proposed inside it, each as its change record, made from
//!   the project's ledger: every one its diagnoses' fix plans proposed
//!   (a step proposed again included), and every one the assistant that
//!   asked for it proposed itself while it was open and no other
//!   investigation it asked for was. Each is named by the
//!   SHA-256 of the newest JSON export of its record the ledger holds, so
//!   the hash is of a file someone has.
//!
//! The AI audit record is thinned by its retention and its size; where
//! rows of the investigation have gone, the timeline says it is incomplete.
//!
//! **What is still unknown** is taken from the diagnoses' open hypotheses,
//! and **next steps** from the checks they would ask next and the plan
//! steps not carried out; both are labelled as recommendations.
//!
//! Every text in it has passed the redaction gate where it was kept; each
//! section passes it again on its own, so a section that still looks as if
//! it holds a secret is withheld and the others are not, and the whole
//! report passes it once more.

use std::collections::{BTreeSet, HashMap};
use std::sync::OnceLock;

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

/// A change proposed inside the investigation, as its change record holds
/// it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChangeOut {
    pub id: String,
    /// The diagnosis whose fix plan proposed it; empty where the assistant
    /// proposed it itself.
    pub diagnosis: String,
    /// Who proposed it, as its record names them.
    pub proposer: String,
    pub reason: String,
    pub proposed_ms: i64,
    pub decided_by: String,
    pub os_account: String,
    pub decided_ms: Option<i64>,
    pub final_state: String,
    pub devices: Vec<ChangeDevice>,
    /// The SHA-256 of the newest JSON export of the change record, as the
    /// ledger recorded it when the export was handed over; empty where the
    /// record was never exported as JSON.
    pub record_sha256: String,
    /// When that export was made, and its ledger record.
    pub record_ms: i64,
    pub record_seq: i64,
    /// The ledger holds records of the change written after that export.
    pub record_stale: bool,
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
    /// Commands counted against the investigation's budget, and how many
    /// of them the timeline still lists.
    pub commands_counted: u32,
    pub commands_kept: u32,
    /// Rows of the investigation the AI audit record no longer holds:
    /// fewer commands than its budget counted, or an event the ledger
    /// holds and the record does not.
    pub incomplete: bool,
    /// Lines of what devices answered and of configuration, as kept with
    /// the investigation: the customer's version quotes none of them.
    #[serde(skip)]
    pub quoted: BTreeSet<String>,
}

/// The audit rows that are events of the investigation itself, and how
/// each reads.
fn event_text(tool: &str) -> Option<&'static str> {
    Some(match tool {
        "propose_investigation" => "proposed",
        "investigation_approved" => "approved by the engineer",
        "investigation_approved_live" => "approved inside the engineer's live session",
        "investigation_opened" => "opened by the in-app assistant, with no approval needed",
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
pub fn build(
    conn: &Connection,
    project_id: &str,
    id: &str,
    secrets: &redact::Secrets,
    now: i64,
) -> Result<Incident, String> {
    let inv = investigations::get(conn, id)
        .map_err(|e| e.to_string())?
        .ok_or("There is no such investigation.")?;
    if inv.project_id != project_id {
        return Err(
            "That investigation belongs to a project other than the one that is open.".into(),
        );
    }
    let project_name = crate::db::load_project(conn, project_id)
        .map_err(|e| e.to_string())?
        .map(|p| p.meta.name)
        .unwrap_or_default();
    let rows = audit::of_investigation(conn, project_id, id).map_err(|e| e.to_string())?;
    let reports = crate::diagnose::store::inside(conn, project_id, id, inv.created_ms)
        .map_err(|e| e.to_string())?;
    let mut quoted: BTreeSet<String> = BTreeSet::new();
    let mut quote = |text: &str| {
        for line in text.lines() {
            let l = line.trim();
            if l.chars().count() >= QUOTED_MIN {
                quoted.insert(l.to_string());
            }
        }
    };

    let mut timeline: Vec<Step> = Vec::new();
    for e in &rows {
        if let Some(what) = event_text(&e.tool) {
            timeline.push(Step {
                at_ms: e.at_ms,
                kind: "event".into(),
                device: String::new(),
                command: format!("Investigation {what}"),
                outcome: e.outcome.clone(),
                diagnosis: String::new(),
                reply: String::new(),
            });
        } else if e.tool == "run_show_command" {
            quote(&e.result);
            timeline.push(Step {
                at_ms: e.at_ms,
                kind: "show".into(),
                device: e.device.clone(),
                command: e.command.clone(),
                outcome: e.outcome.clone(),
                diagnosis: String::new(),
                reply: e.result.clone(),
            });
        } else if e.tool == "run_diagnostic" {
            timeline.push(Step {
                at_ms: e.at_ms,
                kind: "event".into(),
                device: e.device.clone(),
                command: "Diagnosis asked for".into(),
                outcome: e.outcome.clone(),
                diagnosis: String::new(),
                reply: String::new(),
            });
        }
    }

    let mut causes = Vec::new();
    let mut unknown = Vec::new();
    let mut next = Vec::new();
    let mut proposals: Vec<(String, String)> = Vec::new();
    let recs = record::load(conn, &ledger::project_chain(project_id)).map_err(|e| e.to_string())?;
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
        for f in &r.findings {
            for l in &f.evidence {
                quote(l);
            }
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
    // A step proposed again leaves its plan naming only the newest
    // proposal; the ledger keeps each.
    for x in recs.iter().filter(|x| x.kind == "diagnose.step_proposed") {
        if let (Some(c), Some(r)) = (
            x.body["change"].as_str(),
            x.body["report"]
                .as_str()
                .filter(|r| reports.iter().any(|d| d.id == *r)),
        ) {
            if !proposals.iter().any(|(p, _)| p == c) {
                proposals.push((c.to_string(), r.to_string()));
            }
        }
    }
    for c in proposed_while_open(conn, &inv, &recs) {
        if !proposals.iter().any(|(p, _)| *p == c) {
            proposals.push((c, String::new()));
        }
    }
    // Oldest first; a command whose time is not known goes with its
    // diagnosis's first.
    timeline.sort_by_key(|s| s.at_ms);

    // What the budget counted against what is still listed: a call spends
    // from it once it has run, whatever then became of its answer.
    let commands_counted = inv.used;
    let shows = rows
        .iter()
        .filter(|e| {
            e.tool == "run_show_command"
                && matches!(e.outcome.as_str(), "ok" | "withheld" | "refused")
        })
        .count();
    let diagnosed: usize = reports
        .iter()
        .flat_map(|r| &r.devices)
        .map(|d| d.commands_run)
        .sum();
    let commands_kept = u32::try_from(shows + diagnosed).unwrap_or(u32::MAX);
    let lost_event = recs
        .iter()
        .filter(|x| x.kind.starts_with("investigation.") && x.body["investigation"] == id)
        .any(|x| {
            let tool = x.kind.replacen('.', "_", 1);
            !rows.iter().any(|e| e.tool == tool)
        });
    let incomplete = commands_counted > commands_kept || lost_event;

    let mut changes = Vec::new();
    for (cid, diagnosis) in &proposals {
        let c = change_of(conn, project_id, cid, diagnosis, secrets, now, &recs);
        for d in &c.devices {
            for l in &d.lines {
                quote(l);
            }
        }
        if let Ok(r) = record::build(conn, project_id, cid, secrets, now) {
            for x in r["exchanges"].as_array().into_iter().flatten() {
                quote(&text(&x["command"]));
                quote(&text(&x["reply"]));
            }
        }
        changes.push(c);
    }
    // A command is cited by name everywhere: a reply line that is only the
    // command echoed back is not one to hold back.
    let commands: BTreeSet<String> = timeline
        .iter()
        .map(|s| s.command.trim().to_string())
        .collect();
    quoted.retain(|l| !commands.contains(l));
    Ok(Incident {
        project_name,
        investigation: inv,
        generated_ms: now,
        timeline,
        diagnoses: reports.iter().map(|r| r.id.clone()).collect(),
        causes,
        changes,
        unknown,
        next,
        commands_counted,
        commands_kept,
        incomplete,
        quoted,
    })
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
                    let mut cites: Vec<Cited> = f
                        .cites
                        .iter()
                        .map(|x| Cited {
                            device: x.device.clone(),
                            command: x.command.clone(),
                            at_ms: x.at_ms,
                        })
                        .collect();
                    if cites.is_empty() && !f.command.is_empty() {
                        cites.push(Cited {
                            device: f.device.clone(),
                            command: f.command.clone(),
                            at_ms: f.asked_ms,
                        });
                    }
                    Evidence {
                        title: f.title.clone(),
                        device: f.device.clone(),
                        says: f.says.clone(),
                        lines: f.evidence.clone(),
                        cites,
                    }
                })
                .fold(Vec::<Evidence>::new(), |mut acc, e| {
                    if !acc.contains(&e) {
                        acc.push(e);
                    }
                    acc
                });
            CauseOut {
                diagnosis: r.id.clone(),
                title: c.title.clone(),
                confidence: (c.confidence * 100.0).round().clamp(0.0, 100.0) as u32,
                why: c.why.clone(),
                evidence,
            }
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
            why: if h.note.is_empty() {
                h.why.clone()
            } else {
                format!("{} {}", h.why, h.note).trim().to_string()
            },
            devices: h
                .left
                .iter()
                .map(|g| (g.device.clone(), g.why.clone()))
                .collect(),
        })
        .collect();
    if let Some(inv) = &r.investigation {
        for u in &inv.unknown {
            if !out.iter().any(|o| o.title == u.title) {
                out.push(Open {
                    diagnosis: r.id.clone(),
                    title: u.title.clone(),
                    why: u.why.clone(),
                    devices: u
                        .devices
                        .iter()
                        .map(|g| (g.device.clone(), g.why.clone()))
                        .collect(),
                });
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
            out.push(Next {
                diagnosis: r.id.clone(),
                what: n.title.clone(),
                devices: n.devices.clone(),
                commands: n.commands.clone(),
                why: n.why.clone(),
            });
        }
        for b in &inv.by_hand {
            out.push(Next {
                diagnosis: r.id.clone(),
                what: b.clone(),
                devices: Vec::new(),
                commands: Vec::new(),
                why: String::new(),
            });
        }
    }
    for s in r.plan.iter().filter(|s| {
        matches!(
            s.status,
            StepStatus::Ready
                | StepStatus::Suggested
                | StepStatus::Manual
                | StepStatus::NotProposed
        )
    }) {
        out.push(Next {
            diagnosis: r.id.clone(),
            what: s.title.clone(),
            devices: vec![s.device.clone()],
            commands: Vec::new(),
            why: s.impact.clone(),
        });
    }
    out
}

/// When investigation `id` was open by the ledger: from its approval to
/// its close, expiry, withdrawal or denial, or on to now where it is still
/// open, as ledger sequence numbers either side.
fn open_window(recs: &[record::Rec], id: &str) -> Option<(i64, i64)> {
    let of_it = |x: &&record::Rec| x.body["investigation"] == id;
    let start = recs
        .iter()
        .filter(of_it)
        .find(|x| {
            matches!(
                x.kind.as_str(),
                "investigation.approved" | "investigation.approved_live" | "investigation.opened"
            )
        })
        .map(|x| x.seq)?;
    let end = recs
        .iter()
        .filter(of_it)
        .filter(|x| x.seq > start)
        .find(|x| {
            matches!(
                x.kind.as_str(),
                "investigation.closed"
                    | "investigation.expired"
                    | "investigation.withdrawn"
                    | "investigation.denied"
                    | "investigation.timed_out"
            )
        })
        .map(|x| x.seq)
        .unwrap_or(i64::MAX);
    Some((start, end))
}

/// The changes whoever asked for investigation `inv` proposed themselves
/// while it was open, by the ledger: after its approval and before it was
/// closed or expired, or until now where it is still open. Such a change
/// is not admitted under an investigation, so this is how it is known. A
/// change proposed while another investigation the same proposer could
/// have asked for was open too cannot be told to be of this one, so it is
/// left out; so is one proposed while an investigation that can no longer
/// be read was open.
fn proposed_while_open(
    conn: &Connection,
    inv: &Investigation,
    recs: &[record::Rec],
) -> Vec<String> {
    let Some((start, end)) = open_window(recs, &inv.id) else {
        return Vec::new();
    };
    let ids: BTreeSet<&str> = recs
        .iter()
        .filter(|x| {
            matches!(
                x.kind.as_str(),
                "investigation.approved" | "investigation.approved_live" | "investigation.opened"
            )
        })
        .filter_map(|x| x.body["investigation"].as_str())
        .filter(|id| *id != inv.id)
        .collect();
    let others: Vec<(Option<Investigation>, (i64, i64))> = ids
        .into_iter()
        .filter_map(|id| {
            Some((
                investigations::get(conn, id).ok().flatten(),
                open_window(recs, id)?,
            ))
        })
        .filter(|(_, (s, e))| *s < end && *e > start)
        .collect();
    recs.iter()
        .filter(|x| {
            x.seq > start
                && x.seq < end
                && x.kind == "change.proposed"
                && investigations::proposed_by(inv, &x.actor)
        })
        .filter(|x| {
            !others.iter().any(|(o, (s, e))| {
                x.seq > *s
                    && x.seq < *e
                    && o.as_ref()
                        .is_none_or(|o| investigations::proposed_by(o, &x.actor))
            })
        })
        .filter_map(|x| x.body["change"].as_str().map(str::to_string))
        .collect()
}

/// A change as its record holds it, with the hash of the newest JSON
/// export of that record.
fn change_of(
    conn: &Connection,
    project_id: &str,
    id: &str,
    diagnosis: &str,
    secrets: &redact::Secrets,
    now: i64,
    recs: &[record::Rec],
) -> ChangeOut {
    let mut c = ChangeOut {
        id: id.to_string(),
        diagnosis: diagnosis.to_string(),
        proposer: String::new(),
        reason: String::new(),
        proposed_ms: 0,
        decided_by: String::new(),
        os_account: String::new(),
        decided_ms: None,
        final_state: String::new(),
        devices: Vec::new(),
        record_sha256: String::new(),
        record_ms: 0,
        record_seq: 0,
        record_stale: false,
        no_record: String::new(),
    };
    let r = match record::build(conn, project_id, id, secrets, now) {
        Ok(r) => r,
        Err(e) => {
            c.no_record = e;
            return c;
        }
    };
    // The record is made again at every export, with that moment and the
    // ledger's head in it; only an export's own bytes are anyone's to hold,
    // and the ledger keeps the hash of each as it was handed over.
    if let Some(x) = recs.iter().rfind(|x| {
        x.kind == "change.record_exported" && x.body["change"] == id && x.body["format"] == "json"
    }) {
        c.record_sha256 = text(&x.body["sha256"]);
        c.record_ms = x.at_ms;
        c.record_seq = x.seq;
        let through = x.body["throughSeq"].as_i64().unwrap_or(x.seq);
        let family: Vec<&str> = std::iter::once(id)
            .chain(
                r["rollbacksAndKeeps"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|k| k["change"].as_str()),
            )
            .collect();
        c.record_stale = recs.iter().any(|y| {
            y.seq > through
                && y.kind != "change.record_exported"
                && y.body["change"]
                    .as_str()
                    .is_some_and(|k| family.contains(&k))
        });
    }
    c.proposer = text(&r["requester"]["proposer"]);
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
            lines: d["commands"]
                .as_array()
                .map(|a| a.iter().map(text).collect())
                .unwrap_or_default(),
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

/// The shortest line of a reply or of configuration the customer's version
/// is held to never quote: a shorter one is a word or a mark that ordinary
/// sentences hold as well.
pub const QUOTED_MIN: usize = 8;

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
pub fn engineer_markdown(
    i: &Incident,
    secrets: &redact::Secrets,
    summary: Option<&str>,
) -> Result<String, String> {
    let inv = &i.investigation;
    let mut sections: Vec<(String, String)> = Vec::new();
    let mut head = format!(
        "# Incident report: {}\n\nInvestigation {} in project {}, made {} by Corelens from what it keeps: the investigation, its rows in the AI audit record, \
         the diagnoses run inside it and the change records of the changes they proposed. No device was asked to make it. {} \
         Each time is Corelens's clock when the device's reply arrived, or when the record was written. Passwords, keys and community strings are removed; \
         a section that still looked as if it held one is withheld.\n\n",
        cell(&inv.symptom),
        inv.id,
        cell(&i.project_name),
        when(i.generated_ms),
        who_wrote(summary.is_some()),
    );
    head.push_str(&format!(
        "- Complaint: {}\n- Proposed by: {} ({}) at {}\n- Decided: {}{}\n- State now: {:?}\n- Devices in scope: {}\n- Command budget: {} used of {}\n- Diagnoses inside it: {}\n",
        cell(&inv.symptom),
        cell(&inv.proposer),
        inv.source,
        when(inv.created_ms),
        if inv.unasked {
            "nobody was asked: the in-app assistant opened it as the record of its reads, which need no approval".into()
        } else {
            inv.decided_ms.map(when).unwrap_or_else(|| "not decided".into())
        },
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

    let mut t = if i.incomplete {
        format!(
            "## Timeline\n\nThe commands sent inside the investigation that the AI audit record still holds, oldest first. This list is incomplete: the record has since removed rows of this investigation under its retention or its size limit. \
             {} commands were counted against its budget; {} of them are listed. Its events and the replies to the assistant's commands may be missing too.\n\n| Time | Device | Command | From | Outcome |\n|---|---|---|---|---|\n",
            i.commands_counted, i.commands_kept,
        )
    } else {
        String::from("## Timeline\n\nEvery command sent inside the investigation, oldest first.\n\n| Time | Device | Command | From | Outcome |\n|---|---|---|---|---|\n")
    };
    for s in &i.timeline {
        let from = match s.kind.as_str() {
            "show" => "assistant".to_string(),
            "diagnosis" => format!("diagnosis {}", s.diagnosis),
            _ => "investigation".to_string(),
        };
        t.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            when(s.at_ms),
            cell(&s.device),
            cell(&s.command),
            from,
            cell(&s.outcome)
        ));
    }
    sections.push(("Timeline".into(), t));

    let mut replies = String::from("## Replies to the assistant's commands\n\n");
    let shows: Vec<&Step> = i.timeline.iter().filter(|s| s.kind == "show").collect();
    if shows.is_empty() {
        replies.push_str(if i.incomplete { "The AI audit record holds no reply to a show command of the assistant's in this investigation any more.\n" } else { "The assistant asked no show command of its own.\n" });
    }
    for s in shows {
        replies.push_str(&format!(
            "### {}\n\n```text\n{}\n```\n\n",
            cite_text(&s.device, &s.command, s.at_ms),
            fence(s.reply.trim_end())
        ));
    }
    sections.push(("Replies".into(), replies));

    let mut cause = String::from("## Cause\n\n");
    if i.causes.is_empty() {
        cause.push_str(if i.diagnoses.is_empty() {
            "No diagnosis was run inside this investigation, so no cause was named.\n"
        } else {
            "The diagnoses inside it named no cause.\n"
        });
    }
    for c in &i.causes {
        cause.push_str(&format!(
            "### {} ({}% confidence; diagnosis {})\n\n{}\n\n",
            cell(&c.title),
            c.confidence,
            c.diagnosis,
            c.why
        ));
        for e in &c.evidence {
            cause.push_str(&format!(
                "- **{}** on {}: {}\n",
                cell(&e.title),
                e.device,
                e.says.replace('\n', " ")
            ));
            for x in &e.cites {
                cause.push_str(&format!(
                    "  - Read from {}\n",
                    cite_text(&x.device, &x.command, x.at_ms)
                ));
            }
            if !e.lines.is_empty() {
                cause.push_str(&format!(
                    "\n  ```text\n{}\n  ```\n",
                    e.lines
                        .iter()
                        .map(|l| format!("  {}", fence(l)))
                        .collect::<Vec<_>>()
                        .join("\n")
                ));
            }
        }
        cause.push('\n');
    }
    sections.push(("Cause".into(), cause));

    let mut ch = String::from("## Changes\n\n");
    if i.changes.is_empty() {
        ch.push_str("No change was proposed inside this investigation, by a diagnosis run in it or by whoever asked for it while it was open.\n");
    }
    for c in &i.changes {
        if c.diagnosis.is_empty() {
            ch.push_str(&format!(
                "### Change {} (proposed by {} while the investigation was open)\n\n",
                c.id,
                if c.proposer.is_empty() {
                    "whoever asked for it"
                } else {
                    &c.proposer
                }
            ));
        } else {
            ch.push_str(&format!(
                "### Change {} (from diagnosis {})\n\n",
                c.id, c.diagnosis
            ));
        }
        if !c.no_record.is_empty() {
            ch.push_str(&format!(
                "No change record could be made: {}\n\n",
                c.no_record
            ));
            continue;
        }
        ch.push_str(&format!(
            "- Reason: {}\n- Proposed: {}\n- Decided by: {}{} at {}\n- Final state: {}\n- Change record: {}\n",
            c.reason.replace('\n', " "),
            when(c.proposed_ms),
            if c.decided_by.is_empty() { "nobody" } else { &c.decided_by },
            if c.os_account.is_empty() { String::new() } else { format!(" (OS account {})", c.os_account) },
            c.decided_ms.map(when).unwrap_or_else(|| "no decision".into()),
            c.final_state,
            record_line(c),
        ));
        for d in &c.devices {
            ch.push_str(&format!(
                "- {}: risk {}, {}; outcome {} {}\n",
                d.device,
                d.risk,
                if d.pushed { "pushed" } else { "not pushed" },
                d.status,
                d.message.replace('\n', " ")
            ));
            if !d.lines.is_empty() {
                ch.push_str(&format!(
                    "\n```text\n{}\n```\n\n",
                    fence(&d.lines.join("\n"))
                ));
            }
        }
        ch.push('\n');
    }
    sections.push(("Changes".into(), ch));

    sections.push(("Unknown".into(), unknown_md(i, Audience::Engineer)));
    sections.push(("Next steps".into(), next_md(i, Audience::Engineer)));
    assemble(&sections, secrets)
}

/// Which export of a change's record the report names, and by what hash.
fn record_line(c: &ChangeOut) -> String {
    if c.record_sha256.is_empty() {
        return "not exported yet as JSON. Export it from the change; the ledger keeps the SHA-256 of what is handed over, and an incident report made after that names it.".into();
    }
    format!(
        "SHA-256 {} of its JSON as exported at {} (ledger record {}).{}",
        c.record_sha256,
        when(c.record_ms),
        c.record_seq,
        if c.record_stale {
            " The ledger holds records of the change written after that export, which a newer export would hold."
        } else {
            ""
        },
    )
}

/// Why a device could not be settled, as an outside reader is told it:
/// the reason's kind only. Why a device was not reached names its
/// management address or host name and how the engineer reaches it.
fn gap_kind(why: &str) -> &'static str {
    if why.starts_with("not reached") {
        "not reached"
    } else if why.starts_with("not asked yet") {
        "not asked yet"
    } else {
        "could not be settled"
    }
}

/// Whether a model wrote any of a report, as its opening says.
fn who_wrote(summary: bool) -> &'static str {
    if summary {
        "A model wrote the Summary, and nothing else; it says so under its heading, and the engineer read it before the report was made."
    } else {
        "No model wrote any of it."
    }
}

fn unknown_md(i: &Incident, audience: Audience) -> String {
    let mut u = String::from("## What is still unknown\n\nFrom the diagnoses' hypotheses that were neither found nor ruled out.\n\n");
    if i.unknown.is_empty() {
        u.push_str(if i.diagnoses.is_empty() {
            "No diagnosis was run inside this investigation, so none is listed.\n"
        } else {
            "Nothing: every hypothesis was found or ruled out.\n"
        });
    }
    for o in &i.unknown {
        let from = if audience == Audience::Engineer {
            format!(" (diagnosis {})", o.diagnosis)
        } else {
            String::new()
        };
        u.push_str(&format!(
            "- **{}**{from}: {}\n",
            cell(&o.title),
            o.why.replace('\n', " ")
        ));
        for (d, why) in &o.devices {
            let why = if audience == Audience::Engineer {
                why.as_str()
            } else {
                gap_kind(why)
            };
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
        let on = if x.devices.is_empty() {
            String::new()
        } else {
            format!(" on {}", x.devices.join(", "))
        };
        let ask = if x.commands.is_empty() {
            String::new()
        } else {
            format!(
                " Ask: {}.",
                x.commands
                    .iter()
                    .map(|c| format!("`{}`", c.replace('`', "'")))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        let from = if audience == Audience::Engineer {
            format!(" (diagnosis {})", x.diagnosis)
        } else {
            String::new()
        };
        n.push_str(&format!(
            "- {}{on}{from}.{ask} {}\n",
            x.what.trim_end_matches('.'),
            x.why.replace('\n', " ")
        ));
    }
    n
}

/// Each section through the gate on its own, then the whole.
fn assemble(sections: &[(String, String)], secrets: &redact::Secrets) -> Result<String, String> {
    let refs: Vec<(&str, &str)> = sections
        .iter()
        .map(|(l, t)| (l.as_str(), t.as_str()))
        .collect();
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
pub(crate) fn report_tool(
    host: &crate::mcp::Host<'_>,
    project: &str,
    args: &Value,
) -> Result<String, String> {
    let obj = args
        .as_object()
        .ok_or("write_report takes an object of arguments.")?;
    if let Some(k) = obj
        .keys()
        .find(|k| !matches!(k.as_str(), "kind" | "investigation"))
    {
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
    let path =
        crate::asbuilt::write_file(&crate::asbuilt::reports_dir(project), "incident", &id, &md)?;
    let commands = incident
        .timeline
        .iter()
        .filter(|s| s.kind != "event")
        .count();
    Ok(format!(
        "Wrote the incident report of investigation {id} to {}.\nCommands: {commands}. Diagnoses: {}. Causes named: {}. Changes: {}. Still unknown: {}. Recommendations: {}.\n\
         {} Each cause cites the device, command and time it was read from. No device was asked and no model wrote any of it.",
        path.display(),
        incident.diagnoses.len(),
        incident.causes.len(),
        incident.changes.len(),
        incident.unknown.len(),
        incident.next.len(),
        if incident.incomplete {
            format!("The AI audit record no longer holds every row of it: {} commands were counted against its budget and {} are listed, and the report says so.", incident.commands_counted, incident.commands_kept)
        } else {
            "Every command is listed with its device and time.".to_string()
        },
    ))
}

// ---- The customer's version ----

fn addresses() -> &'static [regex::Regex] {
    static RES: OnceLock<Vec<regex::Regex>> = OnceLock::new();
    RES.get_or_init(|| {
        [
            // IPv4, with a prefix length or a mask after it.
            r"\b\d{1,3}(?:\.\d{1,3}){3}(?:/\d{1,2})?\b",
            // IPv6 written with `::`, or in full.
            r"(?i)(?:\b[0-9a-f]{1,4})?(?::[0-9a-f]{0,4})*::(?:[0-9a-f]{1,4}(?::[0-9a-f]{1,4})*)?(?:/\d{1,3})?",
            r"(?i)\b(?:[0-9a-f]{1,4}:){7}[0-9a-f]{1,4}\b",
            // MAC addresses, either way they are written.
            r"(?i)\b[0-9a-f]{2}(?:[:-][0-9a-f]{2}){5}\b",
            r"(?i)\b[0-9a-f]{4}\.[0-9a-f]{4}\.[0-9a-f]{4}\b",
        ]
        .iter()
        .map(|r| regex::Regex::new(r).expect("an address pattern"))
        .collect()
    })
}

/// What stands where the customer's version leaves something out.
pub const ADDRESS: &str = "[address]";
const LEFT_OUT: &str =
    "(left out of this version: it quoted what a device answered or holds in its configuration)";

/// One line as an outside reader is given it: none if it quotes a line a
/// device answered or holds in its configuration; otherwise without the
/// investigation's, its diagnoses' and its changes' ids, any evidence
/// handle, and any address.
fn customer_line(line: &str, i: &Incident, ids: &[&str]) -> String {
    if i.quoted.iter().any(|q| line.contains(q.as_str())) {
        return LEFT_OUT.to_string();
    }
    let mut out = line.to_string();
    for id in ids.iter().filter(|id| id.len() >= 3) {
        out = out.replace(id, "");
    }
    out = handle_re().replace_all(&out, "").into_owned();
    // What a removed id leaves: two spaces where there was one.
    let indent = out.len() - out.trim_start().len();
    let rest = out[indent..]
        .split(' ')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    out = format!("{}{rest}", &out[..indent]);
    for re in addresses() {
        out = re
            .replace_all(&out, |c: &regex::Captures| {
                if is_unspecified(&c[0]) {
                    c[0].to_string()
                } else {
                    ADDRESS.to_string()
                }
            })
            .into_owned();
    }
    out
}

/// The address that stands for any address, or a default route: it names
/// nothing of the customer's.
fn is_unspecified(a: &str) -> bool {
    matches!(a, "0.0.0.0" | "0.0.0.0/0" | "::" | "::/0")
}

fn handle_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"\[?\bev:[^\s\]\)]*\]?").expect("the handle pattern"))
}

/// The internal ids an incident names.
fn ids_of(i: &Incident) -> Vec<&str> {
    let mut ids: Vec<&str> = vec![i.investigation.id.as_str()];
    ids.extend(i.diagnoses.iter().map(String::as_str));
    ids.extend(i.changes.iter().map(|c| c.id.as_str()));
    // The longest first, so one that holds another goes whole.
    ids.sort_by_key(|s| std::cmp::Reverse(s.len()));
    ids
}

/// The customer's version: what was asked of which device and when, what
/// was found and what it was read from, what was changed with the
/// engineer's approval and how it ended, and what is still open. No line a
/// device answered or holds in its configuration, no internal id, no
/// address; the customer's own device names stay. A section whose words
/// still look as if they hold a secret is withheld.
pub fn customer_markdown(
    i: &Incident,
    secrets: &redact::Secrets,
    summary: Option<&str>,
) -> Result<String, String> {
    let inv = &i.investigation;
    let commands: Vec<&Step> = i.timeline.iter().filter(|s| s.kind != "event").collect();
    let devices_asked: BTreeSet<&str> = commands
        .iter()
        .map(|s| s.device.as_str())
        .filter(|d| !d.is_empty())
        .collect();
    let mut sections: Vec<(String, String)> = Vec::new();
    let mut head = format!(
        "# Incident report: {}\n\nFor {}, prepared {} from Corelens's record of the investigation. \
         This version is for readers outside the team that worked on it: it quotes no line of any device's reply or configuration, \
         gives no internal reference, and shows {ADDRESS} where an address stood. Every statement names the device, the command and the time it rests on; \
         each time is Corelens's clock when the device's reply arrived, in UTC. {}\n\n",
        cell(&inv.symptom),
        cell(&i.project_name),
        when(i.generated_ms),
        who_wrote(summary.is_some()),
    );
    head.push_str(&format!(
        "- Complaint: {}\n- Asked for by: {}, at {}; {}{}\n- Devices it could reach: {}\n- Commands sent: {} to {}\n",
        cell(&inv.symptom),
        cell(&inv.proposer),
        when(inv.created_ms),
        match inv.decided_ms {
            _ if inv.unasked => "opened as a record of read-only work, which needs no approval",
            Some(_) if matches!(inv.state, investigations::State::Denied) => "denied by the engineer",
            Some(_) => "approved by the engineer",
            None => "not decided by the engineer",
        },
        inv.decided_ms.map(|d| format!(" at {}", when(d))).unwrap_or_default(),
        inv.devices.join(", "),
        commands.len(),
        if devices_asked.is_empty() { "no device".to_string() } else { devices_asked.into_iter().collect::<Vec<_>>().join(", ") },
    ));
    sections.push(("Overview".into(), head));
    if let Some(s) = summary {
        sections.push(("Summary".into(), s.to_string()));
    }

    let mut t = if i.incomplete {
        format!(
            "## Timeline\n\nThe commands sent to a device during the investigation that Corelens's record still holds, oldest first. This list is incomplete: the record has since removed some of them under its retention limit. \
             {} commands were sent; {} of them are listed. Each was read-only unless it is listed under Changes.\n\n| Time | Device | Command | Outcome |\n|---|---|---|---|\n",
            i.commands_counted, i.commands_kept,
        )
    } else {
        String::from("## Timeline\n\nEvery command sent to a device during the investigation, oldest first. Each was read-only unless it is listed under Changes.\n\n| Time | Device | Command | Outcome |\n|---|---|---|---|\n")
    };
    for s in &i.timeline {
        t.push_str(&format!(
            "| {} | {} | {} | {} |\n",
            when(s.at_ms),
            cell(&s.device),
            cell(&s.command),
            customer_outcome(s)
        ));
    }
    sections.push(("Timeline".into(), t));

    let mut cause = String::from("## What was found\n\n");
    if i.causes.is_empty() {
        cause.push_str(if i.diagnoses.is_empty() {
            "No diagnosis was run during the investigation, so no cause was named.\n"
        } else {
            "The diagnosis named no cause.\n"
        });
    }
    for c in &i.causes {
        cause.push_str(&format!(
            "### {} ({}% confidence)\n\n{}\n\n",
            cell(&c.title),
            c.confidence,
            c.why
        ));
        for e in &c.evidence {
            cause.push_str(&format!(
                "- **{}** on {}: {}\n",
                cell(&e.title),
                e.device,
                e.says.replace('\n', " ")
            ));
            for x in &e.cites {
                cause.push_str(&format!(
                    "  - Read from {}\n",
                    cite_text(&x.device, &x.command, x.at_ms)
                ));
            }
        }
        cause.push('\n');
    }
    sections.push(("Cause".into(), cause));

    let mut ch = String::from("## Changes\n\n");
    if i.changes.is_empty() {
        ch.push_str("No configuration was changed as part of the investigation.\n");
    }
    for c in &i.changes {
        let on: Vec<&str> = c.devices.iter().map(|d| d.device.as_str()).collect();
        ch.push_str(&format!(
            "### A change to {}\n\n",
            if on.is_empty() {
                "a device".into()
            } else {
                on.join(", ")
            }
        ));
        if !c.no_record.is_empty() {
            ch.push_str("Its record could not be read back, so it is not described here.\n\n");
            continue;
        }
        let decided = match (c.decided_by.as_str(), c.decided_ms) {
            ("", _) | (_, None) => "No decision was made on it.".to_string(),
            ("operator", Some(at)) => format!("Decided by the engineer at {}.", when(at)),
            (_, Some(at)) => format!("Decided at {} ({}).", when(at), c.decided_by),
        };
        ch.push_str(&format!(
            "- Why: {}\n- Proposed at {}. {decided}\n- Final state: {}\n",
            c.reason.replace('\n', " "),
            when(c.proposed_ms),
            c.final_state
        ));
        for d in &c.devices {
            // The outcome's message is the engineer's: it can name the
            // device's address or host name and how it is reached.
            ch.push_str(&format!(
                "- {}: {}; outcome {}\n",
                d.device,
                if d.pushed {
                    "sent to the device"
                } else {
                    "not sent"
                },
                if d.status.is_empty() {
                    "not recorded"
                } else {
                    &d.status
                }
            ));
        }
        ch.push('\n');
    }
    sections.push(("Changes".into(), ch));
    sections.push(("Unknown".into(), unknown_md(i, Audience::Customer)));
    sections.push(("Next steps".into(), next_md(i, Audience::Customer)));

    let ids = ids_of(i);
    let filtered: Vec<(String, String)> = sections
        .into_iter()
        .map(|(label, text)| {
            (
                label,
                text.lines()
                    .map(|l| customer_line(l, i, &ids))
                    .collect::<Vec<_>>()
                    .join("\n")
                    + "\n\n",
            )
        })
        .collect();
    assemble(&filtered, secrets)
}

/// A step's outcome as the customer's version says it. Why a command got
/// no answer is the engineer's: it can name the device's management host
/// and how the engineer reaches it.
fn customer_outcome(s: &Step) -> &'static str {
    match (s.kind.as_str(), s.outcome.as_str()) {
        ("event", _) => "",
        ("diagnosis", "answered") | ("show", "ok") => "answered",
        ("show", "withheld") => "answered (withheld: it looked as if it held a secret)",
        _ => "no answer",
    }
}

// ---- A model's summary ----

/// The facts a model's summary of an incident may be written from, each
/// with a handle of its own and how it is cited: device, command and time.
/// Made the same way every time from the same record, so a summary written
/// from them is checked against them again when the report is made.
pub fn summary_facts(i: &Incident) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for s in i.timeline.iter().filter(|s| s.kind != "event") {
        // As the customer's version says it: a summary goes into both.
        out.push((
            format!(
                "At {} {} was sent `{}`; outcome: {}.",
                when(s.at_ms),
                s.device,
                s.command,
                customer_outcome(s)
            ),
            cite_text(&s.device, &s.command, s.at_ms),
        ));
    }
    for c in &i.causes {
        let cite = c
            .evidence
            .iter()
            .flat_map(|e| &e.cites)
            .next()
            .map(|x| cite_text(&x.device, &x.command, x.at_ms))
            .unwrap_or_default();
        let on: BTreeSet<&str> = c.evidence.iter().map(|e| e.device.as_str()).collect();
        out.push((
            format!(
                "The diagnosis named the cause {} ({}% confidence) on {}: {}",
                c.title,
                c.confidence,
                on.into_iter().collect::<Vec<_>>().join(", "),
                c.why
            ),
            cite,
        ));
    }
    for c in i.changes.iter().filter(|c| c.no_record.is_empty()) {
        for d in &c.devices {
            let decided = if c.decided_by.is_empty() {
                "not decided".to_string()
            } else {
                format!(
                    "decided by the {} at {}",
                    if c.decided_by == "operator" {
                        "engineer"
                    } else {
                        c.decided_by.as_str()
                    },
                    c.decided_ms.map(when).unwrap_or_default()
                )
            };
            out.push((
                format!(
                    "A change to {} was {decided}; it was {}; outcome: {}.",
                    d.device,
                    if d.pushed {
                        "sent to the device"
                    } else {
                        "not sent"
                    },
                    d.status
                ),
                format!(
                    "{}, a configuration change, {}",
                    d.device,
                    when(c.decided_ms.unwrap_or(c.proposed_ms))
                ),
            ));
        }
    }
    for o in &i.unknown {
        out.push((
            format!("Still unknown: {}: {}", o.title, o.why),
            String::new(),
        ));
    }
    out.into_iter()
        .enumerate()
        .map(|(n, (fact, cite))| {
            let h = ledger::sha256_hex(fact.as_bytes());
            (format!("ev:incident/{}/{}", n + 1, &h[..12]), fact, cite)
        })
        .collect()
}

/// A model's summary of an incident: the sentences that cite its facts and
/// hold to them, each ending with the handles it rests on.
#[derive(Debug, Clone, Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub investigation_id: String,
    /// The provider and model that wrote it.
    pub model: String,
    pub sentences: Vec<String>,
    /// Sentences the model wrote that were left out.
    #[serde(default)]
    pub dropped: usize,
    /// Facts not sent because they still looked as if they held a secret.
    #[serde(default)]
    pub withheld_facts: usize,
}

const SUMMARY_ASK: &str = "Summarise this incident for its report in no more than six sentences: what was asked of which devices, what the diagnosis found and why, \
what was changed with whose approval and how it ended, and what is still unknown. Name devices, commands, times and numbers only as the facts give them.";

/// The names an incident's devices go by.
fn device_names(i: &Incident) -> Vec<String> {
    let mut names: BTreeSet<String> = i.investigation.devices.iter().cloned().collect();
    names.extend(i.timeline.iter().map(|s| s.device.clone()));
    names.retain(|n| !n.trim().is_empty());
    names.into_iter().collect()
}

/// Each sentence of `s` with its handles, where every one still cites only
/// `i`'s facts and names nothing they do not hold; an error where one does
/// not, or where `s` is of another investigation.
fn checked(i: &Incident, s: &Summary) -> Result<Vec<(String, Vec<String>)>, String> {
    if s.investigation_id != i.investigation.id {
        return Err(format!(
            "That summary is of investigation {}, not {}.",
            s.investigation_id, i.investigation.id
        ));
    }
    let supplied: HashMap<String, String> = summary_facts(i)
        .into_iter()
        .map(|(h, f, _)| (h, f))
        .collect();
    let names = device_names(i);
    let mut out = Vec::new();
    for sentence in &s.sentences {
        let (kept, dropped) = crate::ai::grounded::keep_grounded(sentence, &supplied, &names);
        // A host name the facts it cites do not hold: the grounding check
        // looks at devices, addresses, interfaces and numbers, not names
        // such as a management host's.
        let unheld = kept.iter().any(|k| {
            let cited: String = k
                .handles
                .iter()
                .filter_map(|h| supplied.get(h))
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
                .to_ascii_lowercase();
            host_names(&k.text)
                .into_iter()
                .any(|n| !cited.contains(&n) && !names.iter().any(|d| d.eq_ignore_ascii_case(&n)))
        });
        if dropped > 0 || kept.is_empty() || unheld {
            return Err("The summary no longer holds to this investigation's facts, so the report was not made. Ask for it again, or leave it out.".into());
        }
        out.extend(kept.into_iter().map(|k| (k.text, k.handles)));
    }
    Ok(out)
}

/// The dotted host names in `text`, lower case (`sw2.mgmt.example.net`):
/// two labels or more, one with a letter, and not an abbreviation such as
/// `e.g`.
fn host_names(text: &str) -> Vec<String> {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r"\b[A-Za-z0-9][A-Za-z0-9-]*(?:\.[A-Za-z0-9][A-Za-z0-9-]*)+\b")
            .expect("the host name pattern")
    });
    re.find_iter(text)
        .map(|m| m.as_str().to_ascii_lowercase())
        .filter(|n| {
            n.chars().any(|c| c.is_ascii_alphabetic())
                && n.split('.').any(|l| l.len() > 1)
                && !handle_re().is_match(n)
        })
        .collect()
}

/// The summary as a report prints it: under its label, each handle given
/// as the device, command and time of its fact, and in the engineer's
/// version followed by the handle itself.
fn summary_md(i: &Incident, s: &Summary, audience: Audience) -> Result<String, String> {
    let sentences = checked(i, s)?;
    let cites: HashMap<String, String> = summary_facts(i)
        .into_iter()
        .map(|(h, _, c)| (h, c))
        .collect();
    let mut out = format!(
        "## Summary\n\n*{}*\n\n",
        crate::asbuilt::summary_label(&s.model)
    );
    for (text, handles) in sentences {
        let mut line = text;
        for h in &handles {
            let cite = cites
                .get(h)
                .filter(|c| !c.is_empty())
                .cloned()
                .unwrap_or_else(|| "see What is still unknown".into());
            let shown = if audience == Audience::Engineer {
                format!("{cite}; {h}")
            } else {
                cite
            };
            line = line.replace(&format!("[{h}]"), &format!("({shown})"));
        }
        out.push_str(&format!("- {}\n", line.replace('\n', " ")));
    }
    out.push('\n');
    Ok(out)
}

/// An incident report as Markdown for `audience`, with a model's summary
/// only where one is given and the engineer has read it.
pub fn markdown(
    i: &Incident,
    audience: Audience,
    secrets: &redact::Secrets,
    summary: Option<(&Summary, bool)>,
) -> Result<String, String> {
    if summary.is_some_and(|(_, read)| !read) {
        return Err("This report carries a summary a model wrote. It is made only once the engineer has read it.".into());
    }
    let summary = summary
        .map(|(s, _)| summary_md(i, s, audience))
        .transpose()?;
    match audience {
        Audience::Engineer => engineer_markdown(i, secrets, summary.as_deref()),
        Audience::Customer => customer_markdown(i, secrets, summary.as_deref()),
    }
}

/// An incident report's bytes: Markdown, or a PDF laid out from it.
pub fn export(
    i: &Incident,
    audience: Audience,
    format: &str,
    secrets: &redact::Secrets,
    summary: Option<(&Summary, bool)>,
) -> Result<Vec<u8>, String> {
    let md = markdown(i, audience, secrets, summary)?;
    match format {
        "md" => Ok(md.into_bytes()),
        "pdf" => crate::diagnose::pdf::markdown_pdf_for(&md, "incident report"),
        _ => Err("The format is md or pdf.".into()),
    }
}

/// An investigation of the open project as an incident report for
/// `audience`, Markdown or PDF, with a model's summary only where the
/// engineer has read it. Reading only: it contacts no device and asks no
/// model. Its hash is written to the project's ledger before the bytes
/// are handed over.
#[tauri::command(async)]
pub fn incident_report(
    state: tauri::State<'_, crate::commands::AppState>,
    investigation_id: String,
    audience: String,
    format: String,
    summary: Option<Summary>,
    read: Option<bool>,
) -> Result<Vec<u8>, String> {
    crate::licence::permit(&state, crate::licence::Action::Export)?;
    let audience = Audience::parse(&audience)?;
    let project = crate::commands::open_project(&state)
        .ok_or("Open the project whose investigation you want first.")?;
    exported(
        &state,
        &project,
        investigation_id.trim(),
        audience,
        &format,
        summary.as_ref().map(|s| (s, read.unwrap_or(false))),
    )
}

/// The incident report of investigation `id` of `project` as its bytes,
/// once the ledger holds their hash.
pub fn exported(
    state: &crate::commands::AppState,
    project: &str,
    id: &str,
    audience: Audience,
    format: &str,
    summary: Option<(&Summary, bool)>,
) -> Result<Vec<u8>, String> {
    let secrets = crate::mcp::vault_secrets(state);
    let incident = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        build(&conn, project, id, &secrets, crate::mcp::now_ms())?
    };
    let bytes = export(&incident, audience, format, &secrets, summary)?;
    noted(
        state, &secrets, project, &incident, audience, format, &bytes,
    )?;
    Ok(bytes)
}

/// A model's summary of an investigation of the open project, for the
/// engineer to read before it goes into a report. Refused while the
/// application is read-only; otherwise held to the chat's consent,
/// local-only and redaction rules by the one door every such question
/// goes through.
#[tauri::command]
pub async fn incident_summary(
    state: tauri::State<'_, crate::commands::AppState>,
    investigation_id: String,
) -> Result<Summary, String> {
    crate::licence::permit(&state, crate::licence::Action::AiChat)?;
    let project = crate::commands::open_project(&state)
        .ok_or("Open the project whose investigation you want first.")?;
    let secrets = crate::mcp::vault_secrets(&state);
    let incident = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        build(
            &conn,
            &project,
            investigation_id.trim(),
            &secrets,
            crate::mcp::now_ms(),
        )?
    };
    summarise(&state, &project, &incident).await
}

/// Asks the model chosen in Settings → AI for a summary of `i`, an
/// incident of `project`'s.
pub async fn summarise(
    state: &crate::commands::AppState,
    project: &str,
    i: &Incident,
) -> Result<Summary, String> {
    let facts: Vec<(String, String)> = summary_facts(i)
        .into_iter()
        .map(|(h, f, _)| (h, f))
        .collect();
    if facts.is_empty() {
        return Err("This investigation sent no command and named nothing, so there is nothing to summarise and nothing was sent.".into());
    }
    let got = crate::ai::grounded::complete(
        state,
        project,
        "incident_summary",
        &facts,
        SUMMARY_ASK,
        &device_names(i),
    )
    .await?;
    if got.sentences.is_empty() {
        return Err(format!("{} wrote no sentence that cites the investigation's facts and holds to them ({} left out), so there is no summary to add.", got.model, got.dropped));
    }
    Ok(Summary {
        investigation_id: i.investigation.id.clone(),
        model: got.model,
        sentences: got.sentences.into_iter().map(|s| s.text).collect(),
        dropped: got.dropped,
        withheld_facts: got.withheld_facts,
    })
}

/// The export, in the project's ledger: which investigation, for whom, and
/// the hash of exactly the bytes handed over. An export the ledger could
/// not record is not made.
fn noted(
    state: &crate::commands::AppState,
    secrets: &redact::Secrets,
    project: &str,
    i: &Incident,
    audience: Audience,
    format: &str,
    bytes: &[u8],
) -> Result<(), String> {
    let body = json!({
        "investigation": i.investigation.id,
        "audience": if audience == Audience::Engineer { "engineer" } else { "customer" },
        "format": format,
        "sha256": ledger::sha256_hex(bytes),
        "length": bytes.len(),
        "changeRecords": i.changes.iter().map(|c| json!({ "change": c.id, "sha256": c.record_sha256 })).collect::<Vec<_>>(),
        "osAccount": ledger::os_account(),
    });
    ledger::note(state, secrets, Some(project), "incident.report_exported", ledger::ENGINEER, body)
        .map(|_| ())
        .map_err(|e| format!("The incident report was not exported: {e}, and an export is not made unless the ledger holds its hash."))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing here reaches a device, proposes a change or sends a
    /// question anywhere but through the one door for model calls.
    #[test]
    fn it_reads_only_what_is_kept() {
        let src = include_str!("incident.rs");
        let code = &src[..src.find("#[cfg(test)]").unwrap()];
        for never in [
            "run_show(",
            "mcp::run_show",
            "ssh_send",
            "Instruction",
            "terminal::",
            "diagnose::tool",
            "propose_as",
            "propose_step",
            "changes::propose",
            "reqwest",
            "execute(",
        ] {
            assert!(!code.contains(never), "incident.rs uses {never}");
        }
        // A model is asked only through the one door, which holds the
        // licence, consent, local only and the redaction gate.
        assert_eq!(
            code.matches("ai::").count(),
            code.matches("crate::ai::grounded::").count()
        );
    }

    /// An investigation the in-app assistant opened for its own record is
    /// never reported as approved by the engineer, for either reader, even
    /// once it is closed.
    #[test]
    fn an_investigation_nobody_was_asked_about_is_not_reported_as_approved() {
        let mut i = incident();
        i.investigation.source = "chat".into();
        i.investigation.proposer = "The chat in Corelens (fixture, model)".into();
        i.investigation.unasked = true;
        i.investigation.decided_ms = None;
        let secrets = redact::Secrets::default();
        let customer = markdown(&i, Audience::Customer, &secrets, None).unwrap();
        assert!(
            customer.contains("; opened as a record of read-only work, which needs no approval\n"),
            "{customer}"
        );
        let engineer = markdown(&i, Audience::Engineer, &secrets, None).unwrap();
        assert!(
            engineer.contains("- Decided: nobody was asked: the in-app assistant opened it as the record of its reads, which need no approval"),
            "{engineer}"
        );
        for md in [&customer, &engineer] {
            assert!(!md.contains("approved by the engineer"), "{md}");
        }
        // One the engineer approved still says so.
        let approved = markdown(&incident(), Audience::Customer, &secrets, None).unwrap();
        assert!(
            approved.contains("; approved by the engineer at "),
            "{approved}"
        );
    }

    fn incident() -> Incident {
        let inv = Investigation {
            id: "inv-1".into(),
            project_id: "p1".into(),
            proposer: "Example client".into(),
            source: "mcp".into(),
            symptom: "phones get no address".into(),
            devices: vec!["SW1".into()],
            device_ids: Vec::new(),
            places: Vec::new(),
            budget: 10,
            used: 1,
            state: investigations::State::Closed,
            created_ms: 1_000,
            deadline_ms: 2_000,
            decided_ms: Some(1_500),
            last_used_ms: 1_600,
            note: String::new(),
            live: None,
            bridge: false,
            unasked: false,
        };
        let reply = "Vlan20 is up, line protocol is up\n  Internet address is 192.0.2.130/26";
        let mut quoted = BTreeSet::new();
        for l in reply.lines() {
            quoted.insert(l.trim().to_string());
        }
        Incident {
            project_name: "Example project".into(),
            investigation: inv,
            generated_ms: 3_000,
            timeline: vec![Step {
                at_ms: 1_756_000_000_000,
                kind: "show".into(),
                device: "SW1".into(),
                command: "show ip interface Vlan20".into(),
                outcome: "ok".into(),
                diagnosis: String::new(),
                reply: reply.into(),
            }],
            diagnoses: vec!["d0000001".into()],
            causes: vec![CauseOut {
                diagnosis: "d0000001".into(),
                title: "The relay for VLAN 20 is missing".into(),
                confidence: 90,
                why:
                    "SW1 relays VLAN 10 to 192.0.2.200 and VLAN 20 to nothing (diagnosis d0000001)."
                        .into(),
                evidence: vec![Evidence {
                    title: "No DHCP relay".into(),
                    device: "SW1".into(),
                    says: "Vlan20 is up, line protocol is up, and has no helper".into(),
                    lines: vec!["Vlan20 is up, line protocol is up".into()],
                    cites: vec![Cited {
                        device: "SW1".into(),
                        command: "show ip interface".into(),
                        at_ms: 1_756_000_000_000,
                    }],
                }],
            }],
            changes: Vec::new(),
            unknown: Vec::new(),
            next: Vec::new(),
            commands_counted: 1,
            commands_kept: 1,
            incomplete: false,
            quoted,
        }
    }

    /// The customer's version: no line a device answered, no id, no
    /// address, and every statement still names device, command and time.
    #[test]
    fn the_customer_s_version_quotes_no_reply_and_names_no_id_or_address() {
        let i = incident();
        let md = markdown(&i, Audience::Customer, &redact::Secrets::default(), None).unwrap();
        for never in [
            "Vlan20 is up, line protocol is up",
            "Internet address",
            "192.0.2.",
            "d0000001",
            "inv-1",
        ] {
            assert!(!md.contains(never), "{never}:\n{md}");
        }
        assert!(
            md.contains(LEFT_OUT)
                && md.contains("SW1 relays VLAN 10 to [address] and VLAN 20 to nothing"),
            "{md}"
        );
        assert!(
            md.contains("| SW1 | show ip interface Vlan20 | answered |")
                && md.contains("Read from SW1, `show ip interface`, "),
            "{md}"
        );
        let eng = markdown(&i, Audience::Engineer, &redact::Secrets::default(), None).unwrap();
        assert!(
            eng.contains("Internet address is 192.0.2.130/26") && eng.contains("d0000001"),
            "{eng}"
        );
    }

    #[test]
    fn a_summary_goes_in_only_once_read_and_only_while_it_holds_to_the_facts() {
        let i = incident();
        let facts = summary_facts(&i);
        let h = facts[0].0.clone();
        assert_eq!(facts, summary_facts(&i), "the same facts every time");
        let s = Summary {
            investigation_id: "inv-1".into(),
            model: "Ollama m".into(),
            sentences: vec![format!("SW1 was sent show ip interface Vlan20 [{h}].")],
            dropped: 0,
            withheld_facts: 0,
        };
        let secrets = redact::Secrets::default();
        assert!(
            markdown(&i, Audience::Customer, &secrets, Some((&s, false)))
                .unwrap_err()
                .contains("read")
        );
        let md = markdown(&i, Audience::Customer, &secrets, Some((&s, true))).unwrap();
        assert!(
            md.contains("read before sending")
                && md.contains("(SW1, `show ip interface Vlan20`, ")
                && !md.contains("ev:"),
            "{md}"
        );
        let eng = markdown(&i, Audience::Engineer, &secrets, Some((&s, true))).unwrap();
        assert!(eng.contains(h.as_str()), "{eng}");
        // A sentence the model was not held to, or another investigation's.
        let forged = Summary {
            sentences: vec![format!("SW1 answered from 198.51.100.7 [{h}].")],
            ..s.clone()
        };
        assert!(
            markdown(&i, Audience::Customer, &secrets, Some((&forged, true)))
                .unwrap_err()
                .contains("no longer holds")
        );
        let other = Summary {
            investigation_id: "inv-2".into(),
            ..s
        };
        assert!(markdown(&i, Audience::Customer, &secrets, Some((&other, true))).is_err());
    }

    /// The report is handed over only once the ledger holds the hash of
    /// exactly its bytes.
    #[test]
    fn an_export_the_ledger_could_not_record_is_not_handed_over() {
        use crate::mcp::investigations::TEST_ID;
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        {
            let conn = state.db.lock().unwrap();
            investigations::seed_approved(&conn, "p1");
            conn.execute_batch("CREATE TRIGGER no_ledger BEFORE INSERT ON ledger BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;").unwrap();
        }
        let refused = exported(&state, "p1", TEST_ID, Audience::Customer, "md", None).unwrap_err();
        assert!(
            refused.contains("not exported") && refused.contains("ledger"),
            "{refused}"
        );
        state
            .db
            .lock()
            .unwrap()
            .execute_batch("DROP TRIGGER no_ledger;")
            .unwrap();
        let bytes = exported(&state, "p1", TEST_ID, Audience::Customer, "md", None).unwrap();
        let recs =
            ledger::records(&state.db.lock().unwrap(), &ledger::project_chain("p1")).unwrap();
        assert!(
            recs.iter()
                .any(|(_, kind, _, body)| kind == "incident.report_exported"
                    && body["sha256"] == ledger::sha256_hex(&bytes)),
            "{recs:?}"
        );
    }

    /// Why a device was not reached is the engineer's to read: it names
    /// the device's management address or host name and how to reach it.
    /// The customer's version says only that it was not reached.
    #[test]
    fn the_customer_s_version_names_no_management_host_or_connection_advice() {
        let mut i = incident();
        let why = "not reached: sw2.mgmt.acme.internal did not answer within 10s. Is the VPN connected and does it route that subnet?";
        i.unknown = vec![Open {
            diagnosis: "d0000001".into(),
            title: "A trunk does not carry VLAN 20".into(),
            why: "Asked of every switch.".into(),
            devices: vec![
                ("SW2".into(), why.into()),
                (
                    "SW3".into(),
                    "not asked yet: `show interfaces trunk`".into(),
                ),
            ],
        }];
        i.changes = vec![ChangeOut {
            id: "c0000001".into(),
            diagnosis: "d0000001".into(),
            proposer: "Corelens Diagnose (fix plan of run d0000001)".into(),
            reason: "VLAN 20 is not allowed on the uplink".into(),
            proposed_ms: 1_756_000_000_000,
            decided_by: "operator".into(),
            os_account: "eng".into(),
            decided_ms: Some(1_756_000_001_000),
            final_state: "failed".into(),
            devices: vec![ChangeDevice {
                device: "SW2".into(),
                risk: "low".into(),
                lines: Vec::new(),
                pushed: false,
                status: "failed".into(),
                message: "sw2.mgmt.acme.internal did not answer within 10s. Is the VPN connected?"
                    .into(),
            }],
            record_sha256: String::new(),
            record_ms: 0,
            record_seq: 0,
            record_stale: false,
            no_record: String::new(),
        }];
        let md = markdown(&i, Audience::Customer, &redact::Secrets::default(), None).unwrap();
        for never in ["acme.internal", "VPN", "subnet"] {
            assert!(!md.contains(never), "{never}:\n{md}");
        }
        assert!(
            md.contains("  - SW2: not reached\n")
                && md.contains("  - SW3: not asked yet\n")
                && md.contains("- SW2: not sent; outcome failed\n"),
            "{md}"
        );
        let eng = markdown(&i, Audience::Engineer, &redact::Secrets::default(), None).unwrap();
        assert!(eng.contains(why), "{eng}");
    }

    /// A diagnosis's command that got no answer is kept with why, which
    /// names the device's management host and how the engineer reaches
    /// it. A model's summary is written from facts that hold only what the
    /// customer's version says of it, so no sentence of it can carry that
    /// into the customer's version.
    #[test]
    fn a_summary_cannot_carry_the_management_host_into_the_customer_s_version() {
        let mut i = incident();
        let why = "sw2.mgmt.acme.internal stopped answering while running `show vlan`. The VPN may have dropped; reconnect it and ask again.";
        i.timeline.push(Step {
            at_ms: 1_756_000_002_000,
            kind: "diagnosis".into(),
            device: "SW1".into(),
            command: "show vlan".into(),
            outcome: why.into(),
            diagnosis: "d0000001".into(),
            reply: String::new(),
        });
        let facts = summary_facts(&i);
        for (_, fact, _) in &facts {
            for never in ["acme.internal", "VPN", "reconnect"] {
                assert!(!fact.contains(never), "{never} in a fact: {fact}");
            }
        }
        let (h, fact, _) = facts
            .iter()
            .find(|(_, f, _)| f.contains("`show vlan`"))
            .unwrap()
            .clone();
        assert!(fact.contains("no answer"), "{fact}");
        let s = Summary { investigation_id: "inv-1".into(), model: "Ollama m".into(), sentences: vec![format!("SW1 stopped answering: sw2.mgmt.acme.internal, and the VPN may have dropped [{h}].")], dropped: 0, withheld_facts: 0 };
        let secrets = redact::Secrets::default();
        // A sentence that names a host its fact does not hold is refused.
        assert!(markdown(&i, Audience::Customer, &secrets, Some((&s, true)))
            .unwrap_err()
            .contains("no longer holds"));
        // One that says what the fact says goes in, and holds neither.
        let held = Summary {
            sentences: vec![format!("SW1 was sent show vlan and gave no answer [{h}].")],
            ..s
        };
        let md = markdown(&i, Audience::Customer, &secrets, Some((&held, true))).unwrap();
        assert!(
            md.contains("SW1 was sent show vlan and gave no answer (SW1, `show vlan`, "),
            "{md}"
        );
        for never in ["acme.internal", "VPN"] {
            assert!(!md.contains(never), "{never}:\n{md}");
        }
        // The engineer's own timeline still says why.
        let eng = markdown(&i, Audience::Engineer, &secrets, None).unwrap();
        assert!(eng.contains("sw2.mgmt.acme.internal"), "{eng}");
    }

    /// A change an assistant proposes itself carries no investigation. One
    /// proposed while two investigations of the same proposer were open
    /// cannot be told to be of either, so neither report lists it; one
    /// proposed while only this one was open is listed.
    #[test]
    fn a_change_proposed_while_another_investigation_of_the_same_proposer_was_open_is_not_listed() {
        use crate::mcp::investigations::TEST_ID;
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let conn = state.db.lock().unwrap();
        investigations::seed_approved(&conn, "p1");
        let mut other = investigations::get(&conn, TEST_ID).unwrap().unwrap();
        other.id = "i-other".into();
        investigations::put(&conn, &other).unwrap();
        let chain = ledger::project_chain("p1");
        let note = |kind: &str, actor: &str, body: Value| {
            ledger::append(
                &conn,
                &chain,
                &ledger::Record {
                    at_ms: 1_756_000_000_000,
                    kind: kind.into(),
                    project_id: Some("p1".into()),
                    actor: actor.into(),
                    body,
                },
            )
            .unwrap()
        };
        note(
            "investigation.approved",
            ledger::ENGINEER,
            json!({ "investigation": TEST_ID, "result": "approved" }),
        );
        note(
            "change.proposed",
            "test (MCP)",
            json!({ "change": "c-mine" }),
        );
        note(
            "investigation.approved",
            ledger::ENGINEER,
            json!({ "investigation": "i-other", "result": "approved" }),
        );
        note(
            "change.proposed",
            "test (MCP)",
            json!({ "change": "c-for-other" }),
        );
        note(
            "investigation.closed",
            ledger::ENGINEER,
            json!({ "investigation": "i-other" }),
        );
        note(
            "change.proposed",
            "test (MCP)",
            json!({ "change": "c-mine-again" }),
        );
        let secrets = redact::Secrets::default();
        let ids = |inv: &str| {
            build(&conn, "p1", inv, &secrets, 1_756_000_100_000)
                .unwrap()
                .changes
                .into_iter()
                .map(|c| c.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(TEST_ID),
            vec!["c-mine".to_string(), "c-mine-again".to_string()]
        );
        assert!(ids("i-other").is_empty(), "{:?}", ids("i-other"));
        let i = build(&conn, "p1", TEST_ID, &secrets, 1_756_000_100_000).unwrap();
        let md = markdown(&i, Audience::Customer, &secrets, None).unwrap();
        assert_eq!(md.matches("### A change to").count(), 2, "{md}");
    }

    /// The AI audit record removes old rows under its retention and its
    /// size; a report made after that says its timeline is incomplete
    /// rather than claiming every command.
    #[test]
    fn a_timeline_the_audit_record_has_thinned_says_so() {
        use crate::mcp::investigations::TEST_ID;
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let conn = state.db.lock().unwrap();
        investigations::seed_approved(&conn, "p1");
        let row = audit::Entry {
            at_ms: 1_756_000_000_000,
            project_id: Some("p1".into()),
            tool: "run_show_command".into(),
            device: "SW1".into(),
            command: "show clock".into(),
            outcome: "ok".into(),
            result: "09:00:00 UTC".into(),
            investigation_id: Some(TEST_ID.into()),
            ..Default::default()
        };
        audit::record(&conn, &row).unwrap();
        let secrets = redact::Secrets::default();
        let made = |conn: &Connection| {
            let i = build(conn, "p1", TEST_ID, &secrets, 1_756_000_100_000).unwrap();
            (
                markdown(&i, Audience::Engineer, &secrets, None).unwrap(),
                markdown(&i, Audience::Customer, &secrets, None).unwrap(),
            )
        };
        let (eng, customer) = made(&conn);
        assert!(
            !eng.contains("incomplete") && !customer.contains("incomplete"),
            "{eng}\n{customer}"
        );

        // Three commands were spent from its budget; one row is left.
        let mut inv = investigations::get(&conn, TEST_ID).unwrap().unwrap();
        inv.used = 3;
        investigations::put(&conn, &inv).unwrap();
        let (eng, customer) = made(&conn);
        assert!(
            eng.contains("This list is incomplete")
                && !eng.contains("Every command sent inside the investigation, oldest first"),
            "{eng}"
        );
        assert!(
            customer.contains("This list is incomplete")
                && !customer.contains(
                    "Every command sent to a device during the investigation, oldest first"
                ),
            "{customer}"
        );

        // Its approval, which the ledger holds and the record no longer does.
        inv.used = 1;
        investigations::put(&conn, &inv).unwrap();
        let approval = ledger::Record {
            at_ms: 1_755_999_000_000,
            kind: "investigation.approved".into(),
            project_id: Some("p1".into()),
            actor: ledger::ENGINEER.into(),
            body: json!({ "investigation": TEST_ID, "result": "approved" }),
        };
        ledger::append(&conn, &ledger::project_chain("p1"), &approval).unwrap();
        let (eng, _) = made(&conn);
        assert!(eng.contains("This list is incomplete"), "{eng}");
    }
}
