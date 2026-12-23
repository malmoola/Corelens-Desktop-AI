//! The read-only allowlist, as the collector applies it to every command
//! before it is sent — catalog entries included. `scripts/allowlist.mjs`
//! and `sidecar/corelens_sidecar/allowlist.py` implement the same rule and
//! return the same reason strings; `resources/catalog/allowlist-cases.json`
//! pins all three to one fixture.
//!
//! The spec's non-negotiable reads: commands must match
//! `^(show|get|display|dis |diagnose|execute (traceroute|ping)|test |ping|traceroute|/.* print)`
//! and never contain config/write/commit/reload/reboot/factoryreset/delete/clear.
//! Read literally, "never contain config" refuses `show running-config`,
//! which the same spec lists in every catalog; so the second half is read
//! as verbs: a forbidden word is refused when it is the first token of the
//! command, and `running-config`, `configuration` and `config running`
//! after a read verb are nouns. Three things the literal rule misses are
//! added: a pipe may only feed a filter, never `redirect`, `tee`, `append`,
//! `save` or `copy`; a command may not carry a newline; and it may not
//! carry a `;`, after which some platforms run a second command. No catalog
//! or playbook command uses one. A handful of read-only commands the spec
//! lists but its regex does not cover are allowed as literals, named below.
//!
//! The spec's `/.* print` is read as RouterOS's own shape: a menu path of
//! plain words and then `print` as a word, so a `print` inside a quoted
//! argument does not make a write command a read. RouterOS runs whatever
//! is between `[` and `]` as a command, and `print file=` writes the
//! listing to a file on the router, so neither passes, and no word of the
//! menu path may be a write verb. A pipe into `find`, `sort` or `uniq` may
//! filter but not use the options that write a file or run a program.
//!
//! A verb is matched whole: an abbreviation such as `sh` is refused, never
//! expanded, since expanding it would let more through. It is a whole word,
//! followed by a space or the end, so `showx`, `getall` and `diagnosefoo`
//! are not reads.
//!
//! `test` passes only for the simulations in [`TEST_SIMULATIONS`], and
//! `display diagnostic-information` not at all ([`DIAGNOSTIC_INFORMATION`]).
//!
//! `diagnose` is FortiOS's, and it is not only a read: `diagnose sys kill`,
//! `diagnose sys session clear`, `diagnose vpn tunnel up`, `diagnose sys ha
//! reset-uptime` and `diagnose test application` act on the device, and
//! `diagnose debug` and `diagnose sniffer` change what the console prints.
//! So a `diagnose` command is refused when a word before its first pipe, or
//! a part of a hyphenated word, is one of [`DIAGNOSE_ACTS`].

use std::sync::OnceLock;

use regex::Regex;

/// Read-only commands the spec lists that its own regex does not reach. Literal prefixes.
const LITERALS: &[&str] = &[
    "execute switch-controller get-conn-status",
    "execute traceroute-options source",
    "execute dhcp lease-list",
    "packet-tracer input",
    "ip -j ",
    "ip -4 ",
    "ip -6 ",
    "ip addr",
    "ip route",
    "ip neigh",
    "ip link",
    "ip vrf",
    "bridge -j fdb show",
    "bridge fdb show",
    "lldpcli show ",
    "lldpctl",
    "esxcli network nic list",
    "esxcli network vswitch standard list",
    "vim-cmd hostsvc/net/query_networkhint",
    "Get-NetIPConfiguration",
    "Get-NetRoute",
    "Get-NetNeighbor",
    // The JSON forms of the ESXi and Windows reads.
    "esxcli --formatter=json system version get",
    "esxcli --formatter=json system hostname get",
    "esxcli --formatter=json network nic list",
    "esxcli --formatter=json network ip interface ipv4 get",
    "esxcli --formatter=json network ip route ipv4 list",
    "esxcli --formatter=json network ip neighbor list",
    "Get-NetAdapter",
    "Get-NetIPAddress",
    "net show ",
    "nv show ",
    "pveversion",
    "qm list",
    "pct list",
    // UniFi switches, in their BusyBox shell; system.cfg only for its port and VLAN lines.
    "mca-cli-op info",
    "mca-dump",
    "swctrl mac show",
    "swctrl lldp show",
    "swctrl poe show",
    "grep -e ^switch.port. -e ^switch.vlan. /tmp/system.cfg",
];

const FORBIDDEN: &[&str] = &[
    "config",
    "configure",
    "conf",
    "write",
    "wr",
    "commit",
    "reload",
    "reboot",
    "factoryreset",
    "factory-reset",
    "delete",
    "del",
    "clear",
    "erase",
    "copy",
    "set",
    "request",
    "install",
    "format",
    "no",
    "debug",
    "undebug",
    "shutdown",
    "halt",
    "rm",
    "sudo",
    "su",
    "kill",
    "system-view",
    "edit",
    "load",
    "rollback",
    "restore",
    "upgrade",
    "run",
    "do",
    "vsh",
];

/// A literal is a prefix, so its command's words are checked too —
/// `ip link` must not let `ip link set …` through.
const WRITE_WORDS: &[&str] = &[
    "add",
    "del",
    "delete",
    "set",
    "change",
    "replace",
    "flush",
    "append",
    "prepend",
    "exec",
    "save",
    "restore",
    "update",
    "configure",
    "unconfigure",
    "pause",
    "resume",
    "restart",
    "reset",
    "shutdown",
    "destroy",
    "remove",
    "start",
    "stop",
    "create",
    "migrate",
];

/// Words that make a `diagnose` command act on the device or the console
/// rather than read it, matched whole or as a part of a hyphenated word.
/// `filter` sets the session filter that `clear` acts on; `up` and `down`
/// bring a tunnel up or down; `test` runs a daemon's test menu, which can
/// restart it, or writes test log messages; `recalculate` recomputes the
/// HA checksums.
const DIAGNOSE_ACTS: &[&str] = &[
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
];

/// The `test` commands that only simulate: PAN-OS's route lookup and its
/// policy matches, which evaluate a flow against the rules and change
/// nothing (PAN-OS CLI Quick Start, "Test Policy Matches"). Any other
/// `test` acts: IOS `test crash` and `test cable-diagnostics tdr`, PAN-OS
/// `test vpn ike-sa` and `test vpn ipsec-sa`, which start a negotiation,
/// and `test authentication`, which logs in to a server. Matched whole
/// words from the second word on.
const TEST_SIMULATIONS: &[&[&str]] = &[
    &["routing", "fib-lookup"],
    &["security-policy-match"],
    &["nat-policy-match"],
    &["pbf-policy-match"],
    &["decryption-policy-match"],
    &["authentication-policy-match"],
];

/// Comware's and VRP's `display diagnostic-information` saves an archive
/// to flash when given a file name, and Comware's asks whether to save
/// when given none. Refused in every form, abbreviated to `diag` or more.
const DIAGNOSTIC_INFORMATION: &str = "diagnostic-information";

/// Shell operators — a second command, a background one, a
/// substitution or a redirection. `|` is a pipe and is checked apart.
const SHELL: &[&str] = &["&&", "||", "&", "`", "$(", ">", "<"];

/// Pipe targets that only filter what comes back, with the shell's `find`,
/// `sort`, `uniq` and `wc` held to their harmless forms in [`pipe_writes`].
/// Not Junos's `trim`, which cuts the start off every line: a line holding
/// a secret, without the words before it, is no longer known to hold one.
const FILTERS: &[&str] = &[
    "include",
    "inc",
    "i",
    "exclude",
    "exc",
    "e",
    "begin",
    "b",
    "section",
    "sec",
    "count",
    "c",
    "json",
    "json-pretty",
    "xml",
    "display",
    "no-more",
    "match",
    "except",
    "find",
    "last",
    "grep",
    "head",
    "tail",
    "ConvertTo-Json",
    "format-json",
    "utility",
    "refresh",
    "sort",
    "uniq",
    "wc",
    "nomore",
];

fn verb() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^((show|get|display|dis|diagnose|execute (traceroute|ping)|test|ping|traceroute)( |$)|/[A-Za-z0-9_/-]+( [A-Za-z0-9_/-]+)* print( |$))").expect("a fixed regex"))
}

/// `find`'s actions that delete, run a program or write a file.
const FIND_WRITES: &[&str] = &[
    "-delete", "-exec", "-execdir", "-ok", "-okdir", "-fprint", "-fprint0", "-fprintf", "-fls",
];

/// Characters a shell reads rather than passes on: quotes and a backslash
/// (an option written `'-o'` or `-\o` is still that option), an expansion,
/// a file-name pattern, a brace list and a home folder.
const SHELL_CHARS: &[char] = &['\'', '"', '\\', '$', '*', '?', '{', '~'];

/// `sort`'s options that only say how lines are ordered, and `uniq`'s and
/// `wc`'s that only say what is compared or counted.
const SORT_FLAGS: &str = "bdfghiMnRruVz";
const UNIQ_FLAGS: &str = "cdDiuz";
const WC_FLAGS: &str = "clmwL";

fn sort_key() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^[0-9]+(\.[0-9]+)?[bdfghiMnRrV]*(,[0-9]+(\.[0-9]+)?[bdfghiMnRrV]*)?$")
            .expect("a fixed regex")
    })
}

/// Whether every argument is a group of the short options in `flags`, or
/// one of the options in `valued` with a value `value_ok` accepts, attached
/// or as the next argument. No long option (the tools take any unambiguous
/// start of one), no file name, nothing a shell would rewrite.
fn only_options(
    args: &[&str],
    flags: &str,
    valued: &str,
    value_ok: impl Fn(char, &str) -> bool,
) -> bool {
    let mut i = 0;
    while i < args.len() {
        let a = args[i];
        i += 1;
        if a.contains(SHELL_CHARS) || !a.starts_with('-') || a.starts_with("--") || a.len() < 2 {
            return false;
        }
        for (at, c) in a.char_indices().skip(1) {
            if flags.contains(c) {
                continue;
            }
            if !valued.contains(c) {
                return false;
            }
            let attached = &a[at + c.len_utf8()..];
            let value = if attached.is_empty() {
                i += 1;
                match args.get(i - 1) {
                    Some(v) => *v,
                    None => return false,
                }
            } else {
                attached
            };
            if value.contains(SHELL_CHARS) || !value_ok(c, value) {
                return false;
            }
            break;
        }
    }
    true
}

/// Whether a pipe stage into `find`, `sort`, `uniq` or `wc` could write a
/// file, run a program or read a file of its own. `sort`, `uniq` and `wc`
/// are held to what is known to be harmless and not to a list of what is
/// not: short options that order, compare or count, `sort -k` and `-t` and
/// `uniq -f`, `-s` and `-w` with their value, and nothing else. `find` is
/// also a platform's own filter whose argument is a pattern, so it is
/// refused its actions however they are quoted, and anything a shell would
/// expand into one.
fn pipe_writes(target: &str, args: &[&str]) -> bool {
    match target {
        "find" => args.iter().any(|a| {
            let bare: String = a
                .chars()
                .filter(|c| !matches!(c, '\'' | '"' | '\\'))
                .collect();
            a.contains('$')
                || a.contains('{')
                || FIND_WRITES.contains(&bare.as_str())
                || (bare.starts_with('-') && bare.contains(['*', '?', '[']))
        }),
        "sort" => !only_options(args, SORT_FLAGS, "kt", |option, value| match option {
            'k' => sort_key().is_match(value),
            _ => value.len() == 1,
        }),
        "uniq" => !only_options(args, UNIQ_FLAGS, "fsw", |_, value| {
            value.bytes().all(|b| b.is_ascii_digit())
        }),
        "wc" => !only_options(args, WC_FLAGS, "", |_, _| false),
        _ => false,
    }
}

/// `Ok` or the reason, worded exactly as the other two implementations word it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Ok,
    Refused(String),
}

impl Verdict {
    pub fn is_ok(&self) -> bool {
        matches!(self, Verdict::Ok)
    }
    pub fn reason(&self) -> &str {
        match self {
            Verdict::Ok => "ok",
            Verdict::Refused(r) => r,
        }
    }
}

/// The allowlist verdict for one command line.
pub fn verdict(command: &str) -> Verdict {
    if command.contains('\r') || command.contains('\n') {
        return Verdict::Refused("carries a newline".into());
    }
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return Verdict::Refused("empty".into());
    }
    // A second command after the first, which some platforms run.
    if trimmed.contains(';') {
        return Verdict::Refused("carries a \";\"".into());
    }
    // What a shell would run as a second command, or write to a file.
    if SHELL.iter().any(|op| trimmed.contains(op)) {
        return Verdict::Refused("carries a shell operator".into());
    }
    let literal = LITERALS.iter().any(|l| trimmed.starts_with(l));
    if !literal && !verb().is_match(trimmed) {
        return Verdict::Refused("first word is not a read verb".into());
    }
    let first = trimmed
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let first = first.strip_prefix('/').unwrap_or(&first);
    if FORBIDDEN.contains(&first) && !literal {
        return Verdict::Refused(format!("forbidden verb \"{first}\""));
    }
    if literal {
        if let Some(w) = trimmed
            .split_whitespace()
            .find(|w| WRITE_WORDS.contains(&w.to_ascii_lowercase().as_str()))
        {
            return Verdict::Refused(format!("\"{}\" changes the device", w.to_ascii_lowercase()));
        }
    }
    if !literal && (first == "test" || first == "display" || first == "dis") {
        let rest: Vec<&str> = trimmed.split_whitespace().skip(1).collect();
        if first == "test" && !TEST_SIMULATIONS.iter().any(|sim| rest.starts_with(sim)) {
            return Verdict::Refused("\"test\" only runs a lookup or a policy match".into());
        }
        let second = rest.first().copied().unwrap_or("").to_ascii_lowercase();
        if first != "test" && second.len() >= 4 && DIAGNOSTIC_INFORMATION.starts_with(&second) {
            return Verdict::Refused(
                "\"display diagnostic-information\" can write an archive to flash".into(),
            );
        }
    }
    if first == "diagnose" {
        let head = trimmed.split('|').next().unwrap_or("").to_ascii_lowercase();
        if let Some(w) = head
            .split_whitespace()
            .flat_map(|w| w.split('-'))
            .find(|w| DIAGNOSE_ACTS.contains(w))
        {
            return Verdict::Refused(format!("\"{w}\" in a diagnose command acts on the device"));
        }
    }
    if !literal && trimmed.starts_with('/') {
        // RouterOS runs what is between brackets as a command of its own.
        if trimmed.contains('[') {
            return Verdict::Refused("carries a \"[\"".into());
        }
        let words: Vec<&str> = trimmed.split_whitespace().collect();
        let print = words
            .iter()
            .position(|w| *w == "print")
            .unwrap_or(words.len());
        let menu = words[..print]
            .iter()
            .flat_map(|w| w.split('/'))
            .map(str::to_ascii_lowercase);
        for w in menu {
            if WRITE_WORDS.contains(&w.as_str()) || FORBIDDEN.contains(&w.as_str()) {
                return Verdict::Refused(format!("\"{w}\" changes the device"));
            }
        }
        if words[print..]
            .iter()
            .any(|w| w.to_ascii_lowercase().starts_with("file="))
        {
            return Verdict::Refused("\"file=\" writes a file on the device".into());
        }
    }
    for pipe in trimmed.split('|').skip(1) {
        let mut stage = pipe.split_whitespace();
        let target = stage.next().unwrap_or("");
        // `show run | include ^ip route |^router ` — a regex alternation inside an include, not a new pipe.
        if target.is_empty() || target.starts_with('^') || target.starts_with('[') {
            continue;
        }
        if !FILTERS.contains(&target) {
            return Verdict::Refused(format!("pipe target \"{target}\" is not a filter"));
        }
        if pipe_writes(target, &stage.collect::<Vec<_>>()) {
            return Verdict::Refused(format!(
                "pipe into \"{target}\" writes a file or runs a command"
            ));
        }
    }
    Verdict::Ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_verb_is_allowed_and_a_write_verb_is_not() {
        assert!(verdict("show ip route").is_ok());
        assert!(verdict("get system status").is_ok());
        assert!(verdict("display current-configuration").is_ok());
        assert!(verdict("/ip route print").is_ok());
        assert_eq!(
            verdict("configure terminal").reason(),
            "first word is not a read verb"
        );
        assert_eq!(
            verdict("write memory").reason(),
            "first word is not a read verb"
        );
        assert_eq!(verdict("reload").reason(), "first word is not a read verb");
    }

    #[test]
    fn a_shell_program_after_a_pipe_takes_only_its_harmless_options() {
        for command in [
            "show running-config | sort --o=/mnt/flash/startup-config",
            "show version | sort --out /mnt/flash/x",
            "show version | sort '-o' /mnt/flash/x",
            "show version | sort \"--output=/mnt/flash/x\"",
            "show version | sort -S 1k --compress=/bin/sh",
            "show version | sort \\-o x",
            "show version | sort --\\output=x",
            "show version | sort -T /tmp",
            "show version | sort --files0-from=F",
            "show version | sort /mnt/flash/startup-config",
            "show version | uniq 1 2",
            "show version | wc --files0-from=F",
            "ip -j addr | find / '-delete'",
            "ip -j addr | find / -\\delete",
            "ip -j addr | find / \"-exec\" rm x +",
        ] {
            assert!(
                verdict(command)
                    .reason()
                    .ends_with("writes a file or runs a command"),
                "{command:?}: {}",
                verdict(command).reason()
            );
        }
        for command in [
            "show version | sort -k2n,3 -t , -ru",
            "show version | uniq -c -w 8",
            "show version | wc -l",
            "show interfaces | find \"Physical interface\"",
        ] {
            assert!(verdict(command).is_ok(), "{command:?}");
        }
    }

    #[test]
    fn a_configuration_is_a_noun_after_a_read_verb() {
        assert!(verdict("show running-config").is_ok());
        assert!(verdict("show configuration | display set").is_ok());
        assert!(verdict("show config running").is_ok());
    }

    #[test]
    fn a_semicolon_is_refused_whatever_follows_it() {
        for command in [
            "show version ; reload",
            "show version ; configure terminal",
            "show clock; show version",
            "show clock;show version",
            "ip -j addr; ip -j route",
            ";",
        ] {
            assert_eq!(verdict(command).reason(), "carries a \";\"", "{command:?}");
        }
    }

    #[test]
    fn run_do_and_vsh_are_never_a_first_word() {
        for command in ["run show version", "do show running-config", "vsh -c x"] {
            assert!(!verdict(command).is_ok(), "{command:?}");
        }
        for word in ["run", "do", "vsh"] {
            assert_eq!(
                verdict(&format!("/{word} print")).reason(),
                format!("forbidden verb \"{word}\"")
            );
        }
        assert!(verdict("show run | include ^hostname").is_ok());
    }

    #[test]
    fn a_pipe_may_only_filter() {
        assert!(verdict("show run | include ^ip route |^router ").is_ok());
        assert!(verdict("show version | json").is_ok());
        assert_eq!(
            verdict("show run | redirect flash:x").reason(),
            "pipe target \"redirect\" is not a filter"
        );
        assert_eq!(
            verdict("show run | tee bootflash:x").reason(),
            "pipe target \"tee\" is not a filter"
        );
        assert_eq!(
            verdict("show configuration | save /var/tmp/x").reason(),
            "pipe target \"save\" is not a filter"
        );
    }

    #[test]
    fn a_newline_never_passes() {
        assert_eq!(
            verdict("show version\nreload").reason(),
            "carries a newline"
        );
    }

    #[test]
    fn the_literals_the_spec_lists_pass() {
        assert!(verdict("execute switch-controller get-conn-status").is_ok());
        assert!(verdict("packet-tracer input inside tcp 192.0.2.2 1024 192.0.2.1 443").is_ok());
        assert!(verdict("ip -j addr").is_ok());
        assert_eq!(
            verdict("execute reboot").reason(),
            "first word is not a read verb"
        );
        assert_eq!(
            verdict("execute factoryreset").reason(),
            "first word is not a read verb"
        );
    }

    /// The fixture shared with the JavaScript and Python implementations.
    #[test]
    fn the_shared_cases_agree() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../resources/catalog/allowlist-cases.json"
        );
        let text = std::fs::read_to_string(path).expect("allowlist-cases.json beside the catalogs");
        let cases: Vec<(String, String)> = serde_json::from_str::<Vec<serde_json::Value>>(&text)
            .expect("a JSON list")
            .into_iter()
            .map(|c| {
                (
                    c["command"].as_str().unwrap().to_string(),
                    c["verdict"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        assert!(cases.len() >= 20, "the fixture has {} cases", cases.len());
        for (command, expected) in cases {
            assert_eq!(verdict(&command).reason(), expected, "for {command:?}");
        }
    }
}
