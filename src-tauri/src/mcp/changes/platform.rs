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
//! | FortiOS | — (a unit that saves only by hand, `cfg-save manual`, is told so; one in `cfg-save revert` is refused) | `execute config-transaction start`, the lines, `execute config-transaction commit` | `execute config-transaction abort` | — | none once committed: a revision restore reboots the unit and is never offered | `execute cfg save` under `cfg-save manual`, otherwise already persistent |
//! | PAN-OS | `save config to corelens-<id>.xml`, once `show config list admins` shows this login has no pending changes of its own | a lock (`request commit-lock add`, or `request config-lock add` before 10.0, whose CLI has no revert limited to one administrator), `configure`, the lines, `commit partial admin <login>` (`commit` before 10.0, nobody else having pending changes) | `revert config partial admin <login>`: this login's candidate changes only (`revert config` before 10.0) | — | under the configuration lock as well as the commit lock, the saved file loaded (`load config from …`), previewed with `show config diff`, committed whole (no partial operation is taken after a load), and only while no administrator has pending changes; where the load cannot be reverted, both locks are kept so that nobody commits it | already persistent |
//! | Arista EOS | `copy running-config flash:corelens-<id>.cfg`; `show configuration sessions` read, and nothing opened beside a session left open or waiting on its timer | `configure session corelens-<id>`, the lines, `show session-config diffs` (aborted where it shows more than the lines), `commit timer hh:mm:ss` | `abort` (this session) | `configure session corelens-<id> commit` (confirms) | `configure session corelens-<id> abort` while the timer runs; `configure replace flash:…` once it is settled, after the preview `diff running-config flash:…` | `write memory` |
//! | IOS XR | the newest commit recorded (`show configuration commit list 1`); refused while a configuration inconsistency alarm is raised (`show configuration history alarm`) and while another configuration session is open (`show configuration sessions`) | `configure exclusive`, the newest commit read again, the lines, `show commit changes diff`, `commit confirmed <seconds>`; the session stays in configuration mode, its reads sent with `do` | `abort` (this session's target configuration; nothing was committed) | `commit`, in the same session, then `end` | `configure exclusive`, the commit list read again, `load rollback changes to <id>`, `show commit changes diff`, `commit`, `<id>` the change's own commit, the oldest after the one recorded, only where no other commit came after it; its preview `show configuration rollback changes to <id>`; unconfirmed, the device reverts by itself when its timer runs out or the session that committed it ends | already persistent |
//! | Cisco ASA | `copy running-config disk0:/corelens-<id>.cfg` | `configure terminal` … `end` | the reverse of the lines typed, never one holding `*****` | — | the reverse lines, an access list's entries put back at their `line N`; a line ASA shows as `*****` is restored by hand | `write memory` |
//!
//! **Built from vendor documentation**, as the dialect readers were: every
//! procedure has been run against the fake devices of
//! [`crate::mcp::fake_device`], each platform on a fake of its own (FortiOS
//! and PAN-OS only since they were given theirs), and none yet against
//! hardware, and the approval dialog says so. A rollback is never part of a change: it is a
//! proposal of its own ([`super::rollback`]) that names one of these
//! mechanisms, and when that one fails nothing else is tried. A copy the
//! device restores whole is restored only after the device's own preview
//! of what it would undo has been read: the checkpoints of NX-OS and
//! AOS-CX are still made before a push, and are not offered for a rollback
//! until their previews have been checked against the vendors' references. Where a platform keeps a copy before
//! the push and the copy cannot be made, nothing is pushed, and nothing on
//! the device is deleted to make room for it. The minutes a confirm timer
//! is given are sized at proposal ([`super::safety`]) and typed as frozen
//! there; each platform's safety net, as the dialog states it, is a row of
//! that table.
//!
//! FortiOS's transaction and its limits are Fortinet's CLI reference for
//! `execute config-transaction` and its workspace-mode page (the settings a
//! transaction cannot hold); `cfg-save` and `execute cfg save` are its
//! administration guide's configuration save mode. PAN-OS's partial commit
//! and revert are its CLI quick start (`commit partial admin <name>`, and
//! `revert config partial … admin [ <name> ]` from 10.0 on), its locks the
//! administration guide's commit and configuration locks; the read of whose
//! changes are pending, `show config list admins`, is the XML API's, and
//! the least sure of these.

use super::diff::{self, Dialect};
use super::wire::Wire;
use corelens_discover::dialect::Family;

pub mod asa;
pub mod eos;
pub mod panos_text;
pub mod typed;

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
    AristaEos,
    /// IOS XR: read by discovery as IOS (its family is `CiscoIos`), and
    /// driven with a procedure of its own only where its version text
    /// names it ([`identify`]).
    CiscoIosXr,
    CiscoAsa,
}

impl Platform {
    /// Every platform with a change procedure, in the order they are named.
    pub const ALL: [Platform; 9] = [
        Platform::CiscoIos,
        Platform::CiscoNxOs,
        Platform::ArubaOsCx,
        Platform::Junos,
        Platform::FortiOs,
        Platform::PanOs,
        Platform::AristaEos,
        Platform::CiscoIosXr,
        Platform::CiscoAsa,
    ];

    /// The platforms a change can be made on, as a sentence lists them.
    pub fn supported() -> String {
        Platform::ALL
            .iter()
            .map(|p| p.name())
            .collect::<Vec<_>>()
            .join(", ")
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
            Family::AristaEos => Platform::AristaEos,
            Family::CiscoAsa => Platform::CiscoAsa,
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
            Platform::AristaEos => Family::AristaEos,
            // Discovery reads XR as IOS, and so does the read list a verify
            // command is held to: `show …` alone.
            Platform::CiscoIosXr => Family::CiscoIos,
            Platform::CiscoAsa => Family::CiscoAsa,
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
            Platform::AristaEos => "Arista EOS",
            Platform::CiscoIosXr => "Cisco IOS XR",
            Platform::CiscoAsa => "Cisco ASA",
        }
    }

    /// An indented, `no`-negated configuration, which [`super::diff`] reads.
    pub fn cisco_like(self) -> bool {
        matches!(
            self,
            Platform::CiscoIos
                | Platform::CiscoNxOs
                | Platform::ArubaOsCx
                | Platform::AristaEos
                | Platform::CiscoAsa
        )
    }

    /// Whether lines typed straight into the running configuration are
    /// taken out by their reverse: on EOS a change is typed into a session
    /// of its own, which is aborted rather than reversed, and it is rolled
    /// back by the device's own copy alone.
    pub fn reverses_lines(self) -> bool {
        self.cisco_like() && self != Platform::AristaEos
    }

    /// The rules [`super::diff`] reads this platform's configuration by.
    pub fn dialect(self) -> Dialect {
        if self == Platform::CiscoAsa {
            Dialect::Asa
        } else {
            Dialect::Cisco
        }
    }

    /// The command that prints the running configuration as text.
    pub fn running_command(self) -> &'static str {
        match self {
            // On ASA this prints every key and password as `*****`;
            // `more system:running-config`, which prints them, is refused.
            Platform::CiscoIos
            | Platform::CiscoNxOs
            | Platform::ArubaOsCx
            | Platform::AristaEos
            | Platform::CiscoIosXr
            | Platform::CiscoAsa => "show running-config",
            Platform::Junos => "show configuration | display set",
            Platform::FortiOs => "show",
            Platform::PanOs => "show config running",
        }
    }

    /// What saving the running configuration is, or `None` when every
    /// change is already persistent (a commit).
    pub fn save_command(self) -> Option<&'static str> {
        match self {
            Platform::CiscoIos | Platform::ArubaOsCx | Platform::AristaEos | Platform::CiscoAsa => {
                Some("write memory")
            }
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
            Platform::AristaEos => Some(eos::SESSIONS),
            Platform::CiscoIosXr => Some(XR_NEWEST),
            _ => None,
        }
    }

    /// Whether this platform's procedure has met a device of its kind:
    /// `false` for every one. Each was built from vendor documentation and
    /// run only against the fakes of [`crate::mcp::fake_device`], whose
    /// replies are reconstructed, not captured. What earns `true`: a change,
    /// its confirm where there is one, and its rollback run end to end on a
    /// lab device of the kind, with the replies the procedure reads captured
    /// and put in its fake's place; flip one only then, and say which device
    /// in the commit.
    pub fn verified_against_hardware(self) -> bool {
        match self {
            Platform::CiscoIos
            | Platform::CiscoNxOs
            | Platform::ArubaOsCx
            | Platform::Junos
            | Platform::FortiOs
            | Platform::PanOs => false,
            Platform::AristaEos => eos::verified_against_hardware(),
            Platform::CiscoAsa => asa::verified_against_hardware(),
            // IOS XR's commands are its command reference's, but how a
            // session answers them is not: its prompts (the route processor
            // in front of the hostname, a trial commit reverting as the
            // session that made it ends) and the layouts of the commit list,
            // the alarm history and the session list are from posted
            // sessions and the reference's examples. Earned as above, with
            // those captured from a lab router.
            Platform::CiscoIosXr => false,
        }
    }

    /// Lines the procedure types itself, which a proposal must not.
    pub fn framing(self, line: &str) -> bool {
        let l = line.trim().to_ascii_lowercase();
        match self {
            Platform::CiscoIos
            | Platform::CiscoNxOs
            | Platform::ArubaOsCx
            | Platform::AristaEos
            | Platform::CiscoAsa => {
                ["configure terminal", "conf t", "config t", "configure"].contains(&l.as_str())
                    || l == "end"
            }
            Platform::Junos => {
                l.starts_with("configure") || l.starts_with("commit") || l == "exit" || l == "quit"
            }
            Platform::FortiOs => l.starts_with("execute config-transaction"),
            Platform::PanOs => l == "configure" || l.starts_with("commit") || l == "exit",
            Platform::CiscoIosXr => {
                l.starts_with("configure")
                    || ["conf t", "config t", "end", "exit", "abort", "root"].contains(&l.as_str())
                    || l.starts_with("commit")
                    || l.starts_with("do ")
            }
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
    let no_procedure = |what: &str| {
        format!("its version text names {what}, which Corelens has no change procedure for")
    };
    let unnamed = |what: &str| {
        format!("its version text looks like {what} without naming it, and a change is made only on a platform the version names")
    };
    match family {
        Family::CiscoIos if corelens_discover::dialect::names_ios(version) => Ok(Platform::CiscoIos),
        // `show version` on IOS XR begins `Cisco IOS XR Software, Version …`.
        Family::CiscoIos if v.contains("cisco ios xr software") => Ok(Platform::CiscoIosXr),
        Family::CiscoIos if v.contains("ios xr") || v.contains("ios-xr") || v.contains("iosxr") => Err(unnamed("Cisco IOS XR")),
        Family::CiscoIos if small_business(&v) => Err(no_procedure("a Cisco small-business switch")),
        Family::CiscoIos | Family::Generic => Err("it was not recognised from its version text, and a change is made only on a platform the version names".into()),
        Family::CiscoAsa if v.contains("threat defense") => Err("its version text names Cisco Secure Firewall Threat Defense, which is changed from its management center, not from its command line".into()),
        Family::CiscoAsa if !v.contains("adaptive security appliance") => Err(unnamed("Cisco ASA")),
        Family::CiscoNxOs if !(v.contains("nx-os") || v.contains("nexus operating system")) => Err(unnamed("Cisco NX-OS")),
        Family::Junos if !v.contains("junos") => Err(unnamed("Junos")),
        // FortiOS answers `show version` with a refusal, which is all the
        // crawl needs; `get system status` names the FortiGate.
        Family::FortiOs if !names_fortigate(&v) && v.contains("fortiswitch") => Err(no_procedure("a FortiSwitch")),
        Family::FortiOs if !names_fortigate(&v) => Err(unnamed("FortiOS")),
        Family::PanOs if !names_pan_os(&v) => Err(unnamed("PAN-OS")),
        Family::AristaEos if !eos::names_eos(&v) => Err(unnamed("Arista EOS")),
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
    lower.contains("pan-os")
        || lower.contains("palo alto networks")
        || lower.lines().any(|l| {
            l.trim()
                .strip_prefix("model:")
                .is_some_and(|m| m.trim_start().starts_with("pa-"))
        })
}

/// A Cisco small-business switch (SF, SG, SX or CBS series), whose
/// command line only resembles IOS.
fn small_business(lower: &str) -> bool {
    lower.contains("small business")
        || lower.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| {
            let series = |prefix: &str| {
                w.strip_prefix(prefix).is_some_and(|rest| {
                    rest.len() >= 3 && rest.bytes().take(3).all(|b| b.is_ascii_digit())
                })
            };
            w == "cbs" || series("cbs") || series("sg") || series("sf") || series("sx")
        })
}

/// Who a session is logged in as, where the procedure needs it: on PAN-OS
/// the administrator whose candidate changes alone are committed and
/// reverted, and whether the release can limit a commit to one
/// administrator at all.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Admin {
    /// The login's user name, as the device knows the administrator.
    pub name: String,
    /// The release takes both `commit partial admin` (from 8.0) and
    /// `revert config partial admin` (from 10.0): PAN-OS 10.0 and later.
    /// Before that a change is made as on a release without either, under
    /// the configuration lock and only while nobody else has changes
    /// pending, since a refused line could otherwise be taken back only
    /// with everyone's.
    pub partial: bool,
}

impl Admin {
    /// The administrator `user` on a device of `platform` whose version
    /// text is `version`.
    pub fn of(platform: Platform, user: &str, version: &str) -> Admin {
        let partial = platform == Platform::PanOs
            && panos_release(version).is_some_and(|(major, _)| major >= 10);
        Admin {
            name: user.to_string(),
            partial,
        }
    }

    /// What takes the lock a PAN-OS push or rollback holds while it works:
    /// a commit lock, so that no other administrator commits (and with it
    /// the lines half typed here) before this one has; on a release that
    /// cannot commit one administrator's changes alone, a configuration
    /// lock, so that nobody else adds to a candidate committed whole.
    pub fn lock(&self, id: &str) -> String {
        let which = if self.partial {
            "commit-lock"
        } else {
            "config-lock"
        };
        format!("request {which} add comment \"{}\"", commit_comment(id))
    }

    /// What takes the locks a PAN-OS rollback holds while it replaces the
    /// whole candidate with a saved file: the configuration lock always,
    /// so that no administrator types into the candidate between the read
    /// of whose changes are pending and the load that would discard
    /// theirs, and the commit lock besides where the push took one, so
    /// that nobody commits the loaded file but this login.
    pub fn whole_candidate_locks(&self, id: &str) -> Vec<String> {
        let config = format!("request config-lock add comment \"{}\"", commit_comment(id));
        if self.partial {
            vec![self.lock(id), config]
        } else {
            vec![config]
        }
    }

    /// What gives the locks of [`Admin::whole_candidate_locks`] back, the
    /// configuration lock first. `committed`: a commit has given the commit
    /// lock back already.
    pub fn whole_candidate_unlocks(&self, committed: bool) -> Vec<&'static str> {
        if self.partial && !committed {
            vec!["request config-lock remove", "request commit-lock remove"]
        } else {
            vec!["request config-lock remove"]
        }
    }

    /// What gives that lock back. A commit lock is given back by the
    /// commit it was taken for; this is for a push that stopped short.
    pub fn unlock(&self) -> &'static str {
        if self.partial {
            "request commit-lock remove"
        } else {
            "request config-lock remove"
        }
    }

    /// The commit of this administrator's candidate changes, and nobody
    /// else's where the release can tell them apart.
    pub fn commit(&self) -> String {
        if self.partial {
            format!("commit partial admin {}", self.name)
        } else {
            "commit".into()
        }
    }

    /// The commit and the revert after a saved file was loaded: of the
    /// whole candidate. PAN-OS takes no partial operation then ("Partial
    /// revert is not allowed. Full system commit must be completed", met on
    /// 10.2). Both locks are held and nobody had changes pending before the
    /// load, so the whole candidate is the file and nothing else.
    pub const WHOLE_COMMIT: &'static str = "commit";
    pub const WHOLE_REVERT: &'static str = "revert config";

    /// The revert of this administrator's candidate changes alone, or of
    /// the whole candidate where the release cannot tell them apart (and
    /// the configuration lock and the read before it say no one else has
    /// any).
    pub fn revert(&self) -> String {
        if self.partial {
            format!("revert config partial admin {}", self.name)
        } else {
            "revert config".into()
        }
    }
}

/// A PAN-OS release, major and minor, from the `sw-version:` line of
/// `show system info`.
pub fn panos_release(version: &str) -> Option<(u32, u32)> {
    let v = version
        .lines()
        .find_map(|l| l.trim().strip_prefix("sw-version:"))?
        .trim();
    let mut parts = v.split(['.', '-']);
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().and_then(|m| m.parse().ok()).unwrap_or(0);
    Some((major, minor))
}

/// What compares the PAN-OS candidate configuration with the running one.
pub const PANOS_DIFF: &str = "show config diff";

/// What reads which administrators have changes in the PAN-OS candidate
/// configuration that are not committed yet. Read only.
pub const PANOS_PENDING: &str = "show config list admins";

/// The administrators a [`PANOS_PENDING`] answer names, or `None` where it
/// was refused or says nothing that can be read: a list of names, one to a
/// line, with or without the braces and entries the CLI prints XML in.
pub fn panos_pending(output: &str) -> Option<Vec<String>> {
    if refused(output).is_some() {
        return None;
    }
    let mut names = Vec::new();
    for l in output.lines() {
        // Configuration mode ends every answer with where in it the session
        // stands: `[edit]`, or `[edit shared]`.
        let place = l.trim();
        if place.starts_with("[edit") && place.ends_with(']') {
            continue;
        }
        let t = l.trim().trim_end_matches(';').trim_end_matches('{').trim();
        let t = t
            .strip_prefix("entry")
            .map(str::trim)
            .unwrap_or(t)
            .trim_matches('"');
        let t = t
            .strip_prefix("name")
            .map(|n| n.trim().trim_matches('"'))
            .unwrap_or(t);
        if t.is_empty() || t == "}" || t.eq_ignore_ascii_case("admins") {
            continue;
        }
        if !t
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.@\\".contains(c))
        {
            return None;
        }
        if !names.iter().any(|n: &String| n == t) {
            names.push(t.to_string());
        }
    }
    Some(names)
}

/// Reads whose changes are pending in the candidate, from configuration
/// mode (`in_config`) or from the operational prompt. A reply that cannot
/// be read is an error: nothing is committed, reverted or loaded on a
/// guess about whose changes those would be.
///
/// A saved file somebody loaded and has not committed names nobody in that
/// list (met on 10.2), so on a release with partial commits the list of
/// changes is read as well, which refuses to be read while one is loaded.
pub(crate) async fn panos_pending_read(
    cli: &mut Cli<'_, '_>,
    admin: &Admin,
    in_config: bool,
) -> Result<Vec<String>, String> {
    let run = if in_config { "run " } else { "" };
    let out = cli.run(&format!("{run}{PANOS_PENDING}")).await?;
    let names = panos_pending(&out).ok_or_else(|| format!("`{PANOS_PENDING}` could not be read, so whose changes are pending in the candidate configuration is not known"))?;
    if admin.partial {
        let out = cli.run(&format!("{run}{PANOS_CHANGES}")).await?;
        if panos_loaded(&out) {
            return Err(format!("`{PANOS_CHANGES}` says a saved configuration was loaded into the candidate and neither committed nor reverted; whoever loaded it has to do one of the two on the device first"));
        }
        if let Some(why) = refused(&out) {
            return Err(format!("`{PANOS_CHANGES}` could not be read ({why}), so whether a saved configuration was loaded into the candidate is not known"));
        }
    }
    Ok(names)
}

/// What lists the changes in the candidate.
pub const PANOS_CHANGES: &str = "show config list changes";

/// Whether a [`PANOS_CHANGES`] answer says a file is loaded: "Partial
/// operation is not allowed after a load operation."
fn panos_loaded(output: &str) -> bool {
    output
        .to_ascii_lowercase()
        .contains("after a load operation")
}

/// Reads, from configuration mode, that the candidate is the running
/// configuration: before a step that replaces or commits the whole of it.
pub(crate) async fn panos_untouched(cli: &mut Cli<'_, '_>) -> Result<(), String> {
    let out = cli.must(&format!("run {PANOS_DIFF}")).await?;
    if preview_lines(Platform::PanOs, &out).is_empty() {
        return Ok(());
    }
    Err(format!("`{PANOS_DIFF}` shows changes in the candidate configuration that this change did not make, and nobody approved those here. Commit or revert them on the device first"))
}

/// [`Cli::must`] for an answer that has to say it was done: PAN-OS words a
/// refusal in more ways than are known.
pub(crate) async fn panos_done(
    cli: &mut Cli<'_, '_>,
    command: &str,
    says: &str,
) -> Result<String, String> {
    let out = cli.must(command).await?;
    if out.to_ascii_lowercase().contains(says) {
        return Ok(out);
    }
    Err(format!(
        "`{command}` did not say it was done; the device said: {}",
        said_plainly(&out)
    ))
}

/// What an answer says, on one line.
fn said_plainly(out: &str) -> String {
    let words = out
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("[edit"))
        .collect::<Vec<_>>()
        .join(" / ");
    if words.is_empty() {
        "nothing".into()
    } else {
        words.chars().take(300).collect()
    }
}

/// What a lock that was taken says.
pub(crate) const LOCKED: &str = "acquired lock";

/// Why nothing is saved or pushed while this login has pending changes of
/// its own.
fn own_pending(admin: &Admin) -> String {
    format!(
        "`{PANOS_PENDING}` shows {} already has changes pending in the candidate configuration that this change did not make; committing this login's changes would commit those too, which nobody approved here. Commit or revert them on the device first",
        admin.name
    )
}

/// FortiOS's configuration save mode (`config system global`, `set
/// cfg-save`): every change saved as it is made (the default), saved only
/// by `execute cfg save`, or saved only by hand with the unit rebooting to
/// what was saved when a timer runs out first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CfgSave {
    Automatic,
    Manual,
    /// With the seconds `cfg-revert-timeout` gives, where it is set.
    Revert(Option<u32>),
}

/// The save mode a FortiOS running configuration (`show`) holds. `show`
/// leaves out a setting at its default, so a configuration without one is
/// in automatic mode. On a unit with virtual domains the block sits under
/// `config global`; anywhere else (under a domain's `config vdom`) it is
/// not the unit's.
pub fn fortios_cfg_save(running: &str) -> CfgSave {
    let (mut blocks, mut mode, mut timeout) = (Vec::<String>::new(), None, None);
    for l in running.lines().map(str::trim) {
        let words: Vec<&str> = l.split_whitespace().collect();
        let global = matches!(
            blocks
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .as_slice(),
            ["system global"] | ["global", "system global"]
        );
        match words.first().copied() {
            Some("config") => blocks.push(words[1..].join(" ").to_ascii_lowercase()),
            Some("end") => {
                blocks.pop();
            }
            Some("set") if global => match words.get(1).copied() {
                Some("cfg-save") => {
                    mode = words
                        .get(2)
                        .map(|m| m.trim_matches('"').to_ascii_lowercase())
                }
                Some("cfg-revert-timeout") => timeout = words.get(2).and_then(|t| t.parse().ok()),
                _ => {}
            },
            _ => {}
        }
    }
    match mode.as_deref() {
        Some("manual") => CfgSave::Manual,
        Some("revert") => CfgSave::Revert(timeout),
        _ => CfgSave::Automatic,
    }
}

/// What saves the running configuration of a device whose running
/// configuration is `running`, or `None` where a change is already saved
/// as it is made: [`Platform::save_command`], and on FortiOS `execute cfg
/// save` for a unit that saves only by hand.
pub fn save_command_in(platform: Platform, running: &str) -> Option<&'static str> {
    match platform {
        Platform::FortiOs => {
            (fortios_cfg_save(running) == CfgSave::Manual).then_some("execute cfg save")
        }
        p => p.save_command(),
    }
}

/// Why a FortiOS unit in `cfg-save revert` mode takes no change from
/// Corelens.
pub fn fortios_revert_refused(timeout: Option<u32>) -> String {
    let after = timeout
        .map(|t| format!("{t} seconds"))
        .unwrap_or_else(|| "the time `cfg-revert-timeout` gives".into());
    format!("the unit is in `cfg-save revert` mode: unless a change is saved within {after} of being made, the unit reboots to its saved configuration, an outage of the whole firewall, so Corelens makes no change on it. Set `cfg-save` to automatic or manual first")
}

/// Settings Fortinet's workspace-mode page lists as not changeable in a
/// configuration transaction: a whole block, or only the settings named
/// in it.
const FORTI_OUTSIDE_TRANSACTION: &[(&str, &[&str])] = &[
    ("system console", &[]),
    ("system resource-limits", &[]),
    ("system elbc", &[]),
    ("system npu", &[]),
    ("system np6", &[]),
    ("system vdom-property", &[]),
    ("system storage", &[]),
    (
        "system global",
        &[
            "split-port",
            "vdom-admin",
            "management-vdom",
            "wireless-mode",
            "internal-switch-mode",
        ],
    ),
    ("system settings", &["opmode"]),
    ("system wireless", &["mode"]),
];

/// Whether `typed` names the block `path`, each word in full or shortened.
fn shortened(typed: &[String], path: &str) -> bool {
    let full: Vec<&str> = path.split_whitespace().collect();
    typed.len() == full.len()
        && typed
            .iter()
            .zip(&full)
            .all(|(t, f)| t.len() >= 2 && f.starts_with(t.as_str()))
}

/// The first FortiOS line a change may not hold, and why: an `execute`,
/// which acts rather than configures and cannot sit in a transaction; a
/// setting a transaction cannot hold; and the save mode itself, which the
/// proposal read and the dialog stated.
pub fn fortios_refused_line(commands: &[String]) -> Option<String> {
    let mut open: Vec<String> = Vec::new();
    for line in commands {
        let words: Vec<String> = line
            .split_whitespace()
            .map(|w| w.trim_matches('"').to_ascii_lowercase())
            .collect();
        let Some(first) = words.first() else { continue };
        let shown = line.trim();
        match first.as_str() {
            "execute" => return Some(format!("`{shown}` runs a command rather than setting the configuration, and a configuration transaction holds only settings; propose only configuration lines")),
            "config" => {
                let path = words[1..].join(" ");
                // The unit completes a shortened word: what is refused by
                // its name is looked for under every spelling of it.
                let path = FORTI_OUTSIDE_TRANSACTION
                    .iter()
                    .map(|(p, _)| *p)
                    .chain(["system global"])
                    .find(|p| shortened(&words[1..], p))
                    .map_or(path, str::to_string);
                if FORTI_OUTSIDE_TRANSACTION.iter().any(|(p, only)| *p == path && only.is_empty()) {
                    return Some(format!("`config {path}` cannot be changed inside a configuration transaction (Fortinet's workspace mode), and Corelens changes FortiOS only in one; set it by hand"));
                }
                open.push(path);
            }
            "end" => {
                open.pop();
            }
            "set" | "unset" => {
                let (Some(path), Some(key)) = (open.last(), words.get(1)) else { continue };
                if path == "system global" && ["cfg-save", "cfg-revert-timeout"].iter().any(|k| key.len() >= 5 && k.starts_with(key.as_str())) {
                    return Some(format!("`{shown}` changes how the unit saves its configuration, which the proposal read and the dialog states; set it by hand"));
                }
                if FORTI_OUTSIDE_TRANSACTION.iter().any(|(p, only)| p == path && only.iter().any(|k| key.len() >= 3 && k.starts_with(key.as_str()))) {
                    return Some(format!("`{shown}` under `config {path}` cannot be changed inside a configuration transaction (Fortinet's workspace mode), and Corelens changes FortiOS only in one; set it by hand"));
                }
            }
            _ => {}
        }
    }
    None
}

/// What stands for a change's running configuration where reading all of
/// it would be wasteful: on FortiOS, whose whole `show` on a firewall with
/// many policies runs to tens of thousands of lines and most of a minute,
/// `show <path>` for each top-level block the change's lines open, after
/// `show system global`, which holds the save mode. The same lines give
/// the same reads, so what is read before a push and after it compare
/// block for block. `None`, the whole configuration, on every other
/// platform, and wherever the blocks are not known from the lines: a line
/// outside every block, an `end` with nothing open, a word that is not a
/// plain path word, and the virtual-domain contexts (`config vdom`,
/// `config global`), inside which a block cannot be shown from the top.
pub fn baseline_reads(platform: Platform, commands: &[String]) -> Option<Vec<String>> {
    if platform != Platform::FortiOs {
        return None;
    }
    let plain = |w: &str| {
        !w.is_empty()
            && w.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    };
    let mut reads = vec!["show system global".to_string()];
    let mut depth = 0usize;
    for line in commands.iter().flat_map(|c| c.lines()) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some(first) = words.first() else { continue };
        match *first {
            "config" => {
                if depth == 0 {
                    let path = &words[1..];
                    if path.is_empty()
                        || !path.iter().all(|w| plain(w))
                        || matches!(path[0], "vdom" | "global")
                    {
                        return None;
                    }
                    let read = format!("show {}", path.join(" "));
                    if !reads.contains(&read) {
                        reads.push(read);
                    }
                }
                depth += 1;
            }
            "end" => depth = depth.checked_sub(1)?,
            _ if depth == 0 => return None,
            _ => {}
        }
    }
    (reads.len() > 1).then_some(reads)
}

/// Blocks read one at a time, joined as `show` prints them: each in turn,
/// with the line ends of the rest of the procedure.
pub fn joined_blocks(parts: &[String]) -> String {
    let mut out = String::new();
    for p in parts {
        let p = p.replace("\r\n", "\n");
        let p = p.trim_end();
        if !p.is_empty() {
            out.push_str(p);
            out.push('\n');
        }
    }
    out
}

/// Whether a device said no: the refusals every reader already knows,
/// and the `error:` / `commit failed` of the commit-based platforms.
pub fn refused(output: &str) -> Option<String> {
    // What a device says beside a line it has taken is left out before the
    // refusals are looked for: both begin with `%`. Only the wordings
    // [`notice`] knows are left out; an `[OK]` at the end of a reply (a key
    // made, a configuration built) does not make any other `%` line one.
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
                || l.starts_with("error:")
                // PAN-OS: "Server error : Partial revert is not allowed."
                || l.starts_with("server error")
                || l.contains("commit failed")
                || l.contains("configuration check-out failed")
                || l.starts_with("validation error")
                || l.contains("command fail")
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
        Platform::Junos => junos_newest_commit(&lower)
            .map(|(entry, _)| entry.contains("commit confirmed") && entry.contains("rollback in")),
        Platform::CiscoIos => {
            if lower.contains("no rollback confirmed change pending") {
                Some(false)
            } else if lower.contains("timer type") || lower.contains("timer value") {
                Some(true)
            } else {
                None
            }
        }
        Platform::AristaEos => eos::pending(output),
        _ => None,
    }
}

/// When the revert timer waiting on an IOS device was started or last
/// reset, as `show archive config rollback timer` prints it: the line that
/// tells one timer from another started later.
pub fn timer_armed(output: &str) -> Option<String> {
    output
        .lines()
        .map(str::trim)
        .find(|l| l.to_ascii_lowercase().starts_with("time configured"))
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Whether the confirm timer a [`Platform::timer_status_command`] answer
/// shows waiting is the one change `id`, whose checkpoint this is, started:
/// on Junos the newest commit is the `commit confirmed` that change made,
/// told by its comment; on IOS the timer was started when the one read
/// right after the push was. `None` where the answer, or what was kept of
/// the push, cannot tell.
pub fn timer_is_ours(
    platform: Platform,
    checkpoint: &Checkpoint,
    output: &str,
    id: &str,
) -> Option<bool> {
    match (platform, checkpoint) {
        (Platform::Junos, Checkpoint::JunosConfirm { .. }) => junos_newest_is_ours(output, id),
        (
            Platform::CiscoIos,
            Checkpoint::Flash {
                armed: Some(at), ..
            },
        ) => timer_armed(output).map(|now| &now == at),
        (Platform::AristaEos, Checkpoint::EosSession { session, .. }) => eos::ours(output, session),
        (Platform::CiscoIosXr, cp @ Checkpoint::XrCommit { .. }) => xr_trial_newest(cp, output),
        _ => None,
    }
}

/// The minutes a confirm timer waiting has left, rounded up, where the
/// platform's status read says: the newest entry of Junos's commit log,
/// EOS's time left until the commit timer expires.
pub fn timer_minutes_left(platform: Platform, output: &str) -> Option<u32> {
    if platform == Platform::AristaEos {
        return eos::minutes_left(output);
    }
    if platform != Platform::Junos {
        return None;
    }
    let lower = output.to_ascii_lowercase();
    let (entry, _) = junos_newest_commit(&lower)?;
    let after = entry.split("rollback in").nth(1)?;
    let digits: String = after
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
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
    let comment = lines
        .next()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with(|c: char| c.is_ascii_digit()));
    Some((entry.trim(), comment))
}

/// Every entry of a Junos `show system commit`, newest first: its number,
/// the entry's line and the comment on the line under it, if it has one.
fn junos_commits(output: &str) -> Vec<(u32, &str, Option<&str>)> {
    let lines: Vec<&str> = output.lines().collect();
    let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let Some(n) = l
            .split_whitespace()
            .next()
            .and_then(|w| w.parse::<u32>().ok())
        else {
            continue;
        };
        if !l.contains(" by ") {
            continue;
        }
        let comment = lines
            .get(i + 1)
            .map(|c| c.trim())
            .filter(|c| !c.is_empty() && !c.starts_with(|ch: char| ch.is_ascii_digit()));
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
        return JunosBefore::Unknown(
            "`show system commit` lists no commit that can be read".into(),
        );
    }
    let named = |c: Option<&str>, comment: &str| {
        c.is_some_and(|c| c.trim_matches('"').eq_ignore_ascii_case(comment))
    };
    let confirmed = |e: &str| e.to_ascii_lowercase().contains("commit confirmed");
    let (ours, confirm) = (commit_comment(id), confirm_comment(id));
    let own: Vec<u32> = entries
        .iter()
        .filter(|(_, e, c)| confirmed(e) && named(*c, &ours))
        .map(|(n, _, _)| *n)
        .collect();
    let at = match own.as_slice() {
        [one] => *one,
        [] => return JunosBefore::Unknown(format!("`show system commit` lists no `commit confirmed` commented `{ours}`, the commit this change made")),
        _ => return JunosBefore::Unknown(format!("`show system commit` lists more than one `commit confirmed` commented `{ours}`, so which one this change made cannot be told")),
    };
    let own_confirm = |n: u32, e: &str, c: Option<&str>| {
        confirmed_by_corelens && n + 1 == at && !confirmed(e) && named(c, &confirm)
    };
    let newer = entries
        .iter()
        .filter(|(n, e, c)| *n < at && !own_confirm(*n, e, *c))
        .min_by_key(|(n, _, _)| *n);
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
    Some(
        entry.contains("commit confirmed")
            && comment.map(|c| c.trim_matches('"')) == Some(ours.as_str()),
    )
}

/// Whether a confirm timer waits on the device now, read in the session
/// about to start one: on Junos from inside `configure exclusive`, where no
/// other session can commit until this one leaves, and on IOS right before
/// the line that starts the revert timer. A commit or a timer started now
/// would keep what waits, which nobody approved here, so its sentence is
/// given back and nothing more is sent.
async fn waiting_now(cli: &mut Cli<'_, '_>, platform: Platform) -> Result<(), String> {
    let Some(command) = platform.timer_status_command() else {
        return Ok(());
    };
    let sent = if platform == Platform::Junos {
        format!("run {command}")
    } else {
        command.to_string()
    };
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
///
/// The informational wordings of IOS's own are taken from Cisco's
/// documentation, not from a device: the examples of `crypto key generate
/// rsa` and `crypto key generate ec keysize` in the IOS Security Command
/// Reference (`% The key modulus size is 2048 bits`, `% Generating 2048 bit
/// RSA keys, keys will be non-exportable...[OK]`, and the EC form), and the
/// VLAN configuration examples of the Catalyst configuration guides
/// (`% Applying VLAN changes may take few minutes.  Please wait...`), and
/// the first line of `show crypto key mypubkey rsa` in the same reference
/// (`% Key pair was generated at: …`).
fn notice(line: &str) -> bool {
    let t = line.trim();
    if !t.starts_with('%') {
        return false;
    }
    let l = t.to_ascii_lowercase();
    // `%LINK-3-UPDOWN: …`: a log message, whatever it says.
    let logged = t[1..].split_once(':').is_some_and(|(tag, _)| {
        let parts: Vec<&str> = tag.split('-').collect();
        parts.len() >= 3
            && parts[parts.len() - 2].len() == 1
            && parts[parts.len() - 2].bytes().all(|b| b.is_ascii_digit())
            && tag
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    });
    logged
        || l.starts_with("%warning")
        || l.starts_with("% warning")
        || l.contains("creating vlan")
        || l.starts_with("%portfast has been configured")
        || l.starts_with("% not all config may be removed")
        || l.starts_with("% the key modulus size is ")
        || generating_keys(&l)
        || l.starts_with("% applying vlan changes may take few minutes")
        || l.starts_with("% key pair was generated at:")
}

/// `% Generating 2048 bit RSA keys, keys will be non-exportable...`, and
/// the same for EC keys, with or without `[OK]` after it.
fn generating_keys(lower: &str) -> bool {
    let Some(rest) = lower.strip_prefix("% generating ") else {
        return false;
    };
    let mut w = rest.split_whitespace();
    w.next()
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        && w.next() == Some("bit")
        && matches!(w.next(), Some("rsa" | "ec"))
        && w.next().is_some_and(|k| k.starts_with("keys"))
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
    JunosConfirm {
        confirmed: bool,
    },
    FortiTransaction,
    PanOsFile(String),
    /// EOS: a copy of the running configuration on flash (`file`), and the
    /// configuration session the change was typed into and committed under
    /// its commit timer; `confirmed` once Corelens has committed it a
    /// second time.
    EosSession {
        file: String,
        session: String,
        confirmed: bool,
    },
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
    /// ASA: a copy of the running configuration on disk0. Not restored by
    /// Corelens: a rollback is the reverse lines.
    AsaDisk(String),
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
        Cli {
            wire,
            transcript: Vec::new(),
            config_reads: false,
        }
    }

    /// What the running configuration is read as on this session, where
    /// not the whole of it.
    pub fn baseline(&self) -> Option<Vec<String>> {
        self.wire.baseline().map(<[String]>::to_vec)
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
        self.transcript.push(Exchange {
            command,
            output: out.clone(),
        });
        Ok(out)
    }

    /// Whether the device's prompt says it is in a configuration mode.
    pub(super) fn configuring(&self) -> bool {
        self.wire.configuring()
    }

    /// One line of a change, typed in configuration mode. `told` is whether
    /// this device's prompt says so: where it does and the line has left
    /// that mode, nothing after it is typed, since it would run as a
    /// privileged command.
    pub(super) async fn change_line(&mut self, line: &str, told: bool) -> Result<(), String> {
        self.must(line).await?;
        if told && !self.configuring() {
            return Err(format!(
                "`{}` left configuration mode, so the lines after it were not typed",
                line.trim()
            ));
        }
        Ok(())
    }

    /// [`Cli::run`] with a time limit of its own in place of the session's.
    pub async fn run_within(
        &mut self,
        command: &str,
        limit: std::time::Duration,
    ) -> Result<String, String> {
        let command = self.sent(command);
        let out = self
            .wire
            .run_within(&command, limit)
            .await
            .map_err(|e| e.to_string())?;
        self.transcript.push(Exchange {
            command,
            output: out.clone(),
        });
        Ok(out)
    }

    pub(crate) async fn run_answering(
        &mut self,
        command: &str,
        answers: &[(&str, &[u8])],
    ) -> Result<String, String> {
        let command = self.sent(command);
        let out = self
            .wire
            .run_answering(&command, answers)
            .await
            .map_err(|e| e.to_string())?;
        self.transcript.push(Exchange {
            command,
            output: out.clone(),
        });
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

/// The names `crypto key generate rsa` lines make keys under: the one
/// after `label`, or, where none is named, the device's own name and domain,
/// which IOS names such a key after: as the change's lines before it set
/// them (`hostname`, `ip domain name`), or else as `running` has them. With
/// no domain name IOS refuses to make one without a label, so none is
/// listed for it. A line is read as IOS reads it shortened
/// ([`super::diff::crypto_spelled`]).
pub fn generated_key_labels(commands: &[String], running: &str) -> Vec<String> {
    let top = || running.lines().filter(|l| !l.starts_with([' ', '\t']));
    let mut host = top().find_map(sets_hostname).flatten();
    let mut domain = top().find_map(sets_domain).flatten();
    let mut out: Vec<String> = Vec::new();
    for line in commands {
        if let Some(h) = sets_hostname(line) {
            host = h;
            continue;
        }
        if let Some(d) = sets_domain(line) {
            domain = d;
            continue;
        }
        let w = super::diff::crypto_spelled(line);
        if !(w.len() >= 4 && w[..4] == ["crypto", "key", "generate", "rsa"]) {
            continue;
        }
        let named = w
            .iter()
            .position(|x| x == "label")
            .and_then(|i| w.get(i + 1))
            .cloned();
        let label = named.or_else(|| Some(format!("{}.{}", host.as_ref()?, domain.as_ref()?)));
        if let Some(l) = label {
            if !out.contains(&l) {
                out.push(l);
            }
        }
    }
    out
}

/// What a line does to the device's name: `Some(Some(name))` where it
/// sets one (`hostname SW1`, shortened as IOS takes it), `Some(None)` where
/// it takes it away, `None` where it is another line.
fn sets_hostname(line: &str) -> Option<Option<String>> {
    let w: Vec<&str> = line.split_whitespace().collect();
    let (no, w) = match w.split_first() {
        Some((n, rest)) if n.eq_ignore_ascii_case("no") => (true, rest),
        _ => (false, w.as_slice()),
    };
    let first = w.first()?.to_ascii_lowercase();
    if !(first.len() >= 4 && "hostname".starts_with(first.as_str())) {
        return None;
    }
    if no {
        return Some(None);
    }
    Some(w.get(1).map(|v| v.to_string()))
}

/// What a line does to the device's domain name: `ip domain name <name>`
/// or `ip domain-name <name>`, shortened as IOS takes them, and their `no`.
fn sets_domain(line: &str) -> Option<Option<String>> {
    let w: Vec<&str> = line.split_whitespace().collect();
    let (no, w) = match w.split_first() {
        Some((n, rest)) if n.eq_ignore_ascii_case("no") => (true, rest),
        _ => (false, w.as_slice()),
    };
    let lower: Vec<String> = w.iter().map(|x| x.to_ascii_lowercase()).collect();
    if lower.first().map(String::as_str) != Some("ip") {
        return None;
    }
    let second = lower.get(1)?;
    let at = if second.len() >= 8 && "domain-name".starts_with(second.as_str()) {
        2
    } else if second.len() >= 3
        && "domain".starts_with(second.as_str())
        && lower
            .get(2)
            .is_some_and(|n| n.len() >= 2 && "name".starts_with(n.as_str()))
    {
        3
    } else {
        return None;
    };
    if no {
        return Some(None);
    }
    Some(w.get(at).map(|v| v.to_string()))
}

/// What `show crypto key mypubkey rsa <label>` says of a key named `label`:
/// listed (`Key name: <label>`), not listed (IOS prints nothing for a name
/// it has no key under), or `None` where the reply is a refusal and says
/// neither. From the command's example in Cisco's IOS Security Command
/// Reference; not checked against a device.
pub fn key_listed(output: &str, label: &str) -> Option<bool> {
    if refused(output).is_some() {
        return None;
    }
    Some(output.lines().any(|l| {
        l.trim()
            .strip_prefix("Key name:")
            .is_some_and(|n| n.trim() == label)
    }))
}

/// Whether a change's lines would make a key under a name the device holds
/// a key under already, read on the device: IOS then asks whether to
/// replace that key, and a push never answers a question it was not
/// written for, so the change is stopped before anything is typed. Only
/// reads are sent.
pub async fn keys_already_there(
    cli: &mut Cli<'_, '_>,
    platform: Platform,
    commands: &[String],
    running: &str,
) -> Result<(), String> {
    if platform != Platform::CiscoIos {
        return Ok(());
    }
    for label in generated_key_labels(commands, running) {
        let read = format!("show crypto key mypubkey rsa {label}");
        let out = cli.run(&read).await?;
        match key_listed(&out, &label) {
            Some(false) => {}
            Some(true) => return Err(format!("a key named {label} is already on the device (`{read}` lists it), and making one under the same name makes IOS ask whether to replace it, a question Corelens never answers. Name the new key differently, or replace that key by hand")),
            None => return Err(format!("whether a key named {label} is already on the device could not be read (`{read}` was refused), and making one under a name already used makes IOS ask whether to replace it, a question Corelens never answers")),
        }
    }
    Ok(())
}

/// Whether an IOS configuration has `archive` with a `path`, which the
/// revert timer needs.
pub(crate) fn has_archive(running: &str) -> bool {
    super::diff::parse(running).lines.iter().any(|n| {
        n.text.eq_ignore_ascii_case("archive")
            && n.children
                .iter()
                .any(|c| c.text.to_ascii_lowercase().starts_with("path "))
    })
}

/// Whatever the platform keeps before a push, named for the change. When
/// the platform keeps a copy and the device has not said it was made, this
/// is an error and nothing may be pushed: the approval was for a change
/// with that copy to go back to. Nothing is deleted to make room for it,
/// and no question the copy asks is answered yes but the file name, which
/// is offered as the copy's own.
///
/// On PAN-OS `save config to` saves the candidate, and this login's own
/// pending changes in it would be committed with the change: whose changes
/// are pending is read first, in configuration mode, and where this login
/// has any, nothing is saved or pushed.
pub async fn prepare(
    cli: &mut Cli<'_, '_>,
    platform: Platform,
    id: &str,
    running: &str,
    admin: &Admin,
) -> Result<(Checkpoint, Vec<Exchange>), Failed> {
    let name = format!("corelens-{id}");
    let made: Result<Checkpoint, String> = match platform {
        Platform::CiscoIos => {
            let file = format!("flash:{name}.cfg");
            let command = format!("copy running-config {file}");
            // `n` to any one-key `[confirm]`: on a flash that is erased
            // before it is written, IOS asks "Erase flash: before copying?
            // [confirm]", and Enter erases every file on it.
            cli.run_answering(
                &command,
                &[("destination filename", b"\n"), ("[confirm]", b"n")],
            )
            .await
            .and_then(|out| copy_made(platform, &command, &out))
            .map(|_| Checkpoint::Flash {
                file,
                revert_timer: has_archive(running),
                armed: None,
            })
        }
        Platform::CiscoNxOs => {
            let command = format!("checkpoint {name}");
            cli.run(&command)
                .await
                .and_then(|out| copy_made(platform, &command, &out))
                .map(|_| Checkpoint::NxOs(name))
        }
        Platform::ArubaOsCx => {
            let command = format!("copy running-config checkpoint {name}");
            cli.run(&command)
                .await
                .and_then(|out| copy_made(platform, &command, &out))
                .map(|_| Checkpoint::AosCx(name))
        }
        Platform::CiscoAsa => {
            let file = format!("disk0:/{name}.cfg");
            let command = format!("copy running-config {file}");
            // ASA asks for the source and the destination, each offered as
            // typed; a file already there is overwritten only on a
            // `[confirm]`, which is answered no.
            cli.run_answering(
                &command,
                &[
                    ("source filename", b"\n"),
                    ("destination filename", b"\n"),
                    ("[confirm]", b"n"),
                ],
            )
            .await
            .and_then(|out| copy_made(platform, &command, &out))
            .map(|_| Checkpoint::AsaDisk(file))
        }
        Platform::Junos => Ok(Checkpoint::JunosConfirm { confirmed: false }),
        Platform::FortiOs => Ok(Checkpoint::FortiTransaction),
        Platform::PanOs => {
            let file = format!("{name}.xml");
            let command = format!("save config to {file}");
            let saved = async {
                cli.must("configure").await?;
                let pending = panos_pending_read(cli, admin, true).await?;
                if pending.iter().any(|n| n == &admin.name) {
                    return Err(own_pending(admin));
                }
                let out = cli.run(&command).await?;
                copy_made(platform, &command, &out)
            }
            .await;
            let _ = cli.run("exit").await;
            saved.map(|_| Checkpoint::PanOsFile(file))
        }
        Platform::AristaEos => {
            let file = format!("flash:{name}.cfg");
            let command = format!("copy running-config {file}");
            cli.run(&command)
                .await
                .and_then(|out| copy_made(platform, &command, &out))
                .map(|_| Checkpoint::EosSession {
                    file,
                    session: eos::session(id),
                    confirmed: false,
                })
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
        Platform::CiscoIos | Platform::CiscoAsa => "bytes copied",
        Platform::CiscoNxOs => "done",
        Platform::ArubaOsCx => "success",
        Platform::PanOs => "config saved to",
        Platform::AristaEos => "copy completed successfully",
        Platform::Junos | Platform::FortiOs | Platform::CiscoIosXr => return Ok(()),
    };
    if output.to_ascii_lowercase().contains(says) {
        return Ok(());
    }
    let printed = lines().collect::<Vec<_>>().join(" / ");
    Err(if printed.is_empty() {
        format!("`{command}` printed nothing that says the copy was made")
    } else {
        format!("`{command}` did not say the copy was made: {printed}")
    })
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
        Platform::CiscoIos | Platform::AristaEos => {
            "the copy of the running configuration on flash"
        }
        Platform::CiscoAsa => "the copy of the running configuration on disk0",
        Platform::PanOs => "the saved copy of the configuration",
        _ => "the checkpoint",
    };
    let lower = why.to_ascii_lowercase();
    let full = [
        "no space",
        "not enough space",
        "insufficient space",
        "disk full",
        "device full",
        "filesystem full",
    ]
    .iter()
    .any(|w| lower.contains(w));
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
/// start a timer and was given none sends nothing. `running` is the
/// configuration read right before it, which EOS's session diff is held to.
///
/// On PAN-OS the lines go into the candidate configuration, which every
/// administrator shares. A lock is taken first ([`Admin::lock`]), whose
/// changes are pending is read under it, and nothing is typed where this
/// login already has some, or, on a release that cannot commit one
/// administrator's changes alone, where anyone has. Only this login's
/// changes are committed, and a refused line reverts only this login's:
/// another administrator's pending changes are neither committed nor
/// discarded.
#[allow(clippy::too_many_arguments)]
pub async fn push(
    cli: &mut Cli<'_, '_>,
    platform: Platform,
    checkpoint: &mut Checkpoint,
    id: &str,
    commands: &[String],
    minutes: Option<u32>,
    admin: &Admin,
    running: &str,
) -> Result<Vec<Exchange>, Failed> {
    let no_timer =
        || "no device timer was set for this push before approval, so nothing was sent".to_string();
    let result: Result<(), String> = async {
        match platform {
            Platform::CiscoIos | Platform::CiscoNxOs | Platform::ArubaOsCx | Platform::CiscoAsa => {
                let enter = match &*checkpoint {
                    Checkpoint::Flash { revert_timer: true, .. } => {
                        let minutes = minutes.ok_or_else(no_timer)?;
                        waiting_now(cli, platform).await?;
                        format!("configure terminal revert timer {minutes}")
                    }
                    _ => "configure terminal".to_string(),
                };
                let before = cli.configuring();
                cli.must(&enter).await?;
                let told = !before && cli.configuring();
                for line in commands {
                    if let Err(e) = cli.change_line(line.trim_end(), told).await {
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
            Platform::FortiOs => fortios_transaction(cli, commands).await,
            Platform::PanOs => {
                panos_done(cli, &admin.lock(id), LOCKED).await.map_err(|e| format!("{LOCK_NOT_TAKEN}: {e}"))?;
                if let Err(e) = cli.must("configure").await {
                    let _ = cli.run(admin.unlock()).await;
                    return Err(e);
                }
                let pending = match panos_pending_read(cli, admin, true).await {
                    Ok(p) => p,
                    Err(e) => {
                        panos_leave(cli, admin).await;
                        return Err(format!("{e}, so nothing was typed"));
                    }
                };
                if pending.iter().any(|n| n == &admin.name) {
                    panos_leave(cli, admin).await;
                    return Err(own_pending(admin));
                }
                let others: Vec<&String> = pending.iter().filter(|n| *n != &admin.name).collect();
                if !admin.partial && !others.is_empty() {
                    panos_leave(cli, admin).await;
                    return Err(format!(
                        "this release cannot commit one administrator's changes alone or revert them alone, and `{PANOS_PENDING}` shows {} with changes pending in the candidate configuration, which a commit would commit too; nothing was typed",
                        others.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(", ")
                    ));
                }
                // Its commit is of the whole candidate.
                if !admin.partial {
                    if let Err(e) = panos_untouched(cli).await {
                        panos_leave(cli, admin).await;
                        return Err(format!("{e}; nothing was typed"));
                    }
                }
                for line in commands {
                    if let Err(e) = cli.must(line.trim()).await {
                        let reverted = cli.must(&admin.revert()).await;
                        panos_leave(cli, admin).await;
                        return Err(match reverted {
                            Ok(_) => e,
                            Err(r) => format!("{e}; and the lines typed before it are still in the candidate configuration ({r})"),
                        });
                    }
                }
                if let Err(e) = panos_commit(cli, &admin.commit()).await {
                    if !e.starts_with(COMMIT_UNANSWERED) {
                        let _ = cli.run(&admin.revert()).await;
                        panos_leave(cli, admin).await;
                    }
                    return Err(e);
                }
                cli.must("exit").await?;
                // A configuration lock outlives the commit; a commit lock
                // is given back by it.
                if !admin.partial {
                    let _ = cli.run(admin.unlock()).await;
                }
                Ok(())
            }
            Platform::AristaEos => {
                let minutes = minutes.ok_or_else(no_timer)?;
                if !matches!(checkpoint, Checkpoint::EosSession { .. }) {
                    return Err("no copy of the running configuration was kept on flash for this push, so nothing was sent".into());
                }
                eos::push(cli, id, commands, minutes, running).await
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

/// FortiOS lines typed in a configuration transaction of this session's
/// own and committed; a line or a commit refused aborts it, so nothing of
/// it is committed.
async fn fortios_transaction(cli: &mut Cli<'_, '_>, commands: &[String]) -> Result<(), String> {
    cli.must("execute config-transaction start").await?;
    for (n, line) in commands.iter().enumerate() {
        if let Err(e) = cli.must(line.trim()).await {
            // `execute` is taken only outside every `config` block: the
            // blocks still open are left first.
            for _ in 0..fortios_open_blocks(&commands[..n]) {
                let _ = cli.run("end").await;
            }
            let _ = cli.run("execute config-transaction abort").await;
            return Err(e);
        }
    }
    for _ in 0..fortios_open_blocks(commands) {
        if let Err(e) = cli.must("end").await {
            let _ = cli.run("execute config-transaction abort").await;
            return Err(e);
        }
    }
    // A commit refused leaves the transaction open, with this session's
    // lines in it: it is aborted, not left to expire.
    if let Err(e) = cli.must("execute config-transaction commit").await {
        let _ = cli.run("execute config-transaction abort").await;
        return Err(e);
    }
    Ok(())
}

/// How many FortiOS `config` blocks `lines` leave open: each is closed by
/// an `end`, which also closes an `edit` inside it.
fn fortios_open_blocks(lines: &[String]) -> usize {
    let mut open = 0usize;
    for l in lines {
        match l.split_whitespace().next() {
            Some("config") => open += 1,
            Some("end") => open = open.saturating_sub(1),
            _ => {}
        }
    }
    open
}

/// Leaves PAN-OS configuration mode and gives back the lock the push or
/// rollback took.
pub(crate) async fn panos_leave(cli: &mut Cli<'_, '_>, admin: &Admin) {
    let _ = cli.run("exit").await;
    let _ = cli.run(admin.unlock()).await;
}

/// How the reason of a PAN-OS commit that got no answer begins: it may
/// still be running on the device, and may yet commit what was typed.
pub const COMMIT_UNANSWERED: &str = "no answer came to the commit";

/// Commits on PAN-OS with `command`. A refusal is an error
/// as [`Cli::must`] gives it; no answer at all (the session dropped, or
/// [`crate::device_wait::commit`] ran out) is an error beginning [`COMMIT_UNANSWERED`],
/// after which nothing more is sent: the commit job may still be running,
/// and a revert or a read now would be taken against a candidate it is
/// about to commit.
pub(crate) async fn panos_commit(cli: &mut Cli<'_, '_>, command: &str) -> Result<String, String> {
    match cli.run_within(command, crate::device_wait::commit()).await {
        Err(e) => Err(format!(
            "{COMMIT_UNANSWERED} (`{command}`: {e}); the device may still be running it and may commit what was typed, so nothing was reverted and nothing more was sent"
        )),
        Ok(out) => match refused(&out) {
            Some(why) => Err(format!("`{command}` was refused: {why}")),
            None if out.to_ascii_lowercase().contains("committed successfully") => Ok(out),
            // Neither: it may have been committed or not.
            None => Err(format!(
                "{COMMIT_UNANSWERED} that says it was done (`{command}`; the device said: {}); it may have committed what was typed, so nothing was reverted and nothing more was sent",
                said_plainly(&out)
            )),
        },
    }
}

/// How a PAN-OS push whose lock could not be taken begins its reason.
pub const LOCK_NOT_TAKEN: &str = "the lock that keeps other administrators from committing while the lines are typed could not be taken";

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
    Ok(Checkpoint::XrCommit {
        before: ids.first().cloned(),
        ours: Vec::new(),
        confirmed: false,
    })
}

/// IOS XR's push: under `configure exclusive`, the newest commit read
/// again (none may have come in since it was recorded), the lines, the
/// target configuration's diff, and `commit confirmed` with the seconds
/// frozen at proposal. The session stays in configuration mode, its reads
/// sent with `do`: the trial commit belongs to it, and the device reverts
/// it once the session leaves. A refused line, or anything that could not
/// be read, discards the target configuration with `abort` before
/// anything is committed.
async fn xr_push(
    cli: &mut Cli<'_, '_>,
    checkpoint: &mut Checkpoint,
    commands: &[String],
    minutes: u32,
) -> Result<(), String> {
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
    if let Some(id) = cli
        .run(XR_NEWEST)
        .await
        .ok()
        .as_deref()
        .and_then(xr_commits)
        .and_then(|ids| ids.first().cloned())
        .filter(|id| Some(id) != before.as_ref())
    {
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
        if words
            .first()
            .is_some_and(|w| w.eq_ignore_ascii_case("sno."))
            && l.to_ascii_lowercase().contains("label/id")
        {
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
    let Checkpoint::XrCommit { ours, .. } = checkpoint else {
        return None;
    };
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
    if !output.lines().any(|l| {
        l.split_whitespace()
            .next()
            .is_some_and(|w| w.eq_ignore_ascii_case("sno."))
    }) {
        return Err(format!(
            "`{XR_ALARMS}` did not print the history as the device's reference shows it"
        ));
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
            return Err(format!(
                "`{XR_ALARMS}` lists an inconsistency event that is neither raised nor cleared: {}",
                l.trim()
            ));
        };
        let at = event_time(l).ok_or_else(|| {
            format!(
                "`{XR_ALARMS}` lists an inconsistency event whose time cannot be read: {}",
                l.trim()
            )
        })?;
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
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let words: Vec<String> = line
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect();
    let at = words.iter().position(|w| MONTHS.contains(&w.as_str()))?;
    let month = MONTHS.iter().position(|m| *m == words[at])? as u32 + 1;
    let day: u32 = words.get(at + 1)?.parse().ok()?;
    let year: u32 = words
        .iter()
        .find(|w| w.len() == 4 && w.bytes().all(|b| b.is_ascii_digit()))?
        .parse()
        .ok()?;
    let clock: Vec<u32> = words
        .iter()
        .find(|w| w.matches(':').count() == 2)?
        .split(':')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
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
    if !lines.by_ref().any(|l| {
        l.to_ascii_lowercase()
            .starts_with("current configuration session")
    }) {
        return Err(format!(
            "`{XR_SESSIONS}` did not print the list as the device's reference shows it"
        ));
    }
    Ok(lines.filter(|l| !l.starts_with('~')).count())
}

/// Makes a verified change stick where the platform waits to be told.
/// On Junos the confirming commit carries [`confirm_comment`] for change
/// `id`, so that where the device logs it, it is told from another
/// administrator's commit.
pub async fn confirm(
    cli: &mut Cli<'_, '_>,
    platform: Platform,
    checkpoint: &mut Checkpoint,
    id: &str,
) -> Result<Vec<Exchange>, Failed> {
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
            (
                Platform::AristaEos,
                Checkpoint::EosSession {
                    session, confirmed, ..
                },
            ) if !*confirmed => {
                eos::confirm(cli, session).await?;
                *confirmed = true;
                Ok(())
            }
            // In the session that made the trial commit, which is still in
            // configuration mode: `commit` confirms it. Where it fails the
            // session stays where it is, and what the device holds is read
            // from there.
            (
                Platform::CiscoIosXr,
                Checkpoint::XrCommit {
                    before,
                    ours,
                    confirmed,
                },
            ) if !*confirmed => {
                cli.must_typed("commit").await?;
                *confirmed = true;
                if let Some(id) = cli
                    .run(XR_NEWEST)
                    .await
                    .ok()
                    .as_deref()
                    .and_then(xr_commits)
                    .and_then(|ids| ids.first().cloned())
                {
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
    r.map(|_| transcript.clone())
        .map_err(|why| Failed { transcript, why })
}

/// The Junos commit that confirms change `id`'s `commit confirmed`.
pub fn confirm_command(id: &str) -> String {
    format!("commit comment \"{}\"", confirm_comment(id))
}

/// [`type_lines`] as `platform` takes reverse lines: on FortiOS in a
/// configuration transaction of their own, committed only once every line
/// is taken and aborted otherwise.
pub async fn type_lines_on(
    cli: &mut Cli<'_, '_>,
    platform: Platform,
    lines: &[String],
) -> Result<Vec<Exchange>, Failed> {
    if platform != Platform::FortiOs {
        return type_lines(cli, lines).await;
    }
    let typed = fortios_transaction(cli, lines).await;
    let transcript = cli.take();
    typed
        .map(|_| transcript.clone())
        .map_err(|why| Failed { transcript, why })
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
    typed
        .map(|_| transcript.clone())
        .map_err(|why| Failed { transcript, why })
}

/// The lines of a push that the device took before the one it refused,
/// read from the push's transcript: the lines are typed one by one in
/// their order, and the refused one is the last of them that was sent.
pub fn entered_before_refusal(commands: &[String], transcript: &[Exchange]) -> Vec<String> {
    let mut sent = 0;
    for e in transcript {
        if commands
            .get(sent)
            .is_some_and(|c| c.trim_end() == e.command || c.trim() == e.command)
        {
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
/// running configuration lacks with `-`, set in under its block; and
/// PAN-OS's `show config diff` once the saved file is loaded into the
/// candidate, which marks what the candidate holds and the running
/// configuration does not with `+`.
pub fn preview_command(platform: Platform, checkpoint: &Checkpoint) -> Option<String> {
    match (platform, checkpoint) {
        (Platform::CiscoIos, Checkpoint::Flash { file, .. }) => Some(format!(
            "show archive config differences {file} system:running-config"
        )),
        (Platform::PanOs, Checkpoint::PanOsFile(_)) => Some(PANOS_DIFF.into()),
        (Platform::AristaEos, Checkpoint::EosSession { file, .. }) => {
            Some(eos::preview_command(file))
        }
        _ => None,
    }
}

/// What a preview line's path starts with where the line is set in under a
/// block the preview does not show.
pub const UNSEEN_BLOCK: &str = "(a block the device's diff does not show)";

/// The marked lines of a preview, each as `(mark, path)`: the line itself
/// last, trimmed, and before it the lines of the blocks it is in, since
/// the same words under another block are another line.
///
/// IOS's contextual diff sets each line in under its block (` +description
/// …` under `interface …`), the block's own line printed above it without
/// a mark where only its lines differ, with one where the whole block does.
/// PAN-OS's `show config diff` is read the same way, with no `[edit …]`
/// line: a statement under the blocks it is in, or a `set` line whole.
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
    let short = (platform == Platform::PanOs).then(|| panos_text::short_diff(output));
    let output = short.as_deref().unwrap_or(output);
    if matches!(platform, Platform::Junos | Platform::PanOs) {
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
                let words: Vec<&str> = edit
                    .iter()
                    .chain(open.iter())
                    .map(String::as_str)
                    .chain(std::iter::once(text.as_str()))
                    .collect();
                out.push((m, vec![words.join(" ")]));
            }
        }
        return out;
    }
    // EOS's `diff` is unified: each mark in the first column, before the
    // line's own indent. Set after the indent, it reads as IOS's does.
    let unified;
    let output = if platform == Platform::AristaEos {
        unified = eos::as_marked_after_indent(output);
        unified.as_str()
    } else {
        output
    };
    // (indent, line) of the blocks open above the line being read.
    let mut open: Vec<(usize, String)> = Vec::new();
    for raw in output.lines() {
        let raw = raw.trim_end_matches('\r');
        let body = raw.trim_start();
        if body.is_empty() || body == "!" {
            continue;
        }
        // A new hunk of a unified diff: the blocks the last one showed are
        // not this one's.
        if platform == Platform::AristaEos && raw.starts_with("@@") {
            open.clear();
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
            // A line of EOS's diff set in under a block whose own line the
            // hunk's context does not show: which block it is in cannot be
            // told, so it is never taken for a line of the change's.
            if platform == Platform::AristaEos
                && depth > 0
                && open.first().is_none_or(|(d, _)| *d != 0)
            {
                path.insert(0, UNSEEN_BLOCK.to_string());
            }
            path.push(text.clone());
            out.push((m, path));
        }
        open.push((depth, text));
    }
    out
}

/// Saves the running configuration as the one the device starts with, by
/// `command`, the save the engineer approved ([`save_command_in`]).
pub async fn save(cli: &mut Cli<'_, '_>, command: &str) -> Result<Vec<Exchange>, Failed> {
    let cmd = command;
    let r = cli
        .run_answering(
            cmd,
            &[("destination filename", b"\n"), ("[confirm]", b"\n")],
        )
        .await
        .and_then(|out| match refused(&out) {
            Some(why) => Err(format!("`{cmd}` was refused: {why}")),
            None => Ok(()),
        });
    let transcript = cli.take();
    r.map(|_| transcript.clone())
        .map_err(|why| Failed { transcript, why })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortened_fortios_block_or_setting_is_refused_as_the_whole_word() {
        for l in [
            ["config sys glob", "set cfg-sav revert", "end"],
            ["conf system global", "set vdom-adm enable", "end"],
            ["config sys npu", "set x y", "end"],
        ] {
            let l: Vec<String> = l
                .iter()
                .map(|s| s.replacen("conf ", "config ", 1))
                .collect();
            assert!(fortios_refused_line(&l).is_some(), "{l:?}");
        }
        let fine: Vec<String> = ["config system global", "set hostname x", "end"]
            .map(String::from)
            .to_vec();
        assert!(fortios_refused_line(&fine).is_none());
    }

    #[test]
    fn no_procedure_claims_hardware_it_has_not_met() {
        for p in Platform::ALL {
            assert!(
                !p.verified_against_hardware(),
                "{p:?} claims hardware it has not met"
            );
        }
    }

    #[test]
    fn every_platform_the_live_reads_speak_but_one_takes_changes() {
        for (f, p) in [
            (Family::CiscoIos, Some(Platform::CiscoIos)),
            (Family::CiscoNxOs, Some(Platform::CiscoNxOs)),
            (Family::ArubaOsCx, Some(Platform::ArubaOsCx)),
            (Family::Junos, Some(Platform::Junos)),
            (Family::FortiOs, Some(Platform::FortiOs)),
            (Family::PanOs, Some(Platform::PanOs)),
            (Family::AristaEos, Some(Platform::AristaEos)),
            (Family::CiscoAsa, Some(Platform::CiscoAsa)),
            (Family::ArubaOsSwitch, None),
        ] {
            assert_eq!(Platform::from_family(f), p, "{f:?}");
        }
    }

    #[test]
    fn a_change_is_driven_only_on_a_platform_its_version_names() {
        let ios = "Cisco IOS Software, C2960X Software (C2960X-UNIVERSALK9-M), Version 15.2(4)E7, RELEASE SOFTWARE (fc2)\nSW1 uptime is 3 weeks";
        let xe = "Cisco IOS XE Software, Version 17.09.04a\nCisco IOS Software [Cupertino], C9800 Software (C9800_IOSXE-K9), Version 17.9.4a";
        for v in [ios, xe] {
            assert_eq!(
                identify(corelens_discover::dialect::family_of(v), v),
                Ok(Platform::CiscoIos),
                "{v}"
            );
        }
        let refused = |v: &str| identify(corelens_discover::dialect::family_of(v), v).unwrap_err();
        // XR is read as IOS by discovery, and driven with its own procedure.
        let xr = "Cisco IOS XR Software, Version 7.5.2";
        assert_eq!(
            identify(corelens_discover::dialect::family_of(xr), xr),
            Ok(Platform::CiscoIosXr)
        );
        assert!(
            refused("IOS XR fixture appliance").contains("IOS XR"),
            "a text that only resembles XR"
        );
        assert!(refused(
            "Active-image: flash://system/images/image_cbs_ros_3.1.1.7_release_cisco_signed.bin"
        )
        .contains("small-business"));
        assert!(
            refused("SG350-28 28-Port Gigabit Managed Switch, cisco").contains("small-business")
        );
        assert!(refused("Fixture Appliance OS 2.4\nBIOS version 1.0.7").contains("not recognised"));
        assert!(refused("Something nobody has met").contains("not recognised"));
        assert!(refused("Model                     : Cisco Firepower 1120 Threat Defense (77) Version 7.4.1 (Build 172)").contains("management center"));
        // An ASA is driven only where its text names the ASA software.
        assert!(identify(Family::CiscoAsa, "Firewall appliance, version 9")
            .unwrap_err()
            .contains("Cisco ASA"));
        assert!(
            refused("Arista CloudVision Portal").contains("Arista EOS"),
            "Arista named without EOS"
        );
        assert!(refused("vEOS-lab, no vendor named").contains("Arista EOS"));
        assert_eq!(
            identify(Family::Junos, "JUNOS 22.4R1.10"),
            Ok(Platform::Junos)
        );
        assert_eq!(Platform::supported(), "Cisco IOS / IOS-XE, Cisco NX-OS, Aruba AOS-CX, Junos, FortiOS, PAN-OS, Arista EOS, Cisco IOS XR, Cisco ASA");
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
            ("Arista DCS-7050SX3-48YC8\nHardware version: 11.00\nSoftware image version: 4.28.0F\nArchitecture: x86_64", Platform::AristaEos),
            ("Arista vEOS-lab\nSoftware image version: 4.28.0F", Platform::AristaEos),
            ("Arista vEOS", Platform::AristaEos),
            ("Cisco Adaptive Security Appliance Software Version 9.16(4)57\nDevice Manager Version 7.18(1)152", Platform::CiscoAsa),
        ] {
            assert_eq!(id(v), Ok(p), "{v}");
        }
        for (v, names) in [
            ("Unknown action 0", "FortiOS"),
            ("Command parse error before 'version'", "FortiOS"),
            (
                "Version: FortiSwitch-148F-FPOE v7.2.5,build0453,230606 (GA)",
                "FortiSwitch",
            ),
            ("cisco Nexus9000 C93180YC-EX chassis", "Cisco NX-OS"),
            ("Juniper Networks SRX-like appliance, firmware 1.0", "Junos"),
            (
                "hostname: M-FIXTURE\nmodel: Panorama\nsw-version: 10.2.4",
                "PAN-OS",
            ),
        ] {
            let why = id(v).unwrap_err();
            assert!(why.contains(names), "{v}: {why}");
        }
    }

    #[test]
    fn a_proposal_never_types_the_framing_the_procedure_types() {
        assert!(
            Platform::CiscoIos.framing("configure terminal")
                && Platform::CiscoIos.framing("conf t")
                && Platform::CiscoIos.framing("end")
        );
        assert!(!Platform::CiscoIos.framing("interface Gi1/0/1"));
        assert!(
            Platform::Junos.framing("commit") && Platform::Junos.framing("configure exclusive")
        );
        assert!(!Platform::Junos.framing("set interfaces ge-0/0/1 description X"));
    }

    #[test]
    fn a_timer_status_says_whether_a_confirm_is_still_waiting() {
        let pending = "0   2026-12-03 14:30:00 UTC by reader via cli commit confirmed, rollback in 5mins\n    corelens\n";
        assert_eq!(timer_pending(Platform::Junos, pending), Some(true));
        assert_eq!(timer_minutes_left(Platform::Junos, pending), Some(5));
        let confirmed = "0   2026-12-03 14:31:00 UTC by admin via cli\n    maintenance\n1   2026-12-03 14:30:00 UTC by reader via cli\n    corelens\n";
        assert_eq!(timer_pending(Platform::Junos, confirmed), Some(false));
        assert_eq!(
            timer_pending(Platform::Junos, "error: unknown command\n"),
            None
        );
        assert_eq!(
            timer_pending(
                Platform::CiscoIos,
                "%No Rollback Confirmed Change pending\n"
            ),
            Some(false)
        );
        assert_eq!(timer_pending(Platform::CiscoIos, "Time configured(or reset) : 14:30:00 UTC Thu Dec 3 2026\nTimer type: rollback timer\nTimer value: 5 min\n"), Some(true));
        assert_eq!(
            timer_pending(
                Platform::CiscoIos,
                "% Invalid input detected at '^' marker.\n"
            ),
            None
        );
        assert_eq!(Platform::CiscoNxOs.timer_status_command(), None);
        let eos = "Maximum number of completed sessions: 1\nMaximum number of pending sessions: 5\n  Name              State                    User    Terminal\n  -------------- ------------------------ ---------- --------\n  corelens-c1       pendingCommitTimer\n";
        assert_eq!(timer_pending(Platform::AristaEos, eos), Some(true));
        assert_eq!(
            timer_pending(Platform::AristaEos, "% Invalid input\n"),
            None
        );
        let ours = Checkpoint::EosSession {
            file: "flash:corelens-c1.cfg".into(),
            session: "corelens-c1".into(),
            confirmed: false,
        };
        assert_eq!(
            timer_is_ours(Platform::AristaEos, &ours, eos, "c1"),
            Some(true)
        );
        let theirs = Checkpoint::EosSession {
            file: "flash:corelens-c2.cfg".into(),
            session: "corelens-c2".into(),
            confirmed: false,
        };
        assert_eq!(
            timer_is_ours(Platform::AristaEos, &theirs, eos, "c2"),
            Some(false)
        );
        assert_eq!(timer_minutes_left(Platform::CiscoIos, eos), None);
    }

    // The note a `commit confirmed` leaves stays on its entry once it has
    // been confirmed or rolled back; only the newest entry says whether a
    // timer is waiting now.
    #[test]
    fn only_the_newest_commit_says_whether_a_timer_is_waiting() {
        let confirmed_since = "0   2026-12-03 14:31:00 UTC by admin via cli\n    maintenance\n1   2026-12-03 14:30:00 UTC by reader via cli commit confirmed, rollback in 5mins\n    corelens\n";
        assert_eq!(timer_pending(Platform::Junos, confirmed_since), Some(false));
        assert_eq!(timer_minutes_left(Platform::Junos, confirmed_since), None);
        let rolled_back = "0   2026-12-03 14:35:00 UTC by root via other\n1   2026-12-03 14:30:00 UTC by reader via cli commit confirmed, rollback in 5mins\n    corelens\n";
        assert_eq!(timer_pending(Platform::Junos, rolled_back), Some(false));
        let waiting = "0   2026-12-03 14:30:00 UTC by reader via cli commit confirmed, rollback in 3mins\n    corelens\n1   2026-12-03 14:20:00 UTC by admin via cli commit confirmed, rollback in 10mins\n";
        assert_eq!(timer_pending(Platform::Junos, waiting), Some(true));
        assert_eq!(timer_minutes_left(Platform::Junos, waiting), Some(3));
        assert_eq!(
            junos_newest_is_ours(waiting, "c1"),
            Some(false),
            "the bare comment names no change"
        );
        let mine = waiting.replace("    corelens\n1", "    corelens c1\n1");
        assert_eq!(junos_newest_is_ours(&mine, "c1"), Some(true));
        assert_eq!(
            junos_newest_is_ours(&mine, "c2"),
            Some(false),
            "another change's commit"
        );
        assert_eq!(junos_newest_is_ours(confirmed_since, "c1"), Some(false));
        assert_eq!(junos_newest_is_ours(rolled_back, "c1"), Some(false));
        assert_eq!(junos_newest_is_ours("error: unknown command\n", "c1"), None);
    }

    #[test]
    fn the_entry_before_a_change_s_own_commit_is_found_by_its_comment() {
        let ours = "0   2026-12-03 14:30:00 UTC by reader via cli commit confirmed, rollback in 5mins\n    corelens c1\n1   2026-12-03 14:20:00 UTC by admin via cli\n";
        assert_eq!(
            junos_before_own_commit(ours, "c1", false),
            JunosBefore::At(1)
        );
        assert_eq!(
            junos_before_own_commit(ours, "c1", true),
            JunosBefore::At(1)
        );
        // Its own confirm, logged as an entry, is rolled past.
        let confirmed = format!(
            "0   2026-12-03 14:31:00 UTC by reader via cli\n    {}\n{}",
            confirm_comment("c1"),
            ours.replace("\n1 ", "\n2 ").replacen("0 ", "1 ", 1)
        );
        assert_eq!(
            junos_before_own_commit(&confirmed, "c1", true),
            JunosBefore::At(2)
        );
        // The same entry where Corelens never sent the confirm is someone
        // else's commit, typed with the comment the dialog shows.
        assert!(matches!(
            junos_before_own_commit(&confirmed, "c1", false),
            JunosBefore::Since { at: 2, .. }
        ));
        // Nor is it the change's confirm where it is not right above the
        // change's commit: another commit came between.
        let between = format!("0   2026-12-03 14:32:00 UTC by reader via cli\n    {}\n1   2026-12-03 14:31:00 UTC by admin via cli\n    maintenance\n{}", confirm_comment("c1"), ours.replace("\n1 ", "\n3 ").replacen("0 ", "2 ", 1));
        assert!(matches!(
            junos_before_own_commit(&between, "c1", true),
            JunosBefore::Since { at: 3, .. }
        ));
        // Another change's confirm is not this change's.
        let theirs = confirmed.replace(&confirm_comment("c1"), &confirm_comment("c2"));
        assert!(matches!(
            junos_before_own_commit(&theirs, "c1", true),
            JunosBefore::Since { at: 2, .. }
        ));
        // Another administrator's commit after it is named.
        let after = format!(
            "0   2026-12-03 14:31:00 UTC by admin via cli\n    maintenance\n{}",
            ours.replace("\n1 ", "\n2 ").replacen("0 ", "1 ", 1)
        );
        assert_eq!(
            junos_before_own_commit(&after, "c1", true),
            JunosBefore::Since {
                at: 2,
                newer: "0 2026-12-03 14:31:00 UTC by admin via cli (maintenance)".into()
            }
        );
        // A commit confirmed carrying the confirm's comment is not a confirm.
        let forged = after.replace(
            "by admin via cli\n    maintenance",
            &format!(
                "by admin via cli commit confirmed, rollback in 5mins\n    {}",
                confirm_comment("c1")
            ),
        );
        assert!(matches!(
            junos_before_own_commit(&forged, "c1", true),
            JunosBefore::Since { at: 2, .. }
        ));
        // Not found, the bare comment, two of them, nothing readable.
        assert!(matches!(
            junos_before_own_commit(ours, "c2", true),
            JunosBefore::Unknown(_)
        ));
        assert!(matches!(
            junos_before_own_commit(&ours.replace("corelens c1", "corelens"), "c1", true),
            JunosBefore::Unknown(_)
        ));
        let twice = format!("{}2   2026-12-03 14:10:00 UTC by reader via cli commit confirmed, rollback in 5mins\n    corelens c1\n", ours);
        assert!(matches!(
            junos_before_own_commit(&twice, "c1", true),
            JunosBefore::Unknown(_)
        ));
        assert!(matches!(
            junos_before_own_commit("error: unknown command\n", "c1", true),
            JunosBefore::Unknown(_)
        ));
        // A commit without `commit confirmed` is not the change's own.
        let plain = ours.replace(" commit confirmed, rollback in 5mins", "");
        assert!(matches!(
            junos_before_own_commit(&plain, "c1", true),
            JunosBefore::Unknown(_)
        ));
    }

    // The layouts are those of the IOS XR command reference's examples.
    #[test]
    fn ios_xr_s_commit_list_alarms_and_sessions_are_read_or_not_told() {
        let list = "SNo. Label/ID    User      Line        Client      Time Stamp\n~~~~ ~~~~~~~~    ~~~~      ~~~~        ~~~~~~      ~~~~~~~~~~\n2    1000000009  lab       con0_RP0_C  CLI         02:40:08 UTC Sun Sep 26 2004\n1    1000000010  UNKNOWN   con0_RP1_C  Rollback    02:41:08 UTC Sun Sep 26 2004\n";
        assert_eq!(
            xr_commits(list),
            Some(vec!["1000000010".to_string(), "1000000009".to_string()]),
            "SNo. 1 is the newest"
        );
        assert_eq!(
            xr_commits("SNo. Label/ID    User      Line        Client      Time Stamp\n"),
            Some(Vec::new())
        );
        assert_eq!(
            xr_commits("% Invalid input detected at '^' marker.\n"),
            None
        );
        assert_eq!(xr_commits("something else\n"), None);
        let cp = Checkpoint::XrCommit {
            before: Some("1000000009".into()),
            ours: vec!["1000000010".into()],
            confirmed: false,
        };
        assert_eq!(xr_trial_newest(&cp, list), Some(true));
        assert_eq!(
            xr_trial_newest(
                &Checkpoint::XrCommit {
                    before: None,
                    ours: Vec::new(),
                    confirmed: false
                },
                list
            ),
            None,
            "no trial id seen"
        );

        let head = "Sno.  Event      Info                           Time Stamp\n~~~~  ~~~~~      ~~~~                           ~~~~~~~~~~\n";
        assert_eq!(xr_alarm_raised(head), Ok(false));
        let raised = format!(
            "{head}1     alarm      inconsistency alarm raised     Thu Jun 22 15:23:15 2006\n"
        );
        assert_eq!(xr_alarm_raised(&raised), Ok(true));
        let cleared = format!(
            "{raised}2     alarm      inconsistency alarm cleared    Thu Jun 22 15:30:00 2006\n"
        );
        assert_eq!(xr_alarm_raised(&cleared), Ok(false));
        // Listed newest first, the order of the lines says nothing: the
        // times do.
        let again = format!("{head}1     alarm      inconsistency alarm raised     Fri Jun 23 09:00:00 2006\n2     alarm      inconsistency alarm cleared    Thu Jun 22 15:30:00 2006\n");
        assert_eq!(xr_alarm_raised(&again), Ok(true));
        assert!(
            xr_alarm_raised(&format!(
                "{head}1     alarm      inconsistency alarm raised     sometime\n"
            ))
            .is_err(),
            "a time that cannot be read"
        );
        assert!(xr_alarm_raised("% Invalid input detected at '^' marker.\n").is_err());
        assert!(
            xr_alarm_raised("").is_err(),
            "an empty answer is not an empty history"
        );

        let sessions =
            "Current Configuration Session  Line       User     Date                     Lock\n";
        assert_eq!(xr_sessions(sessions), Ok(0));
        assert_eq!(xr_sessions(&format!("{sessions}00000050-001200bb-00000000     con0_5_CPU cisco    Fri Feb 16 17:23:47 2007\n")), Ok(1));
        assert!(xr_sessions("% Invalid input detected at '^' marker.\n").is_err());
        assert!(xr_sessions("").is_err());
    }

    #[test]
    fn pan_os_names_whose_changes_are_pending_and_whether_one_administrator_s_can_be_committed_alone(
    ) {
        assert_eq!(panos_pending(""), Some(Vec::new()));
        assert_eq!(
            panos_pending("admin2\nreader\nadmin2\n"),
            Some(vec!["admin2".to_string(), "reader".to_string()])
        );
        assert_eq!(
            panos_pending("admins {\n  entry name \"admin2\";\n}\n"),
            Some(vec!["admin2".to_string()])
        );
        assert_eq!(
            panos_pending("Unknown command: admins\nInvalid syntax.\n"),
            None,
            "a refusal says nothing about whose changes are pending"
        );
        assert_eq!(
            panos_pending("Server error : the candidate could not be read\n"),
            None,
            "nor does a sentence"
        );
        let info = "hostname: PA-FIXTURE\nmodel: PA-220\nsw-version: 10.2.4\n";
        assert_eq!(panos_release(info), Some((10, 2)));
        let admin = Admin::of(Platform::PanOs, "reader", info);
        assert!(admin.partial);
        assert_eq!(
            (admin.commit(), admin.revert(), admin.unlock()),
            (
                "commit partial admin reader".to_string(),
                "revert config partial admin reader".to_string(),
                "request commit-lock remove"
            )
        );
        assert_eq!(
            admin.lock("c1"),
            "request commit-lock add comment \"corelens c1\""
        );
        let old = Admin::of(Platform::PanOs, "reader", &info.replace("10.2.4", "7.1.0"));
        assert!(!old.partial);
        assert_eq!(
            (old.commit(), old.revert(), old.unlock()),
            (
                "commit".to_string(),
                "revert config".to_string(),
                "request config-lock remove"
            )
        );
        assert!(
            !Admin::of(Platform::PanOs, "reader", "model: PA-220\n").partial,
            "an unknown release is taken to have none"
        );
        let nine = Admin::of(Platform::PanOs, "reader", &info.replace("10.2.4", "9.1.12"));
        assert!(
            !nine.partial,
            "`revert config partial admin` is in the CLI from 10.0 on"
        );
        assert_eq!(
            (nine.revert(), nine.whole_candidate_locks("c1")),
            (
                "revert config".to_string(),
                vec!["request config-lock add comment \"corelens c1\"".to_string()]
            )
        );
        assert_eq!(
            admin.whole_candidate_locks("c1"),
            [
                "request commit-lock add comment \"corelens c1\"",
                "request config-lock add comment \"corelens c1\""
            ]
        );
        assert_eq!(
            (
                admin.whole_candidate_unlocks(false),
                admin.whole_candidate_unlocks(true)
            ),
            (
                vec!["request config-lock remove", "request commit-lock remove"],
                vec!["request config-lock remove"]
            )
        );
    }

    #[test]
    fn a_fortios_change_is_read_back_by_the_blocks_its_lines_open() {
        let lines = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            baseline_reads(
                Platform::FortiOs,
                &lines(&[
                    "config firewall policy",
                    "edit 5",
                    "config srcaddr",
                    "edit \"all\"",
                    "next",
                    "end",
                    "set action accept",
                    "next",
                    "end",
                    "config system interface",
                    "edit \"port5\"",
                    "set description \"LAB\"",
                    "next",
                    "end",
                    "config firewall policy",
                    "edit 6",
                    "end",
                ])
            ),
            Some(lines(&[
                "show system global",
                "show firewall policy",
                "show system interface",
            ]))
        );
        // Blocks left open at the end are closed by the procedure.
        assert_eq!(
            baseline_reads(
                Platform::FortiOs,
                &lines(&["config router static", "edit 1", "set gateway 192.0.2.1"])
            ),
            Some(lines(&["show system global", "show router static"]))
        );
        // Where the blocks are not known, the whole configuration.
        for l in [
            &["config vdom", "edit root", "config system interface"][..],
            &["config global", "config system global", "set timezone 1"],
            &["set description x"],
            &["config system interface", "end", "end"],
            &["config"],
            &["config system \"odd\""],
            &[],
        ] {
            assert_eq!(baseline_reads(Platform::FortiOs, &lines(l)), None, "{l:?}");
        }
        // Other platforms read their running configuration whole.
        assert_eq!(
            baseline_reads(
                Platform::CiscoIos,
                &lines(&["interface Gi1/0/5", "description x"])
            ),
            None
        );
    }

    #[test]
    fn blocks_read_one_at_a_time_read_as_the_configuration_does() {
        let joined = joined_blocks(&[
            "config system global\r\n    set hostname \"FGT\"\r\nend\r\n".to_string(),
            "config system interface\n    edit \"port5\"\n    next\nend\n\n".to_string(),
        ]);
        assert_eq!(
            joined,
            "config system global\n    set hostname \"FGT\"\nend\nconfig system interface\n    edit \"port5\"\n    next\nend\n"
        );
    }

    #[test]
    fn fortios_save_mode_is_read_from_the_running_configuration() {
        let global = |body: &str| {
            format!("config system global\n    set hostname \"FGT\"\n{body}end\nconfig system interface\n    edit \"port1\"\n        set cfg-save revert\n    next\nend\n")
        };
        assert_eq!(
            fortios_cfg_save(&global("")),
            CfgSave::Automatic,
            "left out at its default, and a setting of the same name elsewhere is not it"
        );
        assert_eq!(
            fortios_cfg_save(&global("    set cfg-save manual\n")),
            CfgSave::Manual
        );
        assert_eq!(
            fortios_cfg_save(&global(
                "    set cfg-save revert\n    set cfg-revert-timeout 600\n"
            )),
            CfgSave::Revert(Some(600))
        );
        assert_eq!(
            save_command_in(Platform::FortiOs, &global("    set cfg-save manual\n")),
            Some("execute cfg save")
        );
        assert_eq!(save_command_in(Platform::FortiOs, &global("")), None);
        assert_eq!(
            save_command_in(Platform::FortiOs, &global("    set cfg-save revert\n")),
            None
        );
        assert_eq!(
            save_command_in(Platform::CiscoIos, ""),
            Some("write memory")
        );
        assert!(fortios_revert_refused(Some(600)).contains("600 seconds"));
    }

    #[test]
    fn fortios_save_mode_is_read_under_config_global_on_a_multi_vdom_unit() {
        // With virtual domains on, `show` puts the unit's own settings under
        // `config global`, and each domain's under `config vdom`.
        let multi = |body: &str| {
            format!("config global\n    config system global\n        set hostname \"FGT\"\n{body}    end\n    config system interface\n        edit \"port1\"\n        next\n    end\nend\nconfig vdom\n    edit root\n        config system settings\n            set opmode nat\n        end\n    next\nend\n")
        };
        assert_eq!(
            fortios_cfg_save(&multi(
                "        set cfg-save revert\n        set cfg-revert-timeout 600\n"
            )),
            CfgSave::Revert(Some(600))
        );
        assert_eq!(
            fortios_cfg_save(&multi("        set cfg-save manual\n")),
            CfgSave::Manual
        );
        assert_eq!(fortios_cfg_save(&multi("")), CfgSave::Automatic);
        assert_eq!(
            save_command_in(Platform::FortiOs, &multi("        set cfg-save manual\n")),
            Some("execute cfg save")
        );
        // A block of the same name nested anywhere else is not the unit's.
        let elsewhere = "config vdom\n    edit root\n        config system global\n            set cfg-save revert\n        end\n    next\nend\n";
        assert_eq!(fortios_cfg_save(elsewhere), CfgSave::Automatic);
    }

    #[test]
    fn fortios_refuses_what_a_transaction_cannot_hold() {
        let lines = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            fortios_refused_line(&lines(&[
                "config system interface",
                "edit \"port5\"",
                "set description \"x\"",
                "next",
                "end"
            ])),
            None
        );
        assert!(fortios_refused_line(&lines(&[
            "config system console",
            "set output standard",
            "end"
        ]))
        .is_some_and(|w| w.contains("config system console")));
        assert!(fortios_refused_line(&lines(&[
            "config system global",
            "set timezone \"UTC\"",
            "set vdom-admin enable",
            "end"
        ]))
        .is_some_and(|w| w.contains("vdom-admin")));
        assert_eq!(
            fortios_refused_line(&lines(&[
                "config system global",
                "set timezone \"UTC\"",
                "end",
                "config system interface",
                "edit \"port1\"",
                "set mode static",
                "next",
                "end"
            ])),
            None,
            "`mode` is refused only under `config system wireless`"
        );
        assert!(
            fortios_refused_line(&lines(&["config system wireless", "set mode ac", "end"]))
                .is_some()
        );
        assert!(fortios_refused_line(&lines(&[
            "config system global",
            "set cfg-save automatic",
            "end"
        ]))
        .is_some_and(|w| w.contains("saves its configuration")));
        assert!(fortios_refused_line(&lines(&["execute batch start"])).is_some());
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
        assert!(
            refused("%LINK-3-UPDOWN: Interface GigabitEthernet1/0/5, changed state to down\n")
                .is_none()
        );
        // What is a refusal still is, beside a notice or alone.
        assert!(refused("% Invalid input detected at '^' marker.\n").is_some());
        assert!(refused("%Warning: something\n% Incomplete command.\n").is_some());
        assert!(refused("% Ambiguous command:  \"sw\"\n").is_some());
        assert!(
            refused("% VLAN 4095 is not allowed\n").is_some(),
            "a wording nobody listed is still a refusal"
        );
        assert!(refused("Command rejected: Gi1/0/5 is a dynamic port.\n").is_some());
    }

    // `crypto key generate rsa` prints what it is doing with the sign of a
    // refusal, and ends with `[OK]` once the key is made: read as refused,
    // the push stopped there with the key made and kept on the device, and
    // the record said nothing was left changed.
    #[test]
    fn what_ios_prints_while_it_makes_a_key_is_not_a_refusal() {
        let made = "The name for the keys will be: LAB-SSH-KEY\n\n% The key modulus size is 2048 bits\n% Generating 2048 bit RSA keys, keys will be non-exportable...\n[OK] (elapsed time was 22 seconds)\n";
        assert!(refused(made).is_none(), "{:?}", refused(made));
        // The same lines on a release that prints them run together.
        assert!(refused("% The key modulus size is 4096 bits\n% Generating 4096 bit RSA keys, keys will be exportable...[OK] (elapsed time was 81 seconds)\n").is_none());
        // Each wording alone, without the `[OK]` after it.
        assert!(refused("% The key modulus size is 2048 bits\n").is_none());
        assert!(
            refused("% Generating 2048 bit RSA keys, keys will be non-exportable...\n").is_none()
        );
        assert!(
            refused("% Generating 384 bit EC keys, keys will be non-exportable...\n").is_none()
        );
        assert!(
            refused("% Applying VLAN changes may take few minutes.  Please wait...\n").is_none()
        );
        // An `[OK]` at the end does not make a line the device refused on
        // the way a line taken: only the wordings above are notices.
        assert!(refused("% Some step the device names\n[OK]\n").is_some());
        assert!(refused("% The key modulus size is 2048 bits\n% Generating 2048 bit RSA keys, keys will be non-exportable...\n% Unable to save the key to private-config\n[OK] (elapsed time was 22 seconds)\n").is_some());
        assert!(refused(
            "Building configuration...\n% Invalid input detected at '^' marker.\n[OK]\n"
        )
        .is_some());
        // A refusal is still one, beside them or alone.
        assert!(refused("% Please define a domain-name first.\n").is_some());
        assert!(refused(
            "% The key modulus size is 2048 bits\n% Invalid input detected at '^' marker.\n"
        )
        .is_some());
        assert!(refused("% You already have RSA keys defined named LAB-SSH-KEY.\n").is_some());
        assert!(refused("% Generating keys failed\n").is_some());
    }

    // Making a key under a name the device already has a key under asks
    // whether to replace it, which a push never answers: the names a
    // change's lines make keys under are read first.
    #[test]
    fn the_names_a_change_makes_keys_under_and_whether_the_device_lists_them() {
        let running = "hostname ACCESS-SW1\nip domain name example.test\n";
        let lines: Vec<String> = [
            "crypto key generate rsa general-keys label LAB-SSH-KEY modulus 2048",
            "crypto key generate rsa modulus 2048",
            "ip ssh rsa keypair-name LAB-SSH-KEY",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            generated_key_labels(&lines, running),
            vec![
                "LAB-SSH-KEY".to_string(),
                "ACCESS-SW1.example.test".to_string()
            ]
        );
        // Shortened as a device takes it, the line makes the same key.
        let short: Vec<String> = vec!["cry key gen rsa mod 2048".into()];
        assert_eq!(
            generated_key_labels(&short, running),
            vec!["ACCESS-SW1.example.test".to_string()]
        );
        let short: Vec<String> = vec!["crypto key gen rsa gen lab LAB-SSH-KEY mod 2048".into()];
        assert_eq!(
            generated_key_labels(&short, running),
            vec!["LAB-SSH-KEY".to_string()]
        );
        // A name or domain the change sets before making the key is the
        // one the key is named after.
        let renamed: Vec<String> = [
            "hostname ACCESS-SW9",
            "ip domain name lab.test",
            "crypto key generate rsa modulus 2048",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            generated_key_labels(&renamed, "hostname ACCESS-SW1\n"),
            vec!["ACCESS-SW9.lab.test".to_string()]
        );
        let renamed: Vec<String> = [
            "hostn ACCESS-SW9",
            "ip domain-name lab.test",
            "crypto key generate rsa modulus 2048",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            generated_key_labels(&renamed, running),
            vec!["ACCESS-SW9.lab.test".to_string()]
        );
        // With no domain name IOS makes no key without a label, and says so.
        assert_eq!(
            generated_key_labels(&lines[1..2], "hostname ACCESS-SW1\n"),
            Vec::<String>::new()
        );
        let listed = "% Key pair was generated at: 10:15:30 UTC Mar 1 2026\nKey name: LAB-SSH-KEY\nKey type: RSA KEYS\n Storage Device: private-config\n Usage: General Purpose Key\n Key is not exportable.\n Key Data:\n  30820122 300D0609 2A864886 F70D0101 01050003 82010F00\n";
        assert_eq!(key_listed(listed, "LAB-SSH-KEY"), Some(true));
        assert_eq!(key_listed(listed, "LAB-SSH"), Some(false));
        assert_eq!(key_listed("", "LAB-SSH-KEY"), Some(false));
        assert_eq!(
            key_listed("% Invalid input detected at '^' marker.\n", "LAB-SSH-KEY"),
            None
        );
    }
}
