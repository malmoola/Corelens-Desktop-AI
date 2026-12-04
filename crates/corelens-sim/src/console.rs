//! One CLI session on a simulated device: bytes in, bytes out.
//!
//! Kept apart from SSH so that it is tested on its own and so that another
//! transport (telnet) can carry it unchanged.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::effects::{normalise, Effects};
use crate::network::{slug, Device};
use crate::platform::{Mode, Platform};
use crate::Journal;

/// What a session sent and when: the simulator's record of every command,
/// which the engine's score counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub device: String,
    pub command: String,
    /// Milliseconds since the Unix epoch.
    pub at_ms: u64,
    /// Whether the device had an answer for it.
    pub answered: bool,
}

pub struct Console {
    device: Arc<Device>,
    user: String,
    mode: Mode,
    /// Bytes typed since the last line ended.
    line: Vec<u8>,
    /// The next line is the enable password, not a command.
    awaiting_enable: bool,
    /// A CR was the last byte, so an LF straight after it is the same line end.
    after_cr: bool,
    /// Lines typed in configuration mode, in order (what a change pushed).
    pub configured: Vec<String>,
    journal: Journal,
    closed: bool,
    /// What is left of a paged reply, its prompt last, while `--More--` waits.
    pending: Vec<String>,
    /// FortiOS `config system console` / `set output standard` was typed:
    /// a configuration change that stops the paging.
    paging_off: bool,
    /// What configuration lines do to the network, shared by every session.
    effects: Arc<Effects>,
    /// The configuration lines typed, normalised, with an empty line each
    /// time the session left configuration mode: what effects match on.
    typed: Vec<String>,
    /// A command asked something and the next line is its answer.
    awaiting: Option<Awaiting>,
}

/// The question a command asked before it finishes.
enum Awaiting {
    /// `copy running-config flash:<file>`: the destination file name.
    CopyName(String),
    /// `configure replace <file>` without `force`: whether to go ahead.
    ReplaceConfirm(String),
}

/// What IOS asks before `configure replace` without `force`.
const REPLACE_QUESTION: &str = "This will apply all necessary additions and deletions\nto replace the current running configuration with the\ncontents of the specified configuration file, which is\nassumed to be a complete configuration, not a partial\nconfiguration. Enter Y if you are sure you want to proceed. ? [no]: ";

const MORE: &str = "--More-- ";

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Text as a terminal carries it: CR LF line ends, ending on a line end
/// when there is any text at all.
fn crlf(text: &str) -> String {
    let mut t = text.replace("\r\n", "\n");
    if !t.is_empty() && !t.ends_with('\n') {
        t.push('\n');
    }
    t.replace('\n', "\r\n")
}

/// The part of a reply a `| include`-style filter keeps, for the filters
/// engines append. `None` when the command has no filter this knows.
fn filtered(reply: &str, filter: &str) -> Option<String> {
    let (verb, pattern) = filter.trim().split_once(' ')?;
    let pattern = pattern.trim().trim_matches('"');
    // Devices read the pattern as a regular expression (IOS's `^router `,
    // `a|b`); one that is not a valid expression is taken literally.
    let re = regex::Regex::new(pattern).unwrap_or_else(|_| regex::Regex::new(&regex::escape(pattern)).expect("an escaped pattern is valid"));
    let hit = |l: &str| re.is_match(l);
    let lines = reply.lines();
    let kept: Vec<&str> = match verb {
        "include" | "i" | "inc" | "grep" | "match" => lines.filter(|l| hit(l)).collect(),
        "exclude" | "e" | "exc" | "except" => lines.filter(|l| !hit(l)).collect(),
        "begin" | "b" | "beg" => {
            let all: Vec<&str> = lines.collect();
            let from = all.iter().position(|l| hit(l)).unwrap_or(all.len());
            all[from..].to_vec()
        }
        "section" | "sec" => {
            let mut out = Vec::new();
            let mut inside = false;
            for l in lines {
                let top = !l.starts_with(' ');
                if top {
                    inside = hit(l);
                }
                if inside {
                    out.push(l);
                }
            }
            out
        }
        _ => return None,
    };
    Some(kept.join("\n"))
}

impl Console {
    pub fn new(device: Arc<Device>, user: &str, journal: Journal) -> Console {
        let mode = if device.spec.privileged { Mode::Privileged } else { Mode::Exec };
        Console {
            device,
            user: user.to_string(),
            mode,
            line: Vec::new(),
            awaiting_enable: false,
            after_cr: false,
            configured: Vec::new(),
            journal,
            closed: false,
            pending: Vec::new(),
            paging_off: false,
            effects: Arc::new(Effects::none()),
            typed: Vec::new(),
            awaiting: None,
        }
    }

    /// The session answers with `effects` laid over the recorded replies,
    /// and the configuration lines it types set them off and take them back.
    pub fn with_effects(mut self, effects: Arc<Effects>) -> Console {
        self.effects = effects;
        self
    }

    fn platform(&self) -> Platform {
        self.device.spec.platform
    }

    pub fn prompt(&self) -> String {
        let user = self.device.spec.prompt_user.clone().unwrap_or_else(|| self.user.clone());
        self.platform().prompt(&self.device.spec.name, &user, &self.mode)
    }

    /// What the device prints when the shell opens.
    pub fn greeting(&self) -> Vec<u8> {
        let banner = self.device.spec.banner.as_deref().map(crlf).unwrap_or_default();
        format!("\r\n{banner}{}", self.prompt()).into_bytes()
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Bytes from the client; the reply to every whole line among them.
    pub fn input(&mut self, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for &b in data {
            if self.closed {
                break;
            }
            // At `--More--` a key is not typed into a line: it pages.
            if !self.pending.is_empty() {
                out.extend(self.page_key(b));
                continue;
            }
            match b {
                b'\n' if self.after_cr => self.after_cr = false,
                b'\r' | b'\n' => {
                    self.after_cr = b == b'\r';
                    let line = String::from_utf8_lossy(&std::mem::take(&mut self.line)).to_string();
                    out.extend(self.line_typed(&line));
                }
                // Backspace and delete take back the last character.
                0x08 | 0x7f => {
                    self.after_cr = false;
                    if self.line.pop().is_some() && !self.awaiting_enable {
                        out.extend_from_slice(b"\x08 \x08");
                    }
                }
                _ => {
                    self.after_cr = false;
                    self.line.push(b);
                    // A terminal echoes what is typed as it is typed (scrapli
                    // waits for the echo before it sends the return); a
                    // password is not echoed.
                    if !self.awaiting_enable {
                        out.push(b);
                    }
                }
            }
        }
        out
    }

    fn line_typed(&mut self, line: &str) -> Vec<u8> {
        if self.awaiting_enable {
            self.awaiting_enable = false;
            // The password is not echoed.
            let right = self.device.login.enable.as_deref().is_none_or(|e| e == line);
            if right {
                self.mode = Mode::Privileged;
                return format!("\r\n{}", self.prompt()).into_bytes();
            }
            let refusal = if self.platform() == Platform::CiscoAsa { "Invalid password" } else { "% Access denied" };
            return format!("\r\n{refusal}\r\n\r\n{}", self.prompt()).into_bytes();
        }
        if let Some(waiting) = self.awaiting.take() {
            let body = self.answered(waiting, line.trim());
            return format!("\r\n{}{}", crlf(&body), self.prompt()).into_bytes();
        }
        let command = line.trim();
        // The line itself was echoed as it was typed; its end is echoed here.
        let echo = "\r\n".to_string();
        if command.is_empty() {
            return format!("{echo}{}", self.prompt()).into_bytes();
        }
        let body = self.answer(command);
        if self.closed {
            return echo.into_bytes();
        }
        if self.awaiting_enable {
            return format!("{echo}Password: ").into_bytes();
        }
        if self.awaiting.is_some() {
            // A question waits on its own line, with no prompt after it.
            return format!("{echo}{}", body.replace('\n', "\r\n")).into_bytes();
        }
        let whole = format!("{}{}", crlf(&body), self.prompt());
        match self.device.spec.page_lines.filter(|_| !self.paging_off) {
            Some(n) if n > 0 && whole.split("\r\n").count() > n + 1 => {
                let mut lines: Vec<String> = whole.split("\r\n").map(str::to_string).collect();
                let rest = lines.split_off(n);
                self.pending = rest;
                format!("{echo}{}\r\n{MORE}", lines.join("\r\n")).into_bytes()
            }
            _ => format!("{echo}{whole}").into_bytes(),
        }
    }

    /// A key pressed at `--More--`: the marker is wiped, then the next page
    /// (space), one line (Enter) or nothing more (`q`, as FortiOS stops).
    fn page_key(&mut self, b: u8) -> Vec<u8> {
        let wipe = format!("\r{}\r", " ".repeat(MORE.len()));
        let take = match b {
            b' ' => self.device.spec.page_lines.unwrap_or(1).max(1),
            b'\r' | b'\n' => 1,
            b'q' | b'Q' => {
                self.pending.clear();
                return format!("{wipe}\r\n{}", self.prompt()).into_bytes();
            }
            _ => return Vec::new(),
        };
        // The prompt is the last pending piece and needs no line of its own.
        let lines = take.min(self.pending.len());
        let shown: Vec<String> = self.pending.drain(..lines).collect();
        if self.pending.is_empty() {
            return format!("{wipe}{}", shown.join("\r\n")).into_bytes();
        }
        if self.pending.len() == 1 {
            let prompt = self.pending.remove(0);
            return format!("{wipe}{}\r\n{prompt}", shown.join("\r\n")).into_bytes();
        }
        format!("{wipe}{}\r\n{MORE}", shown.join("\r\n")).into_bytes()
    }

    fn record(&self, command: &str, answered: bool) {
        if let Ok(mut j) = self.journal.lock() {
            j.push(Asked { device: self.device.spec.name.clone(), command: command.to_string(), at_ms: now_ms(), answered });
        }
    }

    /// The reply to one command, and any change of mode it makes.
    fn answer(&mut self, command: &str) -> String {
        let p = self.platform();
        if p.is_logout(command) && !matches!(self.mode, Mode::Config(_)) {
            self.closed = true;
            return String::new();
        }
        if p.escalates(command) {
            if self.mode == Mode::Exec {
                if self.device.login.enable.is_some() {
                    self.awaiting_enable = true;
                } else {
                    self.mode = Mode::Privileged;
                }
            }
            return String::new();
        }
        if p.is_session_command(command) {
            return String::new();
        }
        if let Mode::Config(path) = &mut self.mode {
            let c = command.trim();
            if p == Platform::Fortios {
                // FortiOS's configuration is its own words, so every line of
                // it is kept, `end` and `next` included.
                match c {
                    "end" | "abort" => self.mode = Mode::Privileged,
                    "next" => {
                        path.pop();
                    }
                    _ if c.starts_with("edit ") || c.starts_with("config ") => {
                        path.push(c.split_whitespace().nth(1).unwrap_or_default().to_string());
                    }
                    _ if path.last().map(String::as_str) == Some("console") && c.starts_with("set output ") => {
                        self.paging_off = c.ends_with("standard");
                    }
                    _ if !c.starts_with("set ") && !c.starts_with("unset ") && !c.starts_with("append ") => {
                        // Inside a VDOM or `config global`, reads are
                        // answered as at the top.
                        return self.reply(command);
                    }
                    _ => {}
                }
            } else {
                match (p, c) {
                    (_, "end") => {
                        self.mode = Mode::Privileged;
                        self.typed.push(String::new());
                        return String::new();
                    }
                    (Platform::Panos | Platform::Junos, "exit" | "quit") => {
                        self.mode = Mode::Exec;
                        self.typed.push(String::new());
                        return String::new();
                    }
                    (_, "exit") => {
                        self.mode = Mode::Privileged;
                        self.typed.push(String::new());
                        return String::new();
                    }
                    (_, _) if c.starts_with("do ") => return self.reply(&c[3..]),
                    _ => {}
                }
            }
            self.configured.push(command.to_string());
            self.record(command, true);
            // An effect applies the moment its last line is typed.
            self.typed.push(normalise(command));
            self.effects.typed(&self.device.spec.name, &self.typed);
            return String::new();
        }
        if p.enters_config(command) {
            if p != Platform::Fortios && self.mode == Mode::Exec && matches!(p, Platform::CiscoIos | Platform::CiscoNxos | Platform::CiscoAsa | Platform::AristaEos) {
                return p.unknown(command);
            }
            let first = if p == Platform::Fortios { command.split_whitespace().last().unwrap_or_default().to_string() } else { String::new() };
            self.mode = Mode::Config(if first.is_empty() { Vec::new() } else { vec![first] });
            if p == Platform::Fortios {
                self.configured.push(command.to_string());
            }
            self.record(command, true);
            return String::new();
        }
        if p == Platform::CiscoIos && self.mode == Mode::Privileged {
            if let Some(r) = self.ios_exec(command) {
                return r;
            }
        }
        self.reply(command)
    }

    /// IOS's own commands around a change: a copy of the running
    /// configuration to flash, `configure replace` from that copy, what
    /// restoring the copy would change (`show archive config differences`
    /// against the running configuration), and the
    /// configuration rollback timer's status, which a device without
    /// `archive` (every simulated one) answers as not enabled. Written from
    /// Cisco's configuration replace and rollback guide; the wording has not
    /// been checked against a device.
    fn ios_exec(&mut self, command: &str) -> Option<String> {
        let c = command.split_whitespace().collect::<Vec<_>>().join(" ");
        let lower = c.to_ascii_lowercase();
        let device = self.device.spec.name.clone();
        if lower == "show archive config rollback timer" {
            self.record(command, true);
            return Some("Archive feature not enabled".into());
        }
        if let Some(rest) = lower.strip_prefix("show archive config differences ") {
            let words: Vec<&str> = c[c.len() - rest.len()..].split_whitespace().collect();
            if let [file, against] = words[..] {
                if against.eq_ignore_ascii_case("system:running-config") {
                    self.record(command, true);
                    let key = slug("show running-config");
                    let base = self.device.replies.get(&key);
                    let Some(copy) = self.effects.reply_as_copied(&device, file, &key, base) else {
                        return Some(format!("%Error opening {file} (No such file or directory)"));
                    };
                    let now = self.lookup("show running-config");
                    return Some(contextual_diff(copy.as_deref().unwrap_or(""), now.as_deref().unwrap_or("")));
                }
            }
        }
        if let Some(dest) = lower.strip_prefix("copy running-config ").or_else(|| lower.strip_prefix("copy system:running-config ")) {
            let dest = &c[c.len() - dest.len()..];
            let file = dest.strip_prefix("flash:").or_else(|| dest.strip_prefix("FLASH:")).filter(|f| !f.is_empty() && !f.contains(' '))?;
            self.record(command, true);
            self.awaiting = Some(Awaiting::CopyName(file.to_string()));
            return Some(format!("Destination filename [{file}]? "));
        }
        if let Some(rest) = lower.strip_prefix("configure replace ") {
            let rest = &c[c.len() - rest.len()..];
            let force = rest.to_ascii_lowercase().ends_with(" force");
            let file = if force { &rest[..rest.len() - " force".len()] } else { rest }.trim().to_string();
            self.record(command, true);
            if !self.effects.has_copy(&device, &file) {
                return Some(format!("%Error opening {file} (No such file or directory)"));
            }
            if force {
                return Some(self.replace_from(&file));
            }
            self.awaiting = Some(Awaiting::ReplaceConfirm(file));
            return Some(REPLACE_QUESTION.into());
        }
        None
    }

    /// The line typed in answer to a command's question, and what the
    /// command then says.
    fn answered(&mut self, waiting: Awaiting, typed: &str) -> String {
        let device = self.device.spec.name.clone();
        match waiting {
            Awaiting::CopyName(offered) => {
                let file = match typed {
                    "" => format!("flash:{offered}"),
                    t if t.contains(':') => t.to_string(),
                    t => format!("flash:{t}"),
                };
                self.effects.copied(&device, &file);
                let bytes = self.lookup("show running-config").map(|r| r.len()).unwrap_or(0);
                format!("{bytes} bytes copied in 0.214 secs ({} bytes/sec)", bytes * 1000 / 214)
            }
            Awaiting::ReplaceConfirm(file) => {
                if matches!(typed.to_ascii_lowercase().as_str(), "y" | "yes") {
                    self.replace_from(&file)
                } else {
                    String::new()
                }
            }
        }
    }

    fn replace_from(&mut self, file: &str) -> String {
        if self.effects.replaced(&self.device.spec.name, file) {
            "Total number of passes: 1\nRollback Done".into()
        } else {
            format!("%Error opening {file} (No such file or directory)")
        }
    }

    /// The reply to `command` (an alias answered as its command) with the
    /// effects in force laid over the recorded one.
    fn lookup(&self, command: &str) -> Option<String> {
        let c = self.device.spec.aliases.get(command).map(String::as_str).unwrap_or(command);
        let key = slug(c);
        let base = self.device.replies.get(&key);
        match self.effects.reply(&self.device.spec.name, &key, base) {
            Some(laid) => laid,
            None => base.cloned(),
        }
    }

    fn reply(&self, command: &str) -> String {
        let p = self.platform();
        if self.device.spec.refuse.iter().any(|r| r.trim() == command.trim()) {
            self.record(command, false);
            return p.unknown(command);
        }
        let (base, filter) = match command.split_once(" | ") {
            Some((b, f)) => (b.trim(), Some(f)),
            None => (command, None),
        };
        let lookup = |c: &str| self.lookup(c);
        // The whole command first (a capture of a filtered command), then the
        // command with its filter applied here.
        if let Some(r) = lookup(command) {
            self.record(command, true);
            return r;
        }
        if let (Some(r), Some(f)) = (lookup(base), filter) {
            if let Some(kept) = filtered(&r, f) {
                self.record(command, true);
                return kept;
            }
        }
        self.record(command, false);
        p.unknown(command)
    }
}

/// What IOS's `show archive config differences <first> <second>` prints
/// for two configurations: under "Contextual Config Diffs:", each line only
/// the second holds marked `+` and each only the first holds marked `-`, a
/// line inside a block under that block's own line as context, the mark
/// set in after the indent. Lines are compared within their block, so a
/// `shutdown` added under one interface is not hidden by another's.
fn contextual_diff(first: &str, second: &str) -> String {
    // (block, line): a top-level line is its own block with no line.
    fn entries(text: &str) -> Vec<(String, Option<String>)> {
        let mut out = Vec::new();
        let mut block = String::new();
        for raw in text.lines() {
            let line = raw.trim_end();
            let bare = line.trim();
            if bare.is_empty() || bare == "!" || bare == "end" || bare.starts_with("Building configuration") || bare.starts_with("Current configuration") {
                continue;
            }
            if line.starts_with(' ') && !block.is_empty() {
                out.push((block.clone(), Some(bare.to_string())));
            } else {
                block = bare.to_string();
                out.push((block.clone(), None));
            }
        }
        out
    }
    fn only_in(a: &[(String, Option<String>)], b: &[(String, Option<String>)]) -> Vec<(String, Option<String>)> {
        let mut left: Vec<&(String, Option<String>)> = b.iter().collect();
        let mut out = Vec::new();
        for e in a {
            match left.iter().position(|x| *x == e) {
                Some(i) => {
                    left.remove(i);
                }
                None => out.push(e.clone()),
            }
        }
        out
    }
    let (a, b) = (entries(first), entries(second));
    let mut out = String::from("Contextual Config Diffs:\n");
    for (mark, lines) in [('-', only_in(&a, &b)), ('+', only_in(&b, &a))] {
        let mut shown_block: Option<String> = None;
        for (block, line) in lines {
            match line {
                None => {
                    out.push_str(&format!("{mark}{block}\n"));
                    shown_block = Some(block);
                }
                Some(l) => {
                    if shown_block.as_deref() != Some(block.as_str()) {
                        out.push_str(&format!("{block}\n"));
                        shown_block = Some(block);
                    }
                    out.push_str(&format!(" {mark}{l}\n"));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::{DeviceSpec, Login};
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    fn device(platform: Platform, privileged: bool) -> Arc<Device> {
        let mut replies = BTreeMap::new();
        replies.insert("show-version".into(), "Fake OS 1.0\nuptime is 1 day".into());
        replies.insert("show-running-config".into(), "hostname SW\n!\ninterface Gi1/0/1\n description up\n mtu 9000\n!\ninterface Gi1/0/2\n shutdown\n!\nend".into());
        let mut aliases = BTreeMap::new();
        aliases.insert("show run".into(), "show running-config".into());
        Arc::new(Device {
            spec: DeviceSpec { name: "SW".into(), address: "127.31.0.1".into(), mgmt: None, platform, dir: None, privileged, login: None, banner: None, prompt_user: None, aliases, refuse: Vec::new(), page_lines: None },
            login: Login { username: "u".into(), password: "p".into(), enable: Some("not-a-real-enable".into()) },
            replies,
        })
    }

    fn console(platform: Platform, privileged: bool) -> (Console, Journal) {
        let journal: Journal = Arc::new(Mutex::new(Vec::new()));
        (Console::new(device(platform, privileged), "u", Arc::clone(&journal)), journal)
    }

    fn said(c: &mut Console, typed: &str) -> String {
        String::from_utf8(c.input(typed.as_bytes())).unwrap()
    }

    /// A console paging at two lines: `--More--` after each two, space
    /// for the next two, and the prompt only once the reply is whole.
    #[test]
    fn a_paging_console_stops_at_more_and_a_space_shows_the_next_page() {
        let mut spec_dev = (*device(Platform::Fortios, true)).clone();
        spec_dev.spec.page_lines = Some(2);
        spec_dev.replies.insert("get-system-interface".into(), "one\ntwo\nthree\nfour\nfive".into());
        let journal: Journal = Arc::new(Mutex::new(Vec::new()));
        let mut c = Console::new(Arc::new(spec_dev), "u", journal);
        let first = said(&mut c, "get system interface\r");
        assert!(first.ends_with("one\r\ntwo\r\n--More-- "), "{first:?}");
        assert!(!first.contains(&c.prompt()), "no prompt while paging: {first:?}");
        let second = said(&mut c, " ");
        assert!(second.contains("three\r\nfour") && second.ends_with("--More-- "), "{second:?}");
        let last = said(&mut c, " ");
        assert!(last.contains("five") && last.ends_with(&c.prompt()), "{last:?}");
        // A key at the prompt is typed again.
        assert_eq!(said(&mut c, "g"), "g");
    }

    #[test]
    fn a_recorded_reply_is_echoed_answered_and_followed_by_the_prompt() {
        let (mut c, journal) = console(Platform::CiscoIos, true);
        assert_eq!(said(&mut c, "show version\n"), "show version\r\nFake OS 1.0\r\nuptime is 1 day\r\nSW#");
        let j = journal.lock().unwrap();
        assert_eq!(j.len(), 1);
        assert!(j[0].answered && j[0].command == "show version" && j[0].device == "SW");
    }

    #[test]
    fn a_line_may_arrive_in_pieces_and_cr_lf_ends_it_once() {
        let (mut c, _) = console(Platform::CiscoIos, true);
        assert_eq!(said(&mut c, "show ver"), "show ver", "echoed as typed");
        let out = said(&mut c, "sion\r\n");
        assert!(out.starts_with("sion\r\nFake OS"), "{out:?}");
        assert_eq!(out.matches("SW#").count(), 1, "{out:?}");
    }

    #[test]
    fn an_unknown_command_gets_the_platform_s_own_refusal_and_is_journalled_as_unanswered() {
        let (mut c, journal) = console(Platform::CiscoIos, true);
        assert!(said(&mut c, "show ip bgp summary\n").contains("% Invalid input detected"));
        let (mut f, _) = console(Platform::Fortios, true);
        assert!(said(&mut f, "get router info bgp summary\n").contains("Command fail"));
        assert!(!journal.lock().unwrap()[0].answered);
    }

    #[test]
    fn a_filter_is_applied_to_the_recorded_reply() {
        let (mut c, _) = console(Platform::CiscoIos, true);
        let out = said(&mut c, "show running-config | include mtu\n");
        assert!(out.contains(" mtu 9000") && !out.contains("hostname"), "{out:?}");
        let out = said(&mut c, "show running-config | section Gi1/0/2\n");
        assert!(out.contains(" shutdown") && !out.contains("mtu"), "{out:?}");
        assert!(said(&mut c, "show run\n").contains("hostname SW"), "an alias answers as its command");
    }

    #[test]
    fn a_filter_is_a_regular_expression_as_the_device_reads_it() {
        let (mut c, _) = console(Platform::CiscoIos, true);
        let out = said(&mut c, "show running-config | include ^hostname|^interface\n");
        assert!(out.contains("hostname SW") && out.contains("interface Gi1/0/1") && !out.contains(" mtu"), "{out:?}");
        let out = said(&mut c, "show running-config | exclude ^ |^!\n");
        assert!(out.contains("hostname SW") && !out.contains(" shutdown") && !out.contains("\r\n!"), "{out:?}");
    }

    #[test]
    fn a_command_the_device_refuses_is_refused_though_its_file_name_is_shared() {
        let mut d = (*device(Platform::CiscoIos, true)).clone();
        d.replies.insert("show-mac-address-table".into(), "Mac Address Table".into());
        d.spec.refuse = vec!["show mac-address-table".into()];
        let journal: Journal = Arc::new(Mutex::new(Vec::new()));
        let mut c = Console::new(Arc::new(d), "u", journal);
        assert!(said(&mut c, "show mac-address-table\n").contains("% Invalid input"));
        assert!(said(&mut c, "show mac address-table\n").contains("Mac Address Table"));
    }

    #[test]
    fn enable_asks_for_its_password_and_only_the_right_one_makes_the_session_privileged() {
        let (mut c, _) = console(Platform::CiscoAsa, false);
        assert!(c.greeting().ends_with(b"SW>"));
        assert!(said(&mut c, "enable\n").ends_with("Password: "));
        let refused = said(&mut c, "wrong\n");
        assert!(refused.contains("Invalid password") && !refused.contains("wrong"), "the password is not echoed: {refused:?}");
        said(&mut c, "enable\n");
        assert!(said(&mut c, "not-a-real-enable\n").ends_with("SW#"));
    }

    #[test]
    fn configuration_lines_are_kept_and_end_returns_to_the_privileged_prompt() {
        let (mut c, _) = console(Platform::CiscoIos, true);
        assert!(said(&mut c, "configure terminal\n").ends_with("SW(config)#"));
        said(&mut c, "interface Gi1/0/2\n");
        said(&mut c, "no shutdown\n");
        assert!(said(&mut c, "end\n").ends_with("SW#"));
        assert_eq!(c.configured, vec!["interface Gi1/0/2", "no shutdown"]);
    }

    #[test]
    fn fortios_answers_reads_inside_a_vdom_and_end_leaves_it() {
        let (mut c, _) = console(Platform::Fortios, true);
        assert!(said(&mut c, "config vdom\n").ends_with("SW (vdom) # "));
        assert!(said(&mut c, "edit root\n").ends_with("SW (root) # "));
        assert!(said(&mut c, "show version\n").contains("Fake OS"));
        assert!(said(&mut c, "end\n").ends_with("SW # "));
    }

    #[test]
    fn panos_puts_the_user_in_its_prompt_and_session_settings_answer_nothing() {
        let (mut c, _) = console(Platform::Panos, true);
        assert!(c.greeting().ends_with(b"u@SW> "));
        assert_eq!(said(&mut c, "set cli pager off\n"), "set cli pager off\r\nu@SW> ");
    }

    #[test]
    fn the_archive_differences_mark_each_line_under_its_own_block() {
        let first = "hostname SW\n!\ninterface Gi1/0/1\n description up\n!\ninterface Gi1/0/2\n shutdown\n!\nend";
        let second = "hostname SW\n!\ninterface Gi1/0/1\n description up\n shutdown\n!\ninterface Gi1/0/2\n shutdown\n!\nip route 0.0.0.0 0.0.0.0 192.0.2.1\nend";
        let d = contextual_diff(first, second);
        assert_eq!(d, "Contextual Config Diffs:\ninterface Gi1/0/1\n +shutdown\n+ip route 0.0.0.0 0.0.0.0 192.0.2.1\n", "{d}");
        assert_eq!(contextual_diff(second, first), "Contextual Config Diffs:\ninterface Gi1/0/1\n -shutdown\n-ip route 0.0.0.0 0.0.0.0 192.0.2.1\n");
        assert_eq!(contextual_diff(first, first), "Contextual Config Diffs:\n", "the same configuration shows nothing");
    }

    #[test]
    fn exit_closes_the_session() {
        let (mut c, _) = console(Platform::CiscoIos, true);
        said(&mut c, "exit\n");
        assert!(c.is_closed());
    }
}
