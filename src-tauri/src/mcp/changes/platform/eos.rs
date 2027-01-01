//! Arista EOS: a change in a configuration session of its own.
//!
//! Before the push, a copy of the running configuration on flash,
//! `copy running-config flash:corelens-<id>.cfg`. Then `show configuration
//! sessions` is read: nothing is opened while another session is left
//! pending (a session's commit replaces the running configuration with
//! what the session holds, so committing one beside another undoes one of
//! them) or waits on its commit timer, or where the read says neither. The
//! lines are typed into `configure session corelens-<id>`, the device's own
//! `show session-config diffs` is read, and the session is aborted, with
//! nothing committed, where it shows a line the change's lines do not
//! account for. It is committed with `commit timer hh:mm:ss`, which the
//! device takes back by itself when the timer runs out unless the session
//! is committed a second time, `configure session corelens-<id> commit`,
//! which is the confirm. A refused line aborts the session (`abort`), and
//! nothing reaches the running configuration.
//!
//! A rollback is one of: while the timer still waits, `configure session
//! corelens-<id> abort`, which puts back the configuration from before the
//! session's commit; once it is settled, `configure replace` from the copy
//! on flash. Either restores a whole configuration, so the device's
//! `diff running-config flash:corelens-<id>.cfg` is read first and nothing
//! is restored where it shows more than the change. The save is `write
//! memory`, an approval of its own.
//!
//! **Built from documentation**: the session commands, `commit timer`,
//! the second commit and `show configuration sessions` (a session waiting
//! as `pendingCommitTimer`) from the configuration sessions section of
//! Arista's EOS manual (4.20.1F), with `copy running-config <url>` and its
//! `Copy completed successfully.` and `configure replace <url>`, which
//! replaces the running configuration only where the file loads without
//! errors; the form later releases print, the waiting session named on a
//! line of its own with the time left, from a published capture; the
//! confirm and the abort of a timed commit sent from privileged exec as
//! NAPALM's EOS driver sends them; `diff <from> <to>` as a published
//! walkthrough uses it. The range of the timer is Corelens's own bound:
//! the manual gives its form, not its range. None of this has met a
//! device, and the parts from secondary sources least of all: the
//! `diff running-config flash:…` preview, the confirm and abort sent from
//! privileged exec, and the 1 to 120 minute bound. [`verified_against_hardware`]
//! is `false` until they have.

use super::{diff, refused, Cli};

/// Whether the EOS procedure has met an EOS switch: `false`. It was built
/// from Arista's manual and, for the `diff running-config flash:…`
/// preview, the confirm (`configure session <name> commit`) and abort
/// sent from privileged exec, and the timer's range, from secondary
/// sources (NAPALM's driver, a published walkthrough, Corelens's own
/// bound); the fake switch it is tested on replies as those say,
/// reconstructed, not captured. What earns `true`: a change, its confirm,
/// a timer left to run out and a rollback run end to end on a lab EOS
/// switch, with the diff's output, the exec-mode confirm and abort, and
/// `commit timer` at 1 and 120 minutes captured and put in the fake's
/// place; say which switch and release in the commit.
pub fn verified_against_hardware() -> bool {
    false
}

/// What reads the sessions, and whether one waits on its commit timer.
pub const SESSIONS: &str = "show configuration sessions";

/// How a push stopped before a session was opened, because another one is
/// left open, begins its reason.
pub const LEFT_OPEN: &str = "a configuration session left open";

/// How a push stopped because the sessions could not be read begins its
/// reason.
pub const UNREAD: &str = "the configuration sessions could not be read";

/// The session change `id` is typed into.
pub fn session(id: &str) -> String {
    format!("corelens-{id}")
}

/// `commit timer hh:mm:ss` for `minutes`.
pub fn commit_timer(minutes: u32) -> String {
    format!("commit timer {:02}:{:02}:00", minutes / 60, minutes % 60)
}

/// The second commit of a session waiting on its timer: the confirm.
pub fn confirm_command(session: &str) -> String {
    format!("configure session {session} commit")
}

/// The abort of a session waiting on its timer: the device puts back the
/// configuration from before its commit.
pub fn abort_command(session: &str) -> String {
    format!("configure session {session} abort")
}

/// The device's diff of what restoring `file` would change, from the
/// running configuration to the copy.
pub fn preview_command(file: &str) -> String {
    format!("diff running-config {file}")
}

/// Restores `file` whole.
pub fn replace_command(file: &str) -> String {
    format!("configure replace {file}")
}

/// Whether a version text (lower case) names Arista EOS: `Arista` with its
/// `Software image version:`, or a product word that is EOS (`vEOS-lab`,
/// `cEOSLab`).
pub fn names_eos(lower: &str) -> bool {
    lower.contains("arista")
        && (lower.contains("software image version")
            || lower
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|w| w.ends_with("eos") || w.starts_with("veos") || w.starts_with("ceos")))
}

/// What `show configuration sessions` says.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sessions {
    /// Each row: the session's name and its state as printed.
    pub rows: Vec<(String, String)>,
    /// The sessions waiting on their commit timer.
    pub timers: Vec<String>,
    /// The time left on it, in seconds, where the read says.
    pub left_s: Option<u64>,
}

/// `show configuration sessions` read, or `None` where the answer is not
/// that read: a refusal, or no table of sessions under its header.
pub fn read(output: &str) -> Option<Sessions> {
    if refused(output).is_some()
        || !output
            .to_ascii_lowercase()
            .contains("maximum number of pending sessions")
    {
        return None;
    }
    let mut s = Sessions::default();
    let mut table = false;
    let mut header = false;
    for line in output.lines().map(str::trim) {
        let lower = line.to_ascii_lowercase();
        if let Some(name) = lower.strip_prefix("session with pending commit timer:") {
            let at = line.len() - name.len();
            let name = line[at..].trim();
            if !name.is_empty() && !s.timers.iter().any(|t| t == name) {
                s.timers.push(name.to_string());
            }
            continue;
        }
        if let Some(left) = lower.strip_prefix("time left until commit timer expiry:") {
            s.left_s = seconds(left.trim());
            continue;
        }
        if lower.starts_with("name") && lower.contains("state") {
            header = true;
            continue;
        }
        if header && !table && !line.is_empty() && line.chars().all(|c| c == '-' || c == ' ') {
            table = true;
            continue;
        }
        if !table || line.is_empty() {
            continue;
        }
        let mut words = line.split_whitespace();
        let Some(name) = words.next() else { continue };
        let state = words.next().unwrap_or("").to_string();
        if state.eq_ignore_ascii_case("pendingcommittimer") && !s.timers.iter().any(|t| t == name) {
            s.timers.push(name.to_string());
        }
        s.rows.push((name.to_string(), state));
    }
    table.then_some(s)
}

/// `1m47s`, `2h3m4s`, `45s` as seconds.
fn seconds(text: &str) -> Option<u64> {
    let mut total = 0u64;
    let mut digits = String::new();
    let mut any = false;
    for c in text.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        let n: u64 = digits.parse().ok()?;
        digits.clear();
        total += n * match c {
            'h' => 3600,
            'm' => 60,
            's' => 1,
            _ => return None,
        };
        any = true;
    }
    (any && digits.is_empty()).then_some(total)
}

/// Whether a session waits on its commit timer, where the read says.
pub fn pending(output: &str) -> Option<bool> {
    read(output).map(|s| !s.timers.is_empty())
}

/// Whether the one session waiting on its commit timer is `session`.
pub fn ours(output: &str, session: &str) -> Option<bool> {
    read(output).map(|s| s.timers == [session])
}

/// The minutes left on the timer waiting, rounded up, where the read says
/// and one timer waits.
pub fn minutes_left(output: &str) -> Option<u32> {
    let s = read(output)?;
    (s.timers.len() == 1).then_some(())?;
    s.left_s.and_then(|l| u32::try_from(l.div_ceil(60)).ok())
}

/// A line a proposal on EOS may not carry: what drives a session, restores
/// or copies a configuration, or leaves configuration mode for a shell. The
/// procedure opens, compares, commits and aborts the session itself.
pub fn refused_line(line: &str) -> Option<String> {
    let l = line.trim().to_ascii_lowercase();
    let first = l.split_whitespace().next().unwrap_or("");
    let why = match first {
        "configure" | "commit" | "abort" => {
            "opens, commits or aborts a configuration session, which the procedure does itself"
        }
        "rollback" => "replaces the session's configuration (`rollback clean-config` empties it)",
        "copy" => "copies a configuration over another",
        "bash" | "run" => "runs commands outside the configuration",
        _ => return None,
    };
    Some(format!(
        "`{}` is not proposed on Arista EOS: it {why}. Propose only configuration lines.",
        line.trim()
    ))
}

/// The lines `show session-config diffs` marks that the change's lines do
/// not account for: each `+` or `-` line of the unified diff, without its
/// indent, against the lines the change's own lines add to and take out of
/// `running`, the configuration read before the push. A line under a block
/// is matched by its own words; context lines are not compared.
pub fn beyond_lines(diffs: &str, running: &str, commands: &[String]) -> Vec<String> {
    let before = diff::parse(running);
    let after = diff::apply(&before, commands);
    let own: Vec<(char, String)> = diff::tree_diff(&before, &after)
        .into_iter()
        .filter_map(|d| {
            d.mark
                .chars()
                .next()
                .filter(|m| *m == '+' || *m == '-')
                .map(|m| (m, d.text.trim().to_string()))
        })
        .collect();
    let mut out = Vec::new();
    for line in diffs.lines().map(|l| l.trim_end_matches('\r')) {
        if line.starts_with("---") || line.starts_with("+++") || line.starts_with("@@") {
            continue;
        }
        let Some(mark) = line.chars().next().filter(|m| *m == '+' || *m == '-') else {
            continue;
        };
        let text = line[1..].trim();
        if text.is_empty() || text == "!" {
            continue;
        }
        if !own.contains(&(mark, text.to_string())) {
            out.push(format!("{mark}{text}"));
        }
    }
    out
}

/// A unified diff (`diff`, `show session-config diffs`) as the lines the
/// preview reader takes: each `+` or `-` set after the line's own indent,
/// context lines as they are, the headers left out. Each hunk's `@@` line
/// is kept as it is: a hunk's lines are read under the blocks its own
/// context shows, never under one an earlier hunk opened.
pub fn as_marked_after_indent(output: &str) -> String {
    let mut out = String::new();
    for line in output.lines().map(|l| l.trim_end_matches('\r')) {
        if line.starts_with("@@") {
            out.push_str(&format!("{line}\n"));
            continue;
        }
        if line.starts_with("---") || line.starts_with("+++") || line.is_empty() {
            continue;
        }
        let (mark, rest) = match line.chars().next() {
            Some(m @ ('+' | '-')) => (Some(m), &line[1..]),
            Some(' ') => (None, &line[1..]),
            _ => (None, line),
        };
        let body = rest.trim_start();
        let indent = &rest[..rest.len() - body.len()];
        match mark {
            Some(m) => out.push_str(&format!("{indent}{m}{body}\n")),
            None => out.push_str(&format!("{indent}{body}\n")),
        }
    }
    out
}

/// The push on EOS, as the module says. `running` is the configuration
/// read before it, which the session's diff is held to; `minutes` the
/// timer frozen at proposal.
pub(super) async fn push(
    cli: &mut Cli<'_, '_>,
    id: &str,
    commands: &[String],
    minutes: u32,
    running: &str,
) -> Result<(), String> {
    let name = session(id);
    let out = cli.run(SESSIONS).await.map_err(|e| format!("{UNREAD} (`{SESSIONS}`: {e}), and Corelens opens no session beside ones it cannot see; only reads were sent"))?;
    let Some(sessions) = read(&out) else {
        let said = out
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .take(2)
            .collect::<Vec<_>>()
            .join(" / ");
        return Err(format!("{UNREAD}: `{SESSIONS}` did not answer with its table of sessions ({said}), and Corelens opens no session beside ones it cannot see; only reads were sent"));
    };
    if !sessions.timers.is_empty() {
        return Err(format!("{}: `{SESSIONS}` shows session {} waiting on its commit timer, which this change did not start", super::WAITING_ELSEWHERE, sessions.timers.join(", ")));
    }
    let open: Vec<&str> = sessions
        .rows
        .iter()
        .filter(|(_, state)| state.eq_ignore_ascii_case("pending"))
        .map(|(n, _)| n.as_str())
        .collect();
    if !open.is_empty() {
        return Err(format!(
            "{LEFT_OPEN}: `{SESSIONS}` shows session {} pending, not committed. A session's commit replaces the running configuration with what that session holds, so committing this change beside it, or it after this change, would undo one of the two. Commit or abort it first, then propose the change again; only reads were sent",
            open.join(", ")
        ));
    }
    if sessions.rows.iter().any(|(n, _)| *n == name) {
        return Err(format!("{LEFT_OPEN}: `{SESSIONS}` already lists a session named {name}, which this change did not open; only reads were sent"));
    }
    cli.must(&format!("configure session {name}")).await?;
    let told = cli.configuring();
    for line in commands {
        if let Err(e) = cli.change_line(line.trim_end(), told).await {
            let _ = cli.run("abort").await;
            return Err(e);
        }
    }
    let diffs = match cli.run("show session-config diffs").await {
        Ok(d) => d,
        Err(e) => {
            let _ = cli.run("abort").await;
            return Err(format!("`show session-config diffs` could not be read ({e}), so the session was aborted and nothing was committed"));
        }
    };
    if let Some(why) = refused(&diffs) {
        let _ = cli.run("abort").await;
        return Err(format!("`show session-config diffs` was refused ({why}), so the session was aborted and nothing was committed"));
    }
    let extra = beyond_lines(&diffs, running, commands);
    if !extra.is_empty() {
        let _ = cli.run("abort").await;
        let shown: Vec<String> = extra.iter().take(6).map(|l| format!("`{l}`")).collect();
        return Err(format!(
            "`show session-config diffs` shows {}{} beyond what the change's lines do, so the session was aborted and nothing was committed",
            shown.join(", "),
            if extra.len() > 6 { ", and more" } else { "" }
        ));
    }
    if let Err(e) = cli.must(&commit_timer(minutes)).await {
        let _ = cli.run("abort").await;
        return Err(e);
    }
    Ok(())
}

/// The confirm: the session committed a second time, and the sessions read
/// again, so a confirm the device did not take is not taken for one.
pub(super) async fn confirm(cli: &mut Cli<'_, '_>, session: &str) -> Result<(), String> {
    cli.must(&confirm_command(session)).await?;
    let out = cli.run(SESSIONS).await?;
    match ours(&out, session) {
        Some(false) => Ok(()),
        Some(true) => Err(format!("`{SESSIONS}` still shows session {session} waiting on its commit timer after `{}`", confirm_command(session))),
        None => Err(format!("`{SESSIONS}` could not be read after `{}`, so whether the session was confirmed is not known", confirm_command(session))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = "Maximum number of completed sessions: 1\nMaximum number of pending sessions: 5\n\n  Name              State                    User    Terminal\n  -------------- ------------------------ ---------- --------\n  cfg0              completed\n  routingChanges    pendingCommitTimer\n";
    const NEW: &str = "Maximum number of completed sessions: 1\nMaximum number of pending sessions: 5\nMerge on commit is disabled\nAutosave to startup-config on commit is disabled\nSession with pending commit timer: ntp_change\nTime left until commit timer expiry: 1m47s\n  Name          State           User    Terminal\n  ---------- --------------- ---------- --------\n  ntp_change    committed\n";
    const NONE: &str = "Maximum number of completed sessions: 1\nMaximum number of pending sessions: 5\nMerge on commit is disabled\nAutosave to startup-config on commit is disabled\n  Name    State       User    Terminal\n  ---- ----------- ---------- --------\n";

    #[test]
    fn the_procedure_says_it_has_not_met_a_switch() {
        assert!(
            !verified_against_hardware(),
            "built from documentation and secondary sources until a lab switch answers"
        );
    }

    // Both forms Arista prints, as its manual and a later capture show them.
    #[test]
    fn a_session_waiting_on_its_commit_timer_is_read_in_either_form() {
        assert_eq!(pending(OLD), Some(true));
        assert_eq!(ours(OLD, "routingChanges"), Some(true));
        assert_eq!(ours(OLD, "corelens-c1"), Some(false));
        assert_eq!(minutes_left(OLD), None);
        assert_eq!(pending(NEW), Some(true));
        assert_eq!(ours(NEW, "ntp_change"), Some(true));
        assert_eq!(minutes_left(NEW), Some(2));
        assert_eq!(pending(NONE), Some(false));
        assert_eq!(ours(NONE, "ntp_change"), Some(false));
        assert_eq!(
            read(OLD).unwrap().rows,
            [
                ("cfg0".to_string(), "completed".to_string()),
                (
                    "routingChanges".to_string(),
                    "pendingCommitTimer".to_string()
                )
            ]
        );
    }

    // What is not that read says nothing: never "none waiting".
    #[test]
    fn an_answer_that_is_not_the_sessions_read_says_nothing() {
        assert_eq!(pending("% Invalid input\n"), None);
        assert_eq!(pending(""), None);
        assert_eq!(
            pending("Maximum number of pending sessions: 5\n"),
            None,
            "no table"
        );
        assert_eq!(ours("% Unavailable command\n", "x"), None);
    }

    #[test]
    fn the_timer_is_typed_as_hours_minutes_and_seconds() {
        assert_eq!(commit_timer(7), "commit timer 00:07:00");
        assert_eq!(commit_timer(120), "commit timer 02:00:00");
        assert_eq!(seconds("2h3m4s"), Some(7384));
        assert_eq!(seconds("45s"), Some(45));
        assert_eq!(seconds("soon"), None);
    }

    #[test]
    fn eos_is_named_by_arista_and_its_image_or_product() {
        assert!(names_eos(
            "arista dcs-7050sx3-48yc8\nsoftware image version: 4.28.0f"
        ));
        assert!(names_eos("arista veos-lab"));
        assert!(names_eos("arista ceoslab"));
        assert!(!names_eos("arista cloudvision portal"));
        assert!(!names_eos("veos without a vendor"));
    }

    #[test]
    fn the_session_diff_is_held_to_the_change_s_own_lines() {
        let running = "hostname SW1\ninterface Ethernet5\n   description spare\n";
        let commands = vec![
            "interface Ethernet5".to_string(),
            "   description LAB".to_string(),
        ];
        let diffs = "--- system:/running-config\n+++ session:/corelens-c1-session-config\n@@ -1,3 +1,3 @@\n hostname SW1\n interface Ethernet5\n-   description spare\n+   description LAB\n";
        assert!(beyond_lines(diffs, running, &commands).is_empty());
        let more = format!("{diffs}+snmp-server contact fixture-extra\n-hostname SW1\n");
        assert_eq!(
            beyond_lines(&more, running, &commands),
            ["+snmp-server contact fixture-extra", "-hostname SW1"]
        );
    }

    #[test]
    fn a_unified_diff_is_read_with_each_mark_after_its_indent() {
        let d = "--- system:/running-config\n+++ flash:x\n@@ -1 +1 @@\n interface Ethernet5\n-   description LAB\n+   description spare\n";
        assert_eq!(
            as_marked_after_indent(d),
            "@@ -1 +1 @@\ninterface Ethernet5\n   -description LAB\n   +description spare\n"
        );
    }

    // Each hunk is read on its own: a line in a later hunk whose block
    // line is outside that hunk's context is never read under a block an
    // earlier hunk opened.
    #[test]
    fn a_line_of_a_later_hunk_is_never_read_under_an_earlier_hunk_s_block() {
        let d = "--- system:/running-config\n+++ flash:x\n@@ -1 +1 @@\n interface Ethernet5\n    description spare\n    shutdown\n+   mtu 9000\n    speed forced 10000full\n@@ -1 +1 @@\n    speed forced 10000full\n    load-interval 30\n    logging event link-status\n+   mtu 9000\n !\n";
        let lines = super::super::preview_lines(super::super::Platform::AristaEos, d);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(
            lines[0],
            (
                '+',
                vec!["interface Ethernet5".to_string(), "mtu 9000".to_string()]
            )
        );
        assert_eq!(lines[1].0, '+');
        assert_ne!(
            lines[1].1.first().map(String::as_str),
            Some("interface Ethernet5"),
            "{lines:?}"
        );
        assert_eq!(lines[1].1.last().map(String::as_str), Some("mtu 9000"));
        assert!(
            lines[1].1.len() > 1,
            "a line set in under a block is never read as a top-level line: {lines:?}"
        );
    }

    #[test]
    fn lines_that_drive_the_session_are_refused() {
        for l in [
            "rollback clean-config",
            "configure session x",
            "configure replace flash:x",
            "commit",
            "commit timer 00:01:00",
            "abort",
            "copy flash:x running-config",
            "bash ls",
        ] {
            assert!(refused_line(l).is_some(), "{l}");
        }
        for l in [
            "interface Ethernet5",
            "   description X",
            "snmp-server location X",
            "no shutdown",
        ] {
            assert!(refused_line(l).is_none(), "{l}");
        }
    }
}
