//! Each platform's safety net, as data: what the device keeps before a
//! push, its own confirm timer (range and unit), what confirms a change,
//! what reads the timer, the one way a change is rolled back, how a change
//! persists and is saved, what happens to a refused line, and the plain
//! sentence the approval dialog shows.
//!
//! **The device timer** is sized at proposal and frozen in the device's
//! part of the change, so the dialog shows the number the device is given.
//! It covers what runs after the timer has started: the lines, the read of
//! the running configuration, every planned check at an allowance by its
//! weight (light, heavy, or a probe at its own limit), each device the
//! change reaches (a login of its own and its planned reads), the timer's
//! status read and the confirm; then the time the engineer has to decide on
//! keeping or rolling back a change that is held, and the margin before the
//! device's deadline inside which nothing is confirmed. The sum is clamped
//! to the platform's range. Where even the platform's maximum cannot hold
//! the planned checks, the costliest are left out before approval and the
//! plan names them.
//!
//! **Built from vendor documentation**, as the procedures in
//! [`super::platform`] are: IOS's `configure terminal revert timer` is
//! given in minutes, 1 to 120, and runs only where `archive` has a `path`;
//! Junos's `commit confirmed` in minutes, 1 to 65,535, and any commit
//! confirms it, another administrator's too; EOS's `commit timer` as
//! hours, minutes and seconds, given whole minutes here, 1 to 120, a bound
//! of Corelens's own, since the manual gives the form and not a range, and
//! the session's second commit confirms it, whoever sends it; IOS XR's
//! `commit confirmed` in seconds, 30 to 300, confirmed by `commit` in the
//! session that made it. None has met hardware.
//! ASA has no confirm timer that reverts a change (`reload in` restarts
//! the unit, and is never used).
//!
//! **IOS XR's timer is short.** Five minutes at most does not hold the
//! work, the decision allowance and the margin together, so there the
//! allowance is what is left once the work and the margin are in, and the
//! timer is given in whole minutes, typed as seconds. A change held there
//! cannot be kept anyway: its commit belongs to the session that made it.

use corelens_diagnose::report::counted;
use serde::{Deserialize, Serialize};

use super::platform::{self, Platform};

/// How long before the device's own deadline Corelens stops short of
/// confirming: a confirm that could arrive after the device has begun to
/// roll back is never sent. The same margin is left inside the timer when
/// it is sized.
pub const MARGIN_MS: i64 = 30_000;

/// The time left inside the device's timer for the engineer to decide on
/// keeping or rolling back a change its checks held.
pub const DECISION_ALLOWANCE_MS: i64 = 3 * 60_000;

/// What a planned check is allowed, by its weight.
pub const LIGHT_MS: i64 = 10_000;
pub const HEAVY_MS: i64 = 45_000;
/// A ping or traceroute whose own limit is not known.
pub const PROBE_MS: i64 = 60_000;
/// Each line typed under the timer.
pub const LINE_MS: i64 = 2_000;
/// The confirm itself: on Junos a commit, which can take a while.
pub const CONFIRM_MS: i64 = 60_000;
/// A login to a device: the longest one is given before it is given up.
/// Each device a change reaches is read in a login of its own under the
/// timer.
pub const LOGIN_MS: i64 = 90_000;

/// How long after a device's timer is due Corelens reads it back, so that
/// the device has finished rolling back by then.
pub const READ_BACK_GRACE_MS: i64 = 30_000;

fn read_back_grace() -> i64 {
    READ_BACK_GRACE_MS
}

/// Where a timer's command names the change it is typed for: the change's
/// id takes its place once the change has one.
pub const CHANGE_ID: &str = "<change>";

/// The minutes a change recorded before its timer was sized was given:
/// what a read-back of such a record falls back on.
pub const LEGACY_MINUTES: u32 = 5;

/// A device's own confirm timer, as its platform takes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimerRange {
    /// How it is typed, `<minutes>` standing for the number, or
    /// `<hh:mm:ss>` for it as hours, minutes and seconds.
    pub command: String,
    pub unit: String,
    pub min: u32,
    pub max: u32,
    /// What the device needs configured for it, where it needs anything.
    pub needs: Option<String>,
    /// The longest timer is too short for the full decision allowance: the
    /// time to decide is what the work and the margin leave of it.
    #[serde(default)]
    pub decision_within: bool,
}

/// One platform's safety net.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SafetyNet {
    pub platform: Platform,
    /// What the device keeps before the push.
    pub mechanism: String,
    /// The device's own confirm timer, where the platform has one.
    pub timer: Option<TimerRange>,
    /// What confirms a change waiting on that timer.
    pub confirm: Option<String>,
    /// What reads whether the timer still waits. Read only.
    pub status_read: Option<String>,
    /// The way a change is rolled back once pushed, each its own approval.
    pub rollback: String,
    /// Whether a change outlives a restart without a save.
    pub persistence: String,
    /// The save, a separate approval, where the platform needs one.
    pub save: Option<String>,
    /// What happens when the device refuses a line during the push.
    pub refused_line: String,
    /// What the device does by itself when its timer runs out unconfirmed;
    /// none where the platform has no timer.
    #[serde(default)]
    pub at_expiry: Option<String>,
    /// Whether this platform's procedure has met a device of its kind
    /// ([`Platform::verified_against_hardware`]); the approval dialog says
    /// it was built from documentation while any device's has not.
    #[serde(default)]
    pub verified_against_hardware: bool,
}

/// The row of `platform`.
pub fn net(platform: Platform) -> SafetyNet {
    let s = |t: &str| t.to_string();
    let (mechanism, timer, confirm, rollback, persistence, refused_line) = match platform {
        Platform::CiscoIos => (
            s("a copy of the running configuration on flash, `copy running-config flash:corelens-<id>.cfg`"),
            Some(TimerRange { command: s("configure terminal revert timer <minutes>"), unit: s("minutes"), min: 1, max: 120, needs: Some(s("`archive` with a `path`")), decision_within: false }),
            Some(s("configure confirm")),
            s("one of: `configure revert now` while the timer runs; `configure replace` from the copy on flash, after the preview `show archive config differences`; the reverse of the change's lines"),
            s("running only: lost at a restart unless saved"),
            s("the lines typed before it are taken out by their reverse; the copy is not restored for that"),
        ),
        Platform::CiscoNxOs => (
            s("a checkpoint, `checkpoint corelens-<id>`"),
            None,
            None,
            s("the reverse of the change's lines"),
            s("running only: lost at a restart unless saved"),
            s("the lines typed before it are taken out by their reverse"),
        ),
        Platform::ArubaOsCx => (
            s("a checkpoint, `copy running-config checkpoint corelens-<id>`"),
            None,
            None,
            s("the reverse of the change's lines"),
            s("running only: lost at a restart unless saved"),
            s("the lines typed before it are taken out by their reverse"),
        ),
        Platform::Junos => (
            s("the device's commit history; the candidate is compared (`show | compare`) and checked (`commit check`) before it is committed"),
            Some(TimerRange { command: format!("commit confirmed <minutes> comment \"{}\"", platform::commit_comment(CHANGE_ID)), unit: s("minutes"), min: 1, max: 65_535, needs: None, decision_within: false }),
            Some(platform::confirm_command(CHANGE_ID)),
            s("the configuration before the commit Corelens made, found by its comment in `show system commit` (`rollback <n>`, previewed with `show | compare rollback <n>`, then `commit`), only where no other commit came after it"),
            s("persistent: a commit"),
            s("this session's candidate is discarded (`rollback 0`) and nothing is committed"),
        ),
        Platform::FortiOs => (
            s("a configuration transaction, `execute config-transaction start`: the lines reach the running configuration only at `execute config-transaction commit`"),
            None,
            None,
            s("its counter-change, worked out from the blocks read before and after the push: every setting it altered set back (a secret in the unit's own encrypted form), what it added unset, what it created deleted, what it deleted made again; typed in a transaction of its own. FortiOS's revision restore reboots the unit to a whole saved configuration, an outage, and is never proposed"),
            s("persistent: saved as it is committed (`cfg-save automatic`)"),
            s("the transaction is aborted (`execute config-transaction abort`) and nothing is committed"),
        ),
        Platform::CiscoAsa => (
            s("a copy of the running configuration on disk0, `copy running-config disk0:/corelens-<id>.cfg`; the unit is changed only in single-context mode and never as a failover standby"),
            None,
            None,
            s("the reverse of the change's lines, an access list's entries put back at their place with `access-list … line N`; a line the ASA shows only as `*****` (a pre-shared key, an AAA key, an LDAP password) is never typed and is restored by hand"),
            s("running only: lost at a restart unless saved"),
            s("the lines typed before it are taken out by their reverse, unless one set a value the ASA shows only as `*****`, which is left to be restored by hand"),
        ),
        Platform::PanOs => (
            s("the configuration saved to a named file, `save config to corelens-<id>.xml`, once `show config list admins` shows this login has no pending changes of its own; a commit lock (a configuration lock before PAN-OS 10.0) held while the lines are typed"),
            None,
            None,
            s("under the commit and configuration locks, the saved file loaded (`load config from corelens-<id>.xml`), previewed with `show config diff`, and committed (`commit`: a release takes no partial commit after a load), only while no administrator has pending changes, since loading replaces the whole candidate"),
            s("persistent: a commit of this login's changes only (`commit partial admin <login>`); other administrators' pending changes are not committed"),
            s("only this login's candidate changes are reverted (`revert config partial admin <login>`); other administrators' pending changes stay as they were"),
        ),
        Platform::AristaEos => (
            s("a copy of the running configuration on flash, `copy running-config flash:corelens-<id>.cfg`; the lines are typed into a configuration session of their own, `configure session corelens-<id>`, and its `show session-config diffs` is read before it is committed"),
            Some(TimerRange { command: s("commit timer <hh:mm:ss>"), unit: s("minutes"), min: 1, max: 120, needs: None, decision_within: false }),
            Some(platform::eos::confirm_command(&platform::eos::session(CHANGE_ID))),
            s("one of: `configure session corelens-<id> abort` while the commit timer runs; `configure replace` from the copy on flash once it is settled; each after the preview `diff running-config flash:corelens-<id>.cfg`"),
            s("running only: lost at a restart unless saved"),
            s("the session is aborted (`abort`) and nothing reaches the running configuration"),
        ),
        Platform::CiscoIosXr => (
            s("the newest commit, recorded (`show configuration commit list 1`); nothing is pushed while a configuration inconsistency alarm is raised or another configuration session is open"),
            // XR takes 30 to 300 seconds; whole minutes are given, typed as
            // seconds, so 1 to 5.
            Some(TimerRange { command: s("commit confirmed <seconds>"), unit: s("minutes"), min: platform::XR_CONFIRM_SECONDS.0.div_ceil(60), max: platform::XR_CONFIRM_SECONDS.1 / 60, needs: None, decision_within: true }),
            Some(s("commit")),
            s("`load rollback changes to <id>` and `commit` under `configure exclusive`, `<id>` the change's own commit, previewed with `show configuration rollback changes to <id>`, only where no other commit came after it and only once the change was confirmed"),
            s("persistent: a commit"),
            s("this session's target configuration is discarded (`abort`) and nothing is committed"),
        ),
    };
    SafetyNet {
        platform,
        mechanism,
        timer,
        confirm,
        status_read: platform.timer_status_command().map(str::to_string),
        rollback,
        persistence,
        save: platform.save_command().map(str::to_string),
        refused_line,
        at_expiry: at_expiry(platform),
        verified_against_hardware: platform.verified_against_hardware(),
    }
}

/// The row of `platform` for a device whose running configuration, as read
/// for the proposal, is `running`: on FortiOS the save mode decides whether
/// a commit is saved, and a unit that saves only by hand needs a save of
/// its own.
pub fn net_for(platform: Platform, running: &str) -> SafetyNet {
    let mut row = net(platform);
    if platform == Platform::FortiOs
        && platform::fortios_cfg_save(running) == platform::CfgSave::Manual
    {
        row.persistence = "running only: this unit saves only by hand (`cfg-save manual`), so a committed change is lost at a restart until it is saved".into();
        row.save = platform::save_command_in(platform, running).map(str::to_string);
    }
    row
}

/// [`sentence`] for a device whose running configuration, as read for the
/// proposal, is `running`.
pub fn sentence_for(platform: Platform, timer: Option<&Timer>, running: &str) -> String {
    let said = sentence(platform, timer);
    if platform == Platform::FortiOs
        && platform::fortios_cfg_save(running) == platform::CfgSave::Manual
    {
        return format!("{said} This unit saves only by hand (cfg-save manual): the commit does not save the change, a restart puts back the saved configuration, and saving it is a separate approval (execute cfg save), which Corelens proposes only when asked.");
    }
    said
}

/// What a device of `platform` does by itself when its confirm timer runs
/// out before the change is confirmed.
fn at_expiry(platform: Platform) -> Option<String> {
    match platform {
        Platform::CiscoIos => Some("the device puts back by itself the configuration it archived when the timer started: the change is undone, and so is anything else changed on it since".into()),
        Platform::Junos => Some("the device rolls back by itself to the configuration before the unconfirmed commit and commits that".into()),
        Platform::AristaEos => Some("the device puts back by itself the configuration from before the session's commit: the change is undone, and so is anything else changed on it since".into()),
        Platform::CiscoIosXr => Some("the device puts back by itself the configuration from before the unconfirmed commit; it does so as soon as the session that made the commit ends, which may be before the timer runs out".into()),
        _ => None,
    }
}

/// Whether a device of `platform` whose running configuration is `running`
/// runs a confirm timer under a push: IOS only with `archive` and a `path`.
pub fn has_timer(platform: Platform, running: &str) -> bool {
    match platform {
        Platform::Junos | Platform::AristaEos | Platform::CiscoIosXr => true,
        Platform::CiscoIos => platform::has_archive(running),
        _ => false,
    }
}

/// The device's timer as sized for one change, frozen at proposal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Timer {
    /// What the device is given.
    pub minutes: u32,
    pub unit: String,
    /// As typed.
    pub command: String,
    /// What runs under it, by allowance: the lines, the reads, the checks
    /// and the confirm.
    pub estimate_ms: i64,
    /// The time left to decide on a change its checks held.
    pub decision_ms: i64,
    /// The margin before the deadline inside which nothing is confirmed.
    pub margin_ms: i64,
    /// The platform's range.
    pub min: u32,
    pub max: u32,
    /// The checks left out so that the timer fits, as the plan names them.
    pub dropped: Vec<String>,
    /// How long after the device's deadline Corelens reads it back.
    #[serde(default = "read_back_grace")]
    pub read_back_grace_ms: i64,
}

/// A timer sized for a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sized {
    pub minutes: u32,
    pub estimate_ms: i64,
    /// The time left to decide on a held change.
    pub decision_ms: i64,
    /// The indices of the checks left out, highest first.
    pub dropped: Vec<usize>,
}

/// What runs under the timer besides the checks: the lines, the read of
/// the running configuration, the timer's status read (after the push and
/// before the confirm), the confirm, and `reached_ms` for the devices the
/// change reaches.
fn fixed_ms(lines: usize, reached_ms: i64) -> i64 {
    lines as i64 * LINE_MS + HEAVY_MS + 2 * LIGHT_MS + CONFIRM_MS + reached_ms.max(0)
}

/// The minutes for `lines`, checks allowed `checks` milliseconds each and
/// `reached_ms` for reading the devices the change reaches, within `range`:
/// the estimate, the decision allowance and the margin, rounded up to the
/// minute and clamped. Where the platform's maximum is too short, the
/// costliest checks are left out, the latest of equals first; the devices
/// reached are never left out, and where the maximum is too short without
/// any check, the change does not fit.
pub fn size(
    range: &TimerRange,
    lines: usize,
    checks: &[i64],
    reached_ms: i64,
) -> Result<Sized, String> {
    let fixed = fixed_ms(lines, reached_ms);
    let max_ms = i64::from(range.max) * 60_000;
    let mut kept: Vec<usize> = (0..checks.len()).collect();
    let mut dropped = Vec::new();
    // Where the allowance is what is left, only the work and the margin
    // have to fit.
    let allowance = if range.decision_within {
        0
    } else {
        DECISION_ALLOWANCE_MS
    };
    let total = |kept: &[usize]| {
        fixed + kept.iter().map(|&i| checks[i].max(0)).sum::<i64>() + allowance + MARGIN_MS
    };
    while total(&kept) > max_ms {
        let Some(at) = kept
            .iter()
            .enumerate()
            .max_by_key(|(_, &i)| (checks[i], i))
            .map(|(at, _)| at)
        else {
            return Err(format!(
                "its {}{} would not be carried out and confirmed inside the device's timer even at the platform's longest, {} {}, with no check at all",
                counted(lines, "line", "lines"),
                if reached_ms > 0 { " and the reads of the devices it reaches" } else { "" },
                range.max, range.unit
            ));
        };
        dropped.push(kept.remove(at));
    }
    dropped.sort_unstable_by(|a, b| b.cmp(a));
    let work = total(&kept) - allowance - MARGIN_MS;
    let decision_ms = if range.decision_within {
        DECISION_ALLOWANCE_MS.min(max_ms - work - MARGIN_MS).max(0)
    } else {
        DECISION_ALLOWANCE_MS
    };
    let need = work + decision_ms + MARGIN_MS;
    let minutes = u32::try_from((need + 59_999) / 60_000)
        .unwrap_or(range.max)
        .clamp(range.min, range.max);
    Ok(Sized {
        minutes,
        estimate_ms: work,
        decision_ms,
        dropped,
    })
}

/// A timer for `range`, from what [`size`] found and the checks it left
/// out, by name.
pub fn timer(range: &TimerRange, sized: &Sized, dropped: Vec<String>) -> Timer {
    Timer {
        minutes: sized.minutes,
        unit: range.unit.clone(),
        command: range
            .command
            .replace("<minutes>", &sized.minutes.to_string())
            .replace(
                "<hh:mm:ss>",
                &format!("{:02}:{:02}:00", sized.minutes / 60, sized.minutes % 60),
            )
            .replace("<seconds>", &(sized.minutes * 60).to_string()),
        estimate_ms: sized.estimate_ms,
        decision_ms: sized.decision_ms,
        margin_ms: MARGIN_MS,
        min: range.min,
        max: range.max,
        dropped,
        read_back_grace_ms: READ_BACK_GRACE_MS,
    }
}

/// A timer's length as the dialog says it.
fn minutes_of(minutes: u32) -> String {
    counted(minutes as usize, "minute", "minutes")
}

/// What the dialog says undoes a change on `platform`, before approval,
/// with the timer this change is given where it has one.
pub fn sentence(platform: Platform, timer: Option<&Timer>) -> String {
    let margin = MARGIN_MS / 1000;
    match (platform, timer) {
        (Platform::CiscoIos, Some(t)) => format!(
            "A copy of the running configuration on flash first, and nothing is pushed if it cannot be made. The push runs under the device's revert timer of {}: unless Corelens confirms the change once its checks pass, the device puts the configuration from before the push back by itself when the timer runs out, and Corelens reads it back then. Before confirming, Corelens reads the timer, and it confirms nothing in the last {margin} seconds before the device's deadline. If the device refuses a line, only the lines typed before it are taken out again, by their reverse; the copy is never restored for that. After the push nothing is rolled back unless you approve a rollback, which names one way: configure revert now while the timer runs, configure replace from the copy once the device's preview shows it undoes nothing else, or the reverse lines.",
            minutes_of(t.minutes)
        ),
        (Platform::CiscoIos, None) => "A copy of the running configuration on flash first, and nothing is pushed if it cannot be made. This device has no archive path configured, so it has no revert timer: a change its checks hold stays on it until you approve a rollback. If the device refuses a line, only the lines typed before it are taken out again, by their reverse; the copy is never restored for that. After the push nothing is rolled back unless you approve a rollback, which names one way: configure replace from the copy once the device's preview shows it undoes nothing else, or the reverse lines.".into(),
        (Platform::CiscoNxOs, _) | (Platform::ArubaOsCx, _) => "A checkpoint first, and nothing is pushed if it cannot be made. If the device refuses a line, only the lines typed before it are taken out again, by their reverse. After the push nothing is rolled back unless you approve a rollback by the reverse lines.".into(),
        (Platform::Junos, t) => format!(
            "Commit confirmed with a timer of {}: unless Corelens confirms the change once its checks pass, the device rolls back by itself when the timer runs out, and Corelens reads it back then. Any commit on the device confirms it, another administrator's too, and the read-back says whose commit it was. Before confirming, Corelens reads the commit log, and it confirms nothing in the last {margin} seconds before the device's deadline. If a line is refused, this session's candidate is discarded (rollback 0) and nothing is committed. Rolling back sooner, or keeping a change whose checks failed, is a proposal you approve.",
            minutes_of(t.map(|t| t.minutes).unwrap_or(LEGACY_MINUTES))
        ),
        (Platform::FortiOs, _) => "A configuration transaction: the lines are typed into a workspace of this session's own and reach the running configuration only when the transaction is committed. If the device refuses a line, or the commit, the transaction is aborted and nothing is committed. Once committed, nothing is rolled back unless you approve a rollback, which is the change's counter-change: worked out from the blocks read before and after the push, typed in a transaction of its own. FortiOS's revision restore reboots the unit to a whole saved configuration, an outage, so it is never proposed.".into(),
        (Platform::PanOs, _) => "The configuration saved to a named file first, and nothing is pushed if it cannot be, or if this login already has pending changes of its own. A commit lock (a configuration lock before PAN-OS 10.0) keeps other administrators from committing while the lines are typed, and only this login's changes are committed: other administrators' pending changes are neither committed nor discarded. If the device refuses a line, only this login's candidate changes are reverted. After the push nothing is rolled back unless you approve a rollback, which loads the saved file, reads the device's own comparison, and commits it for this login only if that shows nothing beyond this change; it is not done while any administrator has pending changes, since loading replaces the whole candidate.".into(),
        (Platform::AristaEos, t) => format!(
            "A copy of the running configuration on flash first, and nothing is pushed if it cannot be made. The lines are typed into a configuration session of the change's own, opened only while no other session is left open or waits on its timer; the device's diff of the session is read, and the session is aborted with nothing committed if it shows more than the lines. It is committed under the device's commit timer of {}: unless Corelens commits the session a second time once its checks pass, the device puts the configuration from before the commit back by itself when the timer runs out, and Corelens reads it back then. A second commit of the session by anyone confirms it. Before confirming, Corelens reads the sessions, and it confirms nothing in the last {margin} seconds before the device's deadline. If the device refuses a line, the session is aborted and nothing reaches the running configuration. After the push nothing is rolled back unless you approve a rollback, which names one way: the abort of the change's session while the timer runs, or configure replace from the copy once it is settled, each only once the device's diff shows it undoes nothing else.",
            minutes_of(t.map(|t| t.minutes).unwrap_or(LEGACY_MINUTES))
        ),
        (Platform::CiscoIosXr, t) => {
            let minutes = t.map(|t| t.minutes).unwrap_or(1);
            let decide = t.map(|t| t.decision_ms / 1000).unwrap_or(0);
            format!(
                "The newest commit is recorded first, and nothing is pushed while a configuration inconsistency alarm is raised or another configuration session is open. The lines are typed under configure exclusive and committed with commit confirmed {} ({}; IOS XR takes 30 to 300 seconds). Corelens stays in that session while it reads its checks and confirms with commit there once they pass, never in the last {margin} seconds before the device's deadline; this leaves {decide} seconds of the timer beyond the work. Unconfirmed, the device puts back the configuration from before the commit by itself when that session ends or, at the latest, when the timer runs out, and Corelens reads it back then; a change its checks hold cannot be kept, since its commit belongs to that session. If a line is refused, the session's target configuration is discarded (abort) and nothing is committed. Once confirmed, nothing is rolled back unless you approve a rollback, which loads the rollback changes to the change's own commit under configure exclusive and commits them, after the device's preview of it, and only where no other commit came after it. A commit persists: there is no save.",
                minutes * 60,
                minutes_of(minutes)
            )
        }
        (Platform::CiscoAsa, _) => "A copy of the running configuration on disk0 first, and nothing is pushed if it cannot be made. The ASA has no confirm timer: a change its checks hold stays on it until you approve a rollback, and Corelens never uses reload in as one. If the device refuses a line, only the lines typed before it are taken out again, by their reverse. After the push nothing is rolled back unless you approve a rollback by the reverse lines, which put an access list's entries back in their order; a key or password the ASA shows only as ***** is never typed back, so a change to one is restored by hand.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ios() -> TimerRange {
        net(Platform::CiscoIos).timer.unwrap()
    }

    #[test]
    fn every_platform_has_a_row_and_only_ios_junos_and_ios_xr_a_timer() {
        for p in Platform::ALL {
            let row = net(p);
            assert_eq!(row.platform, p);
            assert!(
                !row.mechanism.is_empty()
                    && !row.rollback.is_empty()
                    && !row.refused_line.is_empty()
                    && !row.persistence.is_empty(),
                "{p:?}"
            );
            assert_eq!(
                row.timer.is_some(),
                matches!(
                    p,
                    Platform::CiscoIos
                        | Platform::Junos
                        | Platform::AristaEos
                        | Platform::CiscoIosXr
                ),
                "{p:?}"
            );
            // A timer has a confirm and a read of its status.
            assert_eq!(
                row.timer.is_some(),
                row.confirm.is_some() && row.status_read.is_some(),
                "{p:?}"
            );
            assert_eq!(row.save.as_deref(), p.save_command(), "{p:?}");
            assert!(!sentence(p, None).is_empty());
            // What happens when the timer runs out is said exactly where
            // there is a timer to run out.
            assert_eq!(row.at_expiry.is_some(), row.timer.is_some(), "{p:?}");
        }
        assert_eq!(
            (ios().min, ios().max, ios().unit.as_str()),
            (1, 120, "minutes")
        );
        let junos = net(Platform::Junos).timer.unwrap();
        assert_eq!((junos.min, junos.max), (1, 65_535));
    }

    // IOS XR takes 30 to 300 seconds: the work and the margin come first,
    // the time to decide is what they leave, and the minutes are typed as
    // seconds.
    #[test]
    fn ios_xr_s_short_timer_holds_the_work_and_gives_what_is_left_to_decide() {
        let range = net(Platform::CiscoIosXr).timer.unwrap();
        assert_eq!((range.min, range.max, range.decision_within), (1, 5, true));
        let sized = size(&range, 2, &[LIGHT_MS, LIGHT_MS], 0).unwrap();
        assert_eq!(sized.minutes, 5);
        assert!(
            sized.decision_ms > 0 && sized.decision_ms < DECISION_ALLOWANCE_MS,
            "{sized:?}"
        );
        assert!(
            sized.estimate_ms + sized.decision_ms + MARGIN_MS <= 5 * 60_000,
            "{sized:?}"
        );
        let t = timer(&range, &sized, Vec::new());
        assert_eq!(t.command, "commit confirmed 300");
        assert_eq!(t.decision_ms, sized.decision_ms);
        // Checks that do not fit are left out before approval, the
        // costliest first, and the decision allowance never makes room.
        let crowded = size(&range, 1, &[LIGHT_MS, PROBE_MS * 3, HEAVY_MS], 0).unwrap();
        assert_eq!(crowded.dropped, [1], "{crowded:?}");
        assert!(crowded.minutes <= 5);
        // The other platforms keep the whole allowance.
        assert_eq!(
            size(&ios(), 1, &[], 0).unwrap().decision_ms,
            DECISION_ALLOWANCE_MS
        );
        let said = sentence(Platform::CiscoIosXr, Some(&t));
        assert!(
            said.contains("commit confirmed 300")
                && said.contains("cannot be kept")
                && said.contains("inconsistency alarm"),
            "{said}"
        );
    }

    #[test]
    fn a_fortios_unit_that_saves_only_by_hand_is_told_to_need_a_save_of_its_own() {
        let manual = "config system global\n    set cfg-save manual\nend\n";
        let row = net_for(Platform::FortiOs, manual);
        assert_eq!(row.save.as_deref(), Some("execute cfg save"));
        assert!(
            row.persistence.contains("cfg-save manual"),
            "{}",
            row.persistence
        );
        assert!(sentence_for(Platform::FortiOs, None, manual).contains("separate approval"));
        assert_eq!(net_for(Platform::FortiOs, ""), net(Platform::FortiOs));
        assert_eq!(
            sentence_for(Platform::FortiOs, None, ""),
            sentence(Platform::FortiOs, None)
        );
        assert!(sentence(Platform::FortiOs, None).contains("never proposed"));
        let panos = sentence(Platform::PanOs, None);
        assert!(
            panos.contains("only this login's changes are committed")
                && panos.contains("only this login's candidate changes are reverted"),
            "{panos}"
        );
    }

    #[test]
    fn a_timer_of_one_minute_is_said_in_the_singular_and_any_other_in_the_plural() {
        for platform in [
            Platform::CiscoIos,
            Platform::Junos,
            Platform::AristaEos,
            Platform::CiscoIosXr,
        ] {
            let range = net(platform).timer.unwrap();
            for (minutes, said) in [(1, " 1 minute"), (4, " 4 minutes")] {
                let sized = Sized {
                    minutes,
                    estimate_ms: 0,
                    decision_ms: 0,
                    dropped: Vec::new(),
                };
                let text = sentence(platform, Some(&timer(&range, &sized, Vec::new())));
                let at = [":", ";"].iter().any(|end| {
                    text.contains(&format!("{said}{end}"))
                        || text.contains(&format!("({}{end}", said.trim_start()))
                });
                assert!(at, "{platform:?}: {text}");
            }
        }
    }

    #[test]
    fn the_junos_sentence_says_another_administrators_commit_confirms_the_change() {
        let sized = size(&net(Platform::Junos).timer.unwrap(), 1, &[LIGHT_MS], 0).unwrap();
        let t = timer(&net(Platform::Junos).timer.unwrap(), &sized, Vec::new());
        let said = sentence(Platform::Junos, Some(&t));
        assert!(said.contains("another administrator's too"), "{said}");
        assert!(
            said.contains(&format!("a timer of {} minutes:", t.minutes)),
            "{said}"
        );
        assert_eq!(
            t.command,
            format!(
                "commit confirmed {} comment \"corelens <change>\"",
                t.minutes
            )
        );
        assert_eq!(t.read_back_grace_ms, READ_BACK_GRACE_MS);
    }

    #[test]
    fn the_eos_timer_is_typed_as_hours_minutes_and_seconds_and_its_sentence_says_how_it_ends() {
        let range = net(Platform::AristaEos).timer.unwrap();
        let sized = size(&range, 1, &[LIGHT_MS], 0).unwrap();
        let t = timer(&range, &sized, Vec::new());
        assert_eq!(t.command, platform::eos::commit_timer(t.minutes));
        let long = timer(
            &range,
            &Sized {
                minutes: 75,
                estimate_ms: 0,
                decision_ms: 0,
                dropped: Vec::new(),
            },
            Vec::new(),
        );
        assert_eq!(long.command, "commit timer 01:15:00");
        let said = sentence(Platform::AristaEos, Some(&t));
        assert!(
            said.contains(&format!("timer of {} minutes:", t.minutes)) && said.contains("aborted"),
            "{said}"
        );
        assert_eq!(
            net(Platform::AristaEos).confirm.as_deref(),
            Some("configure session corelens-<change> commit")
        );
    }

    #[test]
    fn a_timer_kept_before_the_read_back_was_given_reads_back_after_the_grace() {
        let kept = serde_json::json!({ "minutes": 9, "unit": "minutes", "command": "commit confirmed 9", "estimateMs": 1, "decisionMs": 1, "marginMs": 1, "min": 1, "max": 10, "dropped": [] });
        let t: Timer = serde_json::from_value(kept).unwrap();
        assert_eq!(t.read_back_grace_ms, READ_BACK_GRACE_MS);
        let row = serde_json::to_value(net(Platform::CiscoNxOs)).unwrap();
        let mut old = row.clone();
        old.as_object_mut().unwrap().remove("atExpiry");
        assert_eq!(
            serde_json::from_value::<SafetyNet>(old).unwrap(),
            net(Platform::CiscoNxOs)
        );
        assert!(row.get("atExpiry").is_some_and(|v| v.is_null()));
    }

    #[test]
    fn the_timer_covers_the_checks_the_decision_and_the_margin() {
        let checks = [LIGHT_MS, LIGHT_MS, HEAVY_MS, PROBE_MS];
        let sized = size(&ios(), 2, &checks, 0).unwrap();
        let need = 2 * LINE_MS + HEAVY_MS + 2 * LIGHT_MS + CONFIRM_MS + checks.iter().sum::<i64>();
        assert_eq!(sized.estimate_ms, need);
        assert_eq!(
            i64::from(sized.minutes),
            (need + DECISION_ALLOWANCE_MS + MARGIN_MS + 59_999) / 60_000
        );
        assert!(sized.dropped.is_empty());
        // More checks, a longer timer.
        assert!(size(&ios(), 2, &[HEAVY_MS; 20], 0).unwrap().minutes > sized.minutes);
    }

    #[test]
    fn the_timer_is_never_below_the_platforms_minimum_nor_above_its_maximum() {
        let short = TimerRange { min: 15, ..ios() };
        assert_eq!(size(&short, 1, &[], 0).unwrap().minutes, 15);
        let sized = size(&ios(), 1, &[HEAVY_MS; 200], 0).unwrap();
        assert!(
            sized.minutes <= 120 && !sized.dropped.is_empty(),
            "{sized:?}"
        );
    }

    #[test]
    fn checks_that_do_not_fit_are_left_out_costliest_first() {
        // A platform of seven minutes at most: three and a half left for
        // the work and the checks once the decision and the margin are
        // taken out.
        let tight = TimerRange { max: 7, ..ios() };
        let checks = [LIGHT_MS, PROBE_MS * 3, LIGHT_MS, HEAVY_MS * 2, LIGHT_MS];
        let sized = size(&tight, 1, &checks, 0).unwrap();
        assert_eq!(sized.dropped, [3, 1], "the probe, then the heavy one");
        assert!(sized.minutes <= 7);
        // Too long with no check at all: it does not fit.
        let why = size(&TimerRange { max: 4, ..ios() }, 200, &[], 0).unwrap_err();
        assert!(
            why.contains("4 minutes") && why.contains("no check at all"),
            "{why}"
        );
    }

    #[test]
    fn the_devices_a_change_reaches_lengthen_the_timer_and_are_never_left_out() {
        let checks = [LIGHT_MS, HEAVY_MS];
        let alone = size(&ios(), 2, &checks, 0).unwrap();
        let reached = 2 * (LOGIN_MS + 3 * LIGHT_MS);
        let with = size(&ios(), 2, &checks, reached).unwrap();
        assert_eq!(with.estimate_ms, alone.estimate_ms + reached);
        assert!(with.minutes > alone.minutes, "{with:?} against {alone:?}");
        // Where the reads of the devices reached do not fit, the checks go
        // first, and then the change does not fit at all.
        let tight = TimerRange { max: 10, ..ios() };
        let squeezed = size(&tight, 1, &[LIGHT_MS, HEAVY_MS * 2], 2 * LOGIN_MS).unwrap();
        assert_eq!(
            squeezed.dropped,
            [1],
            "a check is left out, not a device reached"
        );
        let why = size(&tight, 1, &[], 4 * LOGIN_MS).unwrap_err();
        assert!(
            why.contains("the reads of the devices it reaches")
                && why.contains("10 minutes")
                && why.contains("no check at all"),
            "{why}"
        );
    }
}
