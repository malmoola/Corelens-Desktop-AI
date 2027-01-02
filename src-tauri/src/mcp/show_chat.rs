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
//! Branches whose commands a verb does not tell apart are held to their
//! reads by name.
//! A few reads that hold such a word are named in [`named_read`].
//!
//! A device's own help is a read as well: a command that reads, cut short
//! and ending in `?`, lists what may follow it, and `?` by itself lists the
//! commands. The help key leaves the words before it typed, and the line's
//! end then runs them: they are the start of a command that only reads, so
//! the device answers that it is incomplete and nothing else happens. A
//! line whose first word does not read is refused with or without the `?`.
//! Built from each vendor's command reference; none has met a device.

use std::sync::OnceLock;

use corelens_catalog::allowlist;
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
    "accept",
    "activate",
    "apply",
    "backup",
    "ban",
    "block",
    "bypass",
    "cable-diag",
    "cancel",
    "change",
    "commit",
    "connect",
    "copy",
    "cmd",
    "cpumask",
    "cpuset",
    "crash",
    "create",
    "deactivate",
    "deauth",
    "deauthenticate",
    "deny",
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
    "ioport",
    "iperf",
    "join",
    "kick",
    "leave",
    "led-flash",
    "level",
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
    "setpci",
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
/// after `diagnose` each is a branch of the tree: `diagnose log`, `diagnose
/// sys ha`. Anywhere else `log` could be `logout`.
const BRANCHES: &[(usize, &str)] = &[(0, "log"), (1, "ha")];

/// The `diagnose hardware` branches that only read. Its others write
/// registers and ports.
const HARDWARE_READS: &[&str] = &[
    "sysinfo",
    "deviceinfo",
    "lspci",
    "pciconfig",
    "certificate",
    "smartctl",
];

/// The form of capture that runs.
const CAPTURE: &str = "a capture runs only where it ends by itself and prints headers alone: `diagnose sniffer packet <interface> '<filter>' <level 1 or 4> <count 1-100>`, its filter of hosts, nets, ports and protocols joined by and, or, not";

/// Why a `diagnose` command does not only read, or `None` when it does.
/// Only what stands before the first pipe is looked at, which no quote can
/// hide: a quoted word is refused.
fn acts(lower: &str) -> Option<String> {
    let head = lower.split('|').next().unwrap_or("");
    // The one form that runs is a [`named_read`], met before this.
    if head.split_whitespace().nth(1) == Some("sniffer") {
        return Some(CAPTURE.into());
    }
    if lower.contains(['"', '\'', '\\']) {
        return Some("a quote or a backslash in a diagnose command can hide a word from the check, and only a capture's filter is written in quotes. Leave it out, and filter the whole list with `| grep <word>` instead".into());
    }
    let words: Vec<&str> = head.split_whitespace().skip(1).collect();
    let begins = |w: Option<&&str>, full: &str| w.is_some_and(|w| full.starts_with(*w));
    if begins(words.first(), "hardware")
        && !words.get(1).is_some_and(|w| HARDWARE_READS.contains(w))
    {
        return Some(format!(
            "of `diagnose hardware` only these read, and are written in full: {}",
            HARDWARE_READS.join(", ")
        ));
    }
    if begins(words.first(), "wireless-controller")
        && !matches!(words.get(1..3), Some(["wlac", "-c" | "-d" | "help"]))
    {
        return Some(
            "of `diagnose wireless-controller` only `wlac -c …`, `wlac -d …` and `wlac help` read"
                .into(),
        );
    }
    if matches!(words.as_slice(), ["sys", "session" | "session6", "sync"]) {
        return None;
    }
    let option = |w: &str| w.len() == 2 && w.starts_with('-');
    for (i, word) in words.iter().enumerate() {
        // What follows these is a value: a tunnel's, a port's name.
        let value = i > 0 && (option(words[i - 1]) || ["name", "nic"].contains(&words[i - 1]));
        if option(word) || value || BRANCHES.contains(&(i, *word)) {
            continue;
        }
        // `ip` and `switch` in full are keywords of their own.
        let completed = !["ip", "switch"].contains(word)
            && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        // `setreg`, `clearcounters`: a verb written into the word after it.
        let runs_on = [
            "set", "clear", "reset", "write", "delete", "kill", "flush", "poke",
        ]
        .into_iter()
        .find(|v| word.starts_with(v) && !["setting", "settings"].contains(word));
        if let Some(verb) = runs_on {
            return Some(format!(
                "`{word}` in a diagnose command reads as `{verb}`, which acts on the device"
            ));
        }
        let found = DIAGNOSE_ACTS.iter().find(|a| {
            (completed && a.starts_with(word))
                || word
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .any(|part| part == **a)
        });
        if let Some(verb) = found {
            return Some(format!("`{verb}` in a diagnose command acts on the device, and a word shortened to the start of such a verb is taken for it: write the words out in full"));
        }
    }
    None
}

/// Whether an ASA's `packet-tracer` only simulates: one flow, and after it
/// nothing but the form of the answer. `transmit` would send the packet.
fn traces_only(lower: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let head = lower.split('|').next().unwrap_or("");
    RE.get_or_init(|| {
        Regex::new(r"^packet-tracer input [a-z0-9/._-]+ (?:(?:tcp|udp|sctp) [0-9a-f.:]+ [a-z0-9-]+ [0-9a-f.:]+ [a-z0-9-]+|icmp [0-9a-f.:]+ [0-9]+ [0-9]+(?: [0-9]+)? [0-9a-f.:]+)(?: (?:detailed|xml))*$")
            .expect("a fixed regex")
    })
    .is_match(head.trim())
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
            // what ends it. No byte match (`udp[20:4]=…`): whether a packet
            // came back would confirm a guess at what it carries.
            r#"|diagnose sniffer packet [a-z0-9_.-]+ (?:none|'[a-z0-9 ./():-]*'|"[a-z0-9 ./():-]*") [14] (?:[1-9][0-9]?|100)(?: [al])?"#,
            // The releases a FortiGate is offered: it lists and installs none.
            r"|diagnose fdsm image-upgrade-matrix",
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

/// The whole of a line that asks a device what its commands are: the help
/// key by itself, which a network device answers with a list and leaves
/// nothing typed after. Only for the chat, and never on a shell, where `?`
/// is a file-name pattern ([`super::openwrt`] has its own list).
pub fn only_asks_for_help(command: &str) -> bool {
    command.trim() == "?"
}

/// Why a line with the help key anywhere but at its very end is refused:
/// the device answers the `?` where it stands, and what is typed after it
/// joins the words before it and runs, as a word no list was shown.
fn help_key(command: &str) -> Option<String> {
    allowlist::help_key_misplaced(command).map(|_| {
        format!(
            "`{}` was refused: a `?` asks the device's help at the place it stands, and what follows it is then typed on and run as another command than the one checked. It is taken only as the last character of the line, by itself or after a space, with no `|` in the line (`show ip ?`).",
            command.trim()
        )
    })
}

/// [`super::precheck`] for the chat: before anything is dialled.
pub fn precheck(command: &str) -> Result<(), String> {
    if only_asks_for_help(command) && super::not_text(command).is_none() {
        return Ok(());
    }
    if let Some(why) = help_key(command) {
        return Err(why);
    }
    let lower = command.trim().to_lowercase();
    if super::not_text(command).is_none() && !command.contains(';') {
        // What follows a pipe is still held to the filters.
        let piped = lower.split_once('|').map_or("", |(_, p)| p);
        let filters_only =
            piped.is_empty() || allowlist::verdict(&format!("show version |{piped}")).is_ok();
        if named_read(&lower) && filters_only {
            return Ok(());
        }
        if lower.starts_with("diagnose ") {
            if let Some(why) = acts(&lower) {
                return Err(format!("`{}` was refused: {why}.", command.trim()));
            }
        }
        // `show debugging` and its kind say what is on and turn nothing on.
        let shows = lower.split_whitespace().next() == Some("show");
        if shows && allowlist::verdict(command).is_ok() {
            return match super::refused_beside_debugging(&lower) {
                Some(why) => Err(format!("`{}` was refused: {why}.", command.trim())),
                None => Ok(()),
            };
        }
    }
    super::precheck(command).map_err(|why| why.replace(super::ONLY_LISTED, ONLY_READS))
}

/// What a refusal says of the rest, to the chat.
const ONLY_READS: &str = "Whatever only reads or measures runs at once; configuration is propose_config_change, and a command that acts on a device without being configuration (clear, debug, reload) is propose_device_command, which the engineer approves.";

/// [`super::platform_allows`] for the chat, on a device identified as `f`.
pub fn allows(f: Family, command: &str) -> Result<(), String> {
    let lower = command.trim().to_lowercase();
    let first = lower.split_whitespace().next().unwrap_or("");
    let named = named_read(&lower);
    if only_asks_for_help(command) {
        return Ok(());
    }
    if let Some(why) = help_key(command) {
        return Err(why);
    }
    match f {
        Family::FortiOs if named && first != "dir" => Ok(()),
        Family::FortiOs if first == "diagnose" => match acts(&lower) {
            None => Ok(()),
            Some(why) => Err(format!("`{}` was refused: {why}.", command.trim())),
        },
        Family::CiscoIos | Family::CiscoNxOs | Family::CiscoAsa | Family::AristaEos
            if named && first == "dir" =>
        {
            Ok(())
        }
        Family::CiscoAsa if first == "packet-tracer" => {
            if traces_only(&lower) {
                Ok(())
            } else {
                Err(format!("`{}` was refused: a trace is one flow and, after it, `detailed` or `xml`: `packet-tracer input <interface> tcp <source> <port> <destination> <port>`, or `icmp <source> <type> <code> <destination>`. Anything more could send the packet.", command.trim()))
            }
        }
        // Lookups and policy matches: the shared allowlist takes no other `test`.
        Family::PanOs if first == "test" => Ok(()),
        _ => super::platform_allows(f, command).map_err(|why| match (f, allowlist::probe(command.trim())) {
            (_, Some(_)) => why,
            (Family::FortiOs, None) => format!("`{}` was refused: on FortiOS `get …`, `show …`, every `diagnose …` that only reads, `execute ping`, `execute traceroute`, `execute time` and `execute date` run.", command.trim()),
            (Family::CiscoAsa, None) => format!("{why} So can `packet-tracer input …` and `dir`."),
            (Family::PanOs, None) => format!("{why} So can `test routing fib-lookup …` and the policy matches."),
            (Family::CiscoIos | Family::CiscoNxOs | Family::AristaEos, None) => format!("{why} So can `dir`."),
            _ => why,
        }),
    }
}

/// The output of the `diagnose` command `command` with the value after any
/// label that names a key or a password removed. The gate knows a
/// configuration's lines; a daemon's status prints `label : value`, in no
/// fixed form. The configuration error log quotes a line's words one by one
/// (`"set" "psksecret" "…"`) or runs a field into its value, so there the
/// rest of the line goes.
pub fn without_labelled_secrets(command: &str, text: &str) -> String {
    static LABEL: OnceLock<Regex> = OnceLock::new();
    static LOG: OnceLock<Regex> = OnceLock::new();
    let re = if command.to_lowercase().contains("config-error-log") {
        LOG.get_or_init(|| {
            Regex::new(r#"(?im)([\w-]*(?:pass|psk|secret|key|community|token|\benc\b)[\w-]*["':=]*[ \t]+)[^\r\n]+"#)
                .expect("a fixed regex")
        })
    } else {
        LABEL.get_or_init(|| {
            Regex::new(r"(?im)(\b[\w-]*(?:passphrase|passwd|password|psk|pre[ _-]?shared[ _-]?key|secret|pmk|ptk|gtk|sk_[a-z]+|session[ _-]?key|private[ _-]?key|api[ _-]?key|access[ _-]?token|community)[\w-]*(?:[ \t]+\d{1,4})?[ \t]*[:=][ \t]*)[^\s,;][^\r\n]*")
                .expect("a fixed regex")
        })
    };
    re.replace_all(text, |c: &regex::Captures| {
        format!("{}{}", &c[1], corelens_discover::fortigate_ipsec::REMOVED)
    })
    .into_owned()
}

#[cfg(test)]
#[path = "show_chat_tests.rs"]
mod tests;
