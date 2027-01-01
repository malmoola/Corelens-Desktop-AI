//! From a proposal's lines to the objects of the device they touch.
//!
//! The lines are applied to the running configuration the way the device
//! applies them ([`diff::apply`]), and each block and top-level line the
//! predicted diff changes ([`diff::tree_diff`]) is read for what it is: an
//! interface or a range of them, a VLAN, a VLAN on a trunk's allowed list,
//! a static route, a routing process, an access list, an FHRP group, a
//! bundle, a VRF. Those are what [`corelens_impact::assess`] looks up in
//! the collection run.
//!
//! Only the Cisco-style platforms, whose configuration [`diff`] reads, are
//! mapped. On Junos, FortiOS and PAN-OS every line is
//! [`Unknown::NotMapped`], and so is any line here that names none of the
//! objects above: an impact that cannot be read is said to be unknown,
//! never left out.
//!
//! On Cisco ASA an access list is the firewall's policy: each of its
//! entries is a row of its policy table, under the list's name, and an
//! `access-group` binds it to an interface. A line that adds, removes or
//! places an entry, or binds or unbinds a list, touches that list as a
//! [`Object::Policy`], whose bindings the impact walk reads. Every other
//! ASA line is not mapped.
//!
//! A routing process's sub-blocks (an `address-family`, a `vrf` inside
//! `router bgp`) are not modelled: a change inside one is the whole
//! process changing, and says so with [`Note::SubBlockNotModelled`].
//!
//! Pure: reads the configuration text it is given and nothing else.

use corelens_impact::{Change, Object, Touched, Unknown};
use serde::Serialize;

use super::diff::{self, DiffLine, Node, Tree};
use super::platform::Platform;
use super::risk::{interface_names, list_has, trunk_drops};

/// What a mapping could not say exactly, stated beside the object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Note {
    /// The line is inside a routing process's sub-block, which is not
    /// modelled: the object is the whole process.
    SubBlockNotModelled,
}

/// One object a line touches, or why the line's object cannot be said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Mapped {
    Touched {
        /// The block the line is in, as the configuration prints it.
        block: Option<String>,
        /// The configuration line, as the predicted diff shows it.
        line: String,
        touched: Touched,
        note: Option<Note>,
    },
    Unknown {
        block: Option<String>,
        line: String,
        reason: Unknown,
    },
}

impl Mapped {
    pub fn touched(&self) -> Option<&Touched> {
        match self {
            Mapped::Touched { touched, .. } => Some(touched),
            Mapped::Unknown { .. } => None,
        }
    }
}

/// The objects `commands` touch on `device`, whose running configuration
/// is `running`, one entry per object per line that changes it.
pub fn map(platform: Platform, device: &str, running: &str, commands: &[String]) -> Vec<Mapped> {
    map_in(platform, device, running, commands, false)
}

/// As [`map`], but each line of an interface's block that changes the port
/// is its own entry, with the change that line makes, where [`map`] folds
/// them into one entry for the port at its worst. What a change does to the
/// model is said line by line, so a line it cannot model is never hidden
/// behind a shutdown typed in the same block.
pub fn map_lines(
    platform: Platform,
    device: &str,
    running: &str,
    commands: &[String],
) -> Vec<Mapped> {
    map_in(platform, device, running, commands, true)
}

fn map_in(
    platform: Platform,
    device: &str,
    running: &str,
    commands: &[String],
    each_line: bool,
) -> Vec<Mapped> {
    match platform {
        Platform::CiscoIos | Platform::CiscoNxOs | Platform::ArubaOsCx => {
            cisco(device, running, commands, each_line)
        }
        Platform::CiscoAsa => asa(device, running, commands),
        Platform::Junos
        | Platform::FortiOs
        | Platform::PanOs
        | Platform::AristaEos
        | Platform::CiscoIosXr => commands
            .iter()
            .map(|c| c.trim())
            .filter(|c| !c.is_empty() && !platform.framing(c))
            .map(|c| Mapped::Unknown {
                block: None,
                line: c.to_string(),
                reason: Unknown::NotMapped,
            })
            .collect(),
    }
}

/// Every object touched, once each. An object touched in more than one way
/// keeps the way that stops most: down or removed over changed; one both
/// removed and added again is changed.
pub fn touched(mapped: &[Mapped]) -> Vec<Touched> {
    let mut out: Vec<Touched> = Vec::new();
    for t in mapped.iter().filter_map(Mapped::touched) {
        match out
            .iter_mut()
            .find(|o| o.device == t.device && o.object == t.object)
        {
            Some(o) => o.change = merged(o.change, t.change),
            None => out.push(t.clone()),
        }
    }
    out
}

fn merged(a: Change, b: Change) -> Change {
    match (a, b) {
        (x, y) if x == y => x,
        (Change::Down, _) | (_, Change::Down) => Change::Down,
        // Removed and added again, or removed and something of it changed.
        _ => Change::Changed,
    }
}

/// One block or top-level line of the predicted diff.
struct Entry {
    /// `" "` a block that changed, `"+"` added, `"-"` removed.
    mark: String,
    text: String,
    /// The block's lines the diff shows, with their own marks.
    children: Vec<DiffLine>,
}

fn entries(diff: &[DiffLine]) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    for d in diff {
        match d.text.strip_prefix(' ') {
            Some(child) if !out.is_empty() => {
                let last = out.len() - 1;
                out[last].children.push(DiffLine {
                    mark: d.mark.clone(),
                    text: child.to_string(),
                });
            }
            _ => out.push(Entry {
                mark: d.mark.clone(),
                text: d.text.clone(),
                children: Vec::new(),
            }),
        }
    }
    out
}

fn cisco(device: &str, running: &str, commands: &[String], each_line: bool) -> Vec<Mapped> {
    let before = diff::parse(running);
    let after = diff::apply(&before, commands);
    let nested = typed_sub_blocks(commands);
    let mut m = Mapper {
        device: device.to_string(),
        before: &before,
        after: &after,
        out: Vec::new(),
        each_line,
    };
    for e in entries(&diff::tree_diff(&before, &after)) {
        if diff::opens_block(&e.text) {
            m.block(&e, nested.iter().any(|b| b.eq_ignore_ascii_case(&e.text)));
        } else {
            m.top_line(&e);
        }
    }
    m.untraced(diff::Dialect::Cisco, commands);
    // A line that acts outside the running configuration is in no diff of
    // it, and is said all the same: a key pair made, removed or loaded is
    // the device's management plane; anything else of the kind is unknown.
    for line in commands
        .iter()
        .map(|c| c.trim())
        .filter(|c| diff::outside_running(c))
    {
        if diff::crypto_spelled(line)
            .get(1)
            .is_some_and(|w| w == "key")
        {
            m.push(None, line, Object::ManagementPlane, Change::Changed, None);
        } else {
            m.unknown(None, line);
        }
    }
    m.out
}

/// An ASA's lines: each access list whose entries or bindings the predicted
/// configuration changes, as its policy; every other line it changes, not
/// mapped.
fn asa(device: &str, running: &str, commands: &[String]) -> Vec<Mapped> {
    let dialect = diff::Dialect::Asa;
    let before = diff::parse(running);
    let after = diff::apply_in(dialect, &before, commands);
    let list_of = |text: &str| -> Option<String> {
        if let Some(a) = diff::asa_ace(text) {
            return Some(a.name);
        }
        let w: Vec<&str> = text.split_whitespace().collect();
        (w.first()
            .is_some_and(|f| f.eq_ignore_ascii_case("access-group"))
            && w.len() > 2)
            .then(|| w[1].to_string())
    };
    let mut out = Vec::new();
    for e in entries(&diff::tree_diff(&before, &after)) {
        match list_of(&e.text).filter(|_| e.children.is_empty()) {
            Some(name) => out.push(Mapped::Touched {
                block: None,
                line: e.text.clone(),
                touched: Touched {
                    device: device.to_string(),
                    object: Object::Policy { name },
                    change: Change::Changed,
                },
                note: None,
            }),
            None => {
                let lines = if e.children.is_empty() {
                    vec![e.text.clone()]
                } else {
                    e.children.iter().map(|c| c.text.clone()).collect()
                };
                let block = (!e.children.is_empty()).then(|| e.text.clone());
                out.extend(lines.into_iter().map(|line| Mapped::Unknown {
                    block: block.clone(),
                    line,
                    reason: Unknown::NotMapped,
                }));
            }
        }
    }
    for u in unpredicted(dialect, &before, commands) {
        if !out.contains(&u) {
            out.push(u);
        }
    }
    // An entry put at another place changes no line, only the order.
    for name in commands.iter().filter_map(|c| {
        diff::asa_ace(c.trim().strip_prefix("no ").unwrap_or(c.trim())).map(|a| a.name)
    }) {
        let named = |m: &Mapped| matches!(m.touched(), Some(Touched { object: Object::Policy { name: n }, .. }) if *n == name);
        if !out.iter().any(named)
            && diff::acl_entries(&before, &name) != diff::acl_entries(&after, &name)
        {
            out.push(Mapped::Touched {
                block: None,
                line: format!("access-list {name}"),
                touched: Touched {
                    device: device.to_string(),
                    object: Object::Policy { name },
                    change: Change::Changed,
                },
                note: None,
            });
        }
    }
    out
}

/// The routing blocks a proposal opens a sub-block of (`address-family …`,
/// a `vrf` under `router bgp`). [`diff::apply`] puts the sub-block's lines
/// in the process's own block, so it is told from the lines as typed.
fn typed_sub_blocks(commands: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut open: Option<String> = None;
    for raw in commands {
        let indented = raw.starts_with(' ') || raw.starts_with('\t');
        let line = raw.trim();
        let lower = line.to_ascii_lowercase();
        if line.is_empty() || line == "!" {
            continue;
        }
        if lower == "end" || (!indented && lower == "exit") {
            open = None;
            continue;
        }
        if !indented && diff::opens_block(line) {
            open = Some(diff::canonical(line));
            continue;
        }
        if let Some(b) = &open {
            if b.to_ascii_lowercase().starts_with("router ")
                && is_sub_block(&lower)
                && !out.contains(b)
            {
                out.push(b.clone());
            }
        }
    }
    out
}

fn is_sub_block(lower: &str) -> bool {
    let l = lower.trim_start_matches("no ");
    // NX-OS opens a neighbour's own block with `neighbor <address>` alone.
    let neighbour_block = l.starts_with("neighbor ") && l.split_whitespace().count() == 2;
    [
        "address-family",
        "exit-address-family",
        "vrf ",
        "topology ",
        "af-interface",
    ]
    .iter()
    .any(|p| l.starts_with(p))
        || neighbour_block
}

struct Mapper<'a> {
    device: String,
    before: &'a Tree,
    after: &'a Tree,
    out: Vec<Mapped>,
    /// Each line that changes a port is its own entry, not merged.
    each_line: bool,
}

/// Each line of `commands` the predicted configuration does not show is a
/// line whose reach is not known, said beside the objects that are.
fn unpredicted(dialect: diff::Dialect, before: &Tree, commands: &[String]) -> Vec<Mapped> {
    diff::untraced(dialect, before, commands)
        .into_iter()
        .map(|(block, line)| Mapped::Unknown {
            block,
            line,
            reason: Unknown::NotMapped,
        })
        .collect()
}

fn change_of(mark: &str) -> Change {
    if mark == "-" {
        Change::Removed
    } else {
        Change::Changed
    }
}

/// What follows `prefix` in `text`, any case.
fn after_word<'t>(text: &'t str, prefix: &str) -> Option<&'t str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| text[prefix.len()..].trim())
}

impl Mapper<'_> {
    fn push(
        &mut self,
        block: Option<&str>,
        line: &str,
        object: Object,
        change: Change,
        note: Option<Note>,
    ) {
        let touched = Touched {
            device: self.device.clone(),
            object,
            change,
        };
        self.out.push(Mapped::Touched {
            block: block.map(str::to_string),
            line: line.to_string(),
            touched,
            note,
        });
    }

    fn untraced(&mut self, dialect: diff::Dialect, commands: &[String]) {
        for u in unpredicted(dialect, self.before, commands) {
            if !self.out.contains(&u) {
                self.out.push(u);
            }
        }
    }

    fn unknown(&mut self, block: Option<&str>, line: &str) {
        self.out.push(Mapped::Unknown {
            block: block.map(str::to_string),
            line: line.to_string(),
            reason: Unknown::NotMapped,
        });
    }

    /// The block's lines in a tree, or none where it is not there.
    fn lines_in(tree: &Tree, header: &str) -> Vec<String> {
        tree.lines
            .iter()
            .find(|n| n.text == header)
            .map(|n| n.children.iter().map(|c| c.text.clone()).collect())
            .unwrap_or_default()
    }

    /// The device's interfaces, as its configuration names them.
    fn interfaces(&self) -> Vec<String> {
        self.before
            .lines
            .iter()
            .filter_map(|n: &Node| after_word(&n.text, "interface "))
            .filter(|n| !n.to_ascii_lowercase().starts_with("range"))
            .map(str::to_string)
            .collect()
    }

    fn block(&mut self, e: &Entry, sub_blocks_typed: bool) {
        let header = e.text.as_str();
        let lower = header.to_ascii_lowercase();
        if let Some(rest) = after_word(header, "interface ") {
            self.interface(e, rest);
        } else if let Some(rest) = after_word(header, "vlan ") {
            let vlans: Vec<u16> = (1..=4094u16)
                .filter(|v| list_has(&rest.replace(' ', ""), &v.to_string()))
                .collect();
            if vlans.is_empty() {
                self.unknown(None, header);
            }
            for v in vlans {
                self.push(
                    None,
                    header,
                    Object::Vlan { vlan: v },
                    change_of(&e.mark),
                    None,
                );
            }
        } else if let Some(rest) = after_word(header, "router ") {
            let mut words = rest.split_whitespace();
            let proto = words.next().unwrap_or("").to_ascii_lowercase();
            let id = words.next().map(str::to_string);
            let nested = sub_blocks_typed
                || e.children
                    .iter()
                    .any(|c| c.text.contains(" {") || is_sub_block(&c.text.to_ascii_lowercase()));
            let note = nested.then_some(Note::SubBlockNotModelled);
            self.push(
                None,
                header,
                Object::RoutingProcess { proto, id },
                change_of(&e.mark),
                note,
            );
        } else if lower.starts_with("ip access-list ")
            || lower.starts_with("ipv6 access-list ")
            || lower.starts_with("mac access-list ")
        {
            let rest = header
                .split_once("access-list")
                .map(|(_, r)| r.trim())
                .unwrap_or("");
            let name = rest
                .split_whitespace()
                .rfind(|w| !["extended", "standard"].contains(&w.to_ascii_lowercase().as_str()))
                .unwrap_or(rest);
            self.push(
                None,
                header,
                Object::Acl {
                    name: name.to_string(),
                },
                change_of(&e.mark),
                None,
            );
        } else if let Some(name) = after_word(header, "vrf definition ")
            .or_else(|| after_word(header, "vrf context "))
            .or_else(|| after_word(header, "ip vrf "))
        {
            self.push(
                None,
                header,
                Object::Vrf {
                    name: name.to_string(),
                },
                change_of(&e.mark),
                None,
            );
        } else {
            self.unknown(None, header);
        }
    }

    fn interface(&mut self, e: &Entry, rest: &str) {
        let header = e.text.as_str();
        // A range, a list or a run of ports (`Ethernet1/1-4`) names several,
        // which are the device's own interfaces it holds.
        let compact = rest.replace(' ', "");
        let run = compact.rsplit_once('-').is_some_and(|(head, tail)| {
            !tail.is_empty()
                && tail.bytes().all(|b| b.is_ascii_digit())
                && head.ends_with(|c: char| c.is_ascii_digit())
        });
        let several =
            rest.to_ascii_lowercase().starts_with("range") || compact.contains(',') || run;
        let object = if several {
            let names: Vec<String> = self
                .interfaces()
                .into_iter()
                .filter(|i| interface_names(rest, i))
                .collect();
            if names.is_empty() {
                // A range that holds none of the device's interfaces.
                self.unknown(None, header);
                return;
            }
            Object::InterfaceRange { names }
        } else {
            Object::Interface {
                name: diff::full_interface(rest),
            }
        };
        let port = match &object {
            Object::Interface { name } => Some(name.clone()),
            _ => None,
        };
        if e.mark == "-" {
            self.push(None, header, object, Change::Removed, None);
            return;
        }
        // The lines that change the port itself, with what each does.
        let mut port_lines: Vec<(String, Change)> = if e.mark == "+" && e.children.is_empty() {
            vec![(header.to_string(), Change::Changed)]
        } else {
            Vec::new()
        };
        let mut set = |c: Change, line: &str| port_lines.push((line.to_string(), c));
        let mut trunk_seen = false;
        for c in &e.children {
            let l = c.text.trim().to_ascii_lowercase();
            if l == "shutdown" {
                set(
                    if c.mark == "+" {
                        Change::Down
                    } else {
                        Change::Changed
                    },
                    &c.text,
                );
            } else if l.starts_with("switchport trunk allowed vlan") {
                if !trunk_seen {
                    trunk_seen = true;
                    self.trunk(header, &object, &c.text);
                }
            } else if let Some(group) = fhrp_group(&l) {
                match &port {
                    Some(p) => self.push(
                        Some(header),
                        &c.text,
                        Object::FhrpGroup {
                            interface: p.clone(),
                            group,
                        },
                        Change::Changed,
                        None,
                    ),
                    None => set(Change::Changed, &c.text),
                }
            } else if let Some(n) = after_word(&c.text, "channel-group ") {
                let number = n.split_whitespace().next().unwrap_or("");
                self.push(
                    Some(header),
                    &c.text,
                    Object::Lag {
                        name: diff::full_interface(&format!("Port-channel{number}")),
                    },
                    Change::Changed,
                    None,
                );
                set(Change::Changed, &c.text);
            } else if let Some(vrf) = interface_vrf(&c.text) {
                self.push(
                    Some(header),
                    &c.text,
                    Object::Vrf { name: vrf },
                    Change::Changed,
                    None,
                );
                set(Change::Changed, &c.text);
            } else if let Some(acl) = access_group(&c.text) {
                self.push(
                    Some(header),
                    &c.text,
                    Object::Acl { name: acl },
                    Change::Changed,
                    None,
                );
            } else {
                set(Change::Changed, &c.text);
            }
        }
        if self.each_line {
            for (line, change) in port_lines {
                self.push(Some(header), &line, object.clone(), change, None);
            }
        } else if let Some((line, first)) = port_lines.first().cloned() {
            let change = port_lines
                .iter()
                .skip(1)
                .fold(first, |a, (_, c)| merged(a, *c));
            self.push(Some(header), &line, object, change, None);
        }
    }

    /// The VLANs a trunk stops or starts carrying, from its allowed list
    /// before and after.
    fn trunk(&mut self, header: &str, object: &Object, line: &str) {
        let before = Self::lines_in(self.before, header);
        let after = Self::lines_in(self.after, header);
        let ports: Vec<String> = match object {
            Object::Interface { name } => vec![name.clone()],
            Object::InterfaceRange { names } => names.clone(),
            _ => return,
        };
        for v in 1..=4094u16 {
            let (was, is) = (carries(&before, v), carries(&after, v));
            if was == is {
                continue;
            }
            let change = if was {
                Change::Removed
            } else {
                Change::Changed
            };
            for p in &ports {
                self.push(
                    Some(header),
                    line,
                    Object::TrunkVlan {
                        interface: p.clone(),
                        vlan: v,
                    },
                    change,
                    None,
                );
            }
        }
    }

    fn top_line(&mut self, e: &Entry) {
        let line = e.text.as_str();
        let words: Vec<&str> = line.split_whitespace().collect();
        let lower: Vec<String> = words.iter().map(|w| w.to_ascii_lowercase()).collect();
        let change = change_of(&e.mark);
        match lower
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .as_slice()
        {
            ["ip", "route", rest @ ..] | ["ipv6", "route", rest @ ..] if !rest.is_empty() => {
                match route(&words[2..]) {
                    Some((vrf, prefix, mask)) => self.push(
                        None,
                        line,
                        Object::Route { vrf, prefix, mask },
                        change,
                        None,
                    ),
                    None => self.unknown(None, line),
                }
            }
            // The device's SSH server: each setting of it its own line.
            ["ip", "ssh", ..] => self.push(None, line, Object::ManagementPlane, change, None),
            ["access-list", _, ..] => self.push(
                None,
                line,
                Object::Acl {
                    name: words[1].to_string(),
                },
                Change::Changed,
                None,
            ),
            _ => self.unknown(None, line),
        }
    }
}

/// The FHRP group a line sets: `standby 10 priority 110`, `vrrp 5 ip …`,
/// `glbp 3 …`, NX-OS's `hsrp 10 {…}`.
fn fhrp_group(lower: &str) -> Option<String> {
    let w: Vec<&str> = lower.split_whitespace().collect();
    match w.as_slice() {
        [proto, group, ..]
            if ["standby", "vrrp", "glbp", "hsrp"].contains(proto)
                && group.bytes().all(|b| b.is_ascii_digit()) =>
        {
            Some(group.to_string())
        }
        // `standby ip …` and the like set group 0.
        [proto, ..] if ["standby", "hsrp"].contains(proto) => Some("0".into()),
        _ => None,
    }
}

/// The VRF an interface line puts the port in: IOS-XE's `vrf forwarding`,
/// IOS's `ip vrf forwarding`, NX-OS's `vrf member`, AOS-CX's `vrf attach`.
fn interface_vrf(text: &str) -> Option<String> {
    [
        "vrf forwarding ",
        "ip vrf forwarding ",
        "vrf member ",
        "vrf attach ",
    ]
    .iter()
    .find_map(|p| after_word(text, p))
    .and_then(|r| r.split_whitespace().next())
    .map(str::to_string)
}

/// The access list an interface line applies: `ip access-group X in`,
/// `ipv6 traffic-filter X in`, NX-OS's `ip port access-group X in`.
fn access_group(text: &str) -> Option<String> {
    [
        "ip access-group ",
        "ipv6 traffic-filter ",
        "ip port access-group ",
        "ipv6 port traffic-filter ",
        "mac access-group ",
    ]
    .iter()
    .find_map(|p| after_word(text, p))
    .and_then(|r| r.split_whitespace().next())
    .map(str::to_string)
}

/// Whether a trunk with these lines carries `vlan`: every VLAN without an
/// allowed list, otherwise the list and the `add` lines a long one is cut into.
fn carries(lines: &[String], vlan: u16) -> bool {
    let allowed: Vec<String> = lines
        .iter()
        .map(|l| l.trim().to_ascii_lowercase())
        .filter(|l| l.starts_with("switchport trunk allowed vlan"))
        .collect();
    let v = vlan.to_string();
    allowed.is_empty()
        || allowed.iter().any(|l| {
            match l["switchport trunk allowed vlan".len()..]
                .trim()
                .strip_prefix("add ")
            {
                Some(list) => list_has(&list.replace(' ', ""), &v),
                None => !trunk_drops(l, &v),
            }
        })
}

/// A static route's VRF, prefix and length from what follows `ip route`:
/// `[vrf X] 10.9.0.0 255.255.255.0 …`, `10.9.0.0/24 …`, `2001:db8::/48 …`.
fn route(words: &[&str]) -> Option<(String, String, u8)> {
    let (vrf, rest) = match words {
        [v, name, rest @ ..] if v.eq_ignore_ascii_case("vrf") => (name.to_string(), rest),
        _ => (String::new(), words),
    };
    let first = rest.first()?;
    if let Some((prefix, len)) = first.split_once('/') {
        return Some((vrf, prefix.to_string(), len.parse().ok()?));
    }
    let mask: std::net::Ipv4Addr = rest.get(1)?.parse().ok()?;
    let _: std::net::Ipv4Addr = first.parse().ok()?;
    let bits = u32::from(mask);
    // A mask is ones then zeros.
    if bits.leading_ones() + bits.trailing_zeros() != 32 {
        return None;
    }
    Some((vrf, first.to_string(), bits.leading_ones() as u8))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUNNING: &str = "\
hostname SW-TEST
!
vlan 10
 name users
!
vlan 30
 name voice
!
interface GigabitEthernet1/0/1
 switchport mode access
!
interface GigabitEthernet1/0/2
 switchport mode access
!
interface GigabitEthernet1/0/3
 switchport mode access
!
interface GigabitEthernet1/0/4
 switchport mode access
!
interface GigabitEthernet1/0/5
 switchport mode access
!
interface GigabitEthernet1/0/6
 switchport mode access
!
interface GigabitEthernet1/0/24
 switchport mode trunk
 switchport trunk allowed vlan 10,20,30
!
interface Vlan10
 ip address 10.10.0.2 255.255.255.0
 standby 10 ip 10.10.0.1
 standby 10 priority 100
!
interface TwentyFiveGigE1/1/1
 no switchport
 ip address 10.0.1.2 255.255.255.254
!
router ospf 1
 router-id 10.255.0.2
 network 10.0.0.0 0.255.255.255 area 0
!
router bgp 65000
 neighbor 10.0.1.3 remote-as 65001
 address-family ipv4
  neighbor 10.0.1.3 activate
 exit-address-family
!
ip access-list extended EXAMPLE-ACL
 10 permit ip any any
!
vrf definition BLUE
 address-family ipv4
 exit-address-family
!
ip route 10.50.0.0 255.255.0.0 10.0.1.3
end
";

    fn lines(text: &[&str]) -> Vec<String> {
        text.iter().map(|s| s.to_string()).collect()
    }

    fn objects(platform: Platform, commands: &[&str]) -> Vec<(Object, Change)> {
        touched(&map(platform, "SW-TEST", RUNNING, &lines(commands)))
            .into_iter()
            .map(|t| (t.object, t.change))
            .collect()
    }

    fn iface(name: &str) -> Object {
        Object::Interface { name: name.into() }
    }

    /// A proposal: what it is, its lines, and the objects it touches in the
    /// order the diff gives them.
    type Case = (&'static str, Vec<&'static str>, Vec<(Object, Change)>);

    #[test]
    fn lines_map_to_the_objects_they_touch() {
        let cases: Vec<Case> = vec![
            (
                "a range shut down, read against the device's interfaces",
                vec!["interface range Gi1/0/1 - 4", " shutdown"],
                vec![(
                    Object::InterfaceRange {
                        names: [
                            "GigabitEthernet1/0/1",
                            "GigabitEthernet1/0/2",
                            "GigabitEthernet1/0/3",
                            "GigabitEthernet1/0/4",
                        ]
                        .map(String::from)
                        .to_vec(),
                    },
                    Change::Down,
                )],
            ),
            (
                "a VLAN taken off a trunk",
                vec![
                    "interface Gi1/0/24",
                    " switchport trunk allowed vlan remove 30",
                ],
                vec![(
                    Object::TrunkVlan {
                        interface: "GigabitEthernet1/0/24".into(),
                        vlan: 30,
                    },
                    Change::Removed,
                )],
            ),
            (
                "a VLAN removed",
                vec!["no vlan 30"],
                vec![(Object::Vlan { vlan: 30 }, Change::Removed)],
            ),
            (
                "a static route added",
                vec!["ip route 10.60.0.0 255.255.255.0 10.0.1.3"],
                vec![(
                    Object::Route {
                        vrf: String::new(),
                        prefix: "10.60.0.0".into(),
                        mask: 24,
                    },
                    Change::Changed,
                )],
            ),
            (
                "a static route removed",
                vec!["no ip route 10.50.0.0 255.255.0.0 10.0.1.3"],
                vec![(
                    Object::Route {
                        vrf: String::new(),
                        prefix: "10.50.0.0".into(),
                        mask: 16,
                    },
                    Change::Removed,
                )],
            ),
            (
                "a route in a VRF",
                vec!["ip route vrf BLUE 10.70.0.0 255.255.255.128 10.0.1.3"],
                vec![(
                    Object::Route {
                        vrf: "BLUE".into(),
                        prefix: "10.70.0.0".into(),
                        mask: 25,
                    },
                    Change::Changed,
                )],
            ),
            (
                "a passive interface in OSPF",
                vec!["router ospf 1", " passive-interface TwentyFiveGigE1/1/1"],
                vec![(
                    Object::RoutingProcess {
                        proto: "ospf".into(),
                        id: Some("1".into()),
                    },
                    Change::Changed,
                )],
            ),
            (
                "a routing process removed",
                vec!["no router ospf 1"],
                vec![(
                    Object::RoutingProcess {
                        proto: "ospf".into(),
                        id: Some("1".into()),
                    },
                    Change::Removed,
                )],
            ),
            (
                "access list entries",
                vec![
                    "ip access-list extended EXAMPLE-ACL",
                    " 20 deny ip host 192.0.2.1 any",
                    " no 10 permit ip any any",
                ],
                vec![(
                    Object::Acl {
                        name: "EXAMPLE-ACL".into(),
                    },
                    Change::Changed,
                )],
            ),
            (
                "a numbered access list",
                vec!["access-list 101 permit ip any any"],
                vec![(Object::Acl { name: "101".into() }, Change::Changed)],
            ),
            (
                "an FHRP group's priority",
                vec!["interface Vlan10", " standby 10 priority 110"],
                vec![(
                    Object::FhrpGroup {
                        interface: "Vlan10".into(),
                        group: "10".into(),
                    },
                    Change::Changed,
                )],
            ),
            (
                "a port into a bundle",
                vec!["interface Gi1/0/5", " channel-group 5 mode active"],
                vec![
                    (
                        Object::Lag {
                            name: "Port-channel5".into(),
                        },
                        Change::Changed,
                    ),
                    (iface("GigabitEthernet1/0/5"), Change::Changed),
                ],
            ),
            (
                "a port into a VRF",
                vec!["interface Twe1/1/1", " vrf forwarding BLUE"],
                vec![
                    (
                        Object::Vrf {
                            name: "BLUE".into(),
                        },
                        Change::Changed,
                    ),
                    (iface("TwentyFiveGigE1/1/1"), Change::Changed),
                ],
            ),
            (
                "a port shut",
                vec!["interface Twe1/1/1", " shutdown"],
                vec![(iface("TwentyFiveGigE1/1/1"), Change::Down)],
            ),
            (
                "a port's cost",
                vec!["interface Twe1/1/1", " ip ospf cost 100"],
                vec![(iface("TwentyFiveGigE1/1/1"), Change::Changed)],
            ),
            (
                "an access list applied",
                vec!["interface Gi1/0/6", " ip access-group EXAMPLE-ACL in"],
                vec![(
                    Object::Acl {
                        name: "EXAMPLE-ACL".into(),
                    },
                    Change::Changed,
                )],
            ),
        ];
        for (what, commands, want) in cases {
            for platform in [Platform::CiscoIos, Platform::CiscoNxOs] {
                assert_eq!(objects(platform, &commands), want, "{what} on {platform:?}");
            }
        }
    }

    #[test]
    fn an_asa_access_list_is_its_policy_and_the_rest_is_not_mapped() {
        let running = "hostname FW1\naccess-list IN extended permit tcp any any eq https\naccess-list IN extended deny ip any any\naccess-group IN in interface inside\nobject network WEB\n host 192.0.2.80\n";
        let policy = |name: &str| Object::Policy { name: name.into() };
        let got = touched(&map(
            Platform::CiscoAsa,
            "FW1",
            running,
            &lines(&["access-list IN line 1 extended permit tcp any host 192.0.2.80 eq 8443"]),
        ));
        assert_eq!(
            got.iter()
                .map(|t| (&t.object, t.change))
                .collect::<Vec<_>>(),
            [(&policy("IN"), Change::Changed)]
        );
        let bound = touched(&map(
            Platform::CiscoAsa,
            "FW1",
            running,
            &lines(&["access-group IN out interface inside"]),
        ));
        assert_eq!(
            bound.iter().map(|t| &t.object).collect::<Vec<_>>(),
            [&policy("IN")]
        );
        let object = map(
            Platform::CiscoAsa,
            "FW1",
            running,
            &lines(&["object network WEB", " host 192.0.2.81"]),
        );
        assert!(
            !object.is_empty()
                && object.iter().all(|m| matches!(
                    m,
                    Mapped::Unknown {
                        reason: Unknown::NotMapped,
                        ..
                    }
                )),
            "{object:?}"
        );
    }

    #[test]
    fn a_range_names_only_interfaces_the_device_has() {
        // Gi1/0/7 and Gi1/0/8 are not in its configuration.
        let got = objects(
            Platform::CiscoIos,
            &["interface range Gi1/0/5 - 8", " description uplinks"],
        );
        assert_eq!(
            got,
            vec![(
                Object::InterfaceRange {
                    names: vec!["GigabitEthernet1/0/5".into(), "GigabitEthernet1/0/6".into()]
                },
                Change::Changed
            )]
        );
        // None of them: unknown, not an empty range.
        let none = map(
            Platform::CiscoIos,
            "SW-TEST",
            RUNNING,
            &lines(&["interface range Gi2/0/1 - 4", " shutdown"]),
        );
        assert!(
            matches!(
                none.as_slice(),
                [Mapped::Unknown {
                    reason: Unknown::NotMapped,
                    ..
                }]
            ),
            "{none:?}"
        );
    }

    #[test]
    fn a_trunk_without_a_list_drops_only_the_vlan_removed() {
        let running = "interface GigabitEthernet1/0/1\n switchport mode trunk\n";
        let got = touched(&map(
            Platform::CiscoIos,
            "SW-TEST",
            running,
            &lines(&[
                "interface Gi1/0/1",
                " switchport trunk allowed vlan remove 30",
            ]),
        ));
        assert_eq!(
            got.iter()
                .map(|t| (&t.object, t.change))
                .collect::<Vec<_>>(),
            vec![(
                &Object::TrunkVlan {
                    interface: "GigabitEthernet1/0/1".into(),
                    vlan: 30
                },
                Change::Removed
            )]
        );
    }

    #[test]
    fn a_vlan_added_to_a_trunk_is_a_change_of_that_vlan_alone() {
        let got = objects(
            Platform::CiscoIos,
            &[
                "interface Gi1/0/24",
                " switchport trunk allowed vlan add 40",
            ],
        );
        assert_eq!(
            got,
            vec![(
                Object::TrunkVlan {
                    interface: "GigabitEthernet1/0/24".into(),
                    vlan: 40
                },
                Change::Changed
            )]
        );
    }

    #[test]
    fn an_address_family_is_the_whole_process_and_says_so() {
        let got = map(
            Platform::CiscoIos,
            "SW-TEST",
            RUNNING,
            &lines(&[
                "router bgp 65000",
                " address-family ipv4",
                "  neighbor 10.0.1.3 route-map EXAMPLE in",
            ]),
        );
        let want = Touched {
            device: "SW-TEST".into(),
            object: Object::RoutingProcess {
                proto: "bgp".into(),
                id: Some("65000".into()),
            },
            change: Change::Changed,
        };
        assert!(
            got.iter().any(|m| matches!(m, Mapped::Touched { touched, note: Some(Note::SubBlockNotModelled), .. } if *touched == want)),
            "{got:?}"
        );
        // A process changed outside any sub-block carries no note.
        let plain = map(
            Platform::CiscoIos,
            "SW-TEST",
            RUNNING,
            &lines(&["router ospf 1", " passive-interface Vlan10"]),
        );
        assert!(
            matches!(plain.as_slice(), [Mapped::Touched { note: None, .. }]),
            "{plain:?}"
        );
    }

    #[test]
    fn a_line_that_names_no_object_is_unknown() {
        let got = map(
            Platform::CiscoIos,
            "SW-TEST",
            RUNNING,
            &lines(&[
                "logging host 192.0.2.10",
                "route-map EXAMPLE permit 10",
                " set local-preference 200",
            ]),
        );
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(
            got.iter().all(|m| matches!(
                m,
                Mapped::Unknown {
                    reason: Unknown::NotMapped,
                    ..
                }
            )),
            "{got:?}"
        );
    }

    // An SSH hardening touches the device's own management plane: each of
    // its lines is said to, the key made included, and no line the change
    // does not hold is named, as `ip ssh time-out 60` once was when the
    // prediction took the `ip ssh` lines for one setting.
    #[test]
    fn ssh_lines_and_a_key_made_touch_the_management_plane_and_nothing_else_is_named() {
        let running = format!("{RUNNING}ip ssh time-out 60\nip ssh version 2\n");
        let change = lines(&[
            "crypto key generate rsa general-keys label LAB-SSH-KEY modulus 2048",
            "ip ssh rsa keypair-name LAB-SSH-KEY",
            "ip ssh version 2",
            "ip ssh dh min size 2048",
            "ip ssh server algorithm encryption aes256-ctr aes192-ctr aes128-ctr",
            "ip ssh server algorithm mac hmac-sha1",
        ]);
        let got = map(Platform::CiscoIos, "SW-TEST", &running, &change);
        assert!(
            got.iter().all(|m| matches!(
                m,
                Mapped::Touched {
                    touched: Touched {
                        object: Object::ManagementPlane,
                        ..
                    },
                    ..
                }
            )),
            "{got:?}"
        );
        let named: Vec<&str> = got
            .iter()
            .map(|m| match m {
                Mapped::Touched { line, .. } | Mapped::Unknown { line, .. } => line.as_str(),
            })
            .collect();
        assert!(named.contains(&change[0].as_str()), "{named:?}");
        assert!(
            named.iter().all(|l| change.iter().any(|c| c == l)),
            "{named:?}"
        );
        assert_eq!(
            touched(&got)
                .into_iter()
                .map(|t| t.object)
                .collect::<Vec<_>>(),
            vec![Object::ManagementPlane]
        );
    }

    #[test]
    fn other_platforms_are_not_mapped_line_by_line() {
        let junos = map(
            Platform::Junos,
            "SW-TEST",
            "",
            &lines(&[
                "configure exclusive",
                "set interfaces ge-0/0/1 disable",
                "commit",
            ]),
        );
        assert_eq!(
            junos,
            vec![Mapped::Unknown {
                block: None,
                line: "set interfaces ge-0/0/1 disable".into(),
                reason: Unknown::NotMapped
            }]
        );
        for platform in [Platform::FortiOs, Platform::PanOs] {
            let got = map(platform, "SW-TEST", "", &lines(&["set something example"]));
            assert!(
                matches!(
                    got.as_slice(),
                    [Mapped::Unknown {
                        reason: Unknown::NotMapped,
                        ..
                    }]
                ),
                "{platform:?}: {got:?}"
            );
        }
    }

    #[test]
    fn an_object_touched_twice_is_kept_once_at_its_worst() {
        let got = objects(
            Platform::CiscoIos,
            &["interface Twe1/1/1", " description to core", " shutdown"],
        );
        assert_eq!(got, vec![(iface("TwentyFiveGigE1/1/1"), Change::Down)]);
    }

    #[test]
    fn line_by_line_a_shutdown_is_its_own_line_beside_the_others() {
        let commands = lines(&[
            "interface Twe1/1/1",
            " ip ospf cost 5",
            " ip address 10.0.9.2 255.255.255.254",
            " shutdown",
        ]);
        let got: Vec<(String, Change)> =
            map_lines(Platform::CiscoIos, "SW-TEST", RUNNING, &commands)
                .into_iter()
                .filter_map(|m| match m {
                    Mapped::Touched { line, touched, .. }
                        if touched.object == iface("TwentyFiveGigE1/1/1") =>
                    {
                        Some((line, touched.change))
                    }
                    _ => None,
                })
                .collect();
        assert!(
            got.contains(&("shutdown".to_string(), Change::Down)),
            "{got:?}"
        );
        for line in [
            "ip ospf cost 5",
            "ip address 10.0.9.2 255.255.255.254",
            "ip address 10.0.1.2 255.255.255.254",
        ] {
            assert!(
                got.contains(&(line.to_string(), Change::Changed)),
                "{line}: {got:?}"
            );
        }
        // Merged, the port is touched once, at its worst, as before.
        assert_eq!(
            objects(
                Platform::CiscoIos,
                &commands.iter().map(String::as_str).collect::<Vec<_>>()
            ),
            vec![(iface("TwentyFiveGigE1/1/1"), Change::Down)]
        );
    }

    #[test]
    fn routes_read_in_each_spelling() {
        assert_eq!(
            route(&["10.0.0.0", "255.0.0.0", "192.0.2.1"]),
            Some((String::new(), "10.0.0.0".into(), 8))
        );
        assert_eq!(
            route(&["vrf", "A", "10.0.0.0", "255.255.255.252", "Null0"]),
            Some(("A".into(), "10.0.0.0".into(), 30))
        );
        assert_eq!(
            route(&["2001:db8::/48", "Null0"]),
            Some((String::new(), "2001:db8::".into(), 48))
        );
        assert_eq!(route(&["10.0.0.0", "255.0.255.0", "192.0.2.1"]), None);
    }

    #[test]
    fn a_block_removed_from_inside_another_is_still_a_removal() {
        let alone = objects(Platform::CiscoIos, &["no interface Vlan10"]);
        let after = objects(
            Platform::CiscoIos,
            &[
                "interface GigabitEthernet1/0/5",
                " description spare",
                "no interface Vlan10",
            ],
        );
        assert!(!alone.is_empty());
        for o in alone {
            assert!(after.contains(&o), "{o:?} is not in {after:?}");
        }
    }
}
