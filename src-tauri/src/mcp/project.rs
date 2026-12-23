//! The open project's devices and links, as the tools see them.
//!
//! Read from the saved document — the same JSON the window saves — so a
//! device is exactly what the diagram shows. A device is named the way a
//! person would name it (its label, hostname, any of its addresses, or its
//! id), and only a device of this project resolves: anything else is
//! refused, which is what keeps every tool inside the customer in hand.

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
        Some((_, name)) => format!("{} (listed under {label} in the project)", name.trim()),
        None => label,
    }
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
    // Several devices can carry one address or one discovered name: a
    // device lists every address on its interfaces, and an entry that once
    // stood for both switches of a pair lists its peer's. The one whose own
    // it is (its id, its own name, the address it is managed on) is the
    // one meant; where that is not exactly one device, nothing is guessed.
    if exact.len() > 1 {
        let owners: Vec<&Device> = exact.iter().copied().filter(|d| d.owns(wanted)).collect();
        if let [one] = owners.as_slice() {
            return Ok(one);
        }
    }
    match exact.as_slice() {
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
