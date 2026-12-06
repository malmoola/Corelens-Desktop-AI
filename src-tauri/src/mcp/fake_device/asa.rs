//! The fake Cisco ASA: single-context or multiple-context, alone, active or
//! standby, and a Threat Defense image that answers as one.
//!
//! It keeps its running configuration as an ASA prints it, with the keys
//! and passwords it holds in the clear and printed as `*****`, as `show
//! running-config` prints them on an ASA. Its access lists are kept here,
//! not by the change model it is meant to test: an entry typed with `line
//! N` goes before the N-th entry of its list (remarks count), one without
//! goes after the last, a duplicate is warned about and not added, a port
//! typed as a number is printed by its name, and a list that loses its last
//! entry loses its `access-group`. Every other line is applied as the
//! Cisco-style fake applies one. Built from Cisco's ASA documentation, and
//! the `line N` numbering, the emptied list's lost binding and the copy's
//! questions (source, destination, `[confirm]` before overwriting) from
//! search results and posted sessions: every reply here is reconstructed,
//! not captured, which is why the ASA procedure reports
//! `verified_against_hardware() == false`.

use super::{diff, tree_lines, Handler, Mode, Shared};

pub(super) const ASA_VERSION: &str = "Cisco Adaptive Security Appliance Software Version 9.16(4)57 \r\nDevice Manager Version 7.18(1)152\r\n\r\nCompiled on Wed 18-Sep-24 11:22 GMT by builders\r\nSystem image file is \"disk0:/asa9-16-4-57-lfbff-k8.SPA\"\r\n\r\nFW1 up 3 days 2 hours\r\n\r\nHardware:   ASA5516, 8192 MB RAM, CPU Atom C2000 series 2416 MHz, 1 CPU (8 cores)\r\nSerial Number: FAKE0000002\r\n";
const FTD_VERSION: &str = "-------------------[ FW1 ]--------------------\r\nModel                     : Cisco Firepower 1120 Threat Defense (77) Version 7.4.1 (Build 172)\r\nUUID                      : 00000000-0000-0000-0000-000000000000\r\n";
const ERROR: &str = "ERROR: % Invalid input detected at '^' marker.\r\n";

pub const PSK: &str = "fixture-psk-0004";
pub const AAA_KEY: &str = "fixture-aaa-key-0003";

/// How the unit stands, as `show mode` and `show failover` say.
#[derive(Debug, Clone, Default)]
pub(super) struct Unit {
    pub multiple: bool,
    /// `None`: failover off; otherwise this unit's state (`Active`,
    /// `Standby Ready`).
    pub failover: Option<String>,
    pub ftd: bool,
}

pub(super) fn running() -> Vec<String> {
    [
        "hostname FW1",
        "interface GigabitEthernet1/1",
        " nameif outside",
        " security-level 0",
        " ip address 198.51.100.10 255.255.255.248",
        "interface GigabitEthernet1/2",
        " description inside",
        " nameif inside",
        " security-level 100",
        " ip address 192.0.2.1 255.255.255.0",
        "interface GigabitEthernet1/3",
        " shutdown",
        " no nameif",
        " no security-level",
        " no ip address",
        "object network WEB",
        " host 192.0.2.80",
        "access-list OUTSIDE-IN remark published web server",
        "access-list OUTSIDE-IN extended permit tcp any host 192.0.2.80 eq https",
        "access-list OUTSIDE-IN extended permit tcp any host 192.0.2.80 eq www",
        "access-list OUTSIDE-IN extended deny ip any any log",
        "access-group OUTSIDE-IN in interface outside",
        "route outside 0.0.0.0 0.0.0.0 198.51.100.9 1",
        "ssh 192.0.2.0 255.255.255.0 inside",
        "aaa-server RADIUS-FIXTURE protocol radius",
        "aaa-server RADIUS-FIXTURE (inside) host 192.0.2.11",
        &format!(" key {AAA_KEY}"),
        "tunnel-group 198.51.100.7 type ipsec-l2l",
        "tunnel-group 198.51.100.7 ipsec-attributes",
        &format!(" ikev1 pre-shared-key {PSK}"),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// A line as `show running-config` prints it: a key or password as
/// `*****`.
fn masked(line: &str) -> String {
    let words: Vec<&str> = line.split_whitespace().collect();
    let indent = &line[..line.len() - line.trim_start().len()];
    let at = words
        .iter()
        .position(|w| matches!(*w, "pre-shared-key" | "ldap-login-password"))
        .or_else(|| (words.first() == Some(&"key")).then_some(0));
    match at {
        Some(i) if words.len() > i + 1 => format!("{indent}{} *****", words[..=i].join(" ")),
        _ => line.to_string(),
    }
}

fn render(lines: &[String]) -> String {
    let body: String = lines.iter().map(|l| format!("{}\r\n", masked(l))).collect();
    format!(": Saved\r\n:\r\n: Serial Number: FAKE0000002\r\n:\r\nASA Version 9.16(4)57 \r\n!\r\n{body}Cryptochecksum:00000000000000000000000000000000\r\n: end\r\n")
}

/// The port names ASA prints for these numbers.
const NAMED: &[(&str, &str)] = &[
    ("22", "ssh"),
    ("23", "telnet"),
    ("53", "domain"),
    ("80", "www"),
    ("123", "ntp"),
    ("443", "https"),
];

/// An access-list line as ASA reads it: the list, the place asked for, and
/// the entry as the unit prints it.
fn ace(line: &str) -> Option<(String, Option<usize>, String)> {
    let w: Vec<&str> = line.split_whitespace().collect();
    if w.first() != Some(&"access-list") || w.len() < 3 {
        return None;
    }
    let (at, rest) = if w[2] == "line" {
        (Some(w.get(3)?.parse().ok()?), w.get(4..)?)
    } else {
        (None, &w[2..])
    };
    if rest.is_empty() {
        return None;
    }
    let mut printed = Vec::new();
    for (i, word) in rest.iter().enumerate() {
        let port = i > 0 && matches!(rest[i - 1], "eq" | "lt" | "gt" | "neq");
        printed.push(
            NAMED
                .iter()
                .find(|(n, _)| port && n == word)
                .map(|(_, name)| *name)
                .unwrap_or(word),
        );
    }
    Some((
        w[1].to_string(),
        at,
        format!("access-list {} {}", w[1], printed.join(" ")),
    ))
}

fn of_list(line: &str, name: &str) -> bool {
    ace(line).is_some_and(|(n, _, _)| n == name)
}

impl Handler {
    /// The reply to one line on the fake ASA, and whether a prompt follows.
    pub(super) fn asa(&mut self, s: &mut Shared, command: &str) -> (String, bool) {
        let c = command.trim();
        let lower = c.to_ascii_lowercase();
        if let Some(waiting) = self.awaiting.take() {
            // `copy` asks for the source, then the destination, each
            // offered in brackets; Enter takes what is offered.
            if let Some(dest) = waiting.strip_prefix("source:") {
                self.awaiting = Some(dest.to_string());
                return (
                    format!(
                        "Destination filename [{}]? ",
                        dest.trim_start_matches("disk0:/")
                    ),
                    false,
                );
            }
            if s.flash_full {
                return (
                    format!("%Error writing {waiting} (No space left on device)\r\n"),
                    true,
                );
            }
            let running = s.running.clone();
            let size = render(&running).len();
            s.flash.insert(waiting, running);
            return (format!("Cryptochecksum: 00000000 00000000 00000000 00000000\r\n\r\n{size} bytes copied in 0.70 secs\r\n"), true);
        }
        match self.mode.clone() {
            Mode::Exec if s.refuse.iter().any(|r| c.contains(r.as_str())) => (ERROR.into(), true),
            Mode::Exec if s.shows.contains_key(&lower) => {
                let running = s.running.clone();
                (s.shows[&lower](&running).replace('\n', "\r\n"), true)
            }
            Mode::Exec => (self.asa_exec(s, c, &lower), self.awaiting.is_none()),
            Mode::Config { block, .. } => (self.asa_config(s, c, &lower, block), true),
        }
    }

    fn asa_exec(&mut self, s: &mut Shared, c: &str, lower: &str) -> String {
        let unit = s.asa.clone();
        match lower {
            "" | "terminal pager 0" | "terminal length 0" | "terminal width 511" | "terminal width 512" | "no page" | "enable" => String::new(),
            "show version" if unit.ftd => FTD_VERSION.into(),
            "show version" => ASA_VERSION.into(),
            "show mode" => format!("Security context mode: {} \r\n", if unit.multiple { "multiple" } else { "single" }),
            "show failover" => match &unit.failover {
                None => "Failover Off\r\nFailover unit Primary\r\nFailover LAN Interface: not Configured\r\n".into(),
                Some(state) => {
                    let other = if state == "Active" { "Standby Ready" } else { "Active" };
                    format!("Failover On\r\nFailover unit Primary\r\nFailover LAN Interface: folink GigabitEthernet1/8 (up)\r\nThis host: Primary - {state}\r\n\t\tActive time: 3600 (sec)\r\nOther host: Secondary - {other}\r\n")
                }
            },
            "show running-config" => render(&s.running),
            "show startup-config" => render(&s.startup),
            "show interface ip brief" => {
                let tree = diff::parse(&s.running.join("\n"));
                let mut out = String::from("Interface                  IP-Address      OK? Method Status                Protocol\r\n");
                for n in tree.lines.iter().filter(|n| n.text.starts_with("interface ")) {
                    let name = &n.text["interface ".len()..];
                    let address = n.children.iter().find_map(|ch| ch.text.strip_prefix("ip address ").and_then(|a| a.split_whitespace().next())).unwrap_or("unassigned");
                    let (method, status, proto) = if n.children.iter().any(|ch| ch.text == "shutdown") { ("unset ", "administratively down", "down") } else { ("CONFIG", "up                   ", "up") };
                    out.push_str(&format!("{name:<26} {address:<15} YES {method} {status} {proto}\r\n"));
                }
                out
            }
            "configure terminal" => {
                self.mode = Mode::Config { block: None, candidate: Vec::new() };
                String::new()
            }
            "write memory" => {
                s.startup = s.running.clone();
                "Building configuration...\r\nCryptochecksum: 00000000 00000000 00000000 00000000\r\n\r\n2048 bytes copied in 0.230 secs\r\n[OK]\r\n".into()
            }
            _ => {
                if let Some(dest) = lower.strip_prefix("copy running-config ") {
                    if dest.starts_with("disk0:") {
                        self.awaiting = Some(format!("source:{}", c["copy running-config ".len()..].trim()));
                        return "Source filename [running-config]? ".into();
                    }
                }
                // `show running-config access-list`, `… object network`:
                // the top-level lines, with their blocks, that begin so.
                if let Some(what) = lower.strip_prefix("show running-config ") {
                    let tree = diff::parse(&s.running.join("\n"));
                    let picked = diff::Tree { lines: tree.lines.into_iter().filter(|n| n.text.to_ascii_lowercase().starts_with(&format!("{what} ")) || n.text.eq_ignore_ascii_case(what)).collect() };
                    return tree_lines(&picked).iter().map(|l| format!("{}\r\n", masked(l))).collect();
                }
                ERROR.into()
            }
        }
    }

    fn asa_config(
        &mut self,
        s: &mut Shared,
        c: &str,
        lower: &str,
        block: Option<String>,
    ) -> String {
        if lower == "end" {
            self.mode = Mode::Exec;
            return String::new();
        }
        if lower == "exit" {
            self.mode = if block.is_some() {
                Mode::Config {
                    block: None,
                    candidate: Vec::new(),
                }
            } else {
                Mode::Exec
            };
            return String::new();
        }
        if s.refuse.iter().any(|r| c.contains(r.as_str())) {
            return ERROR.into();
        }
        let ignored = s.ignore.iter().any(|r| c.contains(r.as_str()));
        let (no, bare) = match c.strip_prefix("no ") {
            Some(rest) => (true, rest),
            None => (false, c),
        };
        // An access list, kept here.
        if let Some((name, at, entry)) = ace(bare) {
            self.mode = Mode::Config {
                block: None,
                candidate: Vec::new(),
            };
            if ignored {
                return String::new();
            }
            let held: Vec<usize> = s
                .running
                .iter()
                .enumerate()
                .filter(|(_, l)| of_list(l, &name))
                .map(|(i, _)| i)
                .collect();
            let same = held.iter().copied().find(|&i| s.running[i] == entry);
            if no {
                let Some(i) = same else {
                    return format!("ERROR: {entry} does not exist\r\n");
                };
                s.running.remove(i);
                if !s.running.iter().any(|l| {
                    of_list(l, &name) && !l.split_whitespace().nth(2).is_some_and(|w| w == "remark")
                }) {
                    s.running
                        .retain(|l| !l.starts_with(&format!("access-group {name} ")));
                }
                return String::new();
            }
            if same.is_some() {
                return format!("WARNING: <{name}> found duplicate element\r\n");
            }
            let i = match (at, held.last()) {
                (Some(0), _) => return ERROR.into(),
                (Some(n), _) if n <= held.len() => held[n - 1],
                (_, Some(last)) => last + 1,
                (_, None) => s.running.len(),
            };
            s.running.insert(i, entry);
            return String::new();
        }
        if bare.starts_with("access-group ") {
            let w: Vec<&str> = bare.split_whitespace().collect();
            self.mode = Mode::Config {
                block: None,
                candidate: Vec::new(),
            };
            if !no
                && !s
                    .running
                    .iter()
                    .any(|l| of_list(l, w.get(1).copied().unwrap_or("")))
            {
                return format!(
                    "ERROR: access-list <{}> does not exist\r\n",
                    w.get(1).copied().unwrap_or("")
                );
            }
            if ignored {
                return String::new();
            }
            let place = w.get(2..).map(|r| r.join(" ")).unwrap_or_default();
            let at = s.running.iter().position(|l| {
                l.starts_with("access-group ")
                    && l.split_whitespace().skip(2).collect::<Vec<_>>().join(" ") == place
            });
            match (no, at) {
                (true, Some(i)) if s.running[i] == bare => {
                    s.running.remove(i);
                }
                (true, _) => return format!("ERROR: {bare} does not exist\r\n"),
                (false, Some(i)) => s.running[i] = bare.to_string(),
                (false, None) => s.running.push(bare.to_string()),
            }
            return String::new();
        }
        let dialect = diff::Dialect::Asa;
        let opens = diff::opens_block_in(dialect, c);
        let typed: Vec<String> = match (&block, opens) {
            (Some(b), false) => vec![b.clone(), c.to_string()],
            _ => vec![c.to_string()],
        };
        if !ignored {
            let tree = diff::parse(&s.running.join("\n"));
            s.running = tree_lines(&diff::apply_in(dialect, &tree, &typed));
        }
        let new_block = if opens {
            Some(diff::canonical(c))
        } else if block.is_some()
            && diff::apply_in(dialect, &diff::Tree::default(), &typed)
                .lines
                .iter()
                .any(|n| !n.text.eq_ignore_ascii_case(block.as_deref().unwrap_or("")))
        {
            None
        } else {
            block
        };
        self.mode = Mode::Config {
            block: new_block,
            candidate: Vec::new(),
        };
        String::new()
    }

    pub(super) fn asa_prompt(&self) -> String {
        match &self.mode {
            Mode::Exec => "FW1#".into(),
            Mode::Config { block: None, .. } => "FW1(config)#".into(),
            Mode::Config { block: Some(b), .. } => {
                let b = b.to_ascii_lowercase();
                let sub = if b.starts_with("interface") {
                    "config-if"
                } else if b.starts_with("object network") {
                    "config-network-object"
                } else if b.starts_with("tunnel-group") {
                    "config-tunnel-ipsec"
                } else if b.starts_with("aaa-server") {
                    "config-aaa-server-host"
                } else {
                    "config-sub"
                };
                format!("FW1({sub})#")
            }
        }
    }
}
