//! Interface names as data, per OS. A name is parsed into its type (with a
//! class and a speed where the type says one), its numeric path, a
//! sub-unit and a channel; every form the OS is known to write for that
//! type is generated from it, so a port named `XGE1/0/1` by one table and
//! `Ten-GigabitEthernet1/0/1` by another is found to be one port, and
//! `ge-0/0/1.0` is the unit of `ge-0/0/1`.
//!
//! Cisco's types come from netutils' table (`cisco.rs`), matched exactly
//! as netutils matches them. The other tables are written from each
//! vendor's own documentation of its interface naming, not from captured
//! output; a name is compared without regard to case only where the OS
//! itself ignores case (FortiOS, RouterOS and Linux keep it).

use super::cisco::{BASE_INTERFACES, REVERSE_MAPPING};

/// The family whose naming rules a name follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Dialect {
    /// IOS, IOS-XE, the ASA and FTD.
    Ios,
    Nxos,
    Iosxr,
    Eos,
    Comware,
    Huawei,
    Junos,
    Panos,
    Fortios,
    Routeros,
    ArubaCx,
    /// ProCurve, AOS-S.
    Procurve,
    /// Ruckus (Brocade) FastIron, the ICX switches.
    Fastiron,
    /// Linux and what runs on it: Cumulus, SONiC, VyOS, EdgeOS, a server.
    Linux,
    /// No rules known: the generic spelling (`super::canonical`).
    Other,
}

impl Dialect {
    /// From the catalog's OS name.
    pub fn of(os: Option<&str>) -> Dialect {
        use Dialect::*;
        match os.unwrap_or("").trim().to_ascii_lowercase().as_str() {
            "cisco_ios" | "cisco_xe" | "cisco_asa" | "cisco_ftd" | "cisco_s300" => Ios,
            "cisco_nxos" => Nxos,
            "cisco_iosxr" | "cisco_xr" => Iosxr,
            "arista_eos" => Eos,
            "hpe_comware" | "hp_comware" => Comware,
            "huawei_vrp" | "huawei" => Huawei,
            "juniper_junos" | "junos" => Junos,
            "panos" | "paloalto_panos" => Panos,
            "fortios" | "fortiswitch" => Fortios,
            "mikrotik_routeros" => Routeros,
            "aoscx" | "aruba_aoscx" => ArubaCx,
            "aoss" | "hp_procurve" => Procurve,
            "ruckus_icx" | "ruckus_fastiron" | "brocade_fastiron" => Fastiron,
            "cumulus" | "cumulus_nvue" | "sonic" | "vyos" | "ubiquiti_edgeos" | "linux" => Linux,
            _ => Other,
        }
    }

    /// From the platform or system description a neighbour advertises,
    /// for a device nobody collected.
    pub fn from_platform(text: &str) -> Dialect {
        use Dialect::*;
        let t = text.to_ascii_lowercase();
        let has = |w: &[&str]| w.iter().any(|x| t.contains(x));
        if has(&["nx-os", "nexus", "n9k", "n7k", "n5k", "n3k"]) {
            Nxos
        } else if has(&["ios-xr", "ios xr", "asr9k", "ncs-5", "ncs-55"]) {
            Iosxr
        } else if has(&["cisco"]) {
            Ios
        } else if has(&["arista"]) {
            Eos
        } else if has(&["juniper", "junos"]) {
            Junos
        } else if has(&["huawei"]) {
            Huawei
        } else if has(&["h3c", "comware"]) {
            Comware
        } else if has(&["palo alto", "pan-os", "panos"]) {
            Panos
        } else if has(&["fortigate", "fortiswitch", "fortios"]) {
            Fortios
        } else if has(&["mikrotik", "routeros"]) {
            Routeros
        } else if has(&["arubaos-cx", "aruba cx", "aos-cx"]) {
            ArubaCx
        } else if has(&["procurve", "arubaos-switch", "aos-s"]) {
            Procurve
        } else if has(&["ruckus", "fastiron", "ironware", "brocade icx"]) {
            Fastiron
        } else if has(&["linux", "cumulus", "sonic", "vyos", "edgeos"]) {
            Linux
        } else {
            Other
        }
    }

    /// Whether the OS tells `Port1` from `port1`.
    pub fn case_sensitive(self) -> bool {
        matches!(self, Dialect::Fortios | Dialect::Routeros | Dialect::Linux)
    }

    fn cisco_like(self) -> bool {
        matches!(
            self,
            Dialect::Ios | Dialect::Nxos | Dialect::Iosxr | Dialect::Eos
        )
    }
}

/// What a port is, whatever it is called.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    Ethernet,
    Aggregate,
    Vlan,
    Loopback,
    Tunnel,
    Management,
    Other,
}

/// One interface type of one OS: its long form, the other spellings of it,
/// what it is and its speed in Mb/s where the type says.
struct Kind {
    long: &'static str,
    forms: &'static [&'static str],
    class: Class,
    speed: Option<u32>,
}

const fn k(
    long: &'static str,
    forms: &'static [&'static str],
    class: Class,
    speed: Option<u32>,
) -> Kind {
    Kind {
        long,
        forms,
        class,
        speed,
    }
}

use Class::*;

/// Types netutils' table does not have, per Cisco-like OS: IOS-XR's
/// bundles and management port, EOS's VXLAN interface, the mGig port
/// written out in full (its abbreviation is left alone: netutils gives
/// `Fi` to FiftyGigabitEthernet).
const IOS_EXTRA: &[Kind] = &[k("FiveGigabitEthernet", &[], Ethernet, Some(5000))];
const IOSXR_EXTRA: &[Kind] = &[
    k("Bundle-Ether", &["BE"], Aggregate, None),
    k("MgmtEth", &["Mg"], Management, None),
    k("tunnel-ip", &["ti"], Tunnel, None),
];
const EOS_EXTRA: &[Kind] = &[k("Vxlan", &["Vx"], Tunnel, None)];

/// Spellings Cisco's own output uses that netutils' table lacks, as
/// (spelling, the table's long form): IOS and NX-OS write `Vlan10`.
const CISCO_WRITTEN: &[(&str, &str)] = &[("Vlan", "VLAN")];

const COMWARE: &[Kind] = &[
    k("GigabitEthernet", &["GE"], Ethernet, Some(1000)),
    k("Ten-GigabitEthernet", &["XGE"], Ethernet, Some(10_000)),
    k("Twenty-FiveGigE", &["WGE"], Ethernet, Some(25_000)),
    k("FortyGigE", &["FGE"], Ethernet, Some(40_000)),
    k("HundredGigE", &["HGE"], Ethernet, Some(100_000)),
    k("M-GigabitEthernet", &["MGE"], Management, Some(1000)),
    k("Ethernet", &["Eth"], Ethernet, Some(100)),
    k("Bridge-Aggregation", &["BAGG"], Aggregate, None),
    k("Route-Aggregation", &["RAGG"], Aggregate, None),
    k("Vlan-interface", &["Vlan-int", "Vlan"], Vlan, None),
    k("LoopBack", &["Loop"], Loopback, None),
    k("Tunnel", &["Tun"], Tunnel, None),
];

/// Huawei's `XGE` is XGigabitEthernet where Comware's is Ten-GigabitEthernet.
const HUAWEI: &[Kind] = &[
    k("GigabitEthernet", &["GE"], Ethernet, Some(1000)),
    k("XGigabitEthernet", &["XGE"], Ethernet, Some(10_000)),
    k("25GE", &[], Ethernet, Some(25_000)),
    k("40GE", &[], Ethernet, Some(40_000)),
    k("100GE", &[], Ethernet, Some(100_000)),
    k("400GE", &[], Ethernet, Some(400_000)),
    k("MultiGE", &[], Ethernet, None),
    k("Ethernet", &["Eth"], Ethernet, Some(100)),
    k("Eth-Trunk", &[], Aggregate, None),
    k("Vlanif", &[], Vlan, None),
    k("LoopBack", &["Loop"], Loopback, None),
    k("MEth", &[], Management, None),
    k("Tunnel", &["Tun"], Tunnel, None),
];

/// Junos: a type, a dash and FPC/PIC/port for the physical ones, a
/// `.unit` for the logical interface, `:channel` for a channelised port.
const JUNOS: &[Kind] = &[
    k("fe", &[], Ethernet, Some(100)),
    k("ge", &[], Ethernet, Some(1000)),
    k("mge", &[], Ethernet, None),
    k("xe", &[], Ethernet, Some(10_000)),
    k("et", &[], Ethernet, None),
    k("ae", &[], Aggregate, None),
    k("reth", &[], Aggregate, None),
    k("irb", &[], Vlan, None),
    k("vlan", &[], Vlan, None),
    k("lo", &[], Loopback, None),
    k("st", &[], Tunnel, None),
    k("gr", &[], Tunnel, None),
    k("ip", &[], Tunnel, None),
    k("lt", &[], Tunnel, None),
    k("vtep", &[], Tunnel, None),
    k("me", &[], Management, None),
    k("fxp", &[], Management, None),
    k("em", &[], Management, None),
    k("vme", &[], Management, None),
];

const PANOS: &[Kind] = &[
    k("ethernet", &[], Ethernet, None),
    k("ae", &[], Aggregate, None),
    k("tunnel", &[], Tunnel, None),
    k("loopback", &[], Loopback, None),
    k("vlan", &[], Vlan, None),
    k("management", &["mgmt"], Management, None),
];

/// FortiOS names physical ports by their faceplate (`port1`, `internal1`,
/// `wan1`, `x1`, `dmz`); an aggregate, a VLAN or a zone is named freely,
/// and nothing in the name says which.
const FORTIOS: &[Kind] = &[
    k("port", &[], Ethernet, None),
    k("internal", &[], Ethernet, None),
    k("wan", &[], Ethernet, None),
    k("lan", &[], Ethernet, None),
    k("dmz", &[], Ethernet, None),
    k("x", &[], Ethernet, Some(10_000)),
    k("ha", &[], Ethernet, None),
    k("mgmt", &[], Management, None),
];

const ROUTEROS: &[Kind] = &[
    k("ether", &[], Ethernet, None),
    k("sfp", &[], Ethernet, None),
    k("sfp-sfpplus", &[], Ethernet, Some(10_000)),
    k("combo", &[], Ethernet, None),
    k("bond", &[], Aggregate, None),
    k("vlan", &[], Vlan, None),
    k("lo", &[], Loopback, None),
];

const ARUBACX: &[Kind] = &[
    k("lag", &[], Aggregate, None),
    k("vlan", &[], Vlan, None),
    k("loopback", &[], Loopback, None),
    k("vxlan", &[], Tunnel, None),
    k("tunnel", &[], Tunnel, None),
    k("mgmt", &[], Management, None),
];

const PROCURVE: &[Kind] = &[
    k("Trk", &[], Aggregate, None),
    k("vlan", &[], Vlan, None),
    k("lo", &[], Loopback, None),
];

/// FastIron's types other than an Ethernet port, which it names by its
/// unit/module/port alone (see `fastiron_port`).
const FASTIRON: &[Kind] = &[
    k("ve", &[], Vlan, None),
    k("lag", &[], Aggregate, None),
    k("loopback", &["lb"], Loopback, None),
    k("tunnel", &["tn"], Tunnel, None),
    k("management", &["mgmt"], Management, None),
];

/// A FastIron Ethernet port in any of its spellings, as the port's
/// unit/module/port and the speed its word says: `show interfaces` writes
/// `GigabitEthernet1/1/1` and `10GigabitEthernet1/2/1`, the brief listing,
/// LLDP's local port and the MAC table `1/1/1`, the configuration
/// `ethernet 1/1/1` or `ethe 1/1/1`. From Ruckus's FastIron command
/// references and ntc-templates' FastIron captures.
fn fastiron_port(text: &str) -> Option<(&str, Option<u32>)> {
    let lead = text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let (speed, rest) = text.split_at(lead);
    let lower = rest.to_ascii_lowercase();
    let mut word_speed = None;
    let mut cut = 0;
    for (w, sp) in [
        ("gigabitethernet", Some(1_000)),
        ("fastethernet", Some(100)),
        ("ethernet", None),
        ("ethe", None),
        ("eth", None),
    ] {
        if lower.starts_with(w) {
            cut = w.len();
            word_speed = sp;
            break;
        }
    }
    if cut == 0 && !speed.is_empty() {
        // A bare `1/1/1`: the digits were the path.
        return text.contains('/').then_some((text, None));
    }
    let path = rest[cut..].trim_start();
    if !path.starts_with(|c: char| c.is_ascii_digit()) || (cut == 0 && !path.contains('/')) {
        return None;
    }
    let speed = match (speed.parse::<u32>().ok(), word_speed) {
        (Some(n), Some(1_000)) => Some(n * 1_000),
        (_, s) => s,
    };
    Some((path, speed))
}

const LINUX: &[Kind] = &[
    k("eth", &[], Ethernet, None),
    k("ens", &[], Ethernet, None),
    k("enp", &[], Ethernet, None),
    k("eno", &[], Ethernet, None),
    k("swp", &[], Ethernet, None),
    k("Ethernet", &[], Ethernet, None),
    k("bond", &[], Aggregate, None),
    k("team", &[], Aggregate, None),
    k("PortChannel", &[], Aggregate, None),
    k("br", &[], Other, None),
    k("vlan", &[], Vlan, None),
    k("Vlan", &[], Vlan, None),
    k("lo", &[], Loopback, None),
    k("tun", &[], Tunnel, None),
    k("gre", &[], Tunnel, None),
    k("vxlan", &[], Tunnel, None),
];

/// Class and speed of a type in netutils' table, by its long form.
fn cisco_class(long: &str) -> (Class, Option<u32>) {
    match long {
        "FastEthernet" => (Ethernet, Some(100)),
        "GigabitEthernet" | "AppGigabitEthernet" | "Wlan-GigabitEthernet" => (Ethernet, Some(1000)),
        "TwoGigabitEthernet" => (Ethernet, Some(2500)),
        "FiveGigabitEthernet" => (Ethernet, Some(5000)),
        "TenGigabitEthernet" => (Ethernet, Some(10_000)),
        "TwentyFiveGigE" => (Ethernet, Some(25_000)),
        "FortyGigabitEthernet" => (Ethernet, Some(40_000)),
        "FiftyGigabitEthernet" => (Ethernet, Some(50_000)),
        "HundredGigabitEthernet" => (Ethernet, Some(100_000)),
        "TwoHundredGigabitEthernet" => (Ethernet, Some(200_000)),
        "FourHundredGigabitEthernet" => (Ethernet, Some(400_000)),
        "Ethernet" => (Ethernet, None),
        "Port-channel" => (Aggregate, None),
        "VLAN" | "Bdi" | "BVI" => (Vlan, None),
        "Loopback" => (Loopback, None),
        "Tunnel" | "nve" | "Virtual-Access" | "Virtual-Template" | "Dialer" => (Tunnel, None),
        "Management" => (Management, None),
        _ => (Other, None),
    }
}

/// One interface name, taken apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IfName {
    pub dialect: Dialect,
    /// The type in its long form (`GigabitEthernet`, `ge`, `Eth-Trunk`),
    /// or the name's own leading word where the OS has no such type; empty
    /// for a bare number (`1/1/1` on AOS-CX, `24` on ProCurve).
    pub kind: String,
    pub class: Class,
    /// Mb/s, where the type says.
    pub speed: Option<u32>,
    /// `1/0/1`, `0/0/0`, `A1`.
    pub path: String,
    /// The sub-interface or logical unit: `100` of `Gi0/0.100`, `0` of `ge-0/0/1.0`.
    pub sub: Option<String>,
    /// The channel of a channelised port: `1` of `xe-0/0/0:1`.
    pub channel: Option<String>,
    /// As it was written.
    pub original: String,
    /// What joins the type to the path: `-` on Junos's physical ports,
    /// `.` on PAN-OS's tunnels, loopbacks and VLANs.
    joiner: &'static str,
    /// The spellings of the type, long form first.
    spellings: Vec<String>,
}

/// The leading word and the numbers after it. The word runs to the first
/// digit, as netutils splits a name, except that IOS-XR's
/// `MgmtEth0/RP0/CPU0/0` keeps its letters in the path and Huawei's
/// `40GE1/0/1` keeps its leading speed in the word.
fn split(name: &str) -> (&str, &str) {
    let lead = name.len() - name.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let lead = if name[lead..].starts_with(|c: char| c.is_ascii_alphabetic()) {
        lead
    } else {
        0
    };
    let end = name[lead..]
        .find(|c: char| c.is_ascii_digit())
        .map(|i| i + lead)
        .unwrap_or(name.len());
    // `irb.10`, `tunnel.1`: the dot is the number's, not the word's.
    let head = name[..end].trim_end_matches([' ', '.', ':', '/']);
    (head, name[head.len()..].trim_start())
}

/// `1/0/1.100:2` → path, sub-unit, channel.
fn numbers(tail: &str) -> (String, Option<String>, Option<String>) {
    let (rest, channel) = match tail.rsplit_once(':') {
        Some((r, c)) if !c.is_empty() && c.chars().all(|x| x.is_ascii_digit()) => {
            (r, Some(c.to_string()))
        }
        _ => (tail, None),
    };
    let (path, sub) = match rest.rsplit_once('.') {
        Some((p, s)) if !s.is_empty() && s.chars().all(|x| x.is_ascii_digit()) => {
            (p, Some(s.to_string()))
        }
        _ => (rest, None),
    };
    // A channel can sit before the unit: `xe-0/0/0:1.0`.
    let (path, channel) = match (channel, path.rsplit_once(':')) {
        (None, Some((p, c))) if !c.is_empty() && c.chars().all(|x| x.is_ascii_digit()) => {
            (p, Some(c.to_string()))
        }
        (c, _) => (path, c),
    };
    (path.to_string(), sub, channel)
}

fn table(d: Dialect) -> &'static [Kind] {
    match d {
        Dialect::Ios => IOS_EXTRA,
        Dialect::Iosxr => IOSXR_EXTRA,
        Dialect::Eos => EOS_EXTRA,
        Dialect::Comware => COMWARE,
        Dialect::Huawei => HUAWEI,
        Dialect::Junos => JUNOS,
        Dialect::Panos => PANOS,
        Dialect::Fortios => FORTIOS,
        Dialect::Routeros => ROUTEROS,
        Dialect::ArubaCx => ARUBACX,
        Dialect::Procurve => PROCURVE,
        Dialect::Fastiron => FASTIRON,
        Dialect::Linux => LINUX,
        Dialect::Nxos | Dialect::Other => &[],
    }
}

/// The type a leading word names in this OS: (long form, its spellings, class, speed).
fn kind_of(d: Dialect, head: &str) -> Option<(String, Vec<String>, Class, Option<u32>)> {
    let eq = |a: &str, b: &str| {
        if d.case_sensitive() {
            a == b
        } else {
            a.eq_ignore_ascii_case(b)
        }
    };
    for kd in table(d) {
        if eq(kd.long, head) || kd.forms.iter().any(|f| eq(f, head)) {
            let mut sp: Vec<String> = vec![kd.long.to_string()];
            sp.extend(kd.forms.iter().map(|f| f.to_string()));
            return Some((kd.long.to_string(), sp, kd.class, kd.speed));
        }
    }
    if d.cisco_like() {
        // Exactly as netutils looks it up; then a long form in any case,
        // which is no abbreviation and so cannot fall into one of its traps.
        // netutils' preferred short forms are spellings too (`FH` for
        // FourHundredGigabitEthernet is in no other list).
        let all = || {
            BASE_INTERFACES
                .iter()
                .copied()
                .chain(CISCO_WRITTEN.iter().copied())
                .chain(REVERSE_MAPPING.iter().map(|(l, s)| (*s, *l)))
        };
        let long = all()
            .find(|(s, _)| *s == head)
            .map(|(_, l)| l)
            .or_else(|| all().map(|(_, l)| l).find(|l| l.eq_ignore_ascii_case(head)))?;
        let mut sp: Vec<String> = vec![long.to_string()];
        for (s, l) in all() {
            if l == long && s != long && !s.contains('_') && !sp.iter().any(|x| x == s) {
                sp.push(s.to_string());
            }
        }
        let (class, speed) = cisco_class(long);
        return Some((long.to_string(), sp, class, speed));
    }
    None
}

/// Parse `name` by the rules of `d`.
pub fn parse(d: Dialect, name: &str) -> IfName {
    let original = name.trim().to_string();
    let mut text = original.as_str();
    // RouterOS writes a bridge port as `bridge/ether1`.
    if d == Dialect::Routeros {
        if let Some((_, p)) = text.rsplit_once('/') {
            text = p;
        }
    }
    let bare = |path: String, d: Dialect| IfName {
        dialect: d,
        kind: String::new(),
        class: Ethernet,
        speed: None,
        path,
        sub: None,
        channel: None,
        original: original.clone(),
        joiner: "",
        spellings: vec![String::new()],
    };
    // AOS-CX's member/slot/port and ProCurve's `24`, `A1`, `1/A1`.
    if matches!(d, Dialect::ArubaCx | Dialect::Procurve)
        && text.starts_with(|c: char| {
            c.is_ascii_digit()
                || (d == Dialect::Procurve
                    && c.is_ascii_alphabetic()
                    && text.len() > 1
                    && text[1..].chars().all(|x| x.is_ascii_digit()))
        })
    {
        let (path, sub, channel) = numbers(text);
        let path = if d == Dialect::Procurve {
            path.to_ascii_uppercase()
        } else {
            path
        };
        return IfName {
            sub,
            channel,
            ..bare(path, d)
        };
    }
    if d == Dialect::Fastiron {
        if let Some((path, speed)) = fastiron_port(text) {
            let (path, sub, channel) = numbers(path);
            return IfName {
                sub,
                channel,
                speed,
                ..bare(path, d)
            };
        }
    }
    let (head, tail) = split(text);
    // Junos and RouterOS put a dash between type and number (`ge-0/0/1`,
    // `sfp-sfpplus1` has one inside its type).
    let (head_word, joiner) = match head.strip_suffix('-') {
        Some(h) if d == Dialect::Junos => (h, "-"),
        _ => (head, ""),
    };
    let (mut path, mut sub, channel) = numbers(tail);
    let (kind, spellings, class, speed) = match kind_of(d, head_word) {
        Some((long, sp, class, speed)) => (long, sp, class, speed),
        None => {
            // Linux's predictable names (`enp0s3`, `ens192`) are a known
            // prefix and free text after it: the class from the prefix.
            let class = if d == Dialect::Linux {
                table(d)
                    .iter()
                    .find(|kd| head_word.starts_with(kd.long))
                    .map(|kd| kd.class)
                    .unwrap_or(Other)
            } else {
                Other
            };
            (
                head_word.to_string(),
                vec![head_word.to_string()],
                class,
                None,
            )
        }
    };
    // PAN-OS numbers its tunnels, loopbacks and VLANs after a dot.
    let mut joiner = joiner;
    if d == Dialect::Panos && path.is_empty() && matches!(class, Tunnel | Loopback | Vlan) {
        if let Some(s) = sub.take() {
            path = s;
            joiner = ".";
        }
    }
    IfName {
        dialect: d,
        kind,
        class,
        speed,
        path,
        sub,
        channel,
        original,
        joiner,
        spellings,
    }
}

impl IfName {
    fn numbers(&self, with_sub: bool) -> String {
        let mut s = format!("{}{}", self.joiner, self.path);
        if let Some(c) = &self.channel {
            s.push(':');
            s.push_str(c);
        }
        if with_sub {
            if let Some(u) = &self.sub {
                s.push('.');
                s.push_str(u);
            }
        }
        s
    }

    /// The long form: `XGE1/0/1` on Comware → `Ten-GigabitEthernet1/0/1`.
    pub fn long(&self) -> String {
        format!("{}{}", self.kind, self.numbers(true))
    }

    /// The physical port a logical interface rides on: `ge-0/0/1.0` →
    /// `ge-0/0/1`, `ethernet1/1.100` → `ethernet1/1`.
    pub fn physical(&self) -> IfName {
        IfName {
            sub: None,
            ..self.clone()
        }
    }

    /// Every spelling the OS is known to use for this interface, the long
    /// form first. Junos's unit 0 is written with and without its `.0`.
    pub fn forms(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut push = |s: String| {
            if !s.is_empty() && !out.contains(&s) {
                out.push(s);
            }
        };
        let tails: Vec<String> = if self.dialect == Dialect::Junos
            && matches!(self.class, Ethernet | Aggregate)
            && matches!(self.sub.as_deref(), None | Some("0"))
        {
            vec![self.numbers(false), format!("{}.0", self.numbers(false))]
        } else {
            vec![self.numbers(true)]
        };
        for sp in &self.spellings {
            for t in &tails {
                push(format!("{sp}{t}"));
            }
        }
        // RouterOS's neighbour table names a bridged port through its
        // bridge, `bridge/ether1` (the default bridge's name).
        if self.dialect == Dialect::Routeros && matches!(self.class, Ethernet | Aggregate) {
            push(format!("bridge/{}", self.long()));
            if self.original.contains('/') {
                push(self.original.clone());
            }
        }
        if self.dialect == Dialect::Other {
            push(super::canonical(&self.original));
            push(super::short(&self.original));
        }
        out
    }

    /// Equal for two spellings of one interface under this OS's rules.
    /// Junos's unit 0 is its physical port, as the generic key has it.
    pub fn key(&self) -> String {
        if self.dialect == Dialect::Other {
            return super::key(&self.original);
        }
        let with_sub = !(self.dialect == Dialect::Junos && self.sub.as_deref() == Some("0"));
        self.fold(format!("{}{}", self.kind, self.numbers(with_sub)))
    }

    /// Equal for every logical interface of one physical port: what a cable
    /// plugs into.
    pub fn physical_key(&self) -> String {
        if self.dialect == Dialect::Other {
            return super::key(self.original.split('.').next().unwrap_or(&self.original));
        }
        self.fold(format!("{}{}", self.kind, self.numbers(false)))
    }

    fn fold(&self, s: String) -> String {
        let s = s.replace(' ', "");
        if self.dialect.case_sensitive() {
            s
        } else {
            s.to_ascii_lowercase()
        }
    }
}

/// Every spelling of `name` under `d`'s rules.
pub fn forms(d: Dialect, name: &str) -> Vec<String> {
    parse(d, name).forms()
}

/// The long form a device of this OS writes. For a Cisco-like OS the
/// generic long form is kept where it names the same interface, so
/// IOS-XE's `HundredGigE1/0/49` stays as the device writes it; where it
/// does not (`PO1/0` is POS, not a Port-channel), the table's is used.
pub fn canonical_in(d: Dialect, name: &str) -> String {
    let p = parse(d, name);
    match d {
        Dialect::Other => super::canonical(name),
        _ if d.cisco_like() => {
            let generic = super::canonical(name);
            if (p.class == Other && p.kind == split(name.trim()).0)
                || parse(d, &generic).key() == p.key()
            {
                generic
            } else {
                p.long()
            }
        }
        Dialect::Routeros => p
            .original
            .rsplit('/')
            .next()
            .unwrap_or(&p.original)
            .to_string(),
        _ if p.class == Other && !p.kind.is_empty() => p.original,
        // A FastIron port keeps the spelling it was given: every one of
        // them is the same port's key.
        Dialect::Fastiron if p.kind.is_empty() => p.original,
        _ => p.long(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One interface per entry: the spellings the OS writes for it, every
    /// one of which must be generated from any other, and spellings that
    /// are only read (a case the OS ignores). Each entry is a different
    /// interface from every other entry of its OS.
    struct Golden {
        d: Dialect,
        written: &'static [&'static str],
        read: &'static [&'static str],
    }

    const fn g(
        d: Dialect,
        written: &'static [&'static str],
        read: &'static [&'static str],
    ) -> Golden {
        Golden { d, written, read }
    }

    use Dialect::*;

    const GOLDEN: &[Golden] = &[
        g(
            Ios,
            &[
                "GigabitEthernet1/0/1",
                "Gi1/0/1",
                "gi1/0/1",
                "GE1/0/1",
                "Gig1/0/1",
                "GigE1/0/1",
            ],
            &["gigabitethernet1/0/1", "Gig 1/0/1"],
        ),
        g(Ios, &["GigabitEthernet1/0/10", "Gi1/0/10"], &[]),
        g(Ios, &["TwoGigabitEthernet1/0/1", "Tw1/0/1"], &[]),
        g(Ios, &["TwentyFiveGigE1/0/1", "Twe1/0/1"], &[]),
        g(
            Ios,
            &[
                "Port-channel1",
                "Po1",
                "po1",
                "Port-Channel1",
                "PortChannel1",
            ],
            &[],
        ),
        g(Ios, &["POS1", "PO1"], &[]),
        g(
            Ios,
            &["FortyGigabitEthernet1/1/1", "Fo1/1/1", "FO1/1/1"],
            &[],
        ),
        g(Ios, &["FiftyGigabitEthernet1/1/1", "Fi1/1/1"], &[]),
        g(
            Ios,
            &[
                "HundredGigabitEthernet1/0/49",
                "HundredGigE1/0/49",
                "Hu1/0/49",
            ],
            &[],
        ),
        g(
            Ios,
            &["TenGigabitEthernet1/1/1", "Te1/1/1", "TenGigE1/1/1"],
            &[],
        ),
        g(
            Ios,
            &[
                "FourHundredGigabitEthernet1/0/1",
                "FourHundredGigE1/0/1",
                "FH1/0/1",
                "F1/0/1",
            ],
            &[],
        ),
        g(Ios, &["VLAN10", "Vlan10", "Vl10"], &[]),
        g(Ios, &["GigabitEthernet0/0.100", "Gi0/0.100"], &[]),
        g(Ios, &["GigabitEthernet0/0", "Gi0/0"], &[]),
        g(Nxos, &["Ethernet1/1", "Eth1/1", "Et1/1"], &["ethernet1/1"]),
        g(Nxos, &["Ethernet1/1/1", "Eth1/1/1"], &[]),
        g(Nxos, &["Port-channel10", "port-channel10", "Po10"], &[]),
        g(Nxos, &["Management0", "mgmt0"], &[]),
        g(Iosxr, &["GigabitEthernet0/0/0/0", "Gi0/0/0/0"], &[]),
        g(
            Iosxr,
            &["TenGigabitEthernet0/0/0/1", "TenGigE0/0/0/1", "Te0/0/0/1"],
            &[],
        ),
        g(Iosxr, &["Bundle-Ether1", "BE1"], &["bundle-ether1"]),
        g(Iosxr, &["MgmtEth0/RP0/CPU0/0", "Mg0/RP0/CPU0/0"], &[]),
        g(Eos, &["Ethernet1", "Et1"], &[]),
        g(Eos, &["Ethernet49/1", "Et49/1"], &[]),
        g(Eos, &["Port-channel10", "Port-Channel10", "Po10"], &[]),
        g(Eos, &["Vxlan1", "Vx1"], &[]),
        g(
            Comware,
            &["GigabitEthernet1/0/1", "GE1/0/1"],
            &["gigabitethernet1/0/1"],
        ),
        g(Comware, &["Ten-GigabitEthernet1/0/49", "XGE1/0/49"], &[]),
        g(Comware, &["FortyGigE1/0/53", "FGE1/0/53"], &[]),
        g(Comware, &["HundredGigE1/0/1", "HGE1/0/1"], &[]),
        g(Comware, &["Bridge-Aggregation1", "BAGG1"], &[]),
        g(Comware, &["Vlan-interface10", "Vlan-int10", "Vlan10"], &[]),
        g(Huawei, &["GigabitEthernet0/0/1", "GE0/0/1"], &[]),
        g(Huawei, &["XGigabitEthernet0/0/1", "XGE0/0/1"], &[]),
        g(Huawei, &["40GE1/0/1"], &[]),
        g(Huawei, &["100GE1/0/1"], &[]),
        g(Huawei, &["Eth-Trunk1"], &["eth-trunk1"]),
        g(Huawei, &["Vlanif10"], &[]),
        g(Huawei, &["MEth0/0/1"], &[]),
        g(
            Junos,
            &["ge-0/0/1", "ge-0/0/1.0"],
            &["Ge-0/0/1", "GE-0/0/1.0"],
        ),
        g(Junos, &["ge-0/0/1.100"], &[]),
        g(Junos, &["xe-0/0/0"], &[]),
        g(Junos, &["xe-0/0/0:1", "xe-0/0/0:1.0"], &[]),
        g(Junos, &["ae0", "ae0.0"], &[]),
        g(Junos, &["irb.10"], &[]),
        g(Panos, &["ethernet1/1"], &["Ethernet1/1"]),
        g(Panos, &["ethernet1/1.100"], &[]),
        g(Panos, &["ae1"], &[]),
        g(Panos, &["tunnel.1"], &[]),
        g(Panos, &["loopback.1"], &[]),
        g(Panos, &["management", "mgmt"], &[]),
        g(Fortios, &["port1"], &[]),
        g(Fortios, &["Port1"], &[]),
        g(Fortios, &["LAG-core"], &[]),
        g(Fortios, &["internal1"], &[]),
        g(Fortios, &["x1"], &[]),
        g(Routeros, &["ether1", "bridge/ether1"], &[]),
        g(Routeros, &["sfp-sfpplus1"], &[]),
        g(ArubaCx, &["1/1/1"], &[]),
        g(ArubaCx, &["lag1"], &["LAG1"]),
        g(ArubaCx, &["vlan10"], &[]),
        g(Procurve, &["A1"], &["a1"]),
        g(Procurve, &["24"], &[]),
        g(Procurve, &["1/A1"], &[]),
        g(Procurve, &["Trk1"], &["trk1"]),
        g(
            Fastiron,
            &["1/2/1"],
            &["10GigabitEthernet1/2/1", "ethernet 1/2/1", "ethe 1/2/1"],
        ),
        g(Fastiron, &["1/1/1"], &["GigabitEthernet1/1/1"]),
        g(Fastiron, &["ve99"], &["Ve99", "VE99"]),
        g(Fastiron, &["lag1"], &[]),
        g(Fastiron, &["management1"], &["mgmt1"]),
        g(Linux, &["eth0"], &[]),
        g(Linux, &["Eth0"], &[]),
        g(Linux, &["eth1.100"], &[]),
        g(Linux, &["bond0"], &[]),
        g(Linux, &["swp1"], &[]),
    ];

    /// Every form of every golden interface is generated from any of its
    /// spellings, parses back to the same interface, and is never another
    /// golden interface of the same OS.
    #[test]
    fn every_form_round_trips_per_os() {
        for e in GOLDEN {
            let want = parse(e.d, e.written[0]).key();
            for s in e.written.iter().chain(e.read) {
                assert_eq!(
                    parse(e.d, s).key(),
                    want,
                    "{:?} {s} is {}",
                    e.d,
                    e.written[0]
                );
                let generated = forms(e.d, s);
                for w in e.written {
                    assert!(
                        generated.contains(&w.to_string()),
                        "{:?}: {w} is not among the forms of {s}: {generated:?}",
                        e.d
                    );
                }
                for f in &generated {
                    assert_eq!(
                        parse(e.d, f).key(),
                        want,
                        "{:?}: the form {f} of {s} does not parse back",
                        e.d
                    );
                }
            }
            for other in GOLDEN.iter().filter(|o| o.d == e.d && !std::ptr::eq(*o, e)) {
                assert_ne!(
                    parse(e.d, other.written[0]).key(),
                    want,
                    "{:?}: {} and {} are two interfaces",
                    e.d,
                    e.written[0],
                    other.written[0]
                );
            }
        }
        // Every OS with rules of its own has entries.
        for d in [
            Ios, Nxos, Iosxr, Eos, Comware, Huawei, Junos, Panos, Fortios, Routeros, ArubaCx,
            Procurve, Fastiron, Linux,
        ] {
            assert!(GOLDEN.iter().any(|e| e.d == d), "{d:?} has no golden names");
        }
    }

    /// netutils' traps, each pair two different types.
    #[test]
    fn the_traps_stay_two_types() {
        assert_eq!(parse(Ios, "Po1").class, Class::Aggregate);
        assert_eq!(parse(Ios, "PO1").kind, "POS");
        assert_eq!(
            (parse(Ios, "Tw1/0/1").speed, parse(Ios, "Twe1/0/1").speed),
            (Some(2500), Some(25_000))
        );
        assert_eq!(
            (parse(Ios, "Fo1/1/1").speed, parse(Ios, "Fi1/1/1").speed),
            (Some(40_000), Some(50_000))
        );
        // `XGE` is ten-gigabit on both, under two different long forms.
        assert_eq!(
            parse(Comware, "XGE1/0/1").long(),
            "Ten-GigabitEthernet1/0/1"
        );
        assert_eq!(parse(Huawei, "XGE1/0/1").long(), "XGigabitEthernet1/0/1");
        assert_eq!(
            (
                parse(Comware, "XGE1/0/1").speed,
                parse(Huawei, "XGE1/0/1").speed
            ),
            (Some(10_000), Some(10_000))
        );
        // A single letter is a type only where netutils says so, and only
        // on a Cisco: ProCurve's `A1` is a port.
        assert_eq!(parse(Procurve, "A1").path, "A1");
        assert_eq!(parse(Procurve, "A1").kind, "");
    }

    #[test]
    fn a_name_comes_apart_into_type_path_unit_and_channel() {
        let n = parse(Junos, "xe-0/0/0:1.0");
        assert_eq!(
            (
                n.kind.as_str(),
                n.path.as_str(),
                n.sub.as_deref(),
                n.channel.as_deref(),
                n.class
            ),
            ("xe", "0/0/0", Some("0"), Some("1"), Class::Ethernet)
        );
        let n = parse(Ios, "GigabitEthernet0/0.100");
        assert_eq!((n.path.as_str(), n.sub.as_deref()), ("0/0", Some("100")));
        assert_eq!(n.physical().key(), parse(Ios, "Gi0/0").key());
        assert_eq!(
            parse(Junos, "ge-0/0/1.100").physical_key(),
            parse(Junos, "ge-0/0/1").key()
        );
        assert_eq!(
            parse(Panos, "ethernet1/1.100").physical_key(),
            parse(Panos, "ethernet1/1").key()
        );
        assert_eq!(parse(Panos, "tunnel.1").class, Class::Tunnel);
        assert_eq!(parse(Iosxr, "MgmtEth0/RP0/CPU0/0").path, "0/RP0/CPU0/0");
        assert_eq!(parse(Huawei, "40GE1/0/1").kind, "40GE");
        assert_eq!(
            parse(Fortios, "LAG-core").class,
            Class::Other,
            "a FortiOS aggregate's name is free text"
        );
        assert_eq!(parse(Linux, "enp0s3").class, Class::Ethernet);
        assert_eq!(parse(Routeros, "bridge/ether1").key(), "ether1");
    }

    #[test]
    fn the_long_form_is_the_one_the_device_writes() {
        assert_eq!(canonical_in(Ios, "Gi1/0/1"), "GigabitEthernet1/0/1");
        assert_eq!(canonical_in(Ios, "Hu1/0/49"), "HundredGigE1/0/49");
        assert_eq!(canonical_in(Ios, "PO1/0"), "POS1/0");
        assert_eq!(
            canonical_in(Comware, "XGE1/0/49"),
            "Ten-GigabitEthernet1/0/49"
        );
        assert_eq!(canonical_in(Huawei, "GE0/0/1"), "GigabitEthernet0/0/1");
        assert_eq!(canonical_in(Junos, "Ge-0/0/1"), "ge-0/0/1");
        assert_eq!(canonical_in(Routeros, "bridge/ether3"), "ether3");
        assert_eq!(canonical_in(Fortios, "LAG-core"), "LAG-core");
        assert_eq!(canonical_in(Procurve, "a1"), "A1");
        assert_eq!(
            canonical_in(Fastiron, "10GigabitEthernet1/2/1"),
            "10GigabitEthernet1/2/1"
        );
        assert_eq!(canonical_in(Fastiron, "1/2/1"), "1/2/1");
        assert_eq!(
            parse(Fastiron, "10GigabitEthernet1/2/1").speed,
            Some(10_000)
        );
    }

    #[test]
    fn the_os_is_known_by_its_catalog_name_or_its_platform() {
        assert_eq!(Dialect::of(Some("hpe_comware")), Comware);
        assert_eq!(Dialect::of(Some("juniper_junos")), Junos);
        assert_eq!(Dialect::of(None), Dialect::Other);
        assert_eq!(Dialect::from_platform("cisco WS-C3850-48P"), Ios);
        assert_eq!(
            Dialect::from_platform("Huawei Versatile Routing Platform Software"),
            Huawei
        );
        assert_eq!(
            Dialect::from_platform("H3C Comware Platform Software"),
            Comware
        );
        assert_eq!(
            Dialect::from_platform("Juniper Networks, Inc. ex2300-24p"),
            Junos
        );
        assert_eq!(Dialect::of(Some("ruckus_icx")), Fastiron);
        assert_eq!(
            Dialect::from_platform("Ruckus ICX7150-24P, IronWare Version 08.0.95"),
            Fastiron
        );
    }
}
