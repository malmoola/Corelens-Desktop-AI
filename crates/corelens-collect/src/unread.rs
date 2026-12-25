//! Replies a device gave and nothing was read from.
//!
//! A command that was answered and gave no row is, most often, a table with
//! nothing in it: a switch with no port-channel, a router with no static
//! route. Sometimes it is a reply nobody here can read, and the two looked
//! alike: a device whose routing table had no reader was `Collected, 15 of
//! 15`, and what was concluded from its missing routes said it had not been
//! reached. A reply that was not read is said to be, with its command.
//!
//! What counts is held to what can be told from the reply itself:
//!
//! - one its reader or template stopped on (`parse_error`);
//! - one no reader or template exists for, where the device's other replies
//!   gave no row of a table it would feed;
//! - one that gave no row though it holds an address or a port.
//!
//! An empty table's headings and legends hold no address and no port, so a
//! reply without either is taken for one.
//!
//! A reply that says there is nothing (`% CDP is not enabled`, `Number of
//! lags: 0`) is none of them. Nor is one a reader looks through for
//! something it need not hold: a configuration with no access list bound
//! in it names addresses all the same ([`PICKS_FROM_MORE`]).

use std::collections::BTreeSet;

use corelens_catalog::Step;

use crate::run::StepResult;
use crate::tables::{rows_for_step, rows_of};

/// What a step's `error` says where its reply was answered and not read.
/// The status stays the session's own (`ok`: the device answered).
pub const NOT_READ: &str = "nothing could be read from this reply";

/// The readers that look through a reply of other things for the few it may
/// hold: lines of a configuration, or one fact of each interface listed.
/// No row from one of these says that there is none, whatever addresses
/// and ports the rest of the reply names.
const PICKS_FROM_MORE: &[&str] = &[
    // Access lists applied to an interface, a terminal line or NTP.
    "config_acl_bindings",
    "ios_ipv6_interface_acls",
    "junos_filter_bindings",
    "asa_access_group",
    // Servers, filters and address books in a configuration.
    "config_aaa_servers",
    "junos_aaa_servers",
    "junos_firewall",
    "junos_fbf",
    "junos_address_book",
    "fortios_cli",
    "panos_objects",
    // The VRF an interface is set in, the name a port was given, the
    // interfaces that are bonds.
    "fortios_interface_vrfs",
    "aoss_port_names",
    "nvue_bonds",
    // The gateway of a switch that does not route: a router answers with
    // its default route.
    "ios_default_gateway",
];

/// Whether a stored step is a reply that was not read.
pub fn is_unread(status: &str, error: Option<&str>) -> bool {
    status == "parse_error" || (status == "ok" && error == Some(NOT_READ))
}

/// Says on each answered step whose reply was not read that it was not.
/// Called once a device's steps are all in: whether a reply with no reader
/// matters depends on what the others gave.
pub fn mark(results: &mut [StepResult]) {
    let filled: BTreeSet<String> = results
        .iter()
        .filter(|r| r.outcome.status == "ok")
        .flat_map(|r| rows_for_step(&r.step, &rows_of(&r.step.parser, &r.outcome)))
        .map(|n| n.table)
        .collect();
    for r in results
        .iter_mut()
        .filter(|r| r.outcome.status == "ok" && r.outcome.error.is_none())
    {
        if not_read(&r.step, r.outcome.rows.len(), &r.outcome.raw, &filled) {
            r.outcome.error = Some(NOT_READ.into());
        }
    }
}

/// The commands whose replies were not read, as they were sent, each once
/// and in the order they were asked.
pub fn commands(results: &[StepResult]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for r in results {
        if is_unread(&r.outcome.status, r.outcome.error.as_deref()) && !out.contains(&r.step.cmd) {
            out.push(r.step.cmd.clone());
        }
    }
    out
}

/// The tables a run is asked for on any network device: what is concluded
/// of it lacks something without one. Any other is of a feature a device may
/// simply not have.
const OF_ANY_DEVICE: &[&str] = &[
    "device",
    "interface",
    "ip_address",
    "neighbor",
    "mac_table",
    "arp",
    "vlan",
    "trunk",
    "stp",
    "route",
    "fib",
    "raw_config",
];

/// The tables nothing was read into because the device refused every
/// command for them (an account that may not run them, or a system that has
/// none of them), in the order they were asked for. Nothing where all that
/// is missing is of features the device may not have.
pub fn refused_tables(results: &[StepResult]) -> Vec<String> {
    let answered: BTreeSet<&String> = results
        .iter()
        .filter(|r| r.outcome.status == "ok")
        .flat_map(|r| &r.step.feeds)
        .collect();
    let mut out: Vec<String> = Vec::new();
    for r in results.iter().filter(|r| r.outcome.status == "unsupported") {
        for t in &r.step.feeds {
            if !answered.contains(t) && !out.contains(t) {
                out.push(t.clone());
            }
        }
    }
    if out.iter().any(|t| OF_ANY_DEVICE.contains(&t.as_str())) {
        out
    } else {
        Vec::new()
    }
}

fn not_read(step: &Step, rows: usize, raw: &str, filled: &BTreeSet<String>) -> bool {
    let feeds_a_table = |t: &String| t != "raw_config" && t != "path_probe";
    if rows > 0 || says_there_is_none(raw) {
        return false;
    }
    match step.parser.as_str() {
        // Nobody reads it: it is missed where the device's other replies
        // do not hold what it would.
        "none" => step.feeds.iter().any(|t| {
            feeds_a_table(t)
                && !filled.contains(t)
                // What a device says of itself need name no address.
                && (t == "device" || names_something(raw))
        }),
        parser if parser.starts_with("textfsm:") || parser.starts_with("reader:") => {
            let reader = parser.strip_prefix("reader:").unwrap_or("");
            // What a device prints as JSON is decoded: a list in it that
            // is empty is an empty list.
            let decoded = || serde_json::from_str::<serde_json::Value>(raw.trim()).is_ok();
            step.feeds.iter().any(feeds_a_table)
                && !PICKS_FROM_MORE.contains(&reader)
                && names_something(raw)
                && !decoded()
        }
        // A structured reply was decoded: what it holds is known.
        _ => false,
    }
}

/// Whether a reply says that there is nothing to list: it is empty, a
/// message the device leads with `%`, one or two lines that say `no` or
/// `not`, or a table that counts its entries and counts none.
fn says_there_is_none(raw: &str) -> bool {
    let lines: Vec<&str> = raw
        .lines()
        .map(str::trim)
        // A caret under the word a message is about, and the time IOS XR
        // prints before every reply.
        .filter(|l| !l.is_empty() && *l != "^" && !is_a_time(l))
        .collect();
    if lines.is_empty() {
        return true;
    }
    let denies = |l: &str| {
        let l = l.to_ascii_lowercase();
        l.starts_with('%')
            || l.split(|c: char| !c.is_ascii_alphabetic())
                .any(|w| matches!(w, "no" | "not" | "none" | "disabled" | "empty"))
    };
    if lines.len() <= 2 && lines.iter().all(|l| denies(l)) {
        return true;
    }
    // A switch that does not route answers a question about its routes with
    // the gateway it is set with, over the redirects it has heard.
    if lines[0]
        .to_ascii_lowercase()
        .starts_with("default gateway is ")
    {
        return true;
    }
    lines.iter().any(|l| counts_none(l))
}

/// `Number of aggregators:           0`, `Total number of entries 0`,
/// `total MAC entries in table : 0`, `Number of Routes......... 0`.
fn counts_none(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    let counted = lower.starts_with("total") || lower.contains("number of");
    counted
        && lower
            .rsplit([' ', ':', '.', '='])
            .next()
            .is_some_and(|last| last == "0")
}

/// `Thu Dec  4 10:15:22.481 UTC`.
fn is_a_time(line: &str) -> bool {
    const DAYS: [&str; 7] = ["Mon ", "Tue ", "Wed ", "Thu ", "Fri ", "Sat ", "Sun "];
    DAYS.iter().any(|d| line.starts_with(d)) && line.matches(':').count() == 2
}

/// Whether a reply names an address, a MAC address or a port: what a row
/// of any table it could have been has in it, and headings do not. The
/// device's own router ID, which heads its routing neighbours whether it
/// has any or not (`OSPF Process 1 with Router ID 192.0.2.1`), is neither.
fn names_something(raw: &str) -> bool {
    raw.lines()
        // Printed over a routing table, whatever is in it.
        .filter(|l| !l.trim_start().starts_with("Gateway of last resort"))
        .flat_map(|l| {
            let words: Vec<&str> = l.split_whitespace().collect();
            let own = own_router_id(&words);
            words
                .into_iter()
                .enumerate()
                .filter(move |(i, _)| Some(*i) != own)
                .map(|(_, w)| w)
        })
        .any(|word| {
            let word = word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != ':');
            let ip = word.split('/').next().unwrap_or(word);
            let is_address = ip.contains(['.', ':'])
                && ip
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|a| !a.is_unspecified() && !a.is_loopback());
            is_address || corelens_discover::arp::normalise_mac(word).is_some() || is_a_port(word)
        })
}

/// Which word of a heading is the device's own router ID: `with Router ID
/// 192.0.2.1`, `OSPF Router with ID (192.0.2.1)`, `BGP router identifier
/// 192.0.2.1, local AS number 64500`, `BGP local router ID : 192.0.2.1`. A
/// line that opens with the words is a neighbour's (`Router ID: 192.0.2.2
/// Address: 192.0.2.6`).
fn own_router_id(words: &[&str]) -> Option<usize> {
    let bare = |w: &str| {
        w.trim_matches(|c: char| !c.is_ascii_alphanumeric())
            .to_ascii_lowercase()
    };
    let router = words.iter().position(|w| bare(w) == "router")?;
    let id = router
        + words[router..]
            .iter()
            .take(3)
            .position(|w| matches!(bare(w).as_str(), "id" | "identifier"))?;
    let at = id + 1 + words[id + 1..].iter().position(|w| !bare(w).is_empty())?;
    let heads = router > 0 || bare(words[id]) == "identifier";
    (heads && at <= id + 2).then_some(at)
}

/// `1/1/2`, `Gi1/0/1`, `ge-0/0/1`: letters and two numbers or more with
/// slashes between, or three numbers alone that are no speeds
/// (`10/100/1000`).
fn is_a_port(word: &str) -> bool {
    let numbers = word.trim_start_matches(|c: char| c.is_ascii_alphabetic() || c == '-');
    let parts: Vec<&str> = numbers.split('/').collect();
    let all = parts
        .iter()
        .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    let lettered = numbers.len() < word.len();
    all && ((lettered && parts.len() >= 2)
        || (parts.len() >= 3 && !matches!(parts[0], "10" | "100")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::CommandOutcome;
    use serde_json::json;

    fn answered(cmd: &str, parser: &str, feeds: &[&str], raw: &str, rows: usize) -> StepResult {
        StepResult {
            step: Step {
                id: cmd.replace(' ', "_"),
                cmd: cmd.into(),
                gate: "always".into(),
                because: Vec::new(),
                parser: parser.into(),
                feeds: feeds.iter().map(|f| f.to_string()).collect(),
                weight: corelens_catalog::Weight::Light,
                timeout: 30,
                verified: corelens_catalog::Verified::Docs,
                context: None,
                scope: None,
            },
            outcome: CommandOutcome {
                status: "ok".into(),
                rows: (0..rows)
                    .map(|i| json!({"prefix": format!("192.0.2.{i}/32"), "protocol": "static"}))
                    .collect(),
                raw: raw.into(),
                ..Default::default()
            },
        }
    }

    fn unread(mut results: Vec<StepResult>) -> Vec<String> {
        mark(&mut results);
        commands(&results)
    }

    /// A device that refuses a command answered it, and what the command was
    /// for is missing all the same: the tables every command for which was
    /// refused. A table another command filled is not, and neither is
    /// anything said where only a feature the device may lack was refused.
    #[test]
    fn the_tables_a_device_refused_every_command_for() {
        let refused = |cmd: &str, feeds: &[&str]| {
            let mut r = answered(cmd, "none", feeds, "", 0);
            r.outcome.status = "unsupported".into();
            r
        };
        let results = vec![
            refused("show ip arp", &["arp"]),
            refused("show vlan brief", &["vlan"]),
            refused("show interfaces switchport", &["interface", "vlan"]),
            answered("show interfaces", "none", &["interface"], "", 1),
            refused("show authentication sessions", &["port_auth"]),
        ];
        assert_eq!(refused_tables(&results), vec!["arp", "vlan", "port_auth"]);
        assert!(refused_tables(&results[3..]).is_empty());
    }

    #[test]
    fn a_reply_nobody_reads_is_said_where_nothing_else_gave_its_table() {
        let routes = "Destination   Gateway\n198.51.100.0/24   192.0.2.1\n";
        assert_eq!(
            unread(vec![answered(
                "show made up routes",
                "none",
                &["route"],
                routes,
                0
            )]),
            ["show made up routes"]
        );
        // Another command gave the routes: nothing is missing.
        assert!(unread(vec![
            answered("show made up routes", "none", &["route"], routes, 0),
            answered("show other routes", "reader:x", &["route"], routes, 2),
        ])
        .is_empty());
        // A configuration is kept as it is, and is not a reply unread.
        assert!(unread(vec![answered(
            "show config",
            "raw",
            &["raw_config"],
            routes,
            0
        )])
        .is_empty());
    }

    #[test]
    fn a_reader_that_found_nothing_is_said_only_where_the_reply_names_something() {
        let table = |raw: &str| {
            !unread(vec![answered(
                "show made up",
                "textfsm:x",
                &["neighbor"],
                raw,
                0,
            )])
            .is_empty()
        };
        assert!(table(
            "Local port: 1/2/1\n  Neighbor: core, TTL 104 seconds\n"
        ));
        assert!(table("Peer 192.0.2.7 is up\n"));
        for nothing in [
            "",
            "% CDP is not enabled\n",
            "Thu Dec  4 10:15:22.481 UTC\n\nNo bundles configured\n",
            "Total number of LAGs:          0\nLACP System Priority / ID:     1 / 0200.5e00.0400\n",
            "Group  Port-channel  Protocol    Ports\n------+-------------+-----------+----\n",
            "Codes: L - local, C - connected, S - static\n       E1 - OSPF external type 1\nGateway of last resort is 192.0.2.1 to network 0.0.0.0\n",
            "Port speed 10/100/1000\n",
        ] {
            assert!(!table(nothing), "{nothing:?}");
        }
    }

    #[test]
    fn a_reply_its_reader_stopped_on_is_not_read() {
        let mut stopped = answered("show version", "textfsm:x", &["device"], "Model 9\n", 0);
        stopped.outcome.status = "parse_error".into();
        stopped.outcome.error = Some("State Error".into());
        assert_eq!(unread(vec![stopped]), ["show version"]);
        assert!(!is_unread("unsupported", Some("rejected by device")));
        assert!(!is_unread("ok", None));
    }

    /// A device's answer to a catalog command, read as a run reads it.
    fn asked(os: &str, cmd: &str, raw: &str) -> StepResult {
        let dir =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog");
        let catalogs = corelens_catalog::load_dir(&dir).unwrap();
        let catalog = catalogs.iter().find(|c| c.os == os).unwrap();
        // One command may be asked for two things, each with its reader.
        let step = catalog
            .commands
            .iter()
            .filter(|c| c.cmd.starts_with(cmd))
            .map(crate::reply::step_of)
            .find(|s| {
                s.parser
                    .strip_prefix("reader:")
                    .is_some_and(|r| crate::readers::read(r, raw).unwrap().is_empty())
            })
            .unwrap_or_else(|| panic!("{os} has no reader that finds nothing in `{cmd}`"));
        StepResult {
            step,
            outcome: CommandOutcome {
                status: "ok".into(),
                raw: raw.into(),
                ..Default::default()
            },
        }
    }

    /// Replies that name addresses and ports and hold none of what their
    /// command is asked for: a device with no access list bound, no OSPF
    /// neighbour, no bond, no named port. Each was said not to be read.
    #[test]
    fn a_reply_with_none_of_what_was_looked_for_is_read() {
        let eos = "interface Ethernet1\n   no switchport\n   ip address 192.0.2.1/31\n!\nmanagement ssh\n   idle-timeout 15\nntp server 192.0.2.9\n";
        let ios6 = "GigabitEthernet0/0 is up, line protocol is up\n  IPv6 is enabled, link-local address is FE80::1\n  Global unicast address(es):\n    2001:DB8:1::1, subnet is 2001:DB8:1::/64\n";
        let ospf = "\n\t OSPF Process 1 with Router ID 192.0.2.1\n\t\t Neighbors\n";
        for (os, cmd, raw) in [
            (
                "cisco_nxos",
                "show running-config ntp",
                "!Command: show running-config ntp\n\nversion 10.3(4a)\nntp server 192.0.2.9 use-vrf management\n",
            ),
            (
                "arista_eos",
                "show running-config | section ^interface",
                eos,
            ),
            ("cisco_ios", "show ipv6 interface", ios6),
            ("huawei_vrp", "display ospf peer", ospf),
            ("hpe_comware", "display ospf peer", ospf),
            (
                "cumulus_nvue",
                "nv show interface -o json",
                "{\"swp1\": {\"type\": \"swp\", \"ip\": {\"address\": {\"192.0.2.1/31\": {}}}}}",
            ),
            (
                "aoss",
                "show name",
                " Port Names\n\n  Port    Type       Name\n  ------- ---------- ----\n  A1/1/1  100/1000T\n",
            ),
        ] {
            let mut results = vec![asked(os, cmd, raw)];
            mark(&mut results);
            assert!(commands(&results).is_empty(), "{os} `{cmd}`");
        }
    }

    #[test]
    fn a_heading_s_own_router_id_is_no_neighbour() {
        let table = |raw: &str| {
            !unread(vec![answered(
                "show made up neighbours",
                "textfsm:x",
                &["routing_neighbor"],
                raw,
                0,
            )])
            .is_empty()
        };
        for heading in [
            "OSPF Process 1 with Router ID 192.0.2.1\n Neighbors\n State\n",
            "OSPF Router with ID (192.0.2.1) (Process ID 1)\n a\n b\n",
            "BGP router identifier 192.0.2.1, local AS number 64500\n a\n b\n",
            "BGP local router ID : 192.0.2.1\n Local AS number : 64500\n b\n",
        ] {
            assert!(!table(heading), "{heading:?}");
        }
        for neighbour in [
            "Router ID: 192.0.2.2   Address: 192.0.2.6\n a\n b\n",
            "BGP router identifier 192.0.2.1, local AS number 64500\n a\n192.0.2.7 4 64501\n",
        ] {
            assert!(table(neighbour), "{neighbour:?}");
        }
        // A switch that does not route says so where its routes are asked.
        assert!(!table(
            "Default gateway is 192.0.2.1\n\nHost               Gateway           Last Use    Total Uses  Interface\n198.51.100.7       192.0.2.2         0:00:12     4           Vlan99\n"
        ));
    }
}
