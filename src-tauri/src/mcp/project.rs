//! The open project's devices and links, as the tools see them.
//!
//! Read from the saved document — the same JSON the window saves — so a
//! device is exactly what the diagram shows. A device is named the way a
//! person would name it (its label, hostname, any of its addresses, or its
//! id), and only a device of this project resolves: anything else is
//! refused, which is what keeps every tool inside the customer in hand.
//!
//! One device can be drawn on several pages. Its drawings are one device
//! to every tool: a name they share finds the device, not a question of
//! which drawing was meant.

use serde_json::Value;

/// One device on any page of the project.
#[derive(Debug, Clone)]
pub struct Device {
    pub id: String,
    pub page: String,
    pub data: Value,
    /// Hostnames a crawl or a collection run found at one of its
    /// addresses, which the drawing may not carry (see
    /// [`with_discovered_names`]).
    pub aliases: Vec<String>,
    /// Every drawing of this same device, itself included, in page order:
    /// a device shown on a second page is still one device. Empty for a
    /// device read from somewhere other than a document.
    pub drawings: Vec<Drawing>,
}

/// One drawing of a device: the node, and the page it is on.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    pub id: String,
    pub page: String,
}

fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

impl Device {
    pub fn label(&self) -> &str {
        s(&self.data, "label")
    }
    pub fn field(&self, key: &str) -> &str {
        s(&self.data, key)
    }
    /// The addresses, primary first, as `(label, address)`.
    pub fn addresses(&self) -> Vec<(String, String)> {
        let mut out: Vec<(bool, String, String)> = self
            .data
            .get("addresses")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter(|x| !s(x, "address").trim().is_empty())
                    .map(|x| {
                        (
                            x.get("isPrimary").and_then(Value::as_bool).unwrap_or(false),
                            s(x, "label").to_string(),
                            s(x, "address").trim().to_string(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.sort_by_key(|(primary, _, _)| !*primary);
        out.into_iter().map(|(_, l, a)| (l, a)).collect()
    }
    /// Where a session to it goes: the primary address, else the DNS name,
    /// else the hostname.
    pub fn target(&self) -> Option<String> {
        self.addresses()
            .into_iter()
            .map(|(_, a)| a)
            .next()
            .or_else(|| Some(self.field("dnsName").to_string()).filter(|d| !d.is_empty()))
            .or_else(|| Some(self.field("hostname").to_string()).filter(|d| !d.is_empty()))
    }
    pub fn has_login(&self) -> bool {
        !self.field("sshCredentialId").is_empty()
    }
    /// Whether `other` is this device: the same drawing, or another
    /// drawing of it.
    pub fn same_as(&self, other: &Device) -> bool {
        self.id == other.id || self.is_drawing(&other.id)
    }
    /// Whether the node `id` is a drawing of this device.
    pub fn is_drawing(&self, id: &str) -> bool {
        self.id == id || self.drawings.iter().any(|d| d.id == id)
    }
    /// The ids of every drawing of this device.
    pub fn drawing_ids(&self) -> Vec<String> {
        if self.drawings.is_empty() {
            return vec![self.id.clone()];
        }
        self.drawings.iter().map(|d| d.id.clone()).collect()
    }
    /// The pages it is drawn on, each once, in page order.
    pub fn pages(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for page in std::iter::once(self.page.as_str())
            .filter(|_| self.drawings.is_empty())
            .chain(self.drawings.iter().map(|d| d.page.as_str()))
        {
            if !out.contains(&page) {
                out.push(page);
            }
        }
        out
    }
    /// What tells one device from another of its name: the label, the
    /// hostname and the primary address, case ignored.
    fn identity(&self) -> (String, String, String) {
        (
            self.label().trim().to_lowercase(),
            self.field("hostname").trim().to_lowercase(),
            self.addresses()
                .into_iter()
                .map(|(_, a)| a.to_lowercase())
                .next()
                .unwrap_or_default(),
        )
    }
    /// How much a drawing knows, for choosing the one that stands for the
    /// device: a saved login, then what discovery read, then an address.
    fn knows(&self) -> (bool, bool, bool) {
        (
            self.has_login(),
            self.data.get("inventory").is_some_and(|i| !i.is_null()),
            !self.addresses().is_empty(),
        )
    }
    /// The one-line summary `list_devices` gives.
    pub fn summary(&self) -> String {
        let mut parts = vec![self.label().to_string()];
        for key in ["deviceType", "vendor", "model", "osVersion"] {
            let v = self.field(key);
            if !v.is_empty() {
                parts.push(v.to_string());
            }
        }
        let addrs: Vec<String> = self
            .addresses()
            .into_iter()
            .map(|(l, a)| {
                if l.is_empty() {
                    a
                } else {
                    format!("{a} ({l})")
                }
            })
            .collect();
        if !addrs.is_empty() {
            parts.push(addrs.join(", "));
        }
        for (key, name) in [("hostname", "hostname"), ("site", "site"), ("role", "role")] {
            let v = self.field(key);
            if !v.is_empty() && v != self.label() {
                parts.push(format!("{name} {v}"));
            }
        }
        parts.push(if self.has_login() {
            "login saved".into()
        } else {
            "no login saved".into()
        });
        // Only where it is drawn more than once: one page says nothing new.
        let pages = self.pages();
        if pages.len() > 1 {
            parts.push(format!("drawn on: {}", pages.join(", ")));
        }
        parts.join(" · ")
    }
    /// Everything a filter or a search looks at.
    pub fn haystack(&self) -> String {
        let mut h: Vec<String> = [
            "label",
            "hostname",
            "dnsName",
            "vendor",
            "model",
            "osVersion",
            "serial",
            "site",
            "role",
            "deviceType",
            "mac",
        ]
        .iter()
        .map(|k| self.field(k).to_string())
        .collect();
        h.extend(self.addresses().into_iter().map(|(_, a)| a));
        h.join(" ").to_lowercase()
    }
}

/// One link between two devices.
#[derive(Debug, Clone)]
pub struct Link {
    pub source: String,
    pub target: String,
    pub data: Value,
}

/// The project's devices, every page, in page then drawing order.
pub fn devices(document: &Value) -> Vec<Device> {
    let mut out = Vec::new();
    for page in document
        .get("pages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let page_name = s(page, "name").to_string();
        for node in page
            .get("nodes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if node.get("type").and_then(Value::as_str).unwrap_or("device") != "device" {
                continue;
            }
            let Some(data) = node.get("data") else {
                continue;
            };
            out.push(Device {
                id: s(node, "id").to_string(),
                page: page_name.clone(),
                data: data.clone(),
                aliases: Vec::new(),
                drawings: Vec::new(),
            });
        }
    }
    group_drawings(&mut out);
    out
}

/// Whether two identities do not contradict each other: the same name,
/// and a hostname and a primary address that agree wherever both drawings
/// carry one.
fn agree(a: &(String, String, String), b: &(String, String, String)) -> bool {
    let fits = |x: &str, y: &str| x.is_empty() || y.is_empty() || x == y;
    !a.0.is_empty() && a.0 == b.0 && fits(&a.1, &b.1) && fits(&a.2, &b.2)
}

/// Tells every drawing which others are drawings of the same device: the
/// same name on different pages, with nothing that says they differ. Two
/// things of one name on one page are two things, as they always were.
fn group_drawings(all: &mut [Device]) {
    let identities: Vec<(String, String, String)> = all.iter().map(Device::identity).collect();
    // Each group: the indexes of its drawings, in page order.
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut by_name: std::collections::HashMap<&str, Vec<usize>> = std::collections::HashMap::new();
    for (i, id) in identities.iter().enumerate() {
        let joined = by_name.get(id.0.as_str()).and_then(|candidates| {
            candidates.iter().copied().find(|g| {
                groups[*g]
                    .iter()
                    .all(|m| all[*m].page != all[i].page && agree(&identities[*m], id))
            })
        });
        match joined {
            Some(g) => groups[g].push(i),
            None => {
                groups.push(vec![i]);
                by_name
                    .entry(id.0.as_str())
                    .or_default()
                    .push(groups.len() - 1);
            }
        }
    }
    for members in groups {
        let drawings: Vec<Drawing> = members
            .iter()
            .map(|m| Drawing {
                id: all[*m].id.clone(),
                page: all[*m].page.clone(),
            })
            .collect();
        for m in members {
            all[m].drawings.clone_from(&drawings);
        }
    }
}

/// The drawing that stands for the device `of` is a drawing of: the one
/// with a saved login, else the one discovery read, else one with an
/// address, else the first in page order.
pub fn preferred<'a>(devices: &'a [Device], of: &'a Device) -> &'a Device {
    let mut best = of;
    let mut first = true;
    for d in devices.iter().filter(|d| of.same_as(d)) {
        if first || d.knows() > best.knows() {
            best = d;
        }
        first = false;
    }
    best
}

/// One entry for each device, however many pages it is drawn on: the
/// drawing that stands for it, in the order the devices first appear.
pub fn distinct(devices: &[Device]) -> Vec<&Device> {
    let mut out: Vec<&Device> = Vec::new();
    for d in devices {
        if !out.iter().any(|x| x.same_as(d)) {
            out.push(preferred(devices, d));
        }
    }
    out
}

/// One page of the diagram, as `get_diagram` lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub name: String,
    pub active: bool,
    /// Devices and drawn shapes; notes are not counted.
    pub devices: usize,
    pub links: usize,
}

/// The diagram's pages, in tab order.
pub fn pages(document: &Value) -> Vec<Page> {
    let active = s(document, "activePageId");
    document
        .get("pages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|page| Page {
            name: s(page, "name").to_string(),
            active: s(page, "id") == active,
            devices: page
                .get("nodes")
                .and_then(Value::as_array)
                .map(|n| {
                    n.iter()
                        .filter(|x| {
                            x.get("type").and_then(Value::as_str).unwrap_or("device") == "device"
                        })
                        .count()
                })
                .unwrap_or(0),
            links: page
                .get("edges")
                .and_then(Value::as_array)
                .map(|e| {
                    e.iter()
                        .filter(|x| {
                            x.pointer("/data/kind").and_then(Value::as_str) != Some("leader")
                        })
                        .count()
                })
                .unwrap_or(0),
        })
        .collect()
}

/// The links drawn on the page of that name; a note's leader line is not one.
pub fn links_on(document: &Value, page_name: &str) -> Vec<Link> {
    let mut out = Vec::new();
    for page in document
        .get("pages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|p| s(p, "name") == page_name)
    {
        for edge in page
            .get("edges")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let data = edge.get("data").cloned().unwrap_or(Value::Null);
            if s(&data, "kind") == "leader" {
                continue;
            }
            out.push(Link {
                source: s(edge, "source").to_string(),
                target: s(edge, "target").to_string(),
                data,
            });
        }
    }
    out
}

/// The project's links between devices; a note's leader line is not one.
pub fn links(document: &Value) -> Vec<Link> {
    let mut out = Vec::new();
    for page in document
        .get("pages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        for edge in page
            .get("edges")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let data = edge.get("data").cloned().unwrap_or(Value::Null);
            if s(&data, "kind") == "leader" {
                continue;
            }
            out.push(Link {
                source: s(edge, "source").to_string(),
                target: s(edge, "target").to_string(),
                data,
            });
        }
    }
    out
}

/// The hostname a CLI prompt shows: `access-switch#`, `sw(config)#`,
/// `admin@fw-01:~$`, `FGT-01 (root) #`. Empty when it shows none.
pub fn hostname_from_prompt(prompt: &str) -> String {
    let mut t = prompt.trim().trim_end_matches(['#', '>', '$', '%']).trim();
    if let Some((_, host)) = t.split_once('@') {
        t = host;
    }
    // IOS XR puts the route processor first: `RP/0/RSP0/CPU0:XR-1#`.
    if let Some((node, host)) = t.split_once(':') {
        if node.contains('/') {
            t = host;
        }
    }
    let t = t.split([':', '(']).next().unwrap_or("").trim();
    t.to_string()
}

/// Gives each device the hostnames discovery found at its addresses:
/// `(address, hostname)` pairs, from crawls and collection runs. A name
/// found at an address no device has names nothing.
pub fn with_discovered_names(devices: &mut [Device], names: &[(String, String)]) {
    for (address, name) in names {
        let (address, name) = (address.trim(), name.trim());
        if address.is_empty() || name.is_empty() {
            continue;
        }
        for d in devices.iter_mut() {
            let here = d
                .addresses()
                .iter()
                .any(|(_, a)| a.eq_ignore_ascii_case(address))
                || d.target().is_some_and(|t| t.eq_ignore_ascii_case(address));
            if here && !d.aliases.iter().any(|a| a.eq_ignore_ascii_case(name)) {
                d.aliases.push(name.to_string());
            }
        }
    }
}

impl Device {
    /// Every name the device goes by: its label, hostname, DNS name, the
    /// hostname its prompt showed, and what discovery found at its address.
    pub fn names(&self) -> Vec<&str> {
        let mut n = vec![self.label(), self.field("hostname"), self.field("dnsName")];
        if let Some(h) = self
            .data
            .pointer("/evidence/hostname/detail")
            .and_then(Value::as_str)
        {
            n.push(h);
        }
        n.extend(self.aliases.iter().map(String::as_str));
        n.into_iter()
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .collect()
    }
}

/// A name without its domain: `access-switch.corp.example` → `access-switch`.
fn short_name(name: &str) -> &str {
    name.split('.').next().unwrap_or(name)
}

/// Whether a person asking for `wanted` (already lower case) means the name
/// `name`: the same, or the same host name with its domain or without.
fn means(wanted: &str, name: &str) -> bool {
    let name = name.trim().to_lowercase();
    name == wanted
        || ((name.contains('.') || wanted.contains('.'))
            && name.parse::<std::net::IpAddr>().is_err()
            && wanted.parse::<std::net::IpAddr>().is_err()
            && short_name(&name) == short_name(wanted))
}

impl Device {
    /// The names the device carries itself, without what discovery found
    /// at its addresses: its label, hostname, DNS name and the hostname its
    /// prompt showed.
    fn own_names(&self) -> Vec<&str> {
        let mut n = vec![self.label(), self.field("hostname"), self.field("dnsName")];
        if let Some(h) = self
            .data
            .pointer("/evidence/hostname/detail")
            .and_then(Value::as_str)
        {
            n.push(h);
        }
        n.into_iter()
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .collect()
    }

    /// Whether `wanted` is this device's own: its id, a name it carries
    /// itself, or the address it is managed on.
    fn owns(&self, wanted: &str) -> bool {
        let lower = wanted.to_lowercase();
        self.id == wanted
            || self.own_names().iter().any(|n| n.to_lowercase() == lower)
            || self
                .addresses()
                .first()
                .is_some_and(|(_, a)| a.eq_ignore_ascii_case(wanted))
    }
}

/// Where a session to `device` goes when it was asked for as `wanted`: the
/// address it is managed on, with one exception. A device entry can hold
/// an address that another device is managed on (the two switches of a
/// redundant pair once drawn as one device, each of whose addresses the
/// entry then lists). Asked for by such an address, or by the host name
/// discovery found there and nowhere on the entry itself, the session goes
/// to that address: what is addressed to a management address reaches the
/// device that owns it, not the one the entry happens to list first.
///
/// `found` is `(address, hostname)` as discovery met them. An address of
/// the entry that discovery never logged in to (an interface's) is not
/// dialled for being named: the session goes where the device is managed.
pub fn session_address(
    device: &Device,
    wanted: &str,
    found: &[(String, String)],
) -> Option<String> {
    let primary = device.target()?;
    let wanted = wanted.trim();
    if wanted.is_empty() || device.owns(wanted) {
        return Some(primary);
    }
    let lower = wanted.to_lowercase();
    let own_names: Vec<String> = device
        .own_names()
        .iter()
        .map(|n| n.to_lowercase())
        .collect();
    // A name discovery found at the address the device is managed on is
    // the device's as well.
    let at_primary = |name: &str| {
        found
            .iter()
            .any(|(a, n)| a.trim().eq_ignore_ascii_case(&primary) && means(&name.to_lowercase(), n))
    };
    if own_names.iter().any(|n| means(&lower, n)) || at_primary(wanted) {
        return Some(primary);
    }
    let other = device
        .addresses()
        .into_iter()
        .map(|(_, a)| a)
        .filter(|a| !a.eq_ignore_ascii_case(&primary))
        .find(|a| {
            found.iter().any(|(at, name)| {
                at.trim().eq_ignore_ascii_case(a)
                    && !name.trim().is_empty()
                    && (a.eq_ignore_ascii_case(wanted) || means(&lower, name))
                    // The same device met again on another of its addresses
                    // is still reached where it is managed.
                    && !own_names.iter().any(|own| means(own, name))
                    && !at_primary(name)
            })
        });
    Some(other.unwrap_or(primary))
}

/// What the device a session reaches is called, for the person reading the
/// answer: the entry's label, or, where the session goes to another
/// address of the entry than the one it is managed on, the host name
/// discovery found there with the entry it is listed under.
pub fn label_at(device: &Device, address: &str, found: &[(String, String)]) -> String {
    let label = device.label().to_string();
    if device
        .target()
        .is_some_and(|primary| primary.eq_ignore_ascii_case(address))
    {
        return label;
    }
    match found
        .iter()
        .find(|(at, name)| at.trim().eq_ignore_ascii_case(address) && !name.trim().is_empty())
    {
        Some((_, name)) => format!("{}{LISTED_UNDER}{label}{IN_THE_PROJECT}", name.trim()),
        None => label,
    }
}

const LISTED_UNDER: &str = " (listed under ";
const IN_THE_PROJECT: &str = " in the project)";

/// Whether `name` is how [`label_at`] names a device an entry lists beside
/// the one it is managed as.
pub fn is_listed_under(name: &str) -> bool {
    name.contains(LISTED_UNDER) && name.ends_with(IN_THE_PROJECT)
}

/// `label_at` for a device prepared for a session to `address`, whose
/// aliases are then the names discovery found at that address.
pub fn called(device: &Device, address: &str) -> String {
    let found: Vec<(String, String)> = device
        .aliases
        .iter()
        .map(|name| (address.to_string(), name.clone()))
        .collect();
    label_at(device, address, &found)
}

/// The name of the device a session to `address` reaches, for a device
/// prepared for that session: the host name discovery found there where
/// that is another address of the entry than the one it is managed on,
/// else the entry's label. One name, as an approval shows it, as the
/// engineer types it and as the records keep it.
pub fn name_at(device: &Device, address: &str) -> String {
    let label = device.label().to_string();
    if device
        .target()
        .is_some_and(|primary| primary.eq_ignore_ascii_case(address))
    {
        return label;
    }
    device
        .aliases
        .iter()
        .map(|name| name.trim())
        .find(|name| !name.is_empty())
        .map(str::to_string)
        .unwrap_or(label)
}

/// The device a person meant, or why there is not exactly one.
pub fn resolve<'a>(devices: &'a [Device], name: &str) -> Result<&'a Device, String> {
    let wanted = name.trim();
    if wanted.is_empty() {
        return Err("Name a device: its name, hostname, management address or id, as list_devices shows it.".into());
    }
    let lower = wanted.to_lowercase();
    let mut exact: Vec<&Device> = devices
        .iter()
        .filter(|d| {
            d.id == wanted
                || d.names().iter().any(|n| n.to_lowercase() == lower)
                || d.addresses()
                    .iter()
                    .any(|(_, a)| a.eq_ignore_ascii_case(wanted))
        })
        .collect();
    // Then a hostname with its domain or without, when no name was exact.
    // An address is never shortened.
    if exact.is_empty() && wanted.parse::<std::net::IpAddr>().is_err() {
        let short = short_name(&lower).to_string();
        exact = devices
            .iter()
            .filter(|d| {
                d.names().iter().any(|n| {
                    (n.contains('.') || wanted.contains('.'))
                        && n.parse::<std::net::IpAddr>().is_err()
                        && short_name(&n.to_lowercase()) == short
                })
            })
            .collect();
    }
    // Drawings of one device are that device: the one that stands for it.
    let mut found: Vec<&Device> = Vec::new();
    for d in exact {
        if !found.iter().any(|x| x.same_as(d)) {
            found.push(preferred(devices, d));
        }
    }
    // Several devices can carry one address or one discovered name: a
    // device lists every address on its interfaces, and an entry that once
    // stood for both switches of a pair lists its peer's. The one whose own
    // it is (its id, its own name, the address it is managed on) is the
    // one meant; where that is not exactly one device, nothing is guessed.
    if found.len() > 1 {
        let owners: Vec<&Device> = found.iter().copied().filter(|d| d.owns(wanted)).collect();
        if let [one] = owners.as_slice() {
            return Ok(one);
        }
    }
    match found.as_slice() {
        [one] => Ok(one),
        [] => Err(format!(
            "\"{wanted}\" is not a device of the project open in Corelens, so nothing was done. Only that project's devices can be used; list_devices shows them."
        )),
        many => Err(format!(
            "\"{wanted}\" names {} devices in this project ({}). Use the id instead.",
            many.len(),
            many.iter().map(|d| format!("{} [{}]", d.label(), d.id)).collect::<Vec<_>>().join(", ")
        )),
    }
}

#[cfg(test)]
pub mod fixture {
    use serde_json::{json, Value};

    /// A small project: invented names, documentation-range addresses.
    pub fn document() -> Value {
        json!({
            "pages": [
                { "id": "p1", "name": "Core", "nodes": [
                    { "id": "n1", "type": "device", "data": {
                        "label": "SW1", "deviceType": "switch", "vendor": "Cisco", "model": "WS-C2960X-24TS-L", "osVersion": "15.2(4)E7",
                        "hostname": "sw1.example.test", "site": "HQ", "role": "access", "sshCredentialId": "cred-1", "tags": [],
                        "addresses": [{ "id": "a1", "label": "Management", "address": "192.0.2.10", "isPrimary": true }],
                        "inventory": { "collectedAt": 1, "ports": [
                            { "port": "Gi1/0/1", "description": "uplink to RTR1", "status": "up", "speed": "1G", "mode": "trunk", "trunkVlans": "10,20" },
                            { "port": "Gi1/0/2", "description": "printer", "status": "down", "vlan": 20, "errors": { "input": 0, "crc": 12, "output": 0, "collisions": 0, "resets": 0, "drops": 3 } }
                        ], "vlans": [{ "id": 10, "name": "users" }, { "id": 20, "name": "printers" }],
                        "routes": [{ "family": 4, "prefix": "0.0.0.0/0", "protocol": "static", "nextHops": ["192.0.2.1"] }],
                        "spanningTree": [{ "instance": "VLAN0010", "vlan": 10, "rootBridge": "RTR1", "isRoot": false, "rootPort": "Gi1/0/1", "blocked": [] }] }
                    } },
                    { "id": "n2", "type": "device", "data": {
                        "label": "RTR1", "deviceType": "router", "vendor": "Cisco", "tags": [],
                        "addresses": [{ "id": "a2", "label": "", "address": "192.0.2.1", "isPrimary": true }]
                    } },
                    { "id": "n3", "type": "note", "data": { "text": "a note" } }
                ], "edges": [
                    { "id": "e1", "source": "n1", "target": "n2", "data": { "sourcePortLabel": "Gi1/0/1", "targetPortLabel": "Gi0/0", "label": "" } },
                    { "id": "e2", "source": "n3", "target": "n1", "data": { "kind": "leader", "sourcePortLabel": "", "targetPortLabel": "", "label": "" } }
                ] },
                { "id": "p2", "name": "Branch", "nodes": [
                    { "id": "n4", "type": "device", "data": { "label": "FW1", "deviceType": "firewall", "vendor": "Fortinet", "tags": [],
                        "addresses": [{ "id": "a4", "label": "", "address": "198.51.100.4", "isPrimary": true }] } }
                ], "edges": [] }
            ],
            "activePageId": "p1",
            "probes": []
        })
    }

    /// The same project with SW1 shown on a third page as well: the same
    /// device drawn a second time, with a server on one of its ports.
    pub fn document_drawn_twice() -> Value {
        let mut doc = document();
        let mut again = doc["pages"][0]["nodes"][0].clone();
        again["id"] = json!("n7");
        doc["pages"].as_array_mut().unwrap().push(json!({
            "id": "p3", "name": "Servers", "nodes": [
                again,
                { "id": "n8", "type": "device", "data": { "label": "SRV-1", "deviceType": "server", "mac": "02:00:5e:00:53:01", "tags": [],
                    "addresses": [{ "id": "a8", "label": "", "address": "198.51.100.21", "isPrimary": true }] } }
            ], "edges": [
                { "id": "e3", "source": "n8", "target": "n7", "data": { "sourcePortLabel": "eth0", "targetPortLabel": "Gi1/0/5", "label": "" } }
            ]
        }));
        doc
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_come_from_every_page_and_notes_are_not_devices() {
        let doc = fixture::document();
        let d = devices(&doc);
        assert_eq!(
            d.iter().map(|x| x.label()).collect::<Vec<_>>(),
            ["SW1", "RTR1", "FW1"]
        );
        assert_eq!(links(&doc).len(), 1, "a leader line is not a link");
    }

    /// One device shown on two pages is one device: its name finds it,
    /// where it used to be refused as naming two.
    #[test]
    fn a_device_drawn_on_two_pages_is_one_device() {
        let doc = fixture::document_drawn_twice();
        let d = devices(&doc);
        assert_eq!(d.len(), 5, "every drawing is read");
        for name in ["SW1", "sw1.example.test", "192.0.2.10", "n1", "n7"] {
            let found = resolve(&d, name).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(found.id, "n1", "{name}");
            assert_eq!(found.pages(), ["Core", "Servers"], "{name}");
            assert!(found.is_drawing("n7") && found.is_drawing("n1"));
        }
        let each: Vec<&str> = distinct(&d).iter().map(|x| x.label()).collect();
        assert_eq!(each, ["SW1", "RTR1", "FW1", "SRV-1"]);
        let line = distinct(&d)[0].summary();
        assert!(
            line.ends_with("login saved · drawn on: Core, Servers"),
            "{line}"
        );
        assert!(
            !distinct(&d)[1].summary().contains("drawn on"),
            "one page says nothing new"
        );
        // The drawing that knows more stands for the device, wherever it is.
        let mut doc = fixture::document_drawn_twice();
        doc["pages"][0]["nodes"][0]["data"]
            .as_object_mut()
            .unwrap()
            .remove("sshCredentialId");
        assert_eq!(resolve(&devices(&doc), "SW1").unwrap().id, "n7");
        // Two different devices of one name are still two.
        let mut doc = fixture::document_drawn_twice();
        doc["pages"][2]["nodes"][0]["data"]["addresses"][0]["address"] =
            serde_json::json!("192.0.2.99");
        let d = devices(&doc);
        let err = resolve(&d, "SW1").unwrap_err();
        assert!(err.contains("names 2 devices"), "{err}");
        assert_eq!(resolve(&d, "192.0.2.99").unwrap().id, "n7");
        // And so are two of one name on one page.
        let mut doc = fixture::document();
        let mut twin = doc["pages"][0]["nodes"][1].clone();
        twin["id"] = serde_json::json!("n9");
        doc["pages"][0]["nodes"].as_array_mut().unwrap().push(twin);
        assert!(resolve(&devices(&doc), "RTR1")
            .unwrap_err()
            .contains("names 2 devices"));
    }

    /// The window resolves names by the same rule; both read these cases.
    #[test]
    fn names_resolve_as_the_shared_cases_say() {
        let cases: Value =
            serde_json::from_str(include_str!("../../fixtures/device-names.json")).unwrap();
        let d = devices(&cases["document"]);
        assert_eq!(
            distinct(&d).len() as u64,
            cases["devices"].as_u64().unwrap()
        );
        for case in cases["cases"].as_array().unwrap() {
            let (name, expect) = (
                case["name"].as_str().unwrap(),
                case["expect"].as_str().unwrap(),
            );
            let got = match resolve(&d, name) {
                Ok(found) => found.id.clone(),
                Err(e) if e.contains("names ") => "ambiguous".to_string(),
                Err(_) => "none".to_string(),
            };
            assert_eq!(got, expect, "{name:?}");
        }
    }

    #[test]
    fn the_pages_are_listed_with_what_each_holds() {
        let doc = fixture::document_drawn_twice();
        let p = pages(&doc);
        assert_eq!(
            p.iter()
                .map(|x| (x.name.as_str(), x.active, x.devices, x.links))
                .collect::<Vec<_>>(),
            [
                ("Core", true, 2, 1),
                ("Branch", false, 1, 0),
                ("Servers", false, 2, 1)
            ],
            "a note is not a device and its leader line is not a link"
        );
        assert_eq!(links_on(&doc, "Servers").len(), 1);
        assert!(links_on(&doc, "Branch").is_empty());
    }

    #[test]
    fn a_device_is_found_by_any_of_its_names_and_nothing_else_is() {
        let doc = fixture::document();
        let d = devices(&doc);
        for name in [
            "SW1",
            "sw1",
            "sw1.example.test",
            "192.0.2.10",
            "n1",
            " SW1 ",
        ] {
            assert_eq!(resolve(&d, name).unwrap().id, "n1", "{name}");
        }
        let err = resolve(&d, "203.0.113.9").unwrap_err();
        assert!(
            err.contains("not a device of the project open in Corelens"),
            "{err}"
        );
        assert!(resolve(&d, "").is_err());
    }

    #[test]
    fn a_device_is_found_by_the_hostname_discovery_found_at_its_address() {
        let mut d = devices(&fixture::document());
        // A crawl or collection run met "access-switch" at SW1's address,
        // and "elsewhere-sw" at an address no device of the project has.
        with_discovered_names(
            &mut d,
            &[
                ("192.0.2.10".into(), "access-switch".into()),
                ("203.0.113.9".into(), "elsewhere-sw".into()),
            ],
        );
        for name in [
            "access-switch",
            "ACCESS-SWITCH",
            "access-switch.corp.example",
            " access-switch ",
        ] {
            assert_eq!(resolve(&d, name).map(|x| x.id.as_str()), Ok("n1"), "{name}");
        }
        assert!(
            resolve(&d, "elsewhere-sw").is_err(),
            "a name found at no address of this project stays refused"
        );
        // The stored hostname with its domain or without.
        assert_eq!(
            resolve(&d, "sw1.example.test").map(|x| x.id.as_str()),
            Ok("n1")
        );
        assert_eq!(
            resolve(&d, "sw1.other.example").map(|x| x.id.as_str()),
            Ok("n1")
        );
        // What the prompt said, kept as evidence.
        let mut doc = fixture::document();
        doc["pages"][0]["nodes"][0]["data"]["evidence"] = serde_json::json!({ "hostname": { "source": "prompt", "seenAtMs": 1, "detail": "core-sw-01" } });
        assert_eq!(
            resolve(&devices(&doc), "core-sw-01").map(|x| x.id.as_str()),
            Ok("n1")
        );
    }

    /// A project drawn while the two switches of a redundant pair were
    /// taken for one device: the entry CORE-A is managed on its own address
    /// and lists its peer's among its interface addresses. Discovery logged
    /// in at both and met a different host name at each.
    fn pair_drawn_as_one() -> (Value, Vec<(String, String)>) {
        let mut doc = fixture::document();
        doc["pages"][0]["nodes"][0]["data"] = serde_json::json!({
            "label": "CORE-A", "hostname": "CORE-A", "deviceType": "switch", "sshCredentialId": "cred-1", "tags": [],
            "addresses": [
                { "id": "a1", "label": "mgmt0", "address": "192.0.2.11", "isPrimary": true },
                { "id": "a2", "label": "Vlan10", "address": "10.10.10.2", "isPrimary": false },
                { "id": "a3", "label": "mgmt0", "address": "192.0.2.12", "isPrimary": false },
                { "id": "a4", "label": "Vlan10", "address": "10.10.10.3", "isPrimary": false }
            ]
        });
        let found = vec![
            ("192.0.2.11".to_string(), "CORE-A".to_string()),
            ("192.0.2.12".to_string(), "CORE-B".to_string()),
        ];
        (doc, found)
    }

    /// A command addressed to the second switch's management address, or to
    /// its name, goes to that address and not to the first switch, whose
    /// entry lists it. Asked for as the first switch, by any of its own
    /// names or by an interface address nobody logged in at, the session
    /// goes where the first switch is managed, as it always did.
    #[test]
    fn a_command_addressed_to_a_management_address_goes_to_that_address() {
        let (doc, found) = pair_drawn_as_one();
        let mut d = devices(&doc);
        with_discovered_names(&mut d, &found);
        for (asked, dialled, called) in [
            (
                "192.0.2.12",
                "192.0.2.12",
                "CORE-B (listed under CORE-A in the project)",
            ),
            (
                "CORE-B",
                "192.0.2.12",
                "CORE-B (listed under CORE-A in the project)",
            ),
            (
                "core-b.example.test",
                "192.0.2.12",
                "CORE-B (listed under CORE-A in the project)",
            ),
            ("192.0.2.11", "192.0.2.11", "CORE-A"),
            ("CORE-A", "192.0.2.11", "CORE-A"),
            ("n1", "192.0.2.11", "CORE-A"),
            // An interface address: discovery never logged in there.
            ("10.10.10.3", "192.0.2.11", "CORE-A"),
            ("10.10.10.2", "192.0.2.11", "CORE-A"),
        ] {
            let device = resolve(&d, asked).unwrap_or_else(|e| panic!("{asked}: {e}"));
            assert_eq!(device.id, "n1", "{asked}");
            let address = session_address(device, asked, &found).unwrap();
            assert_eq!(address, dialled, "{asked}");
            assert_eq!(label_at(device, &address, &found), called, "{asked}");
        }
    }

    /// One device that discovery reached on two of its own addresses is
    /// still reached where it is managed, whichever address is named.
    #[test]
    fn one_device_met_on_two_of_its_addresses_is_reached_where_it_is_managed() {
        let (mut doc, _) = pair_drawn_as_one();
        doc["pages"][0]["nodes"][0]["data"]["addresses"][2]["label"] = "Loopback0".into();
        let found = vec![
            ("192.0.2.11".to_string(), "core-a.example.test".to_string()),
            ("192.0.2.12".to_string(), "CORE-A".to_string()),
        ];
        let mut d = devices(&doc);
        with_discovered_names(&mut d, &found);
        for asked in ["192.0.2.12", "CORE-A", "core-a"] {
            let device = resolve(&d, asked).unwrap();
            assert_eq!(
                session_address(device, asked, &found).as_deref(),
                Some("192.0.2.11"),
                "{asked}"
            );
        }
    }

    /// Once the second switch has an entry of its own, its management
    /// address and its name mean that entry, although the first switch's
    /// entry still lists the address and discovery's name for it. An
    /// address both hold and neither is managed on still names neither.
    #[test]
    fn a_management_address_names_the_device_managed_on_it() {
        let (mut doc, found) = pair_drawn_as_one();
        doc["pages"][0]["nodes"][1]["data"] = serde_json::json!({
            "label": "CORE-B", "hostname": "CORE-B", "deviceType": "switch", "tags": [],
            "addresses": [
                { "id": "b1", "label": "mgmt0", "address": "192.0.2.12", "isPrimary": true },
                { "id": "b2", "label": "Vlan10", "address": "10.10.10.3", "isPrimary": false },
                { "id": "b3", "label": "Vlan10", "address": "10.10.10.1", "isPrimary": false }
            ]
        });
        doc["pages"][0]["nodes"][0]["data"]["addresses"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({ "id": "a5", "label": "Vlan10", "address": "10.10.10.1", "isPrimary": false }));
        let mut d = devices(&doc);
        with_discovered_names(&mut d, &found);
        for asked in ["192.0.2.12", "CORE-B", "core-b"] {
            let device = resolve(&d, asked).unwrap_or_else(|e| panic!("{asked}: {e}"));
            assert_eq!(device.id, "n2", "{asked}");
            assert_eq!(
                session_address(device, asked, &found).as_deref(),
                Some("192.0.2.12"),
                "{asked}"
            );
        }
        assert_eq!(resolve(&d, "CORE-A").unwrap().id, "n1");
        assert_eq!(resolve(&d, "192.0.2.11").unwrap().id, "n1");
        let err = resolve(&d, "10.10.10.1").unwrap_err();
        assert!(err.contains("names 2 devices"), "{err}");
    }

    #[test]
    fn a_hostname_is_read_off_a_prompt() {
        for (prompt, name) in [
            ("access-switch#", "access-switch"),
            ("access-switch>", "access-switch"),
            ("access-switch(config)#", "access-switch"),
            ("admin@fw-01:~$", "fw-01"),
            ("FGT-01 (root) #", "FGT-01"),
            ("RP/0/RSP0/CPU0:XR-1#", "XR-1"),
            ("RP/0/RP0/CPU0:XR-1(config)#", "XR-1"),
            ("#", ""),
        ] {
            assert_eq!(hostname_from_prompt(prompt), name, "{prompt}");
        }
    }

    #[test]
    fn the_summary_says_what_a_person_needs() {
        let doc = fixture::document();
        let d = devices(&doc);
        let line = d[0].summary();
        assert!(
            line.starts_with(
                "SW1 · switch · Cisco · WS-C2960X-24TS-L · 15.2(4)E7 · 192.0.2.10 (Management)"
            ),
            "{line}"
        );
        assert!(line.ends_with("login saved"));
        assert!(d[1].summary().ends_with("no login saved"));
        assert_eq!(d[0].target().as_deref(), Some("192.0.2.10"));
    }
}
