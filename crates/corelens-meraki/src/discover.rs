//! An estate read from the Dashboard, in the shape a crawl produces.
//!
//! "we need to discover the meraki the same way we are discovering any other
//! networks" — so this is a *discovery*, not another screen. What it produces
//! is devices and links, and they land on the diagram through the same review
//! and reconcile path a crawl's results do.
//!
//! **It cannot be the crawler, and this is why.** MR, MS and MX have no
//! command line. There is nothing to log into, no `show` to parse, and no
//! neighbour discovery to read — every fact here comes from the Dashboard
//! instead. What is *the same* is the shape: a device with a name, a model, a
//! class, addresses and a serial, and links that something actually reported.
//!
//! **Links come from the estate's own topology**, not from inference. Meraki
//! answers `/networks/{id}/topology/linkLayer` with the links it has observed;
//! a link this cannot see is left undrawn rather than guessed at.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::api::{Device, DeviceKind, Network, Organization};
use crate::Client;

/// One device on the estate, as the Dashboard describes it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FoundDevice {
    /// What it is called in the dashboard, or its serial where it has no name.
    pub name: String,
    pub serial: String,
    pub model: Option<String>,
    pub mac: Option<String>,
    /// Its LAN address, where the dashboard reports one.
    pub address: Option<String>,
    /// `appliance`, `switch`, `wireless`, `camera`, `cellular`, `sensor`.
    pub kind: String,
    /// Whether the organisation reports it online.
    pub status: Option<String>,
    pub firmware: Option<String>,
    /// The network it belongs to, so several networks can be read at once.
    pub network: String,
    pub notes: Option<String>,
}

/// A cable the estate itself reports.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FoundLink {
    /// The serial at each end, where the node resolves to a device.
    pub from_serial: String,
    pub to_serial: String,
    pub from_port: Option<String>,
    pub to_port: Option<String>,
}

/// What one read of an estate found.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub devices: Vec<FoundDevice>,
    pub links: Vec<FoundLink>,
    /// What could not be read, in words, so a thin result is explained rather
    /// than mistaken for a small estate.
    pub notes: Vec<String>,
}

fn kind_word(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Appliance => "appliance",
        DeviceKind::Switch => "switch",
        DeviceKind::Wireless => "wireless",
        DeviceKind::Camera => "camera",
        DeviceKind::Cellular => "cellular",
        DeviceKind::Sensor => "sensor",
        DeviceKind::Other => "other",
    }
}

/// The devices of one network, as found devices.
pub fn devices_of(
    network: &Network,
    devices: &[Device],
    status_of: impl Fn(&str) -> Option<String>,
) -> Vec<FoundDevice> {
    devices
        .iter()
        .map(|d| FoundDevice {
            // A device with no name is still a device; its serial is the only
            // thing it is certain to have, and drawing it as "" would lose it.
            name: d
                .name
                .clone()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| d.serial.clone()),
            serial: d.serial.clone(),
            model: d.model.clone(),
            mac: d.mac.clone(),
            address: d.lan_ip.clone().filter(|a| !a.trim().is_empty()),
            kind: kind_word(d.kind()).to_string(),
            status: status_of(&d.serial),
            firmware: d.firmware.clone(),
            network: network.name.clone(),
            notes: d.notes.clone().filter(|n| !n.trim().is_empty()),
        })
        .collect()
}

/// The links of one network's layer-two topology.
///
/// Meraki describes a link as two `ends`, each with a `node` and a `device`.
/// A node that resolves to no device is a client or something unmanaged: real,
/// but not a device this draws, so the link is dropped rather than drawn to a
/// stub.
///
/// Each end's `discovered` block names that end's own port as LLDP and CDP
/// reported it (`lldp.portId`, `cdp.portId`, `lldp.portDescription`). Either
/// protocol may be present with no port, or be `null`, so each is tried in
/// turn before an end is left without one; that is what keeps the switch's
/// port on the switch's end when only CDP named it. An end that carries only
/// a node reference is resolved through the topology's `nodes` list.
///
/// Which end a reported port is filed under is not always the end that owns
/// it: one estate's topology gave an access point's own "Port 0" under its
/// switch's end on some links and under the access point's end on others.
/// So each report's two ports are checked against what each device's ports
/// can be called (`settle_ends`) before the report is merged with any other.
pub fn links_of(topology: &Value, devices: &[FoundDevice]) -> Vec<FoundLink> {
    let Some(links) = topology.get("links").and_then(|l| l.as_array()) else {
        return Vec::new();
    };
    let nodes: Vec<&Value> = topology
        .get("nodes")
        .and_then(|n| n.as_array())
        .map(|a| a.iter().collect())
        .unwrap_or_default();
    let text = |v: Option<&Value>| -> Option<String> {
        v.and_then(|s| s.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let serial_of = |end: &Value| -> Option<String> {
        text(end.get("device").and_then(|d| d.get("serial"))).or_else(|| {
            let id = text(end.get("node").and_then(|n| n.get("derivedId")))?;
            nodes
                .iter()
                .find(|n| text(n.get("derivedId")).as_deref() == Some(id.as_str()))
                .and_then(|n| text(n.get("device").and_then(|d| d.get("serial"))))
        })
    };
    let port_of = |end: &Value| -> Option<String> {
        let found = end.get("discovered")?;
        let lldp = found.get("lldp");
        let cdp = found.get("cdp");
        text(lldp.and_then(|p| p.get("portId")))
            .or_else(|| text(cdp.and_then(|p| p.get("portId"))))
            .or_else(|| text(lldp.and_then(|p| p.get("portDescription"))))
    };
    // Two ports agree when they are the same or one of them is unknown.
    let agree = |x: &Option<String>, y: &Option<String>| match (x, y) {
        (Some(x), Some(y)) => x == y,
        _ => true,
    };

    let mut out: Vec<FoundLink> = Vec::new();
    for link in links {
        let Some(ends) = link.get("ends").and_then(|e| e.as_array()) else {
            continue;
        };
        if ends.len() < 2 {
            continue;
        }
        let (Some(a), Some(b)) = (serial_of(&ends[0]), serial_of(&ends[1])) else {
            continue;
        };
        if a == b {
            continue;
        }
        let (a_port, b_port) = settle_ends(
            devices.iter().find(|d| d.serial == a),
            devices.iter().find(|d| d.serial == b),
            port_of(&ends[0]),
            port_of(&ends[1]),
        );

        // The same cable is reported from both ends; one link is one line.
        // The second report fills in a port the first lacked, each port
        // staying with the device it belongs to. Two cables between the same
        // pair, on different ports, stay two lines.
        let same = out.iter_mut().find(|l| {
            if l.from_serial == a && l.to_serial == b {
                agree(&l.from_port, &a_port) && agree(&l.to_port, &b_port)
            } else if l.from_serial == b && l.to_serial == a {
                agree(&l.from_port, &b_port) && agree(&l.to_port, &a_port)
            } else {
                false
            }
        });
        if let Some(seen) = same {
            let (seen_a, seen_b) = if seen.from_serial == a {
                (&mut seen.from_port, &mut seen.to_port)
            } else {
                (&mut seen.to_port, &mut seen.from_port)
            };
            if seen_a.is_none() {
                *seen_a = a_port;
            }
            if seen_b.is_none() {
                *seen_b = b_port;
            }
            continue;
        }
        out.push(FoundLink {
            from_serial: a,
            to_serial: b,
            from_port: a_port,
            to_port: b_port,
        });
    }
    out
}

/// Whether a device's own ports are known never to carry an IOS interface
/// name: a Meraki access point, camera, sensor, appliance or classic MS
/// switch, whose ports are "Port 0", "port1", "wired0", "eth0" or a bare
/// number. An MS390, and any Catalyst the Dashboard manages or monitors, may
/// well name its ports the IOS way, so it gives no evidence either way.
fn meraki_named(device: Option<&FoundDevice>) -> bool {
    let Some(d) = device else {
        return false;
    };
    if matches!(d.kind.as_str(), "wireless" | "camera" | "sensor") {
        return true;
    }
    let model = d.model.as_deref().unwrap_or("").trim().to_ascii_uppercase();
    let classic_ms = model.starts_with("MS")
        && !model.starts_with("MS390")
        && model[2..].starts_with(|c: char| c.is_ascii_digit());
    let appliance = model.starts_with("MX") || model.starts_with("MG") || model.starts_with('Z');
    classic_ms || appliance
}

/// Whether a port is written as an IOS interface: a word, then numbers with
/// slashes between them (`Fi1/0/15`, `TenGigabitEthernet1/1/5`).
fn is_ios_interface(port: &str) -> bool {
    let p = port.trim();
    let digits = p.trim_start_matches(|c: char| c.is_ascii_alphabetic() || c == '-');
    digits.len() < p.len()
        && digits.contains('/')
        && digits
            .chars()
            .all(|c| c.is_ascii_digit() || c == '/' || c == '.' || c == ':')
}

/// Whether `port` could be a port of `device`: `Some(false)` only where the
/// device's own naming rules it out.
fn could_own(device: Option<&FoundDevice>, port: &Option<String>) -> Option<bool> {
    let port = port.as_deref()?;
    meraki_named(device).then(|| !is_ios_interface(port))
}

/// The two ports of one report, each on the end that owns it.
///
/// Turned round only on evidence: where a port filed under one end cannot be
/// that device's (an IOS interface name on an access point or a classic MS
/// switch) and, turned round, neither port is ruled out. Anything less
/// certain is left as reported.
pub(crate) fn settle_ends(
    a: Option<&FoundDevice>,
    b: Option<&FoundDevice>,
    a_port: Option<String>,
    b_port: Option<String>,
) -> (Option<String>, Option<String>) {
    let wrong = could_own(a, &a_port) == Some(false) || could_own(b, &b_port) == Some(false);
    let turned_fits = could_own(a, &b_port) != Some(false) && could_own(b, &a_port) != Some(false);
    if wrong && turned_fits {
        (b_port, a_port)
    } else {
        (a_port, b_port)
    }
}

impl Client {
    /// Reads one organisation's networks into devices and links.
    ///
    /// One read of the user's own estate, started by hand. Not a crawl of
    /// Meraki's cloud, stands unchanged.
    pub async fn discover(
        &self,
        organization: &Organization,
        networks: &[Network],
        mut progress: impl FnMut(usize, usize, &str),
    ) -> Found {
        let mut found = Found::default();

        // Statuses are organisation-wide and cost one paged read for the lot,
        // rather than one per network.
        let statuses: Vec<Value> = self
            .get_paged(
                &format!("/organizations/{}/devices/statuses", organization.id),
                &[("perPage", "1000".to_string())],
            )
            .await
            .unwrap_or_else(|e| {
                found
                    .notes
                    .push(format!("Device statuses could not be read: {e}"));
                Vec::new()
            });
        let status_of = |serial: &str| -> Option<String> {
            statuses
                .iter()
                .find(|s| s.get("serial").and_then(|v| v.as_str()) == Some(serial))
                .and_then(|s| s.get("status"))
                .and_then(|v| v.as_str())
                .map(str::to_string)
        };

        for (i, network) in networks.iter().enumerate() {
            progress(i, networks.len(), &network.name);

            match self.devices(&network.id).await {
                Ok(devices) => found
                    .devices
                    .extend(devices_of(network, &devices, status_of)),
                Err(e) => found
                    .notes
                    .push(format!("{}: devices could not be read: {e}", network.name)),
            }

            match self
                .get::<Value>(&format!("/networks/{}/topology/linkLayer", network.id), &[])
                .await
            {
                Ok(topology) => {
                    let links = links_of(&topology, &found.devices);
                    found.links.extend(links);
                }
                Err(e) => found.notes.push(format!(
                    "{}: the topology could not be read, so its links are not drawn: {e}",
                    network.name
                )),
            }
        }

        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn network() -> Network {
        Network {
            id: "N_1".into(),
            name: "Site".into(),
            product_types: vec!["switch".into()],
            organization_id: None,
            time_zone: None,
            tags: Vec::new(),
        }
    }

    #[test]
    fn a_device_with_no_name_keeps_its_serial_rather_than_becoming_blank() {
        let devices: Vec<Device> = serde_json::from_value(json!([
            {"serial": "Q1", "model": "MS120-8", "name": "Closet A", "lanIp": "192.0.2.10"},
            {"serial": "Q2", "model": "MR46", "name": "   "},
            {"serial": "Q3", "model": "MX68"}
        ]))
        .expect("devices");
        let found = devices_of(&network(), &devices, |s| {
            (s == "Q1").then(|| "online".to_string())
        });

        assert_eq!(found[0].name, "Closet A");
        assert_eq!(found[0].kind, "switch");
        assert_eq!(found[0].address.as_deref(), Some("192.0.2.10"));
        assert_eq!(found[0].status.as_deref(), Some("online"));
        // A name of spaces is not a name.
        assert_eq!(found[1].name, "Q2");
        assert_eq!(found[1].kind, "wireless");
        assert_eq!(found[2].name, "Q3");
        assert_eq!(found[2].kind, "appliance");
        // And a device nothing reported on has no status, rather than a guess.
        assert_eq!(found[1].status, None);
    }

    #[test]
    fn a_link_is_drawn_once_even_though_both_ends_report_it() {
        let topology = json!({"links": [
            {"ends": [
                {"device": {"serial": "Q1"}, "discovered": {"lldp": {"portId": "1"}}},
                {"device": {"serial": "Q2"}, "discovered": {"lldp": {"portId": "24"}}}
            ]},
            {"ends": [
                {"device": {"serial": "Q2"}, "discovered": {"lldp": {"portId": "24"}}},
                {"device": {"serial": "Q1"}, "discovered": {"lldp": {"portId": "1"}}}
            ]}
        ]});
        let links = links_of(&topology, &[]);
        assert_eq!(links.len(), 1, "one cable is one line: {links:#?}");
        assert_eq!(links[0].from_port.as_deref(), Some("1"));
    }

    fn found(serial: &str, kind: &str, model: &str) -> FoundDevice {
        FoundDevice {
            name: format!("dev-{serial}"),
            serial: serial.into(),
            model: Some(model.into()),
            mac: None,
            address: None,
            kind: kind.into(),
            status: None,
            firmware: None,
            network: "Site".into(),
            notes: None,
        }
    }

    /// An invented estate: a core switch with IOS-named ports, two access
    /// points and a classic MS access switch.
    fn estate() -> Vec<FoundDevice> {
        vec![
            found("QC-CORE", "switch", "C9300-48UXM"),
            found("QA-AP1", "wireless", "MR46"),
            found("QA-AP2", "wireless", "MR36"),
            found("QS-ACC", "switch", "MS225-48FP"),
        ]
    }

    fn end(serial: &str, port: Option<&str>) -> Value {
        match port {
            Some(p) => json!({"device": {"serial": serial}, "discovered": {"lldp": {"portId": p}}}),
            None => json!({"device": {"serial": serial}}),
        }
    }

    /// The ports of every link between `x` and `y`, as (x's, y's).
    fn ports_of(links: &[FoundLink], x: &str, y: &str) -> Vec<(Option<String>, Option<String>)> {
        links
            .iter()
            .filter_map(|l| {
                if l.from_serial == x && l.to_serial == y {
                    Some((l.from_port.clone(), l.to_port.clone()))
                } else if l.from_serial == y && l.to_serial == x {
                    Some((l.to_port.clone(), l.from_port.clone()))
                } else {
                    None
                }
            })
            .collect()
    }

    fn port(p: &str) -> Option<String> {
        Some(p.to_string())
    }

    #[test]
    fn each_port_stays_with_its_own_device_whichever_end_is_listed_first() {
        let devices = estate();
        for ends in [
            [
                end("QC-CORE", Some("Fi1/0/15")),
                end("QA-AP1", Some("Port 0")),
            ],
            [
                end("QA-AP1", Some("Port 0")),
                end("QC-CORE", Some("Fi1/0/15")),
            ],
        ] {
            let links = links_of(&json!({"links": [{"ends": ends}]}), &devices);
            assert_eq!(
                ports_of(&links, "QC-CORE", "QA-AP1"),
                vec![(port("Fi1/0/15"), port("Port 0"))]
            );
        }
    }

    #[test]
    fn a_port_filed_under_the_wrong_end_goes_back_to_its_own_device() {
        let devices = estate();
        // The access point's "Port 0" under the core's end and the core's
        // port under the access point's, in either order of the ends.
        for ends in [
            [
                end("QC-CORE", Some("Port 0")),
                end("QA-AP2", Some("Fi1/0/9")),
            ],
            [
                end("QA-AP2", Some("Fi1/0/9")),
                end("QC-CORE", Some("Port 0")),
            ],
        ] {
            let links = links_of(&json!({"links": [{"ends": ends}]}), &devices);
            assert_eq!(
                ports_of(&links, "QC-CORE", "QA-AP2"),
                vec![(port("Fi1/0/9"), port("Port 0"))]
            );
        }
        // Switch to switch: a classic MS's own port is never an IOS name.
        for ends in [
            [
                end("QC-CORE", Some("Port 49")),
                end("QS-ACC", Some("Te1/1/5")),
            ],
            [
                end("QS-ACC", Some("Te1/1/5")),
                end("QC-CORE", Some("Port 49")),
            ],
        ] {
            let links = links_of(&json!({"links": [{"ends": ends}]}), &devices);
            assert_eq!(
                ports_of(&links, "QC-CORE", "QS-ACC"),
                vec![(port("Te1/1/5"), port("Port 49"))]
            );
        }
        // A single port under the wrong end moves to its own.
        let links = links_of(
            &json!({"links": [{"ends": [end("QA-AP2", Some("Fi1/0/9")), end("QC-CORE", None)]}]}),
            &devices,
        );
        assert_eq!(
            ports_of(&links, "QC-CORE", "QA-AP2"),
            vec![(port("Fi1/0/9"), None)]
        );
    }

    #[test]
    fn a_cable_reported_from_both_ends_one_report_turned_round_is_one_line_with_its_ports_right() {
        let devices = estate();
        for topology in [
            json!({"links": [
                {"ends": [end("QC-CORE", Some("Fi1/0/9")), end("QA-AP2", Some("Port 0"))]},
                {"ends": [end("QA-AP2", Some("Fi1/0/9")), end("QC-CORE", Some("Port 0"))]}
            ]}),
            json!({"links": [
                {"ends": [end("QA-AP2", Some("Fi1/0/9")), end("QC-CORE", Some("Port 0"))]},
                {"ends": [end("QC-CORE", None), end("QA-AP2", Some("Port 0"))]}
            ]}),
        ] {
            let links = links_of(&topology, &devices);
            assert_eq!(
                ports_of(&links, "QC-CORE", "QA-AP2"),
                vec![(port("Fi1/0/9"), port("Port 0"))],
                "{links:#?}"
            );
        }
    }

    #[test]
    fn without_evidence_the_ports_stay_where_they_were_reported() {
        let devices = [estate(), vec![found("QS-ACC2", "switch", "MS120-8")]].concat();
        // Two classic MS ports: nothing says either is misfiled.
        let links = links_of(
            &json!({"links": [{"ends": [end("QS-ACC", Some("Port 1")), end("QS-ACC2", Some("Port 8"))]}]}),
            &devices,
        );
        assert_eq!(
            ports_of(&links, "QS-ACC", "QS-ACC2"),
            vec![(port("Port 1"), port("Port 8"))]
        );
        // A device the estate's list does not hold gives no evidence.
        let links = links_of(
            &json!({"links": [{"ends": [end("QX-1", Some("Gi1/0/1")), end("QX-2", Some("Port 0"))]}]}),
            &devices,
        );
        assert_eq!(
            ports_of(&links, "QX-1", "QX-2"),
            vec![(port("Gi1/0/1"), port("Port 0"))]
        );
    }

    #[test]
    fn a_link_to_something_that_is_not_a_device_is_not_drawn() {
        // A client, or anything unmanaged: real, but not a device this draws,
        // and a line to a stub is worse than no line.
        let topology = json!({"links": [
            {"ends": [{"device": {"serial": "Q1"}}, {"node": {"type": "client"}}]},
            {"ends": [{"device": {"serial": "Q1"}}, {"device": {"serial": ""}}]},
            {"ends": [{"device": {"serial": "Q1"}}, {"device": {"serial": "Q1"}}]}
        ]});
        assert!(links_of(&topology, &[]).is_empty());
    }

    #[test]
    fn a_topology_that_was_not_returned_is_no_links_rather_than_a_panic() {
        assert!(links_of(&json!({}), &[]).is_empty());
        assert!(links_of(&json!({"links": null}), &[]).is_empty());
        assert!(links_of(&json!([]), &[]).is_empty());
    }
}
