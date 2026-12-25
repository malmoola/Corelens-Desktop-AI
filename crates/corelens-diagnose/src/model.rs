//! What a run is given and what it gives back.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::playbook::{Depth, FixKind, Layer, Severity};

/// What was asked to be diagnosed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Scope {
    Project,
    Site {
        site: String,
    },
    Devices {
        devices: Vec<String>,
    },
    /// Between two endpoints: a device's name or an address.
    Path {
        src: String,
        dst: String,
    },
}

impl Scope {
    /// The same scope is the same key, so runs of it can be compared.
    pub fn key(&self) -> String {
        match self {
            Scope::Project => "project".into(),
            Scope::Site { site } => format!("site:{}", site.to_lowercase()),
            Scope::Devices { devices } => {
                let mut d: Vec<String> = devices.iter().map(|x| x.to_lowercase()).collect();
                d.sort();
                d.dedup();
                format!("devices:{}", d.join(","))
            }
            Scope::Path { src, dst } => {
                format!("path:{}>{}", src.to_lowercase(), dst.to_lowercase())
            }
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Scope::Project => "the whole project".into(),
            Scope::Site { site } => format!("site {site}"),
            Scope::Devices { devices } if devices.len() == 1 => devices[0].clone(),
            Scope::Devices { devices } => {
                format!("{} devices ({})", devices.len(), devices.join(", "))
            }
            Scope::Path { src, dst } => format!("the path from {src} to {dst}"),
        }
    }
}

/// One command's answer from one device.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Output {
    pub command_id: String,
    pub command: String,
    /// The text, when the device answered.
    pub text: Option<String>,
    /// Why there is none: refused, timed out, the session dropped.
    pub error: Option<String>,
    /// When the device answered, in milliseconds since the epoch; 0 when
    /// not known.
    #[serde(default)]
    pub at_ms: i64,
}

/// One device as the run reached it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeviceInput {
    pub name: String,
    pub address: String,
    /// The ntc platform its playbook is filed under; empty when unknown.
    pub platform: String,
    pub role: String,
    pub site: String,
    /// Why nothing could be asked at all (unreachable, no login, no
    /// playbook); `None` once logged in.
    pub unreachable: Option<String>,
    pub outputs: Vec<Output>,
    /// The newest configuration Corelens backed up from it, when there is one.
    #[serde(default)]
    pub stored: Option<Stored>,
    /// What the device is, from the model it reports: `switch`, `router`,
    /// `firewall`, `wireless_controller`, or empty when not known.
    #[serde(default)]
    pub class: String,
    /// What it was read through, where that is not its own command line:
    /// `its FortiGate FGT-1`, `the FMC Lab FMC`, `SNMP`. Where its answers
    /// are under another device of the run (an FMC's), it has no outputs
    /// of its own and that device's findings name it.
    #[serde(default)]
    pub via: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Stored {
    /// The capture's name, as get_config lists it.
    pub name: String,
    pub text: String,
}

/// A link of the project's diagram, with the ports it says.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TopoLink {
    pub a: String,
    pub a_port: String,
    pub b: String,
    pub b_port: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    /// Stable across runs: the check, the device and the key fields.
    pub id: String,
    pub check: String,
    pub title: String,
    pub layer: Layer,
    pub severity: Severity,
    /// The device it is on; for a finding about a link, the one a fix
    /// would change.
    pub device: String,
    pub says: String,
    pub fields: BTreeMap<String, String>,
    /// Lines from the device's own output (redacted) that show it.
    pub evidence: Vec<String>,
    /// The fix template this finding's root cause would use.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    /// The command whose answer it was read from, as sent; empty when it
    /// was read across devices or from more than one answer.
    #[serde(default)]
    pub command: String,
    /// When that command was answered, in milliseconds since the epoch; 0
    /// when not known.
    #[serde(default)]
    pub asked_ms: i64,
    /// Every answer it was read from, one or more per device it read: a
    /// finding compared across devices cites each device's command and
    /// when it was answered. Empty in a report stored before findings
    /// cited their answers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cites: Vec<Cite>,
}

impl Finding {
    /// Records what it was read from. Read from one answer of this run, it
    /// names that command and its time as well.
    pub fn cited(&mut self, cites: Vec<Cite>) {
        if let [one] = cites.as_slice() {
            if one.run.is_empty() && !one.command.is_empty() {
                self.command.clone_from(&one.command);
                self.asked_ms = one.at_ms;
            }
        }
        self.cites = cites;
    }
}

/// One answer a finding was read from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cite {
    pub device: String,
    /// The table its rows went into; empty when the text itself was read
    /// (a configuration compared line by line).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub table: String,
    /// The command as sent.
    pub command: String,
    /// When it was answered, Corelens's clock when the reply arrived, in
    /// milliseconds since the epoch; 0 when not known.
    pub at_ms: i64,
    /// The run it was answered in, when not this one: a comparison with the
    /// previous run cites that run's answer.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub run: String,
    /// `run` is a collection run, which a path was modeled over, not a
    /// diagnosis.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collected: bool,
}

/// The answer that filled some of a table's rows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    /// The command as sent.
    pub command: String,
    /// When it was answered, in milliseconds since the epoch; 0 when not
    /// known.
    pub asked_ms: i64,
    /// The rows of the table it filled.
    pub rows: std::ops::Range<usize>,
}

/// Table name → the answers that filled it, in the order they did.
pub type Sources = BTreeMap<String, Vec<Source>>;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Passed {
    pub check: String,
    pub title: String,
    pub layer: Layer,
    pub devices: Vec<String>,
    pub says: String,
}

/// Why a device has no answers when the run was stopped before its turn
/// ended.
pub const STOPPED: &str = "The run was stopped before this device was finished.";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NotChecked {
    pub device: String,
    /// The check, or `*` for everything on that device.
    pub check: String,
    /// What the check is called; empty for a whole device, and in a report
    /// stored before checks were named here.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    pub why: String,
    /// The device does not have what the check is about (it runs no BGP):
    /// nothing was missed.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub absent: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cause {
    pub id: String,
    pub title: String,
    pub severity: Severity,
    /// 0 to 1.
    pub confidence: f64,
    pub why: String,
    /// The findings this explains, the anchor first.
    pub findings: Vec<String>,
    pub supporting: Vec<String>,
    pub ruling_out: Vec<String>,
    /// What could be lost, not what is broken: it is said beside the
    /// causes of the faults found, and is never the most likely of them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub risk: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StepStatus {
    /// Ready to become a proposal.
    Ready,
    /// A proposal waits in Corelens for the engineer.
    Proposed,
    /// Given as a suggestion only: the diagnosis was asked for by an AI
    /// set to diagnose only, so nothing was proposed on its behalf. The
    /// engineer proposes it from the report.
    Suggested,
    /// No command is written: the engineer chooses or the evidence did not
    /// give a value safe to put into one.
    Manual,
    /// Its proposal could not be made (the device's login failed, the
    /// vault was locked), so nothing waits for the engineer. The step's
    /// note says why, and it can be proposed again.
    NotProposed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanStep {
    pub seq: u32,
    pub cause: String,
    /// What was found on this step's device, where the cause is named for
    /// the device at the other end of the link: why this one is changed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub at_this_end: String,
    pub device: String,
    pub kind: FixKind,
    pub title: String,
    pub commands: Vec<String>,
    pub verify: Vec<String>,
    pub impact: String,
    pub rollback: String,
    /// Filled by Corelens from the change layer's own assessment.
    pub risk: String,
    pub status: StepStatus,
    pub note: String,
    pub proposal_id: Option<String>,
    /// The API change (Meraki, FMC) this step was proposed as, where the
    /// fix goes through a vendor's API rather than a command line.
    #[serde(default)]
    pub api_proposal_id: Option<String>,
    /// What applies it when it is not a device's command line: `meraki`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// The API call that would apply it, for the change path to take.
    /// A fix made through a manager's REST API: the request that would
    /// make it and, for an FMC, the deployment after it. Nothing here is
    /// sent by Diagnose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api: Option<ApiCall>,
}

/// One API call a plan step proposes, filled in from the finding.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiCall {
    /// `meraki`, `fmc`, `cdfmc` or `ise`.
    #[serde(default)]
    pub target: String,
    pub method: String,
    /// Under the API's own address; for `cdfmc`, the regional host's
    /// cloud-delivered FMC prefix is already in front.
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<serde_json::Value>,
    /// Each setting the body changes and its value now, where the finding
    /// says it.
    #[serde(default)]
    pub before: std::collections::BTreeMap<String, String>,
    /// GET the object at `path` first, lay `body` over it, PUT the whole.
    #[serde(default)]
    pub merge: bool,
    /// What must be read or decided when it is applied, in plain words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The deployment that makes an FMC change take effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub then: Option<Box<ApiCall>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceResult {
    pub name: String,
    pub address: String,
    pub platform: String,
    pub reached: bool,
    pub error: Option<String>,
    pub commands_run: usize,
    pub commands_failed: usize,
    /// What it was read through, where that is not its own command line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunDiff {
    pub previous_id: String,
    pub previous_ms: i64,
    pub new: Vec<String>,
    /// Findings of the previous run not found this time, as it said them.
    pub resolved: Vec<String>,
    pub unchanged: usize,
    /// Findings of the previous run that this one did not look at again
    /// (their device was not read, or their command not asked), as it said
    /// them: neither here nor gone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_checked: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HopCheck {
    pub what: String,
    pub ok: bool,
    pub detail: String,
    /// It passes traffic, but not cleanly: errors on a port, or a finding
    /// below critical. Never set on a check that is not `ok`.
    #[serde(default)]
    pub warn: bool,
    /// The finding it is, by id; empty for a check read from a table.
    #[serde(default)]
    pub finding: String,
    /// The command whose answer it was read from, as sent; empty when not
    /// known.
    #[serde(default)]
    pub command: String,
    /// When that command was answered, in milliseconds since the epoch; 0
    /// when not known.
    #[serde(default)]
    pub asked_ms: i64,
    /// It was answered in the collection run the path was modeled over, not
    /// in this diagnosis.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hop {
    pub device: String,
    pub in_port: String,
    pub out_port: String,
    pub checks: Vec<HopCheck>,
    /// The findings at warning or critical on this device in the layers
    /// that forward traffic (1, 2, 3 and the firewall), by id: the hop may
    /// pass the packet, but it is degraded.
    #[serde(default)]
    pub faults: Vec<String>,
}

/// How a modeled path stops before the far end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndKind {
    /// The device has no route onward, or a null route: what its routing
    /// table says now can show that to be out of date.
    NoRoute,
    /// It is dropped for another reason: a policy that denies it, a loop, a
    /// port that is down. The device has a route all the same.
    Dropped,
    /// Where it goes on from there was not read, so it is not known.
    Unknown,
}

/// Where a modeled path stops before the far end, and why.
#[derive(Debug, Clone)]
pub struct PathEnd {
    pub device: String,
    pub kind: EndKind,
    /// Why, as a sentence without its full stop.
    pub why: String,
    /// The route or rule it was read from.
    pub evidence: Vec<String>,
    /// The answers of the collection run those stand in.
    pub cites: Vec<Cite>,
}

/// One of the paths a packet may take between the two ends.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PathLeg {
    pub hops: Vec<Hop>,
    /// The index of the first hop where it breaks.
    pub first_break: Option<usize>,
    /// The device a modeled path stops at before the far end; none for one
    /// that arrives, or that follows the drawn links.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ends_at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PathResult {
    pub src: String,
    pub dst: String,
    pub hops: Vec<Hop>,
    /// The index of the first hop where it breaks.
    pub first_break: Option<usize>,
    /// What this computer's ping and traceroute saw.
    pub probe: Vec<String>,
    pub note: String,
    /// Every path the packet may take, each walked as `hops` is: the
    /// first is `hops` itself, the rest the other equal-cost paths.
    #[serde(default)]
    pub legs: Vec<PathLeg>,
    /// What is not known of how an end is plugged in, as sentences: a
    /// device that was left off the path for it was not checked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub open_ends: Vec<String>,
    /// The path was modeled over a collection run, which says where it
    /// stops; not taken from the links as they are drawn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub modeled: bool,
}

impl PathResult {
    /// Whether some of the way was not looked at: a path stops before the
    /// far end, or how an end is plugged in is not known.
    pub fn incomplete(&self) -> bool {
        !self.open_ends.is_empty() || self.legs.iter().any(|l| l.ends_at.is_some())
    }
}

/// The tables the analyses read, per device, kept with the run so the
/// next one can say what moved.
pub type Tables = BTreeMap<String, BTreeMap<String, Vec<BTreeMap<String, String>>>>;

/// What was read of a device this run did not read, by an earlier
/// diagnosis or a collection run.
#[derive(Debug, Clone, Default)]
pub struct Beside {
    pub tables: BTreeMap<String, Vec<BTreeMap<String, String>>>,
    pub role: String,
    /// When the diagnosis or the collection run began.
    pub at_ms: i64,
    /// Read by a collection run; by a diagnosis otherwise.
    pub collected: bool,
}

/// A fault between a device this run read and one it did not: what the
/// first says now, beside what was read of the second before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownBefore {
    /// The device of this run.
    pub device: String,
    /// The one read before.
    pub beside: String,
    pub at_ms: i64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collected: bool,
    pub check: String,
    pub says: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub id: String,
    pub scope: Scope,
    pub depth: Depth,
    pub symptom: Option<String>,
    pub started_ms: i64,
    pub finished_ms: i64,
    pub cancelled: bool,
    pub summary: Vec<String>,
    pub devices: Vec<DeviceResult>,
    pub causes: Vec<Cause>,
    pub findings: Vec<Finding>,
    pub passed: Vec<Passed>,
    pub not_checked: Vec<NotChecked>,
    pub plan: Vec<PlanStep>,
    pub diff: Option<RunDiff>,
    pub path: Option<PathResult>,
    /// The playbooks used, `platform@version`, so a report says what it was
    /// judged by.
    pub playbooks: Vec<String>,
    pub tables: Tables,
    /// Device name → the answers that filled each of its tables, kept with
    /// the run so the next one can cite what it compares with.
    #[serde(default)]
    pub sources: BTreeMap<String, Sources>,
    /// The symptom playbook the complaint matched, `id@version`.
    #[serde(default)]
    pub symptom_playbook: Option<String>,
    /// What that playbook considered, and what became of each.
    #[serde(default)]
    pub hypotheses: Vec<Hypothesis>,
    /// How the run went, stage by stage: what was asked and why it went on.
    #[serde(default)]
    pub timeline: Vec<TimelineStep>,
    /// Patterns the engineer saved from verified fixes that a complaint
    /// like this one matches.
    #[serde(default)]
    pub seen_before: Vec<SeenBefore>,
    /// What each domain specialist looked at and found.
    #[serde(default)]
    pub specialists: Vec<SpecialistSummary>,
    /// An automatic run's checks after the quick ones, one at a time, and
    /// what they left unknown.
    #[serde(default)]
    pub investigation: Option<Investigation>,
    /// Every command the run sent a device, in the order each device was
    /// asked, with when it was answered. Empty in a report stored before
    /// runs kept it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asked: Vec<Asked>,
    /// The investigation the engineer approved that an assistant ran this
    /// inside, by its id; none for any other run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inside: Option<String>,
    /// The faults known from what was read before of the devices beside
    /// those of this run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub known_before: Vec<KnownBefore>,
}

/// One command a run sent a device.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Asked {
    pub device: String,
    /// The command as sent.
    pub command: String,
    /// When the reply arrived, Corelens's clock, in milliseconds since the
    /// epoch; 0 when not known.
    pub at_ms: i64,
    /// What went wrong instead of an answer, or why the answer said nothing:
    /// the device refused the command, or its output could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Asked {
    /// The commands `devices` were sent, in the order each was asked:
    /// every output but a command listed as not asked.
    pub fn of(devices: &[DeviceInput]) -> Vec<Asked> {
        devices
            .iter()
            .flat_map(|d| {
                d.outputs
                    .iter()
                    .filter(|o| {
                        o.text.is_some()
                            || !o
                                .error
                                .as_deref()
                                .is_some_and(|e| e.starts_with("not asked"))
                    })
                    .map(|o| Asked {
                        device: d.name.clone(),
                        command: o.command.clone(),
                        at_ms: o.at_ms,
                        error: if o.text.is_some() {
                            None
                        } else {
                            o.error.clone()
                        },
                    })
            })
            .collect()
    }
}

/// How an automatic run went after the quick checks: each check it chose,
/// why it stopped, what it could not settle and what to ask next.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Investigation {
    pub rounds: Vec<Round>,
    pub stopped: String,
    pub unknown: Vec<Unknown>,
    pub next: Option<NextCheck>,
    /// The symptom playbook's notes, when no next check can be named and
    /// the run did not settle.
    pub by_hand: Vec<String>,
    /// The run ended on a cause a warning or worse, with the confidence
    /// that settles it: nothing more needs asking.
    pub settled: bool,
    /// After its checks, the rest of every playbook was asked, as in a full
    /// run.
    pub rest_asked: bool,
}

/// One check an investigation asked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Round {
    pub n: usize,
    pub check: String,
    pub title: String,
    pub devices: Vec<String>,
    /// `DEVICE: command`.
    pub commands: Vec<String>,
    pub cost: usize,
    /// The hypotheses it bore on, by cause.
    pub bears_on: Vec<String>,
    pub why: String,
    /// The next best checks, briefly.
    pub alternatives: Vec<String>,
    pub outcome: String,
}

/// A hypothesis an investigation could not settle.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Unknown {
    pub cause: String,
    pub title: String,
    /// `found` (not with confidence), `not_checked` or `cannot_be_checked`.
    pub state: String,
    pub why: String,
    pub devices: Vec<HypothesisGap>,
}

/// The check an investigation would ask next.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NextCheck {
    pub check: String,
    pub title: String,
    pub devices: Vec<String>,
    /// `DEVICE: command`.
    pub commands: Vec<String>,
    pub cost: usize,
    /// The hypotheses it would settle or support.
    pub settles: Vec<String>,
    pub why: String,
    /// Why it was not asked, when the budget stopped it.
    pub blocked: Option<String>,
}

/// A device a hypothesis was not settled on, and why.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HypothesisGap {
    pub device: String,
    pub why: String,
}

/// One specialist's part of a run.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpecialistSummary {
    pub id: String,
    pub title: String,
    /// Called on for this run: named as its focus, or by the complaint's
    /// hypotheses.
    pub called: bool,
    pub passed: usize,
    pub findings: usize,
    pub worst: Option<crate::playbook::Severity>,
    pub not_checked: usize,
    /// The causes it found, by title.
    pub causes: Vec<String>,
}

/// A saved pattern as a run is given it: what the complaint was about (its
/// symptom playbook) and what the cause was, always; the complaint's words
/// and the fix's commands only for the project it was saved in.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatternIn {
    pub id: i64,
    pub saved_ms: i64,
    /// The symptom playbook the complaint matched, by id.
    pub playbook: String,
    /// The cause, by its id in causes.yaml.
    pub cause: String,
    pub platform: String,
    pub same_project: bool,
    pub symptom: String,
    pub commands: Vec<String>,
    /// The diagnosis it was saved from.
    pub run_id: String,
}

/// A saved pattern a run's complaint matches, and whether this run found
/// the same cause.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeenBefore {
    pub pattern: i64,
    pub saved_ms: i64,
    pub cause: String,
    /// The cause in general words, never one customer's names.
    pub title: String,
    pub platform: String,
    pub found_now: bool,
    pub same_project: bool,
    /// Only for the project it was saved in.
    pub symptom: String,
    pub commands: Vec<String>,
    pub run_id: String,
}

/// One stage of a run.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineStep {
    pub at_ms: i64,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HypothesisStatus {
    Found,
    /// Its check found something, which a likelier cause explains.
    Explained,
    RuledOut,
    NotChecked,
}

/// One cause a symptom playbook considered.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hypothesis {
    pub cause: String,
    pub title: String,
    pub status: HypothesisStatus,
    pub why: String,
    /// The report's cause id, when it was found.
    pub found: Option<String>,
    /// Not settled: each device it could not be settled on, and why.
    #[serde(default)]
    pub left: Vec<HypothesisGap>,
    /// Why it cannot be checked here, or how it was narrowed.
    #[serde(default)]
    pub note: String,
}

impl Report {
    /// The most likely cause of what is wrong; none where all there is to
    /// say is a risk.
    pub fn top_cause(&self) -> Option<&Cause> {
        self.causes.first().filter(|c| !c.risk)
    }

    pub fn finding(&self, id: &str) -> Option<&Finding> {
        self.findings.iter().find(|f| f.id == id)
    }
}
