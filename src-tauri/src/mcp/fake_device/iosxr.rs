//! The fake's IOS XR: a configuration session with a target configuration
//! of its own, `commit confirmed` bound to the session that typed it, the
//! commit list, and the configuration history's inconsistency alarms.
//!
//! What it does follows Cisco's IOS XR System Management Command Reference
//! (configuration management commands) where that says: `commit confirmed`
//! takes 30 to 300 seconds, and unconfirmed, the system reverts to the
//! configuration from before it when that time runs out; `rollback
//! configuration to <id>` goes back to the configuration from before the
//! commit `<id>`, undoing that commit and every one after it; `show
//! configuration rollback changes to <id>` prints what that rollback would
//! type, and `load rollback changes to <id>` in a configuration session
//! loads the same into its target configuration. Where the reference says nothing, the fake makes a choice and says
//! so: leaving the session that made a trial commit reverts it at once, as
//! posted sessions show the device warning; the revert is logged as a
//! commit of its own; the alarm history and the session list are printed
//! in the layout the reference's examples give, and the prompt carries the
//! route processor in front of the hostname as posted sessions show it.
//! Every reply here is reconstructed, not captured, which is why the IOS XR
//! procedure reports `verified_against_hardware() == false`.

use std::time::Duration;

use super::{diff, tree_lines, Handler, Mode, Shared, INVALID};

pub(super) const XR_VERSION: &str = "Cisco IOS XR Software, Version 7.5.2\r\nCopyright (c) 2013-2022 by Cisco Systems, Inc.\r\n\r\nBuild Information:\r\n Built By     : fixture\r\n Built On     : Thu Jan  1 00:00:00 UTC 2026\r\n\r\ncisco FIXTURE-XR () processor\r\nSystem uptime is 3 weeks\r\n";

/// The first commit id the fake lists, as the device numbers them.
const FIRST_ID: u64 = 1_000_000_001;

/// The configuration an XR fake starts with.
pub(super) fn running() -> Vec<String> {
    [
        "hostname SW1",
        "username reader",
        " group root-lr",
        " secret 10 $6$fixture$fixturefixturefixture",
        "interface Loopback0",
        " ipv4 address 192.0.2.1 255.255.255.255",
        "interface GigabitEthernet0/0/0/0",
        " description uplink",
        " ipv4 address 192.0.2.10 255.255.255.0",
        "interface GigabitEthernet0/0/0/5",
        " description spare",
        " shutdown",
        "ssh server v2",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// One entry of the commit list.
pub(super) struct XrCommit {
    pub id: u64,
    pub user: &'static str,
    /// `CLI`, or `Rollback` for a rollback and the revert of a trial.
    pub client: &'static str,
    /// The configuration this commit made running.
    pub config: Vec<String>,
}

/// What the IOS XR fake keeps besides what every kind does.
#[derive(Default)]
pub(super) struct Xr {
    /// The commit list, oldest first. The configuration before the oldest
    /// is the shared `first`.
    pub commits: Vec<XrCommit>,
    /// The inconsistency alarms raised and cleared, oldest first, each
    /// with the time the history prints.
    pub alarms: Vec<(bool, String)>,
    /// The session whose `commit confirmed` waits, and that commit's id.
    pub trial: Option<u64>,
    /// The sessions in configuration mode, by id, with their user.
    pub sessions: Vec<(u64, &'static str)>,
    /// The session holding `configure exclusive`.
    pub locked_by: Option<u64>,
    /// Another administrator commits these lines right after the device
    /// answers the `n`th read of the whole commit list from now on (in
    /// exec mode or with `do`), unless a session holds `configure
    /// exclusive`, in which case their commit is refused. Once only.
    pub commit_after_list: Option<(usize, Vec<String>)>,
    /// Whether that commit went in: `None` until it was tried.
    pub commit_after_landed: Option<bool>,
}

impl Xr {
    pub fn starting(config: &[String]) -> Xr {
        let commits = (0..3)
            .map(|n| XrCommit {
                id: FIRST_ID + n,
                user: "admin",
                client: "CLI",
                config: config.to_vec(),
            })
            .collect();
        Xr {
            commits,
            ..Xr::default()
        }
    }

    fn next_id(&self) -> u64 {
        self.commits.last().map(|c| c.id + 1).unwrap_or(FIRST_ID)
    }

    /// `show configuration commit list`, newest first, at most `n`.
    fn list(&self, n: Option<usize>) -> String {
        let mut out = String::from("SNo. Label/ID              User      Line                Client      Time Stamp\r\n~~~~ ~~~~~~~~              ~~~~      ~~~~                ~~~~~~      ~~~~~~~~~~\r\n");
        let total = self.commits.len();
        for (sno, c) in self
            .commits
            .iter()
            .rev()
            .take(n.unwrap_or(total))
            .enumerate()
        {
            let at = total - 1 - sno;
            out.push_str(&format!(
                "{:<4} {:<21} {:<9} {:<19} {:<11} Thu Dec  3 14:{:02}:00 2026\r\n",
                sno + 1,
                c.id,
                c.user,
                "vty0:node0_RP0_CPU0",
                c.client,
                10 + at
            ));
        }
        out
    }

    /// The configuration from before commit `id`.
    fn before(&self, first: &[String], id: u64) -> Option<Vec<String>> {
        let at = self.commits.iter().position(|c| c.id == id)?;
        Some(if at == 0 {
            first.to_vec()
        } else {
            self.commits[at - 1].config.clone()
        })
    }
}

/// The running configuration as `show running-config` prints it. Its
/// second line changes with every commit, as the device's does.
fn render(s: &Shared) -> String {
    let body: String = s.running.iter().map(|l| format!("{l}\r\n")).collect();
    format!("Building configuration...\r\n!! IOS XR Configuration 7.5.2\r\n!! Last configuration change at Thu Dec  3 14:{:02}:00 2026 by reader\r\n!\r\n{body}!\r\nend\r\n", 10 + s.xr.commits.len())
}

/// Each interface of the configuration: its name, whether it is shut, its
/// description and its IPv4 address.
fn interfaces(running: &[String]) -> Vec<(String, bool, String, Option<String>)> {
    diff::parse(&running.join("\n"))
        .lines
        .iter()
        .filter_map(|n| {
            let name = n.text.strip_prefix("interface ")?.to_string();
            let shut = n.children.iter().any(|c| c.text == "shutdown");
            let description = n
                .children
                .iter()
                .find_map(|c| c.text.strip_prefix("description "))
                .unwrap_or("")
                .to_string();
            let address = n
                .children
                .iter()
                .find_map(|c| c.text.strip_prefix("ipv4 address "))
                .and_then(|a| a.split_whitespace().next())
                .map(str::to_string);
            Some((name, shut, description, address))
        })
        .collect()
}

/// `show interfaces description`, as XR prints it, names cut short.
fn interfaces_description(running: &[String]) -> String {
    let mut out = String::from("Interface          Status      Protocol    Description\r\n--------------------------------------------------------------------------------\r\n");
    for (name, shut, description, _) in interfaces(running) {
        let short = name
            .replace("GigabitEthernet", "Gi")
            .replace("Loopback", "Lo");
        let state = if shut { "admin-down" } else { "up" };
        out.push_str(&format!(
            "{short:<18} {state:<11} {state:<11} {description}\r\n"
        ));
    }
    out
}

/// `show ipv4 interface brief`, as XR prints it.
fn ipv4_interface_brief(running: &[String]) -> String {
    let mut out = String::from(
        "\r\nInterface                      IP-Address      Status          Protocol Vrf-Name\r\n",
    );
    for (name, shut, _, address) in interfaces(running) {
        let (status, protocol) = if shut {
            ("Shutdown", "Down")
        } else {
            ("Up", "Up")
        };
        out.push_str(&format!(
            "{name:<30} {:<15} {status:<15} {protocol:<8} default\r\n",
            address.unwrap_or_else(|| "unassigned".into())
        ));
    }
    out
}

/// Lines a preview prints, `exit` closing a block as XR's `!` does.
fn preview(lines: Vec<String>) -> String {
    let body: String = lines
        .into_iter()
        .map(|l| {
            if l == "exit" {
                "!\r\n".to_string()
            } else {
                format!("{l}\r\n")
            }
        })
        .collect();
    format!("Building configuration...\r\n{body}end\r\n")
}

/// `show commit changes diff`: what the target configuration adds and
/// takes out against the running one, each line under its block.
fn target_diff(running: &[String], target: &[String]) -> String {
    let d = diff::tree_diff(
        &diff::parse(&running.join("\n")),
        &diff::parse(&target.join("\n")),
    );
    let mut out = String::from("Building configuration...\r\n!! IOS XR Configuration 7.5.2\r\n");
    for l in d {
        let line = match (l.mark.as_str(), l.text.strip_prefix(' ')) {
            (" ", _) => format!("  {}", l.text),
            (mark, Some(child)) => format!("{mark}  {child}"),
            (mark, None) => format!("{mark} {}", l.text),
        };
        out.push_str(&format!("{line}\r\n"));
    }
    out.push_str("end\r\n");
    out
}

impl Shared {
    /// A trial commit's session left before it was confirmed, or its time
    /// ran out: the configuration from before it comes back, logged as a
    /// commit of its own.
    pub(super) fn xr_revert(&mut self) {
        self.xr.trial = None;
        if let Some(before) = self.stop_timer() {
            self.running = before.clone();
            let id = self.xr.next_id();
            self.xr.commits.push(XrCommit {
                id,
                user: "system",
                client: "Rollback",
                config: before,
            });
        }
    }

    /// Session `id` is gone: its trial commit reverts, its lock is let go.
    pub(super) fn xr_session_gone(&mut self, id: u64) {
        if self.xr.trial == Some(id) {
            self.xr_revert();
        }
        self.xr.sessions.retain(|(s, _)| *s != id);
        if self.xr.locked_by == Some(id) {
            self.xr.locked_by = None;
        }
    }

    /// After the device answered `command`: another administrator's
    /// commit, where one was set to follow this read of the commit list.
    pub(super) fn xr_after(&mut self, command: &str) {
        let lower = command.trim().to_ascii_lowercase();
        if lower.strip_prefix("do ").unwrap_or(&lower).trim() != "show configuration commit list" {
            return;
        }
        let Some((n, lines)) = self.xr.commit_after_list.take() else {
            return;
        };
        if n > 1 {
            self.xr.commit_after_list = Some((n - 1, lines));
            return;
        }
        if self.xr.locked_by.is_some() {
            self.xr.commit_after_landed = Some(false);
            return;
        }
        let target = tree_lines(&diff::apply(&diff::parse(&self.running.join("\n")), &lines));
        self.xr_commit("admin", target);
        self.xr.commit_after_landed = Some(true);
    }

    /// A commit of `target` by `user`, as the next entry.
    pub(super) fn xr_commit(&mut self, user: &'static str, target: Vec<String>) -> u64 {
        let id = self.xr.next_id();
        self.running = target.clone();
        self.xr.commits.push(XrCommit {
            id,
            user,
            client: "CLI",
            config: target,
        });
        id
    }

    fn xr_exec(&mut self, session: u64, c: &str) -> Result<String, ()> {
        let lower = c.to_ascii_lowercase();
        if let Some(f) = self.shows.get(&lower).cloned() {
            return Ok(f(&self.running).replace('\n', "\r\n"));
        }
        if self.refuse.iter().any(|r| c.contains(r.as_str())) {
            return Ok(INVALID.into());
        }
        let words: Vec<&str> = lower.split_whitespace().collect();
        Ok(match words.as_slice() {
            [] | ["terminal", "length", "0"] | ["terminal", "width", _] => String::new(),
            ["show", "version"] => XR_VERSION.into(),
            ["show", "running-config"] => render(self),
            ["show", "interfaces", "description"] => interfaces_description(&self.running),
            ["show", "ipv4", "interface", "brief"] => ipv4_interface_brief(&self.running),
            // The fake has no neighbours: XR prints nothing for them.
            // Nor bundles: the fake answers `show bundle` with nothing.
            ["show", "lldp", "neighbors", "detail"]
            | ["show", "cdp", "neighbors", "detail"]
            | ["show", "bundle"] => String::new(),
            ["show", "configuration", "commit", "list", rest @ ..] => match rest {
                [] | ["detail"] => self.xr.list(None),
                [n] | [n, "detail"] => match n.parse() {
                    Ok(n) => self.xr.list(Some(n)),
                    Err(_) => INVALID.into(),
                },
                _ => INVALID.into(),
            },
            ["show", "configuration", "history", "alarm"] => {
                let mut out = String::from("Sno.  Event      Info                                Time Stamp\r\n~~~~  ~~~~~      ~~~~                                ~~~~~~~~~~\r\n");
                for (n, (raised, at)) in self.xr.alarms.iter().enumerate() {
                    let info = if *raised {
                        "inconsistency alarm raised"
                    } else {
                        "inconsistency alarm cleared"
                    };
                    out.push_str(&format!("{:<5} alarm      {info:<35} {at}\r\n", n + 1));
                }
                out
            }
            ["show", "configuration", "sessions"] => {
                let mut out = String::from("Current Configuration Session  Line       User     Date                     Lock\r\n");
                for (id, user) in &self.xr.sessions {
                    let lock = if self.xr.locked_by == Some(*id) {
                        "*"
                    } else {
                        ""
                    };
                    out.push_str(&format!("00000050-{id:08x}-00000000     vty{id}       {user:<8} Thu Dec  3 14:20:00 2026  {lock}\r\n"));
                }
                out
            }
            ["show", "configuration", "rollback", "changes", "to", id] => match id
                .parse()
                .ok()
                .and_then(|id| self.xr.before(&self.first, id))
            {
                Some(then) => preview(diff::reverse(
                    &diff::parse(&then.join("\n")),
                    &diff::parse(&self.running.join("\n")),
                )),
                None => format!("% Invalid commit ID '{id}'\r\n"),
            },
            ["rollback", "configuration", "to", id] => {
                if self.xr.locked_by.is_some_and(|by| by != session) {
                    return Ok(
                        "% Failed to commit: the configuration is locked by another session\r\n"
                            .into(),
                    );
                }
                match id
                    .parse()
                    .ok()
                    .and_then(|n: u64| self.xr.before(&self.first, n).map(|then| (n, then)))
                {
                    Some((n, then)) => {
                        let id = self.xr.next_id();
                        self.running = then.clone();
                        self.xr.commits.push(XrCommit {
                            id,
                            user: "reader",
                            client: "Rollback",
                            config: then,
                        });
                        format!("Loading Rollback Changes.\r\nLoaded Rollback Changes in 1 sec\r\nCommitting.\r\n1 items committed in 1 sec (0)items/sec\r\nUpdating.\r\nUpdated Commit database in 1 sec\r\nConfiguration successfully rolled back to '{n}'.\r\n")
                    }
                    None => format!("% Invalid commit ID '{id}'\r\n"),
                }
            }
            _ => return Err(()),
        })
    }
}

impl Handler {
    pub(super) fn xr_prompt(&self) -> String {
        match &self.mode {
            Mode::Exec => "RP/0/RP0/CPU0:SW1#".into(),
            Mode::Config { block: None, .. } => "RP/0/RP0/CPU0:SW1(config)#".into(),
            Mode::Config { block: Some(b), .. } => {
                let sub = if b.to_ascii_lowercase().starts_with("interface") {
                    "config-if"
                } else {
                    "config-sub"
                };
                format!("RP/0/RP0/CPU0:SW1({sub})#")
            }
        }
    }

    pub(super) fn iosxr(&mut self, s: &mut Shared, command: &str) -> String {
        let c = command.trim();
        let lower = c.to_ascii_lowercase();
        let id = self.session;
        match self.mode.clone() {
            Mode::Exec => {
                if let Ok(out) = s.xr_exec(id, c) {
                    return out;
                }
                match lower.as_str() {
                    "configure exclusive" | "configure" | "configure terminal" => {
                        let exclusive = lower == "configure exclusive";
                        if s.xr.locked_by.is_some_and(|by| by != id)
                            || (exclusive && s.xr.sessions.iter().any(|(other, _)| *other != id))
                        {
                            return "% Failed to lock the configuration: another configuration session is open\r\n".into();
                        }
                        if exclusive {
                            s.xr.locked_by = Some(id);
                        }
                        s.xr.sessions.push((id, "reader"));
                        self.mode = Mode::Config {
                            block: None,
                            candidate: s.running.clone(),
                        };
                        String::new()
                    }
                    _ => INVALID.into(),
                }
            }
            Mode::Config { block, candidate } => {
                let leave = |me: &mut Handler, s: &mut Shared| {
                    me.mode = Mode::Exec;
                    s.xr_session_gone(id);
                };
                if let Some(rest) = c.strip_prefix("do ") {
                    let rest = rest.trim();
                    let first = rest
                        .split_whitespace()
                        .next()
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if first == "configure" || first == "rollback" {
                        return INVALID.into();
                    }
                    return s.xr_exec(id, rest).unwrap_or_else(|_| INVALID.into());
                }
                if lower == "show commit changes diff" {
                    return target_diff(&s.running, &candidate);
                }
                // What `rollback configuration to <id>` would commit, loaded
                // into this session's target configuration instead.
                if let ["load", "rollback", "changes", "to", n] =
                    lower.split_whitespace().collect::<Vec<_>>().as_slice()
                {
                    return match n.parse().ok().and_then(|n: u64| s.xr.before(&s.first, n)) {
                        Some(then) => {
                            let candidate = if candidate == s.running {
                                then
                            } else {
                                tree_lines(&diff::apply(
                                    &diff::parse(&candidate.join("\n")),
                                    &diff::reverse(
                                        &diff::parse(&then.join("\n")),
                                        &diff::parse(&s.running.join("\n")),
                                    ),
                                ))
                            };
                            self.mode = Mode::Config {
                                block: None,
                                candidate,
                            };
                            "Loading Rollback Changes.\r\nLoaded Rollback Changes in 1 sec\r\n"
                                .into()
                        }
                        None => format!("% Invalid commit ID '{n}'\r\n"),
                    };
                }
                if lower == "abort" || lower == "end" || (lower == "exit" && block.is_none()) {
                    // The target configuration is discarded, and a trial
                    // commit this session made reverts as it leaves.
                    leave(self, s);
                    return String::new();
                }
                if lower == "exit" {
                    self.mode = Mode::Config {
                        block: None,
                        candidate,
                    };
                    return String::new();
                }
                let words: Vec<&str> = lower.split_whitespace().collect();
                if words.first() == Some(&"commit") {
                    return match words.as_slice() {
                        ["commit", "confirmed", n] => {
                            let Ok(seconds) = n.parse::<u64>() else {
                                return INVALID.into();
                            };
                            if !(30..=300).contains(&seconds) {
                                return INVALID.into();
                            }
                            if s.xr.trial.is_some() {
                                return "% Failed to commit: a trial commit is waiting to be confirmed\r\n".into();
                            }
                            if candidate == s.running {
                                return "% No configuration changes to commit.\r\n".into();
                            }
                            let before = s.running.clone();
                            s.xr_commit("reader", candidate.clone());
                            s.start_timer(before, Duration::from_secs(seconds));
                            s.xr.trial = Some(id);
                            self.mode = Mode::Config {
                                block: None,
                                candidate,
                            };
                            String::new()
                        }
                        ["commit"] => {
                            if s.xr.trial == Some(id) {
                                s.stop_timer();
                                s.xr.trial = None;
                                if candidate != s.running {
                                    s.xr_commit("reader", candidate.clone());
                                }
                                self.mode = Mode::Config {
                                    block: None,
                                    candidate,
                                };
                                return String::new();
                            }
                            if candidate == s.running {
                                return "% No configuration changes to commit.\r\n".into();
                            }
                            s.xr_commit("reader", candidate.clone());
                            self.mode = Mode::Config {
                                block: None,
                                candidate,
                            };
                            String::new()
                        }
                        _ => INVALID.into(),
                    };
                }
                if s.refuse.iter().any(|r| c.contains(r.as_str())) {
                    return INVALID.into();
                }
                let mut candidate = candidate;
                let opens = diff::opens_block(c);
                let typed: Vec<String> = match (&block, opens) {
                    (Some(b), false) => vec![b.clone(), c.to_string()],
                    _ => vec![c.to_string()],
                };
                if !s.ignore.iter().any(|r| c.contains(r.as_str())) {
                    candidate =
                        tree_lines(&diff::apply(&diff::parse(&candidate.join("\n")), &typed));
                }
                let block = if opens {
                    Some(diff::canonical(c))
                } else {
                    block
                };
                self.mode = Mode::Config { block, candidate };
                String::new()
            }
        }
    }
}
