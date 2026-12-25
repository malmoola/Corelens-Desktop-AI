//! Endpoint history across a project's kept collection runs.
//!
//! One run says where each MAC was seen when it was collected. Across the
//! runs a project keeps, the same rows say more: where a MAC has been run
//! after run, which MACs are new since the run before, which moved to
//! another access port, which are gone, and which access ports have
//! learned nothing in run after run. Nothing is asked of a device: every
//! answer is read from rows already kept.
//!
//! Where a MAC was seen is decided as `locate` decides it within one run:
//! a MAC table entry on a port with no LLDP or CDP neighbour that is not a
//! trunk or a bundle to a neighbour is an access port ([`Seen::Edge`]);
//! one learned on a port that leads on to another device is
//! [`Seen::Onward`], which is evidence the MAC was there but not of where
//! it is plugged in. A client a controller or firewall recorded (the
//! `endpoint` table) is [`Seen::Recorded`]: wireless clients roam between
//! access points and networks all day, so a change there is never called
//! a move. Only access ports count for "moved".
//!
//! A MAC missing from the newest run is "gone" only when the newest run
//! read the same devices that saw it last; otherwise the run simply did
//! not look, and it says so ([`Status::NotRecollected`]). The same holds
//! the other way: a MAC only in the newest run is "new" only when an
//! earlier run read a device that sees it now ([`Status::FirstRead`]). A
//! device a run read in part counts as not read, for what is gone and for
//! what is unused; which runs were stopped, and are left out whole, is for
//! whoever hands the runs over. And a MAC any of the runs read as a
//! device's own is that device's in all of them.

use std::collections::{BTreeMap, BTreeSet};

use corelens_diagnose::analyses::canon_port;
use corelens_topology::filters::{is_cluster_mac, is_virtual_router_mac};
use corelens_topology::identity::name_key;
use corelens_topology::ifname::{mac as mac_of, parse, Class, Dialect};
use corelens_topology::inferred::locally_administered;
use corelens_topology::DeviceIn;
use serde::Serialize;

use crate::cite::Coverage;
use crate::queries::{not_a_port, Ctx, Ports, Run};

/// One kept collection run, newest first in the list given to [`history`].
pub struct HistoryRun<'a> {
    pub id: &'a str,
    /// `live` or `import`, as the run was opened.
    pub source: &'a str,
    pub started_ms: i64,
    pub devices: &'a [DeviceIn],
    /// Its devices that were not read to their end, by device id: what is
    /// not in their tables may only not have been read.
    pub in_part: BTreeSet<String>,
}

/// A run the history covers.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RunRef {
    pub id: String,
    pub started_ms: i64,
}

/// How a run saw a MAC.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum Seen {
    /// In a MAC table, on an access port: where it is plugged in.
    Edge,
    /// In a MAC table, on a port that leads on to another device.
    Onward,
    /// In a controller's or firewall's list of its clients.
    Recorded,
}

/// What the newest run says of a MAC against the runs before it.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    /// In the newest run and in none of the earlier ones, at least one of
    /// which read a device that sees it now.
    New,
    /// On another access port than the last run that placed it.
    Moved,
    /// Not in the newest run, though it read the devices that saw it last.
    Gone,
    /// Not in the newest run, which did not read the devices that saw it last.
    NotRecollected,
    /// Only in the newest run, but no earlier run read the devices that
    /// see it: whether it is new there cannot be told.
    FirstRead,
    /// Where it was.
    Steady,
}

impl Status {
    /// The word the page filters by.
    pub fn word(self) -> &'static str {
        match self {
            Status::New => "new",
            Status::Moved => "moved",
            Status::Gone => "gone",
            Status::NotRecollected => "notRecollected",
            Status::FirstRead => "firstRead",
            Status::Steady => "steady",
        }
    }
}

/// One place a run saw a MAC.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Sighting {
    pub run: String,
    pub started_ms: i64,
    /// The device whose table holds it, by name.
    pub device: String,
    /// The port as the device wrote it; for a recorded client, the access
    /// point or switch and port or network the device named.
    pub port: String,
    pub vlan: String,
    /// The address the same run's ARP tables (or the client list) gave it.
    pub ip: String,
    pub seen: Seen,
    /// A recorded client the device says is on a wireless network.
    pub wireless: bool,
}

/// One MAC across the runs.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    /// As first written by a device.
    pub mac: String,
    /// Twelve lower-case hex digits: what the MAC is matched by.
    pub key: String,
    /// A locally administered MAC, as a phone's or laptop's private
    /// address is: it may be another next run.
    pub randomized: bool,
    pub status: Status,
    /// Runs it was seen in.
    pub runs_seen: usize,
    pub first_seen_ms: i64,
    pub last_seen_ms: i64,
    /// How many times its access port changed from one run that placed it
    /// to the next.
    pub moves: usize,
    /// Its addresses, newest first.
    pub ips: Vec<String>,
    /// Newest run first.
    pub sightings: Vec<Sighting>,
}

/// An access port of the newest run and how long it has gone unused.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PortUse {
    pub device: String,
    pub port: String,
    /// Its state in the newest run: `up`, `down`, `admin-down`, `err-disabled`.
    pub status: String,
    pub description: String,
    /// The newest runs in a row in which it learned no MAC and was not up.
    /// A run that did not read the device's MAC table or did not list the
    /// port ends the count: it says nothing either way. One that read the
    /// device in part is passed over.
    pub unused_runs: usize,
    /// When the oldest of those runs was taken.
    pub unused_since_ms: Option<i64>,
    /// When the run that ended the count by finding it used was taken.
    pub last_used_ms: Option<i64>,
}

/// Every MAC the runs saw and every access port of the newest run.
#[derive(Debug, Clone, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct History {
    pub runs: Vec<RunRef>,
    /// New, moved, gone, not collected again, first read, steady; by MAC
    /// within each.
    pub endpoints: Vec<Track>,
    /// By device, then port as the device lists them.
    pub ports: Vec<PortUse>,
}

/// A MAC that is a box's role or a group's, not one thing plugged in:
/// multicast and broadcast, a virtual router's, a cluster's.
fn not_an_endpoint(raw: &str, key: &str) -> bool {
    u8::from_str_radix(&key[..2], 16).is_ok_and(|b| b & 0x01 != 0)
        || is_virtual_router_mac(raw)
        || is_cluster_mac(raw)
}

/// Words a controller or firewall uses for a wireless client.
fn says_wireless(via: &str) -> bool {
    let v = via.to_ascii_lowercase();
    [
        "wireless", "wifi", "wi-fi", "wlan", "ssid", "802.11", "radio",
    ]
    .iter()
    .any(|w| v.contains(w))
}

/// What one run makes of its rows.
struct RunSeen {
    /// MAC key → (the MAC as written, its sightings).
    macs: BTreeMap<String, (String, Vec<Sighting>)>,
    /// Devices, by name key, that read a MAC table or a client list, and
    /// were read to their end.
    asked: BTreeSet<String>,
}

/// The collected devices' own MACs, as any of the runs read them: a switch
/// learns its neighbours', also in a run that did not get to the neighbour.
fn own_macs(runs: &[HistoryRun]) -> BTreeSet<String> {
    let mut own: BTreeSet<String> = BTreeSet::new();
    for d in runs.iter().flat_map(|r| r.devices) {
        for r in d.rows("interface") {
            own.extend(r.get("mac").and_then(mac_of));
        }
        for r in d.rows("device") {
            own.extend(r.get("base_mac").and_then(mac_of));
        }
    }
    own
}

fn seen_in(ctx: &Ctx, run: &HistoryRun, own: &BTreeSet<String>) -> RunSeen {
    let mut arp: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for d in run.devices {
        for r in d.rows("arp") {
            if let (Some(m), Some(ip)) = (r.get("mac").and_then(mac_of), r.get("ip")) {
                let ips = arp.entry(m).or_default();
                if !ips.iter().any(|x| x == ip) {
                    ips.push(ip.to_string());
                }
            }
        }
    }
    let ip_of = |key: &str| {
        arp.get(key)
            .and_then(|v| v.first())
            .cloned()
            .unwrap_or_default()
    };
    let mut out = RunSeen {
        macs: BTreeMap::new(),
        asked: BTreeSet::new(),
    };
    for dev in &ctx.devs {
        let fdb = dev.d.rows("mac_table");
        let clients = dev.d.rows("endpoint");
        if (!fdb.is_empty() || !clients.is_empty()) && !run.in_part.contains(&dev.d.device_id) {
            out.asked.insert(name_key(&dev.name));
        }
        let ports = Ports::of(ctx, dev);
        for r in fdb {
            let Some(raw) = r.get("mac") else { continue };
            let Some(key) = mac_of(raw) else { continue };
            let port = r.get("interface").unwrap_or("");
            if own.contains(&key) || not_an_endpoint(raw, &key) || not_a_port(port) {
                continue;
            }
            let seen = if ports.takes(port, &key) {
                Seen::Edge
            } else {
                Seen::Onward
            };
            let entry = out
                .macs
                .entry(key.clone())
                .or_insert_with(|| (raw.to_string(), Vec::new()));
            let vlan = r.get("vlan").unwrap_or("").to_string();
            // The same entry listed by a second command is one sighting.
            if entry.1.iter().any(|s| {
                s.device == dev.name && canon_port(&s.port) == canon_port(port) && s.vlan == vlan
            }) {
                continue;
            }
            entry.1.push(Sighting {
                run: run.id.to_string(),
                started_ms: run.started_ms,
                device: dev.name.clone(),
                port: port.to_string(),
                vlan,
                ip: ip_of(&key),
                seen,
                wireless: false,
            });
        }
        for r in clients {
            let Some(raw) = r.get("mac") else { continue };
            let Some(key) = mac_of(raw) else { continue };
            if own.contains(&key) || not_an_endpoint(raw, &key) {
                continue;
            }
            let place = [r.get("switch"), r.get("port")]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
            let ip = r
                .get("ip")
                .map(str::to_string)
                .unwrap_or_else(|| ip_of(&key));
            let wireless =
                r.get("seen_via").is_some_and(says_wireless) || r.extra.contains_key("ssid");
            let entry = out
                .macs
                .entry(key)
                .or_insert_with(|| (raw.to_string(), Vec::new()));
            entry.1.push(Sighting {
                run: run.id.to_string(),
                started_ms: run.started_ms,
                device: dev.name.clone(),
                port: place,
                vlan: r.get("vlan").unwrap_or("").to_string(),
                ip,
                seen: Seen::Recorded,
                wireless,
            });
        }
    }
    out
}

/// The access ports a run placed a MAC on, as (device, port) keys.
fn places(sightings: &[Sighting]) -> BTreeSet<(String, String)> {
    sightings
        .iter()
        .filter(|s| s.seen == Seen::Edge)
        .map(|s| (name_key(&s.device), canon_port(&s.port)))
        .collect()
}

/// Each MAC the runs saw and each access port of the newest run. `runs`
/// is newest first; each run's devices are its rows as the topology
/// builder reads them.
pub fn history(runs: &[HistoryRun]) -> History {
    let none = |_: &str, _: &str| Coverage::NotPlanned;
    let qruns: Vec<Run> = runs
        .iter()
        .map(|r| Run {
            id: r.id,
            source: r.source,
            started_ms: r.started_ms,
            devices: r.devices,
            links: &[],
            coverage: &none,
        })
        .collect();
    let ctxs: Vec<Ctx> = qruns.iter().map(Ctx::new).collect();
    let own = own_macs(runs);
    let seen: Vec<RunSeen> = ctxs
        .iter()
        .zip(runs)
        .map(|(c, r)| seen_in(c, r, &own))
        .collect();

    // Every MAC, its sightings by run (index 0 the newest).
    let mut by_mac: BTreeMap<String, (String, Vec<Vec<Sighting>>)> = BTreeMap::new();
    for (i, s) in seen.iter().enumerate() {
        for (key, (raw, list)) in &s.macs {
            let e = by_mac
                .entry(key.clone())
                .or_insert_with(|| (raw.clone(), vec![Vec::new(); runs.len()]));
            e.1[i].extend(list.iter().cloned());
        }
    }

    let mut endpoints: Vec<Track> = by_mac
        .into_iter()
        .map(|(key, (raw, per_run))| {
            let present: Vec<usize> = (0..per_run.len())
                .filter(|i| !per_run[*i].is_empty())
                .collect();
            let newest = present[0];
            let oldest = *present.last().unwrap_or(&newest);
            // The access-port changes from one placing run to the next older.
            let placed: Vec<BTreeSet<(String, String)>> = per_run
                .iter()
                .map(|s| places(s))
                .filter(|p| !p.is_empty())
                .collect();
            let moves = placed
                .windows(2)
                .filter(|w| w[0].is_disjoint(&w[1]))
                .count();
            let status = if newest > 0 {
                let saw: BTreeSet<String> = per_run[newest]
                    .iter()
                    .map(|s| name_key(&s.device))
                    .collect();
                if saw.iter().all(|d| seen[0].asked.contains(d)) {
                    Status::Gone
                } else {
                    Status::NotRecollected
                }
            } else if present.len() == 1 && runs.len() > 1 {
                // New only where an earlier run looked: a switch first
                // read by the newest run has everything on it unseen.
                let saw: BTreeSet<String> =
                    per_run[0].iter().map(|s| name_key(&s.device)).collect();
                if seen[1..]
                    .iter()
                    .any(|r| saw.iter().any(|d| r.asked.contains(d)))
                {
                    Status::New
                } else {
                    Status::FirstRead
                }
            } else {
                let now = places(&per_run[0]);
                let before = per_run[1..]
                    .iter()
                    .map(|s| places(s))
                    .find(|p| !p.is_empty());
                match before {
                    Some(b) if !now.is_empty() && now.is_disjoint(&b) => Status::Moved,
                    _ => Status::Steady,
                }
            };
            let mut ips: Vec<String> = Vec::new();
            for s in per_run.iter().flatten() {
                if !s.ip.is_empty() && !ips.contains(&s.ip) {
                    ips.push(s.ip.clone());
                }
            }
            Track {
                randomized: locally_administered(&key),
                mac: raw,
                key,
                status,
                runs_seen: present.len(),
                first_seen_ms: runs[oldest].started_ms,
                last_seen_ms: runs[newest].started_ms,
                moves,
                ips,
                sightings: per_run.into_iter().flatten().collect(),
            }
        })
        .collect();
    endpoints.sort_by(|a, b| a.status.cmp(&b.status).then_with(|| a.key.cmp(&b.key)));

    History {
        runs: runs
            .iter()
            .map(|r| RunRef {
                id: r.id.to_string(),
                started_ms: r.started_ms,
            })
            .collect(),
        endpoints,
        ports: ports_unused(&ctxs, runs),
    }
}

/// Whether a port, by its name on a device of this OS, is one a cable
/// plugs into: an Ethernet port, not a sub-interface.
fn physical(os: Option<&str>, port: &str) -> bool {
    let p = parse(Dialect::of(os), port);
    p.class == Class::Ethernet && p.sub.is_none() && !p.path.is_empty()
}

fn ports_unused(ctxs: &[Ctx], runs: &[HistoryRun]) -> Vec<PortUse> {
    let Some(now) = ctxs.first() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for dev in &now.devs {
        if dev.d.rows("mac_table").is_empty() {
            continue;
        }
        let ports = Ports::of(now, dev);
        let key = name_key(&dev.name);
        for (r, _) in now.adapted_rows(dev, "interfaces") {
            let port = r.get("port").map(String::as_str).unwrap_or("");
            if !physical(dev.d.os.as_deref(), port) || !ports.takes(port, "") {
                continue;
            }
            let p = canon_port(port);
            let mut unused_runs = 0;
            let mut unused_since_ms = None;
            let mut last_used_ms = None;
            for (ctx, run) in ctxs.iter().zip(runs) {
                let Some(then) = ctx.devs.iter().find(|d| name_key(&d.name) == key) else {
                    break;
                };
                // Read in part: it says nothing either way of the port, and
                // the runs that read it whole are still in a row.
                if run.in_part.contains(&then.d.device_id) {
                    continue;
                }
                let fdb = then.d.rows("mac_table");
                if fdb.is_empty() {
                    break;
                }
                let Some(state) = ctx
                    .adapted_rows(then, "interfaces")
                    .into_iter()
                    .find(|(x, _)| x.get("port").is_some_and(|q| canon_port(q) == p))
                    .map(|(x, _)| x.get("status").cloned().unwrap_or_default())
                else {
                    break;
                };
                let learned = fdb.iter().any(|m| {
                    m.get("interface")
                        .is_some_and(|q| !not_a_port(q) && canon_port(q) == p)
                });
                if learned || state == "up" {
                    last_used_ms = Some(run.started_ms);
                    break;
                }
                unused_runs += 1;
                unused_since_ms = Some(run.started_ms);
            }
            let g = |k: &str| r.get(k).cloned().unwrap_or_default();
            out.push(PortUse {
                device: dev.name.clone(),
                port: port.to_string(),
                status: g("status"),
                description: g("description"),
                unused_runs,
                unused_since_ms,
                last_used_ms,
            });
        }
    }
    out
}

/// A known-list entry as its hex digits: twelve for one MAC, six for a
/// maker's prefix (an OUI), however it is punctuated. Anything else is
/// not an entry.
pub fn known_entry(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty()
        || !t
            .chars()
            .all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '-' | '.' | ' '))
    {
        return None;
    }
    let hex: String = t
        .chars()
        .filter(char::is_ascii_hexdigit)
        .collect::<String>()
        .to_ascii_lowercase();
    matches!(hex.len(), 6 | 12).then_some(hex)
}

/// The entry of `list` (each as [`known_entry`] gives it) that `mac`
/// matches: itself, or its maker's prefix.
pub fn known_match<'k>(mac: &str, list: &'k [String]) -> Option<&'k str> {
    let key = mac_of(mac)?;
    list.iter()
        .map(String::as_str)
        .find(|e| (e.len() == 12 && key == *e) || (e.len() == 6 && key.starts_with(e)))
}
