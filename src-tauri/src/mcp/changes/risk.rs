//! How dangerous a proposed change is, said in plain words.
//!
//! Every proposal gets a class — low, medium or high — and a list of
//! **hard blocks**: lines that can take the device or the way to it away
//! (a reload, an erase, the management interface, the default route, the
//! logins), which no approval passes until the engineer has also typed the
//! device's name under a sentence saying what could happen. The rules are
//! deliberately broad: a line is held back for a second look when it
//! *could* be one of these, and the cost of that is one more typed word.
//!
//! The management path is worked out from the device's own running
//! configuration: the interface that carries the address Corelens reached
//! it on, that interface's VLAN, the access lists the VTY lines are
//! guarded by.

use corelens_diagnose::report::counted;
use serde::{Deserialize, Serialize};

use super::diff;
use super::platform::Platform;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Class {
    Low,
    Medium,
    High,
}

/// A line that can cut the device off or restart it. Its device is High
/// risk, and like every High device needs its name typed to be approved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HardBlock {
    pub command: String,
    /// What could happen, in a sentence.
    pub risk: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Assessment {
    pub class: Class,
    pub hard_blocks: Vec<HardBlock>,
    /// One sentence a person reads first.
    pub summary: String,
}

/// What is known about the way in to the device.
#[derive(Debug, Clone, Default)]
pub struct ManagementPath {
    /// The address Corelens reached it on.
    pub address: String,
    /// The interfaces (canonical names) whose configuration holds it.
    pub interfaces: Vec<String>,
    /// That interface's VLAN when it is an SVI (`Vlan10` → `10`).
    pub vlans: Vec<String>,
    /// Access lists named by `access-class` under the VTY lines.
    pub vty_acls: Vec<String>,
}

/// The management path, read from a Cisco-style running configuration.
pub fn management_path(running: &str, address: &str) -> ManagementPath {
    let tree = diff::parse(running);
    let mut path = ManagementPath {
        address: address.to_string(),
        ..Default::default()
    };
    for node in &tree.lines {
        let lower = node.text.to_ascii_lowercase();
        if lower.starts_with("interface ")
            && !address.is_empty()
            && node
                .children
                .iter()
                .any(|c| names_address(&c.text, address))
        {
            let name = node.text["interface ".len()..].trim().to_string();
            if let Some(v) = name
                .strip_prefix("Vlan")
                .or_else(|| name.strip_prefix("vlan"))
            {
                path.vlans.push(v.trim().to_string());
            }
            path.interfaces.push(name);
        }
        if lower.starts_with("line vty") {
            for c in &node.children {
                let w: Vec<&str> = c.text.split_whitespace().collect();
                // `access-class NAME in`, and `ipv6 access-class NAME in`.
                if let ["access-class", acl, ..] | ["ip" | "ipv6", "access-class", acl, ..] =
                    w.as_slice()
                {
                    path.vty_acls.push(acl.to_string());
                }
            }
        }
    }
    path
}

/// Whether a line names `address`: as a word of its own, or with its
/// prefix length (`192.0.2.10/24`), as NX-OS and EOS write it.
fn names_address(line: &str, address: &str) -> bool {
    // One address has several spellings in IPv6 (`2001:DB8::1`).
    let ip = address.parse::<std::net::IpAddr>().ok();
    let same = |w: &str| {
        w == address || ip.is_some_and(|ip| w.parse::<std::net::IpAddr>().is_ok_and(|w| w == ip))
    };
    line.split_whitespace().any(|w| {
        same(w)
            || w.split_once('/').is_some_and(|(a, len)| {
                same(a) && !len.is_empty() && len.chars().all(|c| c.is_ascii_digit())
            })
    })
}

fn words(line: &str) -> Vec<String> {
    line.split_whitespace()
        .map(|w| w.to_ascii_lowercase())
        .collect()
}

/// The keywords the rules below look for, each with the words that lead to
/// it. A device takes any shortening of a keyword that can mean one thing
/// (`usern`, `lin vty`, `sw tr all vl rem`), so a line is completed against
/// these before it is judged. Where a shortening could be two of them the
/// first is taken: both are words a rule holds back or weighs, and reading
/// too much into a line asks for a name it did not need, which is the side
/// to err on.
const KEYWORDS: &[&str] = &[
    "event manager applet",
    "kron occurrence",
    "kron policy-list",
    "scheduler job",
    "scheduler schedule",
    "event-handler",
    "daemon",
    "ipv4 address",
    "interface range",
    "line vty",
    "line console",
    "line aux",
    "ip default-gateway",
    "ip route vrf",
    "ip ssh",
    "ip http access-class",
    "ip access-list standard",
    "ip access-list extended",
    // After the lists: `ip access st NAME` is one, and the first is taken.
    "ip access-group",
    "ip address",
    "ip tacacs",
    "ip radius",
    "ip nat",
    "ipv6 route",
    "ipv6 access-list",
    "username",
    "enable secret",
    "enable password",
    "aaa",
    "tacacs-server",
    "tacacs",
    "radius-server",
    "radius",
    "crypto key",
    "crypto pki",
    "reload",
    "reboot",
    "erase",
    "format",
    "delete",
    "debug",
    "boot",
    "vlan",
    "access-class",
    "access-list",
    "transport input",
    "management-access",
    "shutdown",
    "switchport trunk allowed vlan remove",
    "switchport trunk allowed vlan add",
    "switchport trunk allowed vlan except",
    "switchport trunk allowed vlan none",
    "switchport trunk allowed vlan all",
    "switchport mode",
    "spanning-tree",
    "channel-group",
    "router",
    "service-policy",
    "policy-map",
];

/// A Cisco-style line as the device reads it: lower case, one space between
/// words, a leading `no` or `default` kept, shortened keywords completed and
/// an interface named the way the configuration prints it
/// (`no int vl 10` is `no interface vlan10`).
///
/// For judging only. What is sent to the device, and what is shown to be
/// approved, is the line as it was proposed.
fn as_read(line: &str) -> String {
    let typed = words(line);
    let mut out: Vec<String> = Vec::new();
    let mut at = 0;
    while let Some(w) = typed.get(at) {
        if w == "no" {
            out.push("no".into());
        } else if w.len() >= 3 && "default".starts_with(w.as_str()) && typed.len() > at + 1 {
            out.push("default".into());
        } else {
            break;
        }
        at += 1;
    }
    let lead = out.len();

    // An interface, however it is named.
    if typed
        .get(at)
        .is_some_and(|w| w.len() >= 2 && "interface".starts_with(w.as_str()))
        && typed.len() > at + 1
    {
        let rest = &typed[at + 1..];
        out.push("interface".into());
        if rest[0].len() >= 2 && "range".starts_with(rest[0].as_str())
            || rest.iter().any(|w| w.contains(','))
            || rest.len() > 2
        {
            // Several: kept as a list, read by `interface_names`.
            out.push("range".into());
            let from = usize::from("range".starts_with(rest[0].as_str()) && rest[0].len() >= 2);
            out.push(rest[from..].concat());
        } else {
            // `vlan 10` and `Vlan10` are one interface.
            let name = if rest.len() > 1 && !rest[0].contains(|c: char| c.is_ascii_digit()) {
                rest[..2].concat()
            } else {
                rest[0].clone()
            };
            out.push(diff::full_interface(&name).to_ascii_lowercase());
        }
        return out.join(" ");
    }

    let mut done = false;
    for w in &typed[at..] {
        if done {
            out.push(w.clone());
            continue;
        }
        let depth = out.len() - lead;
        // The next word of every keyword that agrees with what was read.
        let next: Vec<&str> = KEYWORDS
            .iter()
            .filter_map(|k| {
                let k: Vec<&str> = k.split(' ').collect();
                (k.len() > depth && k[..depth].iter().zip(&out[lead..]).all(|(a, b)| a == b))
                    .then(|| k[depth])
            })
            .collect();
        if next.contains(&w.as_str()) {
            out.push(w.clone());
        } else if let Some(k) = next
            .iter()
            .find(|k| w.len() >= 2 && k.starts_with(w.as_str()))
        {
            out.push((*k).to_string());
        } else {
            // Past what the rules look at: the rest as it was written.
            out.push(w.clone());
            done = true;
        }
    }
    out.join(" ")
}

/// Whether the interfaces an `interface …` line opens include `iface`, or
/// the interface a sub-interface `iface` rides on.
///
/// `opened` is what follows `interface` in [`as_read`]'s spelling: one name,
/// or `range` and a list in which each entry is one interface or a run of
/// them (`vlan10-11`, `gi1/0/1-4`). A list this cannot read is taken to
/// hold it.
pub(crate) fn interface_names(opened: &str, iface: &str) -> bool {
    let iface = diff::full_interface(iface).to_ascii_lowercase();
    let list = opened
        .strip_prefix("range ")
        .unwrap_or(opened)
        .replace(' ', "");
    if list.starts_with("macro") {
        return true;
    }
    list.split(',').filter(|e| !e.is_empty()).any(|entry| {
        // A run ends in `-` and a number; `port-channel1` does not.
        let (first, last) = match entry.rsplit_once('-') {
            Some((head, tail))
                if !tail.is_empty()
                    && tail.bytes().all(|b| b.is_ascii_digit())
                    && head.ends_with(|c: char| c.is_ascii_digit()) =>
            {
                (head, tail.parse::<u64>().ok())
            }
            _ => (entry, None),
        };
        let first = diff::full_interface(first).to_ascii_lowercase();
        let digits = first.bytes().rev().take_while(u8::is_ascii_digit).count();
        let (stem, number) = first.split_at(first.len() - digits);
        let Ok(from) = number.parse::<u64>() else {
            return first == iface;
        };
        let to = last.unwrap_or(from);
        // `iface` itself, or what it rides on: `gi0/0` for `gi0/0.10`.
        iface
            .strip_prefix(stem)
            .map(|rest| rest.split('.').next().unwrap_or(rest))
            .and_then(|n| n.parse::<u64>().ok())
            .is_some_and(|n| from <= n && n <= to)
    })
}

/// Whether a list of VLANs (`10,20,30-40`) holds one.
pub(crate) fn list_has(list: &str, vlan: &str) -> bool {
    let Ok(want) = vlan.parse::<u32>() else {
        return false;
    };
    list.split(',').any(|part| match part.split_once('-') {
        Some((a, b)) => matches!((a.trim().parse::<u32>(), b.trim().parse::<u32>()), (Ok(a), Ok(b)) if a <= want && want <= b),
        None => part.trim().parse::<u32>().ok() == Some(want),
    })
}

/// Whether a `switchport trunk allowed vlan …` line takes `vlan` off the
/// trunk: by removing it, by allowing everything but it, by allowing none,
/// or by naming the allowed VLANs without it.
pub(crate) fn trunk_drops(bare: &str, vlan: &str) -> bool {
    let Some((_, rest)) = bare.split_once("switchport trunk allowed vlan") else {
        return false;
    };
    let w: Vec<&str> = rest.split_whitespace().collect();
    let list = |from: usize| w[from.min(w.len())..].concat();
    match w.first().copied() {
        Some("add") | Some("all") => false,
        Some("remove") | Some("except") => w.len() < 2 || list_has(&list(1), vlan),
        Some("none") | None => true,
        Some(_) => !list_has(&list(0), vlan),
    }
}

/// A hard block's sentence for one line at the top level or in `block`,
/// or `None`.
fn hard_reason(
    platform: Platform,
    block: Option<&str>,
    line: &str,
    path: &ManagementPath,
) -> Option<String> {
    let l = line.trim().to_ascii_lowercase();
    // `default interface Vlan10` takes it away as surely as `no` does.
    let bare = l
        .strip_prefix("no ")
        .or_else(|| l.strip_prefix("default "))
        .unwrap_or(&l)
        .to_string();
    let starts = |p: &str| bare.starts_with(p) || l.starts_with(p);
    let w = words(&bare);

    // Restarting, erasing, booting — any platform's spelling.
    if starts("reload")
        || starts("reboot")
        || l.contains("request system reboot")
        || l.contains("request system halt")
        || l.contains("request restart")
        || starts("execute reboot")
        || starts("execute shutdown")
        || l.contains("request system power-off")
    {
        return Some("This restarts or stops the device: everything through it is down until it comes back, and it may not come back with this configuration.".into());
    }
    if starts("write erase")
        || starts("erase ")
        || starts("format ")
        || starts("delete ")
        || starts("execute factoryreset")
        || starts("execute erase")
        || l.contains("request system zeroize")
        || l.contains("load factory-default")
        || starts("clear config")
    {
        return Some("This erases files or the configuration itself; what is lost cannot be put back from Corelens.".into());
    }
    // What is run later, or when something happens: the lines inside are
    // commands, and run as the device's own.
    const LATER: [&str; 9] = [
        "event manager",
        "kron ",
        "scheduler job",
        "scheduler schedule",
        "schedule ",
        "event-handler",
        "daemon",
        "action ",
        "cli ",
    ];
    let runs_later = |t: &str| LATER[..7].iter().any(|p| t.starts_with(p));
    if runs_later(&bare)
        || block.is_some_and(|b| {
            let b = b.to_ascii_lowercase();
            runs_later(b.trim_start_matches("no "))
        })
        || LATER[7..].iter().any(|p| bare.starts_with(p)) && l.contains("command")
        || l.contains("event-options")
        || l.contains("system scripts")
        || l.contains("config system automation-action")
        || l.contains("config system auto-script")
    {
        return Some("This has the device run commands by itself, later or when something happens; they run with full rights, after this change is checked and settled.".into());
    }
    if bare.starts_with("debug") || starts("diagnose debug") {
        return Some("Debugging can load the CPU until the device stops answering, and stays on until it is turned off.".into());
    }
    if starts("boot ")
        || starts("boot-start")
        || l.contains("system boot")
        || starts("set system boot")
        || starts("execute set-next-reboot")
    {
        return Some("This changes what the device starts from next time; a mistake shows only at the next restart, and may leave it unable to start.".into());
    }
    if platform == Platform::CiscoAsa {
        if let Some(risk) = asa_hard_reason(&bare, &w) {
            return Some(risk);
        }
    }
    // Default route.
    if starts("ip default-gateway")
        || bare.starts_with("ip route 0.0.0.0 0.0.0.0")
        || bare.starts_with("ip route vrf") && bare.contains(" 0.0.0.0 0.0.0.0")
        || bare.starts_with("ipv6 route ::/0")
        || l.contains("route 0.0.0.0/0")
        || (l.contains("dst 0.0.0.0 0.0.0.0") || l.contains("dst 0.0.0.0/0"))
    {
        return Some("This changes the default route; the device, and the way Corelens reaches it, can lose every network it does not know directly.".into());
    }
    // Logins and how they are checked.
    if starts("aaa")
        || starts("tacacs")
        || starts("radius")
        || starts("tacacs-server")
        || starts("radius-server")
        || l.contains("system authentication-order")
        || l.contains("system radius-server")
        || l.contains("system tacplus-server")
        || l.contains("config user radius")
        || l.contains("config user tacacs+")
        || bare.starts_with("ip tacacs")
        || bare.starts_with("ip radius")
    {
        return Some("This changes how logins are checked (AAA, TACACS+, RADIUS); a mistake can lock everyone out, Corelens included.".into());
    }
    if starts("username ")
        || starts("user ") && platform != Platform::Junos
        || l.contains("system login user")
        || starts("enable secret")
        || starts("enable password")
        || l.contains("config system admin")
        || starts("mgt-config users")
        || l.contains("mgt-config users")
    {
        return Some(
            "This changes a user account or its password; a mistake can lock the engineer out."
                .into(),
        );
    }
    if starts("crypto key")
        || starts("crypto pki")
        || starts("ip ssh")
        || l.contains("security pki")
        || l.contains("system services ssh")
        || starts("ssh server")
    {
        return Some("This changes the device's keys or its SSH service; a mistake ends SSH access, Corelens's included.".into());
    }
    // EOS: SSH, Telnet, its API, the console and password rules, each a
    // `management` block.
    if platform == Platform::AristaEos
        && (starts("management")
            || block.is_some_and(|b| {
                b.to_ascii_lowercase()
                    .trim_start_matches("no ")
                    .starts_with("management")
            }))
    {
        return Some("This changes how the device is managed (SSH, its API, logins); a mistake can end every management session, Corelens's included.".into());
    }
    if starts("line vty")
        || starts("line con")
        || starts("line console")
        || starts("line aux")
        || block.is_some_and(|b| b.to_ascii_lowercase().starts_with("line "))
        || l.contains("system services")
        || starts("transport input")
    {
        return Some("This changes how the device is reached over its terminal lines (VTY or console); a mistake can stop every login.".into());
    }
    // The management path, from the running configuration.
    // The line that opens it, or a line inside it: one interface, a range or
    // a list that holds it, or the interface it rides on.
    let opens = |text: &str, iface: &str| {
        text.to_ascii_lowercase()
            .strip_prefix("interface ")
            .is_some_and(|o| interface_names(o, iface))
    };
    for iface in &path.interfaces {
        if block.is_some_and(|b| opens(b, iface)) || opens(&bare, iface) {
            return Some(format!("This changes {iface}, which carries {} — the address Corelens and the engineer reach the device on.", path.address));
        }
    }
    if starts("interface mgmt")
        || starts("interface management")
        || block.is_some_and(|b| {
            let b = b.to_ascii_lowercase();
            b.starts_with("interface mgmt") || b.starts_with("interface management")
        })
        || l.contains("interfaces fxp0")
        || l.contains("interfaces em0")
        || l.contains("interfaces me0")
        || l.contains("interfaces irb") && !path.vlans.is_empty()
    {
        return Some(
            "This changes the management interface; a mistake ends every management session."
                .into(),
        );
    }
    for v in &path.vlans {
        // `vlan 10`, and `no vlan 5-15`, which takes it with the rest.
        let vlan_cmd = w.first().map(String::as_str) == Some("vlan")
            && w.get(1).is_some_and(|x| list_has(x, v));
        if vlan_cmd || trunk_drops(&bare, v) {
            return Some(format!(
                "This touches VLAN {v}, the management VLAN; the device can drop off the network."
            ));
        }
    }
    if !path.address.is_empty() && names_address(&l, &path.address) {
        return Some(format!(
            "This names {}, the management address; a mistake moves or removes it.",
            path.address
        ));
    }
    for acl in &path.vty_acls {
        let a = acl.to_ascii_lowercase();
        let names_it = w.windows(2).any(|p| {
            p[1] == a && (p[0] == "access-list" || p[0] == "standard" || p[0] == "extended")
        }) || w.get(1).is_some_and(|x| *x == a)
            && w.first().is_some_and(|x| x == "access-list")
            || block.is_some_and(|b| {
                b.to_ascii_lowercase().ends_with(&format!(" {a}"))
                    && b.to_ascii_lowercase().contains("access-list")
            });
        if names_it {
            return Some(format!("This changes access list {acl}, which guards the VTY lines; a mistake can stop every SSH login."));
        }
    }
    if starts("access-class")
        || l.contains("set allowaccess")
        || l.contains("trusthost")
        || starts("ip http access-class")
        || starts("management-access")
    {
        return Some("This changes which addresses may manage the device; a mistake can lock the engineer and Corelens out.".into());
    }
    None
}

/// Whether a line takes an interface down, away or off its address on a
/// platform whose management interface is not read from its configuration
/// ([`ManagementPath`] is filled for the Cisco-style ones): any of them may
/// be the one Corelens reaches the device on. `inside` is the FortiOS
/// `config` the line stands in.
fn may_cut_management(platform: Platform, inside: Option<&str>, line: &str) -> bool {
    let l = line.trim().to_ascii_lowercase();
    let starts = |p: &str| l.starts_with(p);
    match platform {
        Platform::Junos => {
            starts("delete interfaces")
                || starts("deactivate interfaces")
                || starts("set interfaces") && l.ends_with(" disable")
                || starts("wildcard ")
                    && (l.contains(" delete")
                        || l.contains("deactivate")
                        || l.ends_with(" disable"))
        }
        Platform::FortiOs => {
            inside == Some("config system interface")
                && (l == "set status down"
                    || [
                        "set ip ",
                        "unset ip",
                        "unset status",
                        "set vdom ",
                        "set mode ",
                        "delete ",
                        "purge",
                    ]
                    .iter()
                    .any(|p| starts(p)))
        }
        Platform::PanOs => {
            starts("delete network interface")
                || starts("set network interface") && l.ends_with("link-state down")
                || (starts("set ") || starts("delete "))
                    && ["ip-address", "netmask", "default-gateway", "type"]
                        .iter()
                        .any(|s| {
                            l[l.find(' ').unwrap_or(0)..]
                                .starts_with(&format!(" deviceconfig system {s}"))
                        })
        }
        Platform::CiscoIosXr => {
            l == "shutdown"
                || starts("interface ") && l.ends_with(" shutdown")
                || starts("no interface ")
                || starts("no ipv4 address")
        }
        _ => false,
    }
}

/// The words [`hard_reason`] and [`may_cut_management`] look for on the
/// platforms that take a configuration path, which a device also takes
/// shortened.
fn path_words(platform: Platform) -> &'static [&'static str] {
    match platform {
        Platform::Junos => &[
            "interfaces",
            "protocols",
            "routing-options",
            "system",
            "services",
            "security",
            "policies",
            "firewall",
            "login",
            "user",
            "authentication-order",
            "radius-server",
            "tacplus-server",
            "event-options",
            "scripts",
            "ssh",
            "pki",
        ],
        Platform::PanOs => &[
            "network",
            "interface",
            "deviceconfig",
            "system",
            "ip-address",
            "netmask",
            "default-gateway",
            "rulebase",
            "mgt-config",
            "users",
        ],
        Platform::FortiOs => &[
            "system",
            "interface",
            "admin",
            "firewall",
            "policy",
            "router",
            "user",
            "radius",
            "tacacs+",
            "automation-action",
            "auto-script",
            "status",
            "down",
            "allowaccess",
            "mode",
            "vdom",
            "ip",
        ],
        _ => &[],
    }
}

/// A line of Junos, PAN-OS or FortiOS as the device reads it: lower case,
/// one space between words, no quotes round a word, and the first words of
/// its path written in full. For judging only.
fn in_full(platform: Platform, line: &str) -> String {
    let known = path_words(platform);
    line.to_ascii_lowercase()
        .split_whitespace()
        .enumerate()
        .map(|(i, w)| {
            let w = w.trim_matches(['"', '\'']);
            let last = if platform == Platform::Junos && w.len() >= 3 && "disable".starts_with(w) {
                Some("disable")
            } else {
                None
            };
            if i == 0 || known.contains(&w) {
                return w;
            }
            (i <= 4 && w.len() >= 2)
                .then(|| known.iter().copied().find(|k| k.starts_with(w)))
                .flatten()
                .or(last)
                .unwrap_or(w)
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Where the `edit`s of a Junos or PAN-OS change have gone, a word of the
/// path to an entry.
#[derive(Default, Clone)]
struct Place {
    at: Vec<String>,
    /// An `up` was typed. A level may be more than one word of the path, so
    /// where that left is known only to be somewhere along it.
    unsure: bool,
}

/// A Junos or PAN-OS line with the place it is typed at put in front of its
/// path, and that place moved by `edit`, `up` and `top`. Every reading of it
/// where the place is not sure, the longest first; none where the line only
/// moves.
fn from_the_top(place: &mut Place, line: &str) -> Vec<String> {
    let mut w: Vec<&str> = line.split(' ').filter(|w| !w.is_empty()).collect();
    let mut here = place.clone();
    while let Some(first) = w.first().copied().filter(|f| matches!(*f, "up" | "top")) {
        let n = w
            .get(1)
            .and_then(|n| n.parse::<usize>().ok())
            .filter(|_| first == "up");
        if first == "top" {
            here = Place::default();
        } else {
            let keep = here.at.len().saturating_sub(n.unwrap_or(1));
            here.at.truncate(keep);
            here.unsure = !here.at.is_empty();
        }
        w.drain(..1 + usize::from(n.is_some()));
    }
    let Some(verb) = w.first().copied() else {
        *place = here;
        return Vec::new();
    };
    if verb == "edit" {
        here.at.extend(w[1..].iter().map(|s| s.to_string()));
        *place = here;
        return Vec::new();
    }
    let least = if here.unsure { 0 } else { here.at.len() };
    (least..=here.at.len())
        .rev()
        .map(|keep| {
            std::iter::once(verb)
                .chain(here.at[..keep].iter().map(String::as_str))
                .chain(w[1..].iter().copied())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

/// What only an ASA line can cut off: who may manage it, its failover and
/// context mode, its default route.
fn asa_hard_reason(bare: &str, w: &[String]) -> Option<String> {
    let first = w.first().map(String::as_str).unwrap_or("");
    let second = w.get(1).map(String::as_str).unwrap_or("");
    if matches!(first, "ssh" | "http" | "telnet") && second != "timeout" {
        return Some("This changes who may manage the ASA over SSH, HTTPS or telnet, or the service itself; a mistake can lock the engineer and Corelens out.".into());
    }
    if first == "failover"
        || first == "mode"
        || first == "context"
        || first == "admin-context"
        || bare.starts_with("firewall transparent")
    {
        return Some("This changes the ASA's failover or its context or firewall mode; a mistake can split the pair, or restart and reshape the unit.".into());
    }
    // `route` reads as `router` once IOS's abbreviations are spelled out.
    if matches!(first, "route" | "router")
        && w.get(2).map(String::as_str) == Some("0.0.0.0")
        && w.get(3).map(String::as_str) == Some("0.0.0.0")
    {
        return Some("This changes the default route; the device, and the way Corelens reaches it, can lose every network it does not know directly.".into());
    }
    None
}

/// Lines that only describe or label.
fn is_low(line: &str) -> bool {
    let l = line.trim().to_ascii_lowercase();
    let bare = l.strip_prefix("no ").unwrap_or(&l);
    [
        "description",
        "name ",
        "remark",
        "alias",
        "snmp-server location",
        "snmp-server contact",
        "set description",
        "set comment",
        "set alias",
        "banner",
    ]
    .iter()
    .any(|p| {
        // Further in only where the line sets a value at a path: elsewhere
        // the word can be a name, or text the proposer chose.
        bare.starts_with(p) || (bare.starts_with("set ") && bare.contains(&format!(" {p}")))
    })
}

/// Lines that can stop traffic.
fn is_high(line: &str) -> bool {
    let l = line.trim().to_ascii_lowercase();
    let bare = l.strip_prefix("no ").unwrap_or(&l);
    bare == "shutdown"
        || l == "shutdown"
        || [
            "router ",
            "ip route",
            "ipv6 route",
            "access-list",
            "ip access-list",
            "ipv6 access-list",
            "mac access-list",
            "ip access-group",
            "mac access-group",
            "ipv6 traffic-filter",
            "ip verify",
            "crypto map",
            "spanning-tree",
            "channel-group",
            "switchport mode",
            "switchport trunk",
            "ip address",
            "vrf ",
            "ip nat",
            "policy-map",
            "service-policy",
            "route-map",
            "set protocols",
            "set routing-options",
            "set security policies",
            "set firewall",
            "config firewall policy",
            "config router",
            "set rulebase",
            "set network",
        ]
        .iter()
        .any(|p| bare.starts_with(p))
}

/// An IOS XR line that opens an interface and configures it in one, as the
/// line that opens it and the one inside it.
fn in_two(line: &str) -> Option<(String, String)> {
    let w = words(line);
    let (first, mut rest) = w.split_first()?;
    if first.len() < 2 || !"interface".starts_with(first.as_str()) {
        return None;
    }
    if rest.len() > 1 && rest[0].len() >= 3 && "preconfigure".starts_with(rest[0].as_str()) {
        rest = &rest[1..];
    }
    // `MgmtEth 0/RP0/CPU0/0` is one name.
    let named = if rest.first()?.contains(|c: char| c.is_ascii_digit()) {
        1
    } else {
        2
    };
    if rest.len() <= named {
        return None;
    }
    let name = diff::full_interface(&rest[..named].concat()).to_ascii_lowercase();
    Some((
        format!("interface {name}"),
        as_read(&rest[named..].join(" ")),
    ))
}

/// The assessment of `commands` for one device.
pub fn assess(platform: Platform, commands: &[String], path: &ManagementPath) -> Assessment {
    let mut hard_blocks = Vec::new();
    let mut class = Class::Low;
    let mut open: Option<String> = None;
    // A block pasted with every line set in alike is not a block inside
    // another: a line is inside one when it is set in further than the rest.
    let margin = |raw: &str| raw.len() - raw.trim_start_matches([' ', '\t']).len();
    let least = commands
        .iter()
        .filter(|c| !c.trim().is_empty() && c.trim() != "!")
        .map(|c| margin(c))
        .min()
        .unwrap_or(0);
    // The FortiOS `config` blocks that are open, the innermost last.
    let mut configs: Vec<String> = Vec::new();
    // Where a Junos or PAN-OS `edit` has gone.
    let mut at = Place::default();
    for raw in commands {
        let indented = margin(raw) > least;
        let typed = raw.trim();
        if typed.is_empty() || typed == "!" {
            continue;
        }
        if platform == Platform::FortiOs {
            let words = in_full(platform, typed);
            if words.starts_with("config ") {
                configs.push(words);
            } else if words == "end" {
                configs.pop();
            }
        }
        // Judged as the device reads it; shown, and sent, as it was proposed.
        let read = match platform {
            Platform::CiscoIosXr => {
                let whole = as_read(typed);
                let w = words(typed);
                // An interface's name is all `as_read` keeps of its line.
                let down = w.len() > 2
                    && whole.starts_with("interface ")
                    && w.last()
                        .is_some_and(|l| l.len() >= 4 && "shutdown".starts_with(l.as_str()));
                if down {
                    format!("{whole} shutdown")
                } else {
                    whole
                }
            }
            _ if platform.cisco_like() => as_read(typed),
            Platform::Junos | Platform::PanOs => {
                let readings: Vec<String> = from_the_top(&mut at, &in_full(platform, typed))
                    .iter()
                    .map(|l| in_full(platform, l))
                    .collect();
                // The one that is held, where any is.
                let held = readings.iter().find(|l| {
                    may_cut_management(platform, None, l)
                        || hard_reason(platform, None, l, path).is_some()
                });
                match held.or(readings.first()) {
                    Some(l) => l.clone(),
                    None => continue,
                }
            }
            _ => in_full(platform, typed),
        };
        if may_cut_management(platform, configs.last().map(String::as_str), &read) {
            hard_blocks.push(HardBlock {
                command: typed.to_string(),
                risk: "This takes an interface down, away or off its address, and on this platform Corelens does not work out which interface carries the address it reaches the device on: it may be this one.".into(),
            });
            continue;
        }
        if platform == Platform::CiscoIosXr {
            if let Some((opens, inside)) = in_two(typed) {
                let risk = hard_reason(platform, None, &opens, path)
                    .or_else(|| hard_reason(platform, Some(&opens), &inside, path));
                if let Some(risk) = risk {
                    open = Some(opens);
                    hard_blocks.push(HardBlock {
                        command: typed.to_string(),
                        risk,
                    });
                    continue;
                }
            }
        }
        let line = read.as_str();
        let lower = line.to_ascii_lowercase();
        if lower == "exit" || lower == "end" || lower == "next" {
            open = None;
            continue;
        }
        // An `interface` line opens its block wherever it stands: the device
        // takes it from inside any other block.
        // EOS opens its `management` blocks the same way (read as
        // `management-access`, which `management` shortens on other
        // platforms).
        let opens = diff::opens_block_in(platform.dialect(), line)
            || platform == Platform::AristaEos && lower.starts_with("management");
        let opener =
            platform.cisco_like() && opens && (!indented || lower.starts_with("interface "));
        if opener {
            open = Some(line.to_string());
        }
        if let Some(risk) = hard_reason(platform, open.as_deref().filter(|_| !opener), line, path) {
            hard_blocks.push(HardBlock {
                command: typed.to_string(),
                risk,
            });
        }
        // On ASA an access list's binding, NAT, a route, and anything inside
        // an object or object group, which access lists and NAT name, can
        // stop traffic.
        let asa_high = platform == Platform::CiscoAsa && {
            let bare = lower.strip_prefix("no ").unwrap_or(&lower);
            [
                "access-group ",
                "nat ",
                "route ",
                "object ",
                "object-group ",
            ]
            .iter()
            .any(|p| bare.starts_with(p))
                || open
                    .as_deref()
                    .is_some_and(|b| b.to_ascii_lowercase().starts_with("object"))
        };
        let this = if is_high(line) || asa_high {
            Class::High
        } else if is_low(line) || opener {
            Class::Low
        } else {
            Class::Medium
        };
        class = class.max(this);
    }
    if !hard_blocks.is_empty() {
        class = Class::High;
    }
    let summary = match (class, hard_blocks.len()) {
        (_, n) if n > 0 => format!(
            "{} can cut the device off or restart it; type the device's name to approve.",
            counted(n, "line", "lines")
        ),
        (Class::Low, _) => "Labels and descriptions only; traffic is not affected.".into(),
        (Class::Medium, _) => "Changes how ports or features behave; traffic through them may be affected.".into(),
        (Class::High, _) => "Can stop traffic: interfaces, routing, access lists or spanning tree; type the device's name to approve.".into(),
    };
    Assessment {
        class,
        hard_blocks,
        summary,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_word_inside_a_line_lowers_nothing() {
        assert!(!is_low("run something name x") && !is_low("crypto map a description b"));
        assert!(is_low("description x") && is_low("no description"));
        assert!(is_low("set interfaces ge-0/0/1 description x"));
        for l in [
            "no ip access-group IN in",
            "ipv6 access-list X",
            "no mac access-list extended X",
            "crypto map M 10 ipsec-isakmp",
        ] {
            assert!(is_high(l), "{l}");
        }
    }

    const RUNNING: &str = "hostname SW1\ninterface GigabitEthernet1/0/1\n switchport mode trunk\n switchport trunk allowed vlan 10,20,30-40\ninterface GigabitEthernet1/0/24\n description spare\ninterface Vlan10\n ip address 192.0.2.10 255.255.255.0\nip access-list standard MGMT\n permit 192.0.2.0 0.0.0.255\nline vty 0 4\n access-class MGMT in\n transport input ssh\n";

    fn path() -> ManagementPath {
        management_path(RUNNING, "192.0.2.10")
    }

    fn cmds(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn blocked(v: &[&str]) -> Vec<String> {
        assess(Platform::CiscoIos, &cmds(v), &path())
            .hard_blocks
            .into_iter()
            .map(|b| b.command)
            .collect()
    }

    #[test]
    fn a_key_line_typed_shortened_still_needs_the_device_s_name() {
        for line in [
            "cry key gen rsa mod 2048",
            "crypto key gen rsa general-keys label FAKE-KEY modulus 2048",
            "cry pki enr FAKE-TP",
        ] {
            let a = assess(Platform::CiscoIos, &cmds(&[line]), &path());
            let reasons: Vec<&str> = a.hard_blocks.iter().map(|b| b.risk.as_str()).collect();
            assert!(
                reasons
                    .iter()
                    .any(|r| r.contains("keys or its SSH service")),
                "{line}: {reasons:?}"
            );
        }
    }

    #[test]
    fn the_management_path_is_found_by_an_ipv6_address_and_its_access_list() {
        let running = "interface Vlan10\n ipv6 address 2001:DB8:0:0::10/64\nline vty 0 4\n ipv6 access-class MGMT6 in\n";
        let p = management_path(running, "2001:db8::10");
        assert_eq!(p.interfaces, ["Vlan10"]);
        assert_eq!(p.vty_acls, ["MGMT6"]);
    }

    #[test]
    fn the_management_path_comes_from_the_running_config() {
        let p = path();
        assert_eq!(p.interfaces, ["Vlan10"]);
        assert_eq!(p.vlans, ["10"]);
        assert_eq!(p.vty_acls, ["MGMT"]);
    }

    #[test]
    fn a_shortened_access_list_is_not_read_as_an_access_group() {
        for line in [
            "ip access st MGMT",
            "ip access MGMT",
            "no ip access st MGMT",
            "ip access-l MGMT",
        ] {
            let a = assess(Platform::CiscoIos, &cmds(&[line]), &path());
            assert_eq!(a.hard_blocks.len(), 1, "{line}");
        }
        // Inside the list, its own lines are held as well.
        let a = assess(
            Platform::CiscoIos,
            &cmds(&["ip access st MGMT", " permit any"]),
            &path(),
        );
        assert_eq!(a.hard_blocks.len(), 2);
        // On a port it is a binding still.
        let a = assess(
            Platform::CiscoIos,
            &cmds(&["interface Gi1/0/24", " ip access-group IN in"]),
            &path(),
        );
        assert!(a.hard_blocks.is_empty());
        assert_ne!(a.class, Class::Low);
    }

    #[test]
    fn an_interface_configured_on_its_own_line_is_judged_by_both_halves() {
        for line in [
            "interface MgmtEth0/RP0/CPU0/0 ipv4 address 198.51.100.9 255.255.255.0",
            "int MgmtEth 0/RP0/CPU0/0 description x",
            "interface preconfigure MgmtEth0/RP0/CPU0/0 description x",
            "interface GigabitEthernet0/0/0/1 ipv4 address 192.0.2.10 255.255.255.0",
        ] {
            let a = assess(Platform::CiscoIosXr, &cmds(&[line]), &path());
            assert_eq!(a.hard_blocks.len(), 1, "{line}");
            assert_eq!(a.hard_blocks[0].command, line);
        }
        let a = assess(
            Platform::CiscoIosXr,
            &cmds(&["interface GigabitEthernet0/0/0/1 description LAB-PORT"]),
            &path(),
        );
        assert!(a.hard_blocks.is_empty());
    }

    #[test]
    fn a_description_on_a_spare_port_is_low_and_blocks_nothing() {
        let a = assess(
            Platform::CiscoIos,
            &cmds(&["interface Gi1/0/24", " description LAB-PORT"]),
            &path(),
        );
        assert_eq!(a.class, Class::Low);
        assert!(a.hard_blocks.is_empty());
    }

    #[test]
    fn every_listed_kind_of_line_is_a_hard_block() {
        for line in [
            "reload",
            "reload in 5",
            "write erase",
            "erase startup-config",
            "format flash:",
            "delete flash:config.text",
            "debug all",
            "debug ip packet",
            "boot system flash:c2960x.bin",
            "ip default-gateway 192.0.2.254",
            "ip route 0.0.0.0 0.0.0.0 192.0.2.254",
            "no ip route 0.0.0.0 0.0.0.0 192.0.2.1",
            "aaa new-model",
            "tacacs server LAB",
            "radius server LAB",
            "username admin privilege 15 secret fixture",
            "enable secret fixture",
            "crypto key generate rsa modulus 2048",
            "ip ssh version 2",
            "line vty 0 4",
            "line con 0",
        ] {
            assert_eq!(blocked(&[line]), [line], "{line} was not held back");
        }
    }

    #[test]
    fn the_management_interface_vlan_and_acl_are_hard_blocks() {
        assert_eq!(
            blocked(&["interface Vlan10", " shutdown"]),
            ["interface Vlan10", "shutdown"]
        );
        assert_eq!(blocked(&["no vlan 10"]), ["no vlan 10"]);
        assert_eq!(
            blocked(&[
                "interface Gi1/0/1",
                " switchport trunk allowed vlan remove 10"
            ]),
            ["switchport trunk allowed vlan remove 10"]
        );
        assert_eq!(
            blocked(&["interface Gi1/0/1", " switchport trunk allowed vlan 20,30"]),
            ["switchport trunk allowed vlan 20,30"]
        );
        assert!(blocked(&["interface Gi1/0/1", " switchport trunk allowed vlan 10,20"]).is_empty());
        assert_eq!(
            blocked(&["ip access-list standard MGMT", " permit any"]),
            ["ip access-list standard MGMT", "permit any"]
        );
        assert_eq!(
            blocked(&["line vty 0 4", " access-class OTHER in"]),
            ["line vty 0 4", "access-class OTHER in"]
        );
    }

    // A device reads a line however it is spaced, shortened or indented, and
    // the rules read it letter for letter: each of these takes away or shuts
    // the interface the device is reached on, and none asked for its name.
    #[test]
    fn the_management_interface_is_held_back_however_it_is_spelled() {
        assert_eq!(blocked(&["no interface vlan 10"]), ["no interface vlan 10"]);
        assert_eq!(
            blocked(&["default interface Vlan10"]),
            ["default interface Vlan10"]
        );
        assert_eq!(blocked(&["no int vl10"]), ["no int vl10"]);
        assert_eq!(
            blocked(&["interface  Vlan 10", " shutdown"]),
            ["interface  Vlan 10", "shutdown"]
        );
        // A range that holds it, and a list of them.
        assert_eq!(
            blocked(&["interface range Vlan10 - 11", " shutdown"]),
            ["interface range Vlan10 - 11", "shutdown"]
        );
        assert_eq!(
            blocked(&["interface range vlan 8-12", " shutdown"]).len(),
            2
        );
        assert_eq!(
            blocked(&["interface range Gi1/0/24 , Vlan 10", " shutdown"]).len(),
            2
        );
        assert!(blocked(&["interface range Vlan11 - 12", " shutdown"]).is_empty());
        assert!(blocked(&["interface range Gi1/0/20 - 24", " shutdown"]).is_empty());
        // A block pasted with every line indented alike: the opener is still
        // an opener, and what follows it is still inside it.
        assert_eq!(
            blocked(&["  interface Vlan 10", "   shutdown"]),
            ["interface Vlan 10", "shutdown"]
        );
        assert!(blocked(&["  interface Gi1/0/24", "   shutdown"]).is_empty());
        // And an interface line opens its block from inside another one.
        assert_eq!(
            blocked(&[
                "interface Gi1/0/24",
                " description spare",
                " interface Vlan10",
                " shutdown"
            ]),
            ["interface Vlan10", "shutdown"]
        );
    }

    // The management VLAN taken with others in one line: a range of VLANs
    // removed, a list of them taken off a trunk, a trunk allowed everything
    // but it.
    #[test]
    fn the_management_vlan_is_held_back_inside_a_list() {
        assert_eq!(blocked(&["no vlan 5-15"]), ["no vlan 5-15"]);
        assert_eq!(blocked(&["no vlan 9,10"]), ["no vlan 9,10"]);
        assert!(blocked(&["no vlan 11-15"]).is_empty());
        let on_trunk = |line: &str| blocked(&["interface Gi1/0/1", line]).len();
        assert_eq!(on_trunk(" switchport trunk allowed vlan remove 9,10"), 1);
        assert_eq!(on_trunk(" switchport trunk allowed vlan remove 5-15"), 1);
        assert_eq!(on_trunk(" switchport trunk allowed vlan except 10"), 1);
        assert_eq!(on_trunk(" switchport trunk allowed vlan none"), 1);
        assert_eq!(on_trunk(" switchport trunk allowed vlan remove 20"), 0);
        assert_eq!(on_trunk(" switchport trunk allowed vlan add 50"), 0);
        assert_eq!(on_trunk(" switchport trunk allowed vlan except 20"), 0);
    }

    #[test]
    fn the_interface_under_a_management_sub_interface_is_held_back() {
        let running = "interface GigabitEthernet0/0\n no ip address\ninterface GigabitEthernet0/0.10\n encapsulation dot1Q 10\n ip address 192.0.2.10 255.255.255.0\n";
        let p = management_path(running, "192.0.2.10");
        let held = |v: &[&str]| assess(Platform::CiscoIos, &cmds(v), &p).hard_blocks.len();
        assert_eq!(held(&["interface Gi0/0", " shutdown"]), 2);
        assert_eq!(held(&["interface Gi0/0.10", " shutdown"]), 2);
        assert_eq!(held(&["interface Gi0/0.20", " shutdown"]), 0);
        assert_eq!(held(&["interface Gi0/1", " shutdown"]), 0);
    }

    // NX-OS and EOS write an interface's address with its prefix length
    // (`ip address 192.0.2.10/24`), and the address alone was looked for:
    // the interface Corelens reached the device on was not known, so
    // shutting it was not held back.
    #[test]
    fn an_address_written_with_its_prefix_length_is_the_management_address() {
        let running = "interface Ethernet3\n   ip address 192.0.2.10/24\ninterface Ethernet4\n   ip address 192.0.2.100/24\n";
        let p = management_path(running, "192.0.2.10");
        assert_eq!(p.interfaces, ["Ethernet3"]);
        let held = |v: &[&str]| assess(Platform::CiscoNxOs, &cmds(v), &p).hard_blocks.len();
        assert_eq!(held(&["interface Ethernet3", " shutdown"]), 2);
        assert_eq!(held(&["interface Ethernet4", " shutdown"]), 0);
        // A line that names the address in that form names it.
        let none = ManagementPath {
            address: "192.0.2.10".into(),
            ..Default::default()
        };
        assert_eq!(
            assess(
                Platform::CiscoNxOs,
                &cmds(&["interface Ethernet9", " ip address 192.0.2.10/24"]),
                &none
            )
            .hard_blocks
            .len(),
            1
        );
        assert_eq!(
            assess(
                Platform::CiscoNxOs,
                &cmds(&["interface Ethernet9", " ip address 192.0.2.100/24"]),
                &none
            )
            .hard_blocks
            .len(),
            0
        );
    }

    // EOS keeps SSH, its API and who may log in under `management` blocks.
    #[test]
    fn eos_management_blocks_are_held_back() {
        let none = ManagementPath::default();
        let held = |v: &[&str]| {
            assess(Platform::AristaEos, &cmds(v), &none)
                .hard_blocks
                .len()
        };
        let which = |v: &[&str]| {
            assess(Platform::AristaEos, &cmds(v), &none)
                .hard_blocks
                .iter()
                .map(|b| b.command.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            which(&["management api http-commands", "   shutdown"]),
            ["management api http-commands", "shutdown"]
        );
        assert_eq!(held(&["management ssh", "   idle-timeout 0"]), 2);
        assert_eq!(held(&["management api http-commands", "   shutdown"]), 2);
        assert_eq!(held(&["no management telnet"]), 1);
        assert_eq!(
            held(&["management security", "   password minimum length 8"]),
            2
        );
        assert_eq!(held(&["ip route 0.0.0.0/0 192.0.2.254"]), 1);
        assert_eq!(held(&["snmp-server location fixture-lab"]), 0);
    }

    // A device takes any shortening of a keyword that can mean one thing.
    #[test]
    fn a_shortened_keyword_is_the_keyword() {
        for line in [
            "ip default-g 192.0.2.254",
            "ip  route 0.0.0.0  0.0.0.0 192.0.2.254",
            "usern admin privilege 15 secret fixture",
            "ena sec fixture",
            "lin vty 0 4",
            "cry key generate rsa modulus 2048",
            "no vl 10",
        ] {
            assert_eq!(blocked(&[line]), [line], "{line} was not held back");
        }
        assert_eq!(
            blocked(&["int gi1/0/1", " sw tr all vl rem 10"]),
            ["sw tr all vl rem 10"]
        );
        assert_eq!(blocked(&["int vl10", " shut"]), ["int vl10", "shut"]);
        // What only looks like one is left alone.
        assert!(blocked(&["ip routing"]).is_empty());
        assert!(blocked(&["interface Gi1/0/24", " description uplink to line card"]).is_empty());
        assert!(blocked(&["interface Gi1/0/24", " shut"]).is_empty());
        // And a shortened line is weighed as the line it is.
        let a = assess(
            Platform::CiscoIos,
            &cmds(&["int gi1/0/24", " shut"]),
            &path(),
        );
        assert_eq!((a.class, a.hard_blocks.len()), (Class::High, 0));
    }

    #[test]
    fn an_asa_s_management_access_failover_and_default_route_are_hard_blocks() {
        let asa = |v: &[&str]| assess(Platform::CiscoAsa, &cmds(v), &ManagementPath::default());
        for line in [
            "ssh 192.0.2.0 255.255.255.0 inside",
            "no ssh 192.0.2.0 255.255.255.0 inside",
            "http 192.0.2.0 255.255.255.0 management",
            "no http server enable",
            "telnet 192.0.2.0 255.255.255.0 inside",
            "failover",
            "no failover",
            "mode multiple",
            "route outside 0.0.0.0 0.0.0.0 198.51.100.1 1",
        ] {
            assert_eq!(asa(&[line]).hard_blocks.len(), 1, "{line}");
        }
        assert!(asa(&["ssh timeout 30"]).hard_blocks.is_empty());
        for v in [
            &["access-group IN in interface inside"][..],
            &["nat (inside,outside) source dynamic any interface"],
            &["object network WEB", " host 192.0.2.81"],
            &["access-list IN line 1 extended permit ip any any"],
        ] {
            let a = asa(v);
            assert_eq!((a.class, a.hard_blocks.len()), (Class::High, 0), "{v:?}");
        }
        assert_eq!(
            asa(&["interface GigabitEthernet1/2", " description inside"]).class,
            Class::Low
        );
    }

    #[test]
    fn other_platforms_spellings_are_held_back_too() {
        let p = ManagementPath::default();
        for (platform, line) in [
            (Platform::Junos, "request system reboot"),
            (
                Platform::Junos,
                "set system login user eve class super-user",
            ),
            (
                Platform::Junos,
                "set routing-options static route 0.0.0.0/0 next-hop 192.0.2.1",
            ),
            (Platform::Junos, "delete system services ssh"),
            (Platform::FortiOs, "execute reboot"),
            (Platform::FortiOs, "set allowaccess ping https ssh"),
            (
                Platform::PanOs,
                "set mgt-config users eve permissions role-based superuser yes",
            ),
            (Platform::CiscoNxOs, "interface mgmt0"),
        ] {
            assert!(
                !assess(platform, &cmds(&[line]), &p).hard_blocks.is_empty(),
                "{platform:?}: {line}"
            );
        }
    }

    #[test]
    fn shutting_a_port_or_changing_routing_is_high_without_being_blocked() {
        let a = assess(
            Platform::CiscoIos,
            &cmds(&["interface Gi1/0/24", " shutdown"]),
            &path(),
        );
        assert_eq!((a.class, a.hard_blocks.len()), (Class::High, 0));
        let m = assess(
            Platform::CiscoIos,
            &cmds(&["interface Gi1/0/24", " switchport access vlan 20"]),
            &path(),
        );
        assert_eq!(m.class, Class::Medium);
    }

    #[test]
    fn what_runs_later_is_a_hard_block() {
        for v in [
            &[
                "event manager applet HEALTH",
                " event timer countdown time 600",
                " action 2.0 cli command \"reload\"",
            ][..],
            &["kron policy-list P", " cli reload"][..],
            &["event man app X", " action 1.0 cli command \"enable\""][..],
        ] {
            assert!(!blocked(v).is_empty(), "{v:?}");
        }
        let junos = assess(
            Platform::Junos,
            &cmds(&["set event-options policy P then execute-commands commands \"request system reboot\""]),
            &ManagementPath::default(),
        );
        assert!(!junos.hard_blocks.is_empty());
    }

    #[test]
    fn an_interface_down_is_a_hard_block_where_the_management_one_is_not_known() {
        let held = |p: Platform, v: &[&str]| {
            assess(
                p,
                &cmds(v),
                &ManagementPath {
                    address: "192.0.2.10".into(),
                    ..Default::default()
                },
            )
            .hard_blocks
            .len()
        };
        assert_eq!(
            held(Platform::Junos, &["set interfaces ge-0/0/0 disable"]),
            1
        );
        assert_eq!(
            held(
                Platform::Junos,
                &["set interfaces ge-0/0/0 description \"to core\""]
            ),
            0
        );
        assert_eq!(
            held(
                Platform::FortiOs,
                &[
                    "config system interface",
                    "edit port1",
                    "set status down",
                    "next",
                    "end"
                ]
            ),
            1
        );
        assert_eq!(
            held(
                Platform::FortiOs,
                &[
                    "config system interface",
                    "edit port1",
                    "set alias \"x\"",
                    "next",
                    "end"
                ]
            ),
            0
        );
        assert_eq!(
            held(
                Platform::CiscoIosXr,
                &["interface GigabitEthernet0/0/0/1", " shutdown"]
            ),
            1
        );
        assert_eq!(
            held(
                Platform::CiscoIosXr,
                &["interface GigabitEthernet0/0/0/1", " no shutdown"]
            ),
            0
        );
    }

    #[test]
    fn a_path_is_judged_whole_however_it_is_written() {
        let held = |p: Platform, v: &[&str]| {
            !assess(p, &cmds(v), &ManagementPath::default())
                .hard_blocks
                .is_empty()
        };
        for v in [
            &["config sys int", "edit port1", "set status down"][..],
            &["config system \"interface\"", "edit port1", "set stat down"][..],
            &["config sys admin", "edit x"][..],
            &["config sy int", "edit port1", "set status down"][..],
        ] {
            assert!(held(Platform::FortiOs, v), "{v:?}");
        }
        for v in [
            &["edit interfaces", "set ge-0/0/0 disable"][..],
            &["edit interfaces ge-0/0/0", "set disable"][..],
            &["top deactivate interfaces ge-0/0/0"][..],
            &["edit protocols", "top delete interfaces ge-0/0/0"][..],
            &["delete inter ge-0/0/0"][..],
            &["edit interfaces ge-0/0/0", "up", "deactivate ge-0/0/0"][..],
            &[
                "edit protocols bgp group X",
                "up 3",
                "set interfaces ge-0/0/0 disable",
            ][..],
            &["wildcard delete interfaces ge-.*"][..],
            &["top delete protocols bgp"][..],
        ] {
            assert!(held(Platform::Junos, v), "{v:?}");
        }
        assert!(!held(
            Platform::Junos,
            &["edit interfaces ge-0/0/0", "set description x", "up", "top"]
        ));
        for v in [
            &[
                "edit network interface ethernet ethernet1/1",
                "set link-state down",
            ][..],
            &["set deviceconfig system ip-address 192.0.2.9"][..],
        ] {
            assert!(held(Platform::PanOs, v), "{v:?}");
        }
        for v in [
            &["interface Gi0/0/0/0", " shut"][..],
            &["interface Gi0/0/0/0 shut"][..],
            &["no int Gi0/0/0/0"][..],
            &["interface Gi0/0/0/0", " no ipv4 addr"][..],
        ] {
            assert!(held(Platform::CiscoIosXr, v), "{v:?}");
        }
        assert!(!held(
            Platform::CiscoIos,
            &["scheduler allocate 20000 1000"]
        ));
    }
}
