//! A plan: the steps of a whole job over several devices, as the assistant
//! wrote them from the engineer's document, and the record of what became
//! of each.

use serde::{Deserialize, Serialize};

/// What a step does, which decides how it is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepKind {
    /// Configuration lines of a network device.
    Config,
    /// Commands that act on a network device and are not configuration.
    Command,
    /// PowerShell that changes a Windows server.
    Windows,
    /// A signing request out of a Palo Alto firewall, or the signed
    /// certificate into it ([`super::certificate`]).
    Certificate,
    /// Reads only: its check is all there is of it.
    Check,
}

/// A step as the assistant gives it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    #[serde(rename = "target")]
    pub device: String,
    pub title: String,
    /// The part of the job it belongs to, as the document names it.
    #[serde(default)]
    pub part: String,
    pub kind: StepKind,
    /// The exact lines, one command each.
    #[serde(default)]
    pub commands: Vec<String>,
    /// Commands that only read, run after the step: what they print is
    /// kept, and searched for `expect`.
    #[serde(default)]
    pub check: Vec<String>,
    /// Texts the check has to print for the step to have worked.
    #[serde(default)]
    pub expect: Vec<String>,
    /// What takes the step back on a Windows server, exact lines. A
    /// network device is put back by its own rollback.
    #[serde(default)]
    pub undo: Vec<String>,
    /// Why there is nothing to take back, where `undo` is empty.
    #[serde(default)]
    pub undo_note: String,
    /// The document and section the step comes from.
    pub source: String,
    /// The name a certificate or a certificate request in the check's
    /// output is kept under, for a later step.
    #[serde(default)]
    pub save_as: String,
    /// The saved Windows login to use, where the engineer said which.
    #[serde(default)]
    pub login: String,
}

/// What the assistant proposes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub title: String,
    pub reason: String,
    /// What must hold for the whole job, as the engineer or the document
    /// says: kept with the plan and shown at every checkpoint.
    #[serde(default)]
    pub constraints: Vec<String>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StepStatus {
    Pending,
    Running,
    Done,
    Failed,
    /// Not reached: a step before it failed, or the plan was stopped.
    NotRun,
    Undone,
    UndoFailed,
}

/// A step and what became of it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepRecord {
    #[serde(flatten)]
    pub step: Step,
    pub status: StepStatus,
    /// The part it is run in, from nought ([`super::parts`]).
    #[serde(default)]
    pub part_no: usize,
    /// What could cut the device off, by line, as the card shows it.
    #[serde(default)]
    pub warnings: Vec<crate::mcp::changes::risk::HardBlock>,
    /// How a step for a Windows server reaches it: `ssh`; empty for a
    /// network device. Written when the plan is recorded, and never read
    /// from a proposal.
    #[serde(default)]
    pub transport: String,
    /// The SSH port of the Windows server a step goes to, as the card
    /// showed it when the plan was approved: the step goes to that port or
    /// is not sent. Nought for a network device.
    #[serde(default)]
    pub ssh_port: u16,
    /// Whether anything of it was sent: what was not is not taken back.
    #[serde(default)]
    pub sent: bool,
    /// Only its check is run: a repair before it did the work.
    #[serde(default)]
    pub recheck: bool,
    /// Written by the assistant after the approval, to put a failed step
    /// right.
    #[serde(default)]
    pub repair: bool,
    /// What the check printed before the step was run.
    #[serde(default)]
    pub before: String,
    /// What the step and its check printed.
    #[serde(default)]
    pub output: String,
    /// Why it failed, or what was done in place of it.
    #[serde(default)]
    pub message: String,
    /// The change of the ordinary record a network step was made as.
    #[serde(default)]
    pub change_id: String,
    #[serde(default)]
    pub started_ms: Option<i64>,
    #[serde(default)]
    pub ended_ms: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlanStatus {
    Pending,
    Denied,
    TimedOut,
    Running,
    /// A part is done and checked, and waits for the engineer's review.
    Review,
    /// A step failed; the assistant may put it right within the plan.
    Stopped,
    /// A repair holds lines that were not approved, and waits for that.
    Repair,
    Done,
    Interrupted,
    /// Taken back by the engineer: nothing of it runs again.
    TakenBack,
}

impl PlanStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            PlanStatus::Pending => "pending",
            PlanStatus::Denied => "denied",
            PlanStatus::TimedOut => "timedOut",
            PlanStatus::Running => "running",
            PlanStatus::Review => "review",
            PlanStatus::Stopped => "stopped",
            PlanStatus::Repair => "repair",
            PlanStatus::Done => "done",
            PlanStatus::Interrupted => "interrupted",
            PlanStatus::TakenBack => "takenBack",
        }
    }
}

/// A secret the engineer types on the card, and every line it goes into.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Slot {
    /// Its name in the plan; a slot without one is of its own line alone.
    pub name: String,
    /// The steps it is used in, counted from one.
    pub steps: Vec<usize>,
    /// What the line sets, for the field's label.
    pub label: String,
}

/// A plan as the project keeps it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub id: String,
    pub project_id: String,
    pub proposer: String,
    pub title: String,
    pub reason: String,
    pub status: PlanStatus,
    pub created_ms: i64,
    pub deadline_ms: i64,
    #[serde(default)]
    pub decided_ms: Option<i64>,
    #[serde(default)]
    pub decided_by: String,
    pub steps: Vec<StepRecord>,
    #[serde(default)]
    pub constraints: Vec<String>,
    /// What was decided on the way: the approval, each repair and why, what
    /// the engineer wrote at a checkpoint.
    #[serde(default)]
    pub decisions: Vec<String>,
    /// Whether each part waits for the engineer's review before the next.
    #[serde(default)]
    pub pause: bool,
    /// The certificates and requests handed from one step to another, by
    /// name. Public, as everything in them is.
    #[serde(default)]
    pub certificates: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub slots: Vec<Slot>,
    #[serde(default)]
    pub note: String,
}
