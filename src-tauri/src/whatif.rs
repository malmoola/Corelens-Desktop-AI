//! What-if: a device or link failure, or a proposed change's lines, over a
//! collection run of the open project.
//!
//! The sweep is `corelens_impact::sweep`'s: the prefixes each device would
//! hold with no way left, and the flows of interest re-traced and judged.
//! A change is `corelens_impact::edits`'s: its lines read for what they
//! touch against the configuration the run kept (an ASA's line by line:
//! its access-list entries, access-group bindings and NAT rules, an entry
//! added read as the run's own access-list reader reads it), applied to
//! the run's rows and the model built again, the flows traced over both,
//! and how many of the lines could be modelled said before anything else.
//! This reads the run from the database the way a change's blast radius
//! does (`impact_source::load`), refuses a device or interface the run does
//! not hold with the names it could be (as `trace_path` does), takes the
//! project's own flows of interest, and shapes the answer:
//!
//! - every result states its limits first;
//! - every prefix and every hop cites device, command and time, and the
//!   answer says what the times are: Corelens's clock when each reply
//!   arrived, or when the files were imported;
//! - each device's prefixes, and each flow, are made safe as one part, so a
//!   value that still looks as if it holds a secret withholds that part and
//!   says so, and the rest goes out;
//! - an assistant's answer fits a tool result: where the whole does not,
//!   each list gives as many as fit and says how many there were and how
//!   to ask for the rest, so its JSON is never cut in two.
//!
//! It reads the database only. No device is contacted and nothing is
//! changed: what is down is down in the model alone, and a proposed change
//! is applied to the model alone.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::State;

use corelens_impact::edits::{self, ChangeSweep, ProposedLine};
use corelens_impact::paths::{CitedPath, Down, Flow, FlowImpact, Origin};
use corelens_impact::sweep::{self, LostPrefix, Sweep};
use corelens_impact::Cite;
use corelens_path::walk::{DownLink, Ending};
use corelens_topology::identity::name_key;

use crate::cite::AtKind;
use crate::collection_db as cdb;
use crate::commands::AppState;
use crate::mcp::audit::when;
use crate::mcp::changes::platform::Platform;
use crate::mcp::changes::{impact_source, objects, verify};
use crate::mcp::redact;

/// The run a what-if was answered over.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RunSeen {
    pub id: String,
    /// `live` or `import`, as the run was opened.
    pub source: String,
    /// What the times of its cites are.
    pub times: String,
}

/// Where a claim was read: the device, the command as sent, and the time.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Cited {
    pub device: String,
    /// The command as sent; for a row a proposed change adds, its line.
    pub command: String,
    /// `None` for a row a proposed change adds: no device answered it.
    pub at: Option<i64>,
    pub when: String,
    /// A row a proposed change adds, never read from a device.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub proposed: bool,
}

/// What a cite's time is: when the reply arrived, or, for a run read from
/// files, when they were imported, since a capture file does not say when
/// the device answered.
#[derive(Debug, Clone, Copy)]
struct Clock {
    imported_at: Option<i64>,
}

impl Clock {
    fn cite(self, c: &Cite) -> Cited {
        if let Some(line) = c.command.strip_prefix(edits::PROPOSED) {
            return Cited {
                device: c.device.clone(),
                command: line.to_string(),
                at: None,
                when: "proposed, not collected".into(),
                proposed: true,
            };
        }
        let at = self.imported_at.unwrap_or(c.ran_at);
        Cited {
            device: c.device.clone(),
            command: c.command.clone(),
            at: Some(at),
            when: crate::mcp::audit_time(at),
            proposed: false,
        }
    }
}

/// What was taken down, as the run names it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DownSeen {
    pub devices: Vec<String>,
    pub links: Vec<DownLink>,
}

/// A failure over a run, as the page and the assistants are given it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WhatIfAnswer {
    /// `failure` or `change`.
    pub op: String,
    /// What the sweep does not do: always first, always all of them.
    pub limits: Vec<String>,
    /// A change: how many of its lines were modelled, then each line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change: Option<ChangeSeen>,
    pub run: RunSeen,
    /// Always `command`: a cite names the command whose reply a row came
    /// from, not the row.
    pub cited_to: String,
    pub down: DownSeen,
    /// Each prefix a device would hold with no way left: `device`, `vrf`,
    /// `vlan` (for an address behind a cut), `prefix`, `loss`
    /// (`no_next_hop`, `connected_down`, `behind_cut`), `protocol`,
    /// `nextHops` (before) and `cites`.
    pub prefixes: Vec<Value>,
    /// Each flow of interest: where it was named, its `result`, both
    /// traces hop by hop with each hop's cites, the devices whose
    /// equal-cost next hops narrow, and the trace's warnings.
    pub flows: Vec<Value>,
    /// One line per part withheld because it still looked as if it held a secret.
    pub withheld: Vec<String>,
    /// Where an assistant's answer left lines, routes, prefixes or flows
    /// out to fit a tool result: how many of each there were, and how to
    /// ask for the rest.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub more: Option<Value>,
}

/// A proposed change as an answer gives it: how much of it the model
/// holds first, then each line and what it does to the model.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChangeSeen {
    /// The device the lines are for, as the run names it.
    pub device: String,
    /// "k of n lines modelled", and that the rest is not shown when not all were.
    pub summary: String,
    pub modelled: usize,
    pub lines: usize,
    /// Each line: `block`, `line`, `edits` (each with its `kind`; an
    /// `unknown` one with its `reason`), `modelled` and `note`.
    pub edits: Vec<Value>,
    /// Each route the change adds to or removes from the device: `vrf`,
    /// `prefix`, `change` (`added`, `removed`), `line` and `cites`.
    pub routes: Vec<Value>,
}

/// One hop as an answer shows it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HopSeen {
    device: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    in_interface: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    out_interface: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_hop: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_device: Option<String>,
    /// The route it was forwarded by.
    #[serde(skip_serializing_if = "Option::is_none")]
    route: Option<String>,
    /// The switches it crossed after this hop: device, ports and VLAN.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    l2: Vec<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    nat: Vec<Value>,
    /// A firewall's verdict: `verdict`, the `policy` that decided, its `action` and why.
    #[serde(skip_serializing_if = "Option::is_none")]
    firewall: Option<Value>,
    cites: Vec<Cited>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PathSeen {
    hops: Vec<HopSeen>,
    ending: Ending,
}

fn paths_seen(paths: &[CitedPath], clock: Clock) -> Vec<PathSeen> {
    paths
        .iter()
        .map(|p| PathSeen {
            hops: p
                .hops
                .iter()
                .map(|h| HopSeen {
                    device: h.hop.device.clone(),
                    in_interface: h.hop.in_interface.clone(),
                    out_interface: h.hop.out_interface.clone(),
                    next_hop: h.hop.next_hop.clone(),
                    next_device: h.hop.next_device.clone(),
                    route: h.hop.matched.as_ref().map(|m| m.prefix.clone()),
                    l2: h.hop.l2.iter().map(|l| serde_json::json!({ "device": l.device, "inPort": l.in_port, "outPort": l.out_port, "vlan": l.vlan })).collect(),
                    nat: h.hop.nat.iter().filter_map(|r| serde_json::to_value(r).ok()).collect(),
                    firewall: h.hop.firewall.as_ref().map(|f| serde_json::json!({ "verdict": f.verdict, "policy": f.policy, "action": f.action, "reason": f.reason })),
                    cites: h.cites.iter().map(|c| clock.cite(c)).collect(),
                })
                .collect(),
            ending: p.ending.clone(),
        })
        .collect()
}

fn prefix_seen(p: &LostPrefix, clock: Clock) -> Value {
    serde_json::json!({
        "device": p.device,
        "vrf": p.vrf,
        "vlan": p.vlan,
        "prefix": p.prefix,
        "loss": p.loss,
        "protocol": p.protocol,
        "nextHops": p.next_hops,
        "cites": p.cites.iter().map(|c| clock.cite(c)).collect::<Vec<_>>(),
    })
}

fn flow_seen(f: &sweep::FlowSweep, clock: Clock) -> Value {
    let i: &FlowImpact = &f.impact;
    serde_json::json!({
        "from": i.flow.from,
        "to": i.flow.to,
        "vrf": i.flow.vrf,
        "protocol": i.flow.protocol,
        "port": i.flow.port,
        "origin": i.flow.origin,
        "result": f.result,
        "before": paths_seen(&i.before, clock),
        "after": paths_seen(&i.after, clock),
        "narrowed": i.narrowed.iter().map(|n| serde_json::json!({ "device": n.device, "before": n.before, "after": n.after, "cite": n.cite.as_ref().map(|c| clock.cite(c)) })).collect::<Vec<_>>(),
        "warnings": i.warnings,
    })
}

/// A failure as it is asked: what is down, the run, and the flows named
/// besides the project's own.
#[derive(Debug, Clone, Default)]
pub(crate) struct Failure {
    pub run_id: Option<String>,
    pub down_devices: Vec<String>,
    pub down_links: Vec<DownLink>,
    pub flows: Vec<FlowArg>,
}

/// The run asked for, which must be the project's, or its newest.
fn run_of(
    state: &AppState,
    project_id: &str,
    asked: Option<&str>,
) -> Result<cdb::RunSummary, String> {
    let runs = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        cdb::list_runs(&conn, project_id).map_err(|e| e.to_string())?
    };
    match asked.map(str::trim).filter(|s| !s.is_empty()) {
        Some(id) => runs
            .into_iter()
            .find(|r| r.id == id)
            .ok_or_else(|| format!("{id} is not a collection run of the open project.")),
        None => {
            let newest = crate::collection::newest_run(state, project_id)?.ok_or("The open project has no collection run to model a failure over. The engineer collects first (Discover → Collect).")?;
            runs.into_iter()
                .find(|r| r.id == newest)
                .ok_or_else(|| "The newest collection run could not be read.".to_string())
        }
    }
}

/// The failure swept over the run: names refused with what they could be,
/// the project's flows of interest and those named re-traced, the answer
/// made safe part by part.
pub(crate) fn failure(
    state: &AppState,
    project_id: &str,
    ask: &Failure,
) -> Result<WhatIfAnswer, String> {
    if ask.down_devices.is_empty() && ask.down_links.is_empty() {
        return Err(
            "A failure needs something taken down: down_devices, down_links or both.".into(),
        );
    }
    // Read before the database is held: it holds the database itself.
    let secrets = crate::mcp::vault_secrets(state);
    let run = run_of(state, project_id, ask.run_id.as_deref())?;
    let source = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        impact_source::load(&conn, &run.id).map_err(|e| e.to_string())?
    };
    if source.net.boxes.is_empty() {
        return Err(format!(
            "The collection run of {} reached no device, so there is nothing to model a failure over.",
            when(run.started_ms)
        ));
    }
    let request = corelens_path::Request {
        down_devices: ask.down_devices.clone(),
        down_links: ask.down_links.clone(),
        ..Default::default()
    };
    crate::collection::known_down(&source.net, run.started_ms, &request)?;
    // Names as the run gives them.
    let named = |n: &str| {
        source
            .net
            .find_box(n)
            .map(|b| source.net.boxes[b].name.clone())
            .unwrap_or_else(|| n.trim().to_string())
    };
    let down = Down {
        devices: ask.down_devices.iter().map(|d| named(d)).collect(),
        links: ask
            .down_links
            .iter()
            .map(|l| DownLink {
                device: named(&l.device),
                interface: l.interface.trim().to_string(),
            })
            .collect(),
        not_modelled: Vec::new(),
    };
    let proposal: Vec<Flow> = ask
        .flows
        .iter()
        .map(FlowArg::flow)
        .collect::<Result<_, _>>()?;
    let flows = impact_source::flows_of_interest(state, project_id, &proposal);
    let swept = sweep::sweep(&source.net, &source.run, &down, &flows);
    let at_kind = if run.source == "import" {
        AtKind::Import
    } else {
        AtKind::Reply
    };
    let clock = Clock {
        imported_at: (at_kind == AtKind::Import).then_some(run.started_ms),
    };
    gated(
        answer(
            &swept,
            RunSeen {
                id: run.id.clone(),
                source: run.source.clone(),
                times: crate::timetravel::times_of(at_kind),
            },
            clock,
        ),
        &secrets,
    )
}

/// A proposed change as it is asked: the device, its lines as they would
/// be typed, the run, and the flows named besides the project's own.
#[derive(Debug, Clone, Default)]
pub(crate) struct Proposed {
    pub run_id: Option<String>,
    pub device: String,
    pub lines: Vec<String>,
    pub flows: Vec<FlowArg>,
}

/// The most lines one change may have.
const MAX_LINES: usize = 64;

/// The platform a run names a device's catalog by (`cisco_ios`).
fn platform_of(os: Option<&str>) -> Option<Platform> {
    let os = os?;
    Platform::ALL
        .iter()
        .copied()
        .find(|p| verify::catalog_of(*p).is_some_and(|c| c.os == os))
}

/// The change's lines applied to the run's model: the device refused with
/// what it could be, its lines read against the configuration the run kept
/// of it, the project's flows of interest and those named traced over the
/// model before and after, the answer made safe part by part.
pub(crate) fn change(
    state: &AppState,
    project_id: &str,
    ask: &Proposed,
) -> Result<WhatIfAnswer, String> {
    let lines: Vec<String> = ask
        .lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .cloned()
        .collect();
    if ask.device.trim().is_empty() || lines.is_empty() {
        return Err("A change needs the device it is for and its lines.".into());
    }
    if lines.len() > MAX_LINES {
        return Err(format!(
            "A change is modelled with at most {MAX_LINES} lines."
        ));
    }
    if lines
        .iter()
        .any(|l| l.chars().any(|c| c.is_control() && c != '\t'))
    {
        return Err(
            "A change's lines are printable text, one line each, with no control character.".into(),
        );
    }
    let secrets = crate::mcp::vault_secrets(state);
    let run = run_of(state, project_id, ask.run_id.as_deref())?;
    let (source, input) = crate::db::reading(&state.db, |conn| {
        Ok((
            impact_source::load(conn, &run.id).map_err(|e| e.to_string())?,
            cdb::topology_input(conn, &run.id).map_err(|e| e.to_string())?,
        ))
    })?;
    if source.net.boxes.is_empty() {
        return Err(format!(
            "The collection run of {} reached no device, so there is nothing to apply a change to.",
            when(run.started_ms)
        ));
    }
    let Some(b) = source.net.find_box(&ask.device) else {
        let names: Vec<String> = source.net.boxes.iter().map(|b| b.name.clone()).collect();
        return Err(format!("\"{}\" is not a device of the collection run of {}, so a change cannot be modelled on it. It could be: {}.", ask.device.trim(), when(run.started_ms), crate::collection::likest(&ask.device, names, str::to_ascii_lowercase).join(", ")));
    };
    let name = source.net.boxes[b].name.clone();
    let platform = platform_of(source.run.device(&name).and_then(|d| d.os.as_deref()));
    let in_run = source
        .devices
        .iter()
        .find(|d| name_key(&d.name) == name_key(&name));
    let running = match (platform, in_run) {
        (Some(p), Some(d)) if p != Platform::CiscoAsa => {
            impact_source::kept_running(state, &source, d, p)?
        }
        _ => None,
    };
    let proposed: Vec<ProposedLine> = match (platform, running) {
        // An ASA's access lists, bindings and NAT rules are its rows: its
        // lines are read one by one, and need no configuration to read against.
        (Some(Platform::CiscoAsa), _) => edits::asa_lines(&name, &lines, &read_ace),
        (Some(p), Some(running)) => {
            let mapped = objects::map_lines(p, &name, &running, &lines);
            edits::lines_of(mapped.into_iter().map(|m| match m {
                objects::Mapped::Touched {
                    block,
                    line,
                    touched,
                    ..
                } => (block, line, Some(touched)),
                objects::Mapped::Unknown { block, line, .. } => (block, line, None),
            }))
            .into_iter()
            .map(|mut l| {
                if l.touched.is_empty() {
                    l.unread = Some(
                        "Corelens does not read what this line touches on this platform.".into(),
                    );
                }
                l
            })
            .collect()
        }
        (p, _) => {
            let why = match p {
                Some(_) => format!("The collection run of {} kept no running configuration of {name}, so the lines cannot be read against it.", when(run.started_ms)),
                None => format!("Corelens reads no configuration lines for {name}'s platform."),
            };
            lines
                .iter()
                .map(|l| ProposedLine {
                    line: l.trim().to_string(),
                    unread: Some(why.clone()),
                    ..ProposedLine::default()
                })
                .collect()
        }
    };
    let asked: Vec<Flow> = ask
        .flows
        .iter()
        .map(FlowArg::flow)
        .collect::<Result<_, _>>()?;
    let flows = impact_source::flows_of_interest(state, project_id, &asked);
    let modelled = edits::change(&input, &source.run, &name, &proposed, &flows);
    let at_kind = if run.source == "import" {
        AtKind::Import
    } else {
        AtKind::Reply
    };
    let clock = Clock {
        imported_at: (at_kind == AtKind::Import).then_some(run.started_ms),
    };
    gated(
        change_answer(
            &modelled,
            RunSeen {
                id: run.id.clone(),
                source: run.source.clone(),
                times: crate::timetravel::times_of(at_kind),
            },
            clock,
        ),
        &secrets,
    )
}

/// An access-list entry as the run's own reader of an ASA's access lists
/// reads it: the columns of its row in the firewall policy table.
fn read_ace(entry: &str) -> Option<std::collections::BTreeMap<String, String>> {
    let row = corelens_collect::readers::read("asa_access_list", entry)
        .ok()?
        .into_iter()
        .next()?;
    Some(corelens_collect::tables::normalise("fw_policy", &row).columns)
}

/// A change applied to the model as an answer, before it is made safe.
fn change_answer(c: &ChangeSweep, run: RunSeen, clock: Clock) -> WhatIfAnswer {
    let cites = |cs: &[Cite]| cs.iter().map(|c| clock.cite(c)).collect::<Vec<_>>();
    WhatIfAnswer {
        op: "change".into(),
        limits: c.limits.clone(),
        change: Some(ChangeSeen {
            device: c.device.clone(),
            summary: c.summary.clone(),
            modelled: c.modelled,
            lines: c.lines,
            edits: c.edits.iter().filter_map(|e| serde_json::to_value(e).ok()).collect(),
            routes: c.routes.iter().map(|r| serde_json::json!({ "vrf": r.vrf, "prefix": r.prefix, "change": r.change, "line": r.line, "cites": cites(&r.cites) })).collect(),
        }),
        run,
        cited_to: "command".into(),
        down: DownSeen { devices: Vec::new(), links: c.down.links.clone() },
        prefixes: c.prefixes.iter().map(|p| prefix_seen(p, clock)).collect(),
        flows: c.flows.iter().map(|f| flow_seen(f, clock)).collect(),
        withheld: Vec::new(),
        more: None,
    }
}

/// The sweep as an answer, before it is made safe: each device's prefixes
/// together, in the sweep's order.
fn answer(s: &Sweep, run: RunSeen, clock: Clock) -> WhatIfAnswer {
    WhatIfAnswer {
        op: "failure".into(),
        limits: s.limits.clone(),
        change: None,
        run,
        cited_to: "command".into(),
        down: DownSeen {
            devices: s.down.devices.clone(),
            links: s.down.links.clone(),
        },
        prefixes: s.prefixes.iter().map(|p| prefix_seen(p, clock)).collect(),
        flows: s.flows.iter().map(|f| flow_seen(f, clock)).collect(),
        withheld: Vec::new(),
        more: None,
    }
}

fn strings_of(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Array(a) => a.iter().for_each(|x| strings_of(x, out)),
        Value::Object(o) => o.values().for_each(|x| strings_of(x, out)),
        _ => {}
    }
}

fn put_strings(v: &mut Value, it: &mut impl Iterator<Item = String>) {
    match v {
        Value::String(s) => {
            if let Some(n) = it.next() {
                *s = n;
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| put_strings(x, it)),
        Value::Object(o) => o.values_mut().for_each(|x| put_strings(x, it)),
        _ => {}
    }
}

/// The part's strings made safe together, or the line that says it was
/// withheld, naming it by `label` made safe or else by `fallback`.
pub(crate) fn clean(
    parts: &mut [Value],
    label: &str,
    fallback: &str,
    secrets: &redact::Secrets,
) -> Option<String> {
    let mut texts = Vec::new();
    for p in parts.iter() {
        strings_of(p, &mut texts);
    }
    let sections: Vec<(&str, &str)> = texts.iter().map(|t| (label, t.as_str())).collect();
    let out = redact::gate_sections(&sections, secrets);
    if out.iter().any(|s| s.withheld) {
        let name = match redact::gate_sections(&[("", label)], secrets).pop() {
            Some(s) if !s.withheld => s.text,
            _ => fallback.to_string(),
        };
        return Some(format!(
            "withheld: {name} held something that looks like a secret"
        ));
    }
    let mut it = out.into_iter().map(|s| s.text);
    for p in parts.iter_mut() {
        put_strings(p, &mut it);
    }
    None
}

/// The answer made safe to hand on: each line of a change and each route
/// it moves as one part, each device's prefixes as one part, each flow as
/// one part, and what was taken down as one. A part that cannot be made
/// safe is left out and said so in `withheld`. What is assembled then
/// passes the gate whole, and is refused unless it passes unchanged.
fn gated(mut a: WhatIfAnswer, secrets: &redact::Secrets) -> Result<WhatIfAnswer, String> {
    let mut withheld = Vec::new();
    if let Some(c) = a.change.as_mut() {
        let mut head = [Value::String(c.device.clone())];
        if let Some(line) = clean(
            &mut head,
            "the device the change is for",
            "the device the change is for",
            secrets,
        ) {
            return Err(line);
        }
        c.device = head[0].as_str().unwrap_or_default().to_string();
        // A proposed line is the engineer's own text: one that held anything
        // to take out is withheld whole rather than shown with a hole in it.
        for (n, part) in [
            ("a line of the change", &mut c.edits),
            ("a route the change moves", &mut c.routes),
        ] {
            let parts = std::mem::take(part);
            for p in parts {
                let mut one = [p.clone()];
                match clean(&mut one, n, n, secrets) {
                    None if one[0] == p => part.extend(one),
                    _ => withheld.push(format!(
                        "withheld: {n} held something that looks like a secret"
                    )),
                }
            }
        }
    }
    let mut prefixes: Vec<Value> = Vec::new();
    let mut i = 0;
    while i < a.prefixes.len() {
        let device = a.prefixes[i]["device"].as_str().unwrap_or("").to_string();
        let n = a.prefixes[i..]
            .iter()
            .take_while(|p| p["device"].as_str() == Some(device.as_str()))
            .count()
            .max(1);
        let mut part: Vec<Value> = a.prefixes[i..i + n].to_vec();
        match clean(&mut part, &device, "a device", secrets) {
            Some(line) => withheld.push(line),
            None => prefixes.extend(part),
        }
        i += n;
    }
    a.prefixes = prefixes;
    let flows = std::mem::take(&mut a.flows);
    for f in flows {
        let label = format!(
            "the flow from {} to {}",
            f["from"].as_str().unwrap_or(""),
            f["to"].as_str().unwrap_or("")
        );
        let mut part = [f];
        match clean(&mut part, &label, "a flow", secrets) {
            Some(line) => withheld.push(line),
            None => a.flows.extend(part),
        }
    }
    let mut down = [serde_json::to_value(&a.down).map_err(|e| e.to_string())?];
    if let Some(line) = clean(
        &mut down,
        "what was taken down",
        "what was taken down",
        secrets,
    ) {
        return Err(line);
    }
    a.down = serde_json::from_value(down[0].take()).map_err(|e| e.to_string())?;
    a.withheld = withheld;
    let whole = serde_json::to_string(&a).map_err(|e| e.to_string())?;
    match redact::gate(&whole, secrets) {
        Ok(safe) if safe == whole => Ok(a),
        _ => Err("The what-if was withheld: after removing passwords, keys and community strings it still looked as if it held one.".into()),
    }
}

// ------------------------------------------------------------ what_if tool

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkArg {
    target: String,
    interface: String,
}

/// A flow named on the request: from a device or address to another,
/// and the service a firewall's rules are matched on: `tcp/443`, `udp/53`,
/// `icmp`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowArg {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub service: Option<String>,
}

impl FlowArg {
    fn flow(&self) -> Result<Flow, String> {
        let base = Flow::new(self.from.trim(), self.to.trim(), Origin::Proposal);
        let Some(service) = self
            .service
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return Ok(base);
        };
        let (protocol, port) = match service.split_once('/') {
            Some((p, n)) => (p, Some(n.trim().parse::<u16>().map_err(|_| format!("A flow's service is a protocol and a port number, as tcp/443, not \"{service}\"."))?)),
            None => (service, None),
        };
        let protocol = protocol.trim().to_ascii_lowercase();
        if !matches!(protocol.as_str(), "tcp" | "udp" | "icmp" | "sctp") {
            return Err(format!(
                "A flow's protocol is tcp, udp, icmp or sctp, not \"{protocol}\"."
            ));
        }
        Ok(Flow {
            protocol: Some(protocol),
            port,
            ..base
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WhatIfArgs {
    op: String,
    #[serde(default)]
    run_id: Option<String>,
    /// `change`: the device the lines are for.
    #[serde(default)]
    on: Option<String>,
    /// `change`: the lines, as they would be typed in configuration mode.
    #[serde(default)]
    lines: Vec<String>,
    #[serde(default)]
    down_devices: Vec<String>,
    #[serde(default)]
    down_links: Vec<LinkArg>,
    #[serde(default)]
    flows: Vec<FlowArg>,
}

/// How long an assistant's answer may be: within a tool result, with room
/// for the wrapping, so its JSON is never cut in two by the cap.
const ANSWER_CHARS: usize = corelens_mcp::tools::MAX_RESULT_CHARS * 5 / 6;

/// An answer as an assistant is given it: whole where it fits, else the
/// lines of the change first, then the flows, the routes and the prefixes,
/// each in its order for as many as fit, with how many there were of each
/// and how to ask for the rest. What is left out is never a part of one.
fn fitted(mut a: WhatIfAnswer) -> String {
    let size = |a: &WhatIfAnswer| {
        serde_json::to_string(a)
            .map(|t| t.len())
            .unwrap_or(usize::MAX)
    };
    if size(&a) <= ANSWER_CHARS {
        return serde_json::to_string(&a).unwrap_or_default();
    }
    let (edits, routes) = match a.change.as_mut() {
        Some(c) => (std::mem::take(&mut c.edits), std::mem::take(&mut c.routes)),
        None => (Vec::new(), Vec::new()),
    };
    let flows = std::mem::take(&mut a.flows);
    let prefixes = std::mem::take(&mut a.prefixes);
    let mut more = serde_json::json!({
        "flowsTotal": flows.len(),
        "prefixesTotal": prefixes.len(),
        "narrow": "Not all of this answer fits one tool result: each list gives as many as fit, in its order, and its total is here. \
                   Ask again for the rest with fewer lines (the change in parts) or fewer flows named; a failure with fewer devices or links down. \
                   The project's own flows of interest are always traced.",
    });
    if a.change.is_some() {
        more["linesTotal"] = edits.len().into();
        more["routesTotal"] = routes.len().into();
    }
    a.more = Some(more);
    let fits = |a: &WhatIfAnswer| size(a) <= ANSWER_CHARS;
    for item in edits {
        if let Some(c) = a.change.as_mut() {
            c.edits.push(item);
        }
        if !fits(&a) {
            if let Some(c) = a.change.as_mut() {
                c.edits.pop();
            }
            break;
        }
    }
    for item in flows {
        a.flows.push(item);
        if !fits(&a) {
            a.flows.pop();
            break;
        }
    }
    for item in routes {
        if let Some(c) = a.change.as_mut() {
            c.routes.push(item);
        }
        if !fits(&a) {
            if let Some(c) = a.change.as_mut() {
                c.routes.pop();
            }
            break;
        }
    }
    for item in prefixes {
        a.prefixes.push(item);
        if !fits(&a) {
            a.prefixes.pop();
            break;
        }
    }
    serde_json::to_string(&a).unwrap_or_default()
}

/// The `what_if` tool: `failure` or `change` over the open project's
/// newest collection run, or the one named.
pub(crate) fn what_if_tool(
    state: &AppState,
    project_id: &str,
    arguments: &Value,
) -> Result<String, String> {
    let a: WhatIfArgs = crate::mcp::tools::args("what_if", arguments)?;
    if a.flows.len() > 12
        || a.down_devices.len() > 64
        || a.down_links.len() > 64
        || a.lines.len() > MAX_LINES
    {
        return Err(format!(
            "what_if: at most 64 devices, 64 links, {MAX_LINES} lines and 12 flows."
        ));
    }
    match a.op.as_str() {
        "failure" if a.on.is_none() && a.lines.is_empty() => {}
        "failure" => {
            return Err(
                "what_if: failure takes down_devices and down_links; on and lines are for change."
                    .into(),
            )
        }
        "change" if a.down_devices.is_empty() && a.down_links.is_empty() => {
            let ask = Proposed {
                run_id: a.run_id,
                device: a.on.unwrap_or_default().trim().to_string(),
                lines: a.lines,
                flows: a.flows,
            };
            return change(state, project_id, &ask).map(fitted);
        }
        "change" => {
            return Err(
                "what_if: change takes on and lines; down_devices and down_links are for failure."
                    .into(),
            )
        }
        other => {
            return Err(format!(
                "what_if: op is failure or change, not \"{other}\"."
            ))
        }
    }
    let ask = Failure {
        run_id: a.run_id,
        down_devices: a
            .down_devices
            .into_iter()
            .map(|d| d.trim().to_string())
            .filter(|d| !d.is_empty())
            .collect(),
        down_links: a
            .down_links
            .into_iter()
            .map(|l| DownLink {
                device: l.target.trim().to_string(),
                interface: l.interface.trim().to_string(),
            })
            .collect(),
        flows: a.flows,
    };
    failure(state, project_id, &ask).map(fitted)
}

/// A failure over a run of the open project, for the page.
#[tauri::command(async)]
pub fn whatif_failure(
    state: State<'_, AppState>,
    project_id: String,
    run_id: Option<String>,
    down_devices: Vec<String>,
    down_links: Vec<DownLink>,
    flows: Option<Vec<FlowArg>>,
) -> Result<WhatIfAnswer, String> {
    crate::commands::not_another_project(&state, &project_id)?;
    failure(
        &state,
        &project_id,
        &Failure {
            run_id,
            down_devices,
            down_links,
            flows: flows.unwrap_or_default(),
        },
    )
}

/// A proposed change applied to a run of the open project's model, for
/// the page. Nothing is sent to the device.
#[tauri::command(async)]
pub fn whatif_change(
    state: State<'_, AppState>,
    project_id: String,
    run_id: Option<String>,
    device: String,
    lines: Vec<String>,
    flows: Option<Vec<FlowArg>>,
) -> Result<WhatIfAnswer, String> {
    crate::commands::not_another_project(&state, &project_id)?;
    change(
        &state,
        &project_id,
        &Proposed {
            run_id,
            device,
            lines,
            flows: flows.unwrap_or_default(),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use corelens_collect::run::{DeviceRun, RunOptions};
    use serde_json::json;
    use std::path::PathBuf;
    use std::sync::Arc;

    const T: u64 = 1_767_225_600_000;

    fn campus(at: u64) -> Vec<DeviceRun> {
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
        let net =
            corelens_sim::Network::load(repo.join("crates/corelens-sim/networks/campus")).unwrap();
        let catalog = corelens_catalog::load_dir(&repo.join("resources/catalog"))
            .unwrap()
            .into_iter()
            .find(|c| c.os == "cisco_ios")
            .unwrap();
        let options = RunOptions {
            engine: Some(Arc::new(corelens_catalog::textfsm::Engine::new(
                repo.join("resources/templates/ntc"),
            ))),
            ..Default::default()
        };
        net.devices
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let reply = |cmd: &str| d.replies.get(&corelens_sim::network::slug(cmd)).cloned();
                corelens_collect::reply::device_run_from_replies(
                    &catalog,
                    &d.spec.address,
                    &format!("{}#", d.spec.name),
                    reply,
                    &options,
                    at + i as u64 * 1000,
                )
            })
            .collect()
    }

    /// The ASA site's devices as a collection reads them, each with its own platform's catalog.
    fn site_asa(at: u64) -> Vec<DeviceRun> {
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
        let net = corelens_sim::Network::load(repo.join("crates/corelens-sim/networks/site-asa"))
            .unwrap();
        let catalogs = corelens_catalog::load_dir(&repo.join("resources/catalog")).unwrap();
        let options = RunOptions {
            engine: Some(Arc::new(corelens_catalog::textfsm::Engine::new(
                repo.join("resources/templates/ntc"),
            ))),
            ..Default::default()
        };
        net.devices
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let os = if d.spec.platform == corelens_sim::platform::Platform::CiscoAsa {
                    "cisco_asa"
                } else {
                    "cisco_ios"
                };
                let catalog = catalogs.iter().find(|c| c.os == os).unwrap();
                let reply = |cmd: &str| d.replies.get(&corelens_sim::network::slug(cmd)).cloned();
                corelens_collect::reply::device_run_from_replies(
                    catalog,
                    &d.spec.address,
                    &format!("{}#", d.spec.name),
                    reply,
                    &options,
                    at + i as u64 * 1000,
                )
            })
            .collect()
    }

    /// The window's state with a run of the campus in its database, and a
    /// Diagnose run scoped to a host's path to the ERP server.
    fn with_run() -> (AppState, String) {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let run = {
            let conn = state.db.lock().unwrap();
            let run = crate::collection::write_offline_run(&conn, "p1", &campus(T)).unwrap();
            conn.execute("INSERT INTO diagnostic_runs (id, project_id, scope_key, started_ms, source, body) VALUES ('diag-1', 'p1', 'path:10.10.0.101>10.100.0.20', 1, 'engineer', '{}')", []).unwrap();
            run
        };
        (state, run)
    }

    fn call_on(
        state: &AppState,
        source: crate::mcp::Source,
        args: Value,
        ssh_port: u16,
    ) -> corelens_mcp::Outcome {
        let emit = |_: &crate::mcp::Activity| {};
        let emit_change = |_: &crate::mcp::changes::Change| {};
        let host = crate::mcp::Host {
            state,
            templates: None,
            ssh_port,
            emit: &emit,
            changes: None,
            emit_change: &emit_change,
            source,
            app: None,
        };
        tauri::async_runtime::block_on(crate::mcp::execute(&host, "what_if", args))
    }

    fn call(state: &AppState, args: Value) -> corelens_mcp::Outcome {
        call_on(state, mcp(), args, 22)
    }

    fn mcp() -> crate::mcp::Source {
        crate::mcp::Source::Mcp { client: None }
    }

    fn answer(out: &corelens_mcp::Outcome) -> Value {
        assert!(!out.is_error, "{}", out.text);
        serde_json::from_str(&out.text).unwrap_or_else(|e| panic!("{e}: {}", out.text))
    }

    /// DIST-1 down: the limits come first, the Diagnose scope and the flow
    /// named both go by DIST-2, no access VLAN loses its way, and every
    /// prefix and hop is cited by device, command and time.
    #[test]
    fn dist_1_down_is_answered_with_its_limits_and_cited() {
        let (state, run) = with_run();
        let out = call(
            &state,
            json!({ "op": "failure", "down_devices": ["dist-1"], "flows": [{ "from": "CORE-1", "to": "10.30.0.21" }] }),
        );
        let text = out.text.clone();
        let a = answer(&out);
        assert!(
            text.starts_with("{\"op\":\"failure\",\"limits\":"),
            "{}",
            &text[..80.min(text.len())]
        );
        assert_eq!(a["limits"], json!(sweep::LIMITS));
        // A run written from replies is opened as an import, and its times say so.
        assert_eq!(
            (a["run"]["id"].as_str(), a["run"]["source"].as_str()),
            (Some(run.as_str()), Some("import"))
        );
        assert_eq!(
            a["run"]["times"],
            "when the files were imported, not when the device answered"
        );
        assert_eq!(
            a["down"]["devices"],
            json!(["DIST-1"]),
            "named as the run names it"
        );

        let started = cdb::list_runs(&state.db.lock().unwrap(), "p1")
            .unwrap()
            .into_iter()
            .find(|r| r.id == run)
            .unwrap()
            .started_ms;
        let flows = a["flows"].as_array().unwrap();
        let origins: Vec<(&str, &str, &str)> = flows
            .iter()
            .map(|f| {
                (
                    f["from"].as_str().unwrap(),
                    f["to"].as_str().unwrap(),
                    f["origin"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            origins,
            vec![
                ("CORE-1", "10.30.0.21", "proposal"),
                ("10.10.0.101", "10.100.0.20", "diagnose_scope")
            ]
        );
        for f in flows {
            assert!(
                ["rerouted", "ecmp_narrowed"].contains(&f["result"]["kind"].as_str().unwrap()),
                "{f}"
            );
            let after: Vec<&str> = f["after"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|p| p["hops"].as_array().unwrap())
                .map(|h| h["device"].as_str().unwrap())
                .collect();
            assert!(
                after.contains(&"DIST-2") && !after.contains(&"DIST-1"),
                "{after:?}"
            );
            for h in f["after"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|p| p["hops"].as_array().unwrap())
            {
                let cites = h["cites"].as_array().unwrap();
                assert!(!cites.is_empty(), "{h}");
                assert!(
                    cites
                        .iter()
                        .all(|c| c["command"].as_str().unwrap().starts_with("show ")
                            && c["at"].as_i64() == Some(started)
                            && c["when"].as_str().unwrap().ends_with("UTC")),
                    "{h}"
                );
            }
        }
        let prefixes = a["prefixes"].as_array().unwrap();
        assert!(!prefixes.is_empty());
        for p in prefixes {
            assert!(
                ![
                    "10.10.0.0/24",
                    "10.20.0.0/24",
                    "10.30.0.0/24",
                    "10.100.0.0/24"
                ]
                .contains(&p["prefix"].as_str().unwrap()),
                "{p}"
            );
            let cites = p["cites"].as_array().unwrap();
            assert!(cites.iter().any(|c| c["device"] == p["device"]), "{p}");
            assert!(
                cites
                    .iter()
                    .all(|c| c["command"].as_str().unwrap().starts_with("show ")
                        && c["at"].as_i64() == Some(started)),
                "{p}"
            );
        }
        assert!(
            prefixes.iter().any(|p| p["device"] == "CORE-1"
                && p["prefix"] == "10.0.0.11/32"
                && p["loss"] == "no_next_hop"),
            "{prefixes:?}"
        );
        assert!(a["withheld"].as_array().unwrap().is_empty());
    }

    /// The host whose active FHRP router is DIST-1 starts at DIST-2, the
    /// standby, and both the warning and the first hop cite the FHRP
    /// replies that choice rests on, by device, command and time.
    #[test]
    fn the_fhrp_takeover_is_warned_and_cited_by_its_replies() {
        let (state, _) = with_run();
        let a = answer(&call(
            &state,
            json!({ "op": "failure", "down_devices": ["DIST-1"] }),
        ));
        let started = a["flows"][0]["after"][0]["hops"][0]["cites"][0]["at"]
            .as_i64()
            .unwrap();
        let host = a["flows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["from"] == "10.10.0.101")
            .unwrap_or_else(|| panic!("{}", a["flows"]));
        let warning = host["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .find(|w| w.contains("taken to become active"))
            .unwrap_or_else(|| panic!("{}", host["warnings"]));
        for d in ["DIST-1", "DIST-2"] {
            assert!(
                warning.contains(&format!("{d} `show standby brief` at "))
                    && warning.contains(" UTC"),
                "{warning}"
            );
        }
        let first = &host["after"][0]["hops"][0];
        assert_eq!(first["device"], "DIST-2");
        let cites = first["cites"].as_array().unwrap();
        for d in ["DIST-1", "DIST-2"] {
            assert!(
                cites.iter().any(|c| c["device"] == d
                    && c["command"] == "show standby brief"
                    && c["at"].as_i64() == Some(started)),
                "{cites:?}"
            );
        }
    }

    /// Over a live run, a cite's time is Corelens's clock when that
    /// device's reply arrived.
    #[test]
    fn a_live_run_cites_when_each_reply_arrived() {
        let (state, run) = with_run();
        state
            .db
            .lock()
            .unwrap()
            .execute(
                "UPDATE collection_runs SET source = 'live' WHERE id = ?1",
                [&run],
            )
            .unwrap();
        let a = answer(&call(
            &state,
            json!({ "op": "failure", "down_devices": ["DIST-1"] }),
        ));
        assert_eq!(
            a["run"]["times"],
            "Corelens's clock when each reply arrived"
        );
        let cites: Vec<&Value> = a["prefixes"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|p| p["cites"].as_array().unwrap())
            .collect();
        assert!(!cites.is_empty());
        assert!(
            cites
                .iter()
                .all(|c| (T as i64..T as i64 + 60_000).contains(&c["at"].as_i64().unwrap())),
            "{cites:?}"
        );
    }

    /// A name the run does not hold is refused with what it could be;
    /// nothing down, another project's run and another operation are refused.
    #[test]
    fn what_the_run_does_not_hold_is_refused_with_what_it_could_be() {
        let (state, _) = with_run();
        let out = call(
            &state,
            json!({ "op": "failure", "down_devices": ["DIST-9"] }),
        );
        assert!(
            out.is_error && out.text.contains("DIST-9") && out.text.contains("DIST-1"),
            "{}",
            out.text
        );
        let out = call(
            &state,
            json!({ "op": "failure", "down_links": [{ "target": "DIST-1", "interface": "Twe9/9/9" }] }),
        );
        assert!(
            out.is_error && out.text.contains("Twe9/9/9") && out.text.contains("It could be"),
            "{}",
            out.text
        );
        let out = call(&state, json!({ "op": "failure" }));
        assert!(
            out.is_error && out.text.contains("something taken down"),
            "{}",
            out.text
        );
        let out = call(
            &state,
            json!({ "op": "failure", "down_devices": ["DIST-1"], "run_id": "col-other" }),
        );
        assert!(
            out.is_error
                && out
                    .text
                    .contains("not a collection run of the open project"),
            "{}",
            out.text
        );
        let out = call(
            &state,
            json!({ "op": "change", "down_devices": ["DIST-1"] }),
        );
        assert!(out.is_error, "{}", out.text);
        let out = call(
            &state,
            json!({ "op": "failure", "down_devices": ["DIST-1"], "sql": "DELETE FROM collection_runs" }),
        );
        assert!(out.is_error, "{}", out.text);
    }

    /// The same failure over the same run says the same, and the page's
    /// command gives what the tool gives.
    #[test]
    fn the_answer_is_the_same_every_time_and_the_same_for_the_page() {
        let (state, run) = with_run();
        let args = json!({ "op": "failure", "down_links": [{ "target": "ACC-1", "interface": "Po1" }], "run_id": run });
        let once = call(&state, args.clone());
        let again = call(&state, args);
        assert_eq!(answer(&once), answer(&again));
        let ask = Failure {
            run_id: Some(run),
            down_links: vec![DownLink {
                device: "ACC-1".into(),
                interface: "Po1".into(),
            }],
            ..Failure::default()
        };
        let page = serde_json::to_value(failure(&state, "p1", &ask).unwrap()).unwrap();
        assert_eq!(page, answer(&once));
    }

    /// A part that still looks as if it holds a secret is withheld alone:
    /// a vault secret, a keyword secret no vault holds, and a Junos `$9$`.
    #[test]
    fn a_part_holding_a_secret_is_withheld_and_the_rest_goes_out() {
        let secrets = redact::Secrets::new(vec!["vault-fixture-secret-0001".into()]);
        let run = RunSeen {
            id: "col-1".into(),
            source: "live".into(),
            times: "t".into(),
        };
        let prefix = |device: &str, prefix: &str| json!({ "device": device, "vrf": "default", "prefix": prefix, "loss": "no_next_hop", "cites": [] });
        let flow = |from: &str, warning: &str| json!({ "from": from, "to": "10.100.0.20", "result": { "kind": "rerouted" }, "warnings": [warning] });
        let a = WhatIfAnswer {
            op: "failure".into(),
            limits: sweep::LIMITS.iter().map(|l| l.to_string()).collect(),
            change: None,
            run,
            cited_to: "command".into(),
            down: DownSeen {
                devices: vec!["DIST-1".into()],
                links: Vec::new(),
            },
            prefixes: vec![
                prefix("CORE-1", "10.0.0.11/32"),
                prefix("CORE-1", "10.0.1.2/31"),
                prefix("CORE-2", "snmp-server community fixture-kw-0001 RO"),
            ],
            flows: vec![
                flow("ACC-1", "uplink vault-fixture-secret-0001"),
                flow("ACC-2", "note $9$ab"),
                flow("ACC-3", "approximates"),
            ],
            withheld: Vec::new(),
            more: None,
        };
        let out = gated(a, &secrets).unwrap();
        let text = serde_json::to_string(&out).unwrap();
        for gone in ["vault-fixture-secret-0001", "fixture-kw-0001", "$9$"] {
            assert!(!text.contains(gone), "{gone} survived: {text}");
        }
        // The keyword secret and the vault's are taken out where they stand;
        // the `$9$` withholds its flow alone.
        assert_eq!(out.prefixes.len(), 3, "{text}");
        assert!(
            out.prefixes[2]["prefix"]
                .as_str()
                .unwrap()
                .starts_with("snmp-server community "),
            "{text}"
        );
        let from: Vec<&str> = out
            .flows
            .iter()
            .map(|f| f["from"].as_str().unwrap())
            .collect();
        assert_eq!(from, ["ACC-1", "ACC-3"], "{text}");
        assert_eq!(out.withheld, vec!["withheld: the flow from ACC-2 to 10.100.0.20 held something that looks like a secret".to_string()]);
        assert_eq!(out.limits.len(), 4);
    }

    /// The chat is offered the tool MCP is; it reads only, and local only
    /// keeps the bridge from it.
    #[test]
    fn the_chat_is_offered_it_and_local_only_refuses_it_over_the_bridge() {
        let chat: Vec<String> = crate::ai::chat::tool_defs()
            .into_iter()
            .map(|t| t.name)
            .collect();
        assert!(chat.iter().any(|t| t == "what_if"));
        let t = corelens_mcp::tools::find("what_if").unwrap();
        assert!(!t.open_world && !t.changes && !t.records && !t.long_running);
        assert!(!crate::licence::DEVICE_TOOLS.contains(&"what_if"));
        let (state, _) = with_run();
        let args = json!({ "op": "failure", "down_devices": ["DIST-1"] });
        let by_mcp = call(&state, args.clone());
        let by_chat = call_on(
            &state,
            crate::mcp::Source::Chat {
                provider: "ollama".into(),
                model: "m".into(),
            },
            args,
            22,
        );
        assert_eq!(answer(&by_mcp), answer(&by_chat));
        assert!(crate::mcp::refusal(&state, "what_if").is_none());
        crate::db::set_setting(&state.db.lock().unwrap(), "aiLocalOnly", Some("1")).unwrap();
        assert!(crate::mcp::refusal(&state, "what_if").is_some_and(|o| o.is_error));
    }

    /// VLAN 30 taken off DIST-1's Po13, as an engineer would type it: the
    /// limits and how many lines were modelled come first, and the VLAN 30
    /// flows across Po13 change, every hop cited.
    #[test]
    fn a_change_s_lines_are_applied_to_the_model_and_said_how_much_was_modelled_first() {
        let (state, run) = with_run();
        let lines = json!([
            "interface Port-channel13",
            " switchport trunk allowed vlan remove 30"
        ]);
        let out = call(
            &state,
            json!({ "op": "change", "on": "dist-1", "lines": lines, "flows": [{ "from": "CORE-1", "to": "10.30.0.21" }] }),
        );
        let text = out.text.clone();
        let a = answer(&out);
        assert!(
            text.starts_with("{\"op\":\"change\",\"limits\":"),
            "{}",
            &text[..80.min(text.len())]
        );
        assert!(
            text.find("\"change\":{").unwrap() < text.find("\"run\":").unwrap(),
            "how much was modelled comes before the rest"
        );
        assert_eq!(a["limits"].as_array().unwrap().len(), 5);
        assert_eq!(a["limits"][4], edits::CHANGE_LIMIT);
        assert_eq!(a["change"]["device"], "DIST-1");
        assert_eq!(a["change"]["summary"], "1 of 1 line modelled.");
        assert_eq!(
            a["change"]["edits"][0]["edits"],
            json!([{ "kind": "trunk_vlan_remove", "interface": "Port-channel13", "vlan": 30 }])
        );
        assert_eq!(a["run"]["id"], run.as_str());
        let f = a["flows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["from"] == "CORE-1")
            .unwrap();
        assert_eq!(f["result"]["kind"], "rerouted", "{f}");
        for h in f["after"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|p| p["hops"].as_array().unwrap())
        {
            assert!(!h["cites"].as_array().unwrap().is_empty(), "{h}");
        }
        // The page's command gives what the tool gives.
        let ask = Proposed {
            run_id: None,
            device: "dist-1".into(),
            lines: vec![
                "interface Port-channel13".into(),
                " switchport trunk allowed vlan remove 30".into(),
            ],
            flows: vec![FlowArg {
                from: "CORE-1".into(),
                to: "10.30.0.21".into(),
                ..FlowArg::default()
            }],
        };
        assert_eq!(
            serde_json::to_value(change(&state, "p1", &ask).unwrap()).unwrap(),
            a
        );
    }

    /// A deny put ahead of the DMZ permit on the ASA turns VLAN 10's users
    /// to the web server to denied, the firewall's hop citing the line as
    /// proposed; taken out in the same change, nothing moves.
    #[test]
    fn a_firewall_entry_is_applied_to_the_model_and_cited_as_proposed() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        {
            let conn = state.db.lock().unwrap();
            crate::collection::write_offline_run(&conn, "p1", &site_asa(T)).unwrap();
        }
        let deny = "access-list inside_access_in line 3 extended deny tcp 10.50.10.0 255.255.255.0 host 172.20.50.10 eq https";
        let flow = json!({ "from": "10.50.10.21", "to": "172.20.50.10", "service": "TCP/443" });
        let a = answer(&call(
            &state,
            json!({ "op": "change", "on": "fw-1", "lines": [deny], "flows": [flow] }),
        ));
        assert_eq!(a["change"]["summary"], "1 of 1 line modelled.", "{a}");
        assert_eq!(
            a["change"]["edits"][0]["edits"],
            json!([{ "kind": "acl_entry_add", "acl": "inside_access_in", "at": 3, "entry": "access-list inside_access_in extended deny tcp 10.50.10.0 255.255.255.0 host 172.20.50.10 eq https" }])
        );
        let f = a["flows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["from"] == "10.50.10.21")
            .unwrap();
        assert_eq!(
            (f["protocol"].as_str(), f["port"].as_u64()),
            (Some("tcp"), Some(443))
        );
        assert_eq!(f["result"]["kind"], "verdict_changed", "{f}");
        let fw = |side: &str| {
            f[side][0]["hops"]
                .as_array()
                .unwrap()
                .iter()
                .find(|h| h["device"] == "FW-1")
                .cloned()
                .unwrap_or_else(|| panic!("{f}"))
        };
        assert_eq!(fw("before")["firewall"]["verdict"], "allow");
        assert_eq!(fw("after")["firewall"]["verdict"], "deny");
        assert_eq!(fw("after")["firewall"]["policy"], "inside_access_in (3)");
        let proposed = json!({ "device": "FW-1", "command": deny, "at": null, "when": "proposed, not collected", "proposed": true });
        assert!(
            fw("after")["cites"].as_array().unwrap().contains(&proposed),
            "{}",
            fw("after")
        );
        assert_eq!(f["after"][0]["ending"]["kind"], "denied");

        let undo = "no access-list inside_access_in extended deny tcp 10.50.10.0 255.255.255.0 host 172.20.50.10 eq https";
        let a = answer(&call(
            &state,
            json!({ "op": "change", "on": "FW-1", "lines": [deny, undo], "flows": [flow] }),
        ));
        assert_eq!(a["change"]["summary"], "2 of 2 lines modelled.");
        assert_eq!(a["flows"][0]["result"]["kind"], "unchanged");
        // A service that is not a protocol and port is refused.
        let bad = call(
            &state,
            json!({ "op": "change", "on": "FW-1", "lines": [deny], "flows": [{ "from": "10.50.10.21", "to": "172.20.50.10", "service": "https" }] }),
        );
        assert!(
            bad.is_error && bad.text.contains("tcp, udp, icmp or sctp"),
            "{}",
            bad.text
        );
        // A line an ASA's model does not hold is counted and said.
        let a = answer(&call(
            &state,
            json!({ "op": "change", "on": "FW-1", "lines": ["crypto ikev2 enable outside"], "flows": [flow] }),
        ));
        assert_eq!(
            a["change"]["summary"],
            "0 of 1 line modelled; the rest not shown."
        );
    }

    /// A routing process is not modelled: 0 of 1, and no flow is said to
    /// be unchanged. A static route added is cited as proposed, not collected.
    #[test]
    fn what_is_not_modelled_is_said_and_what_is_proposed_is_cited_as_proposed() {
        let (state, _) = with_run();
        let a = answer(&call(
            &state,
            json!({ "op": "change", "on": "DIST-1", "lines": ["router bgp 65000", " neighbor 10.0.1.2 remote-as 65001"] }),
        ));
        assert_eq!(
            a["change"]["summary"],
            "0 of 1 line modelled; the rest not shown."
        );
        assert_eq!(a["change"]["edits"][0]["edits"][0]["kind"], "unknown");
        for f in a["flows"].as_array().unwrap() {
            assert_ne!(f["result"]["kind"], "unchanged", "{f}");
        }
        let a = answer(&call(
            &state,
            json!({ "op": "change", "on": "DIST-1", "lines": ["ip route 10.100.0.20 255.255.255.255 10.0.1.6"], "flows": [{ "from": "DIST-1", "to": "10.100.0.20" }] }),
        ));
        assert_eq!(a["change"]["summary"], "1 of 1 line modelled.");
        assert_eq!(a["change"]["routes"][0]["change"], "added");
        let proposed = json!({ "device": "DIST-1", "command": "ip route 10.100.0.20 255.255.255.255 10.0.1.6", "at": null, "when": "proposed, not collected", "proposed": true });
        assert_eq!(a["change"]["routes"][0]["cites"], json!([proposed.clone()]));
        let f = a["flows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["from"] == "DIST-1")
            .unwrap();
        let first: Vec<&Value> = f["after"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| &p["hops"][0])
            .collect();
        assert!(
            first
                .iter()
                .all(|h| h["cites"].as_array().unwrap().contains(&proposed)),
            "{first:?}"
        );
    }

    /// A shutdown typed with lines that are not modelled is not folded into
    /// them: each line of the block is counted, the shutdown is the line
    /// shown as modelled, and no flow is said to be unchanged.
    #[test]
    fn lines_of_a_shut_interface_that_are_not_modelled_are_each_counted() {
        let (state, _) = with_run();
        let lines = json!([
            "interface Vlan30",
            " ip ospf cost 5",
            " ip address 10.99.0.1 255.255.255.0",
            " shutdown"
        ]);
        let a = answer(&call(
            &state,
            json!({ "op": "change", "on": "DIST-1", "lines": lines, "flows": [{ "from": "DIST-1", "to": "10.100.0.20" }] }),
        ));
        let c = &a["change"];
        assert!(
            c["modelled"].as_u64().unwrap() < c["lines"].as_u64().unwrap(),
            "{c}"
        );
        assert!(
            c["summary"]
                .as_str()
                .unwrap()
                .ends_with("the rest not shown."),
            "{c}"
        );
        let edits = c["edits"].as_array().unwrap();
        let shut = edits
            .iter()
            .find(|l| l["modelled"] == true)
            .unwrap_or_else(|| panic!("{c}"));
        assert_eq!(shut["line"], "shutdown", "{c}");
        assert_eq!(
            shut["edits"],
            json!([{ "kind": "interface_shutdown", "interface": "Vlan30" }])
        );
        for typed in ["ip ospf cost 5", "ip address 10.99.0.1 255.255.255.0"] {
            let l = edits
                .iter()
                .find(|l| l["line"] == typed)
                .unwrap_or_else(|| panic!("{typed}: {c}"));
            assert_eq!(l["modelled"], false, "{l}");
            assert_eq!(l["edits"][0]["kind"], "unknown", "{l}");
        }
        for f in a["flows"].as_array().unwrap() {
            assert_ne!(f["result"]["kind"], "unchanged", "{f}");
        }
    }

    /// A device the run does not hold is refused with what it could be; a
    /// change with no lines, a control character, or failure's arguments is refused.
    #[test]
    fn a_change_on_what_the_run_does_not_hold_or_without_its_lines_is_refused() {
        let (state, _) = with_run();
        let out = call(
            &state,
            json!({ "op": "change", "on": "DIST-9", "lines": ["interface Vlan30", " shutdown"] }),
        );
        assert!(
            out.is_error
                && out.text.contains("DIST-9")
                && out.text.contains("It could be")
                && out.text.contains("DIST-1"),
            "{}",
            out.text
        );
        let out = call(
            &state,
            json!({ "op": "change", "on": "DIST-1", "lines": [] }),
        );
        assert!(
            out.is_error && out.text.contains("its lines"),
            "{}",
            out.text
        );
        let out = call(
            &state,
            json!({ "op": "change", "on": "DIST-1", "lines": ["interface Vlan30\u{1b}[2J"] }),
        );
        assert!(
            out.is_error && out.text.contains("control character"),
            "{}",
            out.text
        );
        let out = call(
            &state,
            json!({ "op": "change", "on": "DIST-1", "lines": ["interface Vlan30"], "down_devices": ["DIST-2"] }),
        );
        assert!(out.is_error, "{}", out.text);
        let out = call(
            &state,
            json!({ "op": "failure", "down_devices": ["DIST-1"], "lines": ["shutdown"] }),
        );
        assert!(out.is_error, "{}", out.text);
        let out = call(
            &state,
            json!({ "op": "apply", "on": "DIST-1", "lines": ["shutdown"] }),
        );
        assert!(
            out.is_error && out.text.contains("failure or change"),
            "{}",
            out.text
        );
    }

    /// A line holding a secret never comes back: a keyword secret no vault
    /// holds is taken out of the line where it stands; a vault secret, and
    /// a Junos `$9$`, withhold their line alone.
    #[test]
    fn a_change_s_secret_never_comes_back() {
        let (state, _) = with_run();
        let out = call(
            &state,
            json!({ "op": "change", "on": "DIST-1", "lines": ["snmp-server community fixture-kw-0001 RO", "username ops secret 0 fixture-kw-0002", "interface Vlan30", " shutdown"] }),
        );
        let a = answer(&out);
        for gone in ["fixture-kw-0001", "fixture-kw-0002"] {
            assert!(!out.text.contains(gone), "{gone} came back: {}", out.text);
        }
        assert!(
            a["change"]["summary"]
                .as_str()
                .unwrap()
                .ends_with("the rest not shown."),
            "{a}"
        );
        let shown: Vec<&str> = a["change"]["edits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["line"].as_str().unwrap())
            .collect();
        assert_eq!(shown, ["shutdown"], "{a}");
        assert_eq!(a["withheld"].as_array().unwrap().len(), 2, "{a}");

        let secrets = redact::Secrets::new(vec!["vault-fixture-secret-0001".into()]);
        let line = |text: &str| json!({ "block": null, "line": text, "edits": [{ "kind": "unknown", "reason": "r" }], "modelled": false, "note": null });
        let a = WhatIfAnswer {
            op: "change".into(),
            limits: Vec::new(),
            change: Some(ChangeSeen {
                device: "DIST-1".into(),
                summary: "0 of 3 lines modelled; the rest not shown.".into(),
                modelled: 0,
                lines: 3,
                edits: vec![
                    line("tacacs key vault-fixture-secret-0001"),
                    line("set system root-authentication encrypted-password $9$ab"),
                    line("interface Vlan30"),
                ],
                routes: Vec::new(),
            }),
            run: RunSeen {
                id: "col-1".into(),
                source: "live".into(),
                times: "t".into(),
            },
            cited_to: "command".into(),
            down: DownSeen {
                devices: Vec::new(),
                links: Vec::new(),
            },
            prefixes: Vec::new(),
            flows: Vec::new(),
            withheld: Vec::new(),
            more: None,
        };
        let out = gated(a, &secrets).unwrap();
        let text = serde_json::to_string(&out).unwrap();
        for gone in ["vault-fixture-secret-0001", "$9$"] {
            assert!(!text.contains(gone), "{gone} survived: {text}");
        }
        let c = out.change.unwrap();
        assert_eq!(
            c.summary, "0 of 3 lines modelled; the rest not shown.",
            "the count stands"
        );
        assert!(
            c.edits.iter().any(|e| e["line"] == "interface Vlan30"),
            "{text}"
        );
        assert!(!out.withheld.is_empty(), "{text}");
    }

    /// It reaches no device: a switch at the project's address is asked
    /// nothing, the audit row names no address or command, and nothing in
    /// this module can open a session, send a command or change anything.
    #[test]
    fn it_asks_no_device_and_changes_nothing() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let fake = rt.block_on(crate::mcp::fake_device::FakeDevice::start());
        let (state, _) = with_run();
        let runs_before: i64 = state
            .db
            .lock()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM collection_runs", [], |r| r.get(0))
            .unwrap();
        for args in [
            json!({ "op": "failure", "down_devices": ["DIST-1", "SW1"] }),
            json!({ "op": "failure", "down_links": [{ "target": "DIST-1", "interface": "Twe1/1/1" }] }),
            json!({ "op": "change", "on": "DIST-1", "lines": ["interface Vlan30", " shutdown"] }),
        ] {
            call_on(&state, mcp(), args, fake.port);
        }
        assert!(fake.asked_all().is_empty(), "{:?}", fake.asked_all());
        let rows: Vec<(String, String)> = state
            .db
            .lock()
            .unwrap()
            .prepare("SELECT address, command FROM mcp_audit WHERE tool = 'what_if'")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(rows.len(), 3);
        assert!(
            rows.iter().all(|(a, c)| a.is_empty() && c.is_empty()),
            "{rows:?}"
        );
        let runs_after: i64 = state
            .db
            .lock()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM collection_runs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(runs_before, runs_after);

        let source = std::fs::read_to_string(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/whatif.rs"),
        )
        .unwrap();
        let body = &source[..source.find("#[cfg(test)]").unwrap()];
        for never in [
            "run_show",
            "Instruction",
            "ssh_send",
            "ssh::",
            "terminal::",
            "diagnose::tool",
            "changes::propose",
            "propose_",
            "reqwest",
            "ai::",
            "execute(",
        ] {
            assert!(!body.contains(never), "the what-if module names {never}");
        }
    }
}
