//! Diagnose network over Meraki: the `meraki` playbook's queries, run
//! through the Dashboard API with the project's saved key, each answer
//! shaped into the rows the playbook's checks read (one JSON object per
//! line). One Meraki network is one "device" of the run; the rest of the
//! run, the checks, the root causes and the fix plan, is the same engine
//! every other playbook goes through.
//!
//! Every query is a GET. The fix plan's steps for a Meraki network are
//! proposals only: each names the Dashboard setting, its value now and the
//! value it would set, as the call that would set it
//! ([`proposal_for_step`]); applying one is the change path's work.

use std::collections::{BTreeMap, BTreeSet};

use corelens_diagnose::model::{DeviceInput, Output, Report, Scope, StepStatus};
use corelens_diagnose::playbook::{Depth, FixKind};
use corelens_diagnose::Library;
use corelens_meraki::api::{Device, DeviceKind, Network};
use corelens_meraki::troubleshoot::{
    crc_of, ApUtilisation, EventFilter, EventTopic, FailureFilter, FailureSummary, SsidAuth,
};
use corelens_meraki::Client;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use super::{now_ms, DiagnoseHub, Progress, EVENT};
use crate::commands::{open_project, AppState};
use crate::mcp::redact;
use crate::vault_commands::db_err;

/// The most access points or switches one run reads one by one.
const MAX_DEVICES: usize = 30;

type Rows = Vec<Value>;

fn lines(rows: &Rows) -> String {
    rows.iter()
        .map(|r| r.to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

fn vtext(v: &Option<Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// One lease step shorter, among the Dashboard's values; none below the
/// shortest.
fn shorter_lease(lease: &str) -> &'static str {
    match lease {
        "1 week" => "1 day",
        "1 day" | "12 hours" => "4 hours",
        "4 hours" => "1 hour",
        "1 hour" => "30 minutes",
        _ => "",
    }
}

/// Whether a trunk's allowed list carries a VLAN.
fn allows(list: &str, vlan: u16) -> bool {
    let list = list.trim();
    if list.eq_ignore_ascii_case("all") {
        return true;
    }
    list.split(',').any(|p| match p.trim().split_once('-') {
        Some((a, b)) => match (a.trim().parse::<u16>(), b.trim().parse::<u16>()) {
            (Ok(a), Ok(b)) => (a..=b).contains(&vlan),
            _ => false,
        },
        None => p.trim().parse::<u16>().ok() == Some(vlan),
    })
}

fn name_of(devices: &[Device], serial: &str) -> String {
    devices
        .iter()
        .find(|d| d.serial == serial)
        .and_then(|d| d.name.clone())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| serial.to_string())
}

/// What one network's run read, shared by the queries that need it.
struct Read {
    devices: Vec<Device>,
    ssids: Option<Result<Vec<SsidAuth>, String>>,
    failures: Option<Result<FailureSummary, String>>,
}

fn ssid_name(ssids: &[SsidAuth], n: &str) -> String {
    ssids
        .iter()
        .find(|s| s.number.to_string() == n)
        .and_then(|s| s.name.clone())
        .unwrap_or_else(|| format!("SSID {n}"))
}

/// Rows of failed connections by SSID and step.
fn failure_rows(net: &Network, f: &FailureSummary, ssids: &[SsidAuth]) -> Rows {
    let mut by: BTreeMap<(String, String), (u64, BTreeSet<String>)> = BTreeMap::new();
    for c in &f.all {
        let ssid = c.ssid_number.map(|n| n.to_string()).unwrap_or_default();
        let step = c.failure_step.clone().unwrap_or_else(|| "unknown".into());
        let e = by.entry((ssid, step)).or_default();
        e.0 += 1;
        if let Some(ap) = &c.serial {
            e.1.insert(ap.clone());
        }
    }
    by.into_iter()
        .map(|((ssid, step), (count, aps))| {
            json!({
                "network_id": net.id, "ssid": ssid, "ssid_name": ssid_name(ssids, &ssid),
                "step": step, "count": count, "aps": aps.len()
            })
        })
        .collect()
}

async fn dhcp_rows(client: &Client, net: &Network, read: &Read) -> Result<Rows, String> {
    let vlans = client
        .appliance_vlans(&net.id)
        .await
        .map_err(|e| e.to_string())?;
    let seen = crate::mcp::meraki_tools::clients_per_vlan(client, &net.id)
        .await
        .unwrap_or_default();
    let failed = match &read.failures {
        Some(Ok(f)) => f
            .all
            .iter()
            .filter(|c| c.failure_step.as_deref() == Some("dhcp"))
            .fold(BTreeMap::<String, u64>::new(), |mut m, c| {
                *m.entry(vtext(&c.vlan)).or_default() += 1;
                m
            }),
        _ => BTreeMap::new(),
    };
    Ok(vlans
        .iter()
        .map(|v| {
            let id = v.vlan_id();
            let pool = v.pool_size().map(|p| p.saturating_sub(v.reserved()));
            let clients = seen.get(&id).copied().unwrap_or(0);
            let used = pool
                .filter(|p| *p > 0)
                .map(|p| ((clients as f64 / p as f64) * 1000.0).round() / 10.0);
            let lease = v.dhcp_lease_time.clone().unwrap_or_default();
            json!({
                "network_id": net.id, "vlan": id, "name": v.name, "subnet": v.subnet,
                "handling": v.dhcp_handling, "lease": lease, "lease_suggest": shorter_lease(&lease),
                "relay": v.dhcp_relay_server_ips.join(", "), "relay_count": v.dhcp_relay_server_ips.len(),
                "pool_size": pool, "clients": clients, "used_pct": used,
                "dhcp_failures": failed.get(&id).copied().unwrap_or(0)
            })
        })
        .collect())
}

fn ssid_rows(net: &Network, ssids: &[SsidAuth], f: Option<&FailureSummary>) -> Rows {
    let count = |n: u32, step: &str| {
        f.map(|f| {
            f.all
                .iter()
                .filter(|c| c.ssid_number == Some(n) && c.failure_step.as_deref() == Some(step))
                .count()
        })
        .unwrap_or(0)
    };
    ssids
        .iter()
        .filter(|s| s.enabled == Some(true))
        .map(|s| {
            let assoc = count(s.number, "assoc");
            let auth = count(s.number, "auth");
            json!({
                "network_id": net.id, "ssid": s.number.to_string(), "ssid_name": s.name,
                "auth_mode": s.auth_mode, "wpa_mode": s.wpa_encryption_mode,
                "needs_radius": if s.needs_radius() { "yes" } else { "no" },
                "radius_count": s.radius_servers.len().to_string(),
                "failover": s.radius_failover_policy, "band_selection": s.band_selection,
                "assoc_failures": assoc, "auth_failures": auth, "join_failures": assoc + auth
            })
        })
        .collect()
}

fn channel_rows(aps: &[ApUtilisation], devices: &[Device]) -> Rows {
    let mut out = Vec::new();
    for a in aps {
        for (band, samples) in [("2.4 GHz", &a.wifi0), ("5 GHz", &a.wifi1)] {
            if let Some(util) = ApUtilisation::average(samples) {
                out.push(json!({
                    "ap": a.serial, "ap_name": name_of(devices, &a.serial), "band": band,
                    "util": util.round(),
                    "non_wifi": ApUtilisation::average_non_wifi(samples).map(f64::round)
                }));
            }
        }
    }
    out
}

/// Classifies an 802.1X or RADIUS event by its words.
fn auth_kind(text: &str) -> &'static str {
    let t = text.to_ascii_lowercase();
    if [
        "timeout",
        "timed out",
        "unreachable",
        "no response",
        "not respond",
        "did not respond",
    ]
    .iter()
    .any(|w| t.contains(w))
    {
        "unreachable"
    } else if ["reject", "fail", "denied", "deauth"]
        .iter()
        .any(|w| t.contains(w))
    {
        "reject"
    } else {
        "other"
    }
}

async fn auth_rows(
    client: &Client,
    net: &Network,
    device_serial: Option<&str>,
) -> Result<Rows, String> {
    let filter = EventFilter {
        product_type: (net.product_types.len() > 1).then(|| "wireless".to_string()),
        topics: vec![EventTopic::Dot1x, EventTopic::Radius],
        per_page: Some(1000),
        device_serial: device_serial.map(str::to_string),
        ..Default::default()
    };
    let events = client
        .events(&net.id, &filter)
        .await
        .map_err(|e| e.to_string())?;
    let mut by: BTreeMap<(String, String), (u64, String)> = BTreeMap::new();
    for e in &events {
        let kind_text = format!(
            "{} {}",
            e.kind.as_deref().unwrap_or(""),
            e.description.as_deref().unwrap_or("")
        );
        let k = (
            auth_kind(&kind_text).to_string(),
            e.kind.clone().unwrap_or_default(),
        );
        let entry = by.entry(k).or_default();
        entry.0 += 1;
        if entry.1.is_empty() {
            entry.1 = e.description.clone().unwrap_or_default();
        }
    }
    Ok(by
        .into_iter()
        .map(|((kind, ty), (count, sample))| {
            json!({ "kind": kind, "type": ty, "count": count, "sample": sample })
        })
        .collect())
}

async fn port_rows(client: &Client, switches: &[&Device]) -> (Rows, Vec<String>) {
    let mut rows = Vec::new();
    let mut notes = Vec::new();
    for sw in switches.iter().take(MAX_DEVICES) {
        let statuses = match client.port_statuses(&sw.serial, None).await {
            Ok(s) => s,
            Err(e) => {
                notes.push(format!("{}: {e}", sw.serial));
                continue;
            }
        };
        let packets = client
            .port_packets(&sw.serial, None)
            .await
            .unwrap_or_default();
        let name = sw.name.clone().unwrap_or_else(|| sw.serial.clone());
        for p in statuses {
            let crc = packets
                .get(&p.port_id)
                .and_then(|pk| crc_of(pk))
                .unwrap_or(0);
            if p.errors.is_empty() && crc == 0 {
                continue;
            }
            let poe = match p.poe.as_ref().and_then(|x| x.is_allocated) {
                Some(true) => "on",
                Some(false) => "off",
                None => "n/a",
            };
            rows.push(json!({
                "switch": name, "switch_serial": sw.serial, "port": p.port_id,
                "status": p.status, "errors": if p.errors.is_empty() { "no error list".to_string() } else { p.errors.join("; ") },
                "warnings": p.warnings.join("; "), "crc": crc, "poe": poe,
                "clients": p.client_count, "bad": "yes"
            }));
        }
    }
    (rows, notes)
}

/// Each access point with clients failing at DHCP, and whether the switch
/// port it hangs off carries the SSID's VLAN.
async fn ap_dhcp_rows(
    client: &Client,
    net: &Network,
    read: &Read,
    ssids: &[SsidAuth],
) -> Result<Rows, String> {
    let Some(Ok(f)) = &read.failures else {
        return Err("the failed connections could not be read".into());
    };
    let mut by: BTreeMap<(String, String, String), u64> = BTreeMap::new();
    for c in f
        .all
        .iter()
        .filter(|c| c.failure_step.as_deref() == Some("dhcp"))
    {
        let (Some(ap), Some(ssid)) = (&c.serial, c.ssid_number) else {
            continue;
        };
        *by.entry((ap.clone(), ssid.to_string(), vtext(&c.vlan)))
            .or_default() += 1;
    }
    if by.is_empty() {
        return Ok(Vec::new());
    }
    // Where each access point is plugged in: the switch port whose LLDP or
    // CDP neighbour names it.
    let switches: Vec<&Device> = read
        .devices
        .iter()
        .filter(|d| d.kind() == DeviceKind::Switch)
        .take(MAX_DEVICES)
        .collect();
    let mut uplink: BTreeMap<String, (String, String, String, String)> = BTreeMap::new();
    for sw in switches {
        let Ok(statuses) = client.port_statuses(&sw.serial, None).await else {
            continue;
        };
        let configs = client.port_configs(&sw.serial).await.unwrap_or_default();
        for p in statuses {
            let neighbour = format!(
                "{} {}",
                p.lldp.as_ref().map(|v| v.to_string()).unwrap_or_default(),
                p.cdp.as_ref().map(|v| v.to_string()).unwrap_or_default()
            )
            .to_ascii_lowercase();
            for d in read
                .devices
                .iter()
                .filter(|d| d.kind() == DeviceKind::Wireless)
            {
                let by_name = d
                    .name
                    .as_deref()
                    .is_some_and(|n| !n.is_empty() && neighbour.contains(&n.to_ascii_lowercase()));
                let by_mac = d
                    .mac
                    .as_deref()
                    .is_some_and(|m| neighbour.contains(&m.to_ascii_lowercase()));
                if by_name || by_mac {
                    let cfg = configs.iter().find(|c| c.port_id == p.port_id);
                    let kind = cfg.and_then(|c| c.kind.clone()).unwrap_or_default();
                    let allowed = cfg
                        .and_then(|c| c.allowed_vlans.clone())
                        .unwrap_or_default();
                    uplink.insert(
                        d.serial.clone(),
                        (
                            sw.name.clone().unwrap_or_else(|| sw.serial.clone()),
                            sw.serial.clone(),
                            p.port_id.clone(),
                            if kind == "trunk" {
                                allowed
                            } else {
                                String::new()
                            },
                        ),
                    );
                }
            }
        }
    }
    Ok(by
        .into_iter()
        .map(|((ap, ssid, vlan), count)| {
            let (switch, switch_serial, port, allowed) =
                uplink.get(&ap).cloned().unwrap_or_default();
            let vlan_n = vlan.parse::<u16>().ok();
            let verdict = match (vlan_n, allowed.is_empty()) {
                (Some(v), false) if !allows(&allowed, v) => "no",
                (Some(_), false) => "yes",
                _ => "unknown",
            };
            let new_allowed = if verdict == "no" {
                format!("{allowed},{vlan}")
            } else {
                String::new()
            };
            json!({
                "network_id": net.id, "ap": ap, "ap_name": name_of(&read.devices, &ap),
                "ssid": ssid, "ssid_name": ssid_name(ssids, &ssid), "vlan": vlan, "count": count,
                "switch": switch, "switch_serial": switch_serial, "port": port,
                "allowed_vlans": allowed, "vlan_allowed": verdict, "new_allowed": new_allowed
            })
        })
        .collect())
}

/// What one network's queries share: its devices, its SSIDs and its
/// failed wireless connections.
async fn read_network(client: &Client, net: &Network) -> Read {
    let devices = client.devices(&net.id).await.unwrap_or_default();
    let mut read = Read {
        devices,
        ssids: None,
        failures: None,
    };
    if net.has("wireless") {
        read.ssids = Some(client.ssid_auth(&net.id).await.map_err(|e| e.to_string()));
        read.failures = Some(
            client
                .wireless_failures(&net.id, &FailureFilter::default())
                .await
                .map_err(|e| e.to_string()),
        );
    }
    read
}

/// Latency per traffic class of each enabled SSID.
async fn latency_rows(client: &Client, net: &Network, ssids: &[SsidAuth]) -> Rows {
    let mut rows = Vec::new();
    for s in ssids.iter().filter(|s| s.enabled == Some(true)) {
        let Ok(classes) = client.network_latency(&net.id, Some(s.number), None).await else {
            continue;
        };
        let dot11r = s
            .dot11r
            .as_ref()
            .and_then(|d| d.enabled)
            .map(|e| if e { "on" } else { "off" })
            .unwrap_or("off");
        for (class, l) in classes {
            if let Some(avg) = l.avg {
                rows.push(json!({
                    "network_id": net.id, "ssid": s.number.to_string(), "ssid_name": s.name,
                    "class": class, "avg_ms": (avg * 10.0).round() / 10.0, "dot11r": dot11r
                }));
            }
        }
    }
    rows
}

/// The appliances' uplinks (`uplinks`) or VPN peers (`vpn`), of one
/// appliance when `only` names its serial.
async fn wan_rows(
    client: &Client,
    net: &Network,
    devices: &[Device],
    id: &str,
    only: Option<&str>,
) -> Result<Rows, String> {
    let u = client.uplinks(&net.id).await.map_err(|e| e.to_string())?;
    let mine = |serial: &str| only.is_none_or(|o| o.eq_ignore_ascii_case(serial));
    if id == "uplinks" {
        return Ok(u
            .statuses
            .iter()
            .filter(|s| mine(&s.serial))
            .flat_map(|s| {
                s.uplinks.iter().map(|i| {
                    let q = u
                        .quality
                        .iter()
                        .find(|q| q.serial == s.serial && q.uplink == i.interface);
                    let loss = q.and_then(|q| q.loss_avg);
                    let lat = q.and_then(|q| q.latency_avg);
                    let degraded = loss.is_some_and(|l| l > 2.0) || lat.is_some_and(|l| l > 150.0);
                    json!({
                        "appliance": name_of(devices, &s.serial), "uplink": i.interface,
                        "status": i.status, "ip": i.ip, "loss_pct": loss, "latency_ms": lat,
                        "degraded": if degraded { "yes" } else { "no" }
                    })
                })
            })
            .collect());
    }
    Ok(u.vpn
        .iter()
        .filter(|v| v.device_serial.as_deref().is_none_or(mine))
        .flat_map(|v| {
            let appliance = v
                .device_serial
                .as_deref()
                .map(|s| name_of(devices, s))
                .unwrap_or_default();
            let meraki = v.meraki_vpn_peers.iter().map({
                let appliance = appliance.clone();
                move |p| json!({ "appliance": appliance, "peer": p.network_name, "peer_kind": "Meraki", "reachability": p.reachability })
            });
            let other = v.third_party_vpn_peers.iter().map(move |p| json!({ "appliance": appliance, "peer": p.name, "peer_kind": "non-Meraki", "reachability": p.reachability }));
            meraki.chain(other).collect::<Vec<_>>()
        })
        .collect())
}

/// One network's answers to the playbook's queries at this depth.
pub async fn input_for(client: &Client, net: &Network, depth: Depth) -> DeviceInput {
    let pb = Library::embedded().playbook("meraki");
    let wanted: BTreeSet<String> = pb
        .map(|p| p.commands_for(depth, false).map(|c| c.id.clone()).collect())
        .unwrap_or_default();
    let command_of = |id: &str| {
        pb.and_then(|p| p.command(id))
            .map(|c| c.command.clone())
            .unwrap_or_default()
    };
    let wireless = net.has("wireless");
    let read = read_network(client, net).await;
    let ssids: Vec<SsidAuth> = match &read.ssids {
        Some(Ok(s)) => s.clone(),
        _ => Vec::new(),
    };
    let mut outputs = Vec::new();
    let absent = |what: &str| Err(format!("this network has no {what}"));
    for id in &wanted {
        let rows: Result<Rows, String> = match id.as_str() {
            "failures" if wireless => match &read.failures {
                Some(Ok(f)) => Ok(failure_rows(net, f, &ssids)),
                Some(Err(e)) => Err(e.clone()),
                None => absent("wireless"),
            },
            "ssids" if wireless => match &read.ssids {
                Some(Ok(s)) => Ok(ssid_rows(
                    net,
                    s,
                    match &read.failures {
                        Some(Ok(f)) => Some(f),
                        _ => None,
                    },
                )),
                Some(Err(e)) => Err(e.clone()),
                None => absent("wireless"),
            },
            "channel" if wireless => client
                .channel_utilisation(&net.id, None)
                .await
                .map(|aps| channel_rows(&aps, &read.devices))
                .map_err(|e| e.to_string()),
            "signal" if wireless => {
                let mut rows = Vec::new();
                for d in read
                    .devices
                    .iter()
                    .filter(|d| d.kind() == DeviceKind::Wireless)
                    .take(MAX_DEVICES)
                {
                    if let Ok(s) = client.ap_signal(&net.id, &d.serial, None).await {
                        if s.samples > 0 {
                            rows.push(json!({ "ap": d.serial, "ap_name": name_of(&read.devices, &d.serial), "snr": s.snr, "rssi": s.rssi }));
                        }
                    }
                }
                Ok(rows)
            }
            "latency" if wireless => Ok(latency_rows(client, net, &ssids).await),
            "auth_events" if wireless => auth_rows(client, net, None).await,
            "ap_dhcp" if wireless => ap_dhcp_rows(client, net, &read, &ssids).await,
            "dhcp" if net.has("appliance") => dhcp_rows(client, net, &read).await,
            "ports" if net.has("switch") => {
                let switches: Vec<&Device> = read
                    .devices
                    .iter()
                    .filter(|d| d.kind() == DeviceKind::Switch)
                    .collect();
                let (rows, notes) = port_rows(client, &switches).await;
                if rows.is_empty() && !notes.is_empty() {
                    Err(notes.join("; "))
                } else {
                    Ok(rows)
                }
            }
            "uplinks" | "vpn" if net.has("appliance") => {
                wan_rows(client, net, &read.devices, id, None).await
            }
            "uplinks" | "vpn" | "dhcp" => absent("appliance"),
            "ports" => absent("switch"),
            _ => absent("wireless"),
        };
        let (text, error) = match rows {
            Ok(r) => (Some(lines(&r)), None),
            Err(e) => (None, Some(e)),
        };
        outputs.push(Output {
            command_id: id.clone(),
            command: command_of(id),
            text,
            error,
            at_ms: now_ms(),
        });
    }
    DeviceInput {
        name: net.name.clone(),
        address: net.id.clone(),
        platform: "meraki".into(),
        role: "meraki network".into(),
        unreachable: None,
        outputs,
        ..Default::default()
    }
}

// ---- The Meraki devices of a run over the project's devices ----

/// Whether a switch port's LLDP or CDP neighbour is this access point, by
/// its name or its MAC address.
fn names_ap(p: &corelens_meraki::troubleshoot::PortStatus, ap: &Device) -> bool {
    let neighbour = format!(
        "{} {}",
        p.lldp.as_ref().map(|v| v.to_string()).unwrap_or_default(),
        p.cdp.as_ref().map(|v| v.to_string()).unwrap_or_default()
    )
    .to_ascii_lowercase();
    let by_name = ap
        .name
        .as_deref()
        .is_some_and(|n| !n.is_empty() && neighbour.contains(&n.to_ascii_lowercase()));
    let by_mac = ap
        .mac
        .as_deref()
        .is_some_and(|m| !m.is_empty() && neighbour.contains(&m.to_ascii_lowercase()));
    by_name || by_mac
}

/// The switch port an access point hangs off, as a port row: its status,
/// errors, CRC count and PoE, whether or not anything is wrong with it.
async fn ap_uplink_rows(client: &Client, read: &Read, ap: &Device) -> Result<Rows, String> {
    for sw in read
        .devices
        .iter()
        .filter(|d| d.kind() == DeviceKind::Switch)
        .take(MAX_DEVICES)
    {
        let Ok(statuses) = client.port_statuses(&sw.serial, None).await else {
            continue;
        };
        let Some(p) = statuses.into_iter().find(|p| names_ap(p, ap)) else {
            continue;
        };
        let packets = client
            .port_packets(&sw.serial, None)
            .await
            .unwrap_or_default();
        let crc = packets
            .get(&p.port_id)
            .and_then(|pk| crc_of(pk))
            .unwrap_or(0);
        let poe = match p.poe.as_ref().and_then(|x| x.is_allocated) {
            Some(true) => "on",
            Some(false) => "off",
            None => "n/a",
        };
        let bad = !p.errors.is_empty() || crc > 0;
        return Ok(vec![json!({
            "switch": sw.name.clone().unwrap_or_else(|| sw.serial.clone()), "switch_serial": sw.serial,
            "port": p.port_id, "status": p.status,
            "errors": if p.errors.is_empty() { "no error list".to_string() } else { p.errors.join("; ") },
            "warnings": p.warnings.join("; "), "crc": crc, "poe": poe, "clients": p.client_count,
            "uplink_of": name_of(&read.devices, &ap.serial),
            "bad": if bad { "yes" } else { "no" }
        })]);
    }
    Err("no switch port in its network names this access point as its LLDP or CDP neighbour".into())
}

/// The playbook's queries asked of one device in its network, narrowed to
/// it: an access point's failed connections, radio, signal, event log and
/// the switch port it hangs off; a switch's ports; an appliance's uplinks,
/// VPN peers and DHCP. A query that does not apply to what it is is not
/// asked.
async fn device_outputs(
    client: &Client,
    net: &Network,
    depth: Depth,
    read: &Read,
    serial: &str,
    model: Option<&str>,
) -> Vec<Output> {
    let pb = Library::embedded().playbook("meraki");
    let wanted: Vec<String> = pb
        .map(|p| p.commands_for(depth, false).map(|c| c.id.clone()).collect())
        .unwrap_or_default();
    let command_of = |id: &str| {
        pb.and_then(|p| p.command(id))
            .map(|c| c.command.clone())
            .unwrap_or_default()
    };
    let me = read
        .devices
        .iter()
        .find(|d| d.serial.eq_ignore_ascii_case(serial))
        .cloned()
        .unwrap_or_else(|| Device {
            serial: serial.to_string(),
            name: None,
            model: model.map(str::to_string),
            mac: None,
            lan_ip: None,
            network_id: Some(net.id.clone()),
            firmware: None,
            tags: Vec::new(),
            notes: None,
        });
    let kind = me.kind();
    let ssids: Vec<SsidAuth> = match &read.ssids {
        Some(Ok(s)) => s.clone(),
        _ => Vec::new(),
    };
    let mine = match &read.failures {
        Some(Ok(f)) => Some(Ok(corelens_meraki::troubleshoot::summarise_failures(
            f.all
                .iter()
                .filter(|c| {
                    c.serial
                        .as_deref()
                        .is_some_and(|s| s.eq_ignore_ascii_case(serial))
                })
                .cloned()
                .collect(),
        ))),
        Some(Err(e)) => Some(Err(e.clone())),
        None => None,
    };
    let mut outputs = Vec::new();
    for id in &wanted {
        let rows: Result<Rows, String> = match (id.as_str(), kind) {
            ("failures", DeviceKind::Wireless) => match &mine {
                Some(Ok(f)) => Ok(failure_rows(net, f, &ssids)),
                Some(Err(e)) => Err(e.clone()),
                None => Err("its network reports no wireless".into()),
            },
            ("ssids", DeviceKind::Wireless) => match &read.ssids {
                Some(Ok(s)) => Ok(ssid_rows(
                    net,
                    s,
                    match &mine {
                        Some(Ok(f)) => Some(f),
                        _ => None,
                    },
                )),
                Some(Err(e)) => Err(e.clone()),
                None => Err("its network reports no wireless".into()),
            },
            ("channel", DeviceKind::Wireless) => client
                .channel_utilisation(&net.id, None)
                .await
                .map(|aps| {
                    let aps: Vec<ApUtilisation> = aps
                        .into_iter()
                        .filter(|a| a.serial.eq_ignore_ascii_case(serial))
                        .collect();
                    channel_rows(&aps, &read.devices)
                })
                .map_err(|e| e.to_string()),
            ("signal", DeviceKind::Wireless) => client
                .ap_signal(&net.id, serial, None)
                .await
                .map(|s| {
                    if s.samples > 0 {
                        vec![json!({ "ap": serial, "ap_name": name_of(&read.devices, serial), "snr": s.snr, "rssi": s.rssi })]
                    } else {
                        Vec::new()
                    }
                })
                .map_err(|e| e.to_string()),
            ("latency", DeviceKind::Wireless) => Ok(latency_rows(client, net, &ssids).await),
            ("auth_events", DeviceKind::Wireless) => auth_rows(client, net, Some(serial)).await,
            ("ap_dhcp", DeviceKind::Wireless) => ap_dhcp_rows(client, net, read, &ssids)
                .await
                .map(|rows| {
                    rows.into_iter()
                        .filter(|r| {
                            r.get("ap")
                                .and_then(Value::as_str)
                                .is_some_and(|a| a.eq_ignore_ascii_case(serial))
                        })
                        .collect()
                }),
            ("ports", DeviceKind::Wireless) => ap_uplink_rows(client, read, &me).await,
            ("ports", DeviceKind::Switch) => {
                let (rows, notes) = port_rows(client, &[&me]).await;
                if rows.is_empty() && !notes.is_empty() {
                    Err(notes.join("; "))
                } else {
                    Ok(rows)
                }
            }
            ("dhcp", DeviceKind::Appliance) => dhcp_rows(client, net, read).await,
            ("uplinks" | "vpn", DeviceKind::Appliance) => {
                wan_rows(client, net, &read.devices, id, Some(serial)).await
            }
            _ => continue,
        };
        let (text, error) = match rows {
            Ok(r) => (Some(lines(&r)), None),
            Err(e) => (None, Some(e)),
        };
        outputs.push(Output {
            command_id: id.clone(),
            command: command_of(id),
            text,
            error,
            at_ms: now_ms(),
        });
    }
    outputs
}

fn role_of(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Wireless => "meraki access point",
        DeviceKind::Switch => "meraki switch",
        DeviceKind::Appliance => "meraki appliance",
        DeviceKind::Camera => "meraki camera",
        DeviceKind::Cellular => "meraki cellular gateway",
        DeviceKind::Sensor => "meraki sensor",
        DeviceKind::Other => "meraki device",
    }
}

fn not_read(name: &str, serial: &str, why: String) -> DeviceInput {
    DeviceInput {
        name: name.to_string(),
        address: serial.to_string(),
        platform: "meraki".into(),
        role: "meraki device".into(),
        unreachable: Some(why),
        ..Default::default()
    }
}

/// The devices of a run that the Meraki Dashboard manages, diagnosed
/// through its API with the application's key and never over SSH: each
/// placed in its network (only within the organisations chosen for the
/// project; one not chosen is named and not read), then asked the
/// playbook's queries narrowed to it. `progress` hears each device's name
/// as it starts (`running`) and ends (`done`, `unreachable`).
pub(crate) async fn device_inputs(
    state: &AppState,
    project_id: &str,
    devices: &[crate::mcp::project::Device],
    depth: Depth,
    progress: &(dyn Fn(&str, &str) + Send + Sync),
) -> Vec<DeviceInput> {
    use crate::meraki_scope as scope;
    if devices.is_empty() {
        return Vec::new();
    }
    let serial_or_empty = |d: &crate::mcp::project::Device| scope::serial_of(d).unwrap_or_default();
    let client =
        match crate::meraki::client_for(state, crate::meraki::APP_KEY_ID, "diagnose network") {
            Ok(c) => c,
            Err(e) => {
                return devices
                    .iter()
                    .map(|d| {
                        progress(d.label(), "unreachable");
                        not_read(d.label(), &serial_or_empty(d), e.clone())
                    })
                    .collect()
            }
        };
    let mut gate = scope::Gate::new(
        scope::current(state, project_id).unwrap_or_default(),
        &client,
    );
    let mut out = Vec::new();
    // Each network read once, with the devices of the run in it: label,
    // serial and model.
    type InNetwork = Vec<(String, String, String)>;
    let mut groups: BTreeMap<String, (Network, InNetwork)> = BTreeMap::new();
    for d in devices {
        let label = d.label().to_string();
        let Some(serial) = scope::serial_of(d) else {
            progress(&label, "unreachable");
            out.push(not_read(&label, "", format!("{label} is a Meraki device with no serial in the project, so Corelens cannot find it in the Dashboard. Add to diagram on the project's Meraki page records its serial.")));
            continue;
        };
        match scope::place_device(state, project_id, &mut gate, &label, &serial).await {
            Ok(placed) => {
                groups
                    .entry(placed.network.id.clone())
                    .or_insert_with(|| (placed.network.clone(), Vec::new()))
                    .1
                    .push((label, serial, d.field("model").to_string()));
            }
            Err(e) => {
                progress(&label, "unreachable");
                out.push(not_read(&label, &serial, e));
            }
        }
    }
    for (net, list) in groups.into_values() {
        let read = read_network(&client, &net).await;
        for (label, serial, model) in list {
            progress(&label, "running");
            let outputs = device_outputs(
                &client,
                &net,
                depth,
                &read,
                &serial,
                Some(model.as_str()).filter(|m| !m.is_empty()),
            )
            .await;
            let kind = read
                .devices
                .iter()
                .find(|d| d.serial.eq_ignore_ascii_case(&serial))
                .map(Device::kind)
                .unwrap_or_else(|| {
                    Device {
                        serial: serial.clone(),
                        name: None,
                        model: Some(model.clone()),
                        mac: None,
                        lan_ip: None,
                        network_id: None,
                        firmware: None,
                        tags: Vec::new(),
                        notes: None,
                    }
                    .kind()
                });
            out.push(DeviceInput {
                name: label.clone(),
                address: serial.clone(),
                platform: "meraki".into(),
                role: role_of(kind).into(),
                site: net.name.clone(),
                unreachable: None,
                outputs,
                ..Default::default()
            });
            progress(&label, "done");
        }
    }
    out
}

/// A Meraki plan step as the change path takes a proposal: what it
/// touches, the setting before and after, the call, what to read back,
/// and how to undo it. `None` for a step that is not a Meraki one.
pub fn proposal_for_step(report: &Report, seq: u32, credential_id: &str) -> Option<Value> {
    let step = report.plan.iter().find(|s| s.seq == seq)?;
    if step.kind != FixKind::Api || step.target.as_deref() != Some("meraki") && step.api.is_some() {
        return None;
    }
    let cause = report.causes.iter().find(|c| c.id == step.cause);
    let evidence: Vec<String> = cause
        .map(|c| {
            report
                .findings
                .iter()
                .filter(|f| c.findings.contains(&f.id))
                .flat_map(|f| std::iter::once(f.says.clone()).chain(f.evidence.iter().cloned()))
                .take(20)
                .collect()
        })
        .unwrap_or_default();
    let mut touches = json!({ "name": step.device });
    let mut settings = Vec::new();
    let mut steps = Vec::new();
    let mut expect = Vec::new();
    let mut undo = Vec::new();
    if let Some(api) = &step.api {
        let parts: Vec<&str> = api.path.trim_start_matches('/').split('/').collect();
        match parts.as_slice() {
            ["networks", id, rest @ ..] => {
                touches["network"] = json!(id);
                touches["object"] = json!(rest.join("/"));
            }
            ["devices", serial, rest @ ..] => {
                touches["device"] = json!(serial);
                touches["object"] = json!(rest.join("/"));
            }
            _ => {}
        }
        if let Some(body) = api.body.as_ref().and_then(|b| b.as_object()) {
            for (k, v) in body {
                let before = api.before.get(k).cloned().unwrap_or_default();
                let after = match v {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                settings.push(json!({ "name": k, "before": before, "after": after }));
                // A secret is not returned by a read, so it is not checked.
                if !crate::mcp::changes::api::secret_key(k) {
                    expect
                        .push(json!({ "path": api.path, "pointer": format!("/{k}"), "value": v }));
                }
                undo.push(if crate::mcp::changes::api::secret_key(k) {
                    format!("Set {k} back to its earlier value")
                } else {
                    format!("Set {k} back to {before}")
                });
            }
        }
        steps.push(json!({
            "method": api.method.to_ascii_uppercase(), "path": api.path, "body": api.body,
            "read": api.path, "what": step.title
        }));
    }
    let manual = if step.status == StepStatus::Manual || step.api.is_none() {
        vec![step.impact.clone()]
    } else {
        Vec::new()
    };
    Some(json!({
        "target": "meraki",
        "credentialId": credential_id,
        "touches": touches,
        "title": step.title,
        "why": cause.map(|c| c.why.clone()).unwrap_or_default(),
        "evidence": evidence,
        "settings": settings,
        "steps": steps,
        "expect": expect,
        "risk": step.risk,
        "blastRadius": step.impact,
        "manualSteps": manual,
        "undoSteps": undo,
    }))
}

/// Proposes each Meraki API step of a plan as an API change, touching the
/// scope's organisation, and marks the step with it; a step that cannot be
/// proposed says why in its note.
fn propose_api_steps(
    state: &AppState,
    hub: &crate::mcp::changes::api::ApiHub,
    project_id: &str,
    report: &mut Report,
    credential_id: &str,
    organization_of: &BTreeMap<String, String>,
) -> Vec<crate::mcp::changes::api::model::ApiChange> {
    let seqs: Vec<u32> = report
        .plan
        .iter()
        .filter(|s| s.kind == FixKind::Api && s.api.is_some() && s.api_proposal_id.is_none())
        .map(|s| s.seq)
        .collect();
    let mut out = Vec::new();
    for seq in seqs {
        let Some(mut v) = proposal_for_step(report, seq, credential_id) else {
            continue;
        };
        let device = report
            .plan
            .iter()
            .find(|s| s.seq == seq)
            .map(|s| s.device.clone())
            .unwrap_or_default();
        if let Some(org) = organization_of.get(&device) {
            v["touches"]["organization"] = json!(org);
        }
        let run_id = report.id.clone();
        let Some(step) = report.plan.iter_mut().find(|s| s.seq == seq) else {
            continue;
        };
        let made = serde_json::from_value::<crate::mcp::changes::api::model::Proposal>(v)
            .map_err(|e| e.to_string())
            .and_then(|p| {
                crate::mcp::changes::api::propose_for_plan_step(
                    state, hub, project_id, &run_id, step, p,
                )
            });
        match made {
            Ok(c) => out.push(c),
            Err(e) => step.note = format!("Not proposed: {e}"),
        }
    }
    out
}

/// Diagnoses the chosen Meraki networks with the project's saved key; the
/// progress and the report arrive as Diagnose's own events.
#[tauri::command]
pub async fn diagnose_meraki_start(
    app: AppHandle,
    credential_id: String,
    network_ids: Vec<String>,
    depth: Option<String>,
    symptom: Option<String>,
) -> Result<String, String> {
    let state = app.state::<AppState>();
    crate::licence::permit(&state, crate::licence::Action::Diagnose)?;
    let project_id = open_project(&state).ok_or("Open a project first.")?;
    if network_ids.is_empty() || network_ids.len() > 25 {
        return Err("Pick 1 to 25 Meraki networks.".into());
    }
    // Diagnose reaches Meraki only within the project's scope.
    let scope = crate::meraki_scope::current(&state, &project_id)?;
    if scope.is_empty() {
        return Err(crate::meraki_scope::NO_SCOPE.to_string());
    }
    let depth = match depth.as_deref().unwrap_or("quick") {
        "full" => Depth::Full,
        _ => Depth::Quick,
    };
    if app.state::<DiagnoseHub>().is_running() {
        return Err("A diagnosis is still running. Wait for it, or press Stop and start again once it has stopped.".into());
    }
    state.limiter.allow(crate::ratelimit::Job::Diagnose)?;
    let client = crate::meraki::client_for(&state, &credential_id, "diagnose network")?;
    let networks = crate::meraki_scope::Gate::new(scope, &client)
        .chosen(&network_ids)
        .await?;
    let organization_of: BTreeMap<String, String> = networks
        .iter()
        .filter_map(|n| Some((n.name.clone(), n.organization_id.clone()?)))
        .collect();
    let run_id = super::new_run_id();
    let cancel = app.state::<DiagnoseHub>().register(&run_id);
    let id = run_id.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let started = now_ms();
        let base = Progress {
            run_id: id.clone(),
            project_id: project_id.clone(),
            scope: "Meraki networks".into(),
            ..Default::default()
        };
        let mut inputs = Vec::new();
        let mut names = Vec::new();
        let total = networks.len();
        for (i, net) in networks.iter().enumerate() {
            if *cancel.borrow() {
                break;
            }
            let _ = app.emit(
                EVENT,
                Progress {
                    kind: "device".into(),
                    device: net.name.clone(),
                    state: "running".into(),
                    done: i,
                    total,
                    ..base.clone()
                },
            );
            inputs.push(input_for(&client, net, depth).await);
            names.push(net.name.clone());
            let _ = app.emit(
                EVENT,
                Progress {
                    kind: "device".into(),
                    device: net.name.clone(),
                    state: "done".into(),
                    done: i + 1,
                    total,
                    ..base.clone()
                },
            );
        }
        let secrets = crate::mcp::vault_secrets(&state);
        if inputs.is_empty() {
            let e = String::from("No network was read.");
            let _ = app.emit(
                EVENT,
                Progress {
                    kind: "failed".into(),
                    error: redact::gate(&e, &secrets).unwrap_or_else(|_| redact::WITHHELD.into()),
                    ..base
                },
            );
            app.state::<DiagnoseHub>().done(&id);
            return;
        }
        let redact_fn = move |s: &str| {
            redact::gate(s, &secrets).unwrap_or_else(|_| redact::WITHHELD.to_string())
        };
        let mut report = corelens_diagnose::diagnose(
            Library::embedded(),
            &corelens_diagnose::Run {
                online_advisories: None,
                id: id.clone(),
                scope: Scope::Devices {
                    devices: names.clone(),
                },
                depth,
                symptom,
                started_ms: started,
                finished_ms: now_ms(),
                cancelled: *cancel.borrow(),
                devices: &inputs,
                links: &[],
                previous: None,
                templates: None,
                redact: &redact_fn,
                path: None,
                path_note: String::new(),
                probe: Vec::new(),
                patterns: &[],
                specialists: None,
                targeted: false,
                budget: None,
            },
        );
        for step in &mut report.plan {
            if step.kind == FixKind::Api {
                step.risk = "A Dashboard setting: applied through the Meraki change path after approval, never typed on a device.".into();
            }
        }
        report.summary = corelens_diagnose::report::summary(&report);
        // Each Dashboard setting of the fix plan waits as an API change:
        // the review offers Approve, Download proposal and Deny.
        let proposed = propose_api_steps(
            &state,
            &app.state::<crate::mcp::changes::api::ApiHub>(),
            &project_id,
            &mut report,
            &credential_id,
            &organization_of,
        );
        let stored = state.db.lock().map_err(db_err).and_then(|conn| {
            super::store::put(&conn, &project_id, "operator", &report).map_err(db_err)
        });
        for c in &proposed {
            crate::mcp::changes::api::emit(&app, c);
        }
        match stored {
            Ok(_) => {
                let _ = app.emit(
                    EVENT,
                    Progress {
                        kind: "finished".into(),
                        summary: report.summary.clone(),
                        total: names.len(),
                        devices: names,
                        ..base
                    },
                );
            }
            Err(e) => {
                let _ = app.emit(
                    EVENT,
                    Progress {
                        kind: "failed".into(),
                        error: e,
                        ..base
                    },
                );
            }
        }
        app.state::<DiagnoseHub>().done(&id);
    });
    Ok(run_id)
}

/// One Meraki step of a kept diagnosis as a proposal for the change path.
#[tauri::command(async)]
pub fn diagnose_meraki_proposal(
    state: tauri::State<'_, AppState>,
    run_id: String,
    seq: u32,
    credential_id: String,
) -> Result<Value, String> {
    let conn = state.db.lock().map_err(db_err)?;
    let (_, report) = super::store::get(&conn, &run_id)
        .map_err(db_err)?
        .ok_or("That diagnosis is no longer kept.")?;
    proposal_for_step(&report, seq, &credential_id)
        .ok_or_else(|| "That step is not a Meraki setting.".to_string())
}

#[cfg(test)]
#[path = "meraki_tests.rs"]
mod tests;
