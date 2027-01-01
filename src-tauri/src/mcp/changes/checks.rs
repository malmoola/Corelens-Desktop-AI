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
use corelens_collect::reply::{reads_rows, rows_from_reply, step_of};
use corelens_collect::run::RunOptions;
use corelens_diagnose::report::counted;
use corelens_discover::dialect::Family;
use corelens_impact::{Class, Expected, Impact, Kind, Object, Touched};
use corelens_topology::diff::{fact_diff, fact_key, FactChange};
use corelens_topology::identity::name_key;
use corelens_topology::ifname::key as port_key;
use corelens_topology::Row;
use serde::{Deserialize, Serialize};

use super::diff;
use super::impact_source::{RunDevice, Source};
use super::objects::{self, Mapped};
use super::platform::{self, Cli, Platform};
use super::ssh_server::{self, SshServer};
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
        Object::ManagementPlane => &[],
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
    /// The port it is dialled on, where that is not 22.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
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
    /// The port it was read on. A record from before it was kept is of a
    /// device dialled on 22.
    #[serde(default = "super::model::usual_port")]
    pub port: u16,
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
    /// The platform the plan was made for.
    pub platform: Platform,
    /// The change's own lines, as proposed: what a verify read of the
    /// running configuration is judged against line by line. Empty on a
    /// device the change only reaches.
    pub pushed: Vec<String>,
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
        platform,
        pushed: commands.to_vec(),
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
        platform,
        pushed: Vec::new(),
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
                        "the device did not answer it in the collection run that finished {}",
                        super::super::audit::when(source.map_or(0, |s| s.finished_ms))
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
        | Object::FhrpGroup { .. }
        | Object::ManagementPlane => {}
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
        // No table a check compares holds the device's SSH server or keys.
        Object::ManagementPlane => false,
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
        // A catalog's read is filled with names a collection run read from
        // devices, so it is held to the list as it will be typed.
        let verdict = corelens_catalog::allowlist::verdict(&step.cmd);
        let typed = crate::mcp::show::not_text(&step.cmd);
        if !step.id.is_empty() && (!verdict.is_ok() || typed.is_some()) {
            out.push(read_reply(
                step,
                Err("not a read-only command as it was filled in, so it was not sent".into()),
                super::now_ms(),
                catalog,
                options,
                secrets,
            ));
            continue;
        }
        // A verify command the proposal wrote itself, and not a catalog
        // step's, carries filters written by whoever proposed it.
        let reply = if planned.verify[i] && step.id.is_empty() {
            filtered_here(cli, &step.cmd, family, limit, secrets).await
        } else {
            cli.run_within(&step.cmd, limit).await
        };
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

/// A verify command sent without its output filters (`| include`,
/// `| section`, `| count` and the rest), which are applied here to the
/// reply once its passwords, keys and communities are masked
/// ([`crate::mcp::filter`]). Which lines come back can then not confirm a
/// guess at a secret written into the filter, and nothing unmasked of the
/// lines it kept reaches the record. A reply the device refused is given
/// back whole, since the refusal is read from it.
async fn filtered_here(
    cli: &mut Cli<'_, '_>,
    command: &str,
    family: Family,
    limit: Duration,
    secrets: &redact::Secrets,
) -> Result<String, String> {
    let split = crate::mcp::filter::split(command, Some(family))?;
    let reply = cli.run_within(&split.sent, limit).await?;
    let Some(local) = &split.local else {
        return Ok(reply);
    };
    Ok(filter_reply(&reply, local, secrets))
}

/// A reply with `local`'s filters applied once its secrets are masked, or
/// the whole reply where the device refused the command. A refusal is the
/// device's first answer: the first lines of the reply, past the `^` that
/// points at a word, and before anything that begins a configuration. A
/// banner or a description further on that reads like one is the
/// configuration's own text; what the filters keep of it is read for a
/// refusal afterwards, as an unfiltered reply is.
fn filter_reply(
    reply: &str,
    local: &crate::mcp::filter::Local,
    secrets: &redact::Secrets,
) -> String {
    let reply = reply.replace("\r\n", "\n");
    let first: Vec<&str> = reply
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.trim().chars().all(|c| c == '^'))
        .take(3)
        .take_while(|l| {
            let t = l.trim_start();
            !(t.starts_with('!')
                || t.starts_with("Building configuration")
                || t.starts_with("Current configuration"))
        })
        .collect();
    if platform::refused(&first.join("\n")).is_some() {
        return reply;
    }
    local
        .apply(redact::gate_keeping_lines(&reply, secrets))
        .join("\n")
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
    (address, port): (&str, u16),
    before: &[Read],
    after: &[Read],
    secrets: &redact::Secrets,
) -> Checks {
    // What `show ip ssh` read after the change, where the plan reads it: a
    // line the running configuration does not print may be confirmed by it.
    let ssh_after = ssh_read_after(planned, after);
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
            port,
            command,
            step: (!step.id.is_empty()).then(|| step.id.clone()),
            before: b.map(|r| r.reading.clone()),
            after: a.map(|r| r.reading.clone()),
            compared: Compared::NotCaptured,
            moved: Vec::new(),
        };
        match (b, a) {
            (Some(b), Some(a)) if b.as_text && a.as_text => {
                match judged(
                    planned,
                    &step.cmd,
                    &b.reading,
                    &a.reading,
                    ssh_after.as_ref(),
                    secrets,
                ) {
                    Some(mut moved) => {
                        moved.sort_by_key(|m| m.expected);
                        row.moved = moved;
                        row.compared = Compared::Facts;
                    }
                    None => row.compared = Compared::Text,
                }
            }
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

/// `show ip ssh` as the plan read it after the change, on IOS, where it
/// did and its reply reads as one.
pub(crate) fn ssh_read_after(planned: &Planned, after: &[Read]) -> Option<SshServer> {
    if planned.platform != Platform::CiscoIos {
        return None;
    }
    planned
        .steps
        .iter()
        .zip(after)
        .find(|(s, a)| spelled(&s.cmd) == "show ip ssh" && a.reading.status == "ok")
        .and_then(|(_, a)| ssh_server::read(&a.reading.output))
}

/// The pattern of a read of the running configuration filtered to the
/// lines that match it (`show running-config | include <pattern>`, `show
/// run | i <pattern>`), read as the filter applied to the reply reads it
/// ([`crate::mcp::filter`]); `None` for any other command or a pattern
/// that does not read as one.
fn include_pattern(platform: Platform, command: &str) -> Option<regex::Regex> {
    let split = crate::mcp::filter::split(command, Some(platform.family())).ok()?;
    if !matches!(
        spelled(&split.sent).as_str(),
        "show running-config" | "show run" | "show running"
    ) {
        return None;
    }
    split.local?.only_include().cloned()
}

/// Whether the output of a filtered running configuration can be judged
/// line by line: kept whole (not cut, not withheld, no line held back), and
/// every line at the top level, where a setting is known by its key alone.
/// A line inside a block belongs to whichever block holds it, which the
/// filtered read does not show.
fn judged_whole(output: &str) -> bool {
    output != redact::WITHHELD
        && !output.contains(" more bytes not kept)")
        && !output
            .lines()
            .any(|l| l.starts_with([' ', '\t']) || redact::MARKS.iter().any(|m| l.trim() == *m))
}

/// The lines of a change that are typed at the top level for certain:
/// those before any line that opens a block, the block openers themselves,
/// and those after an `exit` or `end` that closes it. An indented line, and
/// one after an opener that nothing closed, may be inside the block.
fn top_level_lines(pushed: &[String]) -> Vec<&str> {
    let mut out = Vec::new();
    let mut in_block = false;
    for l in diff::configuration_lines(pushed) {
        let t = l.trim();
        if l.starts_with([' ', '\t']) {
            continue;
        }
        if diff::opens_block(l) {
            in_block = true;
            out.push(t);
        } else if t.eq_ignore_ascii_case("exit") || t.eq_ignore_ascii_case("end") {
            in_block = false;
        } else if !in_block {
            out.push(t);
        }
    }
    out
}

/// A verify read no template reads, judged here where Corelens knows what
/// it should say after the change: the running configuration filtered to
/// a pattern, line by line, and IOS's `show ip ssh`, field by field. Each
/// line or field that moved is a fact, expected only where the change's
/// own lines account for it; a line of the change the read should show and
/// does not is one too. `None` where the read is not one of these, or a
/// reply does not read as one: it is then the engineer's to compare.
fn judged(
    planned: &Planned,
    command: &str,
    before: &Reading,
    after: &Reading,
    ssh_after: Option<&SshServer>,
    secrets: &redact::Secrets,
) -> Option<Vec<Moved>> {
    if planned.pushed.is_empty() || !planned.platform.cisco_like() {
        return None;
    }
    if before.status != "ok" || after.status != "ok" {
        return None;
    }
    let (before, after) = (before.output.as_str(), after.output.as_str());
    let fact =
        |key: &str, change: &str, columns: Vec<ColumnMoved>, expected: bool, table: &str| Moved {
            device: planned.name.clone(),
            table: table.into(),
            key: super::gate_line(key, secrets),
            change: change.into(),
            columns,
            expected,
        };
    if planned.platform == Platform::CiscoIos && spelled(command) == "show ip ssh" {
        let (b, a) = (ssh_server::read(before)?, ssh_server::read(after)?);
        let mut out = Vec::new();
        for field in ssh_server::FIELDS {
            let (bv, av) = (b.get(field), a.get(field));
            if bv == av {
                continue;
            }
            let change = match (bv, av) {
                (None, Some(_)) => "new",
                (Some(_), None) => "lost",
                _ => "changed",
            };
            let columns = vec![ColumnMoved {
                column: field.into(),
                before: super::gate_line(bv.unwrap_or(""), secrets),
                after: super::gate_line(av.unwrap_or(""), secrets),
            }];
            out.push(fact(
                field,
                change,
                columns,
                ssh_server::expected(field, av, &planned.pushed),
                "ssh_server",
            ));
        }
        // A line whose value the reply shows, read the same before and
        // after but not as the line set it.
        for line in &planned.pushed {
            if ssh_server::confirms(&a, line) == Some(false) {
                let fields: Vec<&str> = ssh_server::wanted(line)
                    .into_iter()
                    .filter(|(_, v)| v.is_some())
                    .map(|(f, _)| f)
                    .collect();
                if out.iter().any(|m| fields.contains(&m.key.as_str())) {
                    continue;
                }
                let columns = fields
                    .iter()
                    .map(|f| ColumnMoved {
                        column: f.to_string(),
                        before: super::gate_line(b.get(f).unwrap_or(""), secrets),
                        after: super::gate_line(a.get(f).unwrap_or(""), secrets),
                    })
                    .collect();
                out.push(fact(line.trim(), "absent", columns, false, "ssh_server"));
            }
        }
        return Some(out);
    }
    let re = include_pattern(planned.platform, command)?;
    if !judged_whole(before) || !judged_whole(after) {
        return None;
    }
    let squash = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let lines_of =
        |t: &str| -> Vec<String> { t.lines().map(squash).filter(|l| !l.is_empty()).collect() };
    let (b, a) = (lines_of(before), lines_of(after));
    let has = |set: &[String], l: &str| set.iter().any(|x| x.eq_ignore_ascii_case(l));
    // Only the change's lines typed at the top level account for what a
    // read of top-level lines shows. A line typed after one that opens a
    // block may be in that block, which no top-level line is: it is not
    // looked for, and accounts for nothing.
    let pushed: Vec<String> = top_level_lines(&planned.pushed)
        .into_iter()
        .map(squash)
        .collect();
    let mut out = Vec::new();
    // Each line of the change the filter shows is there after it, or is a
    // setting IOS does not print that another read confirms.
    for p in pushed
        .iter()
        .filter(|p| !p.starts_with("no ") && re.is_match(p))
    {
        if has(&a, p) {
            continue;
        }
        match ssh_after.filter(|s| ssh_server::confirms(s, p) == Some(true)) {
            Some(s) => {
                let columns = ssh_server::wanted(p)
                    .into_iter()
                    .filter(|(_, v)| v.is_some())
                    .map(|(f, _)| ColumnMoved {
                        column: format!("show ip ssh: {f}"),
                        before: String::new(),
                        after: super::gate_line(s.get(f).unwrap_or(""), secrets),
                    })
                    .collect();
                out.push(fact(p, "unprinted", columns, true, "running_config"));
            }
            None => out.push(fact(p, "absent", Vec::new(), false, "running_config")),
        }
    }
    // Nothing else the filter shows moved, but what the change's lines add
    // or replace.
    let mut left = b.clone();
    for l in &a {
        if let Some(i) = left.iter().position(|x| x == l) {
            left.remove(i);
        } else {
            out.push(fact(
                l,
                "new",
                Vec::new(),
                has(&pushed, l),
                "running_config",
            ));
        }
    }
    let mut gone = a.clone();
    for l in &b {
        if let Some(i) = gone.iter().position(|x| x == l) {
            gone.remove(i);
        } else {
            let replaced = pushed.iter().any(|p| diff::replaced_by(l, p));
            out.push(fact(l, "lost", Vec::new(), replaced, "running_config"));
        }
    }
    Some(out)
}

/// Whether the checks hold the change only because some reads are the
/// engineer's to compare (no template reads them): every other planned
/// check was compared and nothing regressed. The change is held all the
/// same; only what the record says of it differs.
pub(crate) fn held_for_comparison(c: &Checks) -> bool {
    c.regressions == 0
        && !c.rows.is_empty()
        && c.rows.iter().any(|r| r.compared == Compared::Text)
        && c.rows
            .iter()
            .all(|r| matches!(r.compared, Compared::Facts | Compared::Text))
}

/// What the device's record says when its checks hold the change.
pub(crate) fn held_because(c: &Checks) -> String {
    if held_for_comparison(c) {
        let n = c
            .rows
            .iter()
            .filter(|r| r.compared == Compared::Text)
            .count();
        return format!(
            "{} read for you to compare, since no template reads them, and Corelens confirms a change only once every check has been compared; every other check was compared and nothing moved that should not have",
            counted(n, "planned check is", "planned checks are")
        );
    }
    let mut parts = Vec::new();
    if c.regressions > 0 {
        parts.push(format!(
            "{} moved that this change was not expected to move",
            counted(c.regressions, "fact", "facts")
        ));
    }
    if c.not_compared > 0 {
        parts.push(format!(
            "{} could not be compared fact by fact",
            counted(c.not_compared, "planned check", "planned checks")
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
        let clean = compare(&p, "SW1", ("192.0.2.10", 22), &before, &after, &secrets());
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
        let held = compare(&p, "SW1", ("192.0.2.10", 22), &before, &after, &secrets());
        assert_eq!((held.verdict, held.regressions), (Verdict::Regressed, 1));
        assert_eq!(
            held.rows[i].moved[0].key, "GigabitEthernet1/0/1",
            "regressions first"
        );
        assert!(held_because(&held).contains("1 fact moved that"));
    }

    fn ssh_hardening() -> Vec<String> {
        [
            "ip ssh rsa keypair-name LAB-SSH-KEY",
            "ip ssh version 2",
            "ip ssh dh min size 2048",
            "ip ssh server algorithm encryption aes256-ctr aes192-ctr aes128-ctr",
            "ip ssh server algorithm mac hmac-sha1",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    // Reconstructed from the `show ip ssh` examples of Cisco's Secure Shell
    // configuration guide for IOS 15; not a device's capture.
    const SSH_BEFORE: &str = "SSH Enabled - version 2.0\nAuthentication methods:publickey,keyboard-interactive,password\nAuthentication Publickey Algorithms:x509v3-ssh-rsa,ssh-rsa\nHostkey Algorithms:x509v3-ssh-rsa,ssh-rsa\nEncryption Algorithms:aes128-ctr,aes192-ctr,aes256-ctr,aes128-cbc,3des-cbc\nMAC Algorithms:hmac-sha1,hmac-sha1-96\nKEX Algorithms:diffie-hellman-group-exchange-sha1,diffie-hellman-group14-sha1\nAuthentication timeout: 60 secs; Authentication retries: 3\nMinimum expected Diffie Hellman key size : 2048 bits\nIOS Keys in SECSH format(ssh-rsa, base64 encoded): ACCESS-SW1.example.test\nModulus Size : 1024 bits\nssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAAAgQFIXTUREFIXTUREoldkeyoldkeyoldkey1\n";
    const SSH_AFTER: &str = "SSH Enabled - version 2.0\nAuthentication methods:publickey,keyboard-interactive,password\nAuthentication Publickey Algorithms:x509v3-ssh-rsa,ssh-rsa\nHostkey Algorithms:x509v3-ssh-rsa,ssh-rsa\nEncryption Algorithms:aes256-ctr,aes192-ctr,aes128-ctr\nMAC Algorithms:hmac-sha1\nKEX Algorithms:diffie-hellman-group-exchange-sha1,diffie-hellman-group14-sha1\nAuthentication timeout: 60 secs; Authentication retries: 3\nMinimum expected Diffie Hellman key size : 2048 bits\nIOS Keys in SECSH format(ssh-rsa, base64 encoded): LAB-SSH-KEY\nModulus Size : 2048 bits\nssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQFIXTUREFIXTUREnewkeynewkeynewkey2\n";
    const INCLUDE_BEFORE: &str = "ip ssh time-out 60\nip ssh version 2\n";
    const INCLUDE_AFTER: &str = "ip ssh time-out 60\nip ssh rsa keypair-name LAB-SSH-KEY\nip ssh version 2\nip ssh server algorithm mac hmac-sha1\nip ssh server algorithm encryption aes256-ctr aes192-ctr aes128-ctr\n";

    /// The two verify reads of an SSH hardening, each before and after:
    /// the plan's own commands read as nothing moved.
    fn ssh_reads(p: &Planned, include_after: &str, ssh_after: &str) -> (Vec<Read>, Vec<Read>) {
        let catalog = verify::catalog_of(Platform::CiscoIos);
        let options = RunOptions::default();
        let reading = |s: &Step, at: i64, include: &str, ssh: &str| {
            if spelled(&s.cmd) == "show ip ssh" {
                read_reply(s, Ok(ssh.into()), at, catalog, &options, &secrets())
            } else if s.cmd.contains("include") {
                read_reply(s, Ok(include.into()), at, catalog, &options, &secrets())
            } else {
                read_of(Vec::new())
            }
        };
        let before = p
            .steps
            .iter()
            .map(|s| reading(s, 1, INCLUDE_BEFORE, SSH_BEFORE))
            .collect();
        let after = p
            .steps
            .iter()
            .map(|s| reading(s, 2, include_after, ssh_after))
            .collect();
        (before, after)
    }

    // An SSH hardening whose verify reads are `show ip ssh` and the
    // running configuration's `ip ssh` lines was held because neither had
    // a template: both are judged here, line by line and field by field,
    // and the line IOS does not print at its default is confirmed by
    // `show ip ssh`.
    #[test]
    fn an_ssh_hardening_s_own_reads_are_judged_line_by_line_and_field_by_field() {
        let p = plan(
            Platform::CiscoIos,
            "ACCESS-SW1",
            "192.0.2.10",
            "hostname ACCESS-SW1\nip ssh time-out 60\nip ssh version 2\n",
            &ssh_hardening(),
            &[
                "show ip ssh".into(),
                "show running-config | include ^ip ssh".into(),
            ],
            None,
            &secrets(),
        );
        let (before, after) = ssh_reads(&p, INCLUDE_AFTER, SSH_AFTER);
        let c = compare(
            &p,
            "ACCESS-SW1",
            ("192.0.2.10", 22),
            &before,
            &after,
            &secrets(),
        );
        assert_eq!(c.verdict, Verdict::Clean, "{c:#?}");
        let ssh = c.rows.iter().find(|r| r.command == "show ip ssh").unwrap();
        assert_eq!(ssh.compared, Compared::Facts);
        assert!(ssh.moved.iter().all(|m| m.expected), "{ssh:#?}");
        assert!(ssh.moved.iter().any(|m| m.key == "encryption algorithms"));
        let inc = c
            .rows
            .iter()
            .find(|r| r.command.contains("include"))
            .unwrap();
        assert_eq!(inc.compared, Compared::Facts);
        assert!(
            inc.moved
                .iter()
                .any(|m| m.key == "ip ssh dh min size 2048" && m.expected),
            "{inc:#?}"
        );

        // A pushed line missing and confirmed by nothing, and a line nobody
        // typed that went: each is a regression.
        let wrong_after = INCLUDE_AFTER.replace("ip ssh time-out 60\n", "");
        let ssh_wrong = SSH_AFTER.replace("key size : 2048", "key size : 1024");
        let (before, after) = ssh_reads(&p, &wrong_after, &ssh_wrong);
        let c = compare(
            &p,
            "ACCESS-SW1",
            ("192.0.2.10", 22),
            &before,
            &after,
            &secrets(),
        );
        assert_eq!(c.verdict, Verdict::Regressed, "{c:#?}");
        let inc = c
            .rows
            .iter()
            .find(|r| r.command.contains("include"))
            .unwrap();
        let bad: Vec<&str> = inc
            .moved
            .iter()
            .filter(|m| !m.expected)
            .map(|m| m.key.as_str())
            .collect();
        assert!(bad.contains(&"ip ssh time-out 60"), "{bad:?}");
        assert!(bad.contains(&"ip ssh dh min size 2048"), "{bad:?}");
        let ssh = c.rows.iter().find(|r| r.command == "show ip ssh").unwrap();
        assert!(
            ssh.moved
                .iter()
                .any(|m| m.key == "dh minimum" && !m.expected),
            "{ssh:#?}"
        );
    }

    /// A change and one `| include` verify read of the running
    /// configuration, read before and after as `before` and `after`; the
    /// plan's other commands read as nothing moved.
    fn include_checks(
        running: &str,
        pushed: &[&str],
        command: &str,
        before: &str,
        after: &str,
    ) -> Checks {
        let pushed: Vec<String> = pushed.iter().map(|s| s.to_string()).collect();
        let p = plan(
            Platform::CiscoIos,
            "SW1",
            "192.0.2.10",
            running,
            &pushed,
            &[command.to_string()],
            None,
            &secrets(),
        );
        let catalog = verify::catalog_of(Platform::CiscoIos);
        let options = RunOptions::default();
        let take = |text: &str, at: i64| -> Vec<Read> {
            p.steps
                .iter()
                .map(|s| {
                    if s.cmd == command && text == redact::WITHHELD {
                        // What a reply the gate withheld is kept as.
                        Read {
                            reading: Reading {
                                ran_ms: at,
                                clock: "computed".into(),
                                status: "ok".into(),
                                output: redact::WITHHELD.into(),
                                why: None,
                            },
                            rows: None,
                            as_text: true,
                            whole: None,
                        }
                    } else if s.cmd == command {
                        read_reply(s, Ok(text.into()), at, catalog, &options, &secrets())
                    } else {
                        read_of(Vec::new())
                    }
                })
                .collect()
        };
        compare(
            &p,
            "SW1",
            ("192.0.2.10", 22),
            &take(before, 1),
            &take(after, 2),
            &secrets(),
        )
    }

    fn include_row<'a>(c: &'a Checks, command: &str) -> &'a CheckRow {
        c.rows.iter().find(|r| r.command == command).unwrap()
    }

    // A setting is known by its key alone only at the top level. Inside a
    // block the same line belongs to whichever block holds it: a VLAN set
    // on one port counted another port losing its VLAN as expected.
    #[test]
    fn an_include_read_of_lines_inside_blocks_is_left_to_the_engineer() {
        let command = "show running-config | include switchport access vlan";
        let c = include_checks(
            "hostname SW1\ninterface GigabitEthernet1/0/1\n switchport access vlan 10\ninterface GigabitEthernet1/0/2\n switchport access vlan 10\n",
            &["interface GigabitEthernet1/0/1", " switchport access vlan 20"],
            command,
            " switchport access vlan 10\n switchport access vlan 10\n",
            " switchport access vlan 20\n switchport access vlan 20\n",
        );
        assert_eq!(include_row(&c, command).compared, Compared::Text, "{c:#?}");
        assert_ne!(c.verdict, Verdict::Clean, "{c:#?}");
        // Top-level lines in the read, but a change whose line may be in
        // the block it opened: it accounts for nothing the read shows.
        let command = "show running-config | include ^hostname";
        let c = include_checks(
            "hostname SW1\ninterface GigabitEthernet1/0/1\n description a\n",
            &["interface GigabitEthernet1/0/1", "hostname SW2"],
            command,
            "hostname SW1\n",
            "hostname SW2\n",
        );
        let row = include_row(&c, command);
        assert!(row.moved.iter().all(|m| !m.expected), "{row:#?}");
        assert_eq!(c.verdict, Verdict::Regressed, "{c:#?}");
        // Closed by `exit`, the line after it is the change's own at the top.
        let c = include_checks(
            "hostname SW1\ninterface GigabitEthernet1/0/1\n description a\n",
            &[
                "interface GigabitEthernet1/0/1",
                " description b",
                "exit",
                "hostname SW2",
            ],
            command,
            "hostname SW1\n",
            "hostname SW2\n",
        );
        let row = include_row(&c, command);
        assert_eq!(row.compared, Compared::Facts, "{c:#?}");
        assert!(row.moved.iter().all(|m| m.expected), "{row:#?}");
    }

    // A reading kept only in part, or withheld whole, says nothing of the
    // lines it does not show: two of them alike are not "nothing moved".
    #[test]
    fn an_include_read_cut_or_withheld_is_left_to_the_engineer() {
        let command = "show running-config | include ^ip ssh time-out";
        let pushed: Vec<String> = ssh_hardening();
        let pushed: Vec<&str> = pushed.iter().map(String::as_str).collect();
        let running = "hostname SW1\nip ssh time-out 60\n";
        let c = include_checks(
            running,
            &pushed,
            command,
            redact::WITHHELD,
            redact::WITHHELD,
        );
        assert_eq!(include_row(&c, command).compared, Compared::Text, "{c:#?}");
        assert_ne!(c.verdict, Verdict::Clean, "{c:#?}");
        let long = "ip ssh time-out 60\n".repeat(2000);
        let c = include_checks(
            running,
            &pushed,
            command,
            &format!("{long}ip ssh time-out 60\n"),
            &format!("{long}ip ssh time-out 90\n"),
        );
        assert_eq!(include_row(&c, command).compared, Compared::Text, "{c:#?}");
        assert_ne!(c.verdict, Verdict::Clean, "{c:#?}");
    }

    // The pattern is read as the filter applied to the reply reads it: on
    // IOS `_` is a delimiter. Read literally, the change's line was never
    // looked for, and its loss counted as expected.
    #[test]
    fn an_include_read_s_pattern_is_read_as_its_filter_reads_it() {
        let command = "show running-config | include ip_ssh_version";
        let pushed: Vec<String> = ssh_hardening();
        let pushed: Vec<&str> = pushed.iter().map(String::as_str).collect();
        let c = include_checks(
            "hostname SW1\nip ssh version 2\n",
            &pushed,
            command,
            "ip ssh version 2\n",
            "",
        );
        let row = include_row(&c, command);
        assert_eq!(row.compared, Compared::Facts, "{c:#?}");
        assert!(
            row.moved
                .iter()
                .any(|m| m.key == "ip ssh version 2" && !m.expected),
            "{row:#?}"
        );
        assert_eq!(c.verdict, Verdict::Regressed, "{c:#?}");
    }

    // A refusal is the device's first answer to the command. A banner or
    // a description in the configuration that reads like one is not, and
    // a filtered read of that configuration was kept as refused.
    #[test]
    fn a_filtered_reply_is_refused_only_by_the_device_s_first_answer() {
        let split = crate::mcp::filter::split(
            "show running-config | include ^hostname",
            Some(Family::CiscoIos),
        )
        .unwrap();
        let local = split.local.as_ref().unwrap();
        for reply in [
            "Building configuration...\n\nCurrent configuration : 300 bytes\n!\nversion 17.9\nbanner motd ^C\n% Authorized access only\nIf a command fails, call the NOC\n^C\n!\nhostname SW1\n",
            "!Command: show running-config\n!Time: Thu Dec 17 10:00:00 2026\n\nbanner motd #\n% Authorized access only\n#\nhostname SW1\n",
        ] {
            assert_eq!(filter_reply(reply, local, &secrets()), "hostname SW1", "{reply}");
        }
        let refusal = "                   ^\n% Invalid input detected at '^' marker.\n";
        assert_eq!(filter_reply(refusal, local, &secrets()), refusal);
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
        let c = compare(&p, "SW1", ("192.0.2.10", 22), &before, &after, &secrets());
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
        let c = compare(&p, "SW1", ("192.0.2.10", 22), &before, &after, &secrets());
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
        let c = compare(&p, "FW1", ("192.0.2.20", 22), &before, &after, &secrets());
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
            ("192.0.2.20", 22),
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
