//! The fake Arista EOS switch: configuration sessions (`configure session
//! <name>`, each a copy of the running configuration taken when it is
//! opened), `show session-config diffs`, `commit`, `commit timer hh:mm:ss`
//! and the second commit that confirms it (`configure session <name>
//! commit`), `abort` inside a session and `configure session <name> abort`
//! of one waiting on its timer, `show configuration sessions`, a flash with
//! `copy running-config flash:…`, `diff running-config flash:…`,
//! `configure replace flash:…` and `write memory`.
//!
//! Built from Arista's EOS manual (the configuration sessions section of
//! 4.20.1F: the session commands, `commit timer`, and `show configuration
//! sessions` with a session in `pendingCommitTimer`), the later form of
//! that read in which the session waiting is named on a line of its own
//! with the time left, and NAPALM's EOS driver for the confirm and the
//! abort of a timed commit from privileged exec. `diff` prints a unified
//! diff, as a published walkthrough shows it; the wording of the refusals
//! is this fake's. Every reply here is reconstructed, not captured, which
//! is why the EOS procedure reports `verified_against_hardware() ==
//! false`.

use super::*;

/// `show version`, which names the platform.
pub(super) const VERSION: &str = "Arista vEOS-lab\r\nHardware version:\r\nSerial number: FIXTURE0000001\r\nHardware MAC address: 0000.0000.0001\r\nSystem MAC address: 0000.0000.0001\r\n\r\nSoftware image version: 4.28.0F\r\nArchitecture: x86_64\r\nInternal build version: 4.28.0F-fixture\r\n\r\nUptime: 3 weeks\r\nTotal memory: 2014300 kB\r\nFree memory: 1092088 kB\r\n";

const INVALID: &str = "% Invalid input\r\n";

/// The running configuration it starts with, one line each, set in one
/// space per level as the other fakes keep theirs; shown three spaces per
/// level, as EOS prints it.
pub(super) fn running() -> Vec<String> {
    [
        "hostname SW1".to_string(),
        format!("username reader privilege 15 secret 0 {PASSWORD}"),
        format!("snmp-server community {COMMUNITY} ro"),
        "interface Ethernet1".into(),
        " description uplink".into(),
        "interface Ethernet5".into(),
        " description spare".into(),
        " shutdown".into(),
        "interface Management1".into(),
        " ip address 192.0.2.10/24".into(),
        "ip route 0.0.0.0/0 192.0.2.1".into(),
        "management ssh".into(),
        " idle-timeout 60".into(),
    ]
    .into()
}

/// A configuration session as `show configuration sessions` lists it.
#[derive(Clone)]
pub(super) struct Kept {
    pub name: String,
    /// `pending`, `pendingCommitTimer`, `completed` or `aborted`.
    pub state: String,
    /// What the session holds: the running configuration when it was
    /// opened, with the lines typed into it.
    pub candidate: Vec<String>,
}

/// Every session the switch keeps, and how it prints them.
#[derive(Clone, Default)]
pub(super) struct State {
    pub sessions: Vec<Kept>,
    /// `show configuration sessions` as later releases print it: the
    /// session waiting on its commit timer on a line of its own with the
    /// time left, its row in the table `committed`. Otherwise as the 4.20
    /// manual shows it, the row's state `pendingCommitTimer`.
    pub named_line: bool,
}

impl State {
    fn get(&mut self, name: &str) -> Option<&mut Kept> {
        self.sessions.iter_mut().find(|k| k.name == name)
    }
}

/// One login's place: the session it is in, if any, and the block open
/// there.
#[derive(Clone, Default)]
pub(super) struct Session {
    pub name: Option<String>,
    pub block: Option<String>,
    /// In plain configuration mode (`configure terminal`).
    pub plain: bool,
}

impl Session {
    pub fn prompt(&self) -> String {
        let sub = |b: &Option<String>| match b.as_deref().map(str::to_ascii_lowercase) {
            Some(b) if b.starts_with("interface") => "-if",
            Some(_) => "-sub",
            None => "",
        };
        match (&self.name, self.plain) {
            (Some(n), _) => format!(
                "SW1(config-s-{}{})#",
                n.chars().take(6).collect::<String>(),
                sub(&self.block)
            ),
            (None, true) => format!("SW1(config{})#", sub(&self.block)),
            (None, false) => "SW1#".into(),
        }
    }
}

/// A configuration as EOS prints it, three spaces a level.
fn render(lines: &[String]) -> String {
    let mut out = String::from(
        "! Command: show running-config\r\n! device: SW1 (vEOS-lab, EOS-4.28.0F)\r\n!\r\n",
    );
    for l in lines {
        let depth = l.len() - l.trim_start().len();
        out.push_str(&format!("{}{}\r\n", "   ".repeat(depth), l.trim_start()));
    }
    out.push_str("!\r\nend\r\n");
    out
}

/// What `diff` prints from `first` to `second`: a unified diff, `-` for
/// what only the first holds and `+` for what only the second does, three
/// lines of context, each hunk under an `@@` line.
fn unified(first: &[String], second: &[String], from: &str, to: &str) -> String {
    let (a, b) = (
        render(first).replace("\r\n", "\n"),
        render(second).replace("\r\n", "\n"),
    );
    let d = diff::line_diff(&a, &b);
    if d.is_empty() {
        return String::new();
    }
    let mut out = format!("--- {from}\r\n+++ {to}\r\n@@ -1 +1 @@\r\n");
    for l in d {
        if l.text == "…" {
            out.push_str("@@ -1 +1 @@\r\n");
        } else {
            out.push_str(&format!("{}{}\r\n", l.mark, l.text));
        }
    }
    out
}

/// `commit timer hh:mm:ss` as a time.
fn hhmmss(text: &str) -> Option<Duration> {
    let parts: Vec<u64> = text
        .trim()
        .split(':')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    match parts.as_slice() {
        [h, m, s] if *m < 60 && *s < 60 => Some(Duration::from_secs(h * 3600 + m * 60 + s)),
        _ => None,
    }
}

/// `show configuration sessions`.
fn sessions(s: &Shared) -> String {
    let mut out = String::from(
        "Maximum number of completed sessions: 1\r\nMaximum number of pending sessions: 5\r\n",
    );
    let waiting = s
        .eos
        .sessions
        .iter()
        .find(|k| k.state == "pendingCommitTimer");
    if s.eos.named_line {
        out.push_str(
            "Merge on commit is disabled\r\nAutosave to startup-config on commit is disabled\r\n",
        );
        if let (Some(k), Some(left)) = (waiting, s.left()) {
            let secs = left.as_secs();
            out.push_str(&format!("Session with pending commit timer: {}\r\nTime left until commit timer expiry: {}m{}s\r\n", k.name, secs / 60, secs % 60));
        }
    }
    out.push_str("\r\n  Name              State                    User       Terminal\r\n  -------------- ------------------------ ---------- --------\r\n");
    for k in &s.eos.sessions {
        let state = if s.eos.named_line && k.state == "pendingCommitTimer" {
            "committed"
        } else {
            k.state.as_str()
        };
        out.push_str(&format!("  {:<17} {}\r\n", k.name, state));
    }
    out
}

/// The confirm timer ran out: the session waiting on it is over.
pub(super) fn expired(s: &mut Shared) {
    for k in s
        .eos
        .sessions
        .iter_mut()
        .filter(|k| k.state == "pendingCommitTimer")
    {
        k.state = "completed".into();
    }
}

/// Another administrator's session left waiting on its commit timer.
pub(super) fn pending_elsewhere(s: &mut Shared, name: &str) {
    let running = s.running.clone();
    s.eos.sessions.push(Kept {
        name: name.into(),
        state: "pendingCommitTimer".into(),
        candidate: running,
    });
}

/// Another administrator confirms what waits on the timer.
pub(super) fn confirmed_elsewhere(s: &mut Shared) {
    for k in s
        .eos
        .sessions
        .iter_mut()
        .filter(|k| k.state == "pendingCommitTimer")
    {
        k.state = "completed".into();
    }
}

/// A configuration line typed into `lines`, inside `block`: the lines
/// after it, and the block open after it.
fn typed(
    s: &mut Shared,
    lines: &[String],
    block: Option<String>,
    c: &str,
) -> (Vec<String>, Option<String>) {
    let lower = c.to_ascii_lowercase();
    let ignored = s.ignore.iter().any(|r| c.contains(r.as_str()));
    let opens = diff::opens_block(c);
    let line: Vec<String> = match (&block, opens) {
        (_, true) => vec![c.to_string()],
        (Some(b), false) => vec![b.clone(), c.to_string()],
        (None, false) => vec![c.to_string()],
    };
    let mut out = lines.to_vec();
    if !ignored {
        out = tree_lines(&diff::apply(&diff::parse(&out.join("\n")), &line));
        let more: Vec<Vec<String>> = s
            .knock_on
            .iter()
            .filter(|(t, _)| lower.contains(t.as_str()))
            .map(|(_, l)| l.clone())
            .collect();
        for extra in more {
            out = tree_lines(&diff::apply(&diff::parse(&out.join("\n")), &extra));
        }
    }
    let block = if opens {
        Some(diff::canonical(c))
    } else if block.is_some()
        && diff::apply(
            &diff::Tree::default(),
            &[block.clone().unwrap_or_default(), c.to_string()],
        )
        .lines
        .iter()
        .any(|n| !n.text.eq_ignore_ascii_case(block.as_deref().unwrap_or("")))
    {
        None
    } else {
        block
    };
    (out, block)
}

/// The reply to one line.
pub(super) fn answer(here: &mut Session, s: &mut Shared, command: &str) -> String {
    let c = command.trim();
    let lower = c.to_ascii_lowercase();
    if let Some(name) = here.name.clone() {
        return in_session(here, s, &name, c, &lower);
    }
    if here.plain {
        match lower.as_str() {
            "end" => {
                here.plain = false;
                here.block = None;
                return String::new();
            }
            "exit" => {
                if here.block.take().is_none() {
                    here.plain = false;
                }
                return String::new();
            }
            _ => {}
        }
        if s.refuse.iter().any(|r| c.contains(r.as_str())) {
            return INVALID.into();
        }
        let running = s.running.clone();
        let (after, block) = typed(s, &running, here.block.take(), c);
        s.running = after;
        here.block = block;
        return String::new();
    }
    if s.refuse.iter().any(|r| c.contains(r.as_str())) {
        return INVALID.into();
    }
    if let Some(f) = s.shows.get(&lower).cloned() {
        let running = s.running.clone();
        return f(&running).replace('\n', "\r\n");
    }
    match lower.as_str() {
        "" | "terminal length 0" | "terminal width 512" | "terminal width 511" | "enable" => {
            return String::new()
        }
        "show version" => return VERSION.into(),
        "show running-config" => return render(&s.running),
        "show startup-config" => return render(&s.startup),
        "show configuration sessions" => return sessions(s),
        "show interfaces description | json" => {
            return state::eos_interfaces_description_json(&s.running)
        }
        "show interfaces status | json" => return state::eos_interfaces_status_json(&s.running),
        "show ip interface brief | json" => return state::eos_ip_interface_brief_json(&s.running),
        "show lldp neighbors detail | json" => return "{\"lldpNeighbors\": {}}\r\n".into(),
        "write memory" => {
            s.startup = s.running.clone();
            return "Copy completed successfully.\r\n".into();
        }
        "configure" | "configure terminal" => {
            here.plain = true;
            return String::new();
        }
        _ => {}
    }
    if lower.starts_with("copy running-config ") {
        let file = c["copy running-config ".len()..].trim().to_string();
        if !file.to_ascii_lowercase().starts_with("flash:") {
            return INVALID.into();
        }
        if s.flash_full {
            return format!(
                "% Error copying system:/running-config to {file} (No space left on device)\r\n"
            );
        }
        let running = s.running.clone();
        s.flash.insert(file, running);
        return "Copy completed successfully.\r\n".into();
    }
    if lower.starts_with("diff running-config ") {
        let file = c["diff running-config ".len()..].trim().to_string();
        return match s.flash.get(&file) {
            Some(copy) => unified(&s.running, copy, "system:/running-config", &file),
            None => format!("% Error opening {file} (No such file or directory)\r\n"),
        };
    }
    if lower.starts_with("configure replace ") {
        let file = c["configure replace ".len()..].trim().to_string();
        if s.eos
            .sessions
            .iter()
            .any(|k| k.state == "pendingCommitTimer")
        {
            return "% Cannot replace the configuration while a commit timer is pending\r\n".into();
        }
        return match s.flash.get(&file).cloned() {
            Some(saved) => {
                s.running = saved;
                String::new()
            }
            None => format!("% Error opening {file} (No such file or directory)\r\n"),
        };
    }
    if let Some(rest) = c.strip_prefix("configure session ") {
        let words: Vec<&str> = rest.split_whitespace().collect();
        return match words.as_slice() {
            [name] => {
                let name = name.to_string();
                match s.eos.get(&name).map(|k| k.state.clone()) {
                    Some(state) if state == "pendingCommitTimer" => format!(
                        "% Cannot enter session {name} while it is pending its commit timer\r\n"
                    ),
                    Some(state) if state != "pending" => {
                        format!("% Session {name} has already been {state}\r\n")
                    }
                    Some(_) => {
                        here.name = Some(name);
                        String::new()
                    }
                    None => {
                        let running = s.running.clone();
                        s.eos.sessions.push(Kept {
                            name: name.clone(),
                            state: "pending".into(),
                            candidate: running,
                        });
                        here.name = Some(name);
                        String::new()
                    }
                }
            }
            [name, "commit"] => match s
                .eos
                .get(name)
                .map(|k| (k.state.clone(), k.candidate.clone()))
            {
                Some((state, _)) if state == "pendingCommitTimer" => {
                    s.stop_timer();
                    if let Some(k) = s.eos.get(name) {
                        k.state = "completed".into();
                    }
                    String::new()
                }
                Some((state, candidate)) if state == "pending" => {
                    s.running = candidate;
                    if let Some(k) = s.eos.get(name) {
                        k.state = "completed".into();
                    }
                    String::new()
                }
                Some((state, _)) => format!("% Session {name} has already been {state}\r\n"),
                None => format!("% Session {name} does not exist\r\n"),
            },
            [name, "abort"] => match s.eos.get(name).map(|k| k.state.clone()) {
                Some(state) if state == "pendingCommitTimer" => {
                    if let Some(before) = s.stop_timer() {
                        s.running = before;
                    }
                    if let Some(k) = s.eos.get(name) {
                        k.state = "aborted".into();
                    }
                    String::new()
                }
                Some(state) if state == "pending" => {
                    s.eos.sessions.retain(|k| k.name != *name);
                    String::new()
                }
                Some(state) => format!("% Session {name} has already been {state}\r\n"),
                None => format!("% Session {name} does not exist\r\n"),
            },
            _ => INVALID.into(),
        };
    }
    INVALID.into()
}

/// A line typed inside session `name`.
fn in_session(here: &mut Session, s: &mut Shared, name: &str, c: &str, lower: &str) -> String {
    let leave = |here: &mut Session| {
        here.name = None;
        here.block = None;
    };
    match lower {
        "end" => {
            leave(here);
            return String::new();
        }
        "exit" => {
            if here.block.take().is_none() {
                leave(here);
            }
            return String::new();
        }
        "abort" => {
            s.eos.sessions.retain(|k| k.name != name);
            leave(here);
            return String::new();
        }
        "show session-config diffs" => {
            let candidate = s
                .eos
                .get(name)
                .map(|k| k.candidate.clone())
                .unwrap_or_default();
            return unified(
                &s.running,
                &candidate,
                "system:/running-config",
                &format!("session:/{name}-session-config"),
            );
        }
        "commit" => {
            let candidate = s
                .eos
                .get(name)
                .map(|k| k.candidate.clone())
                .unwrap_or_default();
            s.running = candidate;
            if let Some(k) = s.eos.get(name) {
                k.state = "completed".into();
            }
            leave(here);
            return String::new();
        }
        _ => {}
    }
    if let Some(time) = lower.strip_prefix("commit timer ") {
        let Some(given) = hhmmss(time) else {
            return INVALID.into();
        };
        if s.eos
            .sessions
            .iter()
            .any(|k| k.state == "pendingCommitTimer")
        {
            return "% Cannot commit: another session is pending its commit timer\r\n".into();
        }
        let candidate = s
            .eos
            .get(name)
            .map(|k| k.candidate.clone())
            .unwrap_or_default();
        let before = s.running.clone();
        s.start_timer(before, given);
        s.running = candidate;
        if let Some(k) = s.eos.get(name) {
            k.state = "pendingCommitTimer".into();
        }
        leave(here);
        return String::new();
    }
    if s.refuse.iter().any(|r| c.contains(r.as_str())) {
        return INVALID.into();
    }
    let candidate = s
        .eos
        .get(name)
        .map(|k| k.candidate.clone())
        .unwrap_or_default();
    let (after, block) = typed(s, &candidate, here.block.take(), c);
    if let Some(k) = s.eos.get(name) {
        k.candidate = after;
    }
    here.block = block;
    String::new()
}
