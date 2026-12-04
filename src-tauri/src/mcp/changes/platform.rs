//! How each platform takes a change, and gives it back.
//!
//! One procedure per platform, the same five steps:
//!
//! | Platform | Before the push | Push | A line refused | After verification | Rollback, one of, each its own approval | Save |
//! | --- | --- | --- | --- | --- | --- | --- |
//! | IOS / IOS-XE | `copy running-config flash:corelens-<id>.cfg`; with `archive` configured, `configure terminal revert timer <minutes>` too | `configure terminal` … `end` | the reverse of the lines typed | `configure confirm` (revert timer only) | `configure revert now` while the timer runs; `configure replace flash:… force`, after the preview `show archive config differences flash:… system:running-config`; the reverse lines | `write memory` |
//! | NX-OS | `checkpoint corelens-<id>` | `configure terminal` … `end` | the reverse of the lines typed | — | the reverse lines | `copy running-config startup-config` |
//! | AOS-CX | `copy running-config checkpoint corelens-<id>` | `configure terminal` … `end` | the reverse of the lines typed | — | the reverse lines | `write memory` |
//! | Junos | — | `configure exclusive`, the lines, `show \| compare`, `commit check`, `commit confirmed <minutes> comment "corelens <id>"` | `rollback 0` (this session's candidate) | `commit comment "corelens <id> confirm"` (confirms) | `rollback <n>`, the entry before the change's own commit in `show system commit`, only where no other commit came after it; its preview `show \| compare rollback <n>`, `commit`; unconfirmed, the device rolls back by itself when its timer runs out | already persistent |
//! | FortiOS | — | `execute config-transaction start`, the lines, `execute config-transaction commit` | `execute config-transaction abort` | — | none once committed | already persistent |
//! | PAN-OS | `save config to corelens-<id>.xml` | `configure`, the lines, `commit` | `revert config` | — | none yet | already persistent |
//! | IOS XR | the newest commit recorded (`show configuration commit list 1`); refused while a configuration inconsistency alarm is raised (`show configuration history alarm`) and while another configuration session is open (`show configuration sessions`) | `configure exclusive`, the newest commit read again, the lines, `show commit changes diff`, `commit confirmed <seconds>`; the session stays in configuration mode, its reads sent with `do` | `abort` (this session's target configuration; nothing was committed) | `commit`, in the same session, then `end` | `rollback configuration to <id>`, `<id>` the change's own commit, the oldest after the one recorded, only where no other commit came after it; its preview `show configuration rollback changes to <id>`; unconfirmed, the device reverts by itself when its timer runs out or the session that committed it ends | already persistent |
//!
//! **Built from vendor documentation**, as the dialect readers were: every
//! procedure has been run against Corelens's own simulator
//! ([`crate::mcp::fake_device`]) and none yet against hardware, and the
//! approval dialog says so. A rollback is never part of a change: it is a
//! proposal of its own ([`super::rollback`]) that names one of these
//! mechanisms, and when that one fails nothing else is tried. A copy the
//! device restores whole is restored only after the device's own preview
//! of what it would undo has been read: the checkpoints of NX-OS and
//! AOS-CX and PAN-OS's saved file are still made before a push, and are
//! not offered for a rollback until their previews have been checked
//! against the vendors' references. Where a platform keeps a copy before
//! the push and the copy cannot be made, nothing is pushed, and nothing on
//! the device is deleted to make room for it. The minutes a confirm timer
//! is given are sized at proposal ([`super::safety`]) and typed as frozen
//! there; each platform's safety net, as the dialog states it, is a row of
//! that table.

use corelens_discover::dialect::Family;
use super::wire::Wire;

/// What the comment on the Junos commit a change makes begins with.
pub const COMMIT_COMMENT: &str = "corelens";

/// The comment on the Junos `commit confirmed` change `id` makes: what
/// tells its commit from another change's, from this copy of Corelens or
/// any other, in the commit log.
pub fn commit_comment(id: &str) -> String {
    format!("{COMMIT_COMMENT} {id}")
}

/// The comment on the Junos commit that confirms change `id`'s `commit
/// confirmed`. A device that logs a confirm changing nothing as an entry of
/// its own logs it after the change's commit, and this comment is what
/// tells that entry from another administrator's commit.
pub fn confirm_comment(id: &str) -> String {
    format!("{COMMIT_COMMENT} {id} confirm")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Platform {
    CiscoIos,
    CiscoNxOs,
    ArubaOsCx,
    Junos,
    FortiOs,
    PanOs,
    /// IOS XR: read by discovery as IOS (its family is `CiscoIos`), and
    /// driven with a procedure of its own only where its version text
    /// names it ([`identify`]).
    CiscoIosXr,
}

impl Platform {
    /// Every platform with a change procedure, in the order they are named.
    pub const ALL: [Platform; 7] = [Platform::CiscoIos, Platform::CiscoNxOs, Platform::ArubaOsCx, Platform::Junos, Platform::FortiOs, Platform::PanOs, Platform::CiscoIosXr];

    /// The platforms a change can be made on, as a sentence lists them.
    pub fn supported() -> String {
        Platform::ALL.iter().map(|p| p.name()).collect::<Vec<_>>().join(", ")
    }

    /// The procedure a family would take, before its version text has been
    /// checked: private, because a family alone is a guess (the crawl's IOS
    /// takes in IOS XR), and only [`identify`] may turn one into a platform.
    fn from_family(f: Family) -> Option<Platform> {
        Some(match f {
            Family::CiscoIos => Platform::CiscoIos,
            Family::CiscoNxOs => Platform::CiscoNxOs,
            Family::ArubaOsCx => Platform::ArubaOsCx,
            Family::Junos => Platform::Junos,
            Family::FortiOs => Platform::FortiOs,
            Family::PanOs => Platform::PanOs,
            _ => return None,
        })
    }

    /// The family the crawl reads this platform's version text as.
    pub fn family(self) -> Family {
        match self {
            Platform::CiscoIos => Family::CiscoIos,
            Platform::CiscoNxOs => Family::CiscoNxOs,
            Platform::ArubaOsCx => Family::ArubaOsCx,
            Platform::Junos => Family::Junos,
            Platform::FortiOs => Family::FortiOs,
            Platform::PanOs => Family::PanOs,
            // Discovery reads XR as IOS, and so does the read list a verify
            // command is held to: `show …` alone.
            Platform::CiscoIosXr => Family::CiscoIos,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Platform::CiscoIos => "Cisco IOS / IOS-XE",
            Platform::CiscoNxOs => "Cisco NX-OS",
            Platform::ArubaOsCx => "Aruba AOS-CX",
            Platform::Junos => "Junos",
            Platform::FortiOs => "FortiOS",
            Platform::PanOs => "PAN-OS",
            Platform::CiscoIosXr => "Cisco IOS XR",
        }
    }

    /// An indented, `no`-negated configuration, which [`super::diff`] reads.
    pub fn cisco_like(self) -> bool {
        matches!(self, Platform::CiscoIos | Platform::CiscoNxOs | Platform::ArubaOsCx)
    }

    /// The command that prints the running configuration as text.
    pub fn running_command(self) -> &'static str {
        match self {
            Platform::CiscoIos | Platform::CiscoNxOs | Platform::ArubaOsCx | Platform::CiscoIosXr => "show running-config",
            Platform::Junos => "show configuration | display set",
            Platform::FortiOs => "show",
            Platform::PanOs => "show config running",
        }
    }

    /// What saving the running configuration is, or `None` when every
    /// change is already persistent (a commit).
    pub fn save_command(self) -> Option<&'static str> {
        match self {
            Platform::CiscoIos | Platform::ArubaOsCx => Some("write memory"),
            Platform::CiscoNxOs => Some("copy running-config startup-config"),
            Platform::Junos | Platform::FortiOs | Platform::PanOs | Platform::CiscoIosXr => None,
        }
    }

    /// What reads whether a confirm timer is still waiting, on the
    /// platforms that run one. Read only. IOS XR's commit list says which
    /// commit is the newest, which is all that tells a trial commit's from
    /// another: the reference documents no read of a trial's own state.
    pub fn timer_status_command(self) -> Option<&'static str> {
        match self {
            Platform::Junos => Some("show system commit"),
            Platform::CiscoIos => Some("show archive config rollback timer"),
            Platform::CiscoIosXr => Some(XR_NEWEST),
            _ => None,
        }
    }

    /// Lines the procedure types itself, which a proposal must not.
    pub fn framing(self, line: &str) -> bool {
        let l = line.trim().to_ascii_lowercase();
        match self {
            Platform::CiscoIos | Platform::CiscoNxOs | Platform::ArubaOsCx => ["configure terminal", "conf t", "config t", "configure"].contains(&l.as_str()) || l == "end",
            Platform::Junos => l.starts_with("configure") || l.starts_with("commit") || l == "exit" || l == "quit",
            Platform::FortiOs => l.starts_with("execute config-transaction"),
            Platform::PanOs => l == "configure" || l.starts_with("commit") || l == "exit",
            Platform::CiscoIosXr => l.starts_with("configure") || ["conf t", "config t", "end", "exit", "abort", "root"].contains(&l.as_str()) || l.starts_with("commit") || l.starts_with("do "),
        }
    }
}

/// What reads IOS XR's commit list, newest first.
pub const XR_LIST: &str = "show configuration commit list";
/// What reads IOS XR's newest commit.
pub const XR_NEWEST: &str = "show configuration commit list 1";
/// What reads IOS XR's configuration inconsistency alarms, raised and
/// cleared.
pub const XR_ALARMS: &str = "show configuration history alarm";
/// What lists IOS XR's open configuration sessions.
pub const XR_SESSIONS: &str = "show configuration sessions";
/// The shortest and longest `commit confirmed` IOS XR takes, in seconds,
/// as its command reference gives them.
pub const XR_CONFIRM_SECONDS: (u32, u32) = (30, 300);

/// The platform whose procedure drives a device, from the family its
/// version text was read as and that text itself, or what was seen
/// instead. The crawl reads anything that mentions "cisco" or "ios" as IOS,
/// which is the closest guess for reading it; a change is driven only on a
/// text that names IOS or IOS XE in as many words, so IOS XR, a
/// small-business switch or a `BIOS` line is refused rather than sent
/// IOS's procedure. The other families are read from looser signs too (a
/// FortiOS refusal, "nexus", "juniper", a model and a software version),
/// and each is driven only where the text names the platform as well.
pub fn identify(family: Family, version: &str) -> Result<Platform, String> {
    let v = version.to_ascii_lowercase();
    let no_procedure = |what: &str| format!("its version text names {what}, which Corelens has no change procedure for");
    let unnamed = |what: &str| format!("its version text looks like {what} without naming it, and a change is made only on a platform the version names");
    match family {
        Family::CiscoIos if corelens_discover::dialect::names_ios(version) => Ok(Platform::CiscoIos),
        // `show version` on IOS XR begins `Cisco IOS XR Software, Version …`.
        Family::CiscoIos if v.contains("cisco ios xr software") => Ok(Platform::CiscoIosXr),
        Family::CiscoIos if v.contains("ios xr") || v.contains("ios-xr") || v.contains("iosxr") => Err(unnamed("Cisco IOS XR")),
        Family::CiscoIos if small_business(&v) => Err(no_procedure("a Cisco small-business switch")),
        Family::CiscoIos | Family::Generic => Err("it was not recognised from its version text, and a change is made only on a platform the version names".into()),
        Family::CiscoAsa if v.contains("threat defense") => Err("its version text names Cisco Secure Firewall Threat Defense, which is changed from its management center, not from its command line".into()),
        Family::CiscoNxOs if !(v.contains("nx-os") || v.contains("nexus operating system")) => Err(unnamed("Cisco NX-OS")),
        Family::Junos if !v.contains("junos") => Err(unnamed("Junos")),
        // FortiOS answers `show version` with a refusal, which is all the
        // crawl needs; `get system status` names the FortiGate.
        Family::FortiOs if !names_fortigate(&v) && v.contains("fortiswitch") => Err(no_procedure("a FortiSwitch")),
        Family::FortiOs if !names_fortigate(&v) => Err(unnamed("FortiOS")),
        Family::PanOs if !names_pan_os(&v) => Err(unnamed("PAN-OS")),
        f => Platform::from_family(f).ok_or_else(|| {
            let name = corelens_discover::dialect::all().find(|d| d.family() == f).map(|d| d.name()).unwrap_or("another platform");
            no_procedure(name)
        }),
    }
}

/// Whether a FortiOS text (lower case) names a FortiGate: `get system
/// status` begins `Version: FortiGate-60F v7.2.5,…`. A FortiSwitch, a
/// FortiManager or a FortiAnalyzer answers a refusal much as FortiOS does.
pub fn names_fortigate(lower: &str) -> bool {
    lower.contains("fortigate") || lower.contains("fortios")
}

/// Whether a PAN-OS text (lower case) names a Palo Alto firewall: `show
/// system info` gives its `model: PA-…`, which Panorama's does not.
fn names_pan_os(lower: &str) -> bool {
    lower.contains("pan-os") || lower.contains("palo alto networks") || lower.lines().any(|l| l.trim().strip_prefix("model:").is_some_and(|m| m.trim_start().starts_with("pa-")))
}

/// A Cisco small-business switch (SF, SG, SX or CBS series), whose
/// command line only resembles IOS.
fn small_business(lower: &str) -> bool {
    lower.contains("small business")
        || lower.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| {
            let series = |prefix: &str| w.strip_prefix(prefix).is_some_and(|rest| rest.len() >= 3 && rest.bytes().take(3).all(|b| b.is_ascii_digit()));
            w == "cbs" || series("cbs") || series("sg") || series("sf") || series("sx")
        })
}

/// Whether a device said no: the refusals every reader already knows,
/// and the `error:` / `commit failed` of the commit-based platforms.
pub fn refused(output: &str) -> Option<String> {
    // What a device says beside a line it has taken is left out before the
    // refusals are looked for: both begin with `%`.
    let heard: Vec<&str> = output.lines().filter(|l| !notice(l)).collect();
    if let Some(r) = corelens_discover::cli::command_was_rejected(&heard.join("\n")) {
        return Some(r);
    }
    heard
        .into_iter()
        .map(str::trim)
        .find(|l| {
            let l = l.to_ascii_lowercase();
            // IOS, with no sign in front: "Command rejected: Gi1/0/5 is a dynamic port."
            l.starts_with("command rejected")
                || l.starts_with("error:") || l.contains("commit failed") || l.contains("configuration check-out failed") || l.starts_with("validation error") || l.contains("command fail")
        })
        .map(str::to_string)
}

/// What a [`Platform::timer_status_command`] answer says: `Some(true)`
/// while a confirm timer is still waiting, `Some(false)` when none is, and
/// `None` when the answer says neither.
pub fn timer_pending(platform: Platform, output: &str) -> Option<bool> {
    let lower = output.to_ascii_lowercase();
    match platform {
        // `0   2026-12-03 14:30:00 UTC by reader via cli commit confirmed, rollback in 5mins`
        // An entry made with `commit confirmed` keeps that note after it
        // has been confirmed or rolled back, so only the newest entry, 0,
        // says whether a timer is waiting now.
        Platform::Junos => junos_newest_commit(&lower).map(|(entry, _)| entry.contains("commit confirmed") && entry.contains("rollback in")),
        Platform::CiscoIos => {
            if lower.contains("no rollback confirmed change pending") {
                Some(false)
            } else if lower.contains("timer type") || lower.contains("timer value") {
                Some(true)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// When the revert timer waiting on an IOS device was started or last
/// reset, as `show archive config rollback timer` prints it: the line that
/// tells one timer from another started later.
pub fn timer_armed(output: &str) -> Option<String> {
    output.lines().map(str::trim).find(|l| l.to_ascii_lowercase().starts_with("time configured")).map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Whether the confirm timer a [`Platform::timer_status_command`] answer
/// shows waiting is the one change `id`, whose checkpoint this is, started:
/// on Junos the newest commit is the `commit confirmed` that change made,
/// told by its comment; on IOS the timer was started when the one read
/// right after the push was. `None` where the answer, or what was kept of
/// the push, cannot tell.
pub fn timer_is_ours(platform: Platform, checkpoint: &Checkpoint, output: &str, id: &str) -> Option<bool> {
    match (platform, checkpoint) {
        (Platform::Junos, Checkpoint::JunosConfirm { .. }) => junos_newest_is_ours(output, id),
        (Platform::CiscoIos, Checkpoint::Flash { armed: Some(at), .. }) => timer_armed(output).map(|now| &now == at),
        (Platform::CiscoIosXr, cp @ Checkpoint::XrCommit { .. }) => xr_trial_newest(cp, output),
        _ => None,
    }
}

/// The minutes a pending Junos `commit confirmed` has left, where the
/// newest entry of its commit log says.
pub fn timer_minutes_left(output: &str) -> Option<u32> {
    let lower = output.to_ascii_lowercase();
    let (entry, _) = junos_newest_commit(&lower)?;
    let after = entry.split("rollback in").nth(1)?;
    let digits: String = after.trim_start().chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// The newest entry of a Junos `show system commit`, entry 0, and the
/// comment on the line under it, if it has one.
pub fn junos_newest_commit(output: &str) -> Option<(&str, Option<&str>)> {
    let mut lines = output.lines();
    let entry = lines.by_ref().find(|l| {
        let mut words = l.split_whitespace();
        words.next() == Some("0") && l.contains(" by ")
    })?;
    let comment = lines.next().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with(|c: char| c.is_ascii_digit()));
    Some((entry.trim(), comment))
}

/// Every entry of a Junos `show system commit`, newest first: its number,
/// the entry's line and the comment on the line under it, if it has one.
fn junos_commits(output: &str) -> Vec<(u32, &str, Option<&str>)> {
    let lines: Vec<&str> = output.lines().collect();
    let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let Some(n) = l.split_whitespace().next().and_then(|w| w.parse::<u32>().ok()) else { continue };
        if !l.contains(" by ") {
            continue;
        }
        let comment = lines.get(i + 1).map(|c| c.trim()).filter(|c| !c.is_empty() && !c.starts_with(|ch: char| ch.is_ascii_digit()));
        out.push((n, l.trim(), comment));
    }
    out
}

/// Where Junos's commit log puts the configuration from before change
/// `id`'s own commit, as [`junos_before_own_commit`] reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JunosBefore {
    /// `rollback <n>` loads it, and no commit but the change's own confirm
    /// came after the change's commit.
    At(u32),
    /// `rollback <n>` loads it, but `newer`, another commit, came after
    /// the change's: going back to it would undo that commit too.
    Since { at: u32, newer: String },
    /// The change's commit cannot be told in the log, for the reason given.
    Unknown(String),
}

/// Finds change `id`'s own commit in a Junos `show system commit`: the
/// `commit confirmed` entry whose comment names that change, and only one.
/// The entry after it, one older, holds the configuration from before the
/// change, and `rollback` with that entry's number loads it. A commit that
/// came after the change's is allowed only where it is its own confirm:
/// Corelens sent that confirm (`confirmed`, as the change's record keeps
/// it), the entry carries [`confirm_comment`], is a plain commit, and sits
/// right above the change's own, where the confirm Corelens sends lands,
/// since it is sent only while the change's timer is the newest entry. The
/// comment alone is not enough: it is shown to the engineer, and anyone can
/// type it on a commit of their own. Any other commit is named, the newest.
pub fn junos_before_own_commit(output: &str, id: &str, confirmed_by_corelens: bool) -> JunosBefore {
    let entries = junos_commits(output);
    if entries.is_empty() {
        return JunosBefore::Unknown("`show system commit` lists no commit that can be read".into());
    }
    let named = |c: Option<&str>, comment: &str| c.is_some_and(|c| c.trim_matches('"').eq_ignore_ascii_case(comment));
    let confirmed = |e: &str| e.to_ascii_lowercase().contains("commit confirmed");
    let (ours, confirm) = (commit_comment(id), confirm_comment(id));
    let own: Vec<u32> = entries.iter().filter(|(_, e, c)| confirmed(e) && named(*c, &ours)).map(|(n, _, _)| *n).collect();
    let at = match own.as_slice() {
        [one] => *one,
        [] => return JunosBefore::Unknown(format!("`show system commit` lists no `commit confirmed` commented `{ours}`, the commit this change made")),
        _ => return JunosBefore::Unknown(format!("`show system commit` lists more than one `commit confirmed` commented `{ours}`, so which one this change made cannot be told")),
    };
    let own_confirm = |n: u32, e: &str, c: Option<&str>| confirmed_by_corelens && n + 1 == at && !confirmed(e) && named(c, &confirm);
    let newer = entries.iter().filter(|(n, e, c)| *n < at && !own_confirm(*n, e, *c)).min_by_key(|(n, _, _)| *n);
    match newer {
        None => JunosBefore::At(at + 1),
        Some((_, e, c)) => {
            let mut newer = e.split_whitespace().collect::<Vec<_>>().join(" ");
            if let Some(c) = c {
                newer.push_str(&format!(" ({c})"));
            }
            JunosBefore::Since { at: at + 1, newer }
        }
    }
}

/// Whether the newest Junos commit is the `commit confirmed` change `id`
/// made: its comment names that change. One
/// with the comment of another change, or the bare comment every change
/// once carried, is not. `None` where the log says nothing that can be
/// told.
pub fn junos_newest_is_ours(output: &str, id: &str) -> Option<bool> {
    let lower = output.to_ascii_lowercase();
    let (entry, comment) = junos_newest_commit(&lower)?;
    let ours = commit_comment(id).to_ascii_lowercase();
    Some(entry.contains("commit confirmed") && comment.map(|c| c.trim_matches('"')) == Some(ours.as_str()))
}

/// Whether a confirm timer waits on the device now, read in the session
/// about to start one: on Junos from inside `configure exclusive`, where no
/// other session can commit until this one leaves, and on IOS right before
/// the line that starts the revert timer. A commit or a timer started now
/// would keep what waits, which nobody approved here, so its sentence is
/// given back and nothing more is sent.
async fn waiting_now(cli: &mut Cli<'_, '_>, platform: Platform) -> Result<(), String> {
    let Some(command) = platform.timer_status_command() else { return Ok(()) };
    let sent = if platform == Platform::Junos { format!("run {command}") } else { command.to_string() };
    let out = cli.run(&sent).await?;
    if timer_pending(platform, &out) == Some(true) {
        return Err(format!("{WAITING_ELSEWHERE}: `{command}` shows a change waiting on the device's confirm timer that this change did not start"));
    }
    Ok(())
}

/// How a push stopped by a timer waiting elsewhere begins its reason.
pub const WAITING_ELSEWHERE: &str = "a confirm timer started elsewhere";

/// A line a Cisco-style device prints beside a configuration line it has
/// taken: a warning, what it did on the way (`% Access VLAN does not exist.
/// Creating vlan 30`), or a log message that arrived meanwhile. Only the
/// wordings known to be these: anything else that begins with `%` is still
/// a refusal, and a line the device took and did nothing with is caught
/// afterwards by reading the configuration.
fn notice(line: &str) -> bool {
    let t = line.trim();
    if !t.starts_with('%') {
        return false;
    }
    let l = t.to_ascii_lowercase();
    // `%LINK-3-UPDOWN: …`: a log message, whatever it says.
    let logged = t[1..].split_once(':').is_some_and(|(tag, _)| {
        let parts: Vec<&str> = tag.split('-').collect();
        parts.len() >= 3 && parts[parts.len() - 2].len() == 1 && parts[parts.len() - 2].bytes().all(|b| b.is_ascii_digit()) && tag.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    });
    logged
        || l.starts_with("%warning")
        || l.starts_with("% warning")
        || l.contains("creating vlan")
        || l.starts_with("%portfast has been configured")
        || l.starts_with("% not all config may be removed")
}

/// What the device holds so a change can be taken back.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "value")]
pub enum Checkpoint {
    /// Nothing on the device: rollback is the reverse commands.
    None,
    /// IOS: a copy on flash, and whether the revert timer runs. `armed`
    /// is when the device says the timer the push started was started, as
    /// read right after the push: what tells that timer from one started
    /// on the device later.
    Flash {
        file: String,
        revert_timer: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        armed: Option<String>,
    },
    NxOs(String),
    AosCx(String),
    /// Junos: committed with a confirm timer; `confirmed` once Corelens
    /// has confirmed it.
    JunosConfirm { confirmed: bool },
    FortiTransaction,
    PanOsFile(String),
    /// IOS XR: `before` is the newest commit listed before the push, none
    /// where the list held none; `ours` the commits the push's session made
    /// after it, oldest first: its trial commit, and its confirm where the
    /// device lists that as a commit of its own; `confirmed` once Corelens
    /// confirmed the trial.
    XrCommit {
        before: Option<String>,
        ours: Vec<String>,
        confirmed: bool,
    },
}

/// A command and what it printed, as the record keeps it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Exchange {
    pub command: String,
    pub output: String,
}

/// A step that failed: the commands so far and the line refused.
#[derive(Debug, Clone)]
pub struct Failed {
    pub transcript: Vec<Exchange>,
    pub why: String,
}

/// The few calls a procedure makes on a session, each through the wire
/// that records it.
pub struct Cli<'a, 's> {
    wire: &'a mut Wire<'s>,
    pub transcript: Vec<Exchange>,
    /// The session is in IOS XR's configuration mode, which it may not
    /// leave while its trial commit waits: every read is sent as `do`
    /// and the command, which XR runs as it would outside. Only the
    /// procedure's own lines are typed bare ([`Cli::must_typed`]). Each
    /// command is held to its checks before this is put in front of it.
    pub(crate) config_reads: bool,
}

impl<'a, 's> Cli<'a, 's> {
    pub fn new(wire: &'a mut Wire<'s>) -> Cli<'a, 's> {
        Cli { wire, transcript: Vec::new(), config_reads: false }
    }

    /// The command as it is sent.
    fn sent(&self, command: &str) -> String {
        if self.config_reads {
            format!("do {command}")
        } else {
            command.to_string()
        }
    }

    pub async fn run(&mut self, command: &str) -> Result<String, String> {
        let command = self.sent(command);
        let out = self.wire.run(&command).await.map_err(|e| e.to_string())?;
        self.transcript.push(Exchange { command, output: out.clone() });
        Ok(out)
    }

    /// [`Cli::run`] with a time limit of its own in place of the session's.
    pub async fn run_within(&mut self, command: &str, limit: std::time::Duration) -> Result<String, String> {
        let command = self.sent(command);
        let out = self.wire.run_within(&command, limit).await.map_err(|e| e.to_string())?;
        self.transcript.push(Exchange { command, output: out.clone() });
        Ok(out)
    }

    pub(crate) async fn run_answering(&mut self, command: &str, answers: &[(&str, &[u8])]) -> Result<String, String> {
        let command = self.sent(command);
        let out = self.wire.run_answering(&command, answers).await.map_err(|e| e.to_string())?;
        self.transcript.push(Exchange { command, output: out.clone() });
        Ok(out)
    }

    /// [`Cli::must`] typed as it is, never as a read: a line of the
    /// procedure's own in IOS XR's configuration mode.
    pub(crate) async fn must_typed(&mut self, command: &str) -> Result<String, String> {
        let was = std::mem::replace(&mut self.config_reads, false);
        let out = self.must(command).await;
        self.config_reads = was;
        out
    }

    /// Runs `command`, failing when the device refuses it.
    pub(crate) async fn must(&mut self, command: &str) -> Result<String, String> {
        let out = self.run(command).await?;
        match refused(&out) {
            Some(why) => Err(format!("`{command}` was refused: {why}")),
            None => Ok(out),
        }
    }

    pub fn take(&mut self) -> Vec<Exchange> {
        std::mem::take(&mut self.transcript)
    }
}

/// Whether an IOS configuration has `archive` with a `path`, which the
/// revert timer needs.
pub(crate) fn has_archive(running: &str) -> bool {
    super::diff::parse(running).lines.iter().any(|n| n.text.eq_ignore_ascii_case("archive") && n.children.iter().any(|c| c.text.to_ascii_lowercase().starts_with("path ")))
}

/// Whatever the platform keeps before a push, named for the change. When
/// the platform keeps a copy and the device has not said it was made, this
/// is an error and nothing may be pushed: the approval was for a change
/// with that copy to go back to. Nothing is deleted to make room for it,
/// and no question the copy asks is answered yes but the file name, which
/// is offered as the copy's own.
pub async fn prepare(cli: &mut Cli<'_, '_>, platform: Platform, id: &str, running: &str) -> Result<(Checkpoint, Vec<Exchange>), Failed> {
    let name = format!("corelens-{id}");
    let made: Result<Checkpoint, String> = match platform {
        Platform::CiscoIos => {
            let file = format!("flash:{name}.cfg");
            let command = format!("copy running-config {file}");
            // `n` to any one-key `[confirm]`: on a flash that is erased
            // before it is written, IOS asks "Erase flash: before copying?
            // [confirm]", and Enter erases every file on it.
            cli.run_answering(&command, &[("destination filename", b"\n"), ("[confirm]", b"n")]).await.and_then(|out| copy_made(platform, &command, &out)).map(|_| Checkpoint::Flash { file, revert_timer: has_archive(running), armed: None })
        }
        Platform::CiscoNxOs => {
            let command = format!("checkpoint {name}");
            cli.run(&command).await.and_then(|out| copy_made(platform, &command, &out)).map(|_| Checkpoint::NxOs(name))
        }
        Platform::ArubaOsCx => {
            let command = format!("copy running-config checkpoint {name}");
            cli.run(&command).await.and_then(|out| copy_made(platform, &command, &out)).map(|_| Checkpoint::AosCx(name))
        }
        Platform::Junos => Ok(Checkpoint::JunosConfirm { confirmed: false }),
        Platform::FortiOs => Ok(Checkpoint::FortiTransaction),
        Platform::PanOs => {
            let file = format!("{name}.xml");
            let command = format!("save config to {file}");
            let saved = async {
                cli.must("configure").await?;
                let out = cli.run(&command).await?;
                copy_made(platform, &command, &out)
            }
            .await;
            let _ = cli.run("exit").await;
            saved.map(|_| Checkpoint::PanOsFile(file))
        }
        Platform::CiscoIosXr => xr_prepare(cli).await,
    };
    let transcript = cli.take();
    match made {
        Ok(cp) => Ok((cp, transcript)),
        Err(why) => Err(Failed { transcript, why }),
    }
}

/// Whether what the copy a platform keeps before a push printed says, in
/// the platform's words, that it was made: a refusal anywhere in it, not
/// only in its first lines where log messages can come first, or a question
/// that was answered no, is no copy, and neither is an answer that does
/// not say it was made. The words are the platforms' documented ones
/// (IOS's `bytes copied`, NX-OS's `Done`, AOS-CX's `Success`, PAN-OS's
/// `Config saved to`), not yet met on hardware: a device that says it
/// differently has its change refused, never pushed without its copy.
pub fn copy_made(platform: Platform, command: &str, output: &str) -> Result<(), String> {
    if let Some(why) = refused(output) {
        return Err(format!("`{command}` was refused: {why}"));
    }
    let lines = || output.lines().map(str::trim).filter(|l| !l.is_empty());
    if let Some(line) = lines().find(|l| l.starts_with('%') && !notice(l)) {
        return Err(format!("`{command}` was refused: {line}"));
    }
    if let Some(asked) = lines().find(|l| l.to_ascii_lowercase().contains("[confirm]")) {
        let asked = asked.split_inclusive("[confirm]").next().unwrap_or(asked);
        return Err(format!("`{command}` asked \"{asked}\", which Corelens answered no to, as it answers every question but the file name"));
    }
    let says = match platform {
        Platform::CiscoIos => "bytes copied",
        Platform::CiscoNxOs => "done",
        Platform::ArubaOsCx => "success",
        Platform::PanOs => "config saved to",
        Platform::Junos | Platform::FortiOs | Platform::CiscoIosXr => return Ok(()),
    };
    if output.to_ascii_lowercase().contains(says) {
        return Ok(());
    }
    let printed = lines().collect::<Vec<_>>().join(" / ");
    Err(if printed.is_empty() { format!("`{command}` printed nothing that says the copy was made") } else { format!("`{command}` did not say the copy was made: {printed}") })
}

/// Why a change was not pushed when its platform's copy could not be made,
/// in words, with what the device said.
pub fn checkpoint_failed(platform: Platform, why: &str) -> String {
    // XR keeps no copy: what it reads before a push is the commit to go
    // back to and whether it can take a commit at all, and `why` says
    // which could not be told.
    if platform == Platform::CiscoIosXr {
        return format!("{why}, so nothing was pushed.");
    }
    let what = match platform {
        Platform::CiscoIos => "the copy of the running configuration on flash",
        Platform::PanOs => "the saved copy of the configuration",
        _ => "the checkpoint",
    };
    let lower = why.to_ascii_lowercase();
    let full = ["no space", "not enough space", "insufficient space", "disk full", "device full", "filesystem full"].iter().any(|w| lower.contains(w));
    // Corelens removes nothing to make room, its own copies included; the
    // engineer is told which they are, so that the copies of changes that
    // are settled can be removed by hand.
    let hint = match platform {
        Platform::CiscoIos if full => " The flash is full. Corelens deletes no file to make room, not even its own: the files named corelens- and a change's id, ending .cfg, are the copies it made before earlier changes, and those of changes that are settled can be removed. Make room on the flash and propose the change again.",
        Platform::CiscoNxOs | Platform::ArubaOsCx => " A device that already holds as many checkpoints as it keeps (ten user checkpoints on NX-OS) ignores or refuses another, so one has to be removed first. Corelens removes no checkpoint, not even its own: those named corelens- and a change's id are the ones it made before earlier changes, and those of changes that are settled can be removed. Then propose the change again.",
        _ if full => " The device's storage is full. Corelens deletes no file to make room, not even its own: those named corelens- and a change's id are the copies it made before earlier changes, and those of changes that are settled can be removed. Make room and propose the change again.",
        _ => "",
    };
    format!("{what} could not be made, so nothing was pushed; without it the change would have no copy to go back to.{hint} {why}")
}

/// The lines, in the platform's framing. A refused line stops the push
/// there, and whatever was half-entered is discarded where the platform
/// can. `minutes` is the device timer frozen at proposal: a push that would
/// start a timer and was given none sends nothing.
pub async fn push(cli: &mut Cli<'_, '_>, platform: Platform, checkpoint: &mut Checkpoint, id: &str, commands: &[String], minutes: Option<u32>) -> Result<Vec<Exchange>, Failed> {
    let no_timer = || "no device timer was set for this push before approval, so nothing was sent".to_string();
    let result: Result<(), String> = async {
        match platform {
            Platform::CiscoIos | Platform::CiscoNxOs | Platform::ArubaOsCx => {
                let enter = match &*checkpoint {
                    Checkpoint::Flash { revert_timer: true, .. } => {
                        let minutes = minutes.ok_or_else(no_timer)?;
                        waiting_now(cli, platform).await?;
                        format!("configure terminal revert timer {minutes}")
                    }
                    _ => "configure terminal".to_string(),
                };
                cli.must(&enter).await?;
                for line in commands {
                    if let Err(e) = cli.must(line.trim_end()).await {
                        let _ = cli.run("end").await;
                        return Err(e);
                    }
                }
                cli.must("end").await?;
                Ok(())
            }
            Platform::Junos => {
                let minutes = minutes.ok_or_else(no_timer)?;
                cli.must("configure exclusive").await?;
                if let Err(e) = waiting_now(cli, platform).await {
                    let _ = cli.run("exit").await;
                    return Err(e);
                }
                for line in commands {
                    if let Err(e) = cli.must(line.trim()).await {
                        let _ = cli.run("rollback 0").await;
                        let _ = cli.run("exit").await;
                        return Err(e);
                    }
                }
                let _ = cli.run("show | compare").await;
                if let Err(e) = cli.must("commit check").await {
                    let _ = cli.run("rollback 0").await;
                    let _ = cli.run("exit").await;
                    return Err(e);
                }
                if let Err(e) = cli.must(&format!("commit confirmed {minutes} comment \"{}\"", commit_comment(id))).await {
                    let _ = cli.run("rollback 0").await;
                    let _ = cli.run("exit").await;
                    return Err(e);
                }
                cli.must("exit").await?;
                Ok(())
            }
            Platform::FortiOs => {
                cli.must("execute config-transaction start").await?;
                for line in commands {
                    if let Err(e) = cli.must(line.trim()).await {
                        let _ = cli.run("execute config-transaction abort").await;
                        return Err(e);
                    }
                }
                cli.must("execute config-transaction commit").await?;
                Ok(())
            }
            Platform::PanOs => {
                cli.must("configure").await?;
                for line in commands {
                    if let Err(e) = cli.must(line.trim()).await {
                        let _ = cli.run("revert config").await;
                        let _ = cli.run("exit").await;
                        return Err(e);
                    }
                }
                if let Err(e) = cli.must("commit").await {
                    let _ = cli.run("revert config").await;
                    let _ = cli.run("exit").await;
                    return Err(e);
                }
                cli.must("exit").await?;
                Ok(())
            }
            Platform::CiscoIosXr => {
                let minutes = minutes.ok_or_else(no_timer)?;
                xr_push(cli, checkpoint, commands, minutes).await
            }
        }
    }
    .await;
    let transcript = cli.take();
    match result {
        Ok(()) => Ok(transcript),
        Err(why) => Err(Failed { transcript, why }),
    }
}

/// What IOS XR reads before a push: no configuration inconsistency alarm
/// may be raised, since every commit fails while one is and the device's
/// configuration is not what it shows; and the newest commit, which the
/// change's own comes after. Read only.
async fn xr_prepare(cli: &mut Cli<'_, '_>) -> Result<Checkpoint, String> {
    let alarms = cli.run(XR_ALARMS).await?;
    match xr_alarm_raised(&alarms) {
        Ok(false) => {}
        Ok(true) => return Err(format!("`{XR_ALARMS}` shows a configuration inconsistency alarm raised and not cleared since; while it is, the device's configuration is not the one it shows and commits fail, and it is cleared on the device with `clear configuration inconsistency`")),
        Err(why) => return Err(format!("whether a configuration inconsistency alarm is raised could not be told: {why}")),
    }
    let out = cli.run(XR_NEWEST).await?;
    let ids = xr_commits(&out).ok_or_else(|| format!("`{XR_NEWEST}` did not list the commits as the device's reference prints them, so the commit this change would go back to could not be recorded"))?;
    Ok(Checkpoint::XrCommit { before: ids.first().cloned(), ours: Vec::new(), confirmed: false })
}

/// IOS XR's push: under `configure exclusive`, the newest commit read
/// again (none may have come in since it was recorded), the lines, the
/// target configuration's diff, and `commit confirmed` with the seconds
/// frozen at proposal. The session stays in configuration mode, its reads
/// sent with `do`: the trial commit belongs to it, and the device reverts
/// it once the session leaves. A refused line, or anything that could not
/// be read, discards the target configuration with `abort` before
/// anything is committed.
async fn xr_push(cli: &mut Cli<'_, '_>, checkpoint: &mut Checkpoint, commands: &[String], minutes: u32) -> Result<(), String> {
    let Checkpoint::XrCommit { before, ours, .. } = checkpoint else {
        return Err("no commit was recorded before the push, so nothing was sent".into());
    };
    let seconds = minutes.saturating_mul(60);
    let (least, most) = XR_CONFIRM_SECONDS;
    if !(least..=most).contains(&seconds) {
        return Err(format!("the device timer of {seconds} seconds is not within the {least} to {most} seconds IOS XR takes, so nothing was sent"));
    }
    cli.must("configure exclusive").await?;
    let result: Result<(), String> = async {
        let again = cli.run(&format!("do {XR_NEWEST}")).await?;
        match xr_commits(&again) {
            Some(ids) if ids.first() == before.as_ref() => {}
            Some(ids) => return Err(format!("`{XR_NEWEST}` lists commit {} as the newest now, not the one recorded before the push, so another commit came in meanwhile", ids.first().map(String::as_str).unwrap_or("none"))),
            None => return Err(format!("`{XR_NEWEST}` could not be read again under `configure exclusive`")),
        }
        for line in commands {
            cli.must(line.trim_end()).await?;
        }
        cli.must("show commit changes diff").await?;
        cli.must(&format!("commit confirmed {seconds}")).await?;
        Ok(())
    }
    .await;
    if let Err(e) = result {
        let _ = cli.run("abort").await;
        return Err(e);
    }
    // The trial commit's id, where the list shows one newer than the one
    // recorded: what a rollback goes back from once it is confirmed.
    cli.config_reads = true;
    if let Some(id) = cli.run(XR_NEWEST).await.ok().as_deref().and_then(xr_commits).and_then(|ids| ids.first().cloned()).filter(|id| Some(id) != before.as_ref()) {
        ours.push(id);
    }
    Ok(())
}

/// The commit ids an IOS XR `show configuration commit list` prints, newest
/// first (its `SNo.` 1 is the newest), or `None` where the answer is a
/// refusal or not the list: a header with no rows is a list with none.
pub fn xr_commits(output: &str) -> Option<Vec<String>> {
    if refused(output).is_some() {
        return None;
    }
    let mut header = false;
    let mut rows: Vec<(u32, String)> = Vec::new();
    for l in output.lines() {
        let words: Vec<&str> = l.split_whitespace().collect();
        if words.first().is_some_and(|w| w.eq_ignore_ascii_case("sno.")) && l.to_ascii_lowercase().contains("label/id") {
            header = true;
            continue;
        }
        if let (true, [sno, id, ..]) = (header, words.as_slice()) {
            if let Ok(n) = sno.parse::<u32>() {
                rows.push((n, id.to_string()));
            }
        }
    }
    rows.sort_by_key(|(n, _)| *n);
    header.then(|| rows.into_iter().map(|(_, id)| id).collect())
}

/// Whether the trial commit an IOS XR push made is still the newest
/// commit, as `show configuration commit list 1` read in its own session
/// says: `None` where the answer cannot be read, or the push saw no
/// commit id of its own.
pub fn xr_trial_newest(checkpoint: &Checkpoint, output: &str) -> Option<bool> {
    let Checkpoint::XrCommit { ours, .. } = checkpoint else { return None };
    let trial = ours.first()?;
    let ids = xr_commits(output)?;
    Some(ids.first() == Some(trial))
}

/// Whether IOS XR's `show configuration history alarm` shows a
/// configuration inconsistency alarm raised now: the latest inconsistency
/// event, by the time each prints, is a raise. An error where the answer
/// is a refusal, is not the history, or holds an event whose time cannot
/// be read, since then which came last cannot be told.
pub fn xr_alarm_raised(output: &str) -> Result<bool, String> {
    if let Some(why) = refused(output) {
        return Err(format!("`{XR_ALARMS}` was refused: {why}"));
    }
    if !output.lines().any(|l| l.split_whitespace().next().is_some_and(|w| w.eq_ignore_ascii_case("sno."))) {
        return Err(format!("`{XR_ALARMS}` did not print the history as the device's reference shows it"));
    }
    let mut latest: Option<(EventTime, bool)> = None;
    for l in output.lines() {
        let lower = l.to_ascii_lowercase();
        if !lower.contains("inconsistency") {
            continue;
        }
        let raised = if lower.contains("raised") {
            true
        } else if lower.contains("cleared") {
            false
        } else {
            return Err(format!("`{XR_ALARMS}` lists an inconsistency event that is neither raised nor cleared: {}", l.trim()));
        };
        let at = event_time(l).ok_or_else(|| format!("`{XR_ALARMS}` lists an inconsistency event whose time cannot be read: {}", l.trim()))?;
        if latest.is_none_or(|(t, _)| at >= t) {
            latest = Some((at, raised));
        }
    }
    Ok(latest.is_some_and(|(_, raised)| raised))
}

/// A time as (year, month, day, hour, minute, second), which orders as
/// times do.
type EventTime = (u32, u32, u32, u32, u32, u32);

/// The time an IOS XR history line prints, as (year, month, day, hour,
/// minute, second): a month's name, the day after it, a `hh:mm:ss` and a
/// four-digit year anywhere on the line.
fn event_time(line: &str) -> Option<EventTime> {
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let words: Vec<String> = line.split_whitespace().map(str::to_ascii_lowercase).collect();
    let at = words.iter().position(|w| MONTHS.contains(&w.as_str()))?;
    let month = MONTHS.iter().position(|m| *m == words[at])? as u32 + 1;
    let day: u32 = words.get(at + 1)?.parse().ok()?;
    let year: u32 = words.iter().find(|w| w.len() == 4 && w.bytes().all(|b| b.is_ascii_digit()))?.parse().ok()?;
    let clock: Vec<u32> = words.iter().find(|w| w.matches(':').count() == 2)?.split(':').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    match clock.as_slice() {
        [h, m, s] => Some((year, month, day, *h, *m, *s)),
        _ => None,
    }
}

/// How many configuration sessions IOS XR's `show configuration sessions`
/// lists, or why that cannot be told.
pub fn xr_sessions(output: &str) -> Result<usize, String> {
    if let Some(why) = refused(output) {
        return Err(format!("`{XR_SESSIONS}` was refused: {why}"));
    }
    let mut lines = output.lines().map(str::trim).filter(|l| !l.is_empty());
    if !lines.by_ref().any(|l| l.to_ascii_lowercase().starts_with("current configuration session")) {
        return Err(format!("`{XR_SESSIONS}` did not print the list as the device's reference shows it"));
    }
    Ok(lines.filter(|l| !l.starts_with('~')).count())
}

/// Makes a verified change stick where the platform waits to be told.
/// On Junos the confirming commit carries [`confirm_comment`] for change
/// `id`, so that where the device logs it, it is told from another
/// administrator's commit.
pub async fn confirm(cli: &mut Cli<'_, '_>, platform: Platform, checkpoint: &mut Checkpoint, id: &str) -> Result<Vec<Exchange>, Failed> {
    let r: Result<(), String> = async {
        match (platform, &mut *checkpoint) {
            (Platform::CiscoIos, Checkpoint::Flash { revert_timer, .. }) if *revert_timer => {
                cli.must("configure confirm").await?;
                *revert_timer = false;
                Ok(())
            }
            (Platform::Junos, Checkpoint::JunosConfirm { confirmed }) if !*confirmed => {
                cli.must("configure exclusive").await?;
                let done = cli.must(&confirm_command(id)).await;
                let _ = cli.run("exit").await;
                done?;
                *confirmed = true;
                Ok(())
            }
            // In the session that made the trial commit, which is still in
            // configuration mode: `commit` confirms it. Where it fails the
            // session stays where it is, and what the device holds is read
            // from there.
            (Platform::CiscoIosXr, Checkpoint::XrCommit { before, ours, confirmed }) if !*confirmed => {
                cli.must_typed("commit").await?;
                *confirmed = true;
                if let Some(id) = cli.run(XR_NEWEST).await.ok().as_deref().and_then(xr_commits).and_then(|ids| ids.first().cloned()) {
                    if Some(&id) != before.as_ref() && !ours.contains(&id) {
                        ours.push(id);
                    }
                }
                // Nothing waits any more: leaving reverts nothing.
                let _ = cli.must_typed("end").await;
                cli.config_reads = false;
                Ok(())
            }
            _ => Ok(()),
        }
    }
    .await;
    let transcript = cli.take();
    r.map(|_| transcript.clone()).map_err(|why| Failed { transcript, why })
}

/// The Junos commit that confirms change `id`'s `commit confirmed`.
pub fn confirm_command(id: &str) -> String {
    format!("commit comment \"{}\"", confirm_comment(id))
}

/// Types `lines` in configuration mode, and nothing else: the reverse of
/// a change's own lines. The first line refused stops it there; nothing is
/// tried instead.
pub async fn type_lines(cli: &mut Cli<'_, '_>, lines: &[String]) -> Result<Vec<Exchange>, Failed> {
    let typed: Result<(), String> = async {
        cli.must("configure terminal").await?;
        for line in lines {
            if let Err(e) = cli.must(line).await {
                let _ = cli.run("end").await;
                return Err(e);
            }
        }
        cli.must("end").await.map(|_| ())
    }
    .await;
    let transcript = cli.take();
    typed.map(|_| transcript.clone()).map_err(|why| Failed { transcript, why })
}

/// The lines of a push that the device took before the one it refused,
/// read from the push's transcript: the lines are typed one by one in
/// their order, and the refused one is the last of them that was sent.
pub fn entered_before_refusal(commands: &[String], transcript: &[Exchange]) -> Vec<String> {
    let mut sent = 0;
    for e in transcript {
        if commands.get(sent).is_some_and(|c| c.trim_end() == e.command || c.trim() == e.command) {
            sent += 1;
        }
    }
    commands[..sent.saturating_sub(1)].to_vec()
}

/// The device's own preview of restoring the copy it keeps, where that
/// preview has been checked against the vendor's reference: IOS's
/// `show archive config differences <copy> system:running-config`, which
/// prints, under "Contextual Config Diffs:", each line of the running
/// configuration the copy lacks with `+` and each the copy holds that the
/// running configuration lacks with `-`, set in under its block.
pub fn preview_command(platform: Platform, checkpoint: &Checkpoint) -> Option<String> {
    match (platform, checkpoint) {
        (Platform::CiscoIos, Checkpoint::Flash { file, .. }) => Some(format!("show archive config differences {file} system:running-config")),
        _ => None,
    }
}

/// The marked lines of a preview, each as `(mark, path)`: the line itself
/// last, trimmed, and before it the lines of the blocks it is in, since
/// the same words under another block are another line.
///
/// IOS's contextual diff sets each line in under its block (` +description
/// …` under `interface …`), the block's own line printed above it without
/// a mark where only its lines differ, with one where the whole block does.
/// Junos's `show | compare` prints each statement under the `[edit …]`
/// line of the hierarchy it is in, and inside it under the `name {` lines
/// it is nested in (`+    description …;`); a Junos path is one text, the
/// hierarchy's words and the statement's, as `display set` gives it without
/// its `set`. Context lines, headers and closing braces carry no mark and
/// are left out.
pub fn preview_lines(platform: Platform, output: &str) -> Vec<(char, Vec<String>)> {
    let marked = |l: &str| -> (Option<char>, String) {
        match l.chars().next() {
            Some(m @ ('+' | '-')) => (Some(m), l[1..].trim().to_string()),
            _ => (None, l.trim().to_string()),
        }
    };
    let mut out = Vec::new();
    if platform == Platform::Junos {
        let mut edit: Vec<String> = Vec::new();
        let mut open: Vec<String> = Vec::new();
        for l in output.lines().map(str::trim).filter(|l| !l.is_empty()) {
            if let Some(path) = l.strip_prefix("[edit").and_then(|r| r.strip_suffix(']')) {
                edit = path.split_whitespace().map(str::to_string).collect();
                open.clear();
                continue;
            }
            let (mark, text) = marked(l);
            let text = text.trim_end_matches(';').trim().to_string();
            if text == "}" {
                open.pop();
                continue;
            }
            if let Some(block) = text.strip_suffix('{') {
                open.push(block.trim().to_string());
                continue;
            }
            if let (Some(m), false) = (mark, text.is_empty()) {
                let words: Vec<&str> = edit.iter().chain(open.iter()).map(String::as_str).chain(std::iter::once(text.as_str())).collect();
                out.push((m, vec![words.join(" ")]));
            }
        }
        return out;
    }
    // (indent, line) of the blocks open above the line being read.
    let mut open: Vec<(usize, String)> = Vec::new();
    for raw in output.lines() {
        let raw = raw.trim_end_matches('\r');
        let body = raw.trim_start();
        if body.is_empty() || body == "!" {
            continue;
        }
        let depth = raw.len() - body.len();
        let (mark, text) = marked(body);
        if text.is_empty() {
            continue;
        }
        while open.last().is_some_and(|(d, _)| *d >= depth) {
            open.pop();
        }
        if let Some(m) = mark {
            let mut path: Vec<String> = open.iter().map(|(_, t)| t.clone()).collect();
            path.push(text.clone());
            out.push((m, path));
        }
        open.push((depth, text));
    }
    out
}

/// Saves the running configuration as the one the device starts with.
pub async fn save(cli: &mut Cli<'_, '_>, platform: Platform) -> Result<Vec<Exchange>, Failed> {
    let r = match platform.save_command() {
        Some(cmd) => cli.run_answering(cmd, &[("destination filename", b"\n"), ("[confirm]", b"\n")]).await.and_then(|out| match refused(&out) {
            Some(why) => Err(format!("`{cmd}` was refused: {why}")),
            None => Ok(()),
        }),
        None => Ok(()),
    };
    let transcript = cli.take();
    r.map(|_| transcript.clone()).map_err(|why| Failed { transcript, why })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_platform_the_live_reads_speak_but_one_takes_changes() {
        for (f, p) in [(Family::CiscoIos, Some(Platform::CiscoIos)), (Family::CiscoNxOs, Some(Platform::CiscoNxOs)), (Family::ArubaOsCx, Some(Platform::ArubaOsCx)), (Family::Junos, Some(Platform::Junos)), (Family::FortiOs, Some(Platform::FortiOs)), (Family::PanOs, Some(Platform::PanOs)), (Family::ArubaOsSwitch, None)] {
            assert_eq!(Platform::from_family(f), p, "{f:?}");
        }
    }

    #[test]
    fn a_change_is_driven_only_on_a_platform_its_version_names() {
        let ios = "Cisco IOS Software, C2960X Software (C2960X-UNIVERSALK9-M), Version 15.2(4)E7, RELEASE SOFTWARE (fc2)\nSW1 uptime is 3 weeks";
        let xe = "Cisco IOS XE Software, Version 17.09.04a\nCisco IOS Software [Cupertino], C9800 Software (C9800_IOSXE-K9), Version 17.9.4a";
        for v in [ios, xe] {
            assert_eq!(identify(corelens_discover::dialect::family_of(v), v), Ok(Platform::CiscoIos), "{v}");
        }
        let refused = |v: &str| identify(corelens_discover::dialect::family_of(v), v).unwrap_err();
        // XR is read as IOS by discovery, and driven with its own procedure.
        let xr = "Cisco IOS XR Software, Version 7.5.2";
        assert_eq!(identify(corelens_discover::dialect::family_of(xr), xr), Ok(Platform::CiscoIosXr));
        assert!(refused("IOS XR fixture appliance").contains("IOS XR"), "a text that only resembles XR");
        assert!(refused("Active-image: flash://system/images/image_cbs_ros_3.1.1.7_release_cisco_signed.bin").contains("small-business"));
        assert!(refused("SG350-28 28-Port Gigabit Managed Switch, cisco").contains("small-business"));
        assert!(refused("Fixture Appliance OS 2.4\nBIOS version 1.0.7").contains("not recognised"));
        assert!(refused("Something nobody has met").contains("not recognised"));
        assert!(refused("Model                     : Cisco Firepower 1120 Threat Defense (77) Version 7.4.1 (Build 172)").contains("management center"));
        assert!(refused("Cisco Adaptive Security Appliance Software Version 9.18(3)").contains("Cisco ASA"));
        assert!(refused("Arista vEOS").contains("Arista EOS"));
        assert_eq!(identify(Family::Junos, "JUNOS 22.4R1.10"), Ok(Platform::Junos));
        assert_eq!(Platform::supported(), "Cisco IOS / IOS-XE, Cisco NX-OS, Aruba AOS-CX, Junos, FortiOS, PAN-OS, Cisco IOS XR");
    }

    /// Every platform is identified from a text that names it, not from a
    /// refusal or a word that other products share.
    #[test]
    fn every_platform_is_driven_only_where_its_version_names_it() {
        let id = |v: &str| identify(corelens_discover::dialect::family_of(v), v);
        for (v, p) in [
            ("Cisco Nexus Operating System (NX-OS) Software\nNXOS: version 9.3(8)", Platform::CiscoNxOs),
            ("ArubaOS-CX\nVersion      : FL.10.10.1000", Platform::ArubaOsCx),
            ("Hostname: SW1\nModel: ex2300-24t\nJunos: 22.4R1.10", Platform::Junos),
            ("Command parse error before 'version'\nVersion: FortiGate-60F v7.2.5,build1517,230606 (GA.F)\nHostname: FGT-FIXTURE", Platform::FortiOs),
            ("hostname: PA-FIXTURE\nmodel: PA-220\nserial: 000000000000\nsw-version: 10.2.4", Platform::PanOs),
        ] {
            assert_eq!(id(v), Ok(p), "{v}");
        }
        for (v, names) in [
            ("Unknown action 0", "FortiOS"),
            ("Command parse error before 'version'", "FortiOS"),
            ("Version: FortiSwitch-148F-FPOE v7.2.5,build0453,230606 (GA)", "FortiSwitch"),
            ("cisco Nexus9000 C93180YC-EX chassis", "Cisco NX-OS"),
            ("Juniper Networks SRX-like appliance, firmware 1.0", "Junos"),
            ("hostname: M-FIXTURE\nmodel: Panorama\nsw-version: 10.2.4", "PAN-OS"),
        ] {
            let why = id(v).unwrap_err();
            assert!(why.contains(names), "{v}: {why}");
        }
    }

    #[test]
    fn a_proposal_never_types_the_framing_the_procedure_types() {
        assert!(Platform::CiscoIos.framing("configure terminal") && Platform::CiscoIos.framing("conf t") && Platform::CiscoIos.framing("end"));
        assert!(!Platform::CiscoIos.framing("interface Gi1/0/1"));
        assert!(Platform::Junos.framing("commit") && Platform::Junos.framing("configure exclusive"));
        assert!(!Platform::Junos.framing("set interfaces ge-0/0/1 description X"));
    }

    #[test]
    fn a_timer_status_says_whether_a_confirm_is_still_waiting() {
        let pending = "0   2026-12-03 14:30:00 UTC by reader via cli commit confirmed, rollback in 5mins\n    corelens\n";
        assert_eq!(timer_pending(Platform::Junos, pending), Some(true));
        assert_eq!(timer_minutes_left(pending), Some(5));
        let confirmed = "0   2026-12-03 14:31:00 UTC by admin via cli\n    maintenance\n1   2026-12-03 14:30:00 UTC by reader via cli\n    corelens\n";
        assert_eq!(timer_pending(Platform::Junos, confirmed), Some(false));
        assert_eq!(timer_pending(Platform::Junos, "error: unknown command\n"), None);
        assert_eq!(timer_pending(Platform::CiscoIos, "%No Rollback Confirmed Change pending\n"), Some(false));
        assert_eq!(timer_pending(Platform::CiscoIos, "Time configured(or reset) : 14:30:00 UTC Thu Dec 3 2026\nTimer type: rollback timer\nTimer value: 5 min\n"), Some(true));
        assert_eq!(timer_pending(Platform::CiscoIos, "% Invalid input detected at '^' marker.\n"), None);
        assert_eq!(Platform::CiscoNxOs.timer_status_command(), None);
    }

    // The note a `commit confirmed` leaves stays on its entry once it has
    // been confirmed or rolled back; only the newest entry says whether a
    // timer is waiting now.
    #[test]
    fn only_the_newest_commit_says_whether_a_timer_is_waiting() {
        let confirmed_since = "0   2026-12-03 14:31:00 UTC by admin via cli\n    maintenance\n1   2026-12-03 14:30:00 UTC by reader via cli commit confirmed, rollback in 5mins\n    corelens\n";
        assert_eq!(timer_pending(Platform::Junos, confirmed_since), Some(false));
        assert_eq!(timer_minutes_left(confirmed_since), None);
        let rolled_back = "0   2026-12-03 14:35:00 UTC by root via other\n1   2026-12-03 14:30:00 UTC by reader via cli commit confirmed, rollback in 5mins\n    corelens\n";
        assert_eq!(timer_pending(Platform::Junos, rolled_back), Some(false));
        let waiting = "0   2026-12-03 14:30:00 UTC by reader via cli commit confirmed, rollback in 3mins\n    corelens\n1   2026-12-03 14:20:00 UTC by admin via cli commit confirmed, rollback in 10mins\n";
        assert_eq!(timer_pending(Platform::Junos, waiting), Some(true));
        assert_eq!(timer_minutes_left(waiting), Some(3));
        assert_eq!(junos_newest_is_ours(waiting, "c1"), Some(false), "the bare comment names no change");
        let mine = waiting.replace("    corelens\n1", "    corelens c1\n1");
        assert_eq!(junos_newest_is_ours(&mine, "c1"), Some(true));
        assert_eq!(junos_newest_is_ours(&mine, "c2"), Some(false), "another change's commit");
        assert_eq!(junos_newest_is_ours(confirmed_since, "c1"), Some(false));
        assert_eq!(junos_newest_is_ours(rolled_back, "c1"), Some(false));
        assert_eq!(junos_newest_is_ours("error: unknown command\n", "c1"), None);
    }

    #[test]
    fn the_entry_before_a_change_s_own_commit_is_found_by_its_comment() {
        let ours = "0   2026-12-03 14:30:00 UTC by reader via cli commit confirmed, rollback in 5mins\n    corelens c1\n1   2026-12-03 14:20:00 UTC by admin via cli\n";
        assert_eq!(junos_before_own_commit(ours, "c1", false), JunosBefore::At(1));
        assert_eq!(junos_before_own_commit(ours, "c1", true), JunosBefore::At(1));
        // Its own confirm, logged as an entry, is rolled past.
        let confirmed = format!("0   2026-12-03 14:31:00 UTC by reader via cli\n    {}\n{}", confirm_comment("c1"), ours.replace("\n1 ", "\n2 ").replacen("0 ", "1 ", 1));
        assert_eq!(junos_before_own_commit(&confirmed, "c1", true), JunosBefore::At(2));
        // The same entry where Corelens never sent the confirm is someone
        // else's commit, typed with the comment the dialog shows.
        assert!(matches!(junos_before_own_commit(&confirmed, "c1", false), JunosBefore::Since { at: 2, .. }));
        // Nor is it the change's confirm where it is not right above the
        // change's commit: another commit came between.
        let between = format!("0   2026-12-03 14:32:00 UTC by reader via cli\n    {}\n1   2026-12-03 14:31:00 UTC by admin via cli\n    maintenance\n{}", confirm_comment("c1"), ours.replace("\n1 ", "\n3 ").replacen("0 ", "2 ", 1));
        assert!(matches!(junos_before_own_commit(&between, "c1", true), JunosBefore::Since { at: 3, .. }));
        // Another change's confirm is not this change's.
        let theirs = confirmed.replace(&confirm_comment("c1"), &confirm_comment("c2"));
        assert!(matches!(junos_before_own_commit(&theirs, "c1", true), JunosBefore::Since { at: 2, .. }));
        // Another administrator's commit after it is named.
        let after = format!("0   2026-12-03 14:31:00 UTC by admin via cli\n    maintenance\n{}", ours.replace("\n1 ", "\n2 ").replacen("0 ", "1 ", 1));
        assert_eq!(junos_before_own_commit(&after, "c1", true), JunosBefore::Since { at: 2, newer: "0 2026-12-03 14:31:00 UTC by admin via cli (maintenance)".into() });
        // A commit confirmed carrying the confirm's comment is not a confirm.
        let forged = after.replace("by admin via cli\n    maintenance", &format!("by admin via cli commit confirmed, rollback in 5mins\n    {}", confirm_comment("c1")));
        assert!(matches!(junos_before_own_commit(&forged, "c1", true), JunosBefore::Since { at: 2, .. }));
        // Not found, the bare comment, two of them, nothing readable.
        assert!(matches!(junos_before_own_commit(ours, "c2", true), JunosBefore::Unknown(_)));
        assert!(matches!(junos_before_own_commit(&ours.replace("corelens c1", "corelens"), "c1", true), JunosBefore::Unknown(_)));
        let twice = format!("{}2   2026-12-03 14:10:00 UTC by reader via cli commit confirmed, rollback in 5mins\n    corelens c1\n", ours);
        assert!(matches!(junos_before_own_commit(&twice, "c1", true), JunosBefore::Unknown(_)));
        assert!(matches!(junos_before_own_commit("error: unknown command\n", "c1", true), JunosBefore::Unknown(_)));
        // A commit without `commit confirmed` is not the change's own.
        let plain = ours.replace(" commit confirmed, rollback in 5mins", "");
        assert!(matches!(junos_before_own_commit(&plain, "c1", true), JunosBefore::Unknown(_)));
    }

    // The layouts are those of the IOS XR command reference's examples.
    #[test]
    fn ios_xr_s_commit_list_alarms_and_sessions_are_read_or_not_told() {
        let list = "SNo. Label/ID    User      Line        Client      Time Stamp\n~~~~ ~~~~~~~~    ~~~~      ~~~~        ~~~~~~      ~~~~~~~~~~\n2    1000000009  lab       con0_RP0_C  CLI         02:40:08 UTC Sun Sep 26 2004\n1    1000000010  UNKNOWN   con0_RP1_C  Rollback    02:41:08 UTC Sun Sep 26 2004\n";
        assert_eq!(xr_commits(list), Some(vec!["1000000010".to_string(), "1000000009".to_string()]), "SNo. 1 is the newest");
        assert_eq!(xr_commits("SNo. Label/ID    User      Line        Client      Time Stamp\n"), Some(Vec::new()));
        assert_eq!(xr_commits("% Invalid input detected at '^' marker.\n"), None);
        assert_eq!(xr_commits("something else\n"), None);
        let cp = Checkpoint::XrCommit { before: Some("1000000009".into()), ours: vec!["1000000010".into()], confirmed: false };
        assert_eq!(xr_trial_newest(&cp, list), Some(true));
        assert_eq!(xr_trial_newest(&Checkpoint::XrCommit { before: None, ours: Vec::new(), confirmed: false }, list), None, "no trial id seen");

        let head = "Sno.  Event      Info                           Time Stamp\n~~~~  ~~~~~      ~~~~                           ~~~~~~~~~~\n";
        assert_eq!(xr_alarm_raised(head), Ok(false));
        let raised = format!("{head}1     alarm      inconsistency alarm raised     Thu Jun 22 15:23:15 2006\n");
        assert_eq!(xr_alarm_raised(&raised), Ok(true));
        let cleared = format!("{raised}2     alarm      inconsistency alarm cleared    Thu Jun 22 15:30:00 2006\n");
        assert_eq!(xr_alarm_raised(&cleared), Ok(false));
        // Listed newest first, the order of the lines says nothing: the
        // times do.
        let again = format!("{head}1     alarm      inconsistency alarm raised     Fri Jun 23 09:00:00 2006\n2     alarm      inconsistency alarm cleared    Thu Jun 22 15:30:00 2006\n");
        assert_eq!(xr_alarm_raised(&again), Ok(true));
        assert!(xr_alarm_raised(&format!("{head}1     alarm      inconsistency alarm raised     sometime\n")).is_err(), "a time that cannot be read");
        assert!(xr_alarm_raised("% Invalid input detected at '^' marker.\n").is_err());
        assert!(xr_alarm_raised("").is_err(), "an empty answer is not an empty history");

        let sessions = "Current Configuration Session  Line       User     Date                     Lock\n";
        assert_eq!(xr_sessions(sessions), Ok(0));
        assert_eq!(xr_sessions(&format!("{sessions}00000050-001200bb-00000000     con0_5_CPU cisco    Fri Feb 16 17:23:47 2007\n")), Ok(1));
        assert!(xr_sessions("% Invalid input detected at '^' marker.\n").is_err());
        assert!(xr_sessions("").is_err());
    }

    #[test]
    fn a_commit_error_is_a_refusal() {
        assert!(refused("error: configuration check-out failed\n").is_some());
        assert!(refused("% Invalid input detected at '^' marker.\n").is_some());
        assert!(refused("Building configuration...\n[OK]\n").is_none());
    }

    // A device says some things beside a line it has taken, and begins
    // them with the sign it begins a refusal with. Each of these was read
    // as a refusal: the line was rolled back and the change reported as
    // refused, with the VLAN the first one created left behind.
    #[test]
    fn a_notice_beside_a_line_the_device_took_is_not_a_refusal() {
        assert!(refused("% Access VLAN does not exist. Creating vlan 30\n").is_none());
        assert!(refused("%Warning: portfast should only be enabled on ports connected to a single host.\n%Portfast has been configured on GigabitEthernet1/0/5 but will only have effect when the interface is in a non-trunking mode.\n").is_none());
        assert!(refused("% Not all config may be removed and may reappear after reactivating the logical-interface/sub-interfaces\n").is_none());
        // A log message that arrives while the line is being typed.
        assert!(refused("%LINK-3-UPDOWN: Interface GigabitEthernet1/0/5, changed state to down\n").is_none());
        // What is a refusal still is, beside a notice or alone.
        assert!(refused("% Invalid input detected at '^' marker.\n").is_some());
        assert!(refused("%Warning: something\n% Incomplete command.\n").is_some());
        assert!(refused("% Ambiguous command:  \"sw\"\n").is_some());
        assert!(refused("% VLAN 4095 is not allowed\n").is_some(), "a wording nobody listed is still a refusal");
        assert!(refused("Command rejected: Gi1/0/5 is a dynamic port.\n").is_some());
    }
}
