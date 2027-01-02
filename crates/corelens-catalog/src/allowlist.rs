//! The read-only allowlist, as the collector applies it to every command
//! before it is sent — catalog entries included. `scripts/allowlist.mjs`
//! implements the same rule and returns the same reason strings;
//! `resources/catalog/allowlist-cases.json` pins the two to one fixture.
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
//! `ping` and `traceroute` send packets from the device, so they pass only
//! in a bounded form ([`probe`]): one target, an address or a name, and
//! after it (or, as PAN-OS writes it, before `host <target>`) only the
//! options in [`PING_OPTIONS`] and [`TRACEROUTE_OPTIONS`], each once and
//! within [`PROBE_MAX_COUNT`], [`PROBE_MAX_WAIT_S`] and [`PROBE_MAX_SIZE`].
//! A bare `ping`, which asks its questions one by one, a protocol keyword
//! in the target's place, a range, a broadcast or multicast address, a
//! sweep, a flood, a record-route or source-route option, and any option
//! not listed are refused. The keywords are each vendor's, from its
//! command reference, and have not met hardware.
//!
//! `diagnose` is FortiOS's, and it is not only a read: `diagnose sys kill`,
//! `diagnose sys session clear`, `diagnose vpn tunnel up`, `diagnose sys ha
//! reset-uptime` and `diagnose test application` act on the device, and
//! `diagnose debug` and `diagnose sniffer` change what the console prints.
//! So a `diagnose` command is refused when a word before its first pipe, or
//! a part of a hyphenated word, is one of [`DIAGNOSE_ACTS`].

use std::sync::OnceLock;

use regex::Regex;

/// Read-only commands taken only as they stand, with nothing after them:
/// other lines that begin as they do act on the device.
const WHOLE: &[&str] = &[
    "request system software info preferred", // PAN-OS: lists releases, installs none
];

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
    "format-json",
    "utility",
    "refresh",
    "sort",
    "uniq",
    "wc",
    "nomore",
];

/// The most echo requests a ping may send, and the most probes a
/// traceroute may send to each hop.
pub const PROBE_MAX_COUNT: u32 = 5;
/// The longest a ping or traceroute may wait for each reply, in seconds.
pub const PROBE_MAX_WAIT_S: u32 = 5;
/// The largest packet a ping may send, in bytes: a jumbo frame.
pub const PROBE_MAX_SIZE: u32 = 9216;

/// A ping or a traceroute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeVerb {
    Ping,
    Traceroute,
}

impl ProbeVerb {
    pub fn word(self) -> &'static str {
        match self {
            ProbeVerb::Ping => "ping",
            ProbeVerb::Traceroute => "traceroute",
        }
    }
}

/// What an option of a ping or traceroute sets. Each may be given once,
/// under whichever keyword.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sets {
    /// How many packets, up to [`PROBE_MAX_COUNT`].
    Count,
    /// How large each is, up to [`PROBE_MAX_SIZE`].
    Size,
    /// How long each reply is waited for, up to [`PROBE_MAX_WAIT_S`].
    Wait,
    /// The VRF or routing instance, by name.
    Vrf,
    /// The source, an address or an interface.
    Source,
    /// The interface the packets leave by.
    Interface,
    /// Addresses as numbers, no names looked up. Takes no value.
    Numeric,
}

/// A ping's options, under each platform's keyword: IOS, EOS and ASA
/// `repeat`, NX-OS, IOS XR, Junos and PAN-OS `count`, AOS-CX and
/// ArubaOS-Switch `repetitions`; `size`, NX-OS `packet-size`, AOS-CX
/// `datagram-size`, ArubaOS-Switch `data-size`; `timeout`, Junos `wait`;
/// `vrf`, Junos `routing-instance`; `source`; Junos `interface`.
const PING_OPTIONS: &[(&str, Sets)] = &[
    ("repeat", Sets::Count),
    ("count", Sets::Count),
    ("repetitions", Sets::Count),
    ("size", Sets::Size),
    ("packet-size", Sets::Size),
    ("datagram-size", Sets::Size),
    ("data-size", Sets::Size),
    ("timeout", Sets::Wait),
    ("wait", Sets::Wait),
    ("vrf", Sets::Vrf),
    ("routing-instance", Sets::Vrf),
    ("source", Sets::Source),
    ("interface", Sets::Interface),
];

/// A traceroute's options: IOS, IOS XR and ASA `probe`, AOS-CX and
/// ArubaOS-Switch `probes`; `timeout`, Junos `wait`; `vrf`, Junos
/// `routing-instance`; `source`; IOS and ASA `numeric`, Junos `no-resolve`.
const TRACEROUTE_OPTIONS: &[(&str, Sets)] = &[
    ("probe", Sets::Count),
    ("probes", Sets::Count),
    ("timeout", Sets::Wait),
    ("wait", Sets::Wait),
    ("vrf", Sets::Vrf),
    ("routing-instance", Sets::Vrf),
    ("source", Sets::Source),
    ("numeric", Sets::Numeric),
    ("no-resolve", Sets::Numeric),
];

/// Words a platform reads as a keyword where a target, a VRF or a source
/// is written here: another protocol's ping, the questions of an extended
/// one, a flood, a sweep, a recorded or a source route. Never a name, as
/// no option keyword is.
const NOT_A_NAME: &[&str] = &[
    "host",
    "ip",
    "ipv4",
    "ipv6",
    "inet",
    "inet6",
    "mpls",
    "tcp",
    "udp",
    "icmp",
    "multicast",
    "broadcast",
    "ethernet",
    "atm",
    "sla",
    "clns",
    "appletalk",
    "apollo",
    "decnet",
    "ipx",
    "novell",
    "vines",
    "xns",
    "srb",
    "tag",
    "pim",
    "lsp",
    "overlay",
    "nve",
    "vxlan",
    "arp",
    "sweep",
    "rapid",
    "flood",
    "record-route",
    "loose-source",
    "strict-source",
    "strict",
    "loose",
    "bypass-routing",
    "do-not-fragment",
    "df-bit",
    "donotfrag",
    "unlimited",
    "interval",
    "ttl",
    "tos",
    "pattern",
    "data",
    "validate",
    "monitor",
    "gateway",
    "port",
    "ip-option",
    "data-fill",
    "detail",
    "verbose",
    "minttl",
    "maxttl",
    "dstport",
    "ingress",
    "egress",
];

const PROBE_TARGET: &str = "a ping or traceroute goes to one address or name";
const PROBE_NOT_ONE: &str =
    "a ping or traceroute is not sent to a broadcast, multicast or unspecified address";
const PROBE_ASCII: &str = "a ping or traceroute is written in plain ASCII";

/// A ping or traceroute in its bounded form, as [`probe`] read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probe {
    pub verb: ProbeVerb,
    /// Written after `execute`, as FortiOS writes it.
    pub execute: bool,
    /// The options first and `host <target>` last, as PAN-OS writes it.
    pub host_form: bool,
    /// The VRF named before the target (`ping vrf <name> <target>`), as
    /// IOS, IOS XR and EOS write it.
    pub vrf_first: Option<String>,
    /// An IPv4 address, a name, or a catalog's `{placeholder}`.
    pub target: String,
    /// The options after the target (before `host` in that form), in the
    /// order written: the keyword, and its value where it takes one.
    pub options: Vec<(String, Option<String>)>,
}

impl Probe {
    /// Whether the target and every value is written out, none of them a
    /// catalog's `{placeholder}` still to be filled in.
    pub fn filled(&self) -> bool {
        let open = |v: &str| v.starts_with('{');
        !open(&self.target)
            && !self.vrf_first.as_deref().is_some_and(open)
            && !self
                .options
                .iter()
                .any(|(_, v)| v.as_deref().is_some_and(open))
    }
}

fn probe_patterns() -> &'static (Regex, Regex, Regex, Regex) {
    static RE: OnceLock<(Regex, Regex, Regex, Regex)> = OnceLock::new();
    RE.get_or_init(|| {
        let re = |p: &str| Regex::new(p).expect("a fixed regex");
        (
            // A catalog's placeholder, filled in before the command is sent.
            re(r"^\{[a-z_]+\}$"),
            // Digits and dots only: an IPv4 address or nothing.
            re(r"^[0-9.]+$"),
            // A host name: labels of letters, digits, `-` and `_`, the first a letter.
            re(r"^[A-Za-z]([A-Za-z0-9_-]*[A-Za-z0-9])?(\.[A-Za-z0-9]([A-Za-z0-9_-]*[A-Za-z0-9])?)*$"),
            // A VRF's name, a source address or an interface's name.
            re(r"^[A-Za-z0-9_][A-Za-z0-9/._:-]{0,47}$"),
        )
    })
}

/// The four numbers of a dotted IPv4 address written without leading
/// zeros, or `None`.
fn ipv4_octets(word: &str) -> Option<[u32; 4]> {
    let parts: Vec<&str> = word.split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    let mut octets = [0u32; 4];
    for (i, part) in parts.iter().enumerate() {
        let plain = !part.is_empty()
            && part.len() <= 3
            && part.bytes().all(|b| b.is_ascii_digit())
            && (part.len() == 1 || !part.starts_with('0'));
        let n: u32 = if plain {
            part.parse().ok()?
        } else {
            return None;
        };
        if n > 255 {
            return None;
        }
        octets[i] = n;
    }
    Some(octets)
}

fn probe_reserved(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    NOT_A_NAME.contains(&lower.as_str())
        || PING_OPTIONS.iter().any(|(k, _)| *k == lower)
        || TRACEROUTE_OPTIONS.iter().any(|(k, _)| *k == lower)
}

fn probe_target(word: &str) -> Result<(), String> {
    let (placeholder, numeric, name, _) = probe_patterns();
    if placeholder.is_match(word) {
        return Ok(());
    }
    if numeric.is_match(word) {
        return match ipv4_octets(word) {
            None => Err(PROBE_TARGET.into()),
            Some([first, ..]) if first == 0 || first >= 224 => Err(PROBE_NOT_ONE.into()),
            Some(_) => Ok(()),
        };
    }
    if word.len() <= 253 && name.is_match(word) && !probe_reserved(word) {
        Ok(())
    } else {
        Err(PROBE_TARGET.into())
    }
}

/// A number written plainly, from 1 to `max`.
fn probe_number(word: &str, max: u32) -> bool {
    word.len() <= 5
        && word.bytes().all(|b| b.is_ascii_digit())
        && !word.starts_with('0')
        && word.parse::<u32>().is_ok_and(|n| (1..=max).contains(&n))
}

fn probe_value(word: &str) -> bool {
    let (placeholder, _, _, value) = probe_patterns();
    placeholder.is_match(word) || (value.is_match(word) && !probe_reserved(word))
}

/// One option at `words[at]` and its value: how many words it took.
fn probe_option(
    table: &[(&str, Sets)],
    words: &[&str],
    at: usize,
    seen: &mut Vec<Sets>,
    options: &mut Vec<(String, Option<String>)>,
) -> Result<usize, String> {
    let word = words[at];
    let Some((_, sets)) = table.iter().find(|(k, _)| *k == word) else {
        return Err(format!(
            "\"{word}\" is not an option of a bounded ping or traceroute"
        ));
    };
    if seen.contains(sets) {
        return Err(format!("\"{word}\" repeats an option already given"));
    }
    seen.push(*sets);
    let max = match sets {
        Sets::Numeric => {
            options.push((word.to_string(), None));
            return Ok(1);
        }
        Sets::Count => Some(PROBE_MAX_COUNT),
        Sets::Size => Some(PROBE_MAX_SIZE),
        Sets::Wait => Some(PROBE_MAX_WAIT_S),
        Sets::Vrf | Sets::Source | Sets::Interface => None,
    };
    let value = words.get(at + 1).copied().unwrap_or("");
    match max {
        Some(max) if !probe_number(value, max) => {
            return Err(format!("\"{word}\" takes a number from 1 to {max}"))
        }
        None if !probe_value(value) => return Err(format!("\"{word}\" takes one name or address")),
        _ => {}
    }
    options.push((word.to_string(), Some(value.to_string())));
    Ok(2)
}

/// `command` as a ping or traceroute in its bounded form, or why it is
/// not one; `None` when it is neither a ping nor a traceroute. Only what
/// stands before the first pipe is read.
pub fn probe(command: &str) -> Option<Result<Probe, String>> {
    let head = command.split('|').next().unwrap_or("");
    let words: Vec<&str> = head.split(' ').filter(|w| !w.is_empty()).collect();
    let (execute, rest) = match words.as_slice() {
        ["execute", rest @ ..] => (true, rest),
        rest => (false, rest),
    };
    let (verb, rest) = match rest {
        ["ping", rest @ ..] => (ProbeVerb::Ping, rest),
        ["traceroute", rest @ ..] => (ProbeVerb::Traceroute, rest),
        _ => return None,
    };
    Some(read_probe(head, verb, execute, rest))
}

fn read_probe(head: &str, verb: ProbeVerb, execute: bool, rest: &[&str]) -> Result<Probe, String> {
    // The words are split at spaces and nothing else, so nothing else may
    // stand between them.
    if !head.chars().all(|c| (' '..='~').contains(&c)) {
        return Err(PROBE_ASCII.into());
    }
    let table = match verb {
        ProbeVerb::Ping => PING_OPTIONS,
        ProbeVerb::Traceroute => TRACEROUTE_OPTIONS,
    };
    let mut read = Probe {
        verb,
        execute,
        host_form: false,
        vrf_first: None,
        target: String::new(),
        options: Vec::new(),
    };
    let mut seen: Vec<Sets> = Vec::new();
    let Some(first) = rest.first().copied() else {
        // Alone it asks for its target and its options one by one.
        return Err(PROBE_TARGET.into());
    };
    if execute {
        // FortiOS: the target and nothing else; its options are a command
        // of their own.
        probe_target(first)?;
        if let Some(extra) = rest.get(1) {
            return Err(format!(
                "\"{extra}\" is not an option of a bounded ping or traceroute"
            ));
        }
        read.target = first.to_string();
        return Ok(read);
    }
    let mut at = 0;
    if first == "vrf" {
        let name = rest.get(1).copied().unwrap_or("");
        if !probe_value(name) {
            return Err("\"vrf\" takes one name or address".into());
        }
        read.vrf_first = Some(name.to_string());
        seen.push(Sets::Vrf);
        at = 2;
    } else if first == "host" || table.iter().any(|(k, _)| *k == first) {
        read.host_form = true;
        while at < rest.len() && rest[at] != "host" {
            at += probe_option(table, rest, at, &mut seen, &mut read.options)?;
        }
        let target = rest.get(at + 1).copied().ok_or(PROBE_TARGET)?;
        probe_target(target)?;
        if let Some(extra) = rest.get(at + 2) {
            return Err(format!(
                "\"{extra}\" is not an option of a bounded ping or traceroute"
            ));
        }
        read.target = target.to_string();
        return Ok(read);
    }
    let target = rest.get(at).copied().ok_or(PROBE_TARGET)?;
    probe_target(target)?;
    read.target = target.to_string();
    at += 1;
    while at < rest.len() {
        at += probe_option(table, rest, at, &mut seen, &mut read.options)?;
    }
    Ok(read)
}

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

/// Why a line holding the help key is not taken, where it is not. A
/// network device answers `?` with its help the moment it is typed and
/// leaves the words before it on the line; what comes after is typed on
/// after them and run. `sys ki?ll 11` is checked as the word `ki?ll` and
/// run as `kill`. So `?` is taken in one place only: as the last character
/// of the line, by itself or after a space, with no filter beside it.
pub fn help_key_misplaced(command: &str) -> Option<&'static str> {
    let line = command.trim();
    let at = line.find('?')?;
    let last = at + 1 == line.len();
    let apart = at == 0 || line[..at].ends_with(' ');
    (!last || !apart || line.contains('|'))
        .then_some("carries a \"?\" that is not its last character after a space")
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
    if let Some(why) = help_key_misplaced(trimmed) {
        return Verdict::Refused(why.into());
    }
    let literal = LITERALS.iter().any(|l| trimmed.starts_with(l)) || WHOLE.contains(&trimmed);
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
    if !literal {
        if let Some(Err(why)) = probe(trimmed) {
            return Verdict::Refused(why);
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

    // The forms are built from each vendor's command reference (Cisco IOS,
    // NX-OS, IOS XR and ASA, Arista EOS, Junos, AOS-CX, ArubaOS-Switch,
    // PAN-OS, FortiOS), not from a device's own answers: no keyword here
    // has met hardware.
    #[test]
    fn a_ping_or_traceroute_passes_only_in_a_bounded_form() {
        for command in [
            "ping 192.0.2.1",
            "ping 192.0.2.1 repeat 5 size 1400 timeout 2 source Loopback0",
            "ping vrf BLUE 192.0.2.1 repeat 5",
            "ping 192.0.2.1 count 5 packet-size 1400 timeout 2 vrf management",
            "ping 192.0.2.1 count 5 wait 2 routing-instance BLUE interface ge-0/0/0.0",
            "ping 192.0.2.1 repetitions 5 datagram-size 1400 timeout 2 vrf mgmt",
            "ping 192.0.2.1 repetitions 5 data-size 1400 timeout 2 source 10",
            "ping count 5 size 1400 source 192.0.2.2 host core.example.test",
            "execute ping 192.0.2.1",
            "traceroute 192.0.2.1 numeric timeout 1 probe 3",
            "traceroute 192.0.2.1 no-resolve wait 2",
            "traceroute 192.0.2.1 probes 3 timeout 1 vrf mgmt",
            "traceroute source 192.0.2.2 host 192.0.2.1",
            "execute traceroute 192.0.2.1",
        ] {
            assert!(
                verdict(command).is_ok(),
                "{command:?}: {}",
                verdict(command).reason()
            );
        }
        for (command, why) in [
            // Asks its questions one by one.
            ("ping", PROBE_TARGET),
            ("ping ip", PROBE_TARGET),
            // A range, a sweep, a flood.
            ("ping 192.0.2.0/24", PROBE_TARGET),
            ("ping 255.255.255.255", PROBE_NOT_ONE),
            (
                "ping 192.0.2.1 sweep 100 1500 100",
                "\"sweep\" is not an option of a bounded ping or traceroute",
            ),
            (
                "ping 192.0.2.1 rapid count 5",
                "\"rapid\" is not an option of a bounded ping or traceroute",
            ),
            (
                "ping 192.0.2.1 count unlimited",
                "\"count\" takes a number from 1 to 5",
            ),
            (
                "ping 192.0.2.1 repeat 6",
                "\"repeat\" takes a number from 1 to 5",
            ),
            (
                "ping 192.0.2.1 timeout 0",
                "\"timeout\" takes a number from 1 to 5",
            ),
            (
                "ping 192.0.2.1 size 18024",
                "\"size\" takes a number from 1 to 9216",
            ),
            // A recorded or a source route.
            (
                "ping 192.0.2.1 record-route",
                "\"record-route\" is not an option of a bounded ping or traceroute",
            ),
            (
                "traceroute 192.0.2.1 gateway 192.0.2.9",
                "\"gateway\" is not an option of a bounded ping or traceroute",
            ),
            (
                "ping 192.0.2.1 repeat 5 count 5",
                "\"count\" repeats an option already given",
            ),
            (
                "execute ping 192.0.2.1 repeat 5",
                "\"repeat\" is not an option of a bounded ping or traceroute",
            ),
        ] {
            assert_eq!(verdict(command).reason(), why, "{command:?}");
        }
    }

    #[test]
    fn a_probe_is_read_into_its_target_and_its_options() {
        let read = probe("ping vrf BLUE 192.0.2.1 repeat 5 source Loopback0 | include Success")
            .expect("a ping")
            .expect("in a bounded form");
        assert_eq!(read.verb, ProbeVerb::Ping);
        assert_eq!(read.vrf_first.as_deref(), Some("BLUE"));
        assert_eq!(read.target, "192.0.2.1");
        assert_eq!(
            read.options,
            vec![
                ("repeat".to_string(), Some("5".to_string())),
                ("source".to_string(), Some("Loopback0".to_string())),
            ]
        );
        assert!(read.filled() && !read.execute && !read.host_form);
        let pan = probe("traceroute source 192.0.2.2 host 192.0.2.1")
            .unwrap()
            .unwrap();
        assert!(pan.host_form && pan.target == "192.0.2.1");
        let forti = probe("execute traceroute 192.0.2.1").unwrap().unwrap();
        assert!(forti.execute && forti.verb == ProbeVerb::Traceroute);
        // A catalog's own line, before its values are filled in.
        let open = probe("traceroute {dst} vrf {vrf} source {src}")
            .unwrap()
            .unwrap();
        assert!(!open.filled());
        assert!(probe("show ip route").is_none());
        assert!(probe("execute traceroute-options source 192.0.2.2").is_none());
    }

    // The option's own keyword is the only one that takes a value: a word
    // a platform reads as a flag is never taken as a name, so no flag can
    // ride in as a VRF's or a source's name.
    #[test]
    fn no_keyword_is_taken_as_a_target_a_vrf_or_a_source() {
        for word in NOT_A_NAME
            .iter()
            .chain(PING_OPTIONS.iter().map(|(k, _)| k))
            .chain(TRACEROUTE_OPTIONS.iter().map(|(k, _)| k))
        {
            for command in [
                format!("ping {word}"),
                format!("ping {} repeat 5", word.to_ascii_uppercase()),
                format!("ping 192.0.2.1 source {word}"),
                format!("traceroute vrf {word} 192.0.2.1"),
            ] {
                assert!(!verdict(&command).is_ok(), "{command:?}");
            }
        }
    }

    /// The fixture shared with the JavaScript implementation.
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
