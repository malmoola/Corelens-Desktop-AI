//! One CLI session on a simulated device: bytes in, bytes out.
//!
//! Kept apart from SSH so that it is tested on its own and so that another
//! transport (telnet) can carry it unchanged.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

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
}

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
        Console { device, user: user.to_string(), mode, line: Vec::new(), awaiting_enable: false, after_cr: false, configured: Vec::new(), journal, closed: false }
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
        format!("{echo}{}{}", crlf(&body), self.prompt()).into_bytes()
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
                        return String::new();
                    }
                    (Platform::Panos | Platform::Junos, "exit" | "quit") => {
                        self.mode = Mode::Exec;
                        return String::new();
                    }
                    (_, "exit") => {
                        self.mode = Mode::Privileged;
                        return String::new();
                    }
                    (_, _) if c.starts_with("do ") => return self.reply(&c[3..]),
                    _ => {}
                }
            }
            self.configured.push(command.to_string());
            self.record(command, true);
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
        self.reply(command)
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
        let lookup = |c: &str| {
            let c = self.device.spec.aliases.get(c).map(String::as_str).unwrap_or(c);
            self.device.replies.get(&slug(c)).cloned()
        };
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
            spec: DeviceSpec { name: "SW".into(), address: "127.31.0.1".into(), mgmt: None, platform, dir: None, privileged, login: None, banner: None, prompt_user: None, aliases, refuse: Vec::new() },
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
    fn exit_closes_the_session() {
        let (mut c, _) = console(Platform::CiscoIos, true);
        said(&mut c, "exit\n");
        assert!(c.is_closed());
    }
}
