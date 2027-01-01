//! Rolling a change back, and keeping one whose checks failed.
//!
//! **Neither is ever part of a change.** Each is a proposal of its own,
//! linked to the change and device it is about ([`Parent`]), shown in the
//! approval dialog and carried out only once the engineer approves that
//! exact proposal; a denial or the clock running out leaves the device as
//! it is. A keep always needs the device's name typed, and so does a
//! rollback that restores a whole configuration, which is high risk.
//!
//! A rollback names **one mechanism** ([`Mechanism`]) and its predicted
//! diff: the inverse of the change's own diff after the push, and anything
//! else it would undo listed beside it. When that mechanism fails, nothing
//! else is tried: the run stops and a rollback is proposed again, without
//! the mechanism that failed. Before a whole configuration is restored, the
//! device's own preview of the restore is read, and where it would undo
//! anything beyond what was approved, nothing is restored and a new
//! proposal says what else would go. Reverse lines are typed only while the
//! device holds what they were worked out from; where it has moved, the
//! rollback is proposed again from what it holds now.
//!
//! Proposals are raised by Corelens where a device is left changed: a check
//! that failed after the push (a rollback, and on a platform with a confirm
//! timer a keep beside it), and a device read back after its timer still
//! holding the change. Plan rollback on a change in the window raises one too.

use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::{Emitter, Manager};

use super::super::{ledger, redact, Host};
use super::diff::{self, DiffLine};
use super::platform::{self, Checkpoint, Cli, JunosBefore, Platform};
use super::risk::{self, Assessment};
use super::*;
use crate::commands::AppState;
use crate::vault_commands::db_err;

/// The way a rollback puts a device back. Exactly one per proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mechanism {
    /// IOS while the revert timer the push started still runs:
    /// `configure revert now`, which restores the configuration the device
    /// archived when the timer started.
    RevertNow,
    /// EOS while the commit timer the push started still runs: `configure
    /// session <the change's> abort`, which puts back the configuration
    /// from before the session's commit.
    AbortSession,
    /// The copy the device kept before the push, restored whole: IOS
    /// `configure replace <copy> force`; on Junos the entry of the commit
    /// log before the change's own commit, loaded and committed; on EOS
    /// `configure replace` from the copy on flash; on IOS XR `rollback
    /// configuration to` the change's own commit, which goes back to the
    /// configuration from before it.
    DeviceCopy,
    /// The reverse of the change's own lines, typed in configuration mode.
    ReverseLines,
}

impl Mechanism {
    const ORDER: [Mechanism; 4] = [
        Mechanism::RevertNow,
        Mechanism::AbortSession,
        Mechanism::DeviceCopy,
        Mechanism::ReverseLines,
    ];

    /// Whether it restores a whole configuration, which also undoes
    /// whatever else changed on the device since that configuration.
    pub fn whole_config(self) -> bool {
        matches!(
            self,
            Mechanism::RevertNow | Mechanism::AbortSession | Mechanism::DeviceCopy
        )
    }

    fn words(self) -> &'static str {
        match self {
            Mechanism::RevertNow => "configure revert now",
            Mechanism::AbortSession => "the abort of the change's own configuration session",
            Mechanism::DeviceCopy => "the copy the device kept before the change",
            Mechanism::ReverseLines => "the reverse of the change's lines",
        }
    }
}

/// The change and device a rollback or a keep is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Parent {
    pub id: String,
    pub seq: u32,
}

/// How long before the device's own timer runs out a decision on a keep or
/// a rollback must be made: the time left to carry it out.
const DECISION_MARGIN_MS: i64 = 60_000;
/// Less time than this to decide, and nothing is proposed.
const LEAST_TO_DECIDE_MS: i64 = 10_000;

/// How many regressions and uncompared checks a keep lists by name.
const KEEP_LISTS_AT_MOST: usize = 20;

/// Where the running configuration read after a change's push is kept in
/// memory, beside the one read for its proposal.
pub(crate) fn after_key(id: &str) -> String {
    format!("{id}:after")
}

/// What a rollback is planned from.
#[derive(Debug, Clone)]
pub(crate) struct Ask {
    parent: String,
    seq: u32,
    /// The running configuration the rollback undoes from, as read; none
    /// for the one read after the push.
    from: Option<String>,
    /// Only this mechanism: proposed again after the device moved or its
    /// preview showed more.
    only: Option<Mechanism>,
    /// Mechanisms that failed already and are not named again.
    not: Vec<Mechanism>,
    /// What the device's preview showed beyond the change, in the
    /// predicted diff's direction, through the gate.
    also: Vec<DiffLine>,
    why: String,
    by_engineer: bool,
}

impl Ask {
    fn new(parent: &str, seq: u32, why: String, by_engineer: bool) -> Ask {
        Ask {
            parent: parent.to_string(),
            seq,
            from: None,
            only: None,
            not: Vec::new(),
            also: Vec::new(),
            why,
            by_engineer,
        }
    }

    /// The engineer's Plan rollback on a device of a change.
    pub(crate) fn clicked(parent: &str, seq: u32) -> Ask {
        Ask::new(
            parent,
            seq,
            format!(
                "Roll back device {} of change {parent}, as the engineer asked.",
                seq + 1
            ),
            true,
        )
    }

    /// A device read back after its timer still holding the change, as
    /// `now` reads.
    pub(crate) fn after_read_back(parent: &str, seq: u32, now: String) -> Ask {
        Ask {
            from: Some(now),
            ..Ask::new(
                parent,
                seq,
                format!(
                    "Device {} of change {parent} still holds the change after its confirm timer.",
                    seq + 1
                ),
                false,
            )
        }
    }
}

fn load(state: &AppState, id: &str) -> CmdResult<Change> {
    let conn = state.db.lock().map_err(db_err)?;
    store::get(&conn, id)
        .map_err(db_err)?
        .ok_or_else(|| "There is no such change.".to_string())
}

/// Whether a device of a change holds something a rollback could take out.
fn rollable(status: TargetStatus) -> bool {
    matches!(
        status,
        TargetStatus::VerifyFailed
            | TargetStatus::Verified
            | TargetStatus::DeviceRollingBack
            | TargetStatus::RollbackFailed
            | TargetStatus::Kept
    )
}

/// The rollbacks and keeps of a device of a change still waiting for a
/// decision.
fn open_for(state: &AppState, parent: &str, seq: u32) -> Vec<Change> {
    let Ok(conn) = state.db.lock() else {
        return Vec::new();
    };
    let project = store::get(&conn, parent)
        .ok()
        .flatten()
        .and_then(|c| c.project_id);
    store::list(&conn, project.as_deref(), 2000)
        .unwrap_or_default()
        .into_iter()
        .filter(|c| {
            c.status == ChangeStatus::Pending
                && matches!(c.kind, Kind::Rollback | Kind::Keep)
                && c.parent
                    .as_ref()
                    .is_some_and(|p| p.id == parent && p.seq == seq)
        })
        .collect()
}

/// A diff the other way round: what was added is taken out, what was taken
/// out comes back.
fn flip(diff: &[DiffLine]) -> Vec<DiffLine> {
    diff.iter()
        .map(|d| DiffLine {
            mark: match d.mark.as_str() {
                "+" => "-".into(),
                "-" => "+".into(),
                m => m.into(),
            },
            text: d.text.clone(),
        })
        .collect()
}

/// A line as the comparisons here read it, with the lines of the blocks it
/// is in: each without its indent, the `set ` of Junos's form or a closing
/// `;`, one text. The same words under another block are another line.
fn path_key(path: &[String]) -> String {
    path.iter()
        .map(|p| {
            let t = p.trim();
            t.strip_prefix("set ")
                .unwrap_or(t)
                .trim_end_matches(';')
                .trim()
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A marked line and the blocks it is in, the line last.
type Marked = (char, Vec<String>);

fn keyed(lines: &[Marked]) -> Vec<(char, String)> {
    lines.iter().map(|(m, p)| (*m, path_key(p))).collect()
}

/// The marked lines of a diff as shown, each with the blocks it is in: the
/// context lines above it set in less deeply than it is. Past a gap (`…`)
/// the blocks above are not known.
fn diff_paths(diff: &[DiffLine]) -> Vec<Marked> {
    let mut open: Vec<(usize, String)> = Vec::new();
    let mut out = Vec::new();
    for d in diff {
        let text = d.text.trim();
        if text == "…" {
            open.clear();
            continue;
        }
        let depth = d.text.len() - d.text.trim_start().len();
        while open.last().is_some_and(|(k, _)| *k >= depth) {
            open.pop();
        }
        if let Some(m) = d.mark.chars().next().filter(|m| *m == '+' || *m == '-') {
            let mut path: Vec<String> = open.iter().map(|(_, t)| t.clone()).collect();
            path.push(text.to_string());
            out.push((m, path));
        }
        open.push((depth, text.to_string()));
    }
    out
}

fn line_keys(diff: &[DiffLine]) -> Vec<(char, String)> {
    keyed(&diff_paths(diff))
}

/// Every line of a configuration with the blocks it is in.
fn config_paths(text: &str) -> Vec<Vec<String>> {
    fn walk(n: &diff::Node, above: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
        above.push(n.text.clone());
        out.push(above.clone());
        for c in &n.children {
            walk(c, above, out);
        }
        above.pop();
    }
    let mut out = Vec::new();
    for n in &diff::parse(text).lines {
        walk(n, &mut Vec::new(), &mut out);
    }
    out
}

/// What going from configuration `from` to `to` changes, line by line in
/// its block: `+` for each line only `to` holds, `-` for each only `from`
/// holds. The order of lines within a block is not compared, as a device's
/// own preview of a restore does not compare it.
fn path_diff(from: &str, to: &str) -> Vec<Marked> {
    let (a, b) = (config_paths(from), config_paths(to));
    let ka: std::collections::HashSet<String> = a.iter().map(|p| path_key(p)).collect();
    let kb: std::collections::HashSet<String> = b.iter().map(|p| path_key(p)).collect();
    let mut out: Vec<Marked> = a
        .into_iter()
        .filter(|p| !kb.contains(&path_key(p)))
        .map(|p| ('-', p))
        .collect();
    out.extend(
        b.into_iter()
            .filter(|p| !ka.contains(&path_key(p)))
            .map(|p| ('+', p)),
    );
    out
}

/// Marked lines as a diff is shown: each under the lines of its blocks, as
/// context, each block's line once for the lines that follow under it.
fn render(lines: &[Marked]) -> Vec<DiffLine> {
    let mut out = Vec::new();
    let mut shown: Vec<String> = Vec::new();
    for (m, path) in lines {
        let Some((own, blocks)) = path.split_last() else {
            continue;
        };
        let common = shown.iter().zip(blocks).take_while(|(a, b)| a == b).count();
        for (depth, block) in blocks.iter().enumerate().skip(common) {
            out.push(DiffLine {
                mark: " ".into(),
                text: format!("{}{block}", " ".repeat(depth)),
            });
        }
        out.push(DiffLine {
            mark: m.to_string(),
            text: format!("{}{own}", " ".repeat(blocks.len())),
        });
        shown = path.clone();
    }
    out
}

/// Each line of `path` through the gate on its own.
fn gate_path(path: &[String], secrets: &redact::Secrets) -> Vec<String> {
    // Together: a community is known by the block it stands in.
    redact::gate_lines(path, secrets)
        .into_iter()
        .map(|l| l.unwrap_or_else(|_| redact::MARK.to_string()))
        .collect()
}

/// Whether a configuration text is one the record could keep.
fn usable(text: &str) -> bool {
    !text.trim().is_empty() && text != redact::WITHHELD
}

/// What a rollback from `expected` back to `before` undoes beyond the
/// inverse of the change's own diff (`after` back to `before`), in its
/// blocks, each line through the gate.
fn beyond_change(
    expected: &str,
    before: &str,
    after: &str,
    secrets: &redact::Secrets,
) -> Vec<Marked> {
    let own = keyed(&path_diff(after, before));
    path_diff(expected, before)
        .into_iter()
        .filter(|(m, p)| !own.contains(&(*m, path_key(p))))
        .map(|(m, p)| (m, gate_path(&p, secrets)))
        .collect()
}

/// The reverse of a change's own lines, from the configuration before it
/// (`before`) to the one the rollback undoes from (`expected`): from the
/// texts read this run where both are held, else from the record's copies,
/// which cannot give a line that held a secret. `None` where there is
/// nothing to type or a line cannot be typed.
fn reverse_lines(
    t: &Target,
    before: Option<&str>,
    expected_raw: Option<&str>,
    expected: &str,
) -> Option<Vec<String>> {
    if t.platform == Platform::FortiOs {
        return fortios_reverse(t, before, expected_raw, expected).ok();
    }
    if !t.platform.reverses_lines() {
        return None;
    }
    let dialect = t.platform.dialect();
    let lines = match (before, expected_raw) {
        (Some(b), Some(e)) => diff::reverse_in(dialect, &diff::parse(b), &diff::parse(e)),
        _ if expected.is_empty()
            || expected == redact::WITHHELD
            || t.snapshot == redact::WITHHELD =>
        {
            return None
        }
        _ => diff::reverse_in(dialect, &diff::parse(&t.snapshot), &diff::parse(expected)),
    }
    .ok()?;
    // A line holding a value the device printed only as its mask would set
    // the mask itself: like a secret the record does not keep, it is never
    // typed, and no reverse is offered.
    (!lines.is_empty()
        && !lines.iter().any(|l| {
            l.contains(redact::MARK) || (dialect == diff::Dialect::Asa && diff::masked(l))
        }))
    .then_some(lines)
}

/// The counter-change that takes a FortiOS change back
/// ([`forti_undo::reverse`]), from the blocks read before it and the ones
/// the rollback undoes from: the texts read this run where both are held,
/// else the record's copies, which cannot give back a secret. Why there is
/// none, in words, otherwise.
fn fortios_reverse(
    t: &Target,
    before: Option<&str>,
    expected_raw: Option<&str>,
    expected: &str,
) -> Result<Vec<String>, String> {
    let lines = match (before, expected_raw) {
        (Some(b), Some(e)) => forti_undo::reverse(b, e, &t.commands)?,
        _ if usable(expected) && usable(&t.snapshot) => {
            forti_undo::reverse(&t.snapshot, expected, &t.commands)?
        }
        _ => return Err("the configuration read before the change, or the one read after it, is not held any more".into()),
    };
    if lines.is_empty() {
        return Err(
            "the blocks it touched read now as they did before it, so there is nothing to type"
                .into(),
        );
    }
    if lines.iter().any(|l| secret_lines::holds_mark(l)) {
        return Err("a setting it changed is a secret, and the configuration read before the change is no longer held in memory (Corelens was closed since); the record keeps it only with its secrets taken out, and the mark is never typed".into());
    }
    Ok(lines)
}

/// Why an ASA change has no reverse lines, in words: an access list whose
/// order they cannot put back, or the lines that would type a value the
/// device shows only as `*****`, which are named so they can be restored
/// by hand.
fn asa_no_reverse(
    t: &Target,
    before: Option<&str>,
    expected_raw: Option<&str>,
    expected: &str,
    secrets: &redact::Secrets,
) -> String {
    let (b, e) = match (before, expected_raw) {
        (Some(b), Some(e)) => (b.to_string(), e.to_string()),
        _ => (t.snapshot.clone(), expected.to_string()),
    };
    match diff::reverse_in(diff::Dialect::Asa, &diff::parse(&b), &diff::parse(&e)) {
        Err(why) => format!(" On this ASA, {}.", gate_line(&why, secrets)),
        Ok(lines) => {
            let by_hand: Vec<String> = lines
                .iter()
                .filter(|l| diff::masked(l))
                .map(|l| format!("`{}`", gate_line(l.trim(), secrets)))
                .collect();
            // The device shows the setting masked before the change and
            // after it alike, so the reverse may not even see it: the
            // change's own lines say what it set.
            let set: Vec<String> = t
                .commands
                .iter()
                .filter(|l| sets_masked(&b, l))
                .map(|l| format!("`{}`", gate_line(l.trim(), secrets)))
                .collect();
            if !by_hand.is_empty() {
                format!(" On this ASA the reverse would type {}, a value the device shows only as *****, which Corelens never types: restore that line by hand.", by_hand.join(", "))
            } else if !set.is_empty() {
                format!(" On this ASA the change set {}, a value the device shows only as *****: what it was cannot be read back, and the mask is never typed, so restore it by hand.", set.join(", "))
            } else {
                String::new()
            }
        }
    }
}

fn available(m: Mechanism, t: &Target, reverse: &Option<Vec<String>>) -> bool {
    match (m, t.platform, &t.checkpoint) {
        (
            Mechanism::RevertNow,
            Platform::CiscoIos,
            Some(Checkpoint::Flash {
                revert_timer: true, ..
            }),
        ) => t.waiting(),
        (Mechanism::DeviceCopy, Platform::CiscoIos, Some(Checkpoint::Flash { .. })) => true,
        (Mechanism::DeviceCopy, Platform::Junos, Some(Checkpoint::JunosConfirm { .. })) => true,
        (Mechanism::DeviceCopy, Platform::PanOs, Some(Checkpoint::PanOsFile(_))) => true,
        // EOS: the session's own abort while its timer waits, the copy on
        // flash only once the timer is settled.
        (
            Mechanism::AbortSession,
            Platform::AristaEos,
            Some(Checkpoint::EosSession {
                confirmed: false, ..
            }),
        ) => t.waiting(),
        (Mechanism::DeviceCopy, Platform::AristaEos, Some(Checkpoint::EosSession { .. })) => {
            !t.waiting()
        }
        (Mechanism::DeviceCopy, Platform::CiscoIosXr, Some(Checkpoint::XrCommit { ours, .. })) => {
            !ours.is_empty() && !t.waiting()
        }
        (Mechanism::ReverseLines, _, _) => reverse.is_some(),
        _ => false,
    }
}

/// What a mechanism sends, as the dialog shows it.
fn lines_of(m: Mechanism, t: &Target, reverse: &Option<Vec<String>>) -> Vec<String> {
    match (m, &t.checkpoint) {
        (Mechanism::RevertNow, _) => vec!["configure revert now".into()],
        (Mechanism::AbortSession, Some(Checkpoint::EosSession { session, .. })) => {
            vec![platform::eos::abort_command(session)]
        }
        (Mechanism::AbortSession, _) => Vec::new(),
        (Mechanism::DeviceCopy, Some(Checkpoint::Flash { file, .. })) => {
            vec![format!("configure replace {file} force")]
        }
        (Mechanism::DeviceCopy, Some(Checkpoint::PanOsFile(file))) => vec![
            "request commit-lock add comment \"corelens <rollback>\"".to_string(),
            "request config-lock add comment \"corelens <rollback>\"".to_string(),
            "configure".into(),
            format!("run {}", platform::PANOS_PENDING),
            format!("run {}", platform::PANOS_CHANGES),
            format!("run {}", platform::PANOS_DIFF),
            format!("load config from {file}"),
            format!("run {}", platform::PANOS_DIFF),
            platform::Admin::WHOLE_COMMIT.into(),
            "exit".into(),
            "request config-lock remove".into(),
        ],
        (Mechanism::DeviceCopy, Some(Checkpoint::EosSession { file, .. })) => {
            vec![platform::eos::replace_command(file)]
        }
        (Mechanism::DeviceCopy, Some(Checkpoint::XrCommit { ours, .. })) => {
            let id = ours.first().cloned().unwrap_or_default();
            vec![
                platform::XR_LIST.into(),
                format!("show configuration rollback changes to {id}"),
                "configure exclusive".into(),
                format!("do {}", platform::XR_LIST),
                format!("load rollback changes to {id}"),
                "show commit changes diff".into(),
                "commit".into(),
                "end".into(),
            ]
        }
        (Mechanism::DeviceCopy, _) => [
            "show system commit",
            "configure exclusive",
            "run show system commit",
            "show | compare rollback <n>",
            "rollback <n>",
            "show | compare",
            "commit",
            "exit",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect(),
        (Mechanism::ReverseLines, _) => reverse.clone().unwrap_or_default(),
    }
}

/// How a rollback by `m` goes, as the dialog states it before approval.
fn plan_words(m: Mechanism, t: &Target) -> String {
    let only = "Only this way: if it fails, nothing else is tried, and a rollback is proposed again for your approval.";
    match (m, t.platform) {
        (Mechanism::ReverseLines, Platform::FortiOs) => format!("A counter-change: the lines listed are typed in a configuration transaction of their own and committed, only while the blocks the change touched still read as they did after it; if they have moved since, nothing is typed and a rollback is proposed again from what they hold then. If the device refuses a line, the transaction is aborted and nothing is committed. No reboot and no revision restore. {only}"),
        (Mechanism::ReverseLines, _) => format!("The lines listed are typed in configuration mode, and only while the device holds what they were worked out from; if it has moved since, nothing is typed and a rollback is proposed again from what it holds then. {only}"),
        (_, Platform::PanOs) => format!("A commit lock and the configuration lock are taken, so that nobody else commits or types into the candidate meanwhile, and whose changes are pending in the candidate is read: loading the file replaces the whole candidate, so nothing is loaded while any administrator, this login included, has pending changes. The file saved before the change is loaded, `{}` is read, and the candidate is committed if that shows nothing beyond the diff here; otherwise the candidate is reverted, nothing is committed, and a new proposal says what else would be undone. If the loaded file cannot be reverted, both locks are kept, so that nobody commits it, and the record says how to clear it. {only}", platform::PANOS_DIFF),
        (Mechanism::AbortSession, _) => {
            let preview = platform::preview_command(t.platform, t.checkpoint.as_ref().unwrap_or(&Checkpoint::None)).unwrap_or_default();
            format!("First `{preview}` is read, then `{}`: the session is aborted only if the diff shows nothing beyond the diff here and the one session waiting on the commit timer is this change's own; otherwise nothing is sent and a new proposal says what else would be undone. {only}", platform::eos::SESSIONS)
        }
        (_, Platform::CiscoIosXr) => format!("The commit list is read, and the change's own commit is the one it goes back from: the configuration from before it is restored, which is the commit recorded before the push. Nothing is written where that commit is not listed, or where any commit but the change's own came after it, since going back would undo that one too. `show configuration rollback changes to <id>` is read, and the rollback goes ahead only if what it would type takes the device to the configuration from before the change and nothing else. It is then loaded with load rollback changes to <id> under `configure exclusive`, where no other session can commit, the list is read once more there, and it is committed; anything refused discards it with abort. {only}"),
        (_, Platform::Junos) => format!("The commit the change made is found in `show system commit` by its comment, which names the change, and <n> is the entry before it: the configuration from before the change. Nothing is written where that commit is not found, or where any commit but the change's own confirm came after it, since going back would undo that one too. Under `configure exclusive` the log is read again and `show | compare rollback <n>` read, and rollback <n> is loaded and committed only if that shows nothing beyond the diff here; otherwise nothing is committed and a new proposal says what else would be undone. {only}"),
        _ => {
            let preview = platform::preview_command(t.platform, t.checkpoint.as_ref().unwrap_or(&Checkpoint::None)).unwrap_or_default();
            format!("First `{preview}` is read, and the configuration is restored only if it shows nothing beyond the diff here; otherwise nothing is restored and a new proposal says what else would be undone. {only}")
        }
    }
}

/// The command a rollback by `m` reads as the device's preview before it
/// restores anything: IOS's archive differences against the copy, and
/// Junos's comparison with the entry before the change's own commit. None for reverse
/// lines, which restore nothing whole.
fn preview_of(m: Mechanism, t: &Target) -> Option<String> {
    if !m.whole_config() {
        return None;
    }
    match (t.platform, &t.checkpoint) {
        (Platform::Junos, _) => Some("show | compare rollback <n>".into()),
        (Platform::CiscoIosXr, Some(Checkpoint::XrCommit { ours, .. })) => ours
            .first()
            .map(|id| format!("show configuration rollback changes to {id}")),
        _ => platform::preview_command(
            t.platform,
            t.checkpoint.as_ref().unwrap_or(&Checkpoint::None),
        ),
    }
}

/// A rollback of one device of a change, planned and stored to wait for
/// the engineer's decision. Nothing is read from or sent to the device. A
/// rollback of that device already waiting is returned instead of a second.
pub(crate) fn plan(host: &Host<'_>, ask: Ask) -> CmdResult<Change> {
    let state = host.state;
    let parent = load(state, &ask.parent)?;
    if parent.kind != Kind::Change {
        return Err("Only a configuration change is rolled back.".into());
    }
    let i = parent
        .targets
        .iter()
        .position(|t| t.seq == ask.seq)
        .ok_or("That change has no such device.")?;
    let t = &parent.targets[i];
    if !rollable(t.status) {
        return Err("That device has nothing to roll back.".into());
    }
    if t.platform == Platform::CiscoIosXr && t.waiting() {
        return Err(XR_UNCONFIRMED.into());
    }
    let project_id = parent
        .project_id
        .clone()
        .ok_or("That change belongs to no project.")?;
    if let Some(open) = open_for(state, &parent.id, t.seq)
        .into_iter()
        .find(|c| c.kind == Kind::Rollback)
    {
        return Ok(open);
    }
    let secrets = super::super::vault_secrets(state);
    let hub = host.changes;
    let before_raw = hub.and_then(|h| h.before(&parent.id, t.seq));
    let expected_raw = ask
        .from
        .clone()
        .or_else(|| hub.and_then(|h| h.before(&after_key(&parent.id), t.seq)));
    let expected = match &expected_raw {
        Some(r) => gate(r, &secrets),
        None => t.after.clone(),
    };
    let reverse = reverse_lines(t, before_raw.as_deref(), expected_raw.as_deref(), &expected);
    let chosen = Mechanism::ORDER
        .into_iter()
        .filter(|m| ask.only.is_none_or(|o| o == *m) && !ask.not.contains(m))
        .find(|m| available(*m, t, &reverse));
    let Some(m) = chosen else {
        if t.platform == Platform::FortiOs {
            let why = fortios_reverse(t, before_raw.as_deref(), expected_raw.as_deref(), &expected)
                .err()
                .unwrap_or_else(|| "its counter-change failed already".into());
            return Err(format!(
                "No rollback of {} can be proposed: the counter-change that sets back what it changed could not be worked out ({}). FortiOS keeps nothing else Corelens restores once a transaction is committed: its revision restore reboots the unit to a whole saved configuration, an outage of the firewall that would also undo anything else changed since, so Corelens never proposes it. Take the change out by hand.",
                t.device,
                gate_line(&why, &secrets)
            ));
        }
        let tried = if ask.not.is_empty() {
            String::new()
        } else {
            format!(
                " ({} failed already)",
                ask.not
                    .iter()
                    .map(|m| m.words())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        let asa = if t.platform == Platform::CiscoAsa {
            asa_no_reverse(
                t,
                before_raw.as_deref(),
                expected_raw.as_deref(),
                &expected,
                &secrets,
            )
        } else {
            String::new()
        };
        return Err(format!(
            "No rollback of {} can be proposed{tried}: the device keeps no copy Corelens restores whole after checking its preview, and the reverse of the change's lines cannot be worked out from what Corelens holds (a line held a secret it does not keep, or nothing it can type undoes the change).{asa} Restore it by hand.",
            t.device
        ));
    };
    let lines = lines_of(m, t, &reverse);
    // What the rollback does to the running configuration: back from what
    // it undoes from to what was there before the change. Read after the
    // push, that is the inverse of the change's own diff.
    let known =
        !(expected.is_empty() || expected == redact::WITHHELD || t.snapshot == redact::WITHHELD);
    let predicted = if known {
        diff::line_diff(&expected, &t.snapshot)
    } else {
        flip(&t.actual)
    };
    // Anything beyond the inverse of the change's diff is listed apart,
    // each line in its block. Worked out from the texts read this run
    // where all three are held, else from the record's copies, else from
    // the diffs the record keeps.
    let after_raw = hub.and_then(|h| h.before(&after_key(&parent.id), t.seq));
    let mut also: Vec<Marked> = match (
        before_raw.as_deref(),
        expected_raw.as_deref(),
        after_raw.as_deref(),
    ) {
        (Some(b), Some(e), Some(a)) => beyond_change(e, b, a, &secrets),
        _ if usable(&expected) && usable(&t.snapshot) && usable(&t.after) => {
            beyond_change(&expected, &t.snapshot, &t.after, &secrets)
        }
        _ => {
            let inverse = line_keys(&flip(&t.actual));
            diff_paths(&predicted)
                .into_iter()
                .filter(|(m, p)| !inverse.contains(&(*m, path_key(p))))
                .collect()
        }
    };
    let listed = keyed(&also);
    also.extend(
        diff_paths(&ask.also)
            .into_iter()
            .filter(|(m, p)| !listed.contains(&(*m, path_key(p)))),
    );
    let also = render(&also);
    let assessment = if m.whole_config() {
        Assessment {
            class: risk::Class::High,
            hard_blocks: Vec::new(),
            summary: match m {
                Mechanism::RevertNow => "Restores the whole configuration the device archived when the revert timer started: anything else changed on the device since goes too, which the preview is read to rule out.".into(),
                Mechanism::AbortSession => "Takes back the commit of the change's own configuration session: the device puts back the configuration from before that commit, so anything else changed on it since goes too, which the preview is read to rule out.".into(),
                _ => "Restores a whole configuration the device kept before the change: anything else changed on the device since goes too, which the preview is read to rule out.".into(),
            },
        }
    } else {
        let path = match &expected_raw {
            Some(r) => risk::management_path(r, &t.address),
            None => risk::management_path(&expected, &t.address),
        };
        let mut a = risk::assess(t.platform, &lines, &path);
        // The reverse of a change reaches what the change reached: where
        // that went beyond the device, or could not be assessed, so does
        // this, and it needs the device's name typed as the change did.
        if t.blast_radius
            .as_ref()
            .is_some_and(|b| !b.raised.is_empty())
            && a.class != risk::Class::High
        {
            a.class = risk::Class::High;
            a.summary = format!("{} High risk as the change it takes back was: what those lines reach went beyond the device, or could not be assessed, and their reverse reaches as far.", a.summary).trim().to_string();
        }
        a.summary = gate_line(&a.summary, &secrets);
        for h in &mut a.hard_blocks {
            h.command = gate_line(&h.command, &secrets);
            h.risk = gate_line(&h.risk, &secrets);
        }
        a
    };
    let now = now_ms();
    let mut deadline = now + timeout_ms(state);
    if let Some(at) = t.confirm_by_ms {
        deadline = deadline.min(at - DECISION_MARGIN_MS);
    }
    if deadline < now + LEAST_TO_DECIDE_MS {
        return Err(format!("{}'s own timer runs out too soon to decide on a rollback first: it puts back the configuration from before the change by itself, and Corelens reads it then.", t.device));
    }
    let shown = gate_lines(&lines, &secrets);
    let id = new_id();
    let target = Target {
        seq: 0,
        device: t.device.clone(),
        address: t.address.clone(),
        port: t.port,
        port_kept: t.port_kept,
        platform: t.platform,
        platform_name: t.platform_name.clone(),
        touches_secret: shown != lines,
        commands: shown,
        verify_commands: Vec::new(),
        verify_ratings: Vec::new(),
        assessment,
        predicted,
        predicted_is_model: false,
        rollback_plan: plan_words(m, t),
        status: TargetStatus::Pending,
        message: String::new(),
        checkpoint: t.checkpoint.clone(),
        snapshot: expected,
        actual: Vec::new(),
        push: Vec::new(),
        verification: Vec::new(),
        rollback: Vec::new(),
        read_back: Vec::new(),
        confirm_by_ms: None,
        read_back_at_ms: None,
        read_back_found: None,
        check_plan: None,
        checks: None,
        updated_ms: now,
        after: String::new(),
        mechanism: Some(m),
        preview: preview_of(m, t),
        also_undoes: also,
        failed_mechanisms: ask.not.clone(),
        timer: None,
        safety_net: None,
        blast_radius: None,
        typed: Vec::new(),
        trial: None,
        secret_slots: Vec::new(),
        undo: None,
    };
    let change = Change {
        id,
        project_id: Some(project_id.clone()),
        kind: Kind::Rollback,
        source: if ask.by_engineer {
            "operator".into()
        } else {
            "corelens".into()
        },
        proposer: if ask.by_engineer {
            format!("the engineer (Plan rollback on change {})", parent.id)
        } else {
            format!("Corelens, after change {}", parent.id)
        },
        reason: gate_line(&ask.why, &secrets),
        created_ms: now,
        deadline_ms: deadline,
        status: ChangeStatus::Pending,
        decided_ms: None,
        decided_by: String::new(),
        note: String::new(),
        targets: vec![target],
        parent: Some(Parent {
            id: parent.id.clone(),
            seq: t.seq,
        }),
        request: Default::default(),
    };
    if let (Some(h), Some(raw)) = (hub, expected_raw) {
        h.keep_before(&change.id, 0, raw);
    }
    announce(host, &change, ask.by_engineer, &secrets);
    Ok(change)
}

/// Writes a new proposal to the ledger and the record, and tells the page.
fn announce(host: &Host<'_>, change: &Change, by_engineer: bool, secrets: &redact::Secrets) {
    let actor = if by_engineer {
        ledger::ENGINEER
    } else {
        ledger::CORELENS
    };
    let t = &change.targets[0];
    let mut body = json!({ "kind": change.kind, "parent": change.parent, "reason": change.reason, "devices": [t.device], "mechanism": t.mechanism });
    if by_engineer {
        body["osAccount"] = json!(ledger::os_account());
    }
    note_logged(host, change, "change.proposed", actor, body, secrets);
    note_logged(host, change, "change.shown", actor, shown(change), secrets);
    record(host, change);
    crate::applog::info(
        "change",
        &format!(
            "change {}: {:?} of change {} proposed; waiting for a decision",
            change.id,
            change.kind,
            change.parent.as_ref().map(|p| p.id.as_str()).unwrap_or("")
        ),
    );
}

/// Why nothing is proposed against an IOS XR commit left unconfirmed.
const XR_UNCONFIRMED: &str = "on IOS XR a commit waiting to be confirmed belongs to the configuration session that made it, which Corelens has left, so it can be neither kept nor rolled back from another: the device puts the configuration from before it back by itself when that session ends, or at the latest when its timer runs out, and Corelens reads it back then";

/// A keep of one device of a change waiting on its confirm timer, planned
/// and stored to wait for the engineer's decision.
pub(crate) fn plan_keep(host: &Host<'_>, parent_id: &str, seq: u32) -> CmdResult<Change> {
    let state = host.state;
    let parent = load(state, parent_id)?;
    let i = parent
        .targets
        .iter()
        .position(|t| t.seq == seq)
        .ok_or("That change has no such device.")?;
    let t = &parent.targets[i];
    // Held with no timer of the device's own: the change stays on it
    // whatever is decided, and keeping it sends nothing; it records that
    // the engineer accepts it as it is.
    let no_timer = super::run::held_for_comparison(t);
    let lines: Vec<String> = if no_timer {
        Vec::new()
    } else {
        match (t.platform, &t.checkpoint) {
        (
            Platform::CiscoIos,
            Some(Checkpoint::Flash {
                revert_timer: true, ..
            }),
        ) => vec!["configure confirm".into()],
        (Platform::Junos, Some(Checkpoint::JunosConfirm { confirmed: false })) => vec![
            "configure exclusive".into(),
            platform::confirm_command(&parent.id),
            "exit".into(),
        ],
        (
            Platform::AristaEos,
            Some(Checkpoint::EosSession {
                session,
                confirmed: false,
                ..
            }),
        ) => vec![platform::eos::confirm_command(session)],
        (Platform::CiscoIosXr, _) => return Err(XR_UNCONFIRMED.into()),
        _ => return Err("Only a change waiting on its device's confirm timer, or one held on a device with no timer, can be kept.".into()),
        }
    };
    let at = if no_timer {
        None
    } else {
        let Some(at) = t
            .confirm_by_ms
            .filter(|_| t.status == TargetStatus::DeviceRollingBack)
        else {
            return Err("That device is not waiting on its confirm timer.".into());
        };
        Some(at)
    };
    if let Some(open) = open_for(state, &parent.id, seq)
        .into_iter()
        .find(|c| c.kind == Kind::Keep)
    {
        return Ok(open);
    }
    let now = now_ms();
    let deadline = match at {
        Some(at) => (now + timeout_ms(state)).min(at - DECISION_MARGIN_MS),
        None => now + timeout_ms(state),
    };
    if deadline < now + LEAST_TO_DECIDE_MS {
        return Err(format!(
            "{}'s own timer runs out too soon to decide on keeping the change.",
            t.device
        ));
    }
    let secrets = super::super::vault_secrets(state);
    let target = Target {
        seq: 0,
        device: t.device.clone(),
        address: t.address.clone(),
        port: t.port,
        port_kept: t.port_kept,
        platform: t.platform,
        platform_name: t.platform_name.clone(),
        commands: lines,
        touches_secret: false,
        verify_commands: Vec::new(),
        verify_ratings: Vec::new(),
        assessment: Assessment {
            class: risk::Class::High,
            hard_blocks: Vec::new(),
            summary: keep_summary(t, no_timer),
        },
        predicted: t.actual.clone(),
        predicted_is_model: false,
        rollback_plan: if no_timer {
            "Nothing is sent to the device: the change is on it already, and keeping it records that you accept it as it is. Once kept, taking it out is a rollback of its own.".into()
        } else {
            "The timer's status is read first, and the change is confirmed only while the timer still waits; once kept, taking it out is a rollback of its own.".into()
        },
        status: TargetStatus::Pending,
        message: String::new(),
        checkpoint: t.checkpoint.clone(),
        snapshot: t.after.clone(),
        actual: Vec::new(),
        push: Vec::new(),
        verification: Vec::new(),
        rollback: Vec::new(),
        read_back: Vec::new(),
        confirm_by_ms: None,
        read_back_at_ms: None,
        read_back_found: None,
        check_plan: None,
        checks: None,
        updated_ms: now,
        after: String::new(),
        mechanism: None,
        preview: None,
        also_undoes: Vec::new(),
        failed_mechanisms: Vec::new(),
        timer: None,
        safety_net: None,
        blast_radius: None,
        typed: Vec::new(),
        trial: None,
        secret_slots: Vec::new(),
        undo: None,
    };
    let change = Change {
        id: new_id(),
        project_id: parent.project_id.clone(),
        kind: Kind::Keep,
        source: "corelens".into(),
        proposer: format!("Corelens, after change {}", parent.id),
        reason: if no_timer {
            format!(
                "Device {} of change {} is held: its checks did not let Corelens confirm it, and it is still on the device.",
                seq + 1,
                parent.id
            )
        } else {
            format!(
                "Device {} of change {} failed its checks and waits on its confirm timer.",
                seq + 1,
                parent.id
            )
        },
        created_ms: now,
        deadline_ms: deadline,
        status: ChangeStatus::Pending,
        decided_ms: None,
        decided_by: String::new(),
        note: String::new(),
        targets: vec![target],
        parent: Some(Parent {
            id: parent.id.clone(),
            seq,
        }),
        request: Default::default(),
    };
    announce(host, &change, false, &secrets);
    Ok(change)
}

/// What a keep says it keeps: the change whose checks failed, and each
/// regression and each check not compared that keeping it accepts.
fn keep_summary(t: &Target, no_timer: bool) -> String {
    let mut said = if no_timer {
        String::from("Keeps on the device a change its checks did not let Corelens confirm: nothing is sent, and the record says you accepted it as it is.")
    } else {
        String::from("Keeps on the device a change whose checks failed: its confirm timer is confirmed, so the device no longer puts the configuration from before the change back by itself.")
    };
    let kept = t
        .checks
        .as_ref()
        .map(|c| super::checks::kept_despite(c, KEEP_LISTS_AT_MOST))
        .unwrap_or_default();
    if !kept.is_empty() {
        said.push_str(&format!(" Keeping it accepts: {}.", kept.join("; ")));
    }
    said
}

/// [`plan`], then the wait for its decision in the background where the
/// window is there to decide it. Tests drive [`settle`] themselves.
pub(crate) fn raise(host: &Host<'_>, ask: Ask) -> CmdResult<Change> {
    let c = plan(host, ask)?;
    spawn_settle(host, &c.id);
    Ok(c)
}

fn raise_keep(host: &Host<'_>, parent: &str, seq: u32) -> CmdResult<Change> {
    let c = plan_keep(host, parent, seq)?;
    spawn_settle(host, &c.id);
    Ok(c)
}

/// Waits for the decision on a proposal raised outside any call that could
/// wait for it, in a task of its own.
fn spawn_settle(host: &Host<'_>, id: &str) {
    let Some(app) = host.app.clone() else { return };
    let port = host.ssh_port;
    let id = id.to_string();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let hub = app.state::<ChangeHub>();
        let emit = |c: &Change| {
            let _ = app.emit(EVENT, c);
        };
        let noop = |_: &super::super::Activity| {};
        let host = Host {
            state: state.inner(),
            templates: None,
            ssh_port: port,
            emit: &noop,
            changes: Some(hub.inner()),
            emit_change: &emit,
            source: super::super::Source::Operator,
            app: Some(app.clone()),
        };
        if let Err(e) = settle(&host, &id).await {
            crate::applog::warn("change", &format!("change {id}: {e}"));
        }
    });
}

/// After a push left device `i` of `change` changed with a check failed:
/// a rollback is proposed, and where the device waits on its confirm timer,
/// a keep beside it. Each proposal is named in the device's message.
pub(crate) fn raise_after_push(host: &Host<'_>, change: &mut Change, i: usize) {
    let seq = change.targets[i].seq;
    let why = format!(
        "Device {} of change {} was left changed after a check failed.",
        seq + 1,
        change.id
    );
    let mut said = Vec::new();
    match raise(host, Ask::new(&change.id, seq, why, false)) {
        Ok(p) => said.push(format!("Rollback proposed: change {}.", p.id)),
        Err(e) => said.push(format!("No rollback could be proposed: {e}")),
    }
    if change.targets[i].status == TargetStatus::DeviceRollingBack
        || super::run::held_for_comparison(&change.targets[i])
    {
        match raise_keep(host, &change.id, seq) {
            Ok(p) => said.push(format!("Keep proposed: change {}.", p.id)),
            Err(e) => said.push(format!("No keep could be proposed: {e}")),
        }
    }
    let secrets = super::super::vault_secrets(host.state);
    let t = &mut change.targets[i];
    t.message = format!("{} {}", t.message, gate(&said.join(" "), &secrets));
    record(host, change);
}

/// Closes the rollbacks and keeps of a device of a change still waiting
/// (all but `except`): what they were about was settled another way.
pub(crate) fn withdraw_open(
    host: &Host<'_>,
    parent: &str,
    seq: u32,
    except: Option<&str>,
    why: &str,
) {
    for mut c in open_for(host.state, parent, seq)
        .into_iter()
        .filter(|c| Some(c.id.as_str()) != except)
    {
        let handed = host.changes.is_some_and(|h| {
            h.is_waiting(&c.id) && h.decide(&c.id, Decision::Withdraw(why.to_string())).is_ok()
        });
        if !handed {
            withdrawn(host, &mut c, why);
        }
    }
}

fn withdrawn(host: &Host<'_>, c: &mut Change, why: &str) {
    c.status = ChangeStatus::Withdrawn;
    c.decided_by = "corelens".into();
    c.decided_ms = Some(now_ms());
    c.note = format!("Withdrawn by Corelens: {why}");
    for t in &mut c.targets {
        t.status = TargetStatus::Denied;
    }
    record(host, c);
    note_decision_logged(host, c, &[], &[], &super::super::vault_secrets(host.state));
}

/// Waits for the engineer's decision on a rollback or a keep, and carries
/// out the approved one: what the proposal named and nothing else.
pub(crate) async fn settle(host: &Host<'_>, id: &str) -> CmdResult<Change> {
    let hub = host.changes.ok_or("Rollback is not available from here.")?;
    let mut c = load(host.state, id)?;
    if !matches!(c.kind, Kind::Rollback | Kind::Keep) || c.status != ChangeStatus::Pending {
        return Err("That is not a rollback or a keep waiting for a decision.".into());
    }
    let secrets = super::super::vault_secrets(host.state);
    let Some(decision) = await_decision(host, hub, &mut c).await else {
        return Ok(c);
    };
    match decision {
        Decision::Deny(note) => {
            c.status = ChangeStatus::Denied;
            c.note = if note.trim().is_empty() {
                "Denied by the engineer.".into()
            } else {
                note
            };
            c.targets[0].status = TargetStatus::Denied;
            c.targets[0].message = "Nothing was sent; the device is left as it is.".into();
            record(host, &c);
            note_decision_logged(host, &c, &[], &[], &secrets);
            return Ok(c);
        }
        Decision::Withdraw(why) => {
            withdrawn(host, &mut c, &why);
            return Ok(c);
        }
        Decision::Approve { seqs, typed, .. } => {
            if let Err(e) = note_decision(host, &c, &seqs, &typed, &secrets) {
                refuse_unrecorded(host, &mut c, &seqs, &e);
                return Ok(c);
            }
        }
    }
    c.status = ChangeStatus::Running;
    c.targets[0].status = TargetStatus::Running;
    c.targets[0].message = "Logging in…".into();
    record(host, &c);
    let project = c.project_id.clone().unwrap_or_default();
    let next = {
        let _pushing = hub.pushing(&project);
        carry_out(host, hub, &mut c, &secrets).await
    };
    let ok = matches!(next, Next::Done);
    match next {
        Next::Again(ask) => match raise(host, ask) {
            Ok(p) => {
                c.targets[0].message =
                    format!("{} Proposed again: change {}.", c.targets[0].message, p.id)
            }
            Err(e) => {
                c.targets[0].message = format!("{} {}", c.targets[0].message, gate(&e, &secrets))
            }
        },
        Next::Done => {
            if let Some(p) = c.parent.clone() {
                withdraw_open(
                    host,
                    &p.id,
                    p.seq,
                    Some(&c.id),
                    &format!(
                        "change {} settled it: {}.",
                        c.id,
                        describe_target(c.targets[0].status)
                    ),
                );
                if c.kind == Kind::Rollback && offer_save(host, &c, &p) {
                    c.targets[0].message = format!("{} The change had been saved, so saving the configuration as it is now is proposed for your approval.", c.targets[0].message);
                }
            }
        }
        Next::Stop => {}
    }
    c.status = if ok {
        ChangeStatus::Done
    } else {
        ChangeStatus::Failed
    };
    record(host, &c);
    note_device(
        host,
        &c,
        0,
        if c.kind == Kind::Keep {
            "change.keep"
        } else {
            "change.rollback"
        },
        &secrets,
    );
    note_finished(host, &c, &secrets);
    Ok(c)
}

/// What comes after carrying a proposal out.
enum Next {
    Done,
    /// Stopped with nothing more to propose.
    Stop,
    /// Stopped, and proposed again as this asks.
    Again(Ask),
}

async fn carry_out(
    host: &Host<'_>,
    hub: &ChangeHub,
    c: &mut Change,
    secrets: &redact::Secrets,
) -> Next {
    let Some(p) = c.parent.clone() else {
        return stop(
            c,
            TargetStatus::RollbackFailed,
            "Nothing was sent: this proposal names no change.".into(),
        );
    };
    let lock = hub.device_lock(&c.targets[0].address).await;
    let _held = lock.lock().await;
    // The change as it stands now, read under the device's lock: a
    // read-back, another rollback or a keep may have settled it meanwhile.
    let mut parent = match load(host.state, &p.id) {
        Ok(parent) => parent,
        Err(e) => return stop(c, failed_status(c), format!("Nothing was sent: {e}")),
    };
    let Some(pi) = parent.targets.iter().position(|t| t.seq == p.seq) else {
        return stop(
            c,
            failed_status(c),
            "Nothing was sent: that change has no such device.".into(),
        );
    };
    let next = match c.kind {
        Kind::Keep => keep(host, c, &mut parent, pi, secrets).await,
        _ => roll_back(host, hub, c, &mut parent, pi, secrets).await,
    };
    record(host, &parent);
    next
}

fn failed_status(c: &Change) -> TargetStatus {
    if c.kind == Kind::Keep {
        TargetStatus::KeepFailed
    } else {
        TargetStatus::RollbackFailed
    }
}

fn stop(c: &mut Change, status: TargetStatus, message: String) -> Next {
    c.targets[0].status = status;
    c.targets[0].message = message;
    Next::Stop
}

/// Opens the session a rollback or a keep is carried out in, once the
/// ledger holds that it started; what refused it otherwise.
async fn begin<'h>(
    host: &Host<'h>,
    c: &Change,
    parent: &Change,
    pi: usize,
    step: &'static str,
    secrets: &redact::Secrets,
) -> Result<Session<'h>, String> {
    let t = &c.targets[0];
    not_held(host.state, &t.device, &t.address, t.port, Some(&parent.id))
        .map_err(|e| format!("Nothing was sent: {e}"))?;
    let started = json!({ "seq": t.seq, "device": t.device, "address": t.address, "port": t.port, "parent": c.parent, "mechanism": t.mechanism, "osAccount": ledger::os_account() });
    let kind = if c.kind == Kind::Keep {
        "change.keep_started"
    } else {
        "change.rollback_started"
    };
    note(host, c, kind, ledger::ENGINEER, started, secrets).map_err(|e| format!("Nothing was sent to the device: {e}, and nothing is written to a device before it is recorded."))?;
    let project = parent.project_id.clone().unwrap_or_default();
    open_target(
        host,
        &project,
        &parent.targets[pi],
        CHANGE_USE,
        For {
            change: &c.id,
            step,
            secrets,
        },
    )
    .await
    .map_err(|e| format!("Nothing was sent: {}", gate(&e, secrets)))
}

/// How a step on the device ended.
enum Step {
    /// The mechanism ran.
    Ran,
    /// It failed: nothing else is tried.
    Failed(String),
    /// Nothing was written, for the reason given; proposed again as asked.
    Held(String, Ask),
}

async fn roll_back(
    host: &Host<'_>,
    hub: &ChangeHub,
    c: &mut Change,
    parent: &mut Change,
    pi: usize,
    secrets: &redact::Secrets,
) -> Next {
    let Some(m) = c.targets[0].mechanism else {
        return stop(
            c,
            TargetStatus::RollbackFailed,
            "Nothing was sent: this rollback names no mechanism.".into(),
        );
    };
    if !rollable(parent.targets[pi].status) {
        let now = describe_target(parent.targets[pi].status);
        return stop(c, TargetStatus::RollbackFailed, format!("Nothing was sent: device {} of change {} has nothing to roll back any more ({now}).", parent.targets[pi].seq + 1, parent.id));
    }
    let mut s = match begin(host, c, parent, pi, "rollback", secrets).await {
        Ok(s) => s,
        Err(why) => return stop(c, TargetStatus::RollbackFailed, why),
    };
    let platform = s.platform;
    let admin = s.admin.clone();
    let mut cli = Cli::new(&mut s.wire);
    let pt = parent.targets[pi].clone();
    let held_before = hub.before(&parent.id, pt.seq);
    let again = |not: Vec<Mechanism>,
                 only: Option<Mechanism>,
                 from: Option<String>,
                 also: Vec<DiffLine>,
                 why: String| Ask {
        parent: parent.id.clone(),
        seq: pt.seq,
        from,
        only,
        not,
        also,
        why,
        by_engineer: false,
    };
    let now = match read_running_cli(&mut cli, platform).await {
        Ok(n) => n,
        Err(e) => {
            drop(cli);
            s.wire.close().await;
            return stop(c, TargetStatus::RollbackFailed, format!("Nothing was written: the running configuration could not be read ({}). Plan rollback on the change proposes it again.", gate(&e, secrets)));
        }
    };
    let step = if as_it_was(held_before.as_deref(), &pt, &now, secrets) == Some(true) {
        None
    } else {
        Some(match m {
            Mechanism::ReverseLines => {
                if moved_since_proposal(host, &c.id, &c.targets[0], &now, secrets) {
                    Step::Held("the running configuration changed after this rollback was proposed, so the lines approved are no longer the ones that undo the change".into(), again(c.targets[0].failed_mechanisms.clone(), Some(m), Some(now.clone()), Vec::new(), format!("Device {} of change {} moved before its rollback ran.", pt.seq + 1, parent.id)))
                } else {
                    let expected_raw = hub.before(&c.id, 0);
                    let lines = reverse_lines(
                        &pt,
                        held_before.as_deref(),
                        expected_raw.as_deref(),
                        &c.targets[0].snapshot,
                    )
                    .unwrap_or_default();
                    if lines.is_empty() || gate_lines(&lines, secrets) != c.targets[0].commands {
                        Step::Failed(
                            "the reverse lines worked out now are not the ones approved".into(),
                        )
                    } else {
                        match platform::type_lines_on(&mut cli, platform, &lines).await {
                            Ok(ex) => {
                                cli.transcript = ex;
                                Step::Ran
                            }
                            Err(f) => {
                                cli.transcript = f.transcript;
                                Step::Failed(f.why)
                            }
                        }
                    }
                }
            }
            _ => {
                restore(
                    &mut cli,
                    platform,
                    &admin,
                    c,
                    &pt,
                    &now,
                    held_before.as_deref(),
                    hub.before(&c.id, 0).as_deref(),
                    secrets,
                )
                .await
            }
        })
    };
    // Taken before the read below, which keeps no transcript of its own.
    let exchanges = cli.take();
    let after = match step {
        Some(Step::Ran) => read_running_cli(&mut cli, platform)
            .await
            .unwrap_or_default(),
        _ => String::new(),
    };
    drop(cli);
    let unrecorded = s.wire.failures().to_vec();
    s.wire.close().await;
    c.targets[0]
        .rollback
        .extend(gate_exchanges(exchanges, secrets));
    // Whether a rollback that ran left a secret that cannot be checked.
    let mut untold = false;
    let next = match step {
        None => {
            c.targets[0].status = TargetStatus::RolledBack;
            c.targets[0].message =
                "Already as it was before the change; nothing was written.".into();
            Next::Done
        }
        Some(Step::Ran) => {
            match as_it_was(held_before.as_deref(), &pt, &after, secrets) {
                Some(true) => {
                    c.targets[0].status = TargetStatus::RolledBack;
                    c.targets[0].message = format!("Rolled back by {}: the running configuration is as it was before the change.", m.words());
                    if let Some(said) = super::run::kept_outside_said(&pt.commands, secrets) {
                        c.targets[0].message = format!("{} {said}", c.targets[0].message);
                    }
                    Next::Done
                }
                // Only the record's copy is left, with its secrets taken out,
                // and it reads the same as now: what can be seen is back, but
                // not whether the secret the change set is.
                None => {
                    untold = true;
                    c.targets[0].status = TargetStatus::RolledBack;
                    c.targets[0].message = format!("Rolled back by {}: the running configuration matches the one from before the change wherever Corelens can see it, but the change set a secret, which Corelens does not keep in its record, so whether the secret went back cannot be told from here; check it on the device.", m.words());
                    Next::Done
                }
                Some(false) => {
                    c.targets[0].status = TargetStatus::RollbackFailed;
                    c.targets[0].message = format!("Rolled back by {}, but the configuration still differs from before the change; check the device. Nothing else was tried.", m.words());
                    Next::Stop
                }
            }
        }
        Some(Step::Failed(why)) => {
            c.targets[0].status = TargetStatus::RollbackFailed;
            c.targets[0].message = format!(
                "Rollback by {} failed: {}. Nothing else was tried.",
                m.words(),
                gate(&why, secrets)
            );
            let mut not = c.targets[0].failed_mechanisms.clone();
            not.push(m);
            Next::Again(again(
                not,
                None,
                (!now.is_empty()).then(|| now.clone()),
                Vec::new(),
                format!(
                    "The rollback of device {} of change {} by {} failed.",
                    pt.seq + 1,
                    parent.id,
                    m.words()
                ),
            ))
        }
        Some(Step::Held(why, ask)) => {
            c.targets[0].status = TargetStatus::RollbackFailed;
            c.targets[0].message = format!("Nothing was written: {}.", gate(&why, secrets));
            Next::Again(ask)
        }
    };
    say_unrecorded(&mut c.targets[0], &unrecorded);
    if matches!(next, Next::Done) {
        let t = &mut parent.targets[pi];
        t.status = TargetStatus::RolledBack;
        t.timer_settled();
        t.message = if untold {
            format!("Rolled back by change {}; whether the secret this change set went back cannot be told from here.", c.id)
        } else {
            format!("Rolled back by change {}.", c.id)
        };
    }
    crate::applog::info(
        "change",
        &format!(
            "change {} (rollback of {}): {:?}",
            c.id, parent.id, c.targets[0].status
        ),
    );
    next
}

/// A whole configuration restored by the device: its preview first, and
/// the restore only where the preview shows nothing beyond what the
/// proposal named.
#[allow(clippy::too_many_arguments)]
async fn restore(
    cli: &mut Cli<'_, '_>,
    platform: Platform,
    admin: &platform::Admin,
    c: &Change,
    pt: &Target,
    now: &str,
    before_raw: Option<&str>,
    expected_raw: Option<&str>,
    secrets: &redact::Secrets,
) -> Step {
    let t = &c.targets[0];
    let m = t.mechanism.unwrap_or(Mechanism::DeviceCopy);
    let held = |why: String, extra: Vec<DiffLine>| {
        Step::Held(why, Ask {
        parent: c.parent.as_ref().map(|p| p.id.clone()).unwrap_or_default(),
        seq: pt.seq,
        from: Some(now.to_string()),
        only: Some(m),
        not: t.failed_mechanisms.clone(),
        also: extra,
        why: format!("The device's preview of restoring device {}'s copy shows more than its rollback named.", pt.seq + 1),
        by_engineer: false,
    })
    };
    let raw = before_raw.zip(expected_raw);
    // The change this rollback puts back, whose commit or timer it is.
    let parent_id = c.parent.as_ref().map(|p| p.id.clone()).unwrap_or_default();
    // Whether Corelens confirmed that change's commit itself: only then
    // can an entry carrying its confirm's comment be that confirm.
    let confirmed_here = matches!(
        pt.checkpoint,
        Some(Checkpoint::JunosConfirm { confirmed: true })
    );
    match platform {
        Platform::CiscoIosXr => xr_restore(cli, pt, now, before_raw, secrets, held).await,
        Platform::Junos => {
            // The commit this change made, found by its comment; the entry
            // before it is the configuration it is rolled back to.
            let log = match cli.run("show system commit").await {
                Ok(log) => log,
                Err(e) => return Step::Failed(format!("`show system commit` could not be read ({e}), so the commit this change made could not be found, and nothing was written")),
            };
            let n = match platform::junos_before_own_commit(&log, &parent_id, confirmed_here) {
                JunosBefore::At(n) => n,
                JunosBefore::Unknown(why) => return Step::Failed(format!("{}, so nothing was written. Take the change out by hand, or with a change of its own", gate(&why, secrets))),
                JunosBefore::Since { at, newer } => {
                    // Only read: what going back would undo beyond the
                    // change, for the record.
                    let command = format!("show configuration | compare rollback {at}");
                    let undone = match cli.run(&command).await {
                        Ok(p) if platform::refused(&p).is_none() => {
                            let extra = beyond(&p, platform, true, c, pt, raw, secrets);
                            if extra.is_empty() { String::new() } else { format!("; `{command}` shows it would also undo {}", said_lines(&extra)) }
                        }
                        _ => String::new(),
                    };
                    return Step::Failed(format!(
                        "after the commit this change made, `show system commit` lists `{}`, another commit, so going back to the configuration from before this change would undo that commit too{undone}; nothing was written. Take the change out by hand, or with a change of its own",
                        gate(&newer, secrets)
                    ));
                }
            };
            // Under `configure exclusive` no other session commits; the log
            // is read again there, since a commit may have come in between.
            let loaded = async {
                cli.must("configure exclusive").await?;
                let again = cli.run("run show system commit").await?;
                match platform::junos_before_own_commit(&again, &parent_id, confirmed_here) {
                    JunosBefore::At(m) if m == n => {}
                    JunosBefore::Since { newer, .. } => return Err(format!("read again under `configure exclusive`, `show system commit` lists `{newer}` after the commit this change made, so nothing was loaded")),
                    _ => return Err("read again under `configure exclusive`, `show system commit` no longer shows the commit this change made where it was, so nothing was loaded".into()),
                }
                let command = format!("show | compare rollback {n}");
                let preview = cli.must(&command).await?;
                Ok(preview)
            }
            .await;
            let preview = match loaded {
                Ok(p) => p,
                Err(e) => {
                    let _ = cli.run("exit").await;
                    return Step::Failed(e);
                }
            };
            // `show | compare rollback <n>` compares the candidate with that
            // entry, so its `+` lines are what loading the entry takes out.
            let extra = beyond(&preview, platform, true, c, pt, raw, secrets);
            if !extra.is_empty() {
                let _ = cli.run("exit").await;
                return held(format!("`show | compare rollback {n}` shows going back to the configuration before this change's commit would also undo {}", said_lines(&extra)), extra);
            }
            // Loaded, the candidate is compared with the active configuration
            // once more: what is committed is what was previewed.
            let loaded = async {
                cli.must(&format!("rollback {n}")).await?;
                cli.run("show | compare").await
            }
            .await;
            let compare = match loaded {
                Ok(p) => p,
                Err(e) => {
                    let _ = cli.run("rollback 0").await;
                    let _ = cli.run("exit").await;
                    return Step::Failed(e);
                }
            };
            let extra = beyond(&compare, platform, false, c, pt, raw, secrets);
            if !extra.is_empty() {
                let _ = cli.run("rollback 0").await;
                let _ = cli.run("exit").await;
                return held(
                    format!(
                        "`show | compare` after loading rollback {n} shows it would also undo {}",
                        said_lines(&extra)
                    ),
                    extra,
                );
            }
            let committed = cli.must("commit").await;
            let _ = cli.run("exit").await;
            match committed {
                Ok(_) => Step::Ran,
                Err(e) => Step::Failed(e),
            }
        }
        Platform::PanOs => {
            let Some(Checkpoint::PanOsFile(file)) = pt.checkpoint.clone() else {
                return Step::Failed("the device holds no saved file to load".into());
            };
            // The locks first: the commit lock, so that no other
            // administrator commits while the file is loaded, and the
            // configuration lock, so that nobody types into the candidate
            // the load replaces whole. Then whose changes are pending:
            // anyone's, this login's too, would be discarded or committed
            // with it.
            let mut taken: Vec<&str> = Vec::new();
            for (lock, unlock) in admin
                .whole_candidate_locks(&c.id)
                .into_iter()
                .zip(admin.whole_candidate_unlocks(false).into_iter().rev())
            {
                if let Err(e) = platform::panos_done(cli, &lock, platform::LOCKED).await {
                    for unlock in taken.into_iter().rev() {
                        let _ = cli.run(unlock).await;
                    }
                    return Step::Failed(format!(
                        "{}: {e}; nothing was loaded",
                        platform::LOCK_NOT_TAKEN
                    ));
                }
                taken.push(unlock);
            }
            if let Err(e) = cli.must("configure").await {
                for unlock in admin.whole_candidate_unlocks(false) {
                    let _ = cli.run(unlock).await;
                }
                return Step::Failed(e);
            }
            match platform::panos_pending_read(cli, admin, true).await {
                Ok(names) if names.is_empty() => {}
                Ok(names) => {
                    panos_rollback_leave(cli, admin, false).await;
                    return Step::Failed(format!(
                        "`{}` shows {} with changes pending in the candidate configuration, and loading the saved file replaces the whole candidate, which would discard them; nothing was loaded. Roll back once they are committed or reverted",
                        platform::PANOS_PENDING,
                        gate_line(&names.join(", "), secrets)
                    ));
                }
                Err(e) => {
                    panos_rollback_leave(cli, admin, false).await;
                    return Step::Failed(format!("{e}; nothing was loaded"));
                }
            }
            // And that the candidate is the running configuration: the load
            // replaces it, and what follows commits or reverts it whole.
            if let Err(e) = platform::panos_untouched(cli).await {
                panos_rollback_leave(cli, admin, false).await;
                return Step::Failed(format!("{e}; nothing was loaded"));
            }
            let load = format!("load config from {file}");
            if let Err(e) = platform::panos_done(cli, &load, "config loaded from").await {
                return match panos_unload(cli, admin, &file, secrets).await {
                    Ok(()) => {
                        panos_rollback_leave(cli, admin, false).await;
                        Step::Failed(e)
                    }
                    Err(left) => Step::Failed(format!("{e}; {left}")),
                };
            }
            // The candidate, now the file, against the running
            // configuration: `+` is what loading brings back, the predicted
            // diff's own direction.
            let preview = match cli.must(&format!("run {}", platform::PANOS_DIFF)).await {
                Ok(p) => p,
                Err(e) => {
                    return match panos_unload(cli, admin, &file, secrets).await {
                        Ok(()) => {
                            panos_rollback_leave(cli, admin, false).await;
                            Step::Failed(e)
                        }
                        Err(left) => Step::Failed(format!("{e}; {left}")),
                    };
                }
            };
            if platform::preview_lines(platform, &preview).is_empty() {
                let why = format!(
                    "`{}` after loading {file} shows no difference that can be read, so what a commit would undo is not known",
                    platform::PANOS_DIFF
                );
                return match panos_unload(cli, admin, &file, secrets).await {
                    Ok(()) => {
                        panos_rollback_leave(cli, admin, false).await;
                        Step::Failed(format!("{why}, and nothing was committed"))
                    }
                    Err(left) => Step::Failed(format!("{why}, so nothing was committed; {left}")),
                };
            }
            let extra = beyond(&preview, platform, false, c, pt, raw, secrets);
            if !extra.is_empty() {
                let why = format!(
                    "`{}` after loading {file} shows it would also undo {}",
                    platform::PANOS_DIFF,
                    said_lines(&extra)
                );
                return match panos_unload(cli, admin, &file, secrets).await {
                    Ok(()) => {
                        panos_rollback_leave(cli, admin, false).await;
                        held(why, extra)
                    }
                    Err(left) => Step::Failed(format!("{why}, so nothing was committed; {left}")),
                };
            }
            if let Err(e) = platform::panos_commit(cli, platform::Admin::WHOLE_COMMIT).await {
                if e.starts_with(platform::COMMIT_UNANSWERED) {
                    return Step::Failed(e);
                }
                return match panos_unload(cli, admin, &file, secrets).await {
                    Ok(()) => {
                        panos_rollback_leave(cli, admin, false).await;
                        Step::Failed(e)
                    }
                    Err(left) => Step::Failed(format!("{e}; {left}")),
                };
            }
            panos_rollback_leave(cli, admin, admin.partial).await;
            Step::Ran
        }
        _ => {
            let Some(command) = platform::preview_command(
                platform,
                pt.checkpoint.as_ref().unwrap_or(&Checkpoint::None),
            ) else {
                return Step::Failed("this platform's preview of a restore has not been checked against its vendor's reference, so its copy is not restored".into());
            };
            let preview = match cli.run(&command).await {
                Ok(p) if platform::refused(&p).is_none() => p,
                Ok(p) => {
                    return Step::Failed(format!(
                        "`{command}` was refused: {}",
                        platform::refused(&p).unwrap_or_default()
                    ))
                }
                Err(e) => return Step::Failed(format!("`{command}` could not be read: {e}")),
            };
            // IOS's preview compares the copy with the running configuration;
            // EOS's `diff` the running configuration with the copy, which is
            // the predicted diff's own direction.
            let extra = beyond(
                &preview,
                platform,
                platform != Platform::AristaEos,
                c,
                pt,
                raw,
                secrets,
            );
            if !extra.is_empty() {
                return held(
                    format!(
                        "`{command}` shows restoring the copy would also undo {}",
                        said_lines(&extra)
                    ),
                    extra,
                );
            }
            // `configure revert now` puts back what the device archived when
            // the timer waiting now was started, and EOS's abort what was
            // running before the session's commit: only while that timer is
            // this change's.
            if matches!(m, Mechanism::RevertNow | Mechanism::AbortSession) {
                let command = platform.timer_status_command().unwrap_or_default();
                let status = cli.run(command).await;
                let checkpoint = pt.checkpoint.clone().unwrap_or(Checkpoint::None);
                let ours = status
                    .as_deref()
                    .ok()
                    .filter(|o| platform::timer_pending(platform, o) == Some(true))
                    .and_then(|o| platform::timer_is_ours(platform, &checkpoint, o, &parent_id));
                if ours != Some(true) {
                    return Step::Failed(format!("`{command}` does not show the timer this change started still waiting, so {} would put back something else", m.words()));
                }
            }
            let ran = match (m, &pt.checkpoint) {
                (Mechanism::RevertNow, _) => cli.must("configure revert now").await.map(|_| ()),
                (Mechanism::AbortSession, Some(Checkpoint::EosSession { session, .. })) => cli
                    .must(&platform::eos::abort_command(session))
                    .await
                    .map(|_| ()),
                (Mechanism::DeviceCopy, Some(Checkpoint::EosSession { file, .. })) => cli
                    .must(&platform::eos::replace_command(file))
                    .await
                    .map(|_| ()),
                (_, Some(Checkpoint::Flash { file, .. })) => {
                    let replace = format!("configure replace {file} force");
                    cli.run_answering(&replace, &[("[no]", b"yes\n"), ("[confirm]", b"\n")])
                        .await
                        .and_then(|out| match platform::refused(&out) {
                            Some(why) => Err(format!("`{replace}` was refused: {why}")),
                            None => Ok(()),
                        })
                }
                _ => Err("the device holds no copy to restore".into()),
            };
            match ran {
                Ok(()) => Step::Ran,
                Err(e) => Step::Failed(e),
            }
        }
    }
}

/// Leaves PAN-OS configuration mode after a rollback and gives back the
/// locks it took; `committed`, a commit has given the commit lock back.
async fn panos_rollback_leave(cli: &mut Cli<'_, '_>, admin: &platform::Admin, committed: bool) {
    let _ = cli.run("exit").await;
    for unlock in admin.whole_candidate_unlocks(committed) {
        let _ = cli.run(unlock).await;
    }
}

/// Takes a saved file loaded on PAN-OS back out of the candidate, and
/// reads whose changes are pending to know it went: `Ok` where this login
/// has none left. Otherwise the file is still in the candidate, where the
/// next commit on the device would commit it; configuration mode is left
/// but the locks are kept, so that nobody else commits it or adds to it,
/// and the error says what is left and how to clear it.
async fn panos_unload(
    cli: &mut Cli<'_, '_>,
    admin: &platform::Admin,
    file: &str,
    secrets: &redact::Secrets,
) -> Result<(), String> {
    let revert = platform::Admin::WHOLE_REVERT;
    let reverted = cli.must(revert).await;
    let mut pending = platform::panos_pending_read(cli, admin, true).await;
    if reverted.is_ok() && pending.is_ok() && !admin.partial {
        // No list there says a file is still loaded: the comparison does.
        if let Err(e) = platform::panos_untouched(cli).await {
            pending = Err(e);
        }
    }
    let why = match (&reverted, &pending) {
        // Both: a file that is loaded names nobody in that list, so an empty
        // one says nothing of a revert that was refused.
        (Ok(_), Ok(names)) if !names.iter().any(|n| n == &admin.name) => return Ok(()),
        (Err(e), _) => format!(
            "`{revert}` did not take it back out ({})",
            gate_line(e, secrets)
        ),
        (Ok(_), Ok(_)) => format!(
            "after `{revert}`, `{}` still lists {} with pending changes",
            platform::PANOS_PENDING,
            admin.name
        ),
        (Ok(_), Err(e)) => format!(
            "after `{revert}`, whether it went could not be read ({})",
            gate_line(e, secrets)
        ),
    };
    let _ = cli.run("exit").await;
    let unlocks = admin.whole_candidate_unlocks(false);
    Err(format!(
        "the saved file {file} loaded into the candidate configuration is still in the candidate: {why}. The next commit on the device would commit it and undo every change since it was saved, so Corelens kept its locks (given back with {}) and nobody else can commit it or add to it. On the device, take it out with `{revert}`, check `{}` no longer lists {}, then give the locks back",
        unlocks.iter().map(|u| format!("`{u}`")).collect::<Vec<_>>().join(" and "),
        platform::PANOS_PENDING,
        admin.name
    ))
}

/// IOS XR's rollback: back to before the change's own commit,
/// the oldest after the one recorded before the push, goes back to the
/// configuration from before it (the reference: it undoes that commit and
/// every one after it). Only where every commit after it is the change's
/// own, and only where the device's preview, `show configuration rollback
/// changes to <id>`, applied to the running configuration, gives the one
/// from before the change and nothing else. The rollback is then loaded
/// into a session of its own under `configure exclusive` (`load rollback
/// changes to <id>`), the list read again there, and committed, so no
/// other administrator's commit can come in between the last read and the
/// write; what the device holds after it is read and compared by the
/// caller.
async fn xr_restore(
    cli: &mut Cli<'_, '_>,
    pt: &Target,
    now: &str,
    before_raw: Option<&str>,
    secrets: &redact::Secrets,
    held: impl Fn(String, Vec<DiffLine>) -> Step,
) -> Step {
    let Some(Checkpoint::XrCommit { ours, .. }) = &pt.checkpoint else {
        return Step::Failed(
            "the record holds no commit this change made, so nothing was written".into(),
        );
    };
    let Some(id) = ours.first().cloned() else {
        return Step::Failed("the device listed no commit of this change's own after the push, so what to go back from cannot be told, and nothing was written".into());
    };
    // Every commit from the change's own to the newest is the change's.
    let check = |out: &str| -> Result<(), String> {
        let ids = platform::xr_commits(out).ok_or_else(|| {
            format!(
                "`{}` could not be read as a commit list, so nothing was written",
                platform::XR_LIST
            )
        })?;
        let Some(at) = ids.iter().position(|i| *i == id) else {
            return Err(format!("`{}` no longer lists commit {id}, the one this change made, so nothing was written. Take the change out by hand, or with a change of its own", platform::XR_LIST));
        };
        match ids[..at].iter().find(|i| !ours.contains(i)) {
            Some(newer) => Err(format!("after commit {id}, the one this change made, `{}` lists commit {}, another, so going back to the configuration from before this change would undo that commit too; nothing was written. Take the change out by hand, or with a change of its own", platform::XR_LIST, gate(newer, secrets))),
            None => Ok(()),
        }
    };
    match cli.run(platform::XR_LIST).await {
        Ok(out) => {
            if let Err(e) = check(&out) {
                return Step::Failed(e);
            }
        }
        Err(e) => {
            return Step::Failed(format!(
                "`{}` could not be read ({e}), so nothing was written",
                platform::XR_LIST
            ))
        }
    }
    let command = format!("show configuration rollback changes to {id}");
    let preview = match cli.run(&command).await {
        Ok(p) if platform::refused(&p).is_none() => p,
        Ok(p) => {
            return Step::Failed(format!(
                "`{command}` was refused: {}",
                platform::refused(&p).unwrap_or_default()
            ))
        }
        Err(e) => return Step::Failed(format!("`{command}` could not be read: {e}")),
    };
    // What the rollback would type, applied to what the device holds now,
    // against the configuration from before the change: read this run with
    // its secrets where it is held, else the record's copy.
    let before = before_raw.unwrap_or(&pt.snapshot);
    if before == redact::WITHHELD || before.is_empty() {
        return Step::Failed("the configuration from before the change is not held, so what the rollback would give cannot be checked, and nothing was written".into());
    }
    let typed: Vec<String> = preview
        .lines()
        .map(|l| l.trim_end_matches('\r').to_string())
        .filter(|l| !l.trim().starts_with("Building configuration"))
        .collect();
    let after = diff::apply(&diff::parse(now), &typed);
    let off = diff::tree_diff(&diff::parse(before), &after);
    let extra: Vec<DiffLine> = off
        .into_iter()
        .map(|d| DiffLine {
            mark: d.mark,
            text: gate_line(&d.text, secrets),
        })
        .collect();
    if extra.iter().any(|d| d.mark != " ") {
        return held(format!("`{command}` shows the rollback would not give the configuration from before this change: it would leave or also undo {}", said_lines(&extra)), extra);
    }
    // Loaded and committed under `configure exclusive`, where no other
    // session commits, after the list is read once more there: a commit
    // that came in at any time before would be undone too, and none can
    // come in after.
    if let Err(e) = cli.must("configure exclusive").await {
        return Step::Failed(format!(
            "`configure exclusive` was refused ({}), so nothing was written",
            gate_line(&e, secrets)
        ));
    }
    let locked: Result<(), String> = async {
        let again = cli.run(&format!("do {}", platform::XR_LIST)).await.map_err(|e| format!("`{}` could not be read again under `configure exclusive` ({e}), so nothing was written", platform::XR_LIST))?;
        check(&again)?;
        cli.must(&format!("load rollback changes to {id}")).await?;
        cli.must("show commit changes diff").await?;
        cli.must("commit").await?;
        Ok(())
    }
    .await;
    match locked {
        Ok(()) => {
            let _ = cli.run("end").await;
            Step::Ran
        }
        Err(e) => {
            // The target configuration is discarded: nothing it loaded is
            // committed.
            let _ = cli.run("abort").await;
            Step::Failed(e)
        }
    }
}

/// The lines a preview showed beyond the rollback, as a message names
/// them: each with the blocks it is in.
fn said_lines(extra: &[DiffLine]) -> String {
    let lines = diff_paths(extra);
    let said = lines
        .iter()
        .take(6)
        .map(|(m, path)| match path.split_last() {
            Some((own, blocks)) if !blocks.is_empty() => {
                format!("`{m}{own}` under `{}`", blocks.join(" › "))
            }
            Some((own, _)) => format!("`{m}{own}`"),
            None => String::new(),
        });
    said.collect::<Vec<_>>().join(", ") + if lines.len() > 6 { ", and more" } else { "" }
}

/// The lines of a device's preview that the rollback was not approved to
/// undo, each in its block, in the direction of the proposal's predicted
/// diff and through the gate a line at a time. IOS's preview compares the
/// copy with the running configuration (`flip`: its `+` lines are the ones
/// a restore takes out); Junos's compares the configuration loaded with
/// the active one, which is the predicted diff's own direction.
///
/// Asked of the texts read this run where they are held, secrets and all;
/// else of the record's copies, where a line holding a secret counts as
/// the change's own when the change typed that setting.
fn beyond(
    preview: &str,
    platform: Platform,
    flip_marks: bool,
    c: &Change,
    pt: &Target,
    raw: Option<(&str, &str)>,
    secrets: &redact::Secrets,
) -> Vec<DiffLine> {
    let turn = |m: char| match (flip_marks, m) {
        (true, '+') => '-',
        (true, '-') => '+',
        (_, m) => m,
    };
    let t = &c.targets[0];
    let approved_also = line_keys(&t.also_undoes);
    let mut out: Vec<Marked> = Vec::new();
    match raw {
        Some((before, expected)) => {
            let allowed = keyed(&path_diff(expected, before));
            for (m, path) in platform::preview_lines(platform, preview) {
                let m = turn(m);
                let shown = gate_path(&path, secrets);
                if !allowed.contains(&(m, path_key(&path)))
                    && !approved_also.contains(&(m, path_key(&shown)))
                {
                    out.push((m, shown));
                }
            }
        }
        None => {
            let allowed = if usable(&t.snapshot) && usable(&pt.snapshot) {
                keyed(&path_diff(&t.snapshot, &pt.snapshot))
            } else {
                line_keys(&t.predicted)
            };
            let typed: Vec<String> = pt
                .commands
                .iter()
                .filter_map(|l| {
                    // A secret the record does not keep: one the gate took
                    // out, or one the engineer typed at approval.
                    [redact::MARK, secret_lines::SLOT]
                        .into_iter()
                        .find(|m| l.contains(m))
                        .and_then(|m| l.split(m).next())
                        .map(|head| head.trim().trim_start_matches("no ").to_string())
                })
                .collect();
            for (m, path) in platform::preview_lines(platform, preview) {
                let m = turn(m);
                let shown = gate_path(&path, secrets);
                let k = (m, path_key(&shown));
                let text = shown.last().map(String::as_str).unwrap_or_default();
                let ours_secret = text.contains(redact::MARK)
                    && text.split(redact::MARK).next().is_some_and(|head| {
                        typed
                            .iter()
                            .any(|h| !h.is_empty() && head.trim().trim_start_matches("no ") == h)
                    });
                if !allowed.contains(&k) && !approved_also.contains(&k) && !ours_secret {
                    out.push((m, shown));
                }
            }
        }
    }
    render(&out)
}

async fn keep(
    host: &Host<'_>,
    c: &mut Change,
    parent: &mut Change,
    pi: usize,
    secrets: &redact::Secrets,
) -> Next {
    // Held on a device with no timer: nothing is sent, the decision is
    // recorded and the change is kept as it is.
    if super::run::held_for_comparison(&parent.targets[pi]) && c.targets[0].commands.is_empty() {
        let t = &c.targets[0];
        let started = json!({ "seq": t.seq, "device": t.device, "address": t.address, "port": t.port, "parent": c.parent, "sent": false, "osAccount": ledger::os_account() });
        if let Err(e) = note(
            host,
            c,
            "change.keep_started",
            ledger::ENGINEER,
            started,
            secrets,
        ) {
            return stop(c, TargetStatus::KeepFailed, format!("Nothing was kept: {e}, and a decision is not carried out before it is recorded."));
        }
        c.targets[0].status = TargetStatus::Kept;
        c.targets[0].message = "Kept: nothing was sent, and the change stays on the device as it is, on your approval, although its checks did not let Corelens confirm it. Not saved: saving is a separate approval.".into();
        let pt = &mut parent.targets[pi];
        pt.status = TargetStatus::Kept;
        pt.message = format!("Kept by change {}, on the engineer's approval, although its checks did not let Corelens confirm it.", c.id);
        return Next::Done;
    }
    if parent.targets[pi].status != TargetStatus::DeviceRollingBack
        || parent.targets[pi].confirm_by_ms.is_none()
    {
        let now = describe_target(parent.targets[pi].status);
        return stop(
            c,
            TargetStatus::KeepFailed,
            format!(
                "Nothing was sent: device {} of change {} no longer waits on its timer ({now}).",
                parent.targets[pi].seq + 1,
                parent.id
            ),
        );
    }
    let mut s = match begin(host, c, parent, pi, "keep", secrets).await {
        Ok(s) => s,
        Err(why) => return stop(c, TargetStatus::KeepFailed, why),
    };
    let platform = s.platform;
    let mut cli = Cli::new(&mut s.wire);
    // Confirmed only while the timer still waits, while it is the timer
    // this change started, and while there is time left to confirm it
    // before the device's own deadline: once it has run out the device
    // holds the configuration from before, and a confirm or a commit then
    // keeps something else; a timer someone else started after it is
    // theirs, and confirming it would keep their change.
    let status = match platform.timer_status_command() {
        Some(command) => cli.run(command).await.ok(),
        None => None,
    };
    let mut checkpoint = parent.targets[pi]
        .checkpoint
        .clone()
        .unwrap_or(Checkpoint::None);
    let pending = status
        .as_deref()
        .and_then(|o| platform::timer_pending(platform, o));
    let ours = status
        .as_deref()
        .and_then(|o| platform::timer_is_ours(platform, &checkpoint, o, &parent.id));
    let in_time = parent.targets[pi]
        .confirm_by_ms
        .is_some_and(|by| now_ms() < by - super::safety::MARGIN_MS);
    let kept = if pending == Some(true) && ours == Some(true) && in_time {
        Some(platform::confirm(&mut cli, platform, &mut checkpoint, &parent.id).await)
    } else {
        None
    };
    let mut exchanges = cli.take();
    // A confirm that failed: what the device holds now is read in the
    // same session, not assumed, since its timer may have run out already
    // or may still wait. Only reads are sent.
    let kept = match kept {
        Some(Err(f)) => {
            exchanges.extend(f.transcript);
            let status = match platform.timer_status_command() {
                Some(command) => cli.run(command).await.ok(),
                None => None,
            };
            let now = read_running_cli(&mut cli, platform).await;
            exchanges.extend(cli.take());
            Some(Err((f.why, status, now)))
        }
        Some(Ok(_)) => Some(Ok(())),
        None => None,
    };
    drop(cli);
    let unrecorded = s.wire.failures().to_vec();
    s.wire.close().await;
    c.targets[0]
        .rollback
        .extend(gate_exchanges(exchanges, secrets));
    let command = platform.timer_status_command().unwrap_or("");
    let next = match kept {
        None if pending == Some(true) && !in_time => stop(c, TargetStatus::KeepFailed, format!("Only `{command}` was sent, a read: too little time is left before the device's own deadline to confirm the change, so nothing was confirmed. The device rolls back by itself when its timer runs out, and Corelens reads it then.")),
        None if pending == Some(true) => {
            let whose = match (platform, status.as_deref()) {
                (Platform::Junos, Some(o)) => platform::junos_newest_commit(&o.to_ascii_lowercase()).map(|(e, _)| format!(": the newest commit on the device reads `{}`", gate(&e.split_whitespace().collect::<Vec<_>>().join(" "), secrets))).unwrap_or_default(),
                (_, Some(o)) => platform::timer_armed(o).map(|at| format!(": it reads `{}`", gate(&at, secrets))).unwrap_or_default(),
                _ => String::new(),
            };
            let said = if ours == Some(false) { "a confirm timer is waiting that is not the one this change started" } else { "it cannot be told whether the confirm timer waiting is the one this change started" };
            stop(c, TargetStatus::KeepFailed, format!("Only `{command}` was sent, a read: {said}{whose}. Nothing was confirmed: confirming it would keep someone else's change, which is theirs to confirm or to let roll back. Read it now on the change says what the device holds."))
        }
        None => stop(c, TargetStatus::KeepFailed, format!("Only `{command}` was sent, a read: it does not show the device's confirm timer still waiting, so nothing was confirmed. Read it now on the change says what the device holds.")),
        Some(Err((why, status, now))) => keep_unconfirmed(host, c, parent, pi, &why, status, now, secrets),
        Some(Ok(())) => {
            c.targets[0].status = TargetStatus::Kept;
            c.targets[0].message = "Kept: the device's confirm timer was confirmed, so the change stays although its checks failed. Not saved: saving is a separate approval.".into();
            let t = &mut parent.targets[pi];
            t.status = TargetStatus::Kept;
            t.checkpoint = Some(checkpoint);
            t.timer_settled();
            t.message = format!("Kept by change {}, on the engineer's approval, although its checks failed.", c.id);
            Next::Done
        }
    };
    say_unrecorded(&mut c.targets[0], &unrecorded);
    next
}

/// A keep whose confirm failed, as the timer's status read and the running
/// configuration read straight after it say: rolled back by the device;
/// kept all the same, the timer no longer waiting and the change still
/// there; still waiting on the timer, which is read back when it is due;
/// or not to be told from what was read. The device the keep was for is
/// recorded as the reads show it, and nothing but reads was sent.
#[allow(clippy::too_many_arguments)]
fn keep_unconfirmed(
    host: &Host<'_>,
    c: &mut Change,
    parent: &mut Change,
    pi: usize,
    why: &str,
    status: Option<String>,
    now: Result<String, String>,
    secrets: &redact::Secrets,
) -> Next {
    let platform = parent.targets[pi].platform;
    let first = format!("Confirming failed: {}.", gate(why, secrets));
    let pending = status
        .as_deref()
        .and_then(|o| platform::timer_pending(platform, o));
    let said = status_said(platform, status.as_deref(), secrets);
    let now = match now {
        Ok(n) => n,
        Err(e) => {
            return stop(
                c,
                TargetStatus::KeepFailed,
                format!("{first} {said}; the running configuration could not be read afterwards ({}). Nothing else was sent; Read it now on change {} reads the device again.", gate(&e, secrets), parent.id),
            )
        }
    };
    let held = host
        .changes
        .and_then(|h| h.before(&parent.id, parent.targets[pi].seq));
    let was = as_it_was(held.as_deref(), &parent.targets[pi], &now, secrets);
    let keep_id = c.id.clone();
    let pt = &mut parent.targets[pi];
    match (was, pending) {
        (Some(true), _) => {
            pt.status = TargetStatus::RolledBack;
            pt.timer_settled();
            pt.message = format!("Rolled back by the device: its confirm timer ran out before change {keep_id} could keep the change. {said}; the running configuration is as it was before the change.");
            stop(c, TargetStatus::KeepFailed, format!("{first} Rolled back by the device: its confirm timer ran out before the change could be kept. {said}; the running configuration is as it was before the change. Nothing was kept."))
        }
        (_, Some(true)) => stop(
            c,
            TargetStatus::KeepFailed,
            format!("{first} {said}: the device still waits on its confirm timer and holds the change. Unless something confirms it first, the device puts the configuration from before the change back by itself when the timer runs out, and Corelens reads it back then."),
        ),
        (Some(false), Some(false)) => {
            let cause = confirmed_by(platform, status.as_deref(), secrets).unwrap_or_else(|| "it was confirmed though the confirm reported a failure, or something other than Corelens confirmed it".into());
            pt.status = TargetStatus::Kept;
            pt.timer_settled();
            pt.message = format!("Kept, although its checks failed: {said}, and the running configuration still holds the change: {cause}. Change {keep_id} reported its confirm as failed.");
            c.targets[0].status = TargetStatus::Kept;
            c.targets[0].message = format!("{first} {said}, and the running configuration still holds the change: {cause}. The change stays although its checks failed. Not saved: saving is a separate approval.");
            Next::Done
        }
        (_, None) => stop(
            c,
            TargetStatus::KeepFailed,
            format!("{first} Whether the timer still waits could not be told ({said}), and the running configuration still holds the change. Nothing else was sent; Read it now on change {} reads the device again.", parent.id),
        ),
        (None, Some(false)) => {
            pt.status = TargetStatus::VerifyFailed;
            pt.timer_settled();
            pt.message = format!("{first} {said}, and whether the change is still on the device cannot be told from here: what it set is a value Corelens does not keep in its record. Nothing was sent but reads; check the device. {}", rollback_hint(platform));
            stop(c, TargetStatus::KeepFailed, format!("{first} {said}, and whether the change is still on the device cannot be told from here. Nothing was sent but reads; check the device."))
        }
    }
}

/// Where the change a rollback put back had been saved since, a save of
/// the configuration as it is now is proposed (it is never made without
/// its own approval). Whether one was.
fn offer_save(host: &Host<'_>, rollback: &Change, p: &Parent) -> bool {
    let Some(project) = rollback.project_id.clone() else {
        return false;
    };
    let saved = {
        let Ok(conn) = host.state.db.lock() else {
            return false;
        };
        let parent = store::get(&conn, &p.id).ok().flatten();
        let on = &rollback.targets[0];
        let since = parent.map(|c| c.created_ms).unwrap_or(i64::MAX);
        store::list(&conn, Some(&project), 2000)
            .unwrap_or_default()
            .iter()
            .any(|c| {
                c.kind == Kind::Save
                    && c.created_ms >= since
                    && c.targets.iter().any(|t| {
                        t.address == on.address
                            && t.port == on.port
                            && t.status == TargetStatus::Saved
                    })
            })
    };
    if !saved {
        return false;
    }
    let device = rollback.targets[0].device.clone();
    let reason = format!("Change {} was saved before rollback {} put it back; this saves the configuration as it is now.", p.id, rollback.id);
    #[cfg(test)]
    if let Some(hub) = host.changes {
        if let Ok(mut offered) = hub.saves_offered.lock() {
            offered.push((device.clone(), reason.clone()));
        }
    }
    let Some(app) = host.app.clone() else {
        return true;
    };
    let port = host.ssh_port;
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let hub = app.state::<ChangeHub>();
        let emit = |c: &Change| {
            let _ = app.emit(EVENT, c);
        };
        let noop = |_: &super::super::Activity| {};
        let host = Host {
            state: state.inner(),
            templates: None,
            ssh_port: port,
            emit: &noop,
            changes: Some(hub.inner()),
            emit_change: &emit,
            source: super::super::Source::Operator,
            app: Some(app.clone()),
        };
        let out = propose_save(
            &host,
            &project,
            &json!({ "target": device, "reason": reason }),
        )
        .await;
        if let Err(e) = out.result {
            crate::applog::warn(
                "change",
                &format!("the save offered after a rollback was not proposed: {e}"),
            );
        }
    });
    true
}

/// A proposal waiting for its decision, approved as the engineer approves
/// it in the window, its device's name typed, and carried out.
#[cfg(test)]
pub(crate) async fn approved(host: &Host<'_>, id: &str) -> CmdResult<Change> {
    let hub = host.changes.ok_or("Rollback is not available from here.")?;
    let device = load(host.state, id)?.targets[0].device.clone();
    let call = settle(host, id);
    tokio::pin!(call);
    crate::test_wait::while_running(&mut call, "the proposal to wait for its decision", || {
        hub.is_waiting(id).then_some(())
    })
    .await;
    decide_as_operator(host.state, hub, id, vec![0], &[device], None)?;
    call.await
}

/// Plan rollback clicked on a device of a change, and the proposal it makes
/// approved: what the engineer does in the window.
#[cfg(test)]
pub(crate) async fn roll_back_approved(
    host: &Host<'_>,
    parent: &str,
    seq: u32,
) -> CmdResult<Change> {
    let p = plan(host, Ask::clicked(parent, seq))?;
    approved(host, &p.id).await
}

/// A rollback or a keep as the record keeps it, waiting, for tests that
/// need one without a device.
#[cfg(test)]
pub(crate) fn fixture(kind: Kind, id: &str, project: &str) -> Change {
    let target = Target {
        seq: 0,
        device: "SW1".into(),
        address: "127.0.0.1".into(),
        port: 22,
        port_kept: false,
        platform: Platform::CiscoIos,
        platform_name: Platform::CiscoIos.name().into(),
        commands: vec!["configure confirm".into()],
        touches_secret: false,
        verify_commands: Vec::new(),
        verify_ratings: Vec::new(),
        assessment: Assessment {
            class: risk::Class::Low,
            hard_blocks: Vec::new(),
            summary: String::new(),
        },
        predicted: Vec::new(),
        predicted_is_model: false,
        rollback_plan: String::new(),
        status: TargetStatus::Pending,
        message: String::new(),
        checkpoint: None,
        snapshot: String::new(),
        actual: Vec::new(),
        push: Vec::new(),
        verification: Vec::new(),
        rollback: Vec::new(),
        read_back: Vec::new(),
        confirm_by_ms: None,
        read_back_at_ms: None,
        read_back_found: None,
        check_plan: None,
        checks: None,
        updated_ms: 0,
        after: String::new(),
        mechanism: (kind == Kind::Rollback).then_some(Mechanism::ReverseLines),
        preview: None,
        also_undoes: Vec::new(),
        failed_mechanisms: Vec::new(),
        timer: None,
        safety_net: None,
        blast_radius: None,
        typed: Vec::new(),
        trial: None,
        secret_slots: Vec::new(),
        undo: None,
    };
    Change {
        id: id.into(),
        project_id: Some(project.into()),
        kind,
        source: "corelens".into(),
        proposer: "Corelens".into(),
        reason: "fixture".into(),
        created_ms: now_ms(),
        deadline_ms: now_ms() + 60_000,
        status: ChangeStatus::Pending,
        decided_ms: None,
        decided_by: String::new(),
        note: String::new(),
        targets: vec![target],
        parent: Some(Parent {
            id: "parent".into(),
            seq: 0,
        }),
        request: Default::default(),
    }
}

/// Reads a device back with [`read_back_as`] `grace_ms` after its timer is
/// due, and where the timer is still waiting, once more when that one is
/// due, and no more. A read-back that fails is written to the log. What
/// the last read found, if it read.
pub(crate) async fn read_back_when_due(
    host: &Host<'_>,
    id: &str,
    seq: u32,
    at_ms: i64,
    grace_ms: i64,
) -> Option<Reading> {
    let mut at = at_ms;
    let mut found = None;
    for when in [When::Due, When::Last] {
        let wait = (at - now_ms()).max(0) + grace_ms.max(0);
        tokio::time::sleep(Duration::from_millis(wait as u64)).await;
        match read_back_as(host, id, seq, when).await {
            Ok((c, Reading::StillPending)) => {
                found = Some(Reading::StillPending);
                // The next read waits for the latest the timer can still
                // run, which the read recorded, less the grace it adds.
                match c
                    .targets
                    .iter()
                    .find(|t| t.seq == seq)
                    .and_then(|t| t.read_back_at_ms)
                {
                    Some(next) => at = next - READ_BACK_GRACE_MS,
                    None => break,
                }
            }
            Ok((_, reading)) => return Some(reading),
            Err(e) => {
                crate::applog::warn("change", &format!("change {id} device {}: reading the device back after its timer failed: {e}", seq + 1));
                return None;
            }
        }
    }
    found
}

/// Which read-back this is, for what its record says comes next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum When {
    /// The first, scheduled for when the timer is due.
    Due,
    /// The scheduled one after a timer that was still waiting.
    Last,
    /// The engineer's Read it now.
    Asked,
}

/// What a read-back after a device's confirm timer found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reading {
    /// The device holds the configuration it had before the change.
    RolledBackByDevice,
    /// The timer is no longer waiting and the change is still there:
    /// something else confirmed it.
    StillChanged,
    /// The timer is still waiting.
    StillPending,
    /// Neither could be told from what was read.
    Unknown,
    /// The device was not read; the record says why.
    NotRead,
    /// The device is no longer waiting on its timer in the record (the
    /// engineer rolled it back meanwhile): nothing was read.
    NotWaiting,
}

/// How a device read back after its timer is put back, for a record that
/// points the engineer at it.
pub(super) fn rollback_hint(platform: Platform) -> &'static str {
    match platform {
        Platform::Junos => "Nothing is rolled back unless you approve a rollback, which loads the configuration from before the commit Corelens made, found by its comment in the commit log, only where no other commit came after it, and shows what committing it would change first.",
        Platform::CiscoIosXr => "Nothing is rolled back unless you approve a rollback, which goes back to before the commit the change made by loading its rollback changes under configure exclusive and committing them, only where no other commit came after it, and reads the device's preview of it first.",
        _ => "Nothing is rolled back unless you approve a rollback, which names the one way it is done; where the device would restore its copy whole, its preview is read first and nothing is restored if it would undo anything else.",
    }
}

/// What a read that finds a device's confirm timer still waiting at
/// `read_at` makes of its deadline: the deadline a confirm or a keep is
/// measured against, and the latest the timer can still run, which the
/// next scheduled read waits for.
///
/// The deadline only ever moves earlier. Finding the timer waiting says
/// it has not run out at this instant, never that it has longer than the
/// record said: IOS prints the timer's configured length, not what is left,
/// and Junos what is left in whole minutes, rounded up, so `minutes_left`
/// minus one minute is all that is known to be left. Where the recorded
/// deadline has passed though the timer still waits, it stays passed, and
/// nothing is confirmed against it.
///
/// The latest it can run is the other bound: what is left as the device
/// rounds it up, or, where the device does not say, the timer's whole
/// length from now.
pub(super) fn still_pending_deadline(
    recorded: Option<i64>,
    minutes_left: Option<u32>,
    configured: u32,
    read_at: i64,
) -> (Option<i64>, i64) {
    let known_left = minutes_left.map(|m| read_at + i64::from(m.saturating_sub(1)) * 60_000);
    let deadline = match (recorded, known_left) {
        (Some(r), Some(k)) => Some(r.min(k)),
        (r, k) => r.or(k),
    };
    let latest = read_at + i64::from(minutes_left.unwrap_or(configured)) * 60_000;
    (deadline, latest.max(deadline.unwrap_or(latest)))
}

/// The first read-back after a device's timer, as the schedule runs it.
#[cfg(test)]
pub(crate) async fn read_back(host: &Host<'_>, id: &str, seq: u32) -> CmdResult<(Change, Reading)> {
    read_back_as(host, id, seq, When::Due).await
}

/// Reads a device back after its confirm timer ran out and records what it
/// says. It sends the platform's timer status read and the running
/// configuration read and nothing else: no configuration line, no
/// rollback, no confirm, whatever it finds. Putting the device back stays
/// the engineer's decision.
pub(super) async fn read_back_as(
    host: &Host<'_>,
    id: &str,
    seq: u32,
    when: When,
) -> CmdResult<(Change, Reading)> {
    let out = read_back_logged(host, id, seq, when).await;
    if let Ok((c, reading)) = &out {
        if let (Some(i), false) = (
            c.targets.iter().position(|t| t.seq == seq),
            *reading == Reading::NotWaiting,
        ) {
            let t = &c.targets[i];
            let body = json!({ "seq": seq, "reading": format!("{reading:?}"), "status": t.status, "message": t.message });
            note_logged(
                host,
                c,
                "change.read_back",
                ledger::CORELENS,
                body,
                &super::super::vault_secrets(host.state),
            );
            sign_ledger(host, c, "final state");
        }
    }
    out
}

pub(super) async fn read_back_logged(
    host: &Host<'_>,
    id: &str,
    seq: u32,
    when: When,
) -> CmdResult<(Change, Reading)> {
    let state = host.state;
    let hub = host
        .changes
        .ok_or("Reading a device back is not available from here.")?;
    let load = || -> CmdResult<Change> {
        let conn = state.db.lock().map_err(db_err)?;
        store::get(&conn, id)
            .map_err(db_err)?
            .ok_or_else(|| "There is no such change.".to_string())
    };
    let first = load()?;
    let i = first
        .targets
        .iter()
        .position(|t| t.seq == seq)
        .ok_or("That change has no such device.")?;
    let lock = hub.device_lock(&first.targets[i].address).await;
    let _held = lock.lock().await;
    // Read again under the device's lock: the engineer may have rolled it
    // back while this waited.
    let mut change = load()?;
    if change.targets[i].status != TargetStatus::DeviceRollingBack {
        return Ok((change, Reading::NotWaiting));
    }
    let secrets = super::super::vault_secrets(state);
    let hint = rollback_hint(change.targets[i].platform);
    // `sent`: the status read, where it went out before the session failed.
    let not_read = |change: &mut Change, why: &str, sent: Option<&str>| {
        let t = &mut change.targets[i];
        let sent = match sent {
            Some(c) => format!("Only `{c}` was sent, a read."),
            None => "Nothing was sent to the device.".to_string(),
        };
        if when != When::Asked {
            t.read_back_at_ms = None;
        }
        // Read it now leaves the schedule as it was: where a read is still
        // due, it still comes, and the record says so.
        let next = if t.read_back_at_ms.is_some() {
            "Corelens still reads it back by itself when that read is due; Read it now reads the device again sooner and sends nothing else."
        } else {
            "Corelens does not read it again by itself; Read it now reads the device again and sends nothing else."
        };
        t.message = format!("Not read: {why}. {sent} {next} {hint}");
        crate::applog::warn(
            "change",
            &format!(
                "change {id} device {}: not read back after its timer",
                seq + 1
            ),
        );
        record(host, change);
    };
    let Some(project_id) = change.project_id.clone() else {
        not_read(&mut change, "that change belongs to no project", None);
        return Ok((change, Reading::NotRead));
    };
    let mut s = match open_target(
        host,
        &project_id,
        &change.targets[i],
        READ_BACK_USE,
        For {
            change: id,
            step: "read back",
            secrets: &secrets,
        },
    )
    .await
    {
        Ok(s) => s,
        Err(e) => {
            not_read(&mut change, gate(&e, &secrets).trim_end_matches('.'), None);
            return Ok((change, Reading::NotRead));
        }
    };
    let platform = s.platform;
    let mut cli = Cli::new(&mut s.wire);
    let status_command = platform.timer_status_command();
    let status = match status_command {
        Some(c) => cli.run(c).await.ok(),
        None => None,
    };
    let exchanges = cli.take();
    let status_sent = status_command.filter(|_| !exchanges.is_empty());
    let now = read_running_cli(&mut cli, platform).await;
    drop(cli);
    s.wire.close().await;
    let pending = status
        .as_deref()
        .and_then(|o| platform::timer_pending(platform, o));
    // The status as the device printed it, its own times included.
    let said = status_said(platform, status.as_deref(), &secrets);
    change.targets[i]
        .read_back
        .extend(gate_exchanges(exchanges, &secrets));
    let now = match now {
        Ok(n) => n,
        Err(e) => {
            not_read(
                &mut change,
                &format!(
                    "the running configuration could not be read ({}); {said}",
                    gate(&e, &secrets)
                ),
                status_sent,
            );
            return Ok((change, Reading::NotRead));
        }
    };
    let t = &mut change.targets[i];
    let was = as_it_was(hub.before(id, seq).as_deref(), t, &now, &secrets);
    // A configuration back as it was is the answer whatever the status
    // read says: the change is not on the device.
    let reading = match (was, pending) {
        (Some(true), _) => Reading::RolledBackByDevice,
        (_, Some(true)) => Reading::StillPending,
        (Some(false), _) => Reading::StillChanged,
        (None, _) => Reading::Unknown,
    };
    match reading {
        Reading::StillPending => {
            let read_at = now_ms();
            let (deadline, latest) = still_pending_deadline(
                t.confirm_by_ms,
                status
                    .as_deref()
                    .and_then(|o| platform::timer_minutes_left(platform, o)),
                t.timer
                    .as_ref()
                    .map(|x| x.minutes)
                    .unwrap_or(safety::LEGACY_MINUTES),
                read_at,
            );
            t.confirm_by_ms = deadline;
            // The schedule reads once more after a due read finds the timer
            // waiting, and not after that; a read asked for leaves the
            // schedule as it was. That read is after the latest the timer
            // can still run, so the device has had its chance by then.
            match when {
                When::Due => t.read_back_at_ms = Some(latest + READ_BACK_GRACE_MS),
                When::Last => t.read_back_at_ms = None,
                When::Asked => {}
            }
            let next = match when {
                When::Due => "Corelens reads it once more when that timer is due.",
                When::Last => {
                    "Corelens does not read it again by itself; Read it now reads it again."
                }
                When::Asked => "Read it now reads it again.",
            };
            t.message = format!("The device's confirm timer is still pending: {said}. Nothing was sent but these reads. {next}");
        }
        Reading::RolledBackByDevice => {
            t.status = TargetStatus::RolledBack;
            t.timer_settled();
            t.read_back_found = Some(TimerFound::RolledBackByDevice);
            t.message = if pending == Some(true) {
                format!("The running configuration is as it was before the change, though {said}. Nothing was sent but these reads.")
            } else {
                format!("Rolled back by the device: its confirm timer ran out. {said}; the running configuration is as it was before the change.")
            };
        }
        Reading::StillChanged => {
            t.status = TargetStatus::VerifyFailed;
            t.timer_settled();
            t.read_back_found = Some(TimerFound::StillChanged);
            t.message = match pending {
                Some(false) => {
                    let cause = confirmed_by(platform, status.as_deref(), &secrets).unwrap_or_else(|| "something else confirmed it, such as another commit".into());
                    format!("The device's confirm timer is no longer pending, but its running configuration still holds the change: {cause}. {said}. Nothing was sent but these reads. {hint}")
                }
                _ => format!("The device's running configuration still holds the change after its timer, and whether the timer is still pending could not be told: {said}. Nothing was sent but these reads. {hint}"),
            };
        }
        Reading::Unknown => {
            t.status = TargetStatus::VerifyFailed;
            t.timer_settled();
            t.read_back_found = Some(TimerFound::Unknown);
            t.message = format!("Whether the change is still on the device cannot be told from here: what it set is a value Corelens does not keep in its record. {said}. Nothing was sent but these reads; check the device. {hint}");
        }
        Reading::NotRead | Reading::NotWaiting => {}
    }
    crate::applog::info(
        "change",
        &format!(
            "change {id} device {}: read back after its timer: {reading:?}",
            seq + 1
        ),
    );
    record(host, &change);
    // The timer is settled: a keep has nothing left to confirm, and a
    // rollback planned while it ran was planned against what it would do.
    if matches!(
        reading,
        Reading::RolledBackByDevice | Reading::StillChanged | Reading::Unknown
    ) {
        rollback::withdraw_open(
            host,
            id,
            seq,
            None,
            &format!(
                "The device's timer is settled: {}.",
                describe_target(change.targets[i].status)
            ),
        );
    }
    // Still changed after its timer: putting it back is proposed, never done.
    if reading == Reading::StillChanged {
        match rollback::raise(host, rollback::Ask::after_read_back(id, seq, now)) {
            Ok(p) => {
                change.targets[i].message = format!(
                    "{} A rollback is proposed for your approval: change {}.",
                    change.targets[i].message, p.id
                )
            }
            Err(e) => {
                change.targets[i].message = format!(
                    "{} No rollback could be proposed: {}",
                    change.targets[i].message,
                    gate(&e, &secrets)
                )
            }
        }
        record(host, &change);
    }
    Ok((change, reading))
}

/// "Is the device as it was before the change?" Asked of the configuration
/// read for the proposal, secrets and all, while this run of the
/// application still holds it (`held`). After a restart only the record's
/// copy is left, with its secrets taken out: where that copy differs the
/// answer is no; where it agrees the answer is yes only if nothing in the
/// change could hide in a secret, and otherwise it cannot be told (`None`).
pub(super) fn as_it_was(
    held: Option<&str>,
    t: &Target,
    text: &str,
    secrets: &redact::Secrets,
) -> Option<bool> {
    // A record from before the lines were kept through the gate holds them
    // as typed, and says nothing in `touches_secret`.
    let hides = t.snapshot == redact::WITHHELD
        || t.touches_secret
        || !t.secret_slots.is_empty()
        || t.commands.iter().any(|c| c.contains(redact::MARK))
        || gate_lines(&t.commands, secrets) != t.commands;
    match held {
        Some(read) => Some(diff::line_diff(read, text).is_empty()),
        None if !diff::line_diff(&t.snapshot, &gate(text, secrets)).is_empty() => Some(false),
        None if hides => None,
        None => Some(true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(mark: &str, text: &str) -> DiffLine {
        DiffLine {
            mark: mark.into(),
            text: text.into(),
        }
    }

    // What a rollback predicts is the inverse of the change's own diff.
    #[test]
    fn a_rollback_predicts_the_inverse_of_the_changes_diff() {
        let before =
            "hostname SW1\ninterface GigabitEthernet1/0/24\n description spare\n shutdown\n";
        let after =
            "hostname SW1\ninterface GigabitEthernet1/0/24\n description LAB-PORT\n shutdown\n";
        let actual = diff::line_diff(before, after);
        let mut predicted = line_keys(&diff::line_diff(after, before));
        let mut inverse = line_keys(&flip(&actual));
        predicted.sort();
        inverse.sort();
        assert_eq!(predicted, inverse);
        assert!(!predicted.is_empty());
        let mut whole = keyed(&path_diff(after, before));
        whole.sort();
        assert_eq!(
            whole, predicted,
            "the configurations compared in their blocks say the same"
        );
    }

    fn path(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|l| l.to_string()).collect()
    }

    #[test]
    fn an_ios_preview_reads_its_marks_under_their_blocks() {
        let preview = "Contextual Config Diffs:\ninterface GigabitEthernet1/0/24\n +description LAB-PORT\n -description spare\n+ip domain name other.example\n+interface Loopback1\n +ip address 192.0.2.1 255.255.255.255\n";
        assert_eq!(
            platform::preview_lines(Platform::CiscoIos, preview),
            [
                (
                    '+',
                    path(&["interface GigabitEthernet1/0/24", "description LAB-PORT"])
                ),
                (
                    '-',
                    path(&["interface GigabitEthernet1/0/24", "description spare"])
                ),
                ('+', path(&["ip domain name other.example"])),
                ('+', path(&["interface Loopback1"])),
                (
                    '+',
                    path(&[
                        "interface Loopback1",
                        "ip address 192.0.2.1 255.255.255.255"
                    ])
                ),
            ]
        );
    }

    // Junos prints each statement under the `[edit …]` line of its
    // hierarchy, and nested blocks inside it; the configuration it is
    // approved against is `display set`. Read without the hierarchy, a
    // statement was never the change's own.
    #[test]
    fn a_junos_compare_reads_each_statement_with_its_hierarchy() {
        let compare = "[edit interfaces ge-0/0/5]\n-   description LAB-PORT;\n+   description spare;\n[edit interfaces]\n+   ge-0/0/6 {\n+       description new;\n+   }\n[edit]\n-  system host-name OLD;\n";
        let lines = platform::preview_lines(Platform::Junos, compare);
        assert_eq!(
            lines,
            [
                ('-', path(&["interfaces ge-0/0/5 description LAB-PORT"])),
                ('+', path(&["interfaces ge-0/0/5 description spare"])),
                ('+', path(&["interfaces ge-0/0/6 description new"])),
                ('-', path(&["system host-name OLD"])),
            ]
        );
        let now = "set system host-name OLD\nset interfaces ge-0/0/5 description LAB-PORT\n";
        let copy = "set system host-name SW1\nset interfaces ge-0/0/5 description spare\nset interfaces ge-0/0/6 description new\n";
        let mut allowed = keyed(&path_diff(now, copy));
        allowed.retain(|(_, k)| !k.starts_with("system host-name SW1"));
        assert!(
            keyed(&lines).iter().all(|k| allowed.contains(k)),
            "{allowed:?}"
        );
    }

    // The same words under two interfaces are two lines.
    #[test]
    fn a_line_is_known_by_its_block() {
        let before = "interface GigabitEthernet1/0/1\n switchport mode trunk\ninterface GigabitEthernet1/0/24\n description spare\n";
        let after = "interface GigabitEthernet1/0/1\n switchport mode trunk\ninterface GigabitEthernet1/0/24\n description spare\n switchport access vlan 30\n";
        let elsewhere = "interface GigabitEthernet1/0/1\n switchport mode trunk\n switchport access vlan 30\ninterface GigabitEthernet1/0/24\n description spare\n switchport access vlan 30\n";
        let own = keyed(&path_diff(after, before));
        assert_eq!(
            own,
            [(
                '-',
                "interface GigabitEthernet1/0/24\nswitchport access vlan 30".to_string()
            )]
        );
        let more = beyond_change(elsewhere, before, after, &redact::Secrets::default());
        assert_eq!(
            more,
            [(
                '-',
                path(&[
                    "interface GigabitEthernet1/0/1",
                    "switchport access vlan 30"
                ])
            )]
        );
        // Shown under its block, and read back the same way.
        let shown = render(&more);
        assert_eq!(
            shown,
            [
                line(" ", "interface GigabitEthernet1/0/1"),
                line("-", " switchport access vlan 30")
            ]
        );
        assert_eq!(line_keys(&shown), keyed(&more));
        assert_eq!(
            said_lines(&shown),
            "`-switchport access vlan 30` under `interface GigabitEthernet1/0/1`"
        );
    }

    #[test]
    fn keys_ignore_indent_junos_set_and_semicolons() {
        assert_eq!(
            path_key(&path(&[" description LAB-PORT"])),
            "description LAB-PORT"
        );
        assert_eq!(
            path_key(&path(&["set interfaces ge-0/0/5 description X"])),
            path_key(&path(&["interfaces ge-0/0/5 description X;"]))
        );
        assert_eq!(
            line_keys(&[
                line(" ", "interface X"),
                line("+", " a"),
                line(" ", "…"),
                line("+", " b")
            ]),
            [('+', "interface X\na".to_string()), ('+', "b".to_string())]
        );
    }
}
