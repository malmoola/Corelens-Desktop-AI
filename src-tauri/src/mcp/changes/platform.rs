//! How each platform takes a change, and gives it back.
//!
//! One procedure per platform, the same five steps:
//!
//! | Platform | Before the push | Push | After verification | Rollback | Save |
//! | --- | --- | --- | --- | --- | --- |
//! | IOS / IOS-XE | `copy running-config flash:corelens-<id>.cfg`; with `archive` configured, `configure terminal revert timer` too | `configure terminal` … `end` | `configure confirm` (revert timer only) | `configure revert now` while unconfirmed, else `configure replace flash:… force`, else the reverse commands | `write memory` |
//! | NX-OS | `checkpoint corelens-<id>` | `configure terminal` … `end` | — | `rollback running-config checkpoint corelens-<id>`, else the reverse commands | `copy running-config startup-config` |
//! | AOS-CX | `copy running-config checkpoint corelens-<id>` | `configure terminal` … `end` | — | `checkpoint rollback corelens-<id>`, else the reverse commands | `write memory` |
//! | Junos | — | `configure exclusive`, the lines, `show \| compare`, `commit check`, `commit confirmed 5` | `commit` (confirms) | `rollback 1` + `commit`; unconfirmed, the device rolls back by itself after 5 minutes | already persistent |
//! | FortiOS | — | `execute config-transaction start`, the lines, `execute config-transaction commit` (abort on an error) | — | none once committed | already persistent |
//! | PAN-OS | `save config to corelens-<id>.xml` | `configure`, the lines, `commit` (`revert config` on an error) | — | `load config from corelens-<id>.xml` + `commit` | already persistent |
//!
//! **Built from vendor documentation**, as the dialect readers were: every
//! procedure has been run against Corelens's own simulator
//! ([`crate::mcp::fake_device`]) and none yet against hardware, and the
//! approval dialog says so. A device's own rollback is always tried first;
//! the reverse commands (computed from the snapshot and the configuration
//! read back after the push) are the fallback on the Cisco-style platforms.
//! Where a platform keeps a copy before the push and the copy cannot be
//! made, nothing is pushed, and nothing on the device is deleted to make
//! room for it.

use corelens_discover::dialect::Family;
use corelens_discover::ssh::Device;

/// How long Junos waits for a confirming commit before it rolls back.
pub const CONFIRM_MINUTES: u32 = 5;

/// The comment on the Junos commit a change makes.
pub const COMMIT_COMMENT: &str = "corelens";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Platform {
    CiscoIos,
    CiscoNxOs,
    ArubaOsCx,
    Junos,
    FortiOs,
    PanOs,
}

impl Platform {
    /// Every platform with a change procedure, in the order they are named.
    pub const ALL: [Platform; 6] = [Platform::CiscoIos, Platform::CiscoNxOs, Platform::ArubaOsCx, Platform::Junos, Platform::FortiOs, Platform::PanOs];

    /// The platforms a change can be made on, as a sentence lists them.
    pub fn supported() -> String {
        Platform::ALL.iter().map(|p| p.name()).collect::<Vec<_>>().join(", ")
    }

    pub fn from_family(f: Family) -> Option<Platform> {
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

    pub fn name(self) -> &'static str {
        match self {
            Platform::CiscoIos => "Cisco IOS / IOS-XE",
            Platform::CiscoNxOs => "Cisco NX-OS",
            Platform::ArubaOsCx => "Aruba AOS-CX",
            Platform::Junos => "Junos",
            Platform::FortiOs => "FortiOS",
            Platform::PanOs => "PAN-OS",
        }
    }

    /// An indented, `no`-negated configuration, which [`super::diff`] reads.
    pub fn cisco_like(self) -> bool {
        matches!(self, Platform::CiscoIos | Platform::CiscoNxOs | Platform::ArubaOsCx)
    }

    /// The command that prints the running configuration as text.
    pub fn running_command(self) -> &'static str {
        match self {
            Platform::CiscoIos | Platform::CiscoNxOs | Platform::ArubaOsCx => "show running-config",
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
            Platform::Junos | Platform::FortiOs | Platform::PanOs => None,
        }
    }

    /// What reads whether a confirm timer is still waiting, on the
    /// platforms that run one. Read only.
    pub fn timer_status_command(self) -> Option<&'static str> {
        match self {
            Platform::Junos => Some("show system commit"),
            Platform::CiscoIos => Some("show archive config rollback timer"),
            _ => None,
        }
    }

    /// The rollback, as the dialog states it before approval.
    pub fn rollback_plan(self) -> &'static str {
        match self {
            Platform::CiscoIos => "Snapshot copied to flash first, and nothing is pushed if it cannot be; rollback with configure replace (or the revert timer when archive is configured), else the reverse commands.",
            Platform::CiscoNxOs => "A checkpoint first, and nothing is pushed if it cannot be made; rollback to it, else the reverse commands.",
            Platform::ArubaOsCx => "A checkpoint first, and nothing is pushed if it cannot be made; rollback to it, else the reverse commands.",
            Platform::Junos => "Commit confirmed: unless Corelens confirms after verification, the device rolls back by itself after 5 minutes; rollback 1 any time.",
            Platform::FortiOs => "A configuration transaction, aborted on any error; there is no rollback once committed.",
            Platform::PanOs => "The configuration saved to a named file first, and nothing is pushed if it cannot be; rollback loads it and commits.",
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
        }
    }
}

/// The platform whose procedure drives a device, from the family its
/// version text was read as and that text itself, or what was seen
/// instead. The crawl reads anything that mentions "cisco" or "ios" as IOS,
/// which is the closest guess for reading it; a change is driven only on a
/// text that names IOS or IOS XE in as many words, so IOS XR, a
/// small-business switch or a `BIOS` line is refused rather than sent
/// IOS's procedure.
pub fn identify(family: Family, version: &str) -> Result<Platform, String> {
    let v = version.to_ascii_lowercase();
    let no_procedure = |what: &str| format!("its version text names {what}, which Corelens has no change procedure for");
    match family {
        Family::CiscoIos if corelens_discover::dialect::names_ios(version) => Ok(Platform::CiscoIos),
        Family::CiscoIos if v.contains("ios xr") || v.contains("ios-xr") || v.contains("iosxr") => Err(no_procedure("Cisco IOS XR")),
        Family::CiscoIos if small_business(&v) => Err(no_procedure("a Cisco small-business switch")),
        Family::CiscoIos | Family::Generic => Err("it was not recognised from its version text, and a change is made only on a platform the version names".into()),
        Family::CiscoAsa if v.contains("threat defense") => Err("its version text names Cisco Secure Firewall Threat Defense, which is changed from its management center, not from its command line".into()),
        f => Platform::from_family(f).ok_or_else(|| {
            let name = corelens_discover::dialect::all().find(|d| d.family() == f).map(|d| d.name()).unwrap_or("another platform");
            no_procedure(name)
        }),
    }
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

/// Whether the newest Junos commit is the `commit confirmed` this
/// procedure makes, which `rollback 1` undoes: `None` where the log says
/// nothing that can be told.
pub fn junos_newest_is_ours(output: &str) -> Option<bool> {
    let lower = output.to_ascii_lowercase();
    let (entry, comment) = junos_newest_commit(&lower)?;
    Some(entry.contains("commit confirmed") && comment == Some(COMMIT_COMMENT))
}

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
    /// IOS: a copy on flash, and whether the revert timer runs.
    Flash { file: String, revert_timer: bool },
    NxOs(String),
    AosCx(String),
    /// Junos: committed with a confirm timer; `confirmed` once Corelens
    /// has confirmed it.
    JunosConfirm { confirmed: bool },
    FortiTransaction,
    PanOsFile(String),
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

/// The few calls a procedure makes on a session.
pub struct Cli<'a> {
    device: &'a mut Device,
    pub transcript: Vec<Exchange>,
}

impl<'a> Cli<'a> {
    pub fn new(device: &'a mut Device) -> Cli<'a> {
        Cli { device, transcript: Vec::new() }
    }

    pub async fn run(&mut self, command: &str) -> Result<String, String> {
        let out = self.device.run(command).await.map_err(|e| e.to_string())?;
        self.transcript.push(Exchange { command: command.to_string(), output: out.clone() });
        Ok(out)
    }

    /// [`Cli::run`] with a time limit of its own in place of the session's.
    pub async fn run_within(&mut self, command: &str, limit: std::time::Duration) -> Result<String, String> {
        let out = self.device.run_within(command, limit).await.map_err(|e| e.to_string())?;
        self.transcript.push(Exchange { command: command.to_string(), output: out.clone() });
        Ok(out)
    }

    async fn run_answering(&mut self, command: &str, answers: &[(&str, &[u8])]) -> Result<String, String> {
        let out = self.device.run_answering(command, answers).await.map_err(|e| e.to_string())?;
        self.transcript.push(Exchange { command: command.to_string(), output: out.clone() });
        Ok(out)
    }

    /// Runs `command`, failing when the device refuses it.
    async fn must(&mut self, command: &str) -> Result<String, String> {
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

fn has_archive(running: &str) -> bool {
    super::diff::parse(running).lines.iter().any(|n| n.text.eq_ignore_ascii_case("archive") && n.children.iter().any(|c| c.text.to_ascii_lowercase().starts_with("path ")))
}

/// Whatever the platform keeps before a push, named for the change. When
/// the platform keeps a copy and it could not be made, this is an error and
/// nothing may be pushed: the approval was for a change with that copy to
/// go back to. Nothing is deleted to make room for it.
pub async fn prepare(cli: &mut Cli<'_>, platform: Platform, id: &str, running: &str) -> Result<(Checkpoint, Vec<Exchange>), Failed> {
    let name = format!("corelens-{id}");
    let made: Result<Checkpoint, String> = match platform {
        Platform::CiscoIos => {
            let file = format!("flash:{name}.cfg");
            let command = format!("copy running-config {file}");
            match cli.run_answering(&command, &[("destination filename", b"\n"), ("[confirm]", b"\n")]).await {
                Ok(out) => match refused(&out) {
                    None => Ok(Checkpoint::Flash { file, revert_timer: has_archive(running) }),
                    Some(why) => Err(format!("`{command}` was refused: {why}")),
                },
                Err(e) => Err(e),
            }
        }
        Platform::CiscoNxOs => cli.must(&format!("checkpoint {name}")).await.map(|_| Checkpoint::NxOs(name)),
        Platform::ArubaOsCx => cli.must(&format!("copy running-config checkpoint {name}")).await.map(|_| Checkpoint::AosCx(name)),
        Platform::Junos => Ok(Checkpoint::JunosConfirm { confirmed: false }),
        Platform::FortiOs => Ok(Checkpoint::FortiTransaction),
        Platform::PanOs => {
            let file = format!("{name}.xml");
            let saved = async {
                cli.must("configure").await?;
                cli.must(&format!("save config to {file}")).await
            }
            .await;
            let _ = cli.run("exit").await;
            saved.map(|_| Checkpoint::PanOsFile(file))
        }
    };
    let transcript = cli.take();
    match made {
        Ok(cp) => Ok((cp, transcript)),
        Err(why) => Err(Failed { transcript, why }),
    }
}

/// Why a change was not pushed when its platform's copy could not be made,
/// in words, with what the device said.
pub fn checkpoint_failed(platform: Platform, why: &str) -> String {
    let what = match platform {
        Platform::CiscoIos => "the copy of the running configuration on flash",
        Platform::PanOs => "the saved copy of the configuration",
        _ => "the checkpoint",
    };
    let lower = why.to_ascii_lowercase();
    let full = ["no space", "not enough space", "insufficient space", "disk full", "device full", "filesystem full"].iter().any(|w| lower.contains(w));
    let at_limit = matches!(platform, Platform::CiscoNxOs | Platform::ArubaOsCx) && ["maximum", "limit", "too many"].iter().any(|w| lower.contains(w));
    let hint = if full {
        match platform {
            Platform::CiscoIos => " The flash is full; Corelens deletes no file it did not make, so make room on it and propose the change again.",
            _ => " The device's storage is full; Corelens deletes no file it did not make, so make room on it and propose the change again.",
        }
    } else if at_limit {
        " The device already holds as many checkpoints as it keeps; Corelens deletes no checkpoint it did not make, so remove one and propose the change again."
    } else {
        ""
    };
    format!("{what} could not be made, so nothing was pushed; without it the change would have no copy to go back to.{hint} {why}")
}

/// The lines, in the platform's framing. A refused line stops the push
/// there, and whatever was half-entered is discarded where the platform
/// can.
pub async fn push(cli: &mut Cli<'_>, platform: Platform, checkpoint: &Checkpoint, commands: &[String]) -> Result<Vec<Exchange>, Failed> {
    let result: Result<(), String> = async {
        match platform {
            Platform::CiscoIos | Platform::CiscoNxOs | Platform::ArubaOsCx => {
                let enter = match checkpoint {
                    Checkpoint::Flash { revert_timer: true, .. } => format!("configure terminal revert timer {CONFIRM_MINUTES}"),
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
                cli.must("configure exclusive").await?;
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
                if let Err(e) = cli.must(&format!("commit confirmed {CONFIRM_MINUTES} comment \"{COMMIT_COMMENT}\"")).await {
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
        }
    }
    .await;
    let transcript = cli.take();
    match result {
        Ok(()) => Ok(transcript),
        Err(why) => Err(Failed { transcript, why }),
    }
}

/// Makes a verified change stick where the platform waits to be told.
pub async fn confirm(cli: &mut Cli<'_>, platform: Platform, checkpoint: &mut Checkpoint) -> Result<Vec<Exchange>, Failed> {
    let r: Result<(), String> = async {
        match (platform, &mut *checkpoint) {
            (Platform::CiscoIos, Checkpoint::Flash { revert_timer, .. }) if *revert_timer => {
                cli.must("configure confirm").await?;
                *revert_timer = false;
                Ok(())
            }
            (Platform::Junos, Checkpoint::JunosConfirm { confirmed }) if !*confirmed => {
                cli.must("configure exclusive").await?;
                let done = cli.must("commit").await;
                let _ = cli.run("exit").await;
                done?;
                *confirmed = true;
                Ok(())
            }
            _ => Ok(()),
        }
    }
    .await;
    let transcript = cli.take();
    r.map(|_| transcript.clone()).map_err(|why| Failed { transcript, why })
}

/// Puts the device back as it was before the push: its own mechanism
/// first, the reverse commands after that.
pub async fn rollback(cli: &mut Cli<'_>, platform: Platform, checkpoint: &Checkpoint, reverse: &[String]) -> Result<Vec<Exchange>, Failed> {
    let own: Result<(), String> = async {
        match (platform, checkpoint) {
            (Platform::CiscoIos, Checkpoint::Flash { file, revert_timer }) => {
                if *revert_timer && cli.must("configure revert now").await.is_ok() {
                    return Ok(());
                }
                let out = cli.run_answering(&format!("configure replace {file} force"), &[("[no]", b"yes\n"), ("[confirm]", b"\n")]).await?;
                match refused(&out) {
                    Some(why) => Err(why),
                    None => Ok(()),
                }
            }
            (Platform::CiscoNxOs, Checkpoint::NxOs(name)) => cli.must(&format!("rollback running-config checkpoint {name}")).await.map(|_| ()),
            (Platform::ArubaOsCx, Checkpoint::AosCx(name)) => cli.must(&format!("checkpoint rollback {name}")).await.map(|_| ()),
            (Platform::Junos, _) => {
                cli.must("configure exclusive").await?;
                let r = async {
                    cli.must("rollback 1").await?;
                    cli.must("commit").await.map(|_| ())
                }
                .await;
                let _ = cli.run("exit").await;
                r
            }
            (Platform::PanOs, Checkpoint::PanOsFile(file)) => {
                cli.must("configure").await?;
                let r = async {
                    cli.must(&format!("load config from {file}")).await?;
                    cli.must("commit").await.map(|_| ())
                }
                .await;
                let _ = cli.run("exit").await;
                r
            }
            (Platform::FortiOs, _) => Err("FortiOS keeps no copy to roll back to once a transaction is committed".into()),
            _ => Err("the device holds no copy to roll back to".into()),
        }
    }
    .await;
    if own.is_ok() {
        return Ok(cli.take());
    }
    if platform.cisco_like() && !reverse.is_empty() {
        let by_hand: Result<(), String> = async {
            cli.must("configure terminal").await?;
            for line in reverse {
                if let Err(e) = cli.must(line).await {
                    let _ = cli.run("end").await;
                    return Err(e);
                }
            }
            cli.must("end").await.map(|_| ())
        }
        .await;
        let transcript = cli.take();
        return by_hand.map(|_| transcript.clone()).map_err(|why| Failed { transcript, why });
    }
    let transcript = cli.take();
    Err(Failed { transcript, why: own.unwrap_err() })
}

/// Saves the running configuration as the one the device starts with.
pub async fn save(cli: &mut Cli<'_>, platform: Platform) -> Result<Vec<Exchange>, Failed> {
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
        assert!(refused("Cisco IOS XR Software, Version 7.5.2").contains("IOS XR"));
        assert!(refused("Active-image: flash://system/images/image_cbs_ros_3.1.1.7_release_cisco_signed.bin").contains("small-business"));
        assert!(refused("SG350-28 28-Port Gigabit Managed Switch, cisco").contains("small-business"));
        assert!(refused("Fixture Appliance OS 2.4\nBIOS version 1.0.7").contains("not recognised"));
        assert!(refused("Something nobody has met").contains("not recognised"));
        assert!(refused("Model                     : Cisco Firepower 1120 Threat Defense (77) Version 7.4.1 (Build 172)").contains("management center"));
        assert!(refused("Cisco Adaptive Security Appliance Software Version 9.18(3)").contains("Cisco ASA"));
        assert!(refused("Arista vEOS").contains("Arista EOS"));
        assert_eq!(identify(Family::Junos, "JUNOS 22.4R1.10"), Ok(Platform::Junos));
        assert_eq!(Platform::supported(), "Cisco IOS / IOS-XE, Cisco NX-OS, Aruba AOS-CX, Junos, FortiOS, PAN-OS");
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
        assert_eq!(junos_newest_is_ours(waiting), Some(true));
        assert_eq!(junos_newest_is_ours(confirmed_since), Some(false));
        assert_eq!(junos_newest_is_ours(rolled_back), Some(false));
        assert_eq!(junos_newest_is_ours("error: unknown command\n"), None);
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
