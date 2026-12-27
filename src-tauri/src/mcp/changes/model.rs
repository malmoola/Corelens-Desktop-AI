use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Change,
    Save,
    /// Puts one device of an earlier change back, by the one mechanism it
    /// names ([`rollback`]).
    Rollback,
    /// Keeps one device's change whose checks failed, by confirming it
    /// before the device's own timer takes it back.
    Keep,
    /// Sends commands that act on a device and are not configuration
    /// ([`command`]).
    Command,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChangeStatus {
    Pending,
    Denied,
    TimedOut,
    Withdrawn,
    Running,
    Done,
    Failed,
    Interrupted,
}

impl ChangeStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ChangeStatus::Pending => "pending",
            ChangeStatus::Denied => "denied",
            ChangeStatus::TimedOut => "timedOut",
            ChangeStatus::Withdrawn => "withdrawn",
            ChangeStatus::Running => "running",
            ChangeStatus::Done => "done",
            ChangeStatus::Failed => "failed",
            ChangeStatus::Interrupted => "interrupted",
        }
    }

    pub(super) fn open(self) -> bool {
        matches!(self, ChangeStatus::Pending | ChangeStatus::Running)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TargetStatus {
    Pending,
    Denied,
    /// Approved, not reached: the batch stopped before it.
    NotRun,
    Running,
    /// A line was refused; what was entered was rolled back.
    PushFailed,
    Verified,
    /// Pushed, and a check failed; rollback is offered.
    VerifyFailed,
    /// Waiting for the device to roll back by itself (an unconfirmed
    /// commit or revert timer).
    DeviceRollingBack,
    RolledBack,
    RollbackFailed,
    /// Kept on the engineer's approval although its checks failed: the
    /// device's timer was confirmed.
    Kept,
    /// A keep that did not go through; the target's message says what was
    /// sent.
    KeepFailed,
    Saved,
    SaveFailed,
    /// Commands that are not configuration, typed and refused by nothing.
    CommandSent,
    /// Such a command was refused, did not end or was not sent.
    CommandFailed,
    Interrupted,
}

/// One check after a push.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub command: String,
    pub ok: bool,
    pub output: String,
}

/// The port a change was dialled on before its record said which.
pub(super) fn usual_port() -> u16 {
    crate::device_port::Over::Ssh.usual()
}

/// One device's part of a change.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub seq: u32,
    pub device: String,
    pub address: String,
    /// The SSH port the device was read on for the proposal, fixed then:
    /// its push, its checks, its save and its rollback are dialled there
    /// and nowhere else, since another box can answer on the address at
    /// another port. A record from before it was kept is of a device
    /// dialled on 22.
    #[serde(default = "usual_port")]
    pub port: u16,
    /// Whether that was a port the device kept itself in the project. Where
    /// it was not, a run that meets the device elsewhere afterwards does
    /// not stand in the way of a rollback to this one; a port the engineer
    /// has taken off the device or changed does.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub port_kept: bool,
    pub platform: Platform,
    pub platform_name: String,
    /// The lines as the engineer approves them, through the gate: a secret
    /// in one shows as the mark. The lines as typed are kept in memory for
    /// the push alone.
    pub commands: Vec<String>,
    /// Whether the gate took something out of `commands`: what the change
    /// sets may then be a value this record does not keep.
    #[serde(default)]
    pub touches_secret: bool,
    pub verify_commands: Vec<String>,
    /// How heavy each verify command is, in the same order.
    #[serde(default)]
    pub verify_ratings: Vec<verify::Rating>,
    pub assessment: Assessment,
    /// The predicted diff against the running configuration read for the
    /// proposal.
    pub predicted: Vec<DiffLine>,
    /// Whether `predicted` is a prediction from the configuration model
    /// (Cisco-style platforms) or the lines as typed.
    pub predicted_is_model: bool,
    pub rollback_plan: String,
    pub status: TargetStatus,
    pub message: String,
    pub checkpoint: Option<Checkpoint>,
    /// The running configuration before the push, redacted.
    pub snapshot: String,
    /// The diff the device's own configuration shows after the push.
    pub actual: Vec<DiffLine>,
    pub push: Vec<Exchange>,
    pub verification: Vec<Check>,
    pub rollback: Vec<Exchange>,
    /// What the device said when it was read back after its confirm timer:
    /// reads only.
    #[serde(default)]
    pub read_back: Vec<Exchange>,
    /// When the device will roll back by itself unless confirmed.
    pub confirm_by_ms: Option<i64>,
    /// When Corelens will read the device back by itself, its timer having
    /// run out: none where no read-back is due, and once the timer is
    /// settled.
    #[serde(default)]
    pub read_back_at_ms: Option<i64>,
    /// What the read-back after the device's timer found, where it settled
    /// the timer: none before that, and none where no read found anything.
    /// Kept apart from the status, which what came after (a rollback
    /// approved, say) moves on.
    #[serde(default)]
    pub read_back_found: Option<TimerFound>,
    /// What is read before the push and after it, chosen at proposal.
    #[serde(default)]
    pub check_plan: Option<checks::CheckPlan>,
    /// The readings before and after the push, compared fact by fact.
    #[serde(default)]
    pub checks: Option<checks::Checks>,
    pub updated_ms: i64,
    /// The running configuration read after the push, redacted: what a
    /// rollback planned later undoes from.
    #[serde(default)]
    pub after: String,
    /// A rollback's one mechanism; none on any other kind.
    #[serde(default)]
    pub mechanism: Option<rollback::Mechanism>,
    /// What a rollback that restores a whole configuration reads first,
    /// the device's own preview of the restore: the command whose reply is
    /// compared with the rollback's diff before anything is restored. None
    /// on reverse lines and on any other kind.
    #[serde(default)]
    pub preview: Option<String>,
    /// What a rollback would undo beyond the change it puts back, as the
    /// device's own preview showed it: approved with the rollback, or the
    /// rollback stops.
    #[serde(default)]
    pub also_undoes: Vec<DiffLine>,
    /// The mechanisms that already failed on this device for the change
    /// being put back, which a rollback proposed again does not name.
    #[serde(default)]
    pub failed_mechanisms: Vec<rollback::Mechanism>,
    /// The device's own confirm timer for this change, sized and frozen at
    /// proposal: the number the dialog shows is the number the push types.
    /// None where the device runs no timer, and on any other kind.
    #[serde(default)]
    pub timer: Option<safety::Timer>,
    /// The platform's safety net, as the dialog states it; none on a
    /// rollback, a keep or a save.
    #[serde(default)]
    pub safety_net: Option<safety::SafetyNet>,
    /// What the change reaches over the project's newest collection run,
    /// cited, with the devices read before and after it; a change's only.
    #[serde(default)]
    pub blast_radius: Option<impact_source::BlastRadius>,
    /// Every line the push types, in order, as the dialog shows it before
    /// approval; a change's only.
    #[serde(default)]
    pub typed: Vec<platform::typed::TypedLine>,
    /// The device's own diff of the change's lines in its candidate
    /// configuration, typed and discarded at proposal; a change's only, on
    /// the platforms that have one.
    #[serde(default)]
    pub trial: Option<platform::typed::Trial>,
    /// The lines (by their place in `commands`) whose secret the engineer
    /// types in the approval dialog, in place of [`secret_lines::SLOT`].
    #[serde(default)]
    pub secret_slots: Vec<usize>,
    /// How the change would be undone, as the dialog states it before
    /// approval, where Corelens works that out for the platform; a
    /// change's only.
    #[serde(default)]
    pub undo: Option<Undo>,
}

/// How a change would be undone, worked out before it is pushed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Undo {
    /// Whether Corelens can propose the undo by itself after the push.
    /// Where it cannot, approving needs the engineer's tick that it cannot.
    pub automatic: bool,
    /// In words, for the dialog.
    pub how: String,
    /// The lines that would undo it, through the gate.
    pub lines: Vec<String>,
}

impl Target {
    /// Where the device is dialled, as a person reads it: the port with the
    /// address wherever it is not 22.
    pub fn place(&self) -> String {
        crate::device_port::place(&self.address, self.port)
    }

    /// Whether approving this device needs the engineer's tick that the
    /// change cannot be undone by Corelens.
    pub fn irreversible(&self) -> bool {
        self.undo.as_ref().is_some_and(|u| !u.automatic)
    }
}

/// A change, as the record keeps it and the page shows it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub id: String,
    pub project_id: Option<String>,
    pub kind: Kind,
    /// `mcp` or `chat`.
    pub source: String,
    /// Who asked, as a person reads it: the MCP client's name, or the
    /// chat's provider and model.
    pub proposer: String,
    pub reason: String,
    pub created_ms: i64,
    pub deadline_ms: i64,
    pub status: ChangeStatus,
    pub decided_ms: Option<i64>,
    /// `operator`, `timeout`, `withdrawn`.
    pub decided_by: String,
    pub note: String,
    pub targets: Vec<Target>,
    /// The change and device a rollback or a keep is about.
    #[serde(default)]
    pub parent: Option<rollback::Parent>,
    /// The ticket, class and window the change board asks for. Never read
    /// by anything that approves.
    #[serde(default)]
    pub request: record::Request,
}

impl Target {
    /// Still waiting: on the device's confirm timer, or, after it, on the
    /// engineer's Read it now or Plan rollback. Nothing else reaches the device
    /// meanwhile: on Junos any commit confirms a waiting `commit
    /// confirmed`, and on IOS a save writes a change waiting on its revert
    /// timer to the configuration the device starts with.
    pub fn waiting(&self) -> bool {
        self.confirm_by_ms.is_some() || self.status == TargetStatus::DeviceRollingBack
    }

    /// The device's timer is settled: it no longer counts down, and no
    /// read-back of it is due.
    pub fn timer_settled(&mut self) {
        self.confirm_by_ms = None;
        self.read_back_at_ms = None;
    }
}

impl Change {
    /// Closed because the app stopped while it was open. A device whose
    /// confirm timer was running is left waiting, so Read it now is offered
    /// and nothing else reaches it until it has been read.
    pub fn interrupted(&mut self) {
        self.status = ChangeStatus::Interrupted;
        self.note = "Corelens closed while this was open; nothing further was done.".into();
        for t in &mut self.targets {
            if t.status == TargetStatus::Running && t.confirm_by_ms.is_some() {
                t.status = TargetStatus::DeviceRollingBack;
                // Nothing reads it back by itself after the app has closed.
                t.read_back_at_ms = None;
                t.message = "Corelens closed while this change waited on the device's confirm timer, before it was confirmed. The device rolls back by itself when the timer runs out, unless something else confirmed it; Read it now reads it and sends nothing else. Until then the device takes no other change or save.".into();
            } else if matches!(t.status, TargetStatus::Pending | TargetStatus::Running) {
                t.status = TargetStatus::Interrupted;
            }
        }
    }
}

/// What the engineer decided.
#[derive(Debug)]
pub enum Decision {
    /// The `seq`s approved, the rest denied; `typed`, those approved with
    /// the device's name typed.
    Approve {
        seqs: Vec<u32>,
        typed: Vec<u32>,
        /// What the engineer typed for each slot, by device and line: kept
        /// in memory for the push alone.
        values: Vec<SlotValue>,
        /// The devices whose change Corelens cannot undo, ticked as
        /// accepted.
        accepted: Vec<u32>,
    },
    Deny(String),
    /// Closed by Corelens, not by the engineer: what it was about was
    /// settled another way (the other of a rollback and a keep went
    /// through, or the device's timer took the change back).
    Withdraw(String),
}

/// What a read-back after a device's confirm timer found, where it
/// settled the timer, as the record keeps it for the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TimerFound {
    /// The device had put the configuration from before the change back by
    /// itself.
    RolledBackByDevice,
    /// The timer no longer waited and the change was still there.
    StillChanged,
    /// Whether the change was still there could not be told.
    Unknown,
}

/// A secret the engineer typed in the approval dialog for one line of one
/// device. Never serialised, and never printed. This copy, and the copy in
/// the set of secrets the push's records are held to, are zeroed when
/// dropped; not every copy is: the lines completed with it for the push
/// are ordinary strings, freed without being zeroed when the push ends,
/// and the app's log keeps the value for the life of the process so that
/// no line it writes can carry it.
pub struct SlotValue {
    pub seq: u32,
    pub line: usize,
    pub value: zeroize::Zeroizing<String>,
}

impl std::fmt::Debug for SlotValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SlotValue {{ seq: {}, line: {} }}", self.seq, self.line)
    }
}
