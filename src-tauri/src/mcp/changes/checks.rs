//! The checks of a change: what is read on the device before the push and
//! again after it, and the comparison of the two, fact by fact.
//!
//! **The plan** is chosen at proposal, from what the proposal already
//! holds and nothing read for it: the objects the lines touch
//! ([`objects`]), the tables those objects' facts are kept in, and the
//! commands of the platform's catalog that fill those tables. Their gates
//! are evaluated against what the project's newest collection run found on
//! the device (its capabilities and role), and a command that device
//! refused in that run is left out. With no run, or a run that did not
//! reach the device, only the commands gated `always` are used, and the
//! plan says so. Where no object is mapped, the tables are those every
//! change can disturb: interfaces, neighbours, routing adjacencies, FHRP,
//! bundles and the spanning tree. MAC tables are never planned: they move
//! all the time. A command no template reads is never chosen, since it
//! could only be compared as text; the verify commands the proposal gave
//! are added, and one no template reads is read before and after and shown
//! to the engineer as such.
//!
//! **Readings** are taken after approval, in the push's own session: the
//! baseline right before the platform's checkpoint, the post-checks after
//! the push, while the device's timer runs. Only where no run says which
//! commands the device answers is each catalog command of the plan asked
//! once at proposal, and one the device refuses or answers in a form its
//! template cannot read is left out then, saying why
//! ([`leave_out_unanswered`]): it could never be compared, and is not
//! found to be so after the push.
//!
//! **The comparison** reads both replies into table rows the way a
//! collection does ([`corelens_collect::reply::rows_from_reply`]) and
//! compares them per command and table ([`fact_diff`]): ages, uptimes and
//! hit counts never count. A fact that moved is expected when the change's
//! impact over the run expects it ([`corelens_impact::assess`]: exact facts
//! and classes of facts that reconverge) or when it is a fact of an object
//! the change touches on this device; any other is a regression.
//!
//! **The verdict** is clean only when every planned command was read both
//! times and compared fact by fact, no fact regressed, and at least one
//! command was planned. Anything else holds the change: nothing confirms
//! it.

use std::collections::BTreeSet;
use std::time::Duration;

use corelens_catalog::{Catalog, Facts, Step, Verified, Weight};
use corelens_collect::reply::{rows_from_reply, step_of};
use corelens_collect::run::RunOptions;
use corelens_discover::dialect::Family;
use corelens_impact::{Class, Expected, Impact, Kind, Object, Touched};
use corelens_topology::diff::{fact_diff, fact_key, FactChange};
use corelens_topology::identity::name_key;
use corelens_topology::ifname::key as port_key;
use corelens_topology::Row;
use serde::{Deserialize, Serialize};

use super::impact_source::{RunDevice, Source};
use super::objects::{self, Mapped};
use super::platform::{self, Cli, Platform};
use super::verify;
use crate::mcp::redact;

/// The tables every change can disturb, compared where the lines name no
/// object Corelens can map.
pub const DEFAULT_TABLES: [&str; 6] = [
    "interface",
    "neighbor",
    "routing_neighbor",
    "fhrp",
    "lag",
    "stp",
];

/// Tables never planned: their facts move with the traffic, change or no
/// change.
const CHURNING: &[&str] = &["mac_table", "arp", "endpoint"];

/// Steps that count a table's rows rather than list them: their rows name
/// no fact, so a count that moves could only read as facts lost and new.
/// The table itself is read by the command that lists it.
const COUNTS: &[&str] = &["show_ip_route_summary"];

/// The longest reply kept in the record and the ledger per reading.
const KEPT_OUTPUT: usize = 32 * 1024;

/// The tables an object's own facts, and those that rest on it, are kept in.
fn tables_of(object: &Object) -> &'static [&'static str] {
    match object {
        Object::Interface { .. } | Object::InterfaceRange { .. } => &[
            "interface",
            "ip_address",
            "neighbor",
            "routing_neighbor",
            "route",
            "fhrp",
            "lag",
            "stp",
            "trunk",
        ],
        Object::Lag { .. } => &[
            "lag",
            "interface",
            "neighbor",
            "routing_neighbor",
            "route",
            "stp",
            "trunk",
        ],
        Object::Vlan { .. } => &["vlan", "trunk", "stp", "interface"],
        Object::TrunkVlan { .. } => &["trunk", "stp", "vlan"],
        Object::Route { .. } => &["route"],
        Object::RoutingProcess { .. } => &["routing_neighbor", "route"],
        Object::Acl { .. } => &["acl", "fw_binding"],
        Object::Policy { .. } => &["fw_policy", "fw_binding"],
        Object::NatRule { .. } => &["nat_rule"],
        Object::FhrpGroup { .. } => &["fhrp"],
        Object::Vrf { .. } => &["vrf", "route", "routing_neighbor", "ip_address"],
    }
}

/// Where the plan's gates were evaluated from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "from",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Gates {
    /// The device's capabilities and role in the project's newest run.
    Run { run: String, finished_ms: i64 },
    /// The project has no collection run: only commands gated `always`.
    NoRun,
    /// The newest run did not reach this device: only commands gated `always`.
    NotInRun { run: String },
}

/// One command of the plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedCheck {
    /// The catalog step it is, or `None` for a verify command no catalog
    /// step is.
    pub step: Option<String>,
    /// As it is sent, through the gate.
    pub command: String,
    /// The tables its rows fill; empty for one read as text.
    pub tables: Vec<String>,
    /// `light`, `heavy` or `probe`.
    pub weight: String,
    /// Whether its replies are compared fact by fact; otherwise they are
    /// read by the engineer.
    pub compared: bool,
    /// Whether the proposal gave it as a verify command.
    pub verify: bool,
}

/// A catalog command the plan would have taken, and why it did not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftOut {
    pub command: String,
    pub why: String,
}

/// What a change's device is checked with, chosen at proposal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckPlan {
    pub steps: Vec<PlannedCheck>,
    /// The tables compared.
    pub tables: Vec<String>,
    pub gates: Gates,
    /// The objects the lines touch, as the configuration names them.
    pub objects: Vec<String>,
    /// Lines whose object could not be said: what moves because of them is
    /// a regression unless another object accounts for it.
    pub unmapped: Vec<String>,
    pub left_out: Vec<LeftOut>,
    /// What the dialog says about the plan, where it has something to say.
    pub note: String,
    /// The devices the change reaches, each read before and after it in a
    /// login of its own at the address given.
    #[serde(default)]
    pub neighbours: Vec<NeighbourPlan>,
}

/// One device the change reaches, as the plan reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NeighbourPlan {
    pub device: String,
    pub address: String,
    pub steps: Vec<PlannedCheck>,
}

/// One reading of one planned command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    /// When the reply arrived, by Corelens's clock.
    pub ran_ms: i64,
    /// Always `computed`: the time is Corelens's own, not the device's.
    pub clock: String,
    /// `ok`, `refused`, `failed` or `unreadable`.
    pub status: String,
    /// The reply, through the gate, cut short where it is long.
    pub output: String,
    pub why: Option<String>,
}

/// One column of a fact that moved, through the gate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnMoved {
    pub column: String,
    pub before: String,
    pub after: String,
}

/// One fact that moved between the two readings of a command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Moved {
    /// The device, as the record names it: data, never a sentence.
    pub device: String,
    pub table: String,
    /// What names the fact in its table, through the gate.
    pub key: String,
    /// `new`, `lost` or `changed`.
    pub change: String,
    pub columns: Vec<ColumnMoved>,
    pub expected: bool,
}

/// How a command's two readings were compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Compared {
    /// Fact by fact.
    Facts,
    /// Read by the engineer, not compared: no template reads it.
    Text,
    /// Not both read: refused, failed, or not read in a form its template
    /// takes.
    NotCaptured,
}

/// One planned command, its two readings and what moved, cited by device,
/// command and time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckRow {
    pub device: String,
    pub address: String,
    pub command: String,
    pub step: Option<String>,
    pub before: Option<Reading>,
    pub after: Option<Reading>,
    pub compared: Compared,
    pub moved: Vec<Moved>,
}

impl CheckRow {
    pub fn regressions(&self) -> usize {
        self.moved.iter().filter(|m| !m.expected).count()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Verdict {
    /// Every planned command was compared and only expected facts moved.
    Clean,
    /// A fact moved that the change was not expected to move.
    Regressed,
    /// Not every planned command was compared.
    Incomplete,
}

/// A device's checks: each planned command before and after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Checks {
    pub rows: Vec<CheckRow>,
    pub regressions: usize,
    pub not_compared: usize,
    pub verdict: Verdict,
}

/// A device's plan, with what it is sent and compared by: kept in memory
/// from the proposal to the push, beside the lines as typed.
#[derive(Debug, Clone)]
pub(crate) struct Planned {
    pub plan: CheckPlan,
    /// One per `plan.steps`, as sent.
    pub steps: Vec<Step>,
    /// Which of `steps` came from the proposal's verify commands.
    verify: Vec<bool>,
    pub touched: Vec<Touched>,
    /// Each line's object, or why it cannot be said.
    pub mapped: Vec<Mapped>,
    pub expected: Expected,
    /// The device as the comparison names it: as the run knows it, or as
    /// the project does.
    pub name: String,
}

impl Planned {
    /// Marks each verify command that is a ping or a traceroute as a probe,
    /// and gives back what each planned check is allowed inside the
    /// device's timer: a probe its own limit, as vetted, the rest by their
    /// weight ([`super::safety`]).
    pub(crate) fn rate(&mut self, rated: &[verify::Rated]) -> Vec<i64> {
        let mut out = Vec::with_capacity(self.steps.len());
        for (i, step) in self.steps.iter().enumerate() {
            let probe = self.verify[i]
                .then(|| {
                    rated.iter().find(|r| {
                        r.rating == verify::Rating::Probe
                            && spelled(&r.command) == spelled(&step.cmd)
                    })
                })
                .flatten();
            let ms = match probe {
                Some(r) => {
                    self.plan.steps[i].weight = "probe".into();
                    r.timeout
                        .map(|t| i64::try_from(t.as_millis()).unwrap_or(i64::MAX))
                        .unwrap_or(super::safety::PROBE_MS)
                }
                None if step.weight == Weight::Heavy => super::safety::HEAVY_MS,
                None => super::safety::LIGHT_MS,
            };
            out.push(ms);
        }
        out
    }

    /// Leaves the `i`th check out of the plan, saying why.
    pub(crate) fn drop_check(&mut self, i: usize, why: String) {
        if i >= self.steps.len() {
            return;
        }
        self.steps.remove(i);
        self.verify.remove(i);
        let gone = self.plan.steps.remove(i);
        self.plan.left_out.push(LeftOut {
            command: gone.command,
            why,
        });
    }
}

/// Whether the catalog's `parser` turns a reply into rows.
fn reads_rows(parser: &str) -> bool {
    parser.starts_with("textfsm:")
        || parser.starts_with("reader:")
        || parser == "json"
        || parser == "xml"
}

fn weight_name(w: Weight) -> &'static str {
    match w {
        Weight::Light => "light",
        Weight::Heavy => "heavy",
    }
}

/// A command as written, for matching one given as a verify command with
/// a catalog step: lower case, one space.
fn spelled(command: &str) -> String {
    command
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The plan for one device, from the running configuration read for the
/// proposal, the lines, the verify commands as vetted, and the project's
/// newest run where there is one.
#[allow(clippy::too_many_arguments)] // one device's proposal, as plan_target holds it
pub(crate) fn plan(
    platform: Platform,
    label: &str,
    address: &str,
    running: &str,
    commands: &[String],
    verify_commands: &[String],
    source: Option<&Source>,
    secrets: &redact::Secrets,
) -> Planned {
    let in_run = source.and_then(|s| s.device(label, address));
    let name = in_run
        .map(|d| d.name.clone())
        .unwrap_or_else(|| label.to_string());
    let mapped = objects::map(platform, &name, running, commands);
    let touched = objects::touched(&mapped);
    let unmapped: Vec<String> = mapped
        .iter()
        .filter_map(|m| match m {
            Mapped::Unknown { line, .. } => Some(super::gate_line(line, secrets)),
            Mapped::Touched { .. } => None,
        })
        .collect();
    let mut tables: BTreeSet<&str> = touched
        .iter()
        .flat_map(|t| tables_of(&t.object).iter().copied())
        .collect();
    if tables.is_empty() {
        tables.extend(DEFAULT_TABLES);
    }
    tables.retain(|t| !CHURNING.contains(t));
    let gates = match (source, in_run) {
        (Some(s), Some(_)) => Gates::Run {
            run: s.id.clone(),
            finished_ms: s.finished_ms,
        },
        (Some(s), None) => Gates::NotInRun { run: s.id.clone() },
        (None, _) => Gates::NoRun,
    };
    let catalog = verify::catalog_of(platform);
    let (mut steps, left_out) = choose(catalog, in_run, source, &tables);
    let mut verify_of: Vec<bool> = vec![false; steps.len()];
    // The verify commands: a catalog step's own command is read by its
    // template; any other is read as text.
    for v in verify_commands {
        let same = |s: &Step| spelled(&s.cmd) == spelled(v);
        if let Some(i) = steps.iter().position(same) {
            verify_of[i] = true;
            continue;
        }
        // Sent exactly as given: a catalog step whose own form differs (a
        // structured suffix, a placeholder) is not this command.
        let from_catalog = catalog.and_then(|c| {
            c.commands
                .iter()
                .filter(|cmd| {
                    reads_rows(&cmd.parser) && !cmd.feeds.is_empty() && !cmd.cmd.contains('{')
                })
                .map(|cmd| {
                    let mut s = step_of(cmd);
                    s.cmd = corelens_catalog::plan::send_as(c, &cmd.parser, cmd.cmd.clone());
                    s
                })
                .find(same)
        });
        let from_catalog = from_catalog.map(|mut s| {
            s.cmd = v.clone();
            s
        });
        let step = from_catalog.unwrap_or_else(|| Step {
            id: String::new(),
            cmd: v.clone(),
            gate: "always".into(),
            because: Vec::new(),
            parser: "none".into(),
            feeds: Vec::new(),
            weight: Weight::Light,
            timeout: 30,
            verified: Verified::Unverified,
            context: None,
            scope: None,
        });
        steps.push(step);
        verify_of.push(true);
    }
    let planned = planned_checks(&steps, &verify_of, secrets);
    let mut expected = Expected::default();
    if let Some(s) = source {
        for a in corelens_impact::assess(Some(&s.run), &touched) {
            if let Impact::Known { expected: e, .. } = a.impact {
                expected.merge(e);
            }
        }
    }
    for t in &touched {
        expected.merge(own_classes(t));
    }
    let objects: Vec<String> = mapped
        .iter()
        .filter_map(|m| match m {
            Mapped::Touched { block, line, .. } => {
                Some(super::gate_line(block.as_deref().unwrap_or(line), secrets))
            }
            Mapped::Unknown { .. } => None,
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut note = Vec::new();
    match &gates {
        Gates::NoRun => note.push("This project has no collection run, so only the commands every device of the platform answers are read."),
        Gates::NotInRun { .. } => note.push("The newest collection run did not reach this device, so only the commands every device of the platform answers are read."),
        Gates::Run { .. } => {}
    }
    if touched.is_empty() {
        note.push("No line names an object Corelens maps, so the tables every change can disturb are compared.");
    }
    if planned.iter().any(|p| !p.compared) {
        note.push("A command no template reads is read before and after for you to compare; until you have, the change is held.");
    }
    let plan = CheckPlan {
        steps: planned,
        tables: tables.iter().map(|t| t.to_string()).collect(),
        gates,
        objects,
        unmapped,
        left_out,
        note: note.join(" "),
        neighbours: Vec::new(),
    };
    Planned {
        plan,
        steps,
        verify: verify_of,
        touched,
        mapped,
        expected,
        name,
    }
}

/// The plan's commands as the record shows them.
fn planned_checks(
    steps: &[Step],
    verify_of: &[bool],
    secrets: &redact::Secrets,
) -> Vec<PlannedCheck> {
    steps
        .iter()
        .zip(verify_of)
        .map(|(s, v)| {
            let compared = reads_rows(&s.parser) && !s.feeds.is_empty();
            PlannedCheck {
                step: (!s.id.is_empty()).then(|| s.id.clone()),
                command: super::gate_line(&s.cmd, secrets),
                tables: if compared {
                    s.feeds.clone()
                } else {
                    Vec::new()
                },
                weight: weight_name(s.weight).into(),
                compared,
                verify: *v,
            }
        })
        .collect()
}

/// The tables a dependent of this kind is kept in on its own device.
fn tables_of_kind(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Neighbor => &["neighbor"],
        Kind::Adjacency => &["routing_neighbor"],
        Kind::Route => &["route"],
        Kind::Bundle => &["lag"],
        Kind::FhrpPeer => &["fhrp"],
        Kind::TrunkPeer => &["trunk", "stp"],
        Kind::Binding => &["fw_binding", "acl"],
        Kind::VrfMember => &["vrf", "ip_address"],
    }
}

/// The plan for a device the change reaches, read before and after in a
/// login of its own: the tables its dependents are kept in and those every
/// change can disturb, filled by its platform's catalog as the run found
/// the device. Nothing it moves is a fact of an object the change touches
/// there: what it is expected to move is what the impact over the run
/// expects, `expected`.
pub(crate) fn plan_neighbour(
    platform: Platform,
    device: &RunDevice,
    source: &Source,
    kinds: &[Kind],
    expected: Expected,
    secrets: &redact::Secrets,
) -> Planned {
    let mut tables: BTreeSet<&str> = kinds
        .iter()
        .flat_map(|k| tables_of_kind(*k).iter().copied())
        .collect();
    tables.extend(DEFAULT_TABLES);
    tables.retain(|t| !CHURNING.contains(t));
    let (steps, left_out) = choose(
        verify::catalog_of(platform),
        Some(device),
        Some(source),
        &tables,
    );
    let verify_of = vec![false; steps.len()];
    let plan = CheckPlan {
        steps: planned_checks(&steps, &verify_of, secrets),
        tables: tables.iter().map(|t| t.to_string()).collect(),
        gates: Gates::Run {
            run: source.id.clone(),
            finished_ms: source.finished_ms,
        },
        objects: Vec::new(),
        unmapped: Vec::new(),
        left_out,
        note: String::new(),
        neighbours: Vec::new(),
    };
    Planned {
        plan,
        steps,
        verify: verify_of,
        touched: Vec::new(),
        mapped: Vec::new(),
        expected,
        name: device.name.clone(),
    }
}

/// Reads every planned command on a device the change reaches, in order,
/// each held to the read-only allowlist right before it is sent: one that
/// does not pass is never sent.
pub(crate) async fn read_neighbour(
    cli: &mut Cli<'_, '_>,
    planned: &Planned,
    platform: Platform,
    under_timer: bool,
    options: &RunOptions,
    secrets: &redact::Secrets,
) -> Vec<Read> {
    let catalog = verify::catalog_of(platform);
    let mut out = Vec::new();
    for step in &planned.steps {
        let verdict = corelens_catalog::allowlist::verdict(&step.cmd);
        if !verdict.is_ok() {
            out.push(read_reply(
                step,
                Err(format!(
                    "not a read-only command ({}), so it was not sent",
                    verdict.reason()
                )),
                super::now_ms(),
                catalog,
                options,
                secrets,
            ));
            continue;
        }
        let limit = within_allowance(
            step,
            Duration::from_secs(u64::from(step.timeout.max(30))),
            under_timer,
        );
        let reply = cli.run_within(&step.cmd, limit).await;
        out.push(read_reply(
            step,
            reply,
            super::now_ms(),
            catalog,
            options,
            secrets,
        ));
    }
    let _ = cli.take();
    out
}

/// The time a check is given. Under the device's confirm timer it is no
/// more than the allowance the timer was sized with for its weight, so
/// that what runs under the timer never outlasts what it was sized for and
/// eats into the time left to decide; a reply slower than that is not
/// waited for, and the check is not compared. Before the push, where no
/// timer runs, the command's own limit.
fn within_allowance(step: &Step, limit: Duration, under_timer: bool) -> Duration {
    if !under_timer {
        return limit;
    }
    let allowance = if step.weight == Weight::Heavy {
        super::safety::HEAVY_MS
    } else {
        super::safety::LIGHT_MS
    };
    limit.min(Duration::from_millis(u64::try_from(allowance).unwrap_or(0)))
}

/// One reading per planned command, none of them taken, each saying why.
pub(crate) fn not_read(planned: &Planned, why: &str, secrets: &redact::Secrets) -> Vec<Read> {
    let catalog = None;
    planned
        .steps
        .iter()
        .map(|s| {
            read_reply(
                s,
                Err(why.to_string()),
                super::now_ms(),
                catalog,
                &RunOptions::default(),
                secrets,
            )
        })
        .collect()
}

/// A device's checks and those of the devices its change reaches, judged
/// together: clean only when every row of every device is.
pub(crate) fn combine(mut target: Checks, others: Vec<Checks>) -> Checks {
    for o in others {
        target.rows.extend(o.rows);
    }
    target.regressions = target.rows.iter().map(CheckRow::regressions).sum();
    target.not_compared = target
        .rows
        .iter()
        .filter(|r| r.compared != Compared::Facts)
        .count();
    target.verdict = if target.regressions > 0 {
        Verdict::Regressed
    } else if target.not_compared > 0 || target.rows.is_empty() {
        Verdict::Incomplete
    } else {
        Verdict::Clean
    };
    target
}

/// The catalog's commands that fill `tables`, gated by what the run found
/// on the device (only those gated `always` where it found nothing), and
/// those left out and why.
fn choose(
    catalog: Option<&Catalog>,
    in_run: Option<&RunDevice>,
    source: Option<&Source>,
    tables: &BTreeSet<&str>,
) -> (Vec<Step>, Vec<LeftOut>) {
    let mut steps: Vec<Step> = Vec::new();
    let mut left_out = Vec::new();
    let Some(catalog) = catalog else {
        return (steps, left_out);
    };
    let facts = match in_run {
        Some(d) => {
            let mut f = Facts::with_caps(d.caps.iter().cloned());
            f.role = d.role.clone();
            f.contexts = d.contexts.clone();
            f
        }
        None => Facts::default(),
    };
    let wanted = |s: &Step| s.feeds.iter().any(|f| tables.contains(f.as_str()));
    let mut chosen: Vec<Step> = Vec::new();
    for s in corelens_catalog::plan(catalog, &facts)
        .steps
        .into_iter()
        .filter(wanted)
    {
        if in_run.is_none() && s.gate.trim() != "always" {
            continue;
        }
        if COUNTS.contains(&s.id.as_str()) {
            left_out.push(LeftOut {
                command: s.cmd.clone(),
                why: "it counts the table's rows rather than listing them".into(),
            });
            continue;
        }
        if !reads_rows(&s.parser) {
            left_out.push(LeftOut {
                command: s.cmd.clone(),
                why: "no template reads its reply, so it could only be compared as text".into(),
            });
            continue;
        }
        if let Some(d) = in_run {
            if d.refused.contains(&s.id) {
                left_out.push(LeftOut {
                    command: s.cmd.clone(),
                    why: format!(
                        "the device did not answer it in collection run {}",
                        s_id(source)
                    ),
                });
                continue;
            }
        }
        chosen.push(s);
    }
    // A heavy command is read only for a table no light one fills.
    let light: BTreeSet<&str> = chosen
        .iter()
        .filter(|s| s.weight == Weight::Light)
        .flat_map(|s| s.feeds.iter().map(String::as_str))
        .filter(|f| tables.contains(f))
        .collect();
    for s in chosen.iter() {
        let needed = s.weight == Weight::Light
            || s.feeds
                .iter()
                .any(|f| tables.contains(f.as_str()) && !light.contains(f.as_str()));
        if needed {
            steps.push(s.clone());
        } else {
            left_out.push(LeftOut {
                command: s.cmd.clone(),
                why: "heavy, and its tables are read by a lighter command".into(),
            });
        }
    }
    (steps, left_out)
}

fn s_id(source: Option<&Source>) -> String {
    source.map(|s| s.id.clone()).unwrap_or_default()
}

/// What a touched object moves on its own device that no run is needed to
/// say: any fact named by a port that goes down, the spanning tree and the
/// trunks of a VLAN, the routes of a routing process or a VRF.
fn own_classes(t: &Touched) -> Expected {
    let mut e = Expected::default();
    let device: BTreeSet<String> = [t.device.clone()].into();
    match &t.object {
        Object::Interface { name } | Object::Lag { name } => e.class(Class::Port {
            device: t.device.clone(),
            port: name.clone(),
        }),
        Object::InterfaceRange { names } => {
            for n in names {
                e.class(Class::Port {
                    device: t.device.clone(),
                    port: n.clone(),
                });
            }
        }
        Object::Vlan { vlan } | Object::TrunkVlan { vlan, .. } => {
            e.class(Class::SpanningTree {
                vlan: *vlan,
                devices: device.clone(),
            });
            e.class(Class::TrunkVlans {
                vlans: [*vlan].into(),
                devices: device,
            });
        }
        Object::RoutingProcess { .. } => e.class(Class::RoutesReconverge {
            vrf: String::new(),
            devices: device,
        }),
        Object::Vrf { name } => e.class(Class::RoutesReconverge {
            vrf: name.clone(),
            devices: device,
        }),
        Object::Route { .. }
        | Object::Acl { .. }
        | Object::Policy { .. }
        | Object::NatRule { .. }
        | Object::FhrpGroup { .. } => {}
    }
    e
}

/// The column that names the port a row is about, per table.
const PORT_COLUMN: &[(&str, &str)] = &[
    ("interface", "name"),
    ("ip_address", "interface"),
    ("neighbor", "local_if"),
    ("routing_neighbor", "local_if"),
    ("stp", "interface"),
    ("trunk", "interface"),
    ("fhrp", "interface"),
    ("route", "interface"),
    ("fw_binding", "interface"),
    ("lag", "name"),
];

fn same_port(a: &str, b: &str) -> bool {
    !a.trim().is_empty() && port_key(a) == port_key(b)
}

/// Whether `row` of `table` is a fact of the object `t` touches: the row of
/// the port itself, a row its command read about the routing process, the
/// object's own entry.
fn names_object(t: &Touched, table: &str, row: &Row) -> bool {
    let port = PORT_COLUMN
        .iter()
        .find(|(tb, _)| *tb == table)
        .and_then(|(_, c)| row.get(c));
    let col = |c: &str| row.get(c).unwrap_or("");
    match &t.object {
        Object::Interface { name } | Object::Lag { name } => {
            port.is_some_and(|p| same_port(p, name))
                || (table == "lag"
                    && row
                        .columns
                        .values()
                        .any(|v| v.split([',', ' ']).any(|m| same_port(m, name))))
        }
        Object::InterfaceRange { names } => {
            port.is_some_and(|p| names.iter().any(|n| same_port(p, n)))
        }
        Object::TrunkVlan { interface, vlan } => {
            (table == "trunk" && port.is_some_and(|p| same_port(p, interface)))
                || (table == "vlan" && col("vlan_id") == vlan.to_string())
        }
        Object::Vlan { vlan } => {
            (table == "vlan" && col("vlan_id") == vlan.to_string())
                || (table == "interface"
                    && port.is_some_and(|p| {
                        p.eq_ignore_ascii_case(&format!("vlan{vlan}"))
                            || same_port(p, &format!("Vlan{vlan}"))
                    }))
        }
        Object::Route { vrf, prefix, mask } => {
            (table == "route" || table == "fib")
                && col("vrf") == vrf
                && col("prefix") == prefix
                && col("mask") == mask.to_string()
        }
        Object::RoutingProcess { proto, .. } => {
            (table == "routing_neighbor" && col("proto").eq_ignore_ascii_case(proto))
                || row
                    .command
                    .to_ascii_lowercase()
                    .contains(&proto.to_ascii_lowercase())
        }
        Object::Acl { name } => {
            (table == "acl" && col("name") == name)
                || (table == "fw_binding" && col("policy") == name)
        }
        Object::Policy { name } => {
            (table == "fw_policy" && col("name") == name)
                || (table == "fw_binding" && col("policy") == name)
        }
        Object::NatRule { seq } => table == "nat_rule" && col("seq") == seq,
        Object::FhrpGroup { interface, group } => {
            table == "fhrp"
                && col("group") == group
                && port.is_some_and(|p| same_port(p, interface))
        }
        Object::Vrf { name } => col("vrf") == name || (table == "vrf" && col("name") == name),
    }
}

/// Whether `f`, which moved on the planned device, is one the change was
/// expected to move.
fn is_expected(
    planned: &Planned,
    table: &str,
    before: &[Row],
    after: &[Row],
    f: &FactChange,
) -> bool {
    if planned.expected.covers(f) {
        return true;
    }
    let me = name_key(&planned.name);
    let own: Vec<&Touched> = planned
        .touched
        .iter()
        .filter(|t| name_key(&t.device) == me)
        .collect();
    before
        .iter()
        .chain(after)
        .filter(|r| fact_key(table, r) == f.key)
        .any(|r| own.iter().any(|t| names_object(t, table, r)))
}

/// One reading as taken, and its rows where it gave any.
#[derive(Debug, Clone)]
pub(crate) struct Read {
    pub reading: Reading,
    /// Rows per table the step fills, where the reply was read; `None`
    /// where it was not taken, refused or not read.
    rows: Option<Vec<(String, Row)>>,
    /// Read, but only as text.
    as_text: bool,
    /// The whole reply, kept where the step also feeds `raw_config`: its
    /// rows are only part of what it says.
    whole: Option<String>,
}

impl Read {
    /// Not taken in a form it can be compared in: refused, failed, not
    /// read, or not in the form its template reads. A command so read
    /// before a change can never be compared after it.
    pub(crate) fn not_captured(&self) -> bool {
        self.rows.is_none() && !self.as_text
    }
}

fn kept(text: &str) -> String {
    if text.len() <= KEPT_OUTPUT {
        return text.to_string();
    }
    let mut end = KEPT_OUTPUT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}\n… ({} more bytes not kept)",
        &text[..end],
        text.len() - end
    )
}

/// One reply, read the way a collection reads it.
pub(crate) fn read_reply(
    step: &Step,
    reply: Result<String, String>,
    ran_ms: i64,
    catalog: Option<&Catalog>,
    options: &RunOptions,
    secrets: &redact::Secrets,
) -> Read {
    let reading = |status: &str, output: &str, why: Option<String>| Reading {
        ran_ms,
        clock: "computed".into(),
        status: status.into(),
        output: kept(&super::gate(output, secrets)),
        why: why.map(|w| super::gate(&w, secrets)),
    };
    let raw = match reply {
        Ok(r) => r.replace("\r\n", "\n"),
        Err(e) => {
            return Read {
                reading: reading("failed", "", Some(e)),
                rows: None,
                as_text: false,
                whole: None,
            }
        }
    };
    if let Some(why) = platform::refused(&raw) {
        return Read {
            reading: reading("refused", &raw, Some(why)),
            rows: None,
            as_text: false,
            whole: None,
        };
    }
    let compared = reads_rows(&step.parser) && !step.feeds.is_empty();
    let Some(catalog) = catalog.filter(|_| compared) else {
        return Read {
            reading: reading("ok", &raw, None),
            rows: None,
            as_text: true,
            whole: None,
        };
    };
    let r = rows_from_reply(step, &raw, catalog, options);
    match r.outcome.status.as_str() {
        "ok" => {}
        "unsupported" => {
            return Read {
                reading: reading("refused", &raw, r.outcome.error),
                rows: None,
                as_text: false,
                whole: None,
            }
        }
        _ => {
            return Read {
                reading: reading(
                    "unreadable",
                    &raw,
                    r.outcome
                        .error
                        .or_else(|| Some("its reply could not be read".into())),
                ),
                rows: None,
                as_text: false,
                whole: None,
            }
        }
    }
    // A structured reply that is not the structure asked for (a CLI
    // answering in text) is not a reading of no rows.
    if (step.parser == "xml" && !raw.trim_start().starts_with('<'))
        || (step.parser == "json"
            && !raw.trim().is_empty()
            && serde_json::from_str::<serde_json::Value>(&raw).is_err())
    {
        return Read {
            reading: reading(
                "unreadable",
                &raw,
                Some(format!(
                    "the reply is not the {} asked for",
                    step.parser.to_ascii_uppercase()
                )),
            ),
            rows: None,
            as_text: false,
            whole: None,
        };
    }
    let rows = r
        .rows
        .into_iter()
        .map(|n| {
            (
                n.table.clone(),
                Row {
                    command: step.id.clone(),
                    columns: n.columns,
                    extra: n.extra,
                    at: None,
                },
            )
        })
        .collect();
    let whole = step
        .feeds
        .iter()
        .any(|f| f == "raw_config")
        .then(|| raw.clone());
    Read {
        reading: reading("ok", &raw, None),
        rows: Some(rows),
        as_text: false,
        whole,
    }
}

/// Reads every planned command on the device, in order. A verify command
/// is held to the platform's list again right before it is sent, and one
/// that does not pass is never sent.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn read(
    cli: &mut Cli<'_, '_>,
    planned: &Planned,
    family: Family,
    platform: Platform,
    aliases: &[String],
    under_timer: bool,
    options: &RunOptions,
    secrets: &redact::Secrets,
) -> Vec<Read> {
    let catalog = verify::catalog_of(platform);
    let mut out = Vec::new();
    for (i, step) in planned.steps.iter().enumerate() {
        let limit = if planned.verify[i] {
            match verify::vet(family, platform, &step.cmd, aliases) {
                // A probe's own limit is what the timer was sized with for it.
                Ok(rated) if under_timer && rated.rating == verify::Rating::Probe => {
                    rated.timeout.unwrap_or(Duration::from_millis(
                        u64::try_from(super::safety::PROBE_MS).unwrap_or(0),
                    ))
                }
                Ok(rated) => within_allowance(
                    step,
                    rated
                        .timeout
                        .unwrap_or(Duration::from_secs(u64::from(step.timeout.max(30)))),
                    under_timer,
                ),
                Err(why) => {
                    out.push(read_reply(
                        step,
                        Err(why),
                        super::now_ms(),
                        catalog,
                        options,
                        secrets,
                    ));
                    continue;
                }
            }
        } else {
            within_allowance(
                step,
                Duration::from_secs(u64::from(step.timeout.max(30))),
                under_timer,
            )
        };
        let reply = cli.run_within(&step.cmd, limit).await;
        out.push(read_reply(
            step,
            reply,
            super::now_ms(),
            catalog,
            options,
            secrets,
        ));
    }
    let _ = cli.take();
    out
}

/// Where no collection run says which of the plan's catalog commands the
/// device answers (no run, or one that did not reach it), each is asked
/// once in the proposal's own session. One the device refuses, or answers
/// in a form its template cannot read, could never be compared before and
/// after the push: it is left out of the plan now, saying why, so the
/// engineer sees it before approving rather than the change being held
/// for it after the push. A command that got no reply at all (a timeout,
/// a dropped session) is kept: that says nothing about the next reading.
/// The verify commands the proposal gave are never left out.
pub(crate) async fn leave_out_unanswered(
    cli: &mut Cli<'_, '_>,
    planned: &mut Planned,
    platform: Platform,
    options: &RunOptions,
    secrets: &redact::Secrets,
) {
    if matches!(planned.plan.gates, Gates::Run { .. }) {
        return;
    }
    let catalog = verify::catalog_of(platform);
    let mut unanswered: Vec<(usize, String)> = Vec::new();
    for (i, step) in planned.steps.iter().enumerate() {
        if planned.verify[i] {
            continue;
        }
        let limit = within_allowance(
            step,
            Duration::from_secs(u64::from(step.timeout.max(30))),
            false,
        );
        let reply = cli.run_within(&step.cmd, limit).await;
        let read = read_reply(step, reply, super::now_ms(), catalog, options, secrets);
        let why = read.reading.why.clone().unwrap_or_default();
        let why = why.trim().trim_end_matches('.');
        let said = if why.is_empty() {
            String::new()
        } else {
            format!(" ({why})")
        };
        match read.reading.status.as_str() {
            "refused" => unanswered.push((
                i,
                format!("the device did not take it when the change was proposed{said}, so it could not be compared before and after the push"),
            )),
            "unreadable" => unanswered.push((
                i,
                format!("its reply when the change was proposed could not be read into table rows{said}, so it could not be compared before and after the push"),
            )),
            _ => {}
        }
    }
    let _ = cli.take();
    for (i, why) in unanswered.into_iter().rev() {
        planned.drop_check(i, why);
    }
}

/// The two readings of every planned command, compared.
pub(crate) fn compare(
    planned: &Planned,
    device: &str,
    address: &str,
    before: &[Read],
    after: &[Read],
    secrets: &redact::Secrets,
) -> Checks {
    let mut rows = Vec::new();
    for (i, step) in planned.steps.iter().enumerate() {
        let (b, a) = (before.get(i), after.get(i));
        let command = planned
            .plan
            .steps
            .get(i)
            .map(|p| p.command.clone())
            .unwrap_or_else(|| super::gate_line(&step.cmd, secrets));
        let mut row = CheckRow {
            device: device.to_string(),
            address: address.to_string(),
            command,
            step: (!step.id.is_empty()).then(|| step.id.clone()),
            before: b.map(|r| r.reading.clone()),
            after: a.map(|r| r.reading.clone()),
            compared: Compared::NotCaptured,
            moved: Vec::new(),
        };
        match (b, a) {
            (Some(b), Some(a)) if b.as_text && a.as_text => row.compared = Compared::Text,
            (Some(Read { rows: Some(rb), .. }), Some(Read { rows: Some(ra), .. })) => {
                row.compared = Compared::Facts;
                for table in &step.feeds {
                    let of = |rows: &[(String, Row)]| {
                        rows.iter()
                            .filter(|(t, _)| t == table)
                            .map(|(_, r)| r.clone())
                            .collect::<Vec<Row>>()
                    };
                    let (before_rows, after_rows) = (of(rb), of(ra));
                    for f in fact_diff(&planned.name, table, &before_rows, &after_rows) {
                        let expected = is_expected(planned, table, &before_rows, &after_rows, &f);
                        row.moved.push(Moved {
                            device: f.device.clone(),
                            table: f.table.clone(),
                            key: super::gate_line(&f.key, secrets),
                            change: f.change.clone(),
                            columns: f
                                .columns
                                .iter()
                                .map(|c| ColumnMoved {
                                    column: c.column.clone(),
                                    before: super::gate_line(&c.before, secrets),
                                    after: super::gate_line(&c.after, secrets),
                                })
                                .collect(),
                            expected,
                        });
                    }
                }
                // Regressions first.
                row.moved.sort_by_key(|m| m.expected);
                // A verify command that is the whole configuration stands
                // for all of it, not only the rows read from it: changed
                // anywhere, it is for the engineer to compare.
                let whole = |r: Option<&Read>| {
                    r.and_then(|r| r.whole.as_deref())
                        .map(|w| w.lines().map(str::trim_end).collect::<Vec<_>>().join("\n"))
                };
                if planned.verify.get(i).copied().unwrap_or(false)
                    && step.feeds.iter().any(|f| f == "raw_config")
                    && (whole(b).is_none() || whole(b) != whole(a))
                {
                    row.compared = Compared::Text;
                }
            }
            _ => {}
        }
        rows.push(row);
    }
    let regressions = rows.iter().map(CheckRow::regressions).sum();
    let not_compared = rows
        .iter()
        .filter(|r| r.compared != Compared::Facts)
        .count();
    // With no check planned, nothing was compared: that is not a clean
    // verdict, however vacuously every planned check was.
    let verdict = if regressions > 0 {
        Verdict::Regressed
    } else if not_compared > 0 || rows.is_empty() {
        Verdict::Incomplete
    } else {
        Verdict::Clean
    };
    Checks {
        rows,
        regressions,
        not_compared,
        verdict,
    }
}

/// What the device's record says when its checks hold the change.
pub(crate) fn held_because(c: &Checks) -> String {
    let mut parts = Vec::new();
    if c.regressions > 0 {
        parts.push(format!(
            "{} fact(s) moved that this change was not expected to move",
            c.regressions
        ));
    }
    if c.not_compared > 0 {
        parts.push(format!(
            "{} planned check(s) could not be compared fact by fact",
            c.not_compared
        ));
    }
    if c.rows.is_empty() {
        parts.push(
            "no check could be planned for what this change touches, so nothing was compared"
                .into(),
        );
    }
    if parts.is_empty() {
        parts.push("the checks were not taken".into());
    }
    parts.join(", and ")
}

/// What keeping a held change keeps although its checks did not pass, one
/// line each: every fact that moved unexpected, then every planned check
/// that was not compared fact by fact. At most `limit` lines, the rest
/// counted in a last one.
pub(crate) fn kept_despite(c: &Checks, limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    for row in &c.rows {
        for m in row.moved.iter().filter(|m| !m.expected) {
            let columns: Vec<String> = m
                .columns
                .iter()
                .map(|col| format!("{} {} → {}", col.column, col.before, col.after))
                .collect();
            let what = if columns.is_empty() {
                m.change.clone()
            } else {
                format!("{} ({})", m.change, columns.join(", "))
            };
            out.push(format!(
                "regression in {} `{}`: {} {what}, seen by `{}`",
                m.table, m.key, m.device, row.command
            ));
        }
    }
    for row in c.rows.iter().filter(|r| r.compared != Compared::Facts) {
        let why = match row.compared {
            Compared::Text => "read as text, not compared fact by fact",
            _ => "not read both before and after",
        };
        out.push(format!("not compared: `{}`, {why}", row.command));
    }
    if out.len() > limit {
        let more = out.len() - limit;
        out.truncate(limit);
        out.push(format!("and {more} more"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secrets() -> redact::Secrets {
        redact::Secrets::new(Vec::new())
    }

    fn row(table: &str, cols: &[(&str, &str)]) -> (String, Row) {
        (
            table.to_string(),
            Row {
                command: "s".into(),
                columns: cols
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
                extra: Default::default(),
                at: None,
            },
        )
    }

    fn read_of(rows: Vec<(String, Row)>) -> Read {
        Read {
            reading: Reading {
                ran_ms: 1,
                clock: "computed".into(),
                status: "ok".into(),
                output: String::new(),
                why: None,
            },
            rows: Some(rows),
            as_text: false,
            whole: None,
        }
    }

    fn running() -> &'static str {
        "hostname SW1\ninterface GigabitEthernet1/0/1\n description uplink\ninterface GigabitEthernet1/0/24\n description spare\n"
    }

    #[test]
    fn with_no_run_only_commands_gated_always_are_planned_and_the_plan_says_so() {
        let p = plan(
            Platform::CiscoIos,
            "SW1",
            "192.0.2.10",
            running(),
            &["interface Gi1/0/24".into(), " shutdown".into()],
            &[],
            None,
            &secrets(),
        );
        assert_eq!(p.plan.gates, Gates::NoRun);
        let commands: Vec<&str> = p.plan.steps.iter().map(|s| s.command.as_str()).collect();
        assert!(
            commands.contains(&"show ip interface brief")
                && commands.contains(&"show cdp neighbors detail"),
            "{commands:?}"
        );
        assert!(
            !commands.contains(&"show interfaces status"),
            "gated on cap.switching: {commands:?}"
        );
        assert!(
            !commands.contains(&"show interfaces"),
            "heavy, and a lighter command reads interfaces: {commands:?}"
        );
        assert!(
            !commands
                .iter()
                .any(|c| c.contains("mac address-table") || c.contains("arp")),
            "{commands:?}"
        );
        assert!(p.plan.note.contains("no collection run"), "{}", p.plan.note);
        assert!(p.plan.steps.iter().all(|s| s.compared));
        assert_eq!(p.plan.objects, ["interface GigabitEthernet1/0/24"]);
    }

    #[test]
    fn nothing_mapped_compares_the_tables_every_change_can_disturb() {
        let p = plan(
            Platform::CiscoIos,
            "SW1",
            "192.0.2.10",
            running(),
            &["logging host 192.0.2.99".into()],
            &[],
            None,
            &secrets(),
        );
        assert_eq!(
            p.plan.tables,
            [
                "fhrp",
                "interface",
                "lag",
                "neighbor",
                "routing_neighbor",
                "stp"
            ]
        );
        assert_eq!(p.plan.unmapped, ["logging host 192.0.2.99"]);
        assert!(p.plan.note.contains("tables every change can disturb"));
    }

    #[test]
    fn a_verify_command_no_template_reads_is_planned_as_text_and_one_that_is_a_catalog_step_is_compared(
    ) {
        let p = plan(
            Platform::CiscoIos,
            "SW1",
            "192.0.2.10",
            running(),
            &["interface Gi1/0/24".into(), " shutdown".into()],
            &["show interfaces status".into(), "show clock".into()],
            None,
            &secrets(),
        );
        let status = p
            .plan
            .steps
            .iter()
            .find(|s| s.command == "show interfaces status")
            .unwrap();
        assert!(status.compared && status.verify, "{status:?}");
        let clock = p
            .plan
            .steps
            .iter()
            .find(|s| s.command == "show clock")
            .unwrap();
        assert!(
            !clock.compared && clock.verify && clock.step.is_none(),
            "{clock:?}"
        );
        assert!(p.plan.note.contains("held"));
    }

    #[test]
    fn only_facts_of_the_touched_port_are_expected() {
        let p = plan(
            Platform::CiscoIos,
            "SW1",
            "192.0.2.10",
            running(),
            &["interface Gi1/0/24".into(), " shutdown".into()],
            &[],
            None,
            &secrets(),
        );
        let i = p
            .steps
            .iter()
            .position(|s| s.cmd == "show ip interface brief")
            .unwrap();
        let mut before: Vec<Read> = p.steps.iter().map(|_| read_of(Vec::new())).collect();
        let mut after = before.clone();
        before[i] = read_of(vec![
            row(
                "interface",
                &[("name", "GigabitEthernet1/0/24"), ("status", "up")],
            ),
            row(
                "interface",
                &[("name", "GigabitEthernet1/0/1"), ("status", "up")],
            ),
        ]);
        after[i] = read_of(vec![
            row(
                "interface",
                &[
                    ("name", "GigabitEthernet1/0/24"),
                    ("status", "administratively down"),
                ],
            ),
            row(
                "interface",
                &[("name", "GigabitEthernet1/0/1"), ("status", "up")],
            ),
        ]);
        let clean = compare(&p, "SW1", "192.0.2.10", &before, &after, &secrets());
        assert_eq!(
            (clean.verdict, clean.regressions),
            (Verdict::Clean, 0),
            "{clean:#?}"
        );
        assert!(clean.rows[i].moved.iter().all(|m| m.expected) && clean.rows[i].moved.len() == 1);

        after[i] = read_of(vec![
            row(
                "interface",
                &[
                    ("name", "GigabitEthernet1/0/24"),
                    ("status", "administratively down"),
                ],
            ),
            row(
                "interface",
                &[("name", "GigabitEthernet1/0/1"), ("status", "down")],
            ),
        ]);
        let held = compare(&p, "SW1", "192.0.2.10", &before, &after, &secrets());
        assert_eq!((held.verdict, held.regressions), (Verdict::Regressed, 1));
        assert_eq!(
            held.rows[i].moved[0].key, "GigabitEthernet1/0/1",
            "regressions first"
        );
        assert!(held_because(&held).contains("1 fact(s) moved"));
    }

    #[test]
    fn a_command_not_read_both_times_or_read_as_text_holds() {
        let p = plan(
            Platform::CiscoIos,
            "SW1",
            "192.0.2.10",
            running(),
            &["interface Gi1/0/24".into(), " shutdown".into()],
            &["show clock".into()],
            None,
            &secrets(),
        );
        let catalog = verify::catalog_of(Platform::CiscoIos);
        let options = RunOptions::default();
        let before: Vec<Read> = p
            .steps
            .iter()
            .map(|s| {
                if s.parser == "none" {
                    read_reply(s, Ok("10:00".into()), 1, catalog, &options, &secrets())
                } else {
                    read_of(Vec::new())
                }
            })
            .collect();
        let mut after = before.clone();
        let c = compare(&p, "SW1", "192.0.2.10", &before, &after, &secrets());
        assert_eq!((c.verdict, c.not_compared), (Verdict::Incomplete, 1));
        assert_eq!(c.rows.last().unwrap().compared, Compared::Text);
        after[0] = read_reply(
            &p.steps[0],
            Ok("% Invalid input detected at '^' marker.".into()),
            2,
            catalog,
            &options,
            &secrets(),
        );
        let c = compare(&p, "SW1", "192.0.2.10", &before, &after, &secrets());
        assert_eq!(
            (
                c.rows[0].compared,
                c.rows[0].after.as_ref().unwrap().status.as_str()
            ),
            (Compared::NotCaptured, "refused")
        );
        assert_eq!(c.not_compared, 2);
    }

    /// `show config running` on PAN-OS is read for its objects and zones,
    /// but as a verify command it stands for the whole configuration: a
    /// change elsewhere in it is never "nothing moved".
    #[test]
    fn a_whole_configuration_given_to_verify_is_not_compared_on_its_objects_alone() {
        let config = |action: &str| {
            format!(
                "<config><devices><entry name=\"localhost.localdomain\"><vsys><entry name=\"vsys1\"><zone><entry name=\"trust\"><network><layer3><member>ethernet1/2</member></layer3></network></entry></zone><address><entry name=\"LAN\"><ip-netmask>10.0.0.0/16</ip-netmask></entry></address><rulebase><security><rules><entry name=\"r1\"><source><member>LAN</member></source><action>{action}</action></entry></rules></security></rulebase></entry></vsys></entry></devices></config>"
            )
        };
        let p = plan(
            Platform::PanOs,
            "FW1",
            "192.0.2.20",
            &config("allow"),
            &["set rulebase security rules r1 action deny".into()],
            &["show config running".into()],
            None,
            &secrets(),
        );
        let i = p
            .steps
            .iter()
            .position(|s| s.cmd == "show config running")
            .unwrap();
        assert!(p.verify[i]);
        let catalog = verify::catalog_of(Platform::PanOs);
        let options = RunOptions::default();
        let take = |text: &str| -> Vec<Read> {
            p.steps
                .iter()
                .enumerate()
                .map(|(j, s)| {
                    if j == i {
                        read_reply(s, Ok(text.to_string()), 1, catalog, &options, &secrets())
                    } else {
                        read_of(Vec::new())
                    }
                })
                .collect()
        };
        let (before, after) = (take(&config("allow")), take(&config("deny")));
        assert!(
            before[i]
                .rows
                .as_ref()
                .is_some_and(|r| r.iter().any(|(t, _)| t == "fw_object")),
            "{:?}",
            before[i]
        );
        let c = compare(&p, "FW1", "192.0.2.20", &before, &after, &secrets());
        assert_ne!(c.verdict, Verdict::Clean, "{c:#?}");
        assert_eq!(
            (c.rows[i].compared, c.verdict),
            (Compared::Text, Verdict::Incomplete),
            "{c:#?}"
        );
        // The same configuration both times: nothing moved, and it is so.
        let c = compare(
            &p,
            "FW1",
            "192.0.2.20",
            &before,
            &take(&config("allow")),
            &secrets(),
        );
        assert_eq!(c.rows[i].compared, Compared::Facts, "{c:#?}");
    }

    #[test]
    fn a_probe_is_rated_as_one_and_allowed_its_own_limit_inside_the_timer() {
        let ping = verify::vet(
            Family::CiscoIos,
            Platform::CiscoIos,
            "ping 192.0.2.1 repeat 5 timeout 2",
            &[],
        )
        .unwrap();
        let mut p = plan(
            Platform::CiscoIos,
            "SW1",
            "192.0.2.10",
            running(),
            &["interface Gi1/0/24".into(), " shutdown".into()],
            std::slice::from_ref(&ping.command),
            None,
            &secrets(),
        );
        let allowed = p.rate(std::slice::from_ref(&ping));
        assert_eq!(allowed.len(), p.plan.steps.len());
        let i = p
            .plan
            .steps
            .iter()
            .position(|s| s.command == ping.command)
            .unwrap();
        assert_eq!(p.plan.steps[i].weight, "probe");
        assert_eq!(
            allowed[i], 20_000,
            "five probes of two seconds and the slack"
        );
        assert!(
            p.plan
                .steps
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .all(|(j, s)| s.weight == "light"
                    && allowed[j] == crate::mcp::changes::safety::LIGHT_MS),
            "{:?}",
            p.plan.steps
        );
        // Left out, it is named, and the plan's steps and what is sent stay
        // in step.
        let n = p.steps.len();
        p.drop_check(i, "it would not fit".into());
        assert_eq!((p.steps.len(), p.plan.steps.len()), (n - 1, n - 1));
        assert!(p
            .plan
            .left_out
            .iter()
            .any(|l| l.command == ping.command && l.why == "it would not fit"));
    }

    #[test]
    fn a_structured_command_answered_in_text_is_not_read_as_no_rows() {
        let catalog = verify::catalog_of(Platform::Junos).unwrap();
        let step = corelens_catalog::plan(catalog, &Facts::default())
            .steps
            .into_iter()
            .find(|s| s.parser == "xml" && s.feeds.iter().any(|f| f == "interface"))
            .unwrap();
        let r = read_reply(
            &step,
            Ok("Interface   Admin Link\nge-0/0/0   up    up\n".into()),
            1,
            Some(catalog),
            &RunOptions::default(),
            &secrets(),
        );
        assert_eq!(r.reading.status, "unreadable");
        assert!(r.rows.is_none());
    }
}
