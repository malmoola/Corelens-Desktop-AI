//! The fake PAN-OS firewall: a running configuration and a candidate every
//! administrator shares, each pending change kept with the administrator
//! who made it, so that a commit or a revert can take everyone's or one
//! administrator's (`commit partial admin <name>` from 8.0, `revert config
//! partial admin <name>` from 10.0); `load config from` replacing the whole candidate,
//! everyone's changes with it; named files saved from the candidate; and
//! the commit and configuration locks. Another administrator's pending
//! changes are put there by the test.
//!
//! Built from Palo Alto Networks' CLI quick start, administration guide
//! and XML API, as the procedure it serves is; none of it is a capture. It
//! prints its configuration as `set` lines, the form the session asks for
//! (`set cli config-output-format set`). Its replies to the interface,
//! aggregate and LLDP reads are the simulator's edge firewall's.

use super::*;

/// The administrator the fake's other pending changes belong to, unless a
/// test names another.
pub const OTHER_ADMIN: &str = "admin2";

/// A change in the candidate, as typed.
#[derive(Clone, Debug)]
pub(super) enum Edit {
    Set(String),
    Delete(String),
    /// A configuration loaded whole: the candidate from here on starts
    /// from it.
    Load(Vec<String>),
}

/// What the firewall keeps besides its running configuration.
#[derive(Default)]
pub(super) struct State {
    /// Each pending change and the administrator who made it, in order.
    pub pending: Vec<(String, Edit)>,
    /// Files saved with `save config to`.
    pub files: HashMap<String, Vec<String>>,
    pub commit_lock: Option<String>,
    pub config_lock: Option<String>,
    /// The release `show system info` gives; a commit limited to one
    /// administrator is taken from 8.0 on, a revert from 10.0.
    pub release: String,
    /// Another administrator types a line into the candidate when a
    /// command containing the first (lower case) arrives, before it is
    /// answered: `(trigger, owner, line)`. Once only.
    pub typed_on: Option<(String, String, String)>,
    /// Lines another administrator typed that the configuration lock
    /// refused, as `(owner, line)`.
    pub refused_typing: Vec<(String, String)>,
}

impl State {
    pub fn new() -> State {
        State {
            release: "10.2.4".into(),
            ..State::default()
        }
    }

    fn major(&self) -> Option<u32> {
        self.release
            .split('.')
            .next()
            .and_then(|m| m.parse::<u32>().ok())
    }

    fn partial(&self) -> bool {
        self.major().is_some_and(|m| m >= 8)
    }

    /// Whether the candidate is a file that was loaded, neither committed
    /// nor reverted since.
    fn loaded(&self) -> bool {
        self.pending.iter().any(|(_, e)| matches!(e, Edit::Load(_)))
    }

    fn partial_revert(&self) -> bool {
        self.major().is_some_and(|m| m >= 10)
    }

    /// The candidate: the running configuration with the pending changes
    /// of `only` (every administrator's where `None`) applied in order.
    fn candidate(&self, running: &[String], only: Option<&str>) -> Vec<String> {
        let mut out = running.to_vec();
        for (owner, e) in &self.pending {
            if only.is_some_and(|o| o != owner) {
                continue;
            }
            match e {
                Edit::Set(line) => set(&mut out, line),
                Edit::Delete(line) => {
                    let rest = line.trim_start_matches("delete ").trim();
                    out.retain(|l| !l.starts_with(&format!("set {rest}")));
                }
                Edit::Load(cfg) => out = cfg.clone(),
            }
        }
        out
    }
}

/// A `set` line replaces the setting it names: the line with the same
/// words but the last.
fn set(lines: &mut Vec<String>, line: &str) {
    let words: Vec<&str> = line
        .trim()
        .trim_start_matches("set ")
        .split_whitespace()
        .collect();
    let path = words[..words.len().saturating_sub(1)].join(" ");
    lines.retain(|l| {
        !(l.starts_with(&format!("set {path} ")) && l.split_whitespace().count() == words.len() + 1)
    });
    lines.push(line.trim().to_string());
}

/// The running configuration it starts with, as `set` lines.
pub(super) fn running() -> Vec<String> {
    [
        "set deviceconfig system hostname PA-FIXTURE",
        "set deviceconfig system ip-address 127.0.0.1",
        "set network interface ethernet ethernet1/1 layer3 ip 192.0.2.10/24",
        "set network interface ethernet ethernet1/1 comment uplink",
        "set network interface ethernet ethernet1/2 comment spare",
        "set zone trust network layer3 ethernet1/1",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// `show system info`, which names a Palo Alto firewall and its release.
fn system_info(release: &str) -> String {
    format!("hostname: PA-FIXTURE\r\nip-address: 127.0.0.1\r\nmodel: PA-220\r\nserial: 000000000000\r\nsw-version: {release}\r\n")
}

/// What a PA-220 with 10.2 says to a partial commit or revert after a load.
const AFTER_LOAD: &str = "\r\nServer error : Partial revert is not allowed. Full system commit must be completed.\r\n[edit]\r\n";

/// As a PA-220 with 10.2 refuses: a first word it does not know by its
/// name, anything else by its last.
fn invalid(command: &str) -> String {
    let words: Vec<&str> = command.split_whitespace().collect();
    let first = words.first().copied().unwrap_or(command);
    let named = match first {
        "terminal" | "no" | "display" => first,
        _ => words.last().copied().unwrap_or(command),
    };
    format!("Unknown command: {named}\r\nInvalid syntax.\r\n")
}

/// A `set` line of configuration mode with its whole path, as `show config
/// diff` writes it.
fn full(line: &str) -> String {
    let rest = line.trim().trim_start_matches("set ").trim();
    let at = match rest.split_whitespace().next().unwrap_or_default() {
        "shared" | "mgt-config" => "",
        "deviceconfig" | "network" => "devices localhost.localdomain ",
        _ => "devices localhost.localdomain vsys vsys1 ",
    };
    format!("set config {at}{rest}")
}

/// `show config running` as the PA-220 prints it: a tree of braces with the
/// whole path, whatever output format the session asked for.
fn tree(lines: &[String]) -> String {
    #[derive(Default)]
    struct Node(Vec<(String, Node)>);
    fn put(n: &mut Node, words: &[&str]) {
        let Some((first, rest)) = words.split_first() else {
            return;
        };
        let at = match n.0.iter().position(|(w, _)| w == first) {
            Some(at) => at,
            None => {
                n.0.push((first.to_string(), Node::default()));
                n.0.len() - 1
            }
        };
        put(&mut n.0[at].1, rest);
    }
    fn print(n: &Node, depth: usize, out: &mut String) {
        let pad = "  ".repeat(depth);
        for (word, below) in &n.0 {
            if below.0.is_empty() {
                out.push_str(&format!("{pad}{word};\r\n"));
            } else if below.0.iter().all(|(_, n)| n.0.is_empty()) {
                let values: Vec<&str> = below.0.iter().map(|(w, _)| w.as_str()).collect();
                match values.as_slice() {
                    [one] => out.push_str(&format!("{pad}{word} {one};\r\n")),
                    all => out.push_str(&format!("{pad}{word} [ {} ];\r\n", all.join(" "))),
                }
            } else {
                out.push_str(&format!("{pad}{word} {{\r\n"));
                print(below, depth + 1, out);
                out.push_str(&format!("{pad}}}\r\n"));
            }
        }
    }
    let mut root = Node::default();
    for l in lines {
        let l = full(l);
        let words: Vec<&str> = l.split_whitespace().skip(1).collect();
        put(&mut root, &words);
    }
    let mut out = String::new();
    print(&root, 0, &mut out);
    out
}

/// What `show config diff` prints: each line only the candidate holds with
/// `+`, each only the running configuration holds with `-`.
fn diff(running: &[String], candidate: &[String]) -> String {
    let mut out = String::new();
    for l in running.iter().filter(|l| !candidate.contains(l)) {
        out.push_str(&format!("-{l}\r\n"));
    }
    for l in candidate.iter().filter(|l| !running.contains(l)) {
        out.push_str(&format!("+{l}\r\n"));
    }
    out
}

/// The administrator a partial commit or revert names: `admin <name>` or
/// `admin [ <name> ]`.
fn named(rest: &str) -> Option<String> {
    let words: Vec<&str> = rest
        .split_whitespace()
        .filter(|w| *w != "[" && *w != "]")
        .collect();
    let at = words.iter().position(|w| *w == "admin")?;
    words.get(at + 1).map(|w| w.to_string())
}

fn lock(held: &mut Option<String>, user: &str, what: &str, add: bool) -> String {
    match (add, held.as_deref()) {
        (true, Some(o)) if o != user => format!("Error: {what} is already held by {o}\r\n"),
        (true, _) => {
            *held = Some(user.to_string());
            "Successfully acquired lock\r\n".into()
        }
        (false, Some(o)) if o == user => {
            *held = None;
            "Successfully removed lock\r\n".into()
        }
        (false, Some(o)) => format!("Error: {what} is held by {o}\r\n"),
        (false, None) => format!("Error: no {what} is held\r\n"),
    }
}

/// An operational command, from the `>` prompt or after `run`.
fn op(user: &str, s: &mut Shared, c: &str) -> String {
    let lower = c.to_ascii_lowercase();
    if let Some(f) = s.shows.get(&lower).cloned() {
        let running = s.running.clone();
        return f(&running).replace('\n', "\r\n");
    }
    if s.refuse.iter().any(|r| c.contains(r.as_str())) {
        return invalid(c);
    }
    match lower.as_str() {
        "show system info" => system_info(&s.pan.release),
        l if l.starts_with("set cli ") => String::new(),
        // A page at a time until told otherwise, and what follows the first
        // page only when a key is pressed.
        "show config running" if !s.asked.iter().any(|c| c == "set cli pager off") => {
            let page = s.running.iter().take(2).map(|l| format!("{l}\r\n"));
            page.chain(["lines 1-2 \r\n".to_string()]).collect()
        }
        "show config running" => tree(&s.running),
        "show config list admins" => {
            let mut names: Vec<&str> = Vec::new();
            for (owner, e) in &s.pan.pending {
                // A file that is loaded names nobody, as on the PA-220.
                if matches!(e, Edit::Load(_)) {
                    continue;
                }
                if !names.contains(&owner.as_str()) {
                    names.push(owner);
                }
            }
            names.iter().map(|n| format!("{n}\r\n")).collect()
        }
        "show config list changes" if s.pan.loaded() => "Partial operation is not allowed after a load operation. Full commit must be completed.\r\n".into(),
        "show config list changes" => s
            .pan
            .pending
            .iter()
            .map(|(owner, _)| format!("  owner: {owner}\r\n"))
            .collect(),
        "show config diff" => {
            let whole = |l: &[String]| l.iter().map(|l| full(l)).collect::<Vec<_>>();
            diff(&whole(&s.running), &whole(&s.pan.candidate(&s.running, None)))
        }
        "show interface all" => include_str!("../../../../crates/corelens-sim/networks/edge-paloalto/pa-edge-1/show-interface-all.txt").replace('\n', "\r\n"),
        "show interface logical" => include_str!("../../../../crates/corelens-sim/networks/edge-paloalto/pa-edge-1/show-interface-logical.txt").replace('\n', "\r\n"),
        "show routing interface" => include_str!("../../../../crates/corelens-sim/networks/edge-paloalto/pa-edge-1/show-routing-interface.txt").replace('\n', "\r\n"),
        "show lacp aggregate-ethernet all" => include_str!("../../../../crates/corelens-sim/networks/edge-paloalto/pa-edge-1/show-lacp-aggregate-ethernet-all.txt").replace('\n', "\r\n"),
        "show lldp neighbors all" => include_str!("../../../../crates/corelens-sim/networks/edge-paloalto/pa-edge-1/show-lldp-neighbors-all.txt").replace('\n', "\r\n"),
        "request commit-lock remove" => lock(&mut s.pan.commit_lock, user, "commit lock", false),
        "request config-lock remove" => lock(&mut s.pan.config_lock, user, "config lock", false),
        l if l.starts_with("request commit-lock add") => lock(&mut s.pan.commit_lock, user, "commit lock", true),
        l if l.starts_with("request config-lock add") => lock(&mut s.pan.config_lock, user, "config lock", true),
        _ => invalid(c),
    }
}

/// The reply to one line on the firewall, `config` saying whether the
/// session is in configuration mode.
pub(super) fn answer(user: &str, config: &mut bool, s: &mut Shared, command: &str) -> String {
    let c = command.trim();
    if c.is_empty() {
        return String::new();
    }
    let lower = c.to_ascii_lowercase();
    if s.pan
        .typed_on
        .as_ref()
        .is_some_and(|(trigger, _, _)| lower.contains(trigger.as_str()))
    {
        let (_, owner, line) = s.pan.typed_on.take().unwrap();
        if s.pan.config_lock.as_deref().is_some_and(|o| o != owner) {
            s.pan.refused_typing.push((owner, line));
        } else {
            pending_elsewhere(s, &owner, &[&line]);
        }
    }
    if !*config {
        if lower == "configure" {
            *config = true;
            return "Entering configuration mode\r\n[edit]\r\n".into();
        }
        return op(user, s, c);
    }
    if lower == "exit" || lower == "quit" {
        *config = false;
        return "Exiting configuration mode\r\n".into();
    }
    if let Some(rest) = c.strip_prefix("run ") {
        // As every answer in configuration mode ends.
        return format!("{}[edit]\r\n", op(user, s, rest.trim()));
    }
    if s.refuse.iter().any(|r| c.contains(r.as_str())) {
        return invalid(c);
    }
    let locked_by_other = |s: &Shared| {
        s.pan
            .config_lock
            .as_deref()
            .filter(|o| *o != user)
            .map(|o| format!("Error: the configuration is locked by {o}\r\n"))
    };
    let commit_locked = |s: &Shared| {
        s.pan
            .commit_lock
            .as_deref()
            .filter(|o| *o != user)
            .map(|o| format!("Error: commit is locked by {o}\r\n"))
    };
    let first = lower.split_whitespace().next().unwrap_or("");
    match first {
        "set" | "delete" => {
            if let Some(e) = locked_by_other(s) {
                return e;
            }
            if !s.ignore.iter().any(|r| c.contains(r.as_str())) {
                let edit = if first == "set" {
                    Edit::Set(c.to_string())
                } else {
                    Edit::Delete(c.to_string())
                };
                s.pan.pending.push((user.to_string(), edit));
            }
            "[edit]\r\n".into()
        }
        "save" if lower.starts_with("save config to ") => {
            let file = c["save config to ".len()..].trim().to_string();
            let candidate = s.pan.candidate(&s.running, None);
            s.pan.files.insert(file.clone(), candidate);
            format!("Config saved to {file}\r\n")
        }
        "load" if lower.starts_with("load config from ") => {
            if let Some(e) = locked_by_other(s) {
                return e;
            }
            let file = c["load config from ".len()..].trim().to_string();
            match s.pan.files.get(&file).cloned() {
                Some(cfg) => {
                    // The whole candidate is replaced: every administrator's
                    // pending changes go.
                    s.pan.pending = vec![(user.to_string(), Edit::Load(cfg))];
                    format!("Config loaded from {file}\r\n")
                }
                None => format!("Error: {file} does not exist\r\n"),
            }
        }
        "commit" => {
            if let Some(e) = commit_locked(s) {
                return e;
            }
            let rest = &lower["commit".len()..];
            if rest.trim().is_empty() {
                s.running = s.pan.candidate(&s.running, None);
                s.pan.pending.clear();
            } else if rest.trim_start().starts_with("partial") && s.pan.partial() {
                if s.pan.loaded() {
                    return AFTER_LOAD.into();
                }
                let Some(who) = named(rest) else {
                    return invalid(c);
                };
                s.running = s.pan.candidate(&s.running, Some(&who));
                s.pan.pending.retain(|(o, _)| *o != who);
            } else {
                return invalid(c);
            }
            if s.pan.commit_lock.as_deref() == Some(user) {
                s.pan.commit_lock = None;
            }
            "Configuration committed successfully\r\n".into()
        }
        "revert" if lower == "revert config" => {
            s.pan.pending.clear();
            "Candidate configuration reverted\r\n".into()
        }
        "revert" if lower.starts_with("revert config partial") && s.pan.partial_revert() => {
            if s.pan.loaded() {
                return AFTER_LOAD.into();
            }
            let Some(who) = named(&lower["revert config partial".len()..]) else {
                return invalid(c);
            };
            s.pan.pending.retain(|(o, _)| *o != who);
            "Candidate configuration reverted\r\n".into()
        }
        _ => invalid(c),
    }
}

/// Another administrator, in a session of their own, types `lines` into
/// the candidate and leaves them pending.
pub(super) fn pending_elsewhere(s: &mut Shared, owner: &str, lines: &[&str]) {
    for l in lines {
        let edit = if l.trim_start().starts_with("delete ") {
            Edit::Delete(l.to_string())
        } else {
            Edit::Set(l.to_string())
        };
        s.pan.pending.push((owner.to_string(), edit));
    }
}

/// Another administrator loads a file whose configuration is the running one
/// and `line`, and leaves it uncommitted.
pub(super) fn loaded_elsewhere(s: &mut Shared, owner: &str, line: &str) {
    let mut cfg = s.running.clone();
    cfg.push(line.to_string());
    s.pan.pending.push((owner.to_string(), Edit::Load(cfg)));
}

/// Every pending change, as `(administrator, line)`; a configuration
/// loaded whole is shown as `load`.
pub(super) fn pending(s: &Shared) -> Vec<(String, String)> {
    s.pan
        .pending
        .iter()
        .map(|(o, e)| {
            let line = match e {
                Edit::Set(l) | Edit::Delete(l) => l.clone(),
                Edit::Load(_) => "load".into(),
            };
            (o.clone(), line)
        })
        .collect()
}
