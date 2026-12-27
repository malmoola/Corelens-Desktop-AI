//! What the in-app chat may run on a device at once.
//!
//! The chat reads and diagnoses without an approval, so its commands are
//! held to what they do and not to a short list of names: every command
//! that only reads or measures runs, and one that configures the device or
//! acts on it does not. An assistant over MCP keeps the lists of
//! [`super::precheck`] and [`super::platform_allows`].
//!
//! FortiOS's `diagnose` is a tree of some thousands of commands, most of
//! them reads. One is refused when a word of it, or a part of a hyphenated
//! word, is a verb that acts ([`DIAGNOSE_ACTS`]). FortiOS completes a
//! shortened word, so the start of such a verb is refused as the verb is.
//! A few reads that hold such a word are named in [`named_read`].

use std::sync::OnceLock;

use corelens_discover::dialect::Family;
use regex::Regex;

/// Whose command it is: an assistant's over MCP, or the in-app chat's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reader {
    Listed,
    Chat,
}

/// Verbs that make a `diagnose` command act on the device, beside those the
/// shared allowlist refuses.
const DIAGNOSE_ACTS: &[&str] = &[
    // The shared allowlist's own, here for their shortened forms.
    "kill",
    "clear",
    "reset",
    "restart",
    "reboot",
    "delete",
    "purge",
    "flush",
    "set",
    "unset",
    "enable",
    "disable",
    "sniffer",
    "debug",
    "filter",
    "add",
    "up",
    "down",
    "test",
    "recalculate",
    // And the rest.
    "abort",
    "activate",
    "apply",
    "backup",
    "ban",
    "block",
    "bypass",
    "cancel",
    "change",
    "commit",
    "connect",
    "copy",
    "cpuset",
    "crash",
    "create",
    "deactivate",
    "deauth",
    "deauthenticate",
    "deregister",
    "destroy",
    "disconnect",
    "disktest",
    "downgrade",
    "download",
    "drop",
    "edit",
    "erase",
    "execute",
    "export",
    "failover",
    "force",
    "format",
    "halt",
    "import",
    "inject",
    "install",
    "iperf",
    "join",
    "kick",
    "leave",
    "load",
    "lock",
    "login",
    "logout",
    "loglevel",
    "migrate",
    "modify",
    "move",
    "panic",
    "pause",
    "poweroff",
    "provision",
    "push",
    "rebuild",
    "recover",
    "refresh",
    "register",
    "release",
    "reload",
    "remove",
    "rename",
    "renew",
    "repair",
    "replace",
    "restore",
    "resume",
    "resync",
    "retry",
    "revert",
    "revoke",
    "rollback",
    "run",
    "save",
    "send",
    "shutdown",
    "simulate",
    "start",
    "stop",
    "suspend",
    "switchover",
    "sync",
    "synchronize",
    "toggle",
    "trace",
    "traffictest",
    "trigger",
    "truncate",
    "unblock",
    "uninstall",
    "unload",
    "unlock",
    "unregister",
    "update",
    "upgrade",
    "upload",
    "wipe",
    "write",
];

/// Words in full that happen to begin one of [`DIAGNOSE_ACTS`], and where
/// after `diagnose` each is a branch of the tree: `diagnose ip`, `diagnose
/// log`, `diagnose sys ha`. Anywhere else `log` could be `logout`.
const BRANCHES: &[(usize, &str)] = &[(0, "ip"), (0, "log"), (1, "ha")];

/// The verb in a `diagnose` command that acts on the device, or `None`
/// when it only reads. Only what stands before the first pipe is looked at,
/// and not the value of a single-letter option (`wlac -d sta`).
fn acts(lower: &str) -> Option<&'static str> {
    let head = lower.split('|').next().unwrap_or("");
    let words: Vec<&str> = head.split_whitespace().skip(1).collect();
    let option = |w: &str| w.len() == 2 && w.starts_with('-');
    for (i, word) in words.iter().enumerate() {
        if option(word) {
            continue;
        }
        // Only a keyword is completed: not an option's value, and not a name
        // or an address, which holds what no keyword does (`root.b`).
        let completed = !(i > 0 && option(words[i - 1]))
            && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        for part in word.split(|c: char| !c.is_ascii_alphanumeric()) {
            // `switch-info`, `switch mac-address`: never `switchover`.
            if part.is_empty() || part == "switch" || BRANCHES.contains(&(i, *word)) {
                continue;
            }
            let found = DIAGNOSE_ACTS
                .iter()
                .find(|a| **a == part || (completed && a.starts_with(part)));
            if let Some(a) = found {
                return Some(a);
            }
        }
    }
    None
}

/// Reads that no rule by the first word or by an acting verb could know:
/// FortiOS's crash log, configuration error log and rating servers, which
/// stand under `diagnose debug`; a packet capture of headers alone that
/// ends by itself; its clock; and a listing of a device's own flash.
fn named_read(lower: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(concat!(
            r"^(?:",
            r"diagnose debug (?:crashlog (?:read|history)|config-error-log read|rating)",
            // Levels 1 and 4 print headers and no payload; the count is
            // what ends it.
            r#"|diagnose sniffer packet [a-z0-9_.-]+ (?:none|'[a-z0-9 .:/()\[\]=!-]*'|"[a-z0-9 .:/()\[\]=!-]*") [14] (?:[1-9][0-9]?|100)(?: [al])?"#,
            r"|execute (?:time|date)",
            r"|dir(?: /all)?(?: [a-z0-9_-]+:)?(?:/?[a-z0-9_.-]+)*/?",
            r")$"
        ))
        .expect("a fixed regex")
    });
    let head = lower.split('|').next().unwrap_or("");
    re.is_match(head.trim())
}

/// `command` with its first word, and FortiOS's `execute` before a ping,
/// written out, as a person shortens them. What is checked is then what is
/// sent. Anything else is left as it is.
pub fn written_out(command: &str) -> String {
    let command = command.trim();
    let (first, rest) = command.split_once(' ').unwrap_or((command, ""));
    let full = match first.to_ascii_lowercase().as_str() {
        "sh" | "sho" | "show" => "show",
        "diag" | "diagn" | "diagno" | "diagnos" | "diagnose" => "diagnose",
        "exe" | "exec" | "execut" | "execute" => "execute",
        _ => return command.to_string(),
    };
    if rest.is_empty() {
        full.to_string()
    } else {
        format!("{full} {rest}")
    }
}

/// [`super::precheck`] for the chat: before anything is dialled.
pub fn precheck(command: &str) -> Result<(), String> {
    let lower = command.trim().to_lowercase();
    if super::not_text(command).is_none() && !command.contains(';') {
        // What follows a pipe is still held to the filters.
        let piped = lower.split_once('|').map_or("", |(_, p)| p);
        let filters_only = piped.is_empty()
            || corelens_catalog::allowlist::verdict(&format!("show version |{piped}")).is_ok();
        if named_read(&lower) && filters_only {
            return Ok(());
        }
        // `show debugging` and its kind say what is on and turn nothing on.
        let shows = lower.split_whitespace().next() == Some("show");
        if shows && corelens_catalog::allowlist::verdict(command).is_ok() {
            return match super::refused_beside_debugging(&lower) {
                Some(why) => Err(format!("`{}` was refused: {why}.", command.trim())),
                None => Ok(()),
            };
        }
    }
    super::precheck(command)
}

/// [`super::platform_allows`] for the chat, on a device identified as `f`.
pub fn allows(f: Family, command: &str) -> Result<(), String> {
    let lower = command.trim().to_lowercase();
    let first = lower.split_whitespace().next().unwrap_or("");
    let named = named_read(&lower);
    match f {
        Family::FortiOs if named && first != "dir" => Ok(()),
        Family::FortiOs if first == "diagnose" => match acts(&lower) {
            None => Ok(()),
            Some(verb) => Err(format!(
                "`{}` was refused: `{verb}` in a diagnose command acts on the device, and a word shortened to the start of such a verb is taken for it. Every diagnose command that only reads runs: write its words out in full.",
                command.trim()
            )),
        },
        Family::CiscoIos | Family::CiscoNxOs | Family::CiscoAsa | Family::AristaEos
            if named && first == "dir" =>
        {
            Ok(())
        }
        // A simulation: the packet is traced through the rules, not sent.
        Family::CiscoAsa if lower.starts_with("packet-tracer input ") => Ok(()),
        // Lookups and policy matches: the shared allowlist takes no other `test`.
        Family::PanOs if first == "test" => Ok(()),
        _ => super::platform_allows(f, command),
    }
}

/// The output of a `diagnose` command with the value after any label that
/// names a key or a password removed. The gate knows a configuration's
/// lines; a daemon's status prints `label : value`, in no fixed form.
pub fn without_labelled_secrets(text: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?im)(\b[\w-]*(?:passphrase|passwd|password|psk|pre-?shared-?key|secret|pmk|ptk|gtk|sk_[a-z]+|session[ _-]?key|private[ _-]?key|community)[\w-]*[ \t]*[:=][ \t]*)[^\s,;][^\r\n]*")
            .expect("a fixed regex")
    })
    .replace_all(text, |c: &regex::Captures| {
        format!("{}{}", &c[1], corelens_discover::fortigate_ipsec::REMOVED)
    })
    .into_owned()
}

#[cfg(test)]
#[path = "show_chat_tests.rs"]
mod tests;
