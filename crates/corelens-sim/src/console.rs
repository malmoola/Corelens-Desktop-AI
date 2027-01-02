//! One CLI session on a simulated device: bytes in, bytes out.
//!
//! Kept apart from SSH so that it is tested on its own and so that another
//! transport (telnet) can carry it unchanged.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::effects::{normalise, Effects};
use crate::network::{in_context, slug, Device};
use crate::platform::dialect::Said;
use crate::platform::{Mode, Platform};
use crate::Journal;

// The quirks of platforms built from vendor documentation: logins asked in
// the shell, keys that answer a question, one module each.
mod aireos;
mod aoss;

/// A documented platform's question that the next key or line answers.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Quirk {
    Aoss(aoss::Waiting),
    Aireos(aireos::Waiting),
}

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
    /// The reply it was answered from, by its key in the device's replies
    /// (`show-vlans`, or `ctx/show-route` inside a context), where it was
    /// answered from one.
    pub reply: Option<String>,
}

/// How the journal names a line typed at `enable`'s user-name question:
/// this, then the line.
pub const ENABLE_USER_TYPED: &str = "(typed at enable's user name) ";

pub struct Console {
    device: Arc<Device>,
    user: String,
    mode: Mode,
    /// Bytes typed since the last line ended.
    line: Vec<u8>,
    /// The next line is the enable password, not a command.
    awaiting_enable: bool,
    /// The next line is the user name `enable` asked for before its
    /// password: echoed, and kept in the journal as what was typed there.
    awaiting_enable_user: bool,
    /// A CR was the last byte, so an LF straight after it is the same line end.
    after_cr: bool,
    /// Lines typed in configuration mode, in order (what a change pushed).
    pub configured: Vec<String>,
    journal: Journal,
    closed: bool,
    /// What is left of a paged reply, its prompt last, while the pager waits.
    pending: Vec<String>,
    /// Lines of the paged reply shown so far, and its whole length without
    /// the prompt: what PAN-OS's and Junos's markers say.
    shown: usize,
    total: usize,
    /// The first line of the page on screen, counted from 1.
    screen_from: usize,
    /// The lines a page holds, or `None` when the session does not page:
    /// the device's `page_lines` until the session sets its own.
    page: Option<usize>,
    /// The context an ASA (`changeto context`) or a Palo Alto (`set system
    /// setting target-vsys`) session is in; a FortiGate's is its
    /// configuration path.
    context: Option<String>,
    /// FortiOS's post-login banner waits for `a` before the prompt.
    awaiting_banner: bool,
    /// Where each command whose reply stopped at the pager is written.
    paged: Option<Journal>,
    /// What configuration lines do to the network, shared by every session.
    effects: Arc<Effects>,
    /// The configuration lines typed, normalised, with an empty line each
    /// time the session left configuration mode: what effects match on.
    typed: Vec<String>,
    /// A command asked something and the next line is its answer.
    awaiting: Option<Awaiting>,
    /// The network's other devices, which this one's own `ssh` reaches.
    neighbours: Arc<Vec<Arc<Device>>>,
    /// The device an `ssh` typed here is asking the password for, and the
    /// user name it was given.
    hop_to: Option<(Arc<Device>, String)>,
    /// The same, while the client asks about the device's host key.
    hop_asks: Option<(Arc<Device>, String)>,
    /// The session on another device this one's `ssh` landed on: every
    /// byte goes to it until it ends.
    hop: Option<Box<Console>>,
    /// A documented platform's question waiting for its key or line.
    quirk: Option<Quirk>,
    /// Commands typed so far, which a prompt that counts them shows.
    count: usize,
    /// The reply the command being answered was read from, for the journal.
    served: std::sync::Mutex<Option<String>>,
}

/// The question a command asked before it finishes.
enum Awaiting {
    /// `copy running-config flash:<file>`: the destination file name.
    CopyName(String),
    /// `configure replace <file>` without `force`: whether to go ahead.
    ReplaceConfirm(String),
    /// A session command's own question: what is printed after a `y`, and
    /// after anything else.
    Question { yes: String, no: String },
}

/// What IOS asks before `configure replace` without `force`.
const REPLACE_QUESTION: &str = "This will apply all necessary additions and deletions\nto replace the current running configuration with the\ncontents of the specified configuration file, which is\nassumed to be a complete configuration, not a partial\nconfiguration. Enter Y if you are sure you want to proceed. ? [no]: ";

/// What a FortiGate with `post-login-banner` enabled asks after its banner.
/// From Fortinet's administration guide; not checked against a device.
const BANNER_QUESTION: &str = "(Press 'a' to accept):";

/// The user and the address of an `ssh` to another device, in the forms
/// the device's own client takes: FortiOS's `execute ssh user@host`; on
/// the others `ssh -l user host` and `ssh user@host`. Another port than 22
/// may be named, as each client takes it, and is given with them.
fn hop_command(p: Platform, command: &str) -> Option<(String, String, u16)> {
    let words: Vec<&str> = command.split_whitespace().collect();
    let at = |t: &str, port: &str| {
        t.split_once('@')
            .filter(|(u, h)| !u.is_empty() && !h.is_empty())
            .and_then(|(u, h)| Some((u.to_string(), h.to_string(), port.parse().ok()?)))
    };
    match (p, words.as_slice()) {
        (Platform::Fortios, ["execute", "ssh", target]) => at(target, "22"),
        (Platform::Fortios, ["execute", "ssh", target, port]) => at(target, port),
        (Platform::Fortios, _) => None,
        (_, ["ssh", "-l", user, host]) => Some((user.to_string(), host.to_string(), 22)),
        (_, ["ssh", "-l", user, "-p", port, host]) => {
            Some((user.to_string(), host.to_string(), port.parse().ok()?))
        }
        (_, ["ssh", target]) => at(target, "22"),
        (_, ["ssh", target, "port", port]) => at(target, port),
        _ => None,
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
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
    let re = regex::Regex::new(pattern).unwrap_or_else(|_| {
        regex::Regex::new(&regex::escape(pattern)).expect("an escaped pattern is valid")
    });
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
        let mode = if device.spec.privileged {
            Mode::Privileged
        } else {
            Mode::Exec
        };
        // A platform that takes terminal options on the user name
        // (RouterOS) pages at the rows they set; a shell has no pager,
        // whatever length the device is given.
        let (user, rows) = device.spec.platform.login(user);
        let page = rows
            .or(device.spec.page_lines)
            .filter(|n| *n > 0 && device.spec.platform.has_pager());
        Console {
            device,
            user: user.to_string(),
            mode,
            line: Vec::new(),
            awaiting_enable: false,
            awaiting_enable_user: false,
            after_cr: false,
            configured: Vec::new(),
            journal,
            closed: false,
            pending: Vec::new(),
            shown: 0,
            total: 0,
            screen_from: 1,
            page,
            context: None,
            awaiting_banner: false,
            paged: None,
            effects: Arc::new(Effects::none()),
            typed: Vec::new(),
            awaiting: None,
            neighbours: Arc::new(Vec::new()),
            hop_to: None,
            hop_asks: None,
            hop: None,
            quirk: None,
            count: 0,
            served: std::sync::Mutex::new(None),
        }
    }

    /// The devices this one's own `ssh` reaches: the network's devices that
    /// are up. Through it a session reaches another device as an engineer
    /// at this one's prompt would.
    pub fn with_neighbours(mut self, neighbours: Arc<Vec<Arc<Device>>>) -> Console {
        self.neighbours = neighbours;
        self
    }

    /// The session answers with `effects` laid over the recorded replies,
    /// and the configuration lines it types set them off and take them back.
    pub fn with_effects(mut self, effects: Arc<Effects>) -> Console {
        self.effects = effects;
        self
    }

    /// Every command whose reply stops at the pager is written to `paged`.
    pub fn with_paged(mut self, paged: Journal) -> Console {
        self.paged = Some(paged);
        self
    }

    /// The session pages nothing: an exec channel has no terminal to page.
    pub fn without_pager(&mut self) {
        self.page = None;
    }

    fn platform(&self) -> Platform {
        self.device.spec.platform
    }

    /// A documented platform's own greeting, where it has one.
    fn documented_greeting(&mut self) -> Option<Vec<u8>> {
        match self.platform() {
            Platform::Aoss => Some(self.aoss_greeting()),
            Platform::CiscoWlcAireos => Some(self.aireos_greeting()),
            _ => None,
        }
    }

    /// A key that answers a documented platform's question, where one is
    /// waiting for a key.
    fn documented_key(&mut self, b: u8) -> Option<Vec<u8>> {
        match self.quirk.clone()? {
            Quirk::Aoss(waiting) => Some(self.aoss_key(waiting, b)),
            Quirk::Aireos(waiting) => Some(self.aireos_key(waiting, b)),
        }
    }

    /// A documented platform's own reply to a command (its logout's
    /// questions), where it has one.
    fn documented_answer(&mut self, command: &str) -> Option<String> {
        match self.platform() {
            Platform::Aoss => self.aoss_answer(command),
            Platform::CiscoWlcAireos => self.aireos_answer(command),
            _ => None,
        }
    }

    pub fn prompt(&self) -> String {
        let user = self
            .device
            .spec
            .prompt_user
            .clone()
            .unwrap_or_else(|| self.user.clone());
        let host = self
            .platform()
            .in_context(&self.device.spec.name, self.context.as_deref());
        self.platform()
            .prompt_after(&host, &user, &self.mode, self.count)
    }

    /// What the device prints when the shell opens: its banner, then the
    /// prompt, or on a FortiGate whose banner must be accepted, the
    /// question that waits for `a`.
    pub fn greeting(&mut self) -> Vec<u8> {
        if let Some(greeting) = self.documented_greeting() {
            return greeting;
        }
        let banner = self
            .device
            .spec
            .banner
            .as_deref()
            .map(crlf)
            .unwrap_or_default();
        if self.device.spec.banner_accept {
            self.awaiting_banner = true;
            return format!("\r\n{banner}{BANNER_QUESTION}").into_bytes();
        }
        format!("\r\n{banner}{}", self.prompt()).into_bytes()
    }

    /// The context the session is in: an ASA's or a Palo Alto's as
    /// switched, a FortiGate's VDOM (`config vdom` / `edit <name>`) or
    /// `global` from its configuration path.
    fn current_context(&self) -> Option<&str> {
        match (&self.mode, self.platform()) {
            (Mode::Config(path), Platform::Fortios) => match path.as_slice() {
                [vdom, name, ..] if vdom == "vdom" => Some(name.as_str()),
                [global, ..] if global == "global" => Some("global"),
                _ => None,
            },
            _ => self.context.as_deref(),
        }
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Whether the line being typed is a password, which is not echoed.
    fn secret_line(&self) -> bool {
        self.awaiting_enable || self.hop_to.is_some()
    }

    /// Bytes from the client; the reply to every whole line among them.
    pub fn input(&mut self, data: &[u8]) -> Vec<u8> {
        // Through to the device this one's `ssh` landed on, until that
        // session ends and this device's prompt is drawn again.
        if let Some(inner) = self.hop.as_mut() {
            let mut out = inner.input(data);
            if inner.is_closed() {
                let address = inner.device.spec.address.clone();
                self.hop = None;
                out.extend(
                    format!(
                        "\r\nConnection to {address} closed by foreign host.\r\n{}",
                        self.prompt()
                    )
                    .into_bytes(),
                );
            }
            return out;
        }
        let mut out = Vec::new();
        for &b in data {
            if self.closed {
                break;
            }
            if let Some(answered) = self.documented_key(b) {
                out.extend(answered);
                continue;
            }
            // At the banner's question one key answers it.
            if self.awaiting_banner {
                self.awaiting_banner = false;
                if b == b'a' {
                    out.extend(format!("a\r\n{}", self.prompt()).into_bytes());
                } else {
                    self.closed = true;
                }
                continue;
            }
            // At the pager's marker a key is not typed into a line: it pages.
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
                    if self.line.pop().is_some() && !self.secret_line() {
                        out.extend_from_slice(b"\x08 \x08");
                    }
                }
                _ => {
                    self.after_cr = false;
                    self.line.push(b);
                    // A terminal echoes what is typed as it is typed (scrapli
                    // waits for the echo before it sends the return); a
                    // password is not echoed.
                    if !self.secret_line() {
                        out.push(b);
                    }
                }
            }
        }
        out
    }

    fn line_typed(&mut self, line: &str) -> Vec<u8> {
        if self.awaiting_enable_user {
            self.awaiting_enable_user = false;
            // Kept as typed, so a test can see what was sent as a user name.
            self.record(&format!("{ENABLE_USER_TYPED}{line}"), true);
            if line == self.device.login.username {
                self.awaiting_enable = true;
                return b"\r\nPassword: ".to_vec();
            }
            return format!("\r\n% Access denied\r\n\r\n{}", self.prompt()).into_bytes();
        }
        if self.awaiting_enable {
            self.awaiting_enable = false;
            // The password is not echoed.
            let right = self
                .device
                .login
                .enable
                .as_deref()
                .is_none_or(|e| e == line);
            if right {
                self.mode = Mode::Privileged;
                return format!("\r\n{}", self.prompt()).into_bytes();
            }
            let refusal = if self.platform() == Platform::CiscoAsa {
                "Invalid password"
            } else {
                "% Access denied"
            };
            return format!("\r\n{refusal}\r\n\r\n{}", self.prompt()).into_bytes();
        }
        if let Some(asked) = self.hop_asks.take() {
            if line == "yes" {
                self.hop_to = Some(asked);
                return b"\r\nPassword: ".to_vec();
            }
            return format!("\r\nHost key verification failed.\r\n{}", self.prompt()).into_bytes();
        }
        if let Some((device, user)) = self.hop_to.take() {
            // The password is not echoed, and is the far device's own login.
            if user == device.login.username && line == device.login.password {
                let mut inner = Console::new(Arc::clone(&device), &user, Arc::clone(&self.journal))
                    .with_effects(Arc::clone(&self.effects))
                    .with_neighbours(Arc::clone(&self.neighbours));
                if let Some(paged) = &self.paged {
                    inner = inner.with_paged(Arc::clone(paged));
                }
                let mut out = b"\r\n".to_vec();
                out.extend(inner.greeting());
                self.hop = Some(Box::new(inner));
                return out;
            }
            return format!("\r\n% Authentication failed\r\n\r\n{}", self.prompt()).into_bytes();
        }
        if let Some(waiting) = self.awaiting.take() {
            let body = self.answered(waiting, line.trim());
            return format!("\r\n{}{}", crlf(&body), self.prompt()).into_bytes();
        }
        let command = line.trim();
        // The line itself was echoed as it was typed; its end is echoed here.
        let mut echo = "\r\n".to_string();
        if command.is_empty() {
            return format!("{echo}{}", self.prompt()).into_bytes();
        }
        self.count += 1;
        // What some platforms draw after the line end (RouterOS: the
        // prompt and the command again), and a command that asks for its
        // reply unpaged. A reply recorded for the whole line is that line's;
        // otherwise the command without the argument is answered.
        echo.push_str(&self.platform().after_echo(&self.prompt(), command));
        let (command, unpaged) = match self.platform().unpaged(command) {
            Some(_) if self.lookup(command).is_some() => (command, true),
            Some(c) => (c, true),
            None => (command, false),
        };
        let body = self.answer(command);
        if self.closed {
            return echo.into_bytes();
        }
        if self.awaiting_enable_user {
            return format!("{echo}{}", self.platform().enable_user_prompt()).into_bytes();
        }
        if self.awaiting_enable || self.hop_to.is_some() {
            return format!("{echo}Password: ").into_bytes();
        }
        if let Some((device, _)) = &self.hop_asks {
            let (host, key) = (&device.spec.address, device.spec.hop_key.as_deref());
            return format!("{echo}The authenticity of host '{host}' can't be established.\r\nED25519 key fingerprint is {}.\r\nAre you sure you want to continue connecting (yes/no/[fingerprint])? ", key.unwrap_or_default()).into_bytes();
        }
        if self.awaiting.is_some() || self.quirk.is_some() {
            // A question waits on its own line, with no prompt after it.
            return format!("{echo}{}", body.replace('\n', "\r\n")).into_bytes();
        }
        let whole = format!(
            "{}{}",
            crlf(&body),
            self.platform().closing_prompt(self.prompt())
        );
        match self.page {
            Some(n) if !unpaged && whole.split("\r\n").count() > n + 1 => {
                let mut lines: Vec<String> = whole.split("\r\n").map(str::to_string).collect();
                self.total = lines.len() - 1;
                let rest = lines.split_off(n);
                self.pending = rest;
                self.shown = n;
                self.screen_from = 1;
                if let Some(Ok(mut p)) = self.paged.as_ref().map(|p| p.lock()) {
                    p.push(Asked {
                        device: self.device.spec.name.clone(),
                        command: command.to_string(),
                        at_ms: now_ms(),
                        answered: true,
                        reply: None,
                    });
                }
                format!("{echo}{}\r\n{}", lines.join("\r\n"), self.marker()).into_bytes()
            }
            _ => format!("{echo}{whole}").into_bytes(),
        }
    }

    /// The pager's marker for the page on screen.
    fn marker(&self) -> String {
        self.platform()
            .more(self.screen_from, self.shown, self.total)
    }

    /// A key pressed at the pager's marker: the marker is wiped, then the
    /// next page (space), one line (Enter) or nothing more (`q`).
    fn page_key(&mut self, b: u8) -> Vec<u8> {
        let wipe = self.platform().wipe(&self.marker());
        let take = match b {
            b' ' => self.page.unwrap_or(1).max(1),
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
        self.screen_from = self.shown + 1;
        self.shown += lines;
        if self.pending.is_empty() {
            return format!("{wipe}{}", shown.join("\r\n")).into_bytes();
        }
        if self.pending.len() == 1 {
            let prompt = self.pending.remove(0);
            return format!("{wipe}{}\r\n{prompt}", shown.join("\r\n")).into_bytes();
        }
        format!("{wipe}{}\r\n{}", shown.join("\r\n"), self.marker()).into_bytes()
    }

    /// An ASA's `changeto context <name>` / `changeto system`, or a Palo
    /// Alto's `set system setting target-vsys <name|none>`: the session
    /// moves into a context the device has, and its prompt says so. `None`
    /// when the command is not one of these. The Palo Alto's replies are
    /// written from its CLI guide and have not been checked against a
    /// device.
    fn switch_context(&mut self, command: &str) -> Option<String> {
        let p = self.platform();
        let words: Vec<&str> = command.split_whitespace().collect();
        let (name, back) = match (p, words.as_slice()) {
            (Platform::CiscoAsa, ["changeto", "system"]) => (None, String::new()),
            (Platform::CiscoAsa, ["changeto", "context", name]) => (Some(*name), String::new()),
            (Platform::CiscoAsa, ["changeto", ..]) => return Some(p.unknown(command)),
            (Platform::Panos, ["set", "system", "setting", "target-vsys", name]) => {
                let name = (*name != "none").then_some(*name);
                (
                    name,
                    format!("Session target vsys changed to {}", name.unwrap_or("none")),
                )
            }
            _ => return None,
        };
        let contexts = &self.device.spec.contexts;
        // A device in single context mode, or with one vsys, has no such command.
        if contexts.is_empty() {
            self.record(command, false);
            return Some(p.unknown(command));
        }
        if let Some(n) = name {
            if !contexts.iter().any(|c| c == n) {
                self.record(command, false);
                return Some(match p {
                    Platform::CiscoAsa => format!("ERROR: Context '{n}' has not been configured"),
                    _ => format!("Server error : {n} is not a valid vsys"),
                });
            }
        }
        self.context = name.map(str::to_string);
        self.record(command, true);
        Some(back)
    }

    fn record(&self, command: &str, answered: bool) {
        if let Ok(mut j) = self.journal.lock() {
            let reply = self.served.lock().ok().and_then(|mut s| s.take());
            j.push(Asked {
                device: self.device.spec.name.clone(),
                command: command.to_string(),
                at_ms: now_ms(),
                answered,
                reply,
            });
        }
    }

    /// `ssh` typed at this device's prompt, in the form its platform
    /// takes: the far device's password is asked for next, or the client
    /// says why it cannot connect, in the words a Cisco client uses.
    fn start_hop(&mut self, command: &str, user: &str, address: &str, port: u16) -> String {
        let Some(device) = self
            .neighbours
            .iter()
            .find(|d| d.spec.address == address || d.spec.name == address)
            .cloned()
        else {
            self.record(command, false);
            return "% Connection timed out; remote host not responding".into();
        };
        if !device.spec.transport.ssh() || device.spec.hop_port.is_some_and(|p| p != port) {
            self.record(command, false);
            return "% Connection refused by remote host".into();
        }
        self.record(command, true);
        let to = Some((Arc::clone(&device), user.to_string()));
        if device.spec.hop_key.is_some() {
            self.hop_asks = to;
        } else {
            self.hop_to = to;
        }
        String::new()
    }

    /// The reply to one command, and any change of mode it makes.
    fn answer(&mut self, command: &str) -> String {
        if let Ok(mut s) = self.served.lock() {
            *s = None;
        }
        if let Some(reply) = self.documented_answer(command) {
            return reply;
        }
        let p = self.platform();
        if let Some(said) = p.dialect().and_then(|d| d.said(command, &self.mode)) {
            return self.said(said);
        }
        if p.is_logout(command) && !matches!(self.mode, Mode::Config(_)) {
            self.closed = true;
            return String::new();
        }
        if !matches!(self.mode, Mode::Config(_)) {
            if let Some((user, address, port)) = hop_command(p, command) {
                return self.start_hop(command, &user, &address, port);
            }
        }
        if p.escalates(command) {
            if self.mode == Mode::Exec {
                if self.device.login.enable.is_some()
                    && p.enable_asks_password()
                    && self.device.login.enable_asks_user
                {
                    self.awaiting_enable_user = true;
                } else if self.device.login.enable.is_some() && p.enable_asks_password() {
                    self.awaiting_enable = true;
                } else {
                    self.mode = Mode::Privileged;
                }
            }
            return String::new();
        }
        if self
            .device
            .spec
            .refuse
            .iter()
            .any(|r| r.trim() == command.trim())
        {
            self.record(command, false);
            return p.unknown(command);
        }
        if let Some(page) = p.sets_paging(command) {
            self.page = page;
            return String::new();
        }
        if p.is_session_command(command) {
            return String::new();
        }
        if let Some(reply) = self.switch_context(command) {
            return reply;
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
                    _ if path.last().map(String::as_str) == Some("console")
                        && c.starts_with("set output ") =>
                    {
                        self.page = if c.ends_with("standard") {
                            None
                        } else {
                            self.device.spec.page_lines.or(Some(p.page_length()))
                        };
                    }
                    _ if !c.starts_with("set ")
                        && !c.starts_with("unset ")
                        && !c.starts_with("append ") =>
                    {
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
                    (Platform::CiscoIos, _) => {
                        if let Some(said) = self.ios_key(c) {
                            return said;
                        }
                    }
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
            if p != Platform::Fortios
                && self.mode == Mode::Exec
                && matches!(
                    p,
                    Platform::CiscoIos
                        | Platform::CiscoNxos
                        | Platform::CiscoAsa
                        | Platform::AristaEos
                )
            {
                return p.unknown(command);
            }
            let first = if p == Platform::Fortios {
                command
                    .split_whitespace()
                    .last()
                    .unwrap_or_default()
                    .to_string()
            } else {
                String::new()
            };
            self.mode = Mode::Config(if first.is_empty() {
                Vec::new()
            } else {
                vec![first]
            });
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

    /// `crypto key generate rsa` in IOS's configuration mode: the key pair
    /// is made under its label (the device's own name where none is given)
    /// and kept outside the running configuration, with what IOS prints
    /// while it makes one; under a name it already has a key under, IOS
    /// asks whether to replace it, and nothing is made until it is answered
    /// yes. Written from the command's examples in Cisco's IOS Security
    /// Command Reference; not checked against a device.
    fn ios_key(&mut self, line: &str) -> Option<String> {
        let w: Vec<&str> = line.split_whitespace().collect();
        let lower: Vec<String> = w.iter().map(|x| x.to_ascii_lowercase()).collect();
        if !(lower.len() >= 4 && lower[..4] == ["crypto", "key", "generate", "rsa"]) {
            return None;
        }
        let after = |word: &str| {
            lower
                .iter()
                .position(|x| x == word)
                .and_then(|i| w.get(i + 1))
                .map(|v| v.to_string())
        };
        let device = self.device.spec.name.clone();
        let label = after("label").unwrap_or_else(|| format!("{device}.sim.test"));
        let modulus: u32 = after("modulus")
            .and_then(|m| m.parse().ok())
            .unwrap_or(2048);
        self.record(line, true);
        let made = format!("The name for the keys will be: {label}\n\n% The key modulus size is {modulus} bits\n% Generating {modulus} bit RSA keys, keys will be non-exportable...\n[OK] (elapsed time was 1 seconds)");
        if self.effects.keys(&device).iter().any(|(n, _)| *n == label) {
            self.awaiting = Some(Awaiting::Question {
                yes: made,
                no: String::new(),
            });
            return Some(format!("% You already have RSA keys defined named {label}.\n% Do you really want to replace them? [yes/no]: "));
        }
        self.effects.key_made(&device, &label, modulus);
        Some(made)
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
        if let Some(rest) = lower.strip_prefix("show crypto key mypubkey rsa") {
            let named = c[c.len() - rest.len()..].trim().to_string();
            self.record(command, true);
            return Some(
                self.effects
                    .keys(&device)
                    .into_iter()
                    .filter(|(n, _)| named.is_empty() || *n == named)
                    .map(|(n, _)| {
                        format!("% Key pair was generated at: 00:00:00 UTC Jan 1 2026\nKey name: {n}\nKey type: RSA KEYS\n Storage Device: private-config\n Usage: General Purpose Key\n Key is not exportable.\n Key Data:\n  30820122 300D0609 2A864886 F70D0101 01050003 82010F00\n")
                    })
                    .collect(),
            );
        }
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
                    return Some(contextual_diff(
                        copy.as_deref().unwrap_or(""),
                        now.as_deref().unwrap_or(""),
                    ));
                }
            }
        }
        if let Some(dest) = lower
            .strip_prefix("copy running-config ")
            .or_else(|| lower.strip_prefix("copy system:running-config "))
        {
            let dest = &c[c.len() - dest.len()..];
            let file = dest
                .strip_prefix("flash:")
                .or_else(|| dest.strip_prefix("FLASH:"))
                .filter(|f| !f.is_empty() && !f.contains(' '))?;
            self.record(command, true);
            self.awaiting = Some(Awaiting::CopyName(file.to_string()));
            return Some(format!("Destination filename [{file}]? "));
        }
        if let Some(rest) = lower.strip_prefix("configure replace ") {
            let rest = &c[c.len() - rest.len()..];
            let force = rest.to_ascii_lowercase().ends_with(" force");
            let file = if force {
                &rest[..rest.len() - " force".len()]
            } else {
                rest
            }
            .trim()
            .to_string();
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

    /// What one of a dialect's session commands does: nothing is recorded,
    /// as no session command of the first eight platforms is.
    fn said(&mut self, said: Said) -> String {
        match said {
            Said::Setting { reply, paging } => {
                if let Some(page) = paging {
                    self.page = page;
                }
                reply
            }
            Said::Asks { question, yes, no } => {
                self.awaiting = Some(Awaiting::Question { yes, no });
                question
            }
            Said::Moves(mode) => {
                if matches!(self.mode, Mode::Config(_)) && !matches!(mode, Mode::Config(_)) {
                    self.typed.push(String::new());
                }
                self.mode = mode;
                String::new()
            }
            Said::Ends => {
                self.closed = true;
                String::new()
            }
        }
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
                let bytes = self
                    .lookup("show running-config")
                    .map(|r| r.len())
                    .unwrap_or(0);
                format!(
                    "{bytes} bytes copied in 0.214 secs ({} bytes/sec)",
                    bytes * 1000 / 214
                )
            }
            Awaiting::ReplaceConfirm(file) => {
                if matches!(typed.to_ascii_lowercase().as_str(), "y" | "yes") {
                    self.replace_from(&file)
                } else {
                    String::new()
                }
            }
            Awaiting::Question { yes, no } => {
                if matches!(typed.to_ascii_lowercase().as_str(), "y" | "yes") {
                    yes
                } else {
                    no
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
        let c = self
            .device
            .spec
            .aliases
            .get(command)
            .map(String::as_str)
            .unwrap_or(command);
        let key = slug(c);
        let served = |k: &str| {
            if let Ok(mut s) = self.served.lock() {
                *s = Some(k.to_string());
            }
        };
        // Inside a context its own reply first, then the device's.
        if let Some((k, r)) = self
            .current_context()
            .map(|ctx| in_context(ctx, &key))
            .and_then(|k| self.device.replies.get(&k).map(|r| (k, r)))
        {
            served(&k);
            return Some(r.clone());
        }
        let base = self.device.replies.get(&key);
        let found = match self.effects.reply(&self.device.spec.name, &key, base) {
            Some(laid) => laid,
            None => base.cloned(),
        };
        if found.is_some() && base.is_some() {
            served(&key);
        }
        found
    }

    fn reply(&self, command: &str) -> String {
        let p = self.platform();
        if self
            .device
            .spec
            .refuse
            .iter()
            .any(|r| r.trim() == command.trim())
        {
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
            if bare.is_empty()
                || bare == "!"
                || bare == "end"
                || bare.starts_with("Building configuration")
                || bare.starts_with("Current configuration")
            {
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
    fn only_in(
        a: &[(String, Option<String>)],
        b: &[(String, Option<String>)],
    ) -> Vec<(String, Option<String>)> {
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
            spec: DeviceSpec {
                name: "SW".into(),
                address: "127.31.0.1".into(),
                mgmt: None,
                platform,
                dir: None,
                privileged,
                login: None,
                banner: None,
                prompt_user: None,
                os_hint: None,
                aliases,
                refuse: Vec::new(),
                page_lines: None,
                login_banner: None,
                banner_accept: false,
                contexts: Vec::new(),
                transport: Default::default(),
                hop_port: None,
                hop_key: None,
            },
            login: Login {
                username: "u".into(),
                password: "p".into(),
                enable: Some("not-a-real-enable".into()),
                enable_asks_user: false,
            },
            replies,
        })
    }

    fn console(platform: Platform, privileged: bool) -> (Console, Journal) {
        let journal: Journal = Arc::new(Mutex::new(Vec::new()));
        (
            Console::new(device(platform, privileged), "u", Arc::clone(&journal)),
            journal,
        )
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
        spec_dev.replies.insert(
            "get-system-interface".into(),
            "one\ntwo\nthree\nfour\nfive".into(),
        );
        let journal: Journal = Arc::new(Mutex::new(Vec::new()));
        let mut c = Console::new(Arc::new(spec_dev), "u", journal);
        let first = said(&mut c, "get system interface\r");
        assert!(first.ends_with("one\r\ntwo\r\n--More-- "), "{first:?}");
        assert!(
            !first.contains(&c.prompt()),
            "no prompt while paging: {first:?}"
        );
        let second = said(&mut c, " ");
        assert!(
            second.contains("three\r\nfour") && second.ends_with("--More-- "),
            "{second:?}"
        );
        let last = said(&mut c, " ");
        assert!(
            last.contains("five") && last.ends_with(&c.prompt()),
            "{last:?}"
        );
        // A key at the prompt is typed again.
        assert_eq!(said(&mut c, "g"), "g");
    }

    #[test]
    fn a_recorded_reply_is_echoed_answered_and_followed_by_the_prompt() {
        let (mut c, journal) = console(Platform::CiscoIos, true);
        assert_eq!(
            said(&mut c, "show version\n"),
            "show version\r\nFake OS 1.0\r\nuptime is 1 day\r\nSW#"
        );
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
        assert!(
            out.contains(" mtu 9000") && !out.contains("hostname"),
            "{out:?}"
        );
        let out = said(&mut c, "show running-config | section Gi1/0/2\n");
        assert!(out.contains(" shutdown") && !out.contains("mtu"), "{out:?}");
        assert!(
            said(&mut c, "show run\n").contains("hostname SW"),
            "an alias answers as its command"
        );
    }

    #[test]
    fn a_filter_is_a_regular_expression_as_the_device_reads_it() {
        let (mut c, _) = console(Platform::CiscoIos, true);
        let out = said(
            &mut c,
            "show running-config | include ^hostname|^interface\n",
        );
        assert!(
            out.contains("hostname SW")
                && out.contains("interface Gi1/0/1")
                && !out.contains(" mtu"),
            "{out:?}"
        );
        let out = said(&mut c, "show running-config | exclude ^ |^!\n");
        assert!(
            out.contains("hostname SW") && !out.contains(" shutdown") && !out.contains("\r\n!"),
            "{out:?}"
        );
    }

    #[test]
    fn a_command_the_device_refuses_is_refused_though_its_file_name_is_shared() {
        let mut d = (*device(Platform::CiscoIos, true)).clone();
        d.replies
            .insert("show-mac-address-table".into(), "Mac Address Table".into());
        d.spec.refuse = vec!["show mac-address-table".into()];
        let journal: Journal = Arc::new(Mutex::new(Vec::new()));
        let mut c = Console::new(Arc::new(d), "u", journal);
        assert!(said(&mut c, "show mac-address-table\n").contains("% Invalid input"));
        assert!(said(&mut c, "show mac address-table\n").contains("Mac Address Table"));
    }

    /// Where the login says so, `enable` asks for a user name first, in
    /// the platform's words; the line typed there is echoed and kept, and
    /// only the login's own user name leads to the password.
    #[test]
    fn enable_can_ask_for_a_user_name_before_its_password() {
        for (platform, question) in [
            (Platform::Aoss, "Username: "),
            (Platform::RuckusIcx, "User Name:"),
        ] {
            let mut d = (*device(platform, false)).clone();
            d.login.enable_asks_user = true;
            let journal: Journal = Arc::new(Mutex::new(Vec::new()));
            let mut c = Console::new(Arc::new(d), "u", Arc::clone(&journal));
            assert!(said(&mut c, "enable\n").ends_with(question), "{platform:?}");
            let refused = said(&mut c, "someone-else\n");
            assert!(
                refused.contains("someone-else") && refused.contains("Access denied"),
                "{platform:?}: the user name is echoed: {refused:?}"
            );
            said(&mut c, "enable\n");
            assert!(said(&mut c, "u\n").ends_with("Password: "), "{platform:?}");
            assert!(
                said(&mut c, "not-a-real-enable\n")
                    .trim_end()
                    .ends_with('#'),
                "{platform:?}"
            );
            let typed: Vec<String> = journal
                .lock()
                .unwrap()
                .iter()
                .filter_map(|a| {
                    a.command
                        .strip_prefix(ENABLE_USER_TYPED)
                        .map(str::to_string)
                })
                .collect();
            assert_eq!(typed, ["someone-else", "u"], "{platform:?}");
        }
    }

    #[test]
    fn enable_asks_for_its_password_and_only_the_right_one_makes_the_session_privileged() {
        let (mut c, _) = console(Platform::CiscoAsa, false);
        assert!(c.greeting().ends_with(b"SW>"));
        assert!(said(&mut c, "enable\n").ends_with("Password: "));
        let refused = said(&mut c, "wrong\n");
        assert!(
            refused.contains("Invalid password") && !refused.contains("wrong"),
            "the password is not echoed: {refused:?}"
        );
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
    fn a_key_is_made_outside_the_configuration_and_made_again_only_on_a_yes() {
        let (mut c, _) = console(Platform::CiscoIos, true);
        assert_eq!(
            said(&mut c, "show crypto key mypubkey rsa LAB-KEY\n")
                .lines()
                .filter(|l| l.contains("Key name"))
                .count(),
            0
        );
        said(&mut c, "configure terminal\n");
        let made = said(
            &mut c,
            "crypto key generate rsa general-keys label LAB-KEY modulus 2048\n",
        );
        assert!(
            made.contains("% The key modulus size is 2048 bits") && made.contains("[OK]"),
            "{made}"
        );
        assert!(c.configured.is_empty(), "{:?}", c.configured);
        let asked = said(
            &mut c,
            "crypto key generate rsa general-keys label LAB-KEY modulus 2048\n",
        );
        assert!(
            asked.contains("[yes/no]:") && !asked.contains("[OK]"),
            "{asked}"
        );
        assert!(!said(&mut c, "no\n").contains("[OK]"));
        said(&mut c, "end\n");
        let listed = said(&mut c, "show crypto key mypubkey rsa LAB-KEY\n");
        assert!(listed.contains("Key name: LAB-KEY"), "{listed}");
        assert!(!said(&mut c, "show crypto key mypubkey rsa OTHER\n").contains("Key name"));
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
        assert_eq!(
            said(&mut c, "set cli pager off\n"),
            "set cli pager off\r\nu@SW> "
        );
    }

    #[test]
    fn the_archive_differences_mark_each_line_under_its_own_block() {
        let first = "hostname SW\n!\ninterface Gi1/0/1\n description up\n!\ninterface Gi1/0/2\n shutdown\n!\nend";
        let second = "hostname SW\n!\ninterface Gi1/0/1\n description up\n shutdown\n!\ninterface Gi1/0/2\n shutdown\n!\nip route 0.0.0.0 0.0.0.0 192.0.2.1\nend";
        let d = contextual_diff(first, second);
        assert_eq!(d, "Contextual Config Diffs:\ninterface Gi1/0/1\n +shutdown\n+ip route 0.0.0.0 0.0.0.0 192.0.2.1\n", "{d}");
        assert_eq!(contextual_diff(second, first), "Contextual Config Diffs:\ninterface Gi1/0/1\n -shutdown\n-ip route 0.0.0.0 0.0.0.0 192.0.2.1\n");
        assert_eq!(
            contextual_diff(first, first),
            "Contextual Config Diffs:\n",
            "the same configuration shows nothing"
        );
    }

    fn paging(platform: Platform, lines: usize) -> Console {
        let mut d = (*device(platform, true)).clone();
        d.spec.page_lines = Some(lines);
        d.replies.insert(
            "show-long".into(),
            (1..=5)
                .map(|i| format!("line {i}"))
                .collect::<Vec<_>>()
                .join("\n"),
        );
        Console::new(Arc::new(d), "u", Arc::new(Mutex::new(Vec::new())))
    }

    /// A device whose paging command is refused (command authorization
    /// denying `terminal length`) answers it as unknown and goes on paging.
    #[test]
    fn a_refused_paging_command_leaves_the_pager_on() {
        let mut d = (*device(Platform::CiscoIos, true)).clone();
        d.spec.page_lines = Some(2);
        d.spec.refuse = vec!["terminal length 0".into()];
        d.replies
            .insert("show-long".into(), "one\ntwo\nthree".into());
        let journal: Journal = Arc::new(Mutex::new(Vec::new()));
        let mut c = Console::new(Arc::new(d), "u", Arc::clone(&journal));
        assert!(said(&mut c, "terminal length 0\n").contains("Invalid input"));
        assert!(said(&mut c, "show long\n").ends_with("two\r\n --More-- "));
        assert!(
            !journal.lock().unwrap()[0].answered,
            "the refusal is recorded as unanswered"
        );
    }

    /// Each platform stops at its own marker and wipes it its own way
    /// before the next page: an FTD as the ASA does.
    #[test]
    fn each_platform_pages_with_its_own_marker_and_wipes_it() {
        let cases: &[(Platform, &str, &str)] = &[
            (Platform::CiscoIos, " --More-- ", "\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08          \x08\x08\x08\x08\x08\x08\x08\x08\x08\x08"),
            (Platform::AristaEos, " --More-- ", "\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08          \x08\x08\x08\x08\x08\x08\x08\x08\x08\x08"),
            (Platform::CiscoNxos, "\x1b[7m--More--\x1b[m", "\r\x1b[K"),
            (Platform::CiscoAsa, "<--- More --->", "\r              \r"),
            (Platform::CiscoFtd, "<--- More --->", "\r              \r"),
            (Platform::Fortios, "--More-- ", "\r         \r"),
            (Platform::Panos, "lines 1-2 ", "\r\x1b[K"),
            (Platform::Junos, "---(more 40%)---", "\r                \r"),
        ];
        for (platform, marker, wipe) in cases {
            let mut c = paging(*platform, 2);
            let first = said(&mut c, "show long\n");
            assert!(
                first.ends_with(&format!("line 1\r\nline 2\r\n{marker}")),
                "{platform:?}: {first:?}"
            );
            let second = said(&mut c, " ");
            assert!(second.starts_with(wipe), "{platform:?}: {second:?}");
            assert!(
                second.contains("line 3\r\nline 4\r\n"),
                "{platform:?}: {second:?}"
            );
            let last = said(&mut c, " ");
            assert!(
                last.ends_with(&format!("line 5\r\n{}", c.prompt())),
                "{platform:?}: {last:?}"
            );
        }
        // Less names the lines on screen; Junos says how far through it is.
        let mut pa = paging(Platform::Panos, 2);
        said(&mut pa, "show long\n");
        assert!(said(&mut pa, " ").ends_with("lines 3-4 "));
        let mut j = paging(Platform::Junos, 2);
        said(&mut j, "show long\n");
        assert!(said(&mut j, " ").ends_with("---(more 80%)---"));
    }

    /// The command each platform's session sends to stop paging stops it,
    /// for that session only; a length other than 0 pages at that length.
    #[test]
    fn each_platform_s_own_command_turns_paging_off() {
        let cases: &[(Platform, &str)] = &[
            (Platform::CiscoIos, "terminal length 0"),
            (Platform::CiscoNxos, "terminal length 0"),
            (Platform::AristaEos, "terminal length 0"),
            (Platform::CiscoAsa, "terminal pager 0"),
            (Platform::Junos, "set cli screen-length 0"),
            (Platform::Panos, "set cli pager off"),
        ];
        for (platform, off) in cases {
            let mut c = paging(*platform, 2);
            let out = said(&mut c, &format!("{off}\n"));
            assert!(out.ends_with(&c.prompt()), "{platform:?}: {out:?}");
            let whole = said(&mut c, "show long\n");
            assert!(
                whole.contains("line 5") && whole.ends_with(&c.prompt()),
                "{platform:?}: {whole:?}"
            );
        }
        let mut c = paging(Platform::CiscoIos, 2);
        said(&mut c, "terminal length 4\n");
        assert!(said(&mut c, "show long\n").ends_with("line 4\r\n --More-- "));
        // The other platform's command is not this one's.
        let mut c = paging(Platform::CiscoAsa, 2);
        assert!(said(&mut c, "terminal length 0\n").contains("ERROR: % Invalid input"));
        assert!(said(&mut c, "show long\n").ends_with("<--- More --->"));
        // A FortiGate pages until its console's configuration says otherwise.
        let mut f = paging(Platform::Fortios, 2);
        assert!(said(&mut f, "set cli pager off\n").contains("Command fail"));
        assert!(said(&mut f, "show long\n").ends_with("--More-- "));
    }

    #[test]
    fn q_at_the_marker_ends_the_reply_at_the_prompt() {
        let mut c = paging(Platform::Junos, 2);
        said(&mut c, "show long\n");
        let out = said(&mut c, "q");
        assert!(
            out.ends_with(&format!("\r\n{}", c.prompt())) && !out.contains("line 3"),
            "{out:?}"
        );
    }

    fn with_contexts(platform: Platform, contexts: &[&str]) -> Console {
        let mut d = (*device(platform, true)).clone();
        d.spec.contexts = contexts.iter().map(|c| c.to_string()).collect();
        d.replies.insert(
            in_context(contexts[0], "show-route"),
            format!("route in {}", contexts[0]),
        );
        d.replies
            .insert("show-route".into(), "route at the top".into());
        Console::new(Arc::new(d), "u", Arc::new(Mutex::new(Vec::new())))
    }

    #[test]
    fn an_asa_changes_to_a_context_it_has_and_answers_from_it() {
        let mut c = with_contexts(Platform::CiscoAsa, &["CUST-A", "CUST-B"]);
        assert!(said(&mut c, "show route\n").contains("route at the top"));
        assert!(said(&mut c, "changeto context CUST-A\n").ends_with("SW/CUST-A#"));
        assert!(said(&mut c, "show route\n").contains("route in CUST-A"));
        assert!(
            said(&mut c, "show version\n").contains("Fake OS"),
            "a command with no reply in the context is answered as at the top"
        );
        assert!(said(&mut c, "changeto context CUST-B\n").ends_with("SW/CUST-B#"));
        assert!(said(&mut c, "show route\n").contains("route at the top"));
        assert!(said(&mut c, "changeto context NOPE\n").contains("has not been configured"));
        assert!(said(&mut c, "changeto system\n").ends_with("SW#"));
        // In single context mode there is no `changeto`.
        let (mut single, _) = console(Platform::CiscoAsa, true);
        assert!(said(&mut single, "changeto system\n").contains("Invalid input"));
    }

    #[test]
    fn a_palo_alto_targets_a_vsys_it_has_and_answers_from_it() {
        let mut c = with_contexts(Platform::Panos, &["vsys2", "vsys1"]);
        let out = said(&mut c, "set system setting target-vsys vsys2\n");
        assert!(
            out.contains("Session target vsys changed to vsys2") && out.ends_with("u@SW(vsys2)> "),
            "{out:?}"
        );
        assert!(said(&mut c, "show route\n").contains("route in vsys2"));
        assert!(said(&mut c, "set system setting target-vsys vsys9\n").contains("not a valid vsys"));
        assert!(said(&mut c, "set system setting target-vsys none\n").ends_with("u@SW> "));
        assert!(said(&mut c, "show route\n").contains("route at the top"));
    }

    #[test]
    fn a_fortigate_answers_from_the_vdom_it_edits_and_from_global() {
        let mut c = with_contexts(Platform::Fortios, &["root", "BRANCH"]);
        let mut d = (*c.device).clone();
        d.replies
            .insert(in_context("global", "show-route"), "route in global".into());
        c.device = Arc::new(d);
        said(&mut c, "config vdom\n");
        assert!(said(&mut c, "edit root\n").ends_with("SW (root) # "));
        assert!(said(&mut c, "show route\n").contains("route in root"));
        said(&mut c, "end\n");
        assert!(said(&mut c, "show route\n").contains("route at the top"));
        assert!(said(&mut c, "config global\n").ends_with("SW (global) # "));
        assert!(said(&mut c, "show route\n").contains("route in global"));
    }

    #[test]
    fn a_fortigate_s_banner_waits_for_a_and_any_other_key_ends_the_session() {
        let mut d = (*device(Platform::Fortios, true)).clone();
        d.spec.banner = Some("Authorised use only".into());
        d.spec.banner_accept = true;
        let d = Arc::new(d);
        let mut c = Console::new(Arc::clone(&d), "u", Arc::new(Mutex::new(Vec::new())));
        let greeting = String::from_utf8(c.greeting()).unwrap();
        assert!(
            greeting.ends_with("Authorised use only\r\n(Press 'a' to accept):")
                && !greeting.contains("SW # "),
            "{greeting:?}"
        );
        assert!(said(&mut c, "a").ends_with("SW # "));
        assert!(
            said(&mut c, "get system status\n").contains("Command fail"),
            "the key was not typed into a line"
        );
        let mut declined = Console::new(d, "u", Arc::new(Mutex::new(Vec::new())));
        declined.greeting();
        said(&mut declined, "t");
        assert!(declined.is_closed());
    }

    #[test]
    fn exit_closes_the_session() {
        let (mut c, _) = console(Platform::CiscoIos, true);
        said(&mut c, "exit\n");
        assert!(c.is_closed());
    }

    /// `ssh -l user host` at one device's prompt reaches another of the
    /// network's devices as its own client would: the far device's
    /// password asked for and not echoed, its prompt drawn and its replies
    /// given, and `exit` there returns to the first device's prompt.
    #[test]
    fn ssh_at_the_prompt_reaches_another_device() {
        let near = device(Platform::CiscoIos, true);
        let mut far = (*device(Platform::CiscoIos, true)).clone();
        far.spec.name = "FAR".into();
        far.spec.address = "127.31.0.2".into();
        far.replies
            .insert("show-version".into(), "Far OS 2.0".into());
        let mut telnet_only = far.clone();
        telnet_only.spec.name = "OLD".into();
        telnet_only.spec.address = "127.31.0.3".into();
        telnet_only.spec.transport = crate::network::Reach::Telnet;
        let mut on_22 = far.clone();
        on_22.spec.name = "INNER".into();
        on_22.spec.address = "127.31.0.4".into();
        on_22.spec.hop_port = Some(22);
        let neighbours = Arc::new(vec![
            Arc::clone(&near),
            Arc::new(far),
            Arc::new(telnet_only),
            Arc::new(on_22),
        ]);
        let journal: Journal = Arc::new(Mutex::new(Vec::new()));
        let mut c = Console::new(near, "u", Arc::clone(&journal)).with_neighbours(neighbours);
        c.greeting();
        assert!(said(&mut c, "ssh -l u 127.31.0.2\n").ends_with("Password: "));
        let landed = said(&mut c, "p\n");
        assert_eq!(
            landed, "\r\n\r\nFAR#",
            "the password is not echoed and the far prompt is drawn"
        );
        assert!(said(&mut c, "show version\n").contains("Far OS 2.0"));
        let back = said(&mut c, "exit\n");
        assert!(
            back.contains("closed by foreign host") && back.ends_with("SW#"),
            "{back:?}"
        );
        assert!(!c.is_closed());
        assert!(said(&mut c, "show version\n").contains("Fake OS 1.0"));
        // The far device's journal entry names it.
        assert!(journal
            .lock()
            .unwrap()
            .iter()
            .any(|a| a.device == "FAR" && a.command == "show version"));
        // A wrong password, an address nobody answers on, and a device that answers only telnet.
        said(&mut c, "ssh u@127.31.0.2\n");
        assert!(said(&mut c, "wrong\n").contains("% Authentication failed"));
        assert!(said(&mut c, "ssh -l u 127.31.0.99\n").contains("Connection timed out"));
        assert!(said(&mut c, "ssh -l u 127.31.0.3\n").contains("Connection refused"));
        // One that answers on 22 alone refuses any other port named.
        assert!(said(&mut c, "ssh -l u -p 2222 127.31.0.4\n").contains("Connection refused"));
        assert!(said(&mut c, "ssh -l u 127.31.0.4\n").ends_with("Password: "));
        assert!(!c.is_closed());
    }

    // ------------------------------------------------ RouterOS (documentation)

    fn routeros(user: &str, page_lines: Option<usize>) -> Console {
        let mut d = (*device(Platform::MikrotikRouteros, true)).clone();
        d.spec.name = "mt-sim".into();
        d.spec.page_lines = page_lines;
        let long: Vec<String> = (0..30).map(|i| format!(" {i}  10.0.0.{i}")).collect();
        d.replies.insert("ip-route-print".into(), long.join("\n"));
        d.replies.insert(
            "system-resource-print".into(),
            "  version: 7.14.3 (stable)\n platform: MikroTik".into(),
        );
        let journal: Journal = Arc::new(Mutex::new(Vec::new()));
        Console::new(Arc::new(d), user, journal)
    }

    /// RouterOS draws the prompt and the command again after the line end,
    /// and ends a reply with its prompt drawn twice; the user's login
    /// options are not part of the prompt's user.
    #[test]
    fn routeros_echoes_twice_and_ends_a_reply_with_its_prompt_drawn_twice() {
        let mut c = routeros("u+cet511w4098h", None);
        assert!(String::from_utf8(c.greeting())
            .unwrap()
            .ends_with("[u@mt-sim] > "));
        let out = said(&mut c, "/system resource print\r\n");
        assert_eq!(out, "/system resource print\r\n[u@mt-sim] > /system resource print\r\n  version: 7.14.3 (stable)\r\n platform: MikroTik\r\n[u@mt-sim] > \r[u@mt-sim] > ");
        assert!(said(&mut c, "show clock\r\n").contains("bad command name show (line 1 column 1)"));
        said(&mut c, "/quit\r\n");
        assert!(c.is_closed());
    }

    /// The rows the login options set are where the pager stops: `h4098`
    /// pages nothing a page of 24 would; with no options the device's own
    /// length holds, and `without-paging` asks for the whole reply.
    #[test]
    fn routeros_pages_at_the_rows_its_login_options_set() {
        let mut c = routeros("u+cet511w4098h", Some(24));
        assert!(!said(&mut c, "/ip route print\r\n").contains("-- [Q quit|D dump|down]"));
        let mut c = routeros("u", Some(24));
        assert!(said(&mut c, "/ip route print\r\n").ends_with("-- [Q quit|D dump|down]"));
        said(&mut c, "q");
        assert!(
            !said(&mut c, "/ip route print without-paging\r\n").contains("-- [Q quit|D dump|down]")
        );
    }

    /// A reply recorded for a whole `without-paging` line is the one that
    /// line is answered with; a line with none is answered with the
    /// command's own reply. Either way nothing is paged.
    #[test]
    fn routeros_answers_a_without_paging_line_with_the_reply_recorded_for_it() {
        let mut d = (*device(Platform::MikrotikRouteros, true)).clone();
        d.spec.name = "mt-sim".into();
        d.spec.page_lines = Some(24);
        let whole = "/interface bridge host print terse without-paging";
        d.replies.insert(
            slug(whole),
            "0 D E  mac-address=02:00:5E:00:53:01 interface=ether4 bridge=br-lab".into(),
        );
        d.replies.insert(
            slug("/interface bridge host print terse"),
            "not this one".into(),
        );
        let long: Vec<String> = (0..30).map(|i| format!(" {i}  10.0.0.{i}")).collect();
        d.replies.insert("ip-route-print".into(), long.join("\n"));
        let journal: Journal = Arc::new(Mutex::new(Vec::new()));
        let mut c = Console::new(Arc::new(d.clone()), "u", journal);
        let out = said(&mut c, &format!("{whole}\r\n"));
        assert!(out.contains("mac-address=02:00:5E:00:53:01"), "{out}");
        assert!(!out.contains("not this one"), "{out}");
        let out = said(&mut c, "/ip route print without-paging\r\n");
        assert!(out.contains(" 29  10.0.0.29"), "{out}");
        assert!(!out.contains("-- [Q quit|D dump|down]"), "{out}");
        assert_eq!(
            d.reply_to(whole).map(String::as_str),
            Some("0 D E  mac-address=02:00:5E:00:53:01 interface=ether4 bridge=br-lab")
        );
        assert_eq!(
            d.reply_to("/ip route print without-paging"),
            d.replies.get("ip-route-print")
        );
    }

    // ------------------------------------------- Vyatta shells (documentation)

    fn vyatta(platform: Platform) -> Console {
        let mut d = (*device(platform, true)).clone();
        d.spec.name = "edge-sim".into();
        d.spec.page_lines = Some(24);
        let long: Vec<String> = (0..30)
            .map(|i| format!("set interfaces ethernet eth{i} disable"))
            .collect();
        d.replies
            .insert("show-configuration-commands".into(), long.join("\n"));
        let journal: Journal = Arc::new(Mutex::new(Vec::new()));
        Console::new(Arc::new(d), "u", journal)
    }

    /// EdgeOS's operational prompt, its `less` pager (a bare `:` and an
    /// erase-line code), `terminal length 0` turning it off, and its refusal.
    #[test]
    fn edgeos_pages_through_less_until_terminal_length_0() {
        let mut c = vyatta(Platform::UbiquitiEdgeos);
        assert!(String::from_utf8(c.greeting())
            .unwrap()
            .ends_with("u@edge-sim:~$ "));
        assert!(said(&mut c, "show configuration commands\n").ends_with("\r\n:"));
        assert!(said(&mut c, " ").starts_with("\r\x1b[K"));
        assert!(said(&mut c, "set terminal length 0\n").contains("Invalid command: set [terminal]"));
        said(&mut c, "terminal length 0\n");
        assert!(said(&mut c, "show configuration commands\n")
            .ends_with("eth29 disable\r\nu@edge-sim:~$ "));
    }

    /// VyOS's pager is the same `less`, turned off with `set terminal
    /// length 0`, which EdgeOS's words do not reach.
    #[test]
    fn vyos_pages_until_set_terminal_length_0() {
        let mut c = vyatta(Platform::Vyos);
        assert!(said(&mut c, "terminal length 0\n").contains("Invalid command: [terminal]"));
        assert!(said(&mut c, "show configuration commands\n").ends_with("\r\n:"));
        said(&mut c, "q");
        said(&mut c, "set terminal length 0\n");
        assert!(said(&mut c, "show configuration commands\n")
            .ends_with("eth29 disable\r\nu@edge-sim:~$ "));
    }

    // ------------------------------------------- Cumulus Linux (documentation)

    /// Cumulus's bash prompt in the management VRF, no pager whatever the
    /// device's `page_lines` says, and bash's refusal of a program it lacks.
    #[test]
    fn cumulus_answers_from_bash_and_never_pages() {
        let mut d = (*device(Platform::Cumulus, true)).clone();
        d.spec.name = "leaf-sim".into();
        d.spec.page_lines = Some(4);
        let long: Vec<String> = (0..30)
            .map(|i| format!("net add interface swp{i} link speed 25000"))
            .collect();
        d.replies
            .insert("net-show-configuration-commands".into(), long.join("\n"));
        let mut c = Console::new(Arc::new(d), "u", Arc::new(Mutex::new(Vec::new())));
        assert!(String::from_utf8(c.greeting())
            .unwrap()
            .ends_with("u@leaf-sim:mgmt:~$ "));
        assert!(said(&mut c, "net show configuration commands\n")
            .ends_with("swp29 link speed 25000\r\nu@leaf-sim:mgmt:~$ "));
        assert!(said(&mut c, "nv show system\n").contains("-bash: nv: command not found"));
    }

    // --------------------------------------------------- SONiC (documentation)

    /// SONiC's bash prompt, no pager, click's refusal of an unknown `show`
    /// word and bash's of a program the switch lacks.
    #[test]
    fn sonic_answers_from_bash_and_refuses_in_click_s_words() {
        let mut d = (*device(Platform::Sonic, true)).clone();
        d.spec.name = "spine-sim".into();
        d.spec.page_lines = Some(4);
        let long: Vec<String> = (0..30).map(|i| format!("Ethernet{i}  up")).collect();
        d.replies
            .insert("show-interfaces-status".into(), long.join("\n"));
        let mut c = Console::new(Arc::new(d), "admin", Arc::new(Mutex::new(Vec::new())));
        assert!(String::from_utf8(c.greeting())
            .unwrap()
            .ends_with("admin@spine-sim:~$ "));
        assert!(said(&mut c, "show interfaces status\n")
            .ends_with("Ethernet29  up\r\nadmin@spine-sim:~$ "));
        assert!(said(&mut c, "show nosuch\n").contains("Error: No such command \"nosuch\"."));
        assert!(said(&mut c, "net show system\n").contains("-bash: net: command not found"));
    }
}
