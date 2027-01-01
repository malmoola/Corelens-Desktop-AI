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
    /// Whether nothing but the assistant or another device's word put this
    /// device in the drawing: the assistant drew it, or a run that never
    /// read it drew it from what a neighbour, a route or a table says. Its
    /// addresses are then nobody's who may send a login there, until the
    /// engineer gives it a login of its own.
    pub(crate) fn hearsay(&self) -> bool {
        if self.has_login() {
            return false;
        }
        let via = self.field("discoveredVia").trim().to_ascii_lowercase();
        if via == "assistant" {
            return true;
        }
        let read = self.data.get("inventory").is_some_and(|i| !i.is_null())
            || ["logged in", "ssh", "ssh login", "snmp"].contains(&via.as_str());
        if read {
            return false;
        }
        let tagged = self
            .data
            .get("tags")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|t| ["seen-only", "inferred", "attached"].contains(&t));
        tagged
            || via == "seen by a neighbour"
            || via.starts_with("answered, and ")
            || via == "named by a default route"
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
    /// hostname and the primary address, case ignored, and the SSH port it
    /// keeps: two boxes can answer on one address, each on its own port.
    fn identity(&self) -> Identity {
        (
            self.label().trim().to_lowercase(),
            self.field("hostname").trim().to_lowercase(),
            self.addresses()
                .into_iter()
                .map(|(_, a)| a.to_lowercase())
                .next()
                .unwrap_or_default(),
            crate::device_port::own(&self.data, crate::device_port::Over::Ssh)
                .map(|p| p.to_string())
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
        if let Some(port) = crate::device_port::own(&self.data, crate::device_port::Over::Ssh) {
            parts.push(format!("SSH on port {port}"));
        }
        // Its own login only: the project's kept logins are tried on a
        // device without one, which the list says under its lines.
        parts.push(if self.has_login() {
            "its own login saved".into()
        } else {
            "no login of its own".into()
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

/// The classes that are shapes drawn about the diagram: a section or a
/// boundary, a box, a circle, a cloud, a callout, a line of text. They are
/// kept as nodes of the device kind, because they are drawn and moved the
/// same way, and are not devices. The page's own list is
/// `SHAPE_DEVICE_TYPES` in `src/types/domain.ts`; a test holds the two
/// together.
const SHAPES: [&str; 8] = [
    "rectangle",
    "rounded",
    "circle",
    "diamond",
    "cloud",
    "text",
    "zone",
    "callout",
];

fn is_shape(data: &Value) -> bool {
    SHAPES.contains(&s(data, "deviceType"))
}

/// The project's devices, every page, in page then drawing order.
pub fn devices(document: &Value) -> Vec<Device> {
    let mut out = drawn(document, false);
    group_drawings(&mut out);
    out
}

/// What is drawn about the diagram, in the same order: sections and
/// boundaries, boxes, clouds, callouts and lines of text.
pub fn shapes(document: &Value) -> Vec<Device> {
    drawn(document, true)
}

/// What a shape is called where an answer names one.
pub fn shape_word(shape: &Device) -> &str {
    match shape.field("deviceType") {
        "zone" => "section",
        "rounded" => "rounded box",
        "rectangle" => "box",
        kind => kind,
    }
}

/// The nodes of the device kind that are shapes, or those that are not.
fn drawn(document: &Value, wanted_shapes: bool) -> Vec<Device> {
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
            if is_shape(data) != wanted_shapes {
                continue;
            }
            out.push(Device {
                id: s(node, "id").to_string(),
                page: page_name.clone(),
                data: data.clone(),
                aliases: Vec::new(),
                drawings: Vec::new(),
            });
        }
    }
    out
}

/// The name, the hostname, the primary address and the SSH port of a
/// drawing.
type Identity = (String, String, String, String);

/// Whether two identities do not contradict each other: the same name,
/// and a hostname, a primary address and a port that agree wherever both
/// drawings carry one.
fn agree(a: &Identity, b: &Identity) -> bool {
    let fits = |x: &str, y: &str| x.is_empty() || y.is_empty() || x == y;
    !a.0.is_empty() && a.0 == b.0 && fits(&a.1, &b.1) && fits(&a.2, &b.2) && fits(&a.3, &b.3)
}

/// Tells every drawing which others are drawings of the same device: the
/// same name on different pages, with nothing that says they differ. Two
/// things of one name on one page are two things, as they always were.
/// Of two boxes of one name behind one address, a drawing that keeps no
/// port is the one on the usual port: where its page shows the box that
/// keeps a port as well, it is not taken for another drawing of that one.
fn group_drawings(all: &mut [Device]) {
    let identities: Vec<Identity> = all.iter().map(Device::identity).collect();
    // Whether the page of drawing `i` has another of its name and address
    // that keeps `port`.
    let beside = |i: usize, port: &str| {
        let mut with = identities[i].clone();
        with.3 = port.to_string();
        identities
            .iter()
            .enumerate()
            .any(|(k, id)| k != i && all[k].page == all[i].page && id.3 == port && agree(id, &with))
    };
    let one = |a: usize, b: usize| {
        let (pa, pb) = (&identities[a].3, &identities[b].3);
        agree(&identities[a], &identities[b])
            && (pa == pb
                || (!pa.is_empty() || !beside(a, pb)) && (!pb.is_empty() || !beside(b, pa)))
    };
    // Each group: the indexes of its drawings, in page order.
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut by_name: std::collections::HashMap<&str, Vec<usize>> = std::collections::HashMap::new();
    for (i, id) in identities.iter().enumerate() {
        let joined = by_name.get(id.0.as_str()).and_then(|candidates| {
            candidates.iter().copied().find(|g| {
                groups[*g]
                    .iter()
                    .all(|m| all[*m].page != all[i].page && one(*m, i))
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
    /// Notes, sections and drawn shapes are not counted.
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
                                && !x.get("data").is_some_and(is_shape)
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
    let t = t.split([':', '(']).next().unwrap_or("");
    // VRP and Comware write `<SW-1>` and `[SW-1]`, RouterOS and a Linux
    // shell `[admin@SW-1]`.
    t.trim_start_matches(['<', '[', '~', '*', ' '])
        .trim_end_matches([']', '~', ' '])
        .to_string()
}

/// A device discovery met: the address it was reached on, what it called
/// itself, and the port it was logged in to on, where that is known (not
/// for one reached through a neighbour, or read over SNMP or an API).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Met {
    pub address: String,
    pub name: String,
    pub port: Option<u16>,
}

impl From<(String, String)> for Met {
    fn from((address, name): (String, String)) -> Met {
        Met {
            address,
            name,
            port: None,
        }
    }
}

/// Of what discovery met at one address, `here`, what was this device. Two
/// boxes can answer on one address, each on its own port, and the name of
/// one is not the other's: a name another device drawn there calls itself
/// is that device's, and so is one met on the port another keeps. Of what
/// is left, a device that keeps a port is what was met on it. One that
/// keeps none is whatever was met, where that was one box; of several, the
/// one it calls itself, else the one on SSH's own port, which is where it
/// is dialled. `there`: the devices drawn at the address, this one among
/// them.
fn met_as<'m>(device: &Device, address: &str, there: &[&Device], here: &[&'m Met]) -> Vec<&'m Met> {
    let own = |d: &Device| crate::device_port::own(&d.data, crate::device_port::Over::Ssh);
    let others: Vec<&Device> = there
        .iter()
        .copied()
        .filter(|d| !device.same_as(d))
        .collect();
    let mut mine: Vec<&Met> = here
        .iter()
        .copied()
        .filter(|m| device.calls_itself(&m.name) || !others.iter().any(|d| d.calls_itself(&m.name)))
        .collect();
    let managed = device
        .target()
        .is_none_or(|t| t.eq_ignore_ascii_case(address));
    let kept = there
        .iter()
        .filter(|d| managed && device.same_as(d))
        .find_map(|d| own(d));
    if let Some(kept) = kept {
        mine.retain(|m| m.port.is_none_or(|p| p == kept));
        return mine;
    }
    mine.retain(|m| {
        m.port
            .is_none_or(|p| !others.iter().any(|d| own(d) == Some(p)))
    });
    if several_boxes(&mine) {
        let dialled = mine
            .iter()
            .filter(|m| managed && device.calls_itself(&m.name))
            .find_map(|m| m.port)
            .unwrap_or(22);
        let called: Vec<&str> = mine
            .iter()
            .filter(|m| m.port == Some(dialled))
            .map(|m| m.name.as_str())
            .collect();
        let called: Vec<String> = called.into_iter().map(str::to_string).collect();
        mine.retain(|m| m.port.is_none() || called.iter().any(|n| same_name(n, &m.name)));
    }
    mine
}

/// Whether what discovery met at one address was more than one box: two
/// names, each on a port of its own.
fn several_boxes(met: &[&Met]) -> bool {
    met.iter().any(|a| {
        met.iter().any(|b| {
            a.port.is_some() && b.port.is_some() && a.port != b.port && !same_name(&a.name, &b.name)
        })
    })
}

/// The names of the box a session to `address` on `port` reaches, asked for
/// as `asked`: what an approval, the name typed for it and the records call
/// it. At the address `device` is managed on, what discovery met there that
/// was it. At another address of its entry the box is another device, and
/// its name is what was met on that very port; the entry's own name is not
/// one of them. Where several boxes were met at the address and none on
/// the port, or one asked for by name was met on another port, which box
/// would answer is not known, and the reason not to dial it is given.
pub fn named_at(
    drawn: &[Device],
    device: &Device,
    (address, port): (&str, u16),
    names: &[Met],
    asked: &str,
) -> Result<Vec<String>, String> {
    let as_names = |met: Vec<&Met>| -> Vec<String> {
        met.into_iter().map(|m| m.name.trim().to_string()).collect()
    };
    if device
        .target()
        .is_none_or(|t| t.eq_ignore_ascii_case(address))
    {
        return Ok(as_names(met_there(drawn, device, address, names)));
    }
    let there: Vec<&Device> = drawn
        .iter()
        .filter(|d| d.answers_at(address) && !device.same_as(d))
        .collect();
    let keeps = |d: &Device| crate::device_port::own(&d.data, crate::device_port::Over::Ssh);
    let mine: Vec<&Met> = names
        .iter()
        .filter(|m| m.address.trim().eq_ignore_ascii_case(address) && !m.name.trim().is_empty())
        .filter(|m| {
            !there
                .iter()
                .any(|d| d.calls_itself(&m.name) || (m.port.is_some() && keeps(d) == m.port))
        })
        .collect();
    let on_port: Vec<&Met> = mine
        .iter()
        .copied()
        .filter(|m| m.port == Some(port))
        .collect();
    let found = if !on_port.is_empty() {
        on_port
    } else if several_boxes(&mine) {
        Vec::new()
    } else {
        mine.clone()
    };
    let wanted = asked.trim().to_lowercase();
    let is_it = wanted == address.trim().to_lowercase()
        || !mine.iter().any(|m| means(&wanted, &m.name))
        || found.iter().any(|m| means(&wanted, &m.name));
    if !found.is_empty() && is_it {
        return Ok(as_names(found));
    }
    let mut met: Vec<String> = mine
        .iter()
        .map(|m| match m.port {
            Some(p) => format!("{} on port {p}", m.name.trim()),
            None => m.name.trim().to_string(),
        })
        .collect();
    met.dedup();
    let met = if met.is_empty() {
        "discovery met no device there that is not another entry of the project".to_string()
    } else {
        format!("discovery met {} there", met.join(", "))
    };
    Err(format!(
        "{address} is listed under {} in the project, but it is not the address {} is managed on, and which device would answer there on port {port} is not known: {met}. Nothing was dialled. The device meant needs an entry of its own in the project, with this address and, in its inspector, its SSH port.",
        device.label(),
        device.label()
    ))
}

/// Gives each device the hostnames discovery found at its addresses, from
/// crawls and collection runs, the newest first. A name found at an
/// address no device has names nothing, and one of the box behind another
/// port of the address is not this device's ([`met_as`]).
pub fn with_discovered_names(devices: &mut [Device], names: &[Met]) {
    use std::collections::HashMap;
    let mut by_address: HashMap<String, Vec<&Met>> = HashMap::new();
    for m in names {
        let address = m.address.trim().to_lowercase();
        if address.is_empty() || m.name.trim().is_empty() {
            continue;
        }
        let here = by_address.entry(address).or_default();
        if !here
            .iter()
            .any(|x| x.port == m.port && x.name.eq_ignore_ascii_case(&m.name))
        {
            here.push(m);
        }
    }
    if by_address.is_empty() {
        return;
    }
    let at: Vec<Vec<String>> = devices
        .iter()
        .map(|d| {
            let mut own: Vec<String> = d
                .addresses()
                .into_iter()
                .map(|(_, a)| a)
                .chain(d.target())
                .map(|a| a.trim().to_lowercase())
                .filter(|a| by_address.contains_key(a))
                .collect();
            own.dedup();
            own
        })
        .collect();
    let mut drawn_at: HashMap<&str, Vec<&Device>> = HashMap::new();
    for (d, addresses) in devices.iter().zip(&at) {
        for a in addresses {
            drawn_at.entry(a.as_str()).or_default().push(d);
        }
    }
    let found: Vec<Vec<String>> = devices
        .iter()
        .zip(&at)
        .map(|(d, addresses)| {
            addresses
                .iter()
                .flat_map(|a| met_as(d, a, &drawn_at[a.as_str()], &by_address[a]))
                .map(|m| m.name.trim().to_string())
                .collect()
        })
        .collect();
    for (d, names) in devices.iter_mut().zip(found) {
        for name in names {
            if !d.aliases.iter().any(|a| a.eq_ignore_ascii_case(&name)) {
                d.aliases.push(name);
            }
        }
    }
}

/// What discovery met at `address` that was `device`, one of `drawn`.
pub fn met_there<'m>(
    drawn: &[Device],
    device: &Device,
    address: &str,
    names: &'m [Met],
) -> Vec<&'m Met> {
    let address = address.trim();
    let there: Vec<&Device> = drawn.iter().filter(|d| d.answers_at(address)).collect();
    let here: Vec<&Met> = names
        .iter()
        .filter(|m| m.address.trim().eq_ignore_ascii_case(address) && !m.name.trim().is_empty())
        .collect();
    met_as(device, address, &there, &here)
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

/// Whether two host names are one, with a domain or without.
pub(crate) fn same_name(a: &str, b: &str) -> bool {
    means(&a.trim().to_lowercase(), b)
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

    /// Whether `address` is one of the device's own.
    pub(crate) fn answers_at(&self, address: &str) -> bool {
        let address = address.trim();
        self.addresses()
            .iter()
            .any(|(_, a)| a.eq_ignore_ascii_case(address))
            || self
                .target()
                .is_some_and(|t| t.eq_ignore_ascii_case(address))
    }

    /// Whether `name` is one the device carries itself, with its domain or
    /// without, case ignored: not one it has only because discovery met it
    /// at an address of the device, which another box may answer on too.
    pub(crate) fn calls_itself(&self, name: &str) -> bool {
        let wanted = name.trim().to_lowercase();
        !wanted.is_empty() && self.own_names().iter().any(|n| means(&wanted, n))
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
/// `found` is what discovery met, and where. An address of
/// the entry that discovery never logged in to (an interface's) is not
/// dialled for being named: the session goes where the device is managed.
pub fn session_address(device: &Device, wanted: &str, found: &[Met]) -> Option<String> {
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
        found.iter().any(|m| {
            m.address.trim().eq_ignore_ascii_case(&primary) && means(&name.to_lowercase(), &m.name)
        })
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
            found.iter().any(|Met { address, name, .. }| {
                address.trim().eq_ignore_ascii_case(a)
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
/// discovery found there (the address, where none is known) with the entry
/// it is listed under.
pub fn label_at(device: &Device, address: &str, found: &[Met]) -> String {
    let label = device.label().to_string();
    if device
        .target()
        .is_some_and(|primary| primary.eq_ignore_ascii_case(address))
    {
        return label;
    }
    match found
        .iter()
        .find(|m| m.address.trim().eq_ignore_ascii_case(address) && !m.name.trim().is_empty())
    {
        Some(Met { name, .. }) => format!("{}{LISTED_UNDER}{label}{IN_THE_PROJECT}", name.trim()),
        // Not the device the entry is named for, whatever it is.
        None => format!("{}{LISTED_UNDER}{label}{IN_THE_PROJECT}", address.trim()),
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
    let found: Vec<Met> = device
        .aliases
        .iter()
        .map(|name| (address.to_string(), name.clone()).into())
        .collect();
    label_at(device, address, &found)
}

/// The name of the device a session to `address` reaches, for a device
/// prepared for that session: the host name discovery found there where
/// that is another address of the entry than the one it is managed on (the
/// address itself where no name is known: the entry's label is another
/// device's), else the entry's label. One name, as an approval shows it, as
/// the engineer types it and as the records keep it.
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
        .unwrap_or(address.trim())
        .to_string()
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

    /// The same project with what is drawn about it: a section round the
    /// two devices, a cloud with an address SW1 is linked to, and a line of
    /// text. None of the three is a device.
    pub fn document_with_shapes() -> Value {
        let mut doc = document();
        let core = &mut doc["pages"][0];
        core["nodes"].as_array_mut().unwrap().extend([
            json!({ "id": "z1", "type": "device", "data": { "label": "Server room", "deviceType": "zone", "tags": [], "addresses": [] } }),
            json!({ "id": "c1", "type": "device", "data": { "label": "Provider", "deviceType": "cloud", "tags": [],
                "addresses": [{ "id": "a9", "label": "", "address": "203.0.113.9", "isPrimary": true }] } }),
            json!({ "id": "t1", "type": "device", "data": { "label": "Floor 2", "deviceType": "text", "tags": [], "addresses": [] } }),
        ]);
        core["edges"].as_array_mut().unwrap().push(
            json!({ "id": "e9", "source": "n2", "target": "c1", "data": { "sourcePortLabel": "Gi0/1", "targetPortLabel": "", "label": "" } }),
        );
        doc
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
    /// A section, a cloud and a line of text are kept as nodes of the
    /// device kind, because they are drawn the same way. They are not
    /// devices: there is nothing to log in to, back up or diagnose.
    #[test]
    fn a_shape_is_not_a_device() {
        let doc = fixture::document_with_shapes();
        let all = devices(&doc);
        let names: Vec<&str> = all.iter().map(Device::label).collect();
        assert_eq!(names, ["SW1", "RTR1", "FW1"]);
        assert!(resolve(&all, "Server room").is_err());
        assert!(resolve(&all, "203.0.113.9").is_err());
        assert_eq!(pages(&doc)[0].devices, 2);
        let about = shapes(&doc);
        let drawn: Vec<(&str, &str)> = about.iter().map(|x| (x.label(), shape_word(x))).collect();
        assert_eq!(
            drawn,
            [
                ("Server room", "section"),
                ("Provider", "cloud"),
                ("Floor 2", "text")
            ]
        );
    }

    /// The page and the tools say the same of what is a shape.
    #[test]
    fn the_shapes_are_the_page_s_own() {
        let page = include_str!("../../../src/types/domain.ts");
        let list = page
            .split("SHAPE_DEVICE_TYPES: ReadonlySet<string> = new Set([")
            .nth(1)
            .and_then(|r| r.split("])").next())
            .expect("the page's list of shapes");
        let theirs: Vec<&str> = list.split('\'').skip(1).step_by(2).collect();
        assert_eq!(theirs, SHAPES);
    }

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
            line.ends_with("its own login saved · drawn on: Core, Servers"),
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

    fn met(address: &str, name: &str, port: Option<u16>) -> Met {
        Met {
            address: address.into(),
            name: name.into(),
            port,
        }
    }

    /// Two boxes behind one address, each on its own port: the name a run
    /// found on one port was given to every device drawn at the address,
    /// so one was found by the other's name.
    #[test]
    fn a_name_is_the_box_s_on_the_port_it_was_found_on() {
        let node = |id: &str, label: &str, port: Option<u16>| {
            let mut data = serde_json::json!({
                "label": label, "deviceType": "switch",
                "addresses": [{ "id": "a", "label": "mgmt", "address": "192.0.2.1", "isPrimary": true }]
            });
            if let Some(p) = port {
                data["sshPort"] = p.into();
            }
            serde_json::json!({ "id": id, "type": "device", "data": data })
        };
        let named = |nodes: Vec<Value>, found: &[Met]| -> Vec<Vec<String>> {
            let doc =
                serde_json::json!({ "pages": [{ "id": "p", "name": "Page 1", "nodes": nodes }] });
            let mut d = devices(&doc);
            with_discovered_names(&mut d, found);
            d.into_iter().map(|d| d.aliases).collect()
        };
        let both = [
            met("192.0.2.1", "edge-b", Some(2202)),
            met("192.0.2.1", "edge-a", Some(2201)),
        ];
        // Each keeps its port.
        let two = vec![
            node("n1", "Left", Some(2201)),
            node("n2", "Right", Some(2202)),
        ];
        assert_eq!(named(two, &both), [["edge-a"], ["edge-b"]]);
        // One keeps a port: the other box is the other.
        let one = vec![node("n1", "Left", None), node("n2", "Right", Some(2202))];
        assert_eq!(named(one, &both), [["edge-a"], ["edge-b"]]);
        // One drawn, which calls itself what was met on one of the ports.
        let alone = named(vec![node("n1", "EDGE-A", None)], &both);
        assert_eq!(alone, [["edge-a"]]);
        // One drawn under a name of its own: neither, for which it is is
        // not known, or the one where it is dialled.
        let own = || vec![node("n1", "Gateway", None)];
        assert_eq!(named(own(), &both), [Vec::<String>::new()]);
        let usual = [
            met("192.0.2.1", "edge-b", Some(2202)),
            met("192.0.2.1", "edge-a", Some(22)),
        ];
        assert_eq!(named(own(), &usual), [["edge-a"]]);
        // One box there, whatever its port, or a port nobody kept: its
        // name is the device's, as it always was.
        for port in [Some(2202), Some(22), None] {
            let found = [met("192.0.2.1", "edge-b", port)];
            assert_eq!(named(own(), &found), [["edge-b"]], "{port:?}");
        }
        // One box met on two ports, over SSH and telnet.
        let same = [
            met("192.0.2.1", "edge-a", Some(23)),
            met("192.0.2.1", "edge-a.example.test", Some(22)),
        ];
        assert_eq!(named(own(), &same), [["edge-a", "edge-a.example.test"]]);
    }

    #[test]
    fn a_device_is_found_by_the_hostname_discovery_found_at_its_address() {
        let mut d = devices(&fixture::document());
        // A crawl or collection run met "access-switch" at SW1's address,
        // and "elsewhere-sw" at an address no device of the project has.
        with_discovered_names(
            &mut d,
            &[
                met("192.0.2.10", "access-switch", None),
                met("203.0.113.9", "elsewhere-sw", None),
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
    fn pair_drawn_as_one() -> (Value, Vec<Met>) {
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
            met("192.0.2.11", "CORE-A", None),
            met("192.0.2.12", "CORE-B", None),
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
        // No name known at the other address: the address, never the entry's
        // name, which is another device's.
        let entry = &devices(&doc)[0];
        assert_eq!(name_at(entry, "192.0.2.12"), "192.0.2.12");
        assert_eq!(
            called(entry, "192.0.2.12"),
            "192.0.2.12 (listed under CORE-A in the project)"
        );
        assert_eq!(name_at(entry, "192.0.2.11"), "CORE-A");
    }

    /// One device that discovery reached on two of its own addresses is
    /// still reached where it is managed, whichever address is named.
    #[test]
    fn one_device_met_on_two_of_its_addresses_is_reached_where_it_is_managed() {
        let (mut doc, _) = pair_drawn_as_one();
        doc["pages"][0]["nodes"][0]["data"]["addresses"][2]["label"] = "Loopback0".into();
        let found = vec![
            met("192.0.2.11", "core-a.example.test", None),
            met("192.0.2.12", "CORE-A", None),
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
            ("<ACC-1>", "ACC-1"),
            ("[ACC-1]", "ACC-1"),
            ("[~ACC-1]", "ACC-1"),
            ("[admin@RTR-1] >", "RTR-1"),
            ("[root@leaf-1 ~]#", "leaf-1"),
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
        assert!(line.ends_with("its own login saved"));
        assert!(d[1].summary().ends_with("no login of its own"));
        assert_eq!(d[0].target().as_deref(), Some("192.0.2.10"));
    }
}
