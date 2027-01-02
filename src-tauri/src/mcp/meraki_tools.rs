//! The assistant's Meraki tools: live troubleshooting over the Dashboard
//! API with the open project's saved Meraki key.
//!
//! Eight of them read, with the GET-only client of `corelens-meraki`. The
//! ninth, `meraki_live_tool`, starts a Dashboard live tool (ping, ARP
//! table, MAC table, cable test): none changes a configuration, and each
//! run waits for the engineer's approval in the Corelens window, one run
//! at a time. Only the decision below makes the approved-run token the
//! live client needs, so no read tool can reach it.
//!
//! Client names, MAC addresses and user names are masked in what the tools
//! return, whichever model asked: an answer stays in the conversation, and
//! the conversation can go on with another model. A mask is the same for
//! the same value for as long as the application runs, so the model can
//! still tell two clients apart and follow one through several answers. A
//! client is found by its whole name only. Every call is
//! recorded in the activity list and the ledger by the dispatcher, as
//! every tool is.

use corelens_diagnose::report::counted;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};

use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::sync::oneshot;

use corelens_meraki::api::{DeviceKind, Network};
use corelens_meraki::live::{ApprovedRun, LiveTool};
use corelens_meraki::troubleshoot::{ClientQuery, EventFilter, EventTopic, FailureFilter};
use corelens_meraki::Client;

use crate::meraki_scope::Gate;

use super::{Host, Raw, Source};

/// The tools this module answers.
pub const TOOLS: &[&str] = &[
    "meraki_find_client",
    "meraki_client_health",
    "meraki_wireless_failures",
    "meraki_events",
    "meraki_dhcp_settings",
    "meraki_ssid_auth",
    "meraki_switch_port",
    "meraki_uplinks",
    "meraki_live_tool",
];

/// The event the page hears the waiting live-tool runs on.
pub const EVENT: &str = "corelens://meraki-live-proposals";
/// How long a run waits for the engineer.
const WAIT_MINUTES: u64 = 10;
/// The most access points whose signal is read in one answer.
const MAX_APS: usize = 20;

fn raw(result: Result<String, String>) -> Raw {
    Raw {
        result,
        device: String::new(),
        address: String::new(),
        command: String::new(),
    }
}

fn text(v: &Value, k: &str) -> Option<String> {
    v.get(k)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn number(v: &Value, k: &str) -> Option<u64> {
    v.get(k).and_then(Value::as_u64)
}

// ---- Masking ----

fn salt() -> &'static [u8; 16] {
    static S: OnceLock<[u8; 16]> = OnceLock::new();
    S.get_or_init(|| *uuid::Uuid::new_v4().as_bytes())
}

fn tag(value: &str) -> String {
    let mut h = Sha256::new();
    h.update(salt());
    h.update(value.trim().to_ascii_lowercase().as_bytes());
    h.finalize()[..3]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Masks personal identifiers in an answer.
#[derive(Clone, Copy)]
pub(crate) struct Mask;

impl Mask {
    fn name(self, s: &str) -> String {
        if !s.trim().is_empty() {
            format!("client-{}", tag(s))
        } else {
            s.to_string()
        }
    }

    /// A user name, as a tag that is the same for the same name.
    pub(crate) fn user(self, s: &str) -> String {
        if !s.trim().is_empty() {
            format!("user-{}", tag(s))
        } else {
            s.to_string()
        }
    }

    pub(crate) fn mac(self, s: &str) -> String {
        match corelens_meraki::troubleshoot::normal_mac(s) {
            // The manufacturer's half stays: it says what kind of device it is.
            Some(m) => format!("{}:xx:xx:xx#{}", &m[..8], tag(&m)),
            None => format!("mac#{}", tag(s)),
        }
    }

    /// What the device on a port says of itself: an endpoint gives its MAC
    /// address there under several names, and a phone inside its own.
    fn neighbour(self, v: &mut Value) {
        match v {
            Value::Object(m) => m.values_mut().for_each(|x| self.neighbour(x)),
            Value::Array(a) => a.iter_mut().for_each(|x| self.neighbour(x)),
            Value::String(s) => {
                let phone = s
                    .get(..3)
                    .filter(|p| p.eq_ignore_ascii_case("SEP"))
                    .and_then(|_| s.get(3..15));
                if corelens_meraki::troubleshoot::normal_mac(s).is_some() {
                    *s = self.mac(s);
                } else if let Some(m) =
                    phone.filter(|m| corelens_meraki::troubleshoot::normal_mac(m).is_some())
                {
                    *s = format!("SEP {}", self.mac(m));
                }
            }
            _ => {}
        }
    }

    /// Walks an answer and masks every field that names a person or a
    /// client; user names go altogether.
    pub(crate) fn value(self, v: &mut Value) {
        match v {
            Value::Object(m) => {
                m.remove("user");
                m.remove("username");
                for (k, x) in m.iter_mut() {
                    let key = k.as_str();
                    if let Value::String(s) = x {
                        if matches!(key, "mac" | "clientMac") {
                            *s = self.mac(s);
                        } else if matches!(
                            key,
                            "description"
                                | "clientDescription"
                                | "dhcpHostname"
                                | "mdnsName"
                                | "clientName"
                        ) {
                            *s = self.name(s);
                        }
                    } else {
                        if matches!(key, "lldp" | "cdp") {
                            self.neighbour(x);
                        }
                        self.value(x);
                    }
                }
            }
            Value::Array(a) => a.iter_mut().for_each(|x| self.value(x)),
            _ => {}
        }
    }

    fn json<T: Serialize>(self, t: &T) -> String {
        let mut v = serde_json::to_value(t).unwrap_or(Value::Null);
        self.value(&mut v);
        serde_json::to_string_pretty(&v).unwrap_or_default()
    }
}

// ---- The key and the network ----

/// The project's saved Meraki key to use: the one named, or the only one.
fn credential(state: &crate::AppState, project: &str, args: &Value) -> Result<String, String> {
    let saved = {
        let conn = state
            .db
            .lock()
            .map_err(|_| "The local database is busy; ask again.")?;
        crate::db::list_credentials(&conn, project).unwrap_or_default()
    };
    let keys: Vec<_> = saved
        .iter()
        .filter(|c| c.2 == crate::meraki::KIND)
        .collect();
    // The application's key is the one to use, unless a project's is named.
    let app_set = state
        .db
        .lock()
        .ok()
        .and_then(|conn| {
            crate::db::credential_of(
                &conn,
                &crate::db::LoginOwner::Project(crate::meraki::APP_OWNER.into()),
                crate::meraki::APP_KEY_ID,
            )
            .ok()
            .flatten()
        })
        .is_some();
    if app_set && text(args, "credential").is_none() {
        return Ok(crate::meraki::APP_KEY_ID.to_string());
    }
    let labels = || {
        keys.iter()
            .map(|c| format!("\"{}\"", c.1))
            .collect::<Vec<_>>()
            .join(", ")
    };
    match text(args, "credential") {
        Some(asked) => keys
            .iter()
            .find(|c| c.0 == asked || c.1.eq_ignore_ascii_case(&asked))
            .map(|c| c.0.clone())
            .ok_or_else(|| {
                format!(
                    "No saved Meraki API key is called {asked:?}. Saved Meraki keys: {}.",
                    if keys.is_empty() {
                        "none".into()
                    } else {
                        labels()
                    }
                )
            }),
        None => match keys.as_slice() {
            [] => Err(format!(
                "{} Never ask for the key in the chat.",
                crate::meraki::NO_KEY
            )),
            [one] => Ok(one.0.clone()),
            _ => Err(format!(
                "This project has more than one Meraki API key; name one in credential: {}.",
                labels()
            )),
        },
    }
}

fn hours(args: &Value) -> Option<u32> {
    number(args, "hours").map(|h| (h.clamp(1, 744) * 3600) as u32)
}

/// `meraki_*`: one call, with the key opened for it and recorded as used.
pub async fn tool(host: &Host<'_>, project: &str, tool: &str, args: &Value) -> Raw {
    if !args.is_object() {
        return raw(Err(format!("{tool} takes an object of arguments.")));
    }
    if tool == "meraki_live_tool" {
        return live(host, project, args).await;
    }
    let state = host.state;
    let mask = Mask;
    // The organisations chosen for the project; with none, only the
    // lookup of where a named device of the project is can be made.
    let scope = match crate::meraki_scope::current(state, project) {
        Ok(s) => s,
        Err(e) => return raw(Err(e)),
    };
    // A device of the project named: its serial, before any key is opened.
    let named = match text(args, "target") {
        Some(d) => match crate::meraki_scope::project_device(state, project, &d) {
            Ok(found) => Some(found),
            Err(e) => return raw(Err(e)),
        },
        None => None,
    };
    if scope.is_empty() && named.is_none() {
        return raw(Err(crate::meraki_scope::NO_SCOPE.to_string()));
    }
    let id = match credential(state, project, args) {
        Ok(id) => id,
        Err(e) => return raw(Err(e)),
    };
    let client = match crate::meraki::client_for(state, &id, &format!("assistant: {tool}")) {
        Ok(c) => c,
        Err(e) => return raw(Err(e)),
    };
    let mut gate = Gate::new(scope, &client);
    let mut args = args.clone();
    let mut device_net: Option<Network> = None;
    if let Some((label, serial)) = &named {
        match crate::meraki_scope::place_device(state, project, &mut gate, label, serial).await {
            Ok(placed) => {
                // The device stands in for the filter each tool takes.
                let model = device_model(state, project, serial);
                let kind = corelens_meraki::api::Device {
                    serial: serial.clone(),
                    name: None,
                    model,
                    mac: None,
                    lan_ip: None,
                    network_id: None,
                    firmware: None,
                    tags: Vec::new(),
                    notes: None,
                }
                .kind();
                if tool == "meraki_switch_port" && text(&args, "switch").is_none() {
                    args["switch"] = json!(serial);
                }
                if kind == DeviceKind::Wireless
                    && matches!(tool, "meraki_wireless_failures" | "meraki_events")
                    && text(&args, "ap").is_none()
                {
                    args["ap"] = json!(serial);
                }
                device_net = Some(placed.network);
            }
            Err(e) => {
                let mut r = raw(Err(e));
                r.command = tool.to_string();
                return r;
            }
        }
    }
    let args = &args;
    let result = if tool == "meraki_switch_port" {
        match gate
            .serial(&text(args, "switch").unwrap_or_default(), None)
            .await
        {
            Err(e) => Err(e),
            Ok(()) => switch_port(&client, args, mask).await,
        }
    } else {
        let checked = match device_net {
            Some(net) if text(args, "network").is_none() => Ok(net),
            _ => {
                gate.network(&text(args, "network").unwrap_or_default())
                    .await
            }
        };
        let checked = match checked {
            Ok(net) => match text(args, "ap") {
                // An access point named as a filter must be one of the
                // network's own.
                Some(ap) => gate.serial(&ap, Some(&net.id)).await.map(|_| net),
                None => Ok(net),
            },
            Err(e) => Err(e),
        };
        match checked {
            Err(e) => Err(e),
            Ok(net) => match tool {
                "meraki_find_client" => find_client(&client, &net, args, mask).await,
                "meraki_client_health" => client_health(&client, &net, args, mask).await,
                "meraki_wireless_failures" => failures(&client, &net, args, mask).await,
                "meraki_events" => events(&client, &net, args, mask).await,
                "meraki_dhcp_settings" => dhcp(&client, &net, mask).await,
                "meraki_ssid_auth" => ssid_auth(&client, &net, mask).await,
                "meraki_uplinks" => uplinks(&client, &net, mask).await,
                _ => Err(format!("{tool} is not a Meraki tool.")),
            },
        }
    };
    let mut r = raw(result);
    r.command = tool.to_string();
    r
}

/// The model the project records for a device of that serial.
fn device_model(state: &crate::AppState, project: &str, serial: &str) -> Option<String> {
    let conn = state.db.lock().ok()?;
    let package = crate::db::load_project(&conn, project).ok()??;
    super::project::devices(&package.document)
        .into_iter()
        .find(|d| crate::meraki_scope::serial_of(d).as_deref() == Some(serial))
        .map(|d| d.field("model").to_string())
        .filter(|m| !m.is_empty())
}

fn head(net: &Network) -> String {
    format!(
        "Meraki network {} ({}), read from the Dashboard just now.\n",
        net.name, net.id
    )
}

/// The clients whose whole name is `name`, whatever its case. The Dashboard
/// answers with every name that holds the text, which would let a masked
/// name be found out a letter at a time.
fn of_that_name(
    found: Vec<corelens_meraki::troubleshoot::MerakiClient>,
    name: &str,
) -> Vec<corelens_meraki::troubleshoot::MerakiClient> {
    let want = name.trim().to_lowercase();
    found
        .into_iter()
        .filter(|c| {
            c.description
                .as_deref()
                .is_some_and(|d| d.trim().to_lowercase() == want)
        })
        .collect()
}

async fn find_client(
    client: &Client,
    net: &Network,
    args: &Value,
    mask: Mask,
) -> Result<String, String> {
    let q = match (text(args, "mac"), text(args, "ip"), text(args, "name")) {
        (Some(m), None, None) => ClientQuery::Mac(m),
        (None, Some(i), None) => ClientQuery::Ip(i),
        (None, None, Some(n)) => ClientQuery::Name(n),
        _ => return Err("Give exactly one of mac, ip or name.".into()),
    };
    let days = number(args, "days").unwrap_or(7).clamp(1, 31) as u32;
    let found = client
        .find_clients(&net.id, &q, Some(days * 86_400))
        .await
        .map_err(|e| e.to_string())?;
    let (found, whole) = match &q {
        ClientQuery::Name(n) => (
            of_that_name(found, n),
            " A name is matched whole, never a part of it; the MAC or IP address finds a client too.",
        ),
        _ => (found, ""),
    };
    if found.is_empty() {
        return Ok(format!(
            "{}No client matched in the last {}.{whole}",
            head(net),
            counted(days as usize, "day", "days")
        ));
    }
    Ok(format!(
        "{}{} seen in the last {}. Pass a client's id to meraki_client_health.\n{}",
        head(net),
        counted(found.len(), "client", "clients"),
        counted(days as usize, "day", "days"),
        mask.json(&found)
    ))
}

async fn client_health(
    client: &Client,
    net: &Network,
    args: &Value,
    mask: Mask,
) -> Result<String, String> {
    let cid =
        text(args, "client").ok_or("client is missing: the id meraki_find_client returned.")?;
    let span = hours(args);
    let details = client
        .client_details(&net.id, &cid)
        .await
        .map_err(|e| e.to_string())?;
    let mut out = json!({ "client": details });
    let mut notes = Vec::new();
    let wireless =
        details.ssid.is_some() || details.recent_device_connection.as_deref() == Some("Wireless");
    if wireless {
        match client.client_connection_stats(&net.id, &cid, span).await {
            Ok(s) => out["connectionStats"] = json!(s.connection_stats),
            Err(e) => notes.push(format!("connection stats: {e}")),
        }
        match client.client_latency_stats(&net.id, &cid, span).await {
            Ok(s) => {
                let avg: BTreeMap<String, Option<f64>> = s
                    .latency_stats
                    .into_iter()
                    .map(|(k, v)| (k, v.avg))
                    .collect();
                out["latencyAvgMs"] = json!(avg);
            }
            Err(e) => notes.push(format!("latency: {e}")),
        }
        match client.client_events(&net.id, &cid, span).await {
            Ok(ev) => out["recentEvents"] = json!(ev.into_iter().take(40).collect::<Vec<_>>()),
            Err(e) => notes.push(format!("connectivity events: {e}")),
        }
    } else {
        notes.push("a wired client: the wireless statistics do not apply".into());
    }
    if !notes.is_empty() {
        out["notRead"] = json!(notes);
    }
    Ok(format!("{}{}", head(net), mask.json(&out)))
}

async fn failures(
    client: &Client,
    net: &Network,
    args: &Value,
    mask: Mask,
) -> Result<String, String> {
    let filter = FailureFilter {
        ssid: number(args, "ssid").map(|s| s as u32),
        serial: text(args, "ap"),
        client_id: text(args, "client"),
        timespan: hours(args),
    };
    let s = client
        .wireless_failures(&net.id, &filter)
        .await
        .map_err(|e| e.to_string())?;
    Ok(format!(
        "{}{}. Steps: assoc = association, auth = authentication (802.1X/PSK), dhcp = no address, dns = no name resolution.\n{}",
        head(net),
        counted(s.total as usize, "failed connection", "failed connections"),
        mask.json(&s)
    ))
}

async fn events(
    client: &Client,
    net: &Network,
    args: &Value,
    mask: Mask,
) -> Result<String, String> {
    let topic = match text(args, "topic") {
        Some(t) => Some(EventTopic::parse(&t).ok_or("topic is 8021x, radius or dhcp.")?),
        None => None,
    };
    let mut product = text(args, "product_type");
    if product.is_none() && net.product_types.len() > 1 {
        product = Some(
            match topic {
                Some(EventTopic::Dhcp) if net.has("appliance") => "appliance",
                Some(_) if net.has("wireless") => "wireless",
                _ => net
                    .product_types
                    .first()
                    .map(String::as_str)
                    .unwrap_or("wireless"),
            }
            .to_string(),
        );
    }
    let filter = EventFilter {
        product_type: product.clone(),
        included_event_types: args
            .get("event_types")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .take(20)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        client_mac: text(args, "client_mac"),
        device_serial: text(args, "ap"),
        topics: topic.into_iter().collect(),
        per_page: Some(500),
    };
    let ev = client
        .events(&net.id, &filter)
        .await
        .map_err(|e| e.to_string())?;
    let mut by_type: BTreeMap<String, usize> = BTreeMap::new();
    for e in &ev {
        *by_type
            .entry(e.kind.clone().unwrap_or_default())
            .or_default() += 1;
    }
    Ok(format!(
        "{}{}{} from the newest 500. By type: {}\n{}",
        head(net),
        counted(ev.len(), "event", "events"),
        product.map(|p| format!(" of {p}")).unwrap_or_default(),
        serde_json::to_string(&by_type).unwrap_or_default(),
        mask.json(&ev.into_iter().take(100).collect::<Vec<_>>())
    ))
}

/// How many clients were seen on each VLAN over the last day.
pub(crate) async fn clients_per_vlan(
    client: &Client,
    network_id: &str,
) -> Result<BTreeMap<String, u64>, String> {
    let list: Vec<Value> = client
        .get_paged(
            &format!("/networks/{network_id}/clients"),
            &[("timespan", "86400".into()), ("perPage", "1000".into())],
        )
        .await
        .map_err(|e| e.to_string())?;
    let mut out = BTreeMap::new();
    for c in list {
        let v = match c.get("vlan") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => continue,
        };
        *out.entry(v).or_default() += 1;
    }
    Ok(out)
}

async fn dhcp(client: &Client, net: &Network, mask: Mask) -> Result<String, String> {
    if !net.has("appliance") {
        return Ok(format!(
            "{}This network has no MX appliance, so it has no appliance VLANs or DHCP settings.",
            head(net)
        ));
    }
    let vlans = client
        .appliance_vlans(&net.id)
        .await
        .map_err(|e| e.to_string())?;
    let seen = clients_per_vlan(client, &net.id).await;
    let rows: Vec<Value> = vlans
        .iter()
        .map(|v| {
            let id = v.vlan_id();
            let pool = v.pool_size().map(|p| p.saturating_sub(v.reserved()));
            let clients = seen.as_ref().ok().map(|s| s.get(&id).copied().unwrap_or(0));
            let used = match (pool, clients) {
                (Some(p), Some(c)) if p > 0 => Some(((c as f64 / p as f64) * 1000.0).round() / 10.0),
                _ => None,
            };
            json!({
                "vlan": v, "addressesToGive": pool, "clientsSeenLastDay": clients, "poolUsedPercent": used
            })
        })
        .collect();
    let note = match &seen {
        Ok(_) => "Pool use counts the clients seen in the last day against the subnet less its reserved ranges; fixed assignments are counted, not listed.".to_string(),
        Err(e) => format!("Clients could not be read ({e}), so pool use is not given."),
    };
    Ok(format!("{}{note}\n{}", head(net), mask.json(&rows)))
}

async fn ssid_auth(client: &Client, net: &Network, mask: Mask) -> Result<String, String> {
    if !net.has("wireless") {
        return Ok(format!(
            "{}This network has no wireless, so it has no SSIDs.",
            head(net)
        ));
    }
    let ssids: Vec<_> = client
        .ssid_auth(&net.id)
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|s| s.enabled == Some(true))
        .collect();
    let mut notes = Vec::new();
    let channel: Vec<Value> = match client.channel_utilisation(&net.id, None).await {
        Ok(aps) => aps
            .iter()
            .map(|a| {
                json!({
                    "ap": a.serial,
                    "avg24GHzPercent": corelens_meraki::troubleshoot::ApUtilisation::average(&a.wifi0).map(|x| x.round()),
                    "avg5GHzPercent": corelens_meraki::troubleshoot::ApUtilisation::average(&a.wifi1).map(|x| x.round()),
                    "nonWifi5GHzPercent": corelens_meraki::troubleshoot::ApUtilisation::average_non_wifi(&a.wifi1).map(|x| x.round()),
                })
            })
            .collect(),
        Err(e) => {
            notes.push(format!("channel utilisation: {e}"));
            Vec::new()
        }
    };
    let mut signal = Vec::new();
    match client.devices(&net.id).await {
        Ok(devs) => {
            for d in devs
                .iter()
                .filter(|d| d.kind() == DeviceKind::Wireless)
                .take(MAX_APS)
            {
                match client.ap_signal(&net.id, &d.serial, None).await {
                    Ok(s) => signal.push(json!({ "ap": d.serial, "name": d.name, "snrDb": s.snr, "rssiDbm": s.rssi })),
                    Err(e) => notes.push(format!("signal of {}: {e}", d.serial)),
                }
            }
        }
        Err(e) => notes.push(format!("devices: {e}")),
    }
    let out = json!({ "ssids": ssids, "channelUtilisationLastDay": channel, "signalLastDay": signal, "notRead": notes });
    Ok(format!(
        "{}Enabled SSIDs. Pre-shared keys and RADIUS secrets are never read.\n{}",
        head(net),
        mask.json(&out)
    ))
}

async fn switch_port(client: &Client, args: &Value, mask: Mask) -> Result<String, String> {
    let serial = text(args, "switch").ok_or("switch is missing: the switch's serial.")?;
    let port = text(args, "port").ok_or("port is missing.")?;
    let r = client
        .switch_port(&serial, &port, hours(args))
        .await
        .map_err(|e| e.to_string())?;
    if r.status.is_none() {
        return Err(format!("Switch {serial} has no port {port}."));
    }
    Ok(format!(
        "Meraki switch {serial} port {port}, read from the Dashboard just now.\n{}",
        mask.json(&r)
    ))
}

async fn uplinks(client: &Client, net: &Network, mask: Mask) -> Result<String, String> {
    let r = client.uplinks(&net.id).await.map_err(|e| e.to_string())?;
    Ok(format!(
        "{}Loss and latency are over the last five minutes.\n{}",
        head(net),
        mask.json(&r)
    ))
}

// ---- The live tools ----

/// A live-tool run waiting for the engineer.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveProposal {
    pub id: String,
    pub project_id: String,
    pub serial: String,
    /// `ping`, `arpTable`, `macTable` or `cableTest`.
    pub tool: String,
    /// What it does, in a sentence.
    pub what: String,
    /// It drops links while it runs.
    pub disruptive: bool,
    pub why: String,
    pub asked_by: String,
    pub created_ms: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LiveDecision {
    pub approved: bool,
    pub note: String,
}

type Sink = Arc<dyn Fn(&[LiveProposal]) + Send + Sync>;

/// The live-tool runs waiting for the engineer, and whether one is
/// running: one at a time.
#[derive(Default)]
pub struct Waits {
    waiting: Mutex<Vec<(LiveProposal, Option<oneshot::Sender<LiveDecision>>)>>,
    running: Mutex<bool>,
    sink: Mutex<Option<Sink>>,
}

impl Waits {
    pub fn report_to(&self, sink: impl Fn(&[LiveProposal]) + Send + Sync + 'static) {
        if let Ok(mut s) = self.sink.lock() {
            *s = Some(Arc::new(sink));
        }
    }

    pub fn list(&self) -> Vec<LiveProposal> {
        self.waiting
            .lock()
            .map(|w| w.iter().map(|(p, _)| p.clone()).collect())
            .unwrap_or_default()
    }

    fn changed(&self) {
        let list = self.list();
        let sink = self.sink.lock().ok().and_then(|s| s.clone());
        if let Some(sink) = sink {
            sink(&list);
        }
    }

    /// Adds a proposal, unless one is waiting or running already.
    fn add(&self, p: LiveProposal) -> Result<oneshot::Receiver<LiveDecision>, String> {
        let busy = "Another Meraki live tool run is waiting for the engineer or running; they run one at a time. Wait for it to finish, then ask again.";
        let (tx, rx) = oneshot::channel();
        {
            let running = self.running.lock().map_err(|_| "busy")?;
            let mut w = self.waiting.lock().map_err(|_| "busy")?;
            if *running || !w.is_empty() {
                return Err(busy.into());
            }
            w.push((p, Some(tx)));
        }
        self.changed();
        Ok(rx)
    }

    fn withdraw(&self, id: &str) {
        let had = self
            .waiting
            .lock()
            .map(|mut w| {
                let before = w.len();
                w.retain(|(p, _)| p.id != id);
                before != w.len()
            })
            .unwrap_or(false);
        if had {
            self.changed();
        }
    }

    pub fn decide(
        &self,
        open: Option<&str>,
        id: &str,
        decision: LiveDecision,
    ) -> Result<(), String> {
        let gone = "That live tool run is no longer waiting for a decision.";
        let tx = {
            let mut w = self.waiting.lock().map_err(|_| "busy")?;
            let at = w.iter().position(|(p, _)| p.id == id).ok_or(gone)?;
            // Decided only from the project it was asked in: a run on one
            // customer's device is not approved while another's is open.
            if open.map(str::trim) != Some(w[at].0.project_id.as_str()) {
                return Err("That live tool run belongs to a project other than the one that is open; open that project to decide it.".into());
            }
            w.remove(at).1
        };
        self.changed();
        tx.ok_or(gone)?.send(decision).map_err(|_| gone.to_string())
    }

    fn set_running(&self, on: bool) {
        if let Ok(mut r) = self.running.lock() {
            *r = on;
        }
    }
}

/// Takes a waiting run away if the call that asked is dropped, and marks
/// the run finished however it ends.
struct Guard<'a> {
    waits: &'a Waits,
    id: String,
}

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        self.waits.withdraw(&self.id);
        self.waits.set_running(false);
    }
}

/// `meraki_live_tool`: ask the engineer to approve one run, wait, run it.
async fn live(host: &Host<'_>, project: &str, args: &Value) -> Raw {
    let state = host.state;
    let Some(waits) = host.changes.map(|h| &h.meraki_live) else {
        return raw(Err(
            "A live tool run can only be approved in the Corelens window, and it is not open."
                .into(),
        ));
    };
    let serial = text(args, "serial").unwrap_or_default();
    if corelens_meraki::troubleshoot::segment("serial", &serial).is_err() {
        return raw(Err("serial is missing or is not a device serial.".into()));
    }
    let ports: Vec<String> = args
        .get("ports")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let tool = match LiveTool::parse(
        &text(args, "tool").unwrap_or_default(),
        text(args, "ping_target").as_deref(),
        number(args, "count").map(|c| c as u32),
        text(args, "mac").as_deref(),
        &ports,
    ) {
        Ok(t) => t,
        Err(e) => return raw(Err(e.to_string())),
    };
    // A run that disturbs traffic (a cable test drops the tested ports'
    // links) acts on the network; an AI set to diagnose only is refused it
    // before anything is asked or read.
    if let Source::Chat { provider, .. } = &host.source {
        if tool.disruptive() && !crate::ai::may_change(state, provider) {
            return raw(Err(format!(
                "{} A {} disturbs traffic while it runs, so it is not run for it: recommend it to the engineer, who can run it from Corelens.",
                crate::ai::DIAGNOSE_ONLY,
                tool.path_name()
            )));
        }
    }
    let tool_name = tool.path_name();
    let Some(why) = text(args, "why") else {
        return raw(Err(
            "why is missing: one sentence the engineer reads before approving.".into(),
        ));
    };
    let scope = match crate::meraki_scope::current(state, project) {
        Ok(s) => s,
        Err(e) => return raw(Err(e)),
    };
    // A device of the project is placed first: when its organisation has
    // not been chosen for the project, that is what is said.
    let named = crate::meraki_scope::project_device(state, project, &serial).ok();
    if scope.is_empty() && named.is_none() {
        return raw(Err(crate::meraki_scope::NO_SCOPE.to_string()));
    }
    let cred = match credential(state, project, args) {
        Ok(c) => c,
        Err(e) => return raw(Err(e)),
    };
    // The device must be in a network of the project's scope before the
    // engineer is asked anything.
    let reader = match crate::meraki::client_for(state, &cred, "assistant: meraki_live_tool scope")
    {
        Ok(c) => c,
        Err(e) => return raw(Err(e)),
    };
    let mut gate = Gate::new(scope, &reader);
    if let Some((label, s)) = &named {
        if let Err(e) = crate::meraki_scope::place_device(state, project, &mut gate, label, s).await
        {
            return raw(Err(e));
        }
    }
    if let Err(e) = gate.serial(&serial, None).await {
        return raw(Err(e));
    }
    let asked_by = match &host.source {
        Source::Chat { provider, model } => format!("{provider} {model}").trim().to_string(),
        // The name is the client's own word, so what it is comes with it.
        Source::Mcp { .. } => host.source.describe(),
        _ => String::new(),
    };
    let id = format!("mlive-{}", uuid::Uuid::new_v4().simple());
    let proposal = LiveProposal {
        id: id.clone(),
        project_id: project.to_string(),
        serial: serial.clone(),
        tool: tool.path_name().to_string(),
        what: tool.describe(),
        disruptive: tool.disruptive(),
        why: why.chars().take(500).collect(),
        asked_by,
        created_ms: crate::db::now_ms(),
    };
    let what = format!("{} on {serial}", tool.describe());
    let rx = match waits.add(proposal) {
        Ok(rx) => rx,
        Err(e) => return raw(Err(e)),
    };
    let _guard = Guard {
        waits,
        id: id.clone(),
    };
    let decided = tokio::time::timeout(std::time::Duration::from_secs(WAIT_MINUTES * 60), rx).await;
    let decision = match decided {
        Err(_) => {
            return raw(Err(format!(
            "The engineer did not answer within {WAIT_MINUTES} minutes; the {what} was not run."
        )))
        }
        Ok(Err(_)) => {
            return raw(Err(format!(
                "The request was withdrawn; the {what} was not run."
            )))
        }
        Ok(Ok(d)) => d,
    };
    let secrets = super::vault_secrets(state);
    super::ledger::note_logged(
        state,
        &secrets,
        Some(project),
        if decision.approved {
            "meraki.live_approved"
        } else {
            "meraki.live_denied"
        },
        &host.source.describe(),
        json!({ "approval": id, "serial": serial, "tool": tool.path_name(), "what": tool.describe() }),
    );
    if !decision.approved {
        let note = decision.note.trim();
        return raw(Err(format!(
            "The engineer declined the {what}.{}",
            if note.is_empty() {
                String::new()
            } else {
                format!(" Their note: {note}")
            }
        )));
    }
    waits.set_running(true);
    // The token is made here, from the approval just given, and is spent
    // by the one run it allows.
    let approved = match ApprovedRun::granted(&id, &serial, tool) {
        Ok(a) => a,
        Err(e) => return raw(Err(e.to_string())),
    };
    let live = match crate::meraki::live_client_for(state, &cred, "assistant: meraki_live_tool") {
        Ok(c) => c,
        Err(e) => return raw(Err(e)),
    };
    let mask = Mask;
    let mut out = raw(match live.run(approved).await {
        Ok(r) => {
            let mut result = r.result.clone();
            mask.value(&mut result);
            Ok(format!(
                "Approved and run: {what} (run {}, status {}{}).\n{}",
                r.run_id,
                r.status,
                if r.finished {
                    ""
                } else {
                    "; it had not finished when the wait ended"
                },
                serde_json::to_string_pretty(&result).unwrap_or_default()
            ))
        }
        Err(e) => Err(format!(
            "The engineer approved the {what}, but it could not run: {e}"
        )),
    });
    out.device = serial;
    out.command = format!("liveTools/{tool_name}");
    out
}

/// The waiting live-tool runs, for a window that opens after one was asked.
#[tauri::command]
pub fn meraki_live_proposals(
    hub: tauri::State<'_, super::changes::ChangeHub>,
) -> Vec<LiveProposal> {
    hub.meraki_live.list()
}

/// The engineer's answer to a live-tool run.
#[tauri::command]
pub fn meraki_live_decide(
    state: tauri::State<'_, crate::AppState>,
    hub: tauri::State<'_, super::changes::ChangeHub>,
    id: String,
    approve: bool,
    note: Option<String>,
) -> Result<(), String> {
    // Asked for before the licence ended, approved after: refused; a denial
    // is always taken.
    if approve {
        crate::licence::permit(&state, crate::licence::Action::AiTool)?;
    }
    hub.meraki_live.decide(
        crate::commands::open_project(&state).as_deref(),
        &id,
        LiveDecision {
            approved: approve,
            note: note
                .map(|s| s.chars().take(2_000).collect())
                .unwrap_or_default(),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_endpoints_address_in_its_neighbour_text_is_masked() {
        let given = json!({
            "lldp": { "systemName": "EXAMPLE-SW", "chassisId": "00:11:22:33:44:55" },
            "cdp": { "deviceId": "SEP001122334455", "portId": "Port 1" }
        });
        let mut v = given;
        Mask.value(&mut v);
        let out = v.to_string();
        assert!(
            !out.contains("33:44:55") && !out.contains("334455"),
            "{out}"
        );
        assert!(
            out.contains("EXAMPLE-SW") && out.contains("Port 1"),
            "{out}"
        );
    }

    #[test]
    fn a_client_is_found_by_its_whole_name_and_not_by_a_part_of_it() {
        let named = |n: &str| corelens_meraki::troubleshoot::MerakiClient {
            description: Some(n.into()),
            ..Default::default()
        };
        let found = || vec![named("Example-Laptop"), named("Example-Laptop-2")];
        assert_eq!(of_that_name(found(), " example-laptop ").len(), 1);
        for part in ["E", "Example", "Laptop", "Example-Laptop-"] {
            assert!(of_that_name(found(), part).is_empty(), "{part}");
        }
    }

    fn proposal(project: &str) -> LiveProposal {
        LiveProposal {
            id: "mlive-1".into(),
            project_id: project.into(),
            serial: "Q2AA-0001".into(),
            tool: "ping".into(),
            what: "Ping 192.0.2.1".into(),
            disruptive: false,
            why: "A test.".into(),
            asked_by: String::new(),
            created_ms: 1,
        }
    }

    fn yes() -> LiveDecision {
        LiveDecision {
            approved: true,
            note: String::new(),
        }
    }

    /// A live run asked in one project is not approved from the window
    /// while another project, or none, is open: the engineer would be
    /// approving a run on a device of a customer they are not looking at.
    #[test]
    fn a_live_run_is_decided_only_while_its_project_is_open() {
        let waits = Waits::default();
        let mut rx = waits.add(proposal("p1")).unwrap();
        let e = waits.decide(Some("p2"), "mlive-1", yes()).unwrap_err();
        assert!(e.contains("project"), "{e}");
        assert!(waits.decide(None, "mlive-1", yes()).is_err());
        assert_eq!(waits.list().len(), 1, "it still waits");
        assert!(rx.try_recv().is_err(), "no decision was sent");
        waits.decide(Some("p1"), "mlive-1", yes()).unwrap();
        assert_eq!(rx.try_recv().unwrap(), yes());
        assert!(waits.list().is_empty());
    }

    /// A cable test drops the tested ports' links while it runs: an AI set
    /// to diagnose only is refused it before anything is asked or read. A
    /// ping is not refused for that reason.
    #[tokio::test]
    async fn a_diagnose_only_ai_is_refused_a_live_tool_that_disturbs_traffic() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let hub = crate::mcp::changes::ChangeHub::default();
        static NOOP: fn(&crate::mcp::Activity) = |_| {};
        let emit_change = |_: &crate::mcp::changes::Change| {};
        let host = |source: Source| Host {
            state: &state,
            templates: None,
            ssh_port: 22,
            emit: &NOOP,
            changes: Some(&hub),
            emit_change: &emit_change,
            source,
            app: None,
        };
        let chat = host(Source::Chat {
            provider: "ollama".into(),
            model: "m".into(),
        });
        let cable = serde_json::json!({ "serial": "Q2AA-0001", "tool": "cableTest", "ports": ["1"], "why": "A test." });
        let r = tool(&chat, "p1", "meraki_live_tool", &cable).await;
        let e = r.result.unwrap_err();
        assert!(e.contains("diagnose only"), "{e}");
        assert!(waits_empty(&hub), "nothing was asked");
        let ping = serde_json::json!({ "serial": "Q2AA-0001", "tool": "ping", "ping_target": "192.0.2.1", "why": "A test." });
        let r = tool(&chat, "p1", "meraki_live_tool", &ping).await;
        assert!(!r.result.unwrap_err().contains("diagnose only"));
        let mcp = host(Source::Mcp { client: None });
        let r = tool(&mcp, "p1", "meraki_live_tool", &cable).await;
        assert!(!r.result.unwrap_err().contains("diagnose only"));
    }

    fn waits_empty(hub: &crate::mcp::changes::ChangeHub) -> bool {
        hub.meraki_live.list().is_empty()
    }
}
