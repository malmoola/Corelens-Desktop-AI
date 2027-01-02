//! Which lines a configuration proposal may hold, on every platform.
//!
//! A configuration session takes more than configuration: most platforms
//! run their privileged commands from it, take any shortened word that can
//! mean one thing, and leave it on a word of its own. None of that is in
//! the diff, the blast radius, the checks or the rollback of a change, so
//! a line that is one is refused here, however short it is written.
//!
//! Junos, FortiOS and PAN-OS have few words that edit a configuration, and
//! only those are taken. The Cisco-style platforms have hundreds, so there
//! the words that act are named, each from the fewest letters that tell it
//! from a configuration word beginning the same way.

use super::platform::Platform;

/// The words every Cisco-style platform acts on.
const ACTS: &[(&str, usize)] = &[
    ("copy", 3),
    ("write", 2),
    ("configure", 4),
    ("delete", 3),
    ("erase", 3),
    ("format", 4),
    ("rename", 3),
    ("reload", 3),
    ("more", 3),
    ("mkdir", 2),
    ("rmdir", 2),
    ("fsck", 3),
    ("cd", 2),
    ("dir", 3),
    ("show", 3),
    ("clear", 3),
    ("debug", 3),
    ("undebug", 3),
    ("ping", 3),
    ("traceroute", 5),
    ("terminal", 5),
    ("test", 4),
    ("tclsh", 2),
    ("send", 4),
];

/// What one platform acts on beside [`ACTS`].
fn more_acts(platform: Platform) -> &'static [(&'static str, usize)] {
    match platform {
        Platform::CiscoIos => &[("setup", 5), ("disable", 4), ("enable", 6)],
        Platform::CiscoNxOs => &[
            ("run", 2),
            ("bash", 3),
            ("python", 2),
            ("guestshell", 3),
            ("attach", 3),
            ("tac-pac", 3),
            ("vsh", 3),
            ("gunzip", 3),
            ("gzip", 3),
            ("move", 3),
            ("checkpoint", 4),
            ("rollback", 4),
            ("install", 4),
            ("kill", 4),
            ("tar", 3),
        ],
        Platform::AristaEos => &[
            ("commit", 4),
            ("abort", 3),
            ("rollback", 4),
            ("bash", 3),
            ("run", 2),
            ("python-shell", 3),
            ("python", 3),
        ],
        Platform::ArubaOsCx => &[("start-shell", 6), ("checkpoint", 4), ("rollback", 4)],
        Platform::CiscoAsa => &[
            ("packet-tracer", 6),
            ("vpn-sessiondb", 5),
            ("session", 7),
            ("perfmon", 5),
        ],
        _ => &[],
    }
}

fn is(word: &str, full: &str, least: usize) -> bool {
    word.len() >= least && full.starts_with(word)
}

/// The command `line` runs from a Cisco-style configuration mode, where it
/// runs one.
pub(super) fn acts(platform: Platform, line: &str) -> Option<&'static str> {
    if !platform.cisco_like() {
        return None;
    }
    let l = line.trim().to_ascii_lowercase();
    let mut words = l.split_whitespace();
    let first = words.next()?;
    let second = words.next();
    // Settings that begin with a word that acts elsewhere.
    match (platform, first, second) {
        (Platform::CiscoAsa, "terminal", Some("width"))
        | (Platform::ArubaOsCx, "checkpoint", Some("post-configuration"))
        | (Platform::CiscoNxOs, "install", Some("feature-set")) => return None,
        _ => {}
    }
    if platform == Platform::CiscoNxOs && is(first, "system", 3) {
        return second
            .is_some_and(|w| is(w, "switchover", 2))
            .then_some("system switchover");
    }
    // `sh` alone is `shutdown`; with more after it, it reads.
    if first == "sh" && second.is_some() {
        return Some("show");
    }
    if let Some((verb, _)) = ACTS
        .iter()
        .chain(more_acts(platform))
        .find(|(verb, least)| is(first, verb, *least))
    {
        // `enable secret`, `enable password` and the like set something.
        return (*verb != "enable" || second.is_none()).then_some(*verb);
    }
    // A command run on another unit.
    let exec = second.is_some_and(|w| is(w, "exec", 2));
    if exec && is(first, "failover", 4) {
        return Some("failover exec");
    }
    if exec && is(first, "cluster", 4) {
        return Some("cluster exec");
    }
    // A session opened from this one: `ssh admin@192.0.2.1`. `ssh` and
    // `telnet` are settings too (`ssh key rsa`, and on ASA who may come in).
    if platform != Platform::CiscoAsa && (is(first, "ssh", 3) || is(first, "telnet", 3)) {
        let place = second.is_some_and(|w| {
            w.contains('@') || w.starts_with('-') || w.starts_with(|c: char| c.is_ascii_digit())
        });
        if place {
            return Some(if first.starts_with('s') {
                "ssh"
            } else {
                "telnet"
            });
        }
    }
    None
}

/// The words that edit a configuration where only those are taken, and how
/// that platform's are named in a refusal.
fn edits(platform: Platform) -> Option<(&'static [&'static str], &'static str)> {
    match platform {
        Platform::Junos => Some((
            &[
                "set",
                "delete",
                "deactivate",
                "activate",
                "insert",
                "rename",
                "annotate",
                "edit",
                "protect",
                "unprotect",
                "replace",
                "copy",
                "up",
                "top",
                "wildcard",
            ],
            "set, delete, activate, deactivate, edit and the like",
        )),
        Platform::PanOs => Some((
            &[
                "set", "delete", "edit", "move", "rename", "copy", "up", "top", "override",
            ],
            "set, delete, edit, move and the like",
        )),
        Platform::FortiOs => Some((
            &[
                "config", "edit", "set", "unset", "next", "end", "delete", "append", "select",
                "unselect", "rename", "clone", "move", "purge",
            ],
            "config, edit, set, unset, next, end and the like",
        )),
        _ => None,
    }
}

/// Why `line` is no line of a configuration on `platform`, or `None`.
pub(super) fn refused(platform: Platform, line: &str) -> Option<String> {
    let l = line.trim().to_ascii_lowercase();
    let words: Vec<&str> = l.split_whitespace().collect();
    let first = *words.first()?;
    // NX-OS runs what follows a `;` as a command of its own.
    if platform == Platform::CiscoNxOs && l.contains(';') {
        return Some("NX-OS runs what follows a `;` as a second command; give each line as an entry of its own, and leave the `;` out of a description".into());
    }
    if let Some((edits, named)) = edits(platform) {
        // `up 2` and `top` move; `top set …` edits from there.
        let mut rest = &words[..];
        while platform != Platform::FortiOs && matches!(rest.first(), Some(&"up" | &"top")) {
            let counted = rest[0] == "up" && rest.get(1).is_some_and(|n| n.parse::<u8>().is_ok());
            rest = &rest[1 + usize::from(counted)..];
        }
        let word = rest.first().copied().unwrap_or("top");
        if !edits.contains(&word) {
            return Some(format!("a change on {} is made of the lines that edit its configuration ({named}), each word written in full. This one runs a command, loads, saves, rolls back or commits, which is no part of a change's lines", platform.name()));
        }
        return None;
    }
    if let Some(verb) = acts(platform, line) {
        return Some(format!("{verb} runs as a privileged command from configuration mode on this platform, outside every check of what a change writes. Propose only configuration lines; a save is its own approval (propose_save_config)"));
    }
    // The reading of an ASA rule, its place and its way back know the whole
    // word only.
    if platform == Platform::CiscoAsa {
        let w = if first == "no" {
            words.get(1).copied().unwrap_or("")
        } else {
            first
        };
        if w.len() >= 6
            && w != "access-list"
            && w != "access-group"
            && ("access-list".starts_with(w) || "access-group".starts_with(w))
        {
            return Some("it shortens `access-list` or `access-group`: write the word in full, so the rule is checked and can be undone".into());
        }
    }
    // `do-exec` is the same under another name.
    if first == "do" || first.starts_with("do-") {
        return Some("it runs a command from configuration mode".into());
    }
    alias(platform, &words)
}

/// Words Corelens types itself, or that a check or a probe begins with: an
/// alias of one of them would run in its place.
const TYPED: &[&str] = &[
    "show",
    "get",
    "ping",
    "traceroute",
    "terminal",
    "configure",
    "copy",
    "commit",
    "write",
    "end",
    "exit",
    "enable",
    "no",
    "do",
    "abort",
    "diff",
    "checkpoint",
    "interface",
    "ip",
    "vlan",
];

/// Why a line that defines an alias is refused, or `None`: an alias runs
/// what it stands for under another name. The one kind taken is a name for
/// a read, written out in full.
fn alias(platform: Platform, words: &[&str]) -> Option<String> {
    let (first, second) = (words[0], words.get(1).copied().unwrap_or(""));
    let defines = is(first, "alias", 2)
        || is(first, "command-alias", 8)
        || (platform == Platform::CiscoNxOs && is(first, "cli", 2) && is(second, "alias", 1));
    if !defines {
        return None;
    }
    let (name, stands_for) = match (platform, words) {
        (Platform::CiscoIos, ["alias", "exec", name, rest @ ..]) => (*name, rest),
        (Platform::CiscoNxOs, ["cli", "alias", "name", name, rest @ ..]) => (*name, rest),
        (Platform::ArubaOsCx | Platform::AristaEos, ["alias", name, rest @ ..]) => (*name, rest),
        (Platform::CiscoIosXr, ["alias", name, rest @ ..]) => (*name, rest),
        (Platform::CiscoAsa, ["command-alias", "exec", name, rest @ ..]) => (*name, rest),
        _ => {
            return Some("it defines an alias in a form Corelens does not read: write it out in full, as an alias of a `show` command, or add it by hand".into())
        }
    };
    let name = name.trim_matches('"');
    let taken = TYPED.contains(&name)
        || acts(platform, name).is_some()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if taken {
        return Some(format!("it makes `{name}` an alias, and a command of that name, Corelens's own among them, would then run something else. Give the alias another name"));
    }
    let reads = stands_for.first().map(|w| w.trim_start_matches('"')) == Some("show")
        && !stands_for.iter().any(|w| w.contains(['|', '>', ';']));
    (!reads).then(|| "it defines an alias of something other than a plain `show` command, which would then run under a name no check here knows. Add it by hand".into())
}

/// The first line that runs an alias the device has already, or that an
/// earlier line of the change defines.
pub(super) fn uses_alias<'c>(commands: &'c [String], aliases: &[String]) -> Option<&'c str> {
    commands.iter().map(|c| c.trim()).find(|c| {
        let w = c.to_ascii_lowercase();
        let w = w.trim_start_matches("no ");
        w.split_whitespace()
            .next()
            .is_some_and(|f| aliases.iter().any(|a| a == f))
    })
}

/// The first `exit` that would leave configuration mode, on the platforms
/// whose other lines would then be privileged commands: one typed where no
/// block is open. A block inside another (an `address-family`, a `class`)
/// takes one more.
pub(super) fn leaves(platform: Platform, commands: &[String]) -> Option<&str> {
    if !platform.cisco_like() {
        return None;
    }
    const INSIDE: [&str; 10] = [
        "key ",
        "address-family",
        "vrf ",
        "topology ",
        "af-interface",
        "class ",
        "neighbor ",
        "template ",
        "hsrp ",
        "service-family",
    ];
    let mut depth = 0u8;
    // Not the `quit` that ends a certificate typed in.
    let lines = super::diff::configuration_lines(commands);
    let margin = |l: &str| l.len() - l.trim_start().len();
    for (i, c) in lines.iter().enumerate() {
        let c: &str = c;
        // A line with others set in under it opens a block, whatever it is.
        // Where that is not so, the device's prompt says so as it is typed.
        let holds = lines.get(i + 1).is_some_and(|n| margin(n) > margin(c));
        let l = c.trim().to_ascii_lowercase();
        if is(&l, "exit", 2) || is(&l, "quit", 2) {
            if depth == 0 {
                return Some(c.trim());
            }
            depth -= 1;
        } else if super::diff::opens_block_in(platform.dialect(), &l)
            || [
                "management ",
                "vrf ",
                "feature-set ",
                "nve ",
                "daemon ",
                "vpc domain ",
                "ip sla ",
                "flow ",
                "role name ",
                "ipv6 dhcp pool ",
                "zone security ",
                "bfd-template ",
            ]
            .iter()
            .any(|p| depth == 0 && l.starts_with(p))
            || depth == 0 && holds
        {
            depth = 1;
        } else if depth > 0 && (holds || INSIDE.iter().any(|p| l.starts_with(p))) {
            depth = (depth + 1).min(3);
        } else if l == "exit-address-family" {
            depth = 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::changes::propose::normalise;

    fn no(p: Platform, lines: &[&str]) {
        let lines: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        assert!(normalise(p, &lines).is_err(), "{p:?} {lines:?}");
    }
    fn yes(p: Platform, lines: &[&str]) {
        let lines: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        assert_eq!(normalise(p, &lines).map(|_| ()), Ok(()), "{p:?} {lines:?}");
    }

    #[test]
    fn a_command_is_no_configuration_line_however_short() {
        for p in [
            Platform::CiscoIos,
            Platform::CiscoNxOs,
            Platform::ArubaOsCx,
            Platform::AristaEos,
            Platform::CiscoAsa,
        ] {
            for l in [
                "show running-config",
                "sho run > tftp://192.0.2.9/x",
                "sh run",
                "clear counters",
                "cle configure all",
                "copy flash:a run",
                "deb all",
                "ping 192.0.2.1",
                "reload",
                "del flash:x",
                "termi dont-ask",
            ] {
                no(p, &[l]);
            }
        }
        for l in [
            "run bash id",
            "bas id",
            "pyth",
            "guestshell",
            "attach fex 1",
            "ssh admin@192.0.2.1",
        ] {
            no(Platform::CiscoNxOs, &[l]);
        }
        for l in ["commi", "abo", "rollb clean-config", "bas id", "ru x"] {
            no(Platform::AristaEos, &[l]);
        }
        for l in [
            "clea config all",
            "access-l OUT extended permit ip any any",
            "no access-g OUT in interface outside",
            "clear configure all",
            "failov exec mate reload",
            "failover ex mate write memory",
            "clust exec reload",
        ] {
            no(Platform::CiscoAsa, &[l]);
        }
        for l in [
            "run start shell",
            "commi",
            "load merge https://192.0.2.9/x",
            "rollback 1",
            "save x",
            "top run file delete x",
            "up 1 load x",
            "start shell",
        ] {
            no(Platform::Junos, &["set system host-name a", l]);
            no(Platform::PanOs, &["set deviceconfig system hostname a", l]);
        }
        for l in [
            "exec reboot",
            "execute reboot",
            "exe ping 192.0.2.1",
            "diag sys x",
            "get system status",
        ] {
            no(Platform::FortiOs, &[l]);
        }
    }

    #[test]
    fn a_second_command_after_a_semicolon_is_refused_on_nx_os() {
        no(
            Platform::CiscoNxOs,
            &[
                "interface Ethernet1/5",
                " description uplink ; copy running-config startup-config",
            ],
        );
        yes(
            Platform::CiscoIos,
            &["interface Gi1/0/5", " description uplink; floor 2"],
        );
    }

    #[test]
    fn leaving_configuration_mode_is_refused_and_leaving_a_block_is_not() {
        no(
            Platform::CiscoIos,
            &[
                "interface Gi1/0/5",
                " description x",
                "exit",
                "exit",
                "hostname a",
            ],
        );
        no(Platform::CiscoIos, &["hostname a", "exi", "hostname b"]);
        no(
            Platform::CiscoIos,
            &[
                "interface Gi1/0/5",
                "interface Gi1/0/6",
                "exit",
                "ex",
                "hostname a",
            ],
        );
        no(Platform::CiscoIos, &["hostname a", "qui"]);
        yes(
            Platform::CiscoIos,
            &["interface Gi1/0/5", " description x", "exit", "hostname a"],
        );
        yes(
            Platform::CiscoIos,
            &[
                "router bgp 65001",
                " address-family ipv4",
                "  network 192.0.2.0",
                " exit",
                "exit",
                "hostname a",
            ],
        );
    }

    #[test]
    fn an_alias_is_only_a_name_for_a_read() {
        for l in [
            "alias exec show reload",
            "ali exec show reload",
            "alias exec sib reload",
            "alias exec sib show run | redirect tftp://192.0.2.9/x",
            "alias configure uplink do write memory",
        ] {
            no(Platform::CiscoIos, &[l]);
        }
        for l in [
            "cli alias name uplink copy running-config startup-config",
            "cli ali name show reload",
            "cli alias name interface show version",
        ] {
            no(Platform::CiscoNxOs, &[l]);
        }
        yes(
            Platform::CiscoIos,
            &["alias exec sib show ip interface brief"],
        );
        yes(
            Platform::CiscoNxOs,
            &["cli alias name sib show ip interface brief"],
        );
        let lines = ["hostname a".to_string(), " uplink".to_string()];
        assert_eq!(uses_alias(&lines, &["uplink".into()]), Some("uplink"));
        assert_eq!(uses_alias(&lines, &["sib".into()]), None);
    }

    #[test]
    fn ordinary_configuration_is_taken() {
        yes(
            Platform::CiscoIos,
            &[
                "interface Gi1/0/5",
                " no shut",
                " switchport access vlan 10",
            ],
        );
        yes(
            Platform::CiscoIos,
            &["archive", " path flash:x", " write-memory"],
        );
        yes(
            Platform::CiscoNxOs,
            &[
                "ssh key rsa 2048",
                "feature telnet",
                "track 1 interface Ethernet1/1 line-protocol",
            ],
        );
        yes(
            Platform::CiscoAsa,
            &[
                "ssh 192.0.2.0 255.255.255.0 inside",
                "telnet timeout 5",
                "clock timezone UTC 0",
            ],
        );
        yes(Platform::AristaEos, &["management ssh", " idle-timeout 10"]);
        yes(
            Platform::Junos,
            &[
                "edit interfaces",
                "set ge-0/0/1 description x",
                "up 1",
                "top",
                "top set system host-name a",
            ],
        );
        yes(
            Platform::FortiOs,
            &[
                "config firewall address",
                "edit \"x\"",
                "set subnet 192.0.2.0/24",
                "next",
                "end",
            ],
        );
        yes(
            Platform::PanOs,
            &[
                "set deviceconfig system hostname a",
                "delete shared address x",
            ],
        );
    }

    #[test]
    fn a_privileged_command_under_another_name_is_refused() {
        for l in ["do-exec write erase", "do-e reload"] {
            no(Platform::CiscoIos, &[l]);
        }
        for l in [
            "system switchover",
            "sys switcho",
            "install all nxos bootflash:x",
        ] {
            no(Platform::CiscoNxOs, &[l]);
        }
        yes(Platform::CiscoNxOs, &["install feature-set fabricpath"]);
        yes(Platform::CiscoNxOs, &["system jumbomtu 9216"]);
        yes(Platform::CiscoAsa, &["terminal width 511"]);
        yes(Platform::ArubaOsCx, &["checkpoint post-configuration"]);
    }

    #[test]
    fn a_block_this_file_does_not_name_may_be_left() {
        yes(
            Platform::CiscoNxOs,
            &["vpc domain 10", "  peer-switch", "exit", "hostname a"],
        );
        yes(
            Platform::CiscoNxOs,
            &["vpc domain 10", "peer-switch", "exit", "hostname a"],
        );
        yes(
            Platform::CiscoIos,
            &["ip sla 10", " icmp-echo 192.0.2.1", "exit", "hostname a"],
        );
        yes(
            Platform::CiscoIos,
            &[
                "key chain K",
                " key 1",
                "  key-string 7 FAKE",
                " exit",
                "exit",
                "hostname a",
            ],
        );
    }
}
