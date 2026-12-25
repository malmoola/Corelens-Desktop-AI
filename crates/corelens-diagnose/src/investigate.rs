//! An automatic run's investigation of a complaint: where each of the
//! complaint's hypotheses stands, on which devices it is still open, and
//! the one check that settles the most of them for the fewest commands.
//!
//! After the quick checks, each hypothesis of the complaint's symptom
//! playbook is found, ruled out, open (a device that could answer it has
//! not been asked), or cannot be checked here. A probe is one check on the
//! devices it concerns, with the commands that answer it there: a
//! hypothesis's anchor, or a check that a found but uncertain cause
//! explains. A probe is worth the weights of the hypotheses it would
//! settle, a hypothesis's weight falling with its rank, and costs the
//! commands it sends; the one worth the most per command is asked next,
//! and the run is judged again. Nothing here reaches a device or the
//! clock, maps are sorted and the arithmetic is in integers, so the same
//! run chooses the same checks in the same order.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use crate::analyses::AnalysisSpec;
use crate::model::{
    DeviceInput, Hypothesis, HypothesisGap, HypothesisStatus, NextCheck, Report, Round, TopoLink,
    Unknown,
};
use crate::playbook::{CommandSpec, Playbook, Severity};
use crate::symptoms::SymptomPlaybook;
use crate::{parse, Library};

/// The weight of the first-ranked hypothesis: 8 times the least common
/// multiple of 1 to 16, so every rank's weight, halved twice, is whole.
pub const W: u64 = 5_765_760;
/// The most checks one investigation asks; the last asks every check left
/// that fits.
pub const MAX_ROUNDS: usize = 8;
/// How sure a run must be of its top cause to stop.
pub const CONFIDENT: f64 = 0.8;
/// The device classes a command or a hypothesis can be limited to.
pub const CLASSES: [&str; 4] = ["switch", "router", "firewall", "wireless_controller"];

/// Commands as (command id, line), in the playbook's order.
pub type Lines = Vec<(String, String)>;

/// Device → its commands.
pub type ByDevice = BTreeMap<String, Lines>;

/// What the planner reads: the report as judged so far and what the run
/// knows about its devices.
pub struct Ctx<'a> {
    pub lib: &'a Library,
    pub report: &'a Report,
    pub devices: &'a [DeviceInput],
    pub links: &'a [TopoLink],
    /// The complaint, in the engineer's words.
    pub symptom: &'a str,
    /// A path run's devices, in order.
    pub chain: &'a [String],
    pub path: bool,
    pub specialists: Option<&'a [String]>,
    /// The most commands any one device is asked over the run.
    pub budget: Option<usize>,
    /// Devices that answered earlier and could not be reached again.
    pub lost: &'a BTreeSet<String>,
}

impl Ctx<'_> {
    fn book(&self) -> Option<&SymptomPlaybook> {
        let id = self.report.symptom_playbook.as_deref()?.split('@').next()?;
        self.lib.symptoms.iter().find(|b| b.id == id)
    }

    fn device(&self, name: &str) -> Option<&DeviceInput> {
        self.devices.iter().find(|d| d.name == name)
    }

    /// The commands a device may still be asked; none for no budget.
    pub fn budget_left(&self, d: &DeviceInput) -> Option<usize> {
        self.budget.map(|b| b.saturating_sub(answered(d).len()))
    }

    fn over_budget(&self) -> String {
        format!(
            "over this run's budget of {} commands per device",
            self.budget.unwrap_or_default()
        )
    }
}

/// The distinct lines a device has answered.
fn answered(d: &DeviceInput) -> BTreeSet<&str> {
    d.outputs
        .iter()
        .filter(|o| o.text.is_some())
        .map(|o| o.command.as_str())
        .collect()
}

/// Where one check stands on one device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DevState {
    Found,
    Passed,
    /// Not yet asked; these commands would answer it, and they fit.
    Pending(Lines),
    /// Not yet asked, and its commands do not fit what is left of the budget.
    Blocked(String, Lines),
    /// Asked, and no answer could be had.
    Unanswerable(String),
    /// The check does not apply to this device.
    NotApplicable(String),
    NotReached(String),
}

/// Where one hypothesis stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Found,
    RuledOut,
    /// Not settled, and some device could still be asked (or could, but
    /// for the budget).
    Open,
    /// Its check found something, which a likelier cause explains.
    Explained,
    /// Not settled, and nothing more can be asked now.
    NotChecked,
    /// No device here can answer it.
    Unanswerable,
}

/// One hypothesis of the complaint, with where its anchor stands on every
/// device.
#[derive(Debug, Clone)]
pub struct View {
    pub cause: String,
    pub title: String,
    pub why: String,
    pub anchor: String,
    /// The anchor compares devices: it needs every device's tables.
    pub analysis: bool,
    pub standing: Standing,
    /// The report's cause id, when it was found.
    pub found: Option<String>,
    pub confidence: f64,
    pub severity: Option<Severity>,
    /// Found, a warning or worse, below the confidence that settles it.
    pub uncertain: bool,
    pub rank: usize,
    pub weight: u64,
    pub states: BTreeMap<String, DevState>,
    pub note: String,
    pub left: Vec<HypothesisGap>,
    /// For a found cause: each check it explains, and the devices that
    /// check would be read on.
    pub explains: Vec<(String, BTreeSet<String>)>,
}

impl View {
    pub fn status(&self) -> HypothesisStatus {
        match self.standing {
            Standing::Found => HypothesisStatus::Found,
            Standing::Explained => HypothesisStatus::Explained,
            Standing::RuledOut => HypothesisStatus::RuledOut,
            _ => HypothesisStatus::NotChecked,
        }
    }
}

/// A class list as words: `a switch or a router`.
fn class_words(on: &[String]) -> String {
    on.iter()
        .map(|c| format!("a {}", c.replace('_', " ")))
        .collect::<Vec<_>>()
        .join(" or ")
}

fn outside_focus(ctx: &Ctx<'_>, check: &str) -> bool {
    ctx.specialists.is_some_and(|ids| {
        !ctx.lib
            .specialists
            .owner(check)
            .is_some_and(|s| ids.contains(&s.id))
    })
}

/// Why a command is not asked of this device, when it is not.
fn command_gate(ctx: &Ctx<'_>, d: &DeviceInput, spec: &CommandSpec) -> Option<String> {
    if spec.path && !ctx.path {
        return Some("asked only when diagnosing a path".into());
    }
    if !spec.on.is_empty() && CLASSES.contains(&d.class.as_str()) && !spec.on.contains(&d.class) {
        return Some(format!("only asked of {}", class_words(&spec.on)));
    }
    None
}

/// Every id of the playbook that sends the same line as this command:
/// one answer serves them all.
fn same_line(pb: &Playbook, spec: &CommandSpec) -> Lines {
    pb.commands
        .iter()
        .filter(|c| c.command == spec.command)
        .map(|c| (c.id.clone(), c.command.clone()))
        .collect()
}

/// Commands not yet asked: pending where they fit what is left of the
/// budget, blocked where they do not.
fn wanting(ctx: &Ctx<'_>, d: &DeviceInput, lines: Lines) -> DevState {
    if ctx.lost.contains(&d.name) {
        return DevState::Unanswerable("its session was lost earlier in this run".into());
    }
    let have = answered(d);
    let new: BTreeSet<&str> = lines
        .iter()
        .map(|(_, l)| l.as_str())
        .filter(|l| !have.contains(l))
        .collect();
    match ctx.budget_left(d) {
        Some(left) if new.len() > left => DevState::Blocked(ctx.over_budget(), lines),
        _ => DevState::Pending(lines),
    }
}

fn found_on(ctx: &Ctx<'_>, check: &str, d: &str) -> bool {
    ctx.report
        .findings
        .iter()
        .any(|f| f.check == check && f.device == d)
}

fn passed_on(ctx: &Ctx<'_>, check: &str, d: &str) -> bool {
    ctx.report
        .passed
        .iter()
        .any(|p| p.check == check && p.devices.iter().any(|x| x == d))
}

fn is_playbook_check(lib: &Library, id: &str) -> bool {
    lib.playbooks
        .iter()
        .any(|p| p.checks.iter().any(|c| c.id == id))
}

/// Where a check stands on one device. `on`: the classes the hypothesis is
/// limited to, if any.
pub fn check_state(ctx: &Ctx<'_>, check: &str, d: &DeviceInput, on: &[String]) -> DevState {
    if d.unreachable.is_some() {
        // Why it was not is the report's to say, once, not every
        // hypothesis's again.
        return DevState::NotReached(
            if d.unreachable.as_deref() == Some(crate::model::STOPPED) {
                "not read: the run was stopped"
            } else {
                "not reached"
            }
            .into(),
        );
    }
    // A device the check does not apply to says nothing of it, whatever it
    // answered: what it found or passed counts only where it applies.
    if outside_focus(ctx, check) {
        return DevState::NotApplicable("outside the specialists this run is focused on".into());
    }
    if !on.is_empty() && CLASSES.contains(&d.class.as_str()) && !on.contains(&d.class) {
        return DevState::NotApplicable(format!("only asked of {}", class_words(on)));
    }
    let Some(pb) = ctx.lib.playbook(&d.platform) else {
        return DevState::NotApplicable(
            "Corelens has no diagnose playbook for its platform".into(),
        );
    };
    let spec = pb
        .checks
        .iter()
        .find(|c| c.id == check)
        .map(|c| pb.command(&c.command));
    let with: &[String] = pb
        .checks
        .iter()
        .find(|c| c.id == check)
        .map(|c| c.with.as_slice())
        .unwrap_or_default();
    if let Some(Some(spec)) = spec {
        if let Some(why) = command_gate(ctx, d, spec) {
            return DevState::NotApplicable(why);
        }
    }
    if found_on(ctx, check, &d.name) {
        return DevState::Found;
    }
    // An analysis that ran is listed as passed on every device it read,
    // which says nothing of a table one device left empty.
    let analysis = !check.starts_with("drift.")
        && !is_playbook_check(ctx.lib, check)
        && ctx.lib.analyses.get(check).is_some();
    if !analysis && passed_on(ctx, check, &d.name) {
        return DevState::Passed;
    }
    if check.starts_with("drift.") {
        return drift_state(ctx, check, pb, d);
    }
    match spec {
        Some(Some(spec)) => return output_state(ctx, d, pb, spec, with, check),
        Some(None) => return DevState::NotApplicable("its playbook has no such check".into()),
        None => {}
    }
    if is_playbook_check(ctx.lib, check) {
        return DevState::NotApplicable("its playbook has no such check".into());
    }
    match ctx.lib.analyses.get(check) {
        Some(a) => analysis_state(ctx, a, pb, d),
        None => DevState::NotApplicable("its playbook has no such check".into()),
    }
}

fn output_state(
    ctx: &Ctx<'_>,
    d: &DeviceInput,
    pb: &Playbook,
    spec: &CommandSpec,
    with: &[String],
    check: &str,
) -> DevState {
    match d.outputs.iter().find(|o| o.command_id == spec.id) {
        // A path command is asked with the quick ones when the path's
        // addresses are known; missing, they were not.
        None if spec.path => DevState::NotApplicable(
            "the path's addresses are not known, so it was not asked".into(),
        ),
        None => {
            // The commands the check reads beside its own, asked with it
            // where they have not been.
            let mut lines = same_line(pb, spec);
            for w in with.iter().filter_map(|w| pb.command(w)) {
                if !d.outputs.iter().any(|o| o.command_id == w.id) {
                    lines.extend(same_line(pb, w));
                }
            }
            wanting(ctx, d, lines)
        }
        Some(o) => match &o.text {
            None => DevState::Unanswerable(o.error.clone().unwrap_or_else(|| "no answer".into())),
            Some(t) if parse::refused(t) => {
                if spec.optional {
                    DevState::NotApplicable(format!("this device does not have `{}`", o.command))
                } else {
                    DevState::Unanswerable(format!("the device refused `{}`", o.command))
                }
            }
            Some(_) => DevState::Unanswerable(
                ctx.report
                    .not_checked
                    .iter()
                    .find(|n| n.device == d.name && n.check == check)
                    .map(|n| n.why.clone())
                    .unwrap_or_else(|| format!("the output of `{}` could not be read", o.command)),
            ),
        },
    }
}

fn drift_state(ctx: &Ctx<'_>, check: &str, pb: &Playbook, d: &DeviceInput) -> DevState {
    let Some(dr) = &pb.drift else {
        return DevState::NotApplicable(
            "Corelens does not compare this platform's configurations".into(),
        );
    };
    let ids: Vec<&String> = match check {
        "drift.unsaved" => match &dr.startup {
            Some(s) => vec![&dr.running, s],
            None => {
                return DevState::NotApplicable(
                    "its platform keeps no startup configuration apart from the running one".into(),
                )
            }
        },
        "drift.since_backup" if d.stored.is_some() => vec![&dr.running],
        "drift.since_backup" => {
            return DevState::NotApplicable(
                "Corelens has no backup of its configuration to compare with".into(),
            )
        }
        _ => return DevState::NotApplicable("its playbook has no such check".into()),
    };
    let mut want = Lines::new();
    for id in ids {
        let Some(spec) = pb.command(id) else { continue };
        if let Some(why) = command_gate(ctx, d, spec) {
            return DevState::NotApplicable(why);
        }
        match d
            .outputs
            .iter()
            .find(|o| &o.command_id == id)
            .map(|o| (&o.text, &o.error))
        {
            None => want.extend(same_line(pb, spec)),
            Some((None, error)) => {
                return DevState::Unanswerable(error.clone().unwrap_or_else(|| "no answer".into()))
            }
            Some((Some(t), _)) if parse::refused(t) => {
                return DevState::Unanswerable(format!("the device refused `{}`", spec.command))
            }
            Some(_) => {}
        }
    }
    if want.is_empty() {
        DevState::Unanswerable("its configurations could not be compared".into())
    } else {
        wanting(ctx, d, want)
    }
}

/// An analysis on one device: for each table it reads that the device has
/// no rows of, the first command of its playbook that fills it and has not
/// been asked. A table one command left empty moves on to the next.
fn analysis_state(ctx: &Ctx<'_>, a: &AnalysisSpec, pb: &Playbook, d: &DeviceInput) -> DevState {
    let tables = ctx.report.tables.get(&d.name);
    let mut want = Lines::new();
    let mut reports = false;
    let mut error: Option<String> = None;
    for (t, main) in a
        .needs
        .iter()
        .map(|t| (t, true))
        .chain(a.with.iter().map(|t| (t, false)))
    {
        let fillers: Vec<&CommandSpec> = pb
            .commands
            .iter()
            .filter(|c| c.tables.iter().any(|m| &m.name == t) && command_gate(ctx, d, c).is_none())
            .collect();
        if fillers.is_empty() {
            continue;
        }
        reports |= main;
        if tables
            .and_then(|m| m.get(t))
            .is_some_and(|rows| !rows.is_empty())
        {
            continue;
        }
        let output = |c: &CommandSpec| d.outputs.iter().find(|o| o.command_id == c.id);
        match fillers.iter().find(|c| !c.path && output(c).is_none()) {
            Some(c) => {
                for l in same_line(pb, c) {
                    if !want.contains(&l) {
                        want.push(l);
                    }
                }
            }
            None => {
                if let Some(o) = fillers
                    .iter()
                    .filter_map(|c| output(c))
                    .find(|o| o.text.is_none())
                {
                    error.get_or_insert_with(|| {
                        o.error.clone().unwrap_or_else(|| "no answer".into())
                    });
                }
            }
        }
    }
    if !reports {
        return DevState::NotApplicable(format!(
            "it reports none of the tables it reads ({})",
            a.needs.join(", ")
        ));
    }
    if !want.is_empty() {
        return wanting(ctx, d, want);
    }
    // What it read there did not settle it.
    let error = error.or_else(|| {
        ctx.report
            .not_checked
            .iter()
            .find(|n| n.device == d.name && n.check == a.id)
            .map(|n| n.why.clone())
    });
    match error {
        Some(e) => DevState::Unanswerable(e),
        None => DevState::Passed,
    }
}

pub(crate) fn check_title(lib: &Library, id: &str) -> Option<String> {
    lib.analyses.get(id).map(|a| a.title.clone()).or_else(|| {
        lib.playbooks
            .iter()
            .flat_map(|p| &p.checks)
            .find(|c| c.id == id)
            .map(|c| c.title.clone())
    })
}

fn gap_why(s: &DevState) -> Option<String> {
    match s {
        DevState::Pending(lines) => Some(format!(
            "not asked yet: {}",
            distinct(lines)
                .iter()
                .map(|l| format!("`{l}`"))
                .collect::<Vec<_>>()
                .join(", ")
        )),
        DevState::Blocked(why, _) | DevState::Unanswerable(why) | DevState::NotReached(why) => {
            Some(why.clone())
        }
        _ => None,
    }
}

fn distinct(lines: &Lines) -> Vec<&str> {
    let mut seen = BTreeSet::new();
    lines
        .iter()
        .map(|(_, l)| l.as_str())
        .filter(|l| seen.insert(*l))
        .collect()
}

/// Every hypothesis of the complaint's symptom playbook, ranked, with where
/// its anchor stands on each device.
pub fn views(ctx: &Ctx<'_>) -> Vec<View> {
    let Some(book) = ctx.book() else {
        return Vec::new();
    };
    let reached_classes: BTreeSet<&str> = ctx
        .devices
        .iter()
        .filter(|d| d.unreachable.is_none())
        .map(|d| d.class.as_str())
        .collect();
    let mut out: Vec<View> = Vec::new();
    for h in &book.hypotheses {
        let spec = ctx.lib.causes.causes.iter().find(|c| c.id == h.cause);
        let anchor = spec.map(|c| c.anchor.clone()).unwrap_or_default();
        let found = ctx
            .report
            .causes
            .iter()
            .find(|c| c.id.split('|').next() == Some(h.cause.as_str()));
        let analysis = !anchor.starts_with("drift.")
            && !is_playbook_check(ctx.lib, &anchor)
            && ctx.lib.analyses.get(&anchor).is_some();
        let mut note = String::new();
        // A device not reached is of no known class, so it could be one the
        // hypothesis is about: the limit stays, and that device is named as
        // not reached rather than the others being asked in its place.
        let unreached = ctx.devices.iter().any(|d| {
            d.unreachable.is_some()
                && (!CLASSES.contains(&d.class.as_str()) || h.on.contains(&d.class))
        });
        let on: &[String] = if h.on.is_empty()
            || unreached
            || h.on.iter().any(|c| reached_classes.contains(c.as_str()))
        {
            &h.on
        } else {
            note = format!(
                "No device reached is {}, so every device was considered.",
                class_words(&h.on)
            );
            &[]
        };
        let mut states: BTreeMap<String, DevState> = ctx
            .devices
            .iter()
            .map(|d| (d.name.clone(), check_state(ctx, &anchor, d, on)))
            .collect();
        // What the run was about and did not ask.
        for n in ctx.report.not_checked.iter().filter(|n| n.check == "*") {
            states
                .entry(n.device.clone())
                .or_insert_with(|| DevState::NotReached("not asked".into()));
        }
        let missed: Vec<&str> = states
            .iter()
            .filter(|(_, s)| matches!(s, DevState::NotReached(_)))
            .map(|(d, _)| d.as_str())
            .collect();
        let open_end = ctx
            .report
            .path
            .as_ref()
            .is_some_and(crate::model::PathResult::incomplete);
        // Open: some device could still be asked, now or with more budget.
        let pending = states
            .values()
            .any(|s| matches!(s, DevState::Pending(_) | DevState::Blocked(..)));
        let open_or_stuck = states.values().any(|s| {
            matches!(
                s,
                DevState::Pending(_) | DevState::Blocked(..) | DevState::Unanswerable(_)
            )
        });
        let applicable = states
            .values()
            .any(|s| !matches!(s, DevState::NotApplicable(_)));
        let standing = if found.is_some() {
            Standing::Found
        } else if states.values().any(|s| *s == DevState::Found) {
            note = "Its check found something, which a more likely cause explains.".into();
            Standing::Explained
        } else if !applicable {
            let mut whys: Vec<String> = Vec::new();
            for s in states.values() {
                if let DevState::NotApplicable(w) = s {
                    if !whys.contains(w) {
                        whys.push(w.clone());
                    }
                }
            }
            if analysis {
                if let Some(a) = ctx.lib.analyses.get(&anchor) {
                    let none: Vec<&str> = a
                        .needs
                        .iter()
                        .filter(|t| {
                            !ctx.devices.iter().any(|d| {
                                d.unreachable.is_none()
                                    && ctx.lib.playbook(&d.platform).is_some_and(|pb| {
                                        pb.commands.iter().any(|c| {
                                            c.tables.iter().any(|m| &&m.name == t)
                                                && command_gate(ctx, d, c).is_none()
                                        })
                                    })
                            })
                        })
                        .map(String::as_str)
                        .collect();
                    if !none.is_empty() {
                        whys = vec![format!("no device here reports {}", none.join(" or "))];
                    }
                }
            }
            note = format!(
                "Cannot be checked here: {}.",
                if whys.is_empty() {
                    "no device applies".into()
                } else {
                    whys.join("; ")
                }
            );
            Standing::Unanswerable
        } else if analysis {
            if !open_or_stuck && ctx.report.passed.iter().any(|p| p.check == anchor) {
                Standing::RuledOut
            } else if pending {
                Standing::Open
            } else {
                Standing::NotChecked
            }
        } else if !open_or_stuck && states.values().any(|s| *s == DevState::Passed) {
            Standing::RuledOut
        } else if pending {
            Standing::Open
        } else {
            Standing::NotChecked
        };
        // It passed on what was looked at. On a path every device carries the
        // traffic, and a run that was stopped looked at some and not at
        // others: there one that was not looked at may be the one. Elsewhere
        // it is ruled out for the devices read, and the rest are named.
        let standing = if standing != Standing::RuledOut {
            standing
        } else if open_end || (!missed.is_empty() && (ctx.path || ctx.report.cancelled)) {
            note = if missed.is_empty() {
                "It passed on every device asked, but not every device on the path is known.".into()
            } else {
                "It passed on the devices that were read.".to_string()
            };
            Standing::NotChecked
        } else {
            if !missed.is_empty() {
                note = format!(
                    "On the devices read; not looked at on {}.",
                    crate::report::few(&missed, 8)
                );
            }
            Standing::RuledOut
        };
        let left: Vec<HypothesisGap> = if matches!(
            standing,
            Standing::Open | Standing::NotChecked | Standing::Unanswerable
        ) {
            states
                .iter()
                .filter_map(|(d, s)| {
                    gap_why(s).map(|why| HypothesisGap {
                        device: d.clone(),
                        why,
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        let title = match found {
            Some(c) => c.title.clone(),
            None => check_title(ctx.lib, &anchor).unwrap_or_else(|| h.cause.clone()),
        };
        let uncertain =
            found.is_some_and(|c| c.severity >= Severity::Warning && c.confidence < CONFIDENT);
        let mut explains: Vec<(String, BTreeSet<String>)> = Vec::new();
        if let (Some(c), Some(spec)) = (found.filter(|_| uncertain), spec) {
            if let Some(a) = c.findings.first().and_then(|id| ctx.report.finding(id)) {
                let reached: BTreeSet<String> = ctx
                    .devices
                    .iter()
                    .filter(|d| d.unreachable.is_none())
                    .map(|d| d.name.clone())
                    .collect();
                for e in &spec.explains {
                    let devices: BTreeSet<String> = match e.join.get("device") {
                        // On the far end's port: only the devices linked to
                        // the anchor's could have it.
                        None if e.across_link => ctx
                            .links
                            .iter()
                            .filter_map(|l| {
                                if l.a == a.device {
                                    Some(&l.b)
                                } else if l.b == a.device {
                                    Some(&l.a)
                                } else {
                                    None
                                }
                            })
                            .filter(|d| reached.contains(*d))
                            .cloned()
                            .collect(),
                        Some(field) if field == "device" => [a.device.clone()].into(),
                        Some(field) => a
                            .fields
                            .get(field)
                            .filter(|v| !v.is_empty())
                            .map(|v| {
                                ctx.devices
                                    .iter()
                                    .filter(|d| d.name.eq_ignore_ascii_case(v))
                                    .map(|d| d.name.clone())
                                    .collect()
                            })
                            .unwrap_or_default(),
                        None => reached.clone(),
                    };
                    match explains.iter_mut().find(|(c, _)| *c == e.check) {
                        Some((_, d)) => d.extend(devices),
                        None => explains.push((e.check.clone(), devices)),
                    }
                }
            }
        }
        out.push(View {
            cause: h.cause.clone(),
            title,
            why: h.why.clone(),
            anchor,
            analysis,
            standing,
            found: found.map(|c| c.id.clone()),
            confidence: found.map(|c| c.confidence).unwrap_or_default(),
            severity: found.map(|c| c.severity),
            uncertain,
            rank: 0,
            weight: 0,
            states,
            note,
            left,
            explains,
        });
    }
    // The found and uncertain first, most likely first; then the rest in
    // the playbook's order.
    let pct = |v: &View| (v.confidence * 100.0).round() as i64;
    let mut order: Vec<usize> = (0..out.len()).filter(|i| out[*i].uncertain).collect();
    order.sort_by(|a, b| pct(&out[*b]).cmp(&pct(&out[*a])).then(a.cmp(b)));
    order.extend((0..out.len()).filter(|i| !out[*i].uncertain));
    for (rank, i) in order.into_iter().enumerate() {
        out[i].rank = rank;
        out[i].weight = W / (rank.min(15) as u64 + 1);
    }
    out
}

/// What the report says of each hypothesis.
pub fn hypotheses(ctx: &Ctx<'_>) -> Vec<Hypothesis> {
    views(ctx)
        .into_iter()
        .map(|v| Hypothesis {
            status: v.status(),
            cause: v.cause,
            title: v.title,
            why: v.why,
            found: v.found,
            left: v.left,
            note: v.note,
        })
        .collect()
}

fn token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')
}

/// The words of a complaint, as device names are matched against them.
fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !token_char(c))
        .map(|t| t.trim_end_matches(['.', '-']).to_ascii_lowercase())
        .filter(|t| !t.is_empty())
        .collect()
}

fn ipv4(s: &str) -> Option<u32> {
    s.parse::<std::net::Ipv4Addr>().ok().map(u32::from)
}

fn mask(len: u32) -> u32 {
    if len == 0 {
        0
    } else {
        u32::MAX << (32 - len.min(32))
    }
}

/// The IPv4 addresses a complaint names; an `a.b.c.d/n` names its network.
fn addresses(text: &str) -> Vec<u32> {
    text.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '/'))
        .map(|t| t.trim_end_matches('.'))
        .filter_map(|t| match t.split_once('/') {
            Some((a, n)) => Some(ipv4(a)? & mask(n.parse().ok()?)),
            None => ipv4(t),
        })
        .collect()
}

/// Whether a device has an interface in a subnet that holds this address.
fn holds(report: &Report, device: &str, addr: u32) -> bool {
    let Some(rows) = report
        .tables
        .get(device)
        .and_then(|t| t.get("ip_interfaces"))
    else {
        return false;
    };
    rows.iter().any(|r| {
        let ips: Vec<&str> = r
            .get("ip")
            .map(|v| v.split(',').map(str::trim).collect())
            .unwrap_or_default();
        let lens: Vec<&str> = r
            .get("prefix_length")
            .map(|v| v.split(',').map(str::trim).collect())
            .unwrap_or_default();
        ips.iter().enumerate().any(|(i, ip)| {
            let (a, n) = match ip.split_once('/') {
                Some((a, n)) => (a, n.parse::<u32>().ok()),
                None => (*ip, lens.get(i).and_then(|l| l.parse::<u32>().ok())),
            };
            ipv4(a).is_some_and(|a| {
                let m = mask(n.unwrap_or(32));
                a & m == addr & m
            })
        })
    })
}

/// The devices asked first: those the complaint names, those holding an
/// address it names, a path's devices, and their drawn neighbours. Empty
/// when that is none or all of them: one ring.
pub fn ring(ctx: &Ctx<'_>) -> BTreeSet<String> {
    let names: BTreeSet<&str> = ctx.devices.iter().map(|d| d.name.as_str()).collect();
    let words = tokens(ctx.symptom);
    let addrs = addresses(ctx.symptom);
    let mut seeds: BTreeSet<String> = BTreeSet::new();
    for d in ctx.devices {
        let me = d.name.to_ascii_lowercase();
        if words.contains(&me) || addrs.iter().any(|a| holds(ctx.report, &d.name, *a)) {
            seeds.insert(d.name.clone());
        }
    }
    seeds.extend(
        ctx.chain
            .iter()
            .filter(|c| names.contains(c.as_str()))
            .cloned(),
    );
    let mut ring = seeds.clone();
    for l in ctx.links {
        if seeds.contains(&l.a) && names.contains(l.b.as_str()) {
            ring.insert(l.b.clone());
        }
        if seeds.contains(&l.b) && names.contains(l.a.as_str()) {
            ring.insert(l.a.clone());
        }
    }
    if ring.len() == names.len() {
        ring.clear();
    }
    ring
}

fn in_ring(ring: &BTreeSet<String>, d: &str) -> bool {
    ring.is_empty() || ring.contains(d)
}

/// A hypothesis a probe would settle, and what that is worth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bearing {
    pub cause: String,
    pub title: String,
    pub rank: usize,
    pub weight: u64,
}

/// One check on some devices: what it asks, what it is worth and costs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Probe {
    pub check: String,
    pub title: String,
    /// Device → the commands it is asked.
    pub lines: BTreeMap<String, Lines>,
    /// Devices left out because the commands do not fit their budget.
    pub blocked: BTreeMap<String, Lines>,
    pub bearings: Vec<Bearing>,
    pub value: u64,
    pub cost: u64,
}

impl Probe {
    /// The devices it asks; for a probe every device of which is over its
    /// budget, those devices.
    pub fn devices(&self) -> Vec<String> {
        if self.lines.is_empty() {
            self.blocked.keys().cloned().collect()
        } else {
            self.lines.keys().cloned().collect()
        }
    }

    fn asked(&self) -> &BTreeMap<String, Lines> {
        if self.lines.is_empty() {
            &self.blocked
        } else {
            &self.lines
        }
    }

    /// `DEVICE: line`, each line once per device.
    pub fn commands(&self) -> Vec<String> {
        self.asked()
            .iter()
            .flat_map(|(d, l)| distinct(l).into_iter().map(move |x| format!("{d}: {x}")))
            .collect()
    }

    /// Per device, the command ids it is asked.
    pub fn ids(&self) -> BTreeMap<String, BTreeSet<String>> {
        self.lines
            .iter()
            .map(|(d, l)| (d.clone(), l.iter().map(|(id, _)| id.clone()).collect()))
            .collect()
    }

    /// The same check on these of its devices alone.
    pub fn only(&self, devices: &BTreeSet<String>) -> Probe {
        let lines: BTreeMap<String, Lines> = self
            .lines
            .iter()
            .filter(|(d, _)| devices.contains(*d))
            .map(|(d, l)| (d.clone(), l.clone()))
            .collect();
        Probe {
            cost: cost(&lines),
            lines,
            blocked: BTreeMap::new(),
            ..self.clone()
        }
    }

    fn min_rank(&self) -> usize {
        self.bearings
            .iter()
            .map(|b| b.rank)
            .min()
            .unwrap_or(usize::MAX)
    }

    /// `title: N on M device(s)`.
    pub fn brief(&self) -> String {
        let n = self.devices().len();
        format!(
            "{}: {} on {n} device{}",
            self.title,
            self.cost,
            if n == 1 { "" } else { "s" }
        )
    }
}

/// Which of two probes is asked first: the one worth more per command,
/// then the one settling more hypotheses, the one bearing on the
/// higher-ranked hypothesis, the cheaper, the one on fewer devices, and
/// by check and devices so the order is total.
pub fn better(a: &Probe, b: &Probe) -> Ordering {
    let left = u128::from(a.value) * u128::from(b.cost);
    let right = u128::from(b.value) * u128::from(a.cost);
    right
        .cmp(&left)
        .then(b.bearings.len().cmp(&a.bearings.len()))
        .then(a.min_rank().cmp(&b.min_rank()))
        .then(a.cost.cmp(&b.cost))
        .then(a.devices().len().cmp(&b.devices().len()))
        .then(a.check.cmp(&b.check))
        .then(a.devices().cmp(&b.devices()))
}

fn subset(want: &Lines, have: &Lines) -> bool {
    want.iter().all(|(_, l)| have.iter().any(|(_, h)| h == l))
}

/// What asking these lines would settle. With `blocked`, devices over
/// their budget count as if they could be asked.
fn bearings(
    views: &[View],
    ring: &BTreeSet<String>,
    check: &str,
    asked: &ByDevice,
    blocked: bool,
) -> Vec<Bearing> {
    let waiting = |s: &DevState| -> Option<Lines> {
        match s {
            DevState::Pending(l) => Some(l.clone()),
            DevState::Blocked(_, l) if blocked => Some(l.clone()),
            _ => None,
        }
    };
    let mut out = Vec::new();
    for v in views {
        let weight = match v.standing {
            Standing::Open if v.analysis => {
                let wanted: Vec<(&String, Lines)> = v
                    .states
                    .iter()
                    .filter_map(|(d, s)| waiting(s).map(|l| (d, l)))
                    .collect();
                (!wanted.is_empty()
                    && wanted
                        .iter()
                        .all(|(d, l)| asked.get(*d).is_some_and(|have| subset(l, have))))
                .then_some(v.weight)
            }
            Standing::Open => v
                .states
                .iter()
                .filter_map(|(d, s)| {
                    let l = waiting(s)?;
                    let have = asked.get(d)?;
                    subset(&l, have).then_some(v.weight >> if in_ring(ring, d) { 0 } else { 1 })
                })
                .max(),
            Standing::Found if v.uncertain => v
                .explains
                .iter()
                .find(|(c, _)| c == check)
                .filter(|(_, devs)| asked.keys().any(|d| devs.contains(d)))
                .map(|_| v.weight >> 1),
            _ => None,
        };
        if let Some(w) = weight.filter(|w| *w > 0) {
            out.push(Bearing {
                cause: v.cause.clone(),
                title: v.title.clone(),
                rank: v.rank,
                weight: w,
            });
        }
    }
    out
}

fn cost(asked: &ByDevice) -> u64 {
    asked.values().map(|l| distinct(l).len() as u64).sum()
}

/// What a plan has to choose from.
#[derive(Debug, Clone)]
pub struct Plan {
    pub views: Vec<View>,
    pub ring: BTreeSet<String>,
    /// The probes that can be asked now, best first.
    pub fitting: Vec<Probe>,
    /// Those every device of which is over its budget, best first.
    pub blocked: Vec<Probe>,
}

/// Devices whose commands fit, and those over their budget.
fn split<'s>(states: impl Iterator<Item = (&'s String, &'s DevState)>) -> (ByDevice, ByDevice) {
    let (mut ask, mut over) = (BTreeMap::new(), BTreeMap::new());
    for (d, s) in states {
        match s {
            DevState::Pending(l) => {
                ask.insert(d.clone(), l.clone());
            }
            DevState::Blocked(_, l) => {
                over.insert(d.clone(), l.clone());
            }
            _ => {}
        }
    }
    (ask, over)
}

/// The hypotheses, and every probe that would settle one of them.
pub fn plan(ctx: &Ctx<'_>) -> Plan {
    let views = views(ctx);
    let ring = ring(ctx);
    // Check → (devices to ask, devices over budget).
    let mut raw: Vec<(String, ByDevice, ByDevice)> = Vec::new();
    for v in views.iter().filter(|v| v.standing == Standing::Open) {
        let (ask, over) = if v.analysis || ring.is_empty() {
            split(v.states.iter())
        } else {
            // The ring's devices while one of them can be asked, then the
            // rest while one of them can; with every device over its
            // budget, the ring's, to be named as the next check.
            let any = |inner: bool, blocked: bool| {
                v.states.iter().any(|(d, s)| {
                    ring.contains(d) == inner
                        && if blocked {
                            matches!(s, DevState::Blocked(..))
                        } else {
                            matches!(s, DevState::Pending(_))
                        }
                })
            };
            let inner = any(true, false) || (!any(false, false) && any(true, true));
            split(v.states.iter().filter(|(d, _)| ring.contains(*d) == inner))
        };
        raw.push((v.anchor.clone(), ask, over));
    }
    for v in views.iter().filter(|v| v.uncertain) {
        for (check, devices) in &v.explains {
            let states: Vec<(String, DevState)> = devices
                .iter()
                .filter_map(|d| ctx.device(d))
                .map(|d| (d.name.clone(), check_state(ctx, check, d, &[])))
                .collect();
            let (ask, over) = split(states.iter().map(|(d, s)| (d, s)));
            raw.push((check.clone(), ask, over));
        }
    }
    let mut seen: BTreeSet<(String, Vec<String>)> = BTreeSet::new();
    let (mut fitting, mut blocked) = (Vec::new(), Vec::new());
    for (check, ask, over) in raw {
        if ask.is_empty() && over.is_empty() {
            continue;
        }
        let key = (
            check.clone(),
            ask.keys().chain(over.keys()).cloned().collect(),
        );
        if !seen.insert(key) {
            continue;
        }
        let title = check_title(ctx.lib, &check).unwrap_or_else(|| check.clone());
        let fits = !ask.is_empty();
        let b = bearings(
            &views,
            &ring,
            &check,
            if fits { &ask } else { &over },
            !fits,
        );
        let mut p = Probe {
            check,
            title,
            cost: cost(if fits { &ask } else { &over }),
            value: b.iter().map(|x| x.weight).sum(),
            bearings: b,
            lines: ask,
            blocked: over,
        };
        if p.value == 0 || p.cost == 0 {
            continue;
        }
        if fits {
            fitting.push(p);
        } else {
            p.lines = BTreeMap::new();
            blocked.push(p);
        }
    }
    fitting.sort_by(better);
    blocked.sort_by(better);
    Plan {
        views,
        ring,
        fitting,
        blocked,
    }
}

/// The last round: every probe that fits, each device taking the probes'
/// commands in order while they fit what is left of its budget.
pub fn union(ctx: &Ctx<'_>, plan: &Plan) -> Option<Probe> {
    let mut lines: BTreeMap<String, Lines> = BTreeMap::new();
    for p in &plan.fitting {
        for (d, pl) in &p.lines {
            let left = ctx.device(d).and_then(|x| ctx.budget_left(x));
            let mut next = lines.get(d).cloned().unwrap_or_default();
            for l in pl {
                if !next.contains(l) {
                    next.push(l.clone());
                }
            }
            if left.is_none_or(|left| distinct(&next).len() <= left) {
                lines.insert(d.clone(), next);
            }
        }
    }
    if lines.is_empty() {
        return None;
    }
    let mut b: Vec<Bearing> = Vec::new();
    for p in &plan.fitting {
        for x in bearings(&plan.views, &plan.ring, &p.check, &lines, false) {
            if !b.iter().any(|y| y.cause == x.cause) {
                b.push(x);
            }
        }
    }
    b.sort_by_key(|x| x.rank);
    let checks: Vec<String> = {
        let mut seen = BTreeSet::new();
        plan.fitting
            .iter()
            .map(|p| p.check.clone())
            .filter(|c| seen.insert(c.clone()))
            .collect()
    };
    Some(Probe {
        check: checks.join(", "),
        title: format!(
            "The remaining checks for: {}",
            b.iter()
                .map(|x| x.title.as_str())
                .collect::<Vec<_>>()
                .join("; ")
        ),
        cost: cost(&lines),
        value: b.iter().map(|x| x.weight).sum(),
        bearings: b,
        lines,
        blocked: BTreeMap::new(),
    })
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Why this probe was asked: what it bears on, at what rank and cost, and
/// what came next.
pub fn why_chosen(p: &Probe, candidates: usize, rest: &[Probe]) -> String {
    let on: Vec<String> = p
        .bearings
        .iter()
        .map(|b| format!("{} (hypothesis {})", b.title, b.rank + 1))
        .collect();
    let mut s = format!(
        "It bears on {}, for {} on {}.",
        on.join("; "),
        plural(p.cost as usize, "command", "commands"),
        p.devices().join(", ")
    );
    if candidates > 1 {
        s.push_str(&format!(" Of {candidates} checks that could be asked, it settles the most for each command sent."));
    }
    let alternatives = alternatives(rest);
    if !alternatives.is_empty() {
        s.push_str(&format!(" Next best: {}.", alternatives.join("; ")));
    }
    s
}

/// Up to three other probes, briefly.
pub fn alternatives(rest: &[Probe]) -> Vec<String> {
    rest.iter().take(3).map(Probe::brief).collect()
}

fn standing_word(s: Standing) -> &'static str {
    match s {
        Standing::Found => "Found",
        Standing::Explained => "Found, explained by a likelier cause",
        Standing::RuledOut => "Ruled out",
        Standing::Open | Standing::NotChecked => "Still open",
        Standing::Unanswerable => "Cannot be checked here",
    }
}

/// What a round did to the hypotheses it bore on, and to any other that
/// moved.
pub fn outcome(before: &[View], after: &[View], bore_on: &[String]) -> String {
    let mut by: BTreeMap<u8, Vec<&str>> = BTreeMap::new();
    for v in after {
        let was = before
            .iter()
            .find(|b| b.cause == v.cause)
            .map(|b| b.standing);
        let moved = was.is_some_and(|w| {
            status_of(w) != status_of(v.standing)
                || (w == Standing::Unanswerable) != (v.standing == Standing::Unanswerable)
        });
        if !bore_on.contains(&v.cause) && !moved {
            continue;
        }
        let order = match v.standing {
            Standing::Found => 0,
            Standing::Explained => 1,
            Standing::RuledOut => 2,
            Standing::Open | Standing::NotChecked => 3,
            Standing::Unanswerable => 4,
        };
        by.entry(order).or_default().push(v.title.as_str());
    }
    if by.is_empty() {
        return "nothing changed".into();
    }
    let word = [
        Standing::Found,
        Standing::Explained,
        Standing::RuledOut,
        Standing::Open,
        Standing::Unanswerable,
    ];
    by.into_iter()
        .map(|(k, titles)| format!("{}: {}", standing_word(word[k as usize]), titles.join("; ")))
        .collect::<Vec<_>>()
        .join(". ")
}

fn status_of(s: Standing) -> HypothesisStatus {
    match s {
        Standing::Found => HypothesisStatus::Found,
        Standing::Explained => HypothesisStatus::Explained,
        Standing::RuledOut => HypothesisStatus::RuledOut,
        _ => HypothesisStatus::NotChecked,
    }
}

/// What is still unknown at the end. `confident`: the cause the run
/// settled on, when it did, which is why what is still open was not asked.
pub fn unknowns(views: &[View], confident: Option<&str>) -> Vec<Unknown> {
    let mut out = Vec::new();
    for v in views {
        let (state, why) = match v.standing {
            Standing::RuledOut | Standing::Explained => continue,
            Standing::Found if !v.uncertain => continue,
            Standing::Found => (
                "found",
                format!(
                    "found with {}% confidence, below the {}% that settles it",
                    (v.confidence * 100.0).round(),
                    (CONFIDENT * 100.0).round()
                ),
            ),
            Standing::Open if confident.is_some() => (
                "not_checked",
                format!(
                    "not asked: {} was found with confidence first",
                    confident.unwrap_or_default()
                ),
            ),
            Standing::Open | Standing::NotChecked => {
                // Each reason once, with a few of its devices: a large
                // scope leaves the same reason on many.
                let mut whys: Vec<String> = crate::report::by_reason(&v.left)
                    .into_iter()
                    .map(|(why, devices)| format!("{}: {why}", crate::report::few(&devices, 3)))
                    .collect();
                if whys.is_empty() && !v.note.is_empty() {
                    whys.push(v.note.trim_end_matches('.').to_string());
                }
                ("not_checked", whys.join("; "))
            }
            Standing::Unanswerable => (
                "cannot_be_checked",
                v.note.trim_end_matches('.').to_string(),
            ),
        };
        let devices = if v.standing == Standing::Open && confident.is_some() {
            v.left
                .iter()
                .map(|g| HypothesisGap {
                    device: g.device.clone(),
                    why: if g.why.starts_with("not asked yet") {
                        why.clone()
                    } else {
                        g.why.clone()
                    },
                })
                .collect()
        } else {
            v.left.clone()
        };
        out.push(Unknown {
            cause: v.cause.clone(),
            title: v.title.clone(),
            state: state.into(),
            why,
            devices,
        });
    }
    out
}

/// The check to ask next, as a report names it. `blocked`: why it was not
/// asked, when it was over the budget.
pub fn next_check(p: &Probe, blocked: Option<String>) -> NextCheck {
    let settles: Vec<String> = p.bearings.iter().map(|b| b.title.clone()).collect();
    NextCheck {
        check: p.check.clone(),
        title: p.title.clone(),
        devices: p.devices(),
        commands: p.commands(),
        cost: p.cost as usize,
        why: format!(
            "It would settle or support {} for {}.",
            settles.join("; "),
            plural(p.cost as usize, "command", "commands")
        ),
        settles,
        blocked,
    }
}

/// The best check left: one that fits, else the best of those over the
/// budget, with `over` as why it was not asked.
pub fn best_next(plan: &Plan, over: &str) -> Option<NextCheck> {
    match plan.fitting.first() {
        Some(p) => Some(next_check(p, None)),
        None => plan
            .blocked
            .first()
            .map(|p| next_check(p, Some(over.to_string()))),
    }
}

/// A round as the report keeps it.
pub fn round(
    n: usize,
    p: &Probe,
    why: String,
    alternatives: Vec<String>,
    outcome: String,
) -> Round {
    Round {
        n,
        check: p.check.clone(),
        title: p.title.clone(),
        devices: p.devices(),
        commands: p.commands(),
        cost: p.cost as usize,
        bears_on: p.bearings.iter().map(|b| b.cause.clone()).collect(),
        why,
        alternatives,
        outcome,
    }
}

/// The hypotheses after the quick checks, as one paragraph: each one's
/// rank, where it stands and the best check for it.
pub fn standing_sentence(plan: &Plan) -> String {
    let mut by_rank: Vec<&View> = plan.views.iter().collect();
    by_rank.sort_by_key(|v| v.rank);
    let mut parts: Vec<String> = Vec::new();
    for v in by_rank {
        let state = match v.standing {
            Standing::Found => format!("found ({}% confidence)", (v.confidence * 100.0).round()),
            Standing::Explained => "found, explained by a likelier cause".into(),
            Standing::RuledOut => "ruled out".into(),
            Standing::Open => "open".into(),
            Standing::NotChecked => "not checked".into(),
            Standing::Unanswerable => format!(
                "cannot be checked here ({})",
                v.note
                    .trim_start_matches("Cannot be checked here: ")
                    .trim_end_matches('.')
            ),
        };
        let best = plan
            .fitting
            .iter()
            .chain(plan.blocked.iter())
            .find(|p| p.bearings.iter().any(|b| b.cause == v.cause))
            .map(|p| format!("; best check: {}", p.brief()))
            .unwrap_or_default();
        parts.push(format!("{}. {}: {state}{best}", v.rank + 1, v.title));
    }
    let mut s = parts.join(". ");
    if !s.is_empty() {
        s.push('.');
    }
    if !plan.ring.is_empty() {
        s.push_str(&format!(
            " Asked first: {}, which the complaint names or are next to what it names.",
            plan.ring.iter().cloned().collect::<Vec<_>>().join(", ")
        ));
    }
    s
}

/// The validation the library applies to a class list.
pub fn valid_classes(on: &[String]) -> Result<(), String> {
    match on.iter().find(|c| !CLASSES.contains(&c.as_str())) {
        Some(c) => Err(format!(
            "{c} is not a device class; they are {}",
            CLASSES.join(", ")
        )),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(check: &str, devices: &[&str], cost: u64, bearings: &[(usize, u64)]) -> Probe {
        Probe {
            check: check.into(),
            title: check.into(),
            lines: devices
                .iter()
                .map(|d| {
                    (
                        d.to_string(),
                        vec![(check.to_string(), format!("show {check}"))],
                    )
                })
                .collect(),
            blocked: BTreeMap::new(),
            bearings: bearings
                .iter()
                .map(|(rank, w)| Bearing {
                    cause: format!("h{rank}"),
                    title: format!("h{rank}"),
                    rank: *rank,
                    weight: *w,
                })
                .collect(),
            value: bearings.iter().map(|(_, w)| w).sum(),
            cost,
        }
    }

    fn first(mut v: Vec<Probe>) -> String {
        v.sort_by(better);
        v[0].check.clone()
    }

    /// Worth per command decides: w1 on three commands loses to w2 on one
    /// exactly when w1 / 3 < w2.
    #[test]
    fn the_most_worth_per_command_is_asked_first() {
        let w = W / 4;
        assert_eq!(
            first(vec![
                probe("a", &["X"], 3, &[(0, 3 * w - 1)]),
                probe("b", &["X"], 1, &[(1, w)])
            ]),
            "b"
        );
        assert_eq!(
            first(vec![
                probe("a", &["X"], 3, &[(0, 3 * w + 1)]),
                probe("b", &["X"], 1, &[(1, w)])
            ]),
            "a"
        );
        // Equal worth per command goes to the tie-breaks.
        assert_eq!(
            first(vec![
                probe("a", &["X"], 3, &[(1, 3 * w)]),
                probe("b", &["X"], 1, &[(1, w)])
            ]),
            "b",
            "the cheaper, at equal worth and rank"
        );
    }

    #[test]
    fn ties_break_in_order() {
        // More hypotheses settled.
        assert_eq!(
            first(vec![
                probe("a", &["X"], 2, &[(0, 2)]),
                probe("b", &["X"], 2, &[(1, 1), (2, 1)])
            ]),
            "b"
        );
        // The higher-ranked hypothesis.
        assert_eq!(
            first(vec![
                probe("a", &["X"], 1, &[(2, 4)]),
                probe("b", &["X"], 1, &[(1, 4)])
            ]),
            "b"
        );
        // The cheaper.
        assert_eq!(
            first(vec![
                probe("a", &["X"], 2, &[(1, 8)]),
                probe("b", &["X"], 1, &[(1, 4)])
            ]),
            "b"
        );
        // Fewer devices.
        assert_eq!(
            first(vec![
                probe("a", &["X", "Y"], 2, &[(1, 8)]),
                probe("b", &["Z"], 2, &[(1, 8)])
            ]),
            "b"
        );
        // The check's id, then the devices.
        assert_eq!(
            first(vec![
                probe("b", &["X"], 1, &[(1, 8)]),
                probe("a", &["Y"], 1, &[(1, 8)])
            ]),
            "a"
        );
        let mut v = [
            probe("a", &["Y"], 1, &[(1, 8)]),
            probe("a", &["X"], 1, &[(1, 8)]),
        ];
        v.sort_by(better);
        assert_eq!(v[0].devices(), ["X"]);
    }

    /// The same probes in any order give the same choice.
    #[test]
    fn the_choice_does_not_depend_on_the_order_given() {
        let all = vec![
            probe("a", &["X"], 2, &[(0, W)]),
            probe("b", &["Y"], 1, &[(1, W / 2)]),
            probe("c", &["X", "Y"], 3, &[(0, W), (2, W / 3)]),
            probe("d", &["Z"], 1, &[(1, W / 2)]),
        ];
        let mut forward = all.clone();
        let mut backward: Vec<Probe> = all.into_iter().rev().collect();
        forward.sort_by(better);
        backward.sort_by(better);
        assert_eq!(forward, backward);
    }

    /// A probe over every device's budget is never asked, and the blocked
    /// ones are ordered the same way, so the best of them can be named as
    /// the next check.
    #[test]
    fn a_blocked_probe_is_ordered_for_the_next_check_but_never_asked() {
        let mut over = probe("over", &["X"], 1, &[(0, W)]);
        over.blocked = std::mem::take(&mut over.lines);
        let mut worse = probe("worse", &["X"], 2, &[(3, W / 4)]);
        worse.blocked = std::mem::take(&mut worse.lines);
        let mut blocked = [worse, over];
        blocked.sort_by(better);
        assert_eq!(blocked[0].check, "over");
        assert_eq!(
            blocked[0].devices(),
            ["X"],
            "a blocked probe still names its devices"
        );
        assert!(blocked[0].ids().is_empty(), "and asks none of them");
        let next = next_check(
            &blocked[0],
            Some("over this run's budget of 3 commands per device".into()),
        );
        assert_eq!(
            (next.check.as_str(), next.cost, next.commands.as_slice()),
            ("over", 1, ["X: show over".to_string()].as_slice())
        );
    }

    /// Every rank's weight, and its half and quarter, are whole numbers.
    #[test]
    fn the_weights_divide_evenly() {
        for rank in 0..16u64 {
            let w = W / (rank + 1);
            assert_eq!(w * (rank + 1), W, "rank {rank}");
            assert_eq!((w >> 1) * 2, w, "rank {rank} halved");
            assert_eq!((w >> 2) * 4, w, "rank {rank} halved twice");
        }
    }

    /// What is still unknown gives each reason once, with a few of the
    /// devices it holds for and how many more; every device is still kept.
    #[test]
    fn what_is_unknown_gives_each_reason_once() {
        let mut left: Vec<HypothesisGap> = (1..=200)
            .map(|i| HypothesisGap {
                device: format!("SW{i}"),
                why: "not asked yet: `show interfaces trunk`".into(),
            })
            .collect();
        left.insert(
            1,
            HypothesisGap {
                device: "CORE".into(),
                why: "not reached".into(),
            },
        );
        let v = View {
            cause: "trunk_vlan_pruned".into(),
            title: "VLAN pruned from a trunk".into(),
            why: String::new(),
            anchor: "x.trunk_vlan_pruned".into(),
            analysis: true,
            standing: Standing::Open,
            found: None,
            confidence: 0.0,
            severity: None,
            uncertain: false,
            rank: 0,
            weight: W,
            states: BTreeMap::new(),
            note: String::new(),
            left,
            explains: Vec::new(),
        };
        let u = unknowns(&[v], None);
        assert_eq!(
            u[0].why,
            "SW1, SW2, SW3 and 197 more: not asked yet: `show interfaces trunk`; CORE: not reached"
        );
        assert_eq!(u[0].devices.len(), 201);
    }

    #[test]
    fn a_name_is_matched_as_a_whole_word_and_an_address_by_its_network() {
        assert!(tokens("Users behind ACC-2 cannot print.").contains(&"acc-2".to_string()));
        assert!(!tokens("Users behind ACC-21 cannot print").contains(&"acc-2".to_string()));
        assert_eq!(
            addresses("from 10.1.2.3 to 192.0.2.77/24."),
            vec![
                u32::from(std::net::Ipv4Addr::new(10, 1, 2, 3)),
                u32::from(std::net::Ipv4Addr::new(192, 0, 2, 0))
            ]
        );
        assert!(valid_classes(&["switch".into(), "wireless_controller".into()]).is_ok());
        assert!(valid_classes(&["toaster".into()]).is_err());
    }
}
