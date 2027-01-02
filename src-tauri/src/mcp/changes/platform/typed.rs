//! What a push types, line by line and in order, as the approval dialog
//! shows it: the commands that open and leave configuration mode, the
//! reads the procedure makes on the way, the change's own lines, and the
//! commit. It follows [`super::push`] on the way where every line is
//! taken; a refused line ends the push early and takes back what was
//! typed, which the dialog's safety net describes. The live tests hold the
//! two together against every fake device.
//!
//! And the trial at proposal: on Junos and IOS XR, whose configuration
//! mode edits a candidate and runs no operational command unless a line
//! asks for one with `run` or `do`, the change's lines are typed into the
//! candidate, the device's own diff of it is read, and the candidate is
//! discarded. Nothing is committed: a line the device refuses there is
//! found before anyone is asked to approve it. A line that could leave
//! the candidate or act outside it is never typed before approval, and the
//! trial is then not run. Arista EOS runs privileged commands from
//! configuration mode, so nothing is typed on it before approval.

use serde::{Deserialize, Serialize};

use super::{
    commit_comment, eos, fortios_open_blocks, refused, Admin, Cli, Exchange, Platform,
    PANOS_CHANGES, PANOS_DIFF, PANOS_PENDING, XR_NEWEST,
};

/// What a line of the push is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TypedKind {
    /// A read the procedure makes, which changes nothing.
    Read,
    /// Opens or leaves configuration mode, or takes or gives back a lock.
    Mode,
    /// One of the change's own lines.
    Line,
    /// Makes the lines take effect.
    Commit,
}

/// One line the push types.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedLine {
    pub text: String,
    pub kind: TypedKind,
}

fn line(kind: TypedKind, text: impl Into<String>) -> TypedLine {
    TypedLine {
        text: text.into(),
        kind,
    }
}

/// Every line the push of `commands` types on `platform`, in order, with
/// the device timer of `minutes` frozen at proposal.
pub fn typed(
    platform: Platform,
    id: &str,
    commands: &[String],
    minutes: Option<u32>,
    admin: &Admin,
) -> Vec<TypedLine> {
    use TypedKind::*;
    let mut out = Vec::new();
    let lines = |out: &mut Vec<TypedLine>, trim: fn(&str) -> &str| {
        out.extend(commands.iter().map(|c| line(Line, trim(c))));
    };
    match platform {
        Platform::CiscoIos | Platform::CiscoNxOs | Platform::ArubaOsCx | Platform::CiscoAsa => {
            match (platform, minutes) {
                (Platform::CiscoIos, Some(m)) => {
                    if let Some(read) = platform.timer_status_command() {
                        out.push(line(Read, read));
                    }
                    out.push(line(Mode, format!("configure terminal revert timer {m}")));
                }
                _ => out.push(line(Mode, "configure terminal")),
            }
            lines(&mut out, str::trim_end);
            out.push(line(Mode, "end"));
        }
        Platform::Junos => {
            out.push(line(Mode, "configure exclusive"));
            if let Some(read) = platform.timer_status_command() {
                out.push(line(Read, format!("run {read}")));
            }
            lines(&mut out, str::trim);
            out.push(line(Read, "show | compare"));
            out.push(line(Commit, "commit check"));
            out.push(line(
                Commit,
                format!(
                    "commit confirmed {} comment \"{}\"",
                    minutes.unwrap_or_default(),
                    commit_comment(id)
                ),
            ));
            out.push(line(Mode, "exit"));
        }
        Platform::FortiOs => {
            out.push(line(Mode, "execute config-transaction start"));
            lines(&mut out, str::trim);
            for _ in 0..fortios_open_blocks(commands) {
                out.push(line(Mode, "end"));
            }
            out.push(line(Commit, "execute config-transaction commit"));
        }
        Platform::PanOs => {
            out.push(line(Mode, admin.lock(id)));
            out.push(line(Mode, "configure"));
            out.push(line(Read, format!("run {PANOS_PENDING}")));
            if admin.partial {
                out.push(line(Read, format!("run {PANOS_CHANGES}")));
            } else {
                out.push(line(Read, format!("run {PANOS_DIFF}")));
            }
            lines(&mut out, str::trim);
            out.push(line(Commit, admin.commit()));
            out.push(line(Mode, "exit"));
            if !admin.partial {
                out.push(line(Mode, admin.unlock()));
            }
        }
        Platform::AristaEos => {
            out.push(line(Read, eos::SESSIONS));
            out.push(line(
                Mode,
                format!("configure session {}", eos::session(id)),
            ));
            lines(&mut out, str::trim_end);
            out.push(line(Read, "show session-config diffs"));
            out.push(line(Commit, eos::commit_timer(minutes.unwrap_or_default())));
        }
        Platform::CiscoIosXr => {
            out.push(line(Mode, "configure exclusive"));
            out.push(line(Read, format!("do {XR_NEWEST}")));
            lines(&mut out, str::trim_end);
            out.push(line(Read, "show commit changes diff"));
            out.push(line(
                Commit,
                format!(
                    "commit confirmed {}",
                    minutes.unwrap_or_default().saturating_mul(60)
                ),
            ));
            out.push(line(Read, format!("do {XR_NEWEST}")));
        }
    }
    out
}

/// What the trial at proposal found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trial {
    /// The read whose reply is the device's own diff of the candidate.
    pub command: String,
    /// That reply, through the gate; empty where the trial did not get
    /// that far.
    pub diff: String,
    /// Why there is no diff, where there is none: the trial could not be
    /// started, or the device refused a line.
    pub note: String,
    /// Everything sent in the trial and what came back, through the gate.
    pub exchanges: Vec<Exchange>,
}

/// How the trial ended.
pub enum TrialEnd {
    /// The device took every line; its diff is in the trial.
    Took,
    /// The device refused this line (as typed) for this reason. Nothing was
    /// committed and the candidate was discarded.
    Refused { line: String, why: String },
    /// The trial could not be run; the change is proposed without it.
    NotRun(String),
}

/// Whether `platform` has a candidate configuration the trial can use.
pub fn has_trial(platform: Platform) -> bool {
    matches!(platform, Platform::Junos | Platform::CiscoIosXr)
}

/// The line that opens the candidate, the read of its diff, and the lines
/// that discard it and leave.
pub fn trial_frame(
    platform: Platform,
) -> Option<(&'static str, &'static str, &'static [&'static str])> {
    match platform {
        Platform::Junos => Some((
            "configure exclusive",
            "show | compare",
            &["rollback 0", "exit"],
        )),
        Platform::CiscoIosXr => Some((
            "configure exclusive",
            "show commit changes diff",
            &["abort"],
        )),
        _ => None,
    }
}

/// The IOS XR command a line's first word stands for, where it is one that
/// runs a command, leaves configuration mode, commits, discards, loads or
/// writes rather than configures. XR takes any prefix only one command
/// begins with (`commi` for commit, `ab` for abort), so any prefix counts.
pub fn xr_action(first: &str) -> Option<&'static str> {
    const ACTS: [&str; 18] = [
        "do",
        "run",
        "exit",
        "end",
        "abort",
        "commit",
        "root",
        "quit",
        "admin",
        "clear",
        "load",
        "rollback",
        "configure",
        "save",
        "delete",
        "copy",
        "reload",
        "terminal",
    ];
    let first = first.trim().to_ascii_lowercase();
    if first.is_empty() {
        return None;
    }
    ACTS.into_iter().find(|act| act.starts_with(first.as_str()))
}

/// Why `line` is not typed before approval, where it is not: on Junos
/// only the statements that edit the candidate, and on IOS XR nothing that
/// runs a command, leaves configuration mode, commits or discards.
/// Whether the line has a `|` outside quotes: what follows one can write a
/// file, on the device or elsewhere. A quote after a backslash is part of
/// the text it stands in, and a text that is not closed runs on into the
/// next line, where nothing could be told of it, so that is one too.
pub fn piped(line: &str) -> bool {
    let (mut quoted, mut chars) = (false, line.chars());
    while let Some(c) = chars.next() {
        match c {
            '\\' if quoted => {
                chars.next();
            }
            '"' => quoted = !quoted,
            '|' if !quoted => return true,
            _ => {}
        }
    }
    // And as one that gives a backslash no meaning would read it.
    quoted || line.split('"').step_by(2).any(|out| out.contains('|'))
}

pub fn not_for_trial(platform: Platform, line: &str) -> Option<String> {
    let l = line.trim().to_ascii_lowercase();
    let words: Vec<&str> = l.split_whitespace().collect();
    let first = *words.first()?;
    let refused = match platform {
        Platform::Junos => {
            const EDITS: [&str; 10] = [
                "set",
                "delete",
                "deactivate",
                "activate",
                "insert",
                "rename",
                "annotate",
                "edit",
                "protect",
                "unprotect",
            ];
            let moves = matches!(first, "up" | "top")
                && (words.len() == 1
                    || (first == "up" && words.len() == 2 && words[1].parse::<u8>().is_ok()));
            !(EDITS.contains(&first) || moves) || piped(&l)
        }
        // IOS XR takes any prefix only one command begins with (`commi`
        // for commit, `ab` for abort), so a first word that begins any of
        // these is refused, however short.
        Platform::CiscoIosXr => xr_action(first).is_some() || "show".starts_with(first),
        _ => true,
    };
    refused.then(|| format!("`{}` is not typed before approval", line.trim()))
}

/// Types `commands` into the candidate configuration, reads the device's
/// diff of it, and discards it. Never commits.
pub async fn trial(
    cli: &mut Cli<'_, '_>,
    platform: Platform,
    commands: &[String],
) -> (TrialEnd, String) {
    let Some((open, diff, discard)) = trial_frame(platform) else {
        return (
            TrialEnd::NotRun("nothing is typed on this platform before approval".into()),
            String::new(),
        );
    };
    if let Some(why) = commands.iter().find_map(|c| not_for_trial(platform, c)) {
        return (TrialEnd::NotRun(why), String::new());
    }
    if let Err(e) = cli.must(open).await {
        return (
            TrialEnd::NotRun(format!(
                "the candidate configuration could not be opened: {e}"
            )),
            String::new(),
        );
    }
    let mut end = TrialEnd::Took;
    let mut shown = String::new();
    for c in commands {
        let typed = if platform == Platform::Junos {
            c.trim()
        } else {
            c.trim_end()
        };
        match cli.run(typed).await {
            Ok(out) => {
                if let Some(why) = refused(&out) {
                    end = TrialEnd::Refused {
                        line: typed.to_string(),
                        why,
                    };
                    break;
                }
            }
            Err(e) => {
                end =
                    TrialEnd::NotRun(format!("the session ended while the lines were typed: {e}"));
                break;
            }
        }
    }
    if matches!(end, TrialEnd::Took) {
        match cli.run(diff).await {
            Ok(out) => match refused(&out) {
                Some(why) => end = TrialEnd::NotRun(format!("`{diff}` was refused: {why}")),
                None => shown = out,
            },
            Err(e) => end = TrialEnd::NotRun(format!("`{diff}` could not be read: {e}")),
        }
    }
    for leave in discard {
        let _ = cli.run(leave).await;
    }
    (end, shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_junos_line_with_a_pipe_is_not_typed() {
        assert!(
            not_for_trial(Platform::Junos, "set system host-name x | save /var/tmp/x").is_some()
        );
        assert!(not_for_trial(
            Platform::Junos,
            "set interfaces ge-0/0/1 description \"a | b\""
        )
        .is_none());
        for line in [
            r#"set interfaces ge-0/0/1 description "a\"" | save /var/tmp/x"#,
            r#"set interfaces ge-0/0/1 description "a\" | save /var/tmp/x"#,
            r#"set interfaces ge-0/0/1 description "a"#,
            r#"b" | save "/var/tmp/x"#,
        ] {
            assert!(not_for_trial(Platform::Junos, line).is_some(), "{line}");
        }
        for line in [
            r#"set interfaces ge-0/0/1 description "the \"west\" wing""#,
            r#"set interfaces ge-0/0/1 description "5\" cable""#,
        ] {
            assert!(not_for_trial(Platform::Junos, line).is_none(), "{line}");
        }
    }

    fn admin() -> Admin {
        Admin::of(Platform::PanOs, "reader", "sw-version: 10.2.4\n")
    }

    #[test]
    fn every_platform_types_its_lines_between_opening_and_committing() {
        let commands = vec!["first line".to_string(), "second line".to_string()];
        for platform in [
            Platform::CiscoIos,
            Platform::CiscoNxOs,
            Platform::ArubaOsCx,
            Platform::CiscoAsa,
            Platform::Junos,
            Platform::FortiOs,
            Platform::PanOs,
            Platform::AristaEos,
            Platform::CiscoIosXr,
        ] {
            let t = typed(platform, "c1", &commands, Some(5), &admin());
            let own: Vec<&str> = t
                .iter()
                .filter(|l| l.kind == TypedKind::Line)
                .map(|l| l.text.as_str())
                .collect();
            assert_eq!(own, ["first line", "second line"], "{platform:?}");
            let first = t.iter().position(|l| l.kind == TypedKind::Line).unwrap();
            assert!(
                t[..first].iter().any(|l| l.kind == TypedKind::Mode),
                "{platform:?} opens configuration mode first: {t:?}"
            );
            assert!(
                t[first..]
                    .iter()
                    .any(|l| matches!(l.kind, TypedKind::Commit | TypedKind::Mode)),
                "{platform:?} commits or leaves after the lines: {t:?}"
            );
        }
    }

    #[test]
    fn the_timer_frozen_at_proposal_is_the_one_typed() {
        let c = vec!["x".to_string()];
        let text = |p| {
            typed(p, "c1", &c, Some(4), &admin())
                .into_iter()
                .map(|l| l.text)
                .collect::<Vec<_>>()
        };
        assert!(text(Platform::CiscoIos).contains(&"configure terminal revert timer 4".to_string()));
        assert!(text(Platform::Junos)
            .contains(&"commit confirmed 4 comment \"corelens c1\"".to_string()));
        assert!(text(Platform::CiscoIosXr).contains(&"commit confirmed 240".to_string()));
        assert!(text(Platform::AristaEos).contains(&"commit timer 00:04:00".to_string()));
        // IOS without the archive the revert timer needs: no timer.
        let plain = typed(Platform::CiscoIos, "c1", &c, None, &admin());
        assert_eq!(plain[0].text, "configure terminal");
    }

    #[test]
    fn only_junos_and_ios_xr_are_tried_and_nothing_there_commits() {
        for p in [Platform::Junos, Platform::CiscoIosXr] {
            assert!(has_trial(p));
            let (open, read, leave) = trial_frame(p).unwrap();
            for l in std::iter::once(open)
                .chain([read])
                .chain(leave.iter().copied())
            {
                assert!(!l.trim_start().starts_with("commit"), "{p:?}: {l}");
            }
        }
        for p in [
            Platform::CiscoIos,
            Platform::CiscoNxOs,
            Platform::ArubaOsCx,
            Platform::CiscoAsa,
            Platform::FortiOs,
            Platform::PanOs,
            Platform::AristaEos,
        ] {
            assert!(!has_trial(p), "{p:?}");
            assert!(trial_frame(p).is_none());
        }
    }

    /// A line that would run an operational command, leave the candidate,
    /// commit, load or discard it is never typed before approval.
    #[test]
    fn a_line_that_acts_outside_the_candidate_is_not_tried() {
        for l in [
            "run request system reboot",
            "exit configuration-mode",
            "quit",
            "commit",
            "load override terminal",
            "rollback 1",
            "save /var/tmp/x",
            "top run show version",
            "up run show version",
            "request system reboot",
        ] {
            assert!(not_for_trial(Platform::Junos, l).is_some(), "{l}");
        }
        for l in [
            "set interfaces ge-0/0/1 description uplink",
            "delete vlans OLD",
            "edit protocols ospf",
            "up",
            "up 2",
            "top",
            "deactivate interfaces ge-0/0/2",
        ] {
            assert!(not_for_trial(Platform::Junos, l).is_none(), "{l}");
        }
        for l in [
            "do reload",
            "run rm -rf /",
            "exit",
            "end",
            "abort",
            "commit",
            "root",
            "admin",
            "clear",
            "load disk0:x.cfg",
            "rollback configuration last 1",
            "commi",
            "commi best-effort",
            "comm",
            "ab",
            "abo",
            "ex",
            "en",
            "ru ls",
            "confi",
            "sav configuration disk0:/x",
            "del /noprompt disk0:x",
            "rol configuration last 1",
            "d",
        ] {
            assert!(not_for_trial(Platform::CiscoIosXr, l).is_some(), "{l}");
        }
        for l in [
            "interface GigabitEthernet0/0/0/1",
            " description uplink",
            "router ospf 1",
            "domain name example.net",
            "end-policy",
            "community-set LAB",
            "logging 192.0.2.10",
        ] {
            assert!(not_for_trial(Platform::CiscoIosXr, l).is_none(), "{l}");
        }
        assert!(not_for_trial(Platform::AristaEos, "hostname x").is_some());
    }
}
