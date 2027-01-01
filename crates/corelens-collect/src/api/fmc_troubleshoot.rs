//! Live troubleshooting reads from the FMC that manages a set of FTDs:
//! device health, alerts, interfaces, what is waiting to be deployed, the
//! access rules with their hit counts, NAT, static routes, site-to-site VPN
//! topologies and their tunnels, HA pairs and the audit log.
//!
//! Two ways in, one set of paths:
//!
//! - **On-premises FMC.** The documented token request
//!   (`POST /api/fmc_platform/v1/auth/generatetoken`, [`super::fmc::login`])
//!   with the certificate pinned per host the way an SSH host key is.
//! - **Cloud-delivered FMC** (Security Cloud Control). An API token sent as
//!   `Authorization: Bearer`, to one of Cisco's documented regional API
//!   hosts ([`CDFMC_HOSTS`]) under [`CDFMC_BASE`], where the FMC REST paths
//!   are served unchanged. No other host is accepted, whoever names it,
//!   and its certificate is checked as any public site's: a public
//!   authority signed it for that host name. The token is not sent
//!   otherwise, and no kept fingerprint is looked at.
//!
//! After sign-in every request is a GET. **Built from Cisco's FMC and
//! Security Cloud Control API documentation.** Devices, alerts, interfaces,
//! what waits to deploy, access rules with hit counts, NAT, static routes
//! and the audit log have since been read from an FMC 7.7 (virtual) and
//! corrected to what it answered; HA pairs and tunnel states were empty
//! there (no pair, no topology), and the cloud-delivered FMC has not
//! answered at all, so those stay as documented. A field the documentation
//! does not promise is read where it is present and left blank where it
//! is not.

use std::collections::{BTreeMap, HashMap};
use std::net::Ipv4Addr;
use std::sync::Arc;

use serde_json::{json, Value};

use super::{ApiClient, ApiError, CertPin, PinPolicy};

pub fn verified_against_hardware() -> bool {
    false
}

/// Cisco's regional API hosts for the cloud-delivered FMC, by region, as
/// the Security Cloud Control Firewall Manager API documentation lists them.
pub const CDFMC_HOSTS: &[(&str, &str)] = &[
    ("us", "api.us.security.cisco.com"),
    ("eu", "api.eu.security.cisco.com"),
    ("apj", "api.apj.security.cisco.com"),
    ("au", "api.au.security.cisco.com"),
    ("in", "api.in.security.cisco.com"),
    ("uae", "api.uae.security.cisco.com"),
];

/// Where the FMC REST paths sit on a regional host.
pub const CDFMC_BASE: &str = "/firewall/v1/cdfmc";

/// The host for a region word or a host name, when it is one of [`CDFMC_HOSTS`].
pub fn cdfmc_host(region_or_host: &str) -> Option<&'static str> {
    let want = region_or_host.trim().to_ascii_lowercase();
    CDFMC_HOSTS
        .iter()
        .find(|(r, h)| *r == want || *h == want)
        .map(|(_, h)| *h)
}

/// Which kind of FMC a connection is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Manager {
    OnPrem,
    Cloud,
}

impl Manager {
    /// The word a fix proposal's target carries.
    pub fn word(self) -> &'static str {
        match self {
            Manager::OnPrem => "fmc",
            Manager::Cloud => "cdfmc",
        }
    }
}

/// A signed-in FMC.
pub struct Fmc {
    http: reqwest::Client,
    host: String,
    base: &'static str,
    header: (&'static str, String),
    pub domain: String,
    pub manager: Manager,
    pin: Option<Arc<CertPin>>,
}

/// How often, and how far apart, a hit-count read the FMC is still busy
/// with is made again.
const HIT_COUNT_TRIES: u32 = 4;
const HIT_COUNT_PAUSE: std::time::Duration = std::time::Duration::from_secs(5);

/// An identifier from the FMC, checked before it goes into a path.
pub fn id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

fn s(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

fn at(v: &Value, pointer: &str) -> String {
    match v.pointer(pointer) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

/// Object names and literal values of a rule's field, as one list.
fn names_and_literals(v: &Value, key: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(objs) = v
        .pointer(&format!("/{key}/objects"))
        .and_then(Value::as_array)
    {
        out.extend(objs.iter().map(|o| s(o, "name")).filter(|n| !n.is_empty()));
    }
    if let Some(lits) = v
        .pointer(&format!("/{key}/literals"))
        .and_then(Value::as_array)
    {
        for l in lits {
            let value = s(l, "value");
            if !value.is_empty() {
                out.push(value);
            } else if !s(l, "protocol").is_empty() {
                let p = proto_word(&s(l, "protocol"));
                let port = s(l, "port");
                out.push(if port.is_empty() {
                    p
                } else {
                    format!("{p}/{port}")
                });
            }
        }
    }
    out
}

/// A single referenced object's name (`{"name": …}`), or a literal's value.
fn object_name(v: &Value, key: &str) -> String {
    let n = at(v, &format!("/{key}/name"));
    if !n.is_empty() {
        return n;
    }
    let lit = at(v, &format!("/{key}/literal/value"));
    if !lit.is_empty() {
        return lit;
    }
    at(v, &format!("/{key}/value"))
}

/// An FMC health message as plain text: its line breaks and list items
/// (`<br>`, `<li>`, `<p>`) become "; ", other tags go, and the few
/// entities it uses are read.
pub fn plain_text(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('>') else {
            out.push_str(&rest[open..]);
            rest = "";
            break;
        };
        let tag = rest[open + 1..open + close]
            .trim_start_matches('/')
            .trim()
            .to_ascii_lowercase();
        if ["br", "br/", "li", "p"].contains(&tag.as_str()) && !out.trim_end().is_empty() {
            let trimmed = out.trim_end().trim_end_matches(';').trim_end().len();
            out.truncate(trimmed);
            out.push_str("; ");
        }
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    let out = out
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&");
    out.trim().trim_end_matches(';').trim().to_string()
}

fn proto_word(p: &str) -> String {
    match p.trim().to_ascii_uppercase().as_str() {
        "6" | "TCP" => "tcp".into(),
        "17" | "UDP" => "udp".into(),
        "1" | "ICMP" => "icmp".into(),
        other => other.to_ascii_lowercase(),
    }
}

impl Fmc {
    /// Signs in to an on-premises FMC with a username and password; its
    /// certificate is checked against `pin` before the password is sent.
    pub async fn on_prem(
        host: &str,
        username: &str,
        password: &str,
        pin: PinPolicy,
    ) -> Result<Fmc, ApiError> {
        let client = ApiClient::new(host, pin, 60)?;
        let session = super::fmc::login(&client, username, password).await?;
        Fmc::from_session(&client, session)
    }

    /// An on-premises FMC already signed in to through `client`, so one
    /// token serves these reads and a change through [`super::fmc_write`].
    pub fn from_session(client: &ApiClient, session: super::fmc::Session) -> Result<Fmc, ApiError> {
        if !id_ok(&session.domain) {
            return Err(ApiError::Auth(
                "the FMC named a domain that is not an identifier".into(),
            ));
        }
        Ok(Fmc {
            http: client.client.clone(),
            host: client.host.clone(),
            base: "",
            header: ("X-auth-access-token", session.token),
            domain: session.domain,
            manager: Manager::OnPrem,
            pin: Some(client.pin.clone()),
        })
    }

    /// The cloud-delivered FMC at one of Cisco's regional hosts, with an
    /// API token. Any other host is refused before anything is sent.
    pub async fn cloud(region_or_host: &str, token: &str) -> Result<Fmc, ApiError> {
        let host = cdfmc_host(region_or_host).ok_or_else(|| {
            ApiError::Transport(format!(
                "{region_or_host} is not one of Cisco's regional API hosts for the cloud-delivered FMC"
            ))
        })?;
        if token.trim().is_empty() || token.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(ApiError::Auth(
                "the API token is empty or not one line".into(),
            ));
        }
        let client = ApiClient::new(host, PinPolicy::PublicCa, 60)?;
        let mut fmc = Fmc {
            http: client.client.clone(),
            host: host.to_string(),
            base: CDFMC_BASE,
            header: ("Authorization", format!("Bearer {}", token.trim())),
            domain: String::new(),
            manager: Manager::Cloud,
            pin: Some(client.pin.clone()),
        };
        let body = fmc
            .get(&fmc.url("/api/fmc_platform/v1/info/domain"))
            .await?;
        let items = body
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let domain = items
            .iter()
            .find(|d| s(d, "name").eq_ignore_ascii_case("Global"))
            .or_else(|| items.first())
            .map(|d| s(d, "uuid"))
            .filter(|d| id_ok(d))
            .ok_or_else(|| ApiError::Auth("the cloud-delivered FMC named no domain".into()))?;
        fmc.domain = domain;
        Ok(fmc)
    }

    /// The FMC's software version and the names of its domains: what a
    /// connection test shows. The version is read from the first item of
    /// the answer, or from the answer itself where it has no items.
    pub async fn about(&self) -> Result<(Option<String>, Vec<String>), ApiError> {
        let v = self
            .get(&self.url("/api/fmc_platform/v1/info/serverversion"))
            .await?;
        let first = v.pointer("/items/0").unwrap_or(&v);
        let version = Some(s(first, "serverVersion")).filter(|x| !x.is_empty());
        let d = self
            .get(&self.url("/api/fmc_platform/v1/info/domain"))
            .await?;
        let domains = d
            .get("items")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|x| s(x, "name"))
                    .filter(|n| !n.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        Ok((version, domains))
    }

    /// The certificate fingerprint seen on this connection.
    pub fn seen(&self) -> Option<String> {
        self.pin.as_ref().and_then(|p| p.seen())
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    fn url(&self, path: &str) -> String {
        format!("https://{}{}{}", self.host, self.base, path)
    }

    fn config(&self, path: &str) -> String {
        self.url(&format!("/api/fmc_config/v1/domain/{}{path}", self.domain))
    }

    fn fail(&self, e: reqwest::Error) -> ApiError {
        match &self.pin {
            Some(p) => super::transport(e, p),
            None => ApiError::Transport(e.without_url().to_string()),
        }
    }

    async fn get(&self, url: &str) -> Result<Value, ApiError> {
        let resp = self
            .http
            .get(url)
            .header(self.header.0, &self.header.1)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|e| self.fail(e))?;
        let status = resp.status().as_u16();
        let text = resp
            .text()
            .await
            .map_err(|e| ApiError::Body(e.without_url().to_string()))?;
        if status == 401 || status == 403 {
            return Err(ApiError::Auth(format!("HTTP {status}")));
        }
        if status >= 400 {
            return Err(ApiError::Status(status, text.chars().take(200).collect()));
        }
        serde_json::from_str(&text).map_err(|e| ApiError::Body(e.to_string()))
    }

    /// Every item of a listing under the domain's configuration, following
    /// `paging.next` on the same host (at most 20 pages).
    async fn list(&self, path: &str, query: &str) -> Result<Vec<Value>, ApiError> {
        let mut url = self.config(path);
        url.push('?');
        if !query.is_empty() {
            url.push_str(query);
            url.push('&');
        }
        url.push_str("expanded=true&limit=1000");
        self.pages(url).await
    }

    async fn pages(&self, first: String) -> Result<Vec<Value>, ApiError> {
        let mut url = first;
        let mut out = Vec::new();
        let same = self.url("/");
        for _ in 0..20 {
            let body = self.get(&url).await?;
            if let Some(list) = body.get("items").and_then(Value::as_array) {
                out.extend(list.iter().cloned());
            }
            match body.pointer("/paging/next/0").and_then(Value::as_str) {
                Some(next) if next.starts_with(&same) => url = next.to_string(),
                _ => break,
            }
        }
        Ok(out)
    }

    // ------------------------------------------------------------ reads

    /// The managed devices with their health and versions.
    pub async fn devices(&self) -> Result<Vec<Value>, ApiError> {
        let items = self.list("/devices/devicerecords", "").await?;
        Ok(items
            .iter()
            .map(|d| {
                json!({
                    "id": s(d, "id"),
                    "name": s(d, "name"),
                    "host": s(d, "hostName"),
                    "model": s(d, "model"),
                    "version": s(d, "sw_version"),
                    "health": s(d, "healthStatus"),
                    "health_message": s(d, "healthMessage"),
                    "connected": s(d, "isConnected"),
                    "deploy": s(d, "deploymentStatus"),
                    "mode": s(d, "ftdMode"),
                })
            })
            .collect())
    }

    /// Health alerts, newest first as the FMC gives them; for one device
    /// when its id is given.
    pub async fn alerts(&self, device_id: Option<&str>) -> Result<Vec<Value>, ApiError> {
        let query = match device_id.filter(|d| id_ok(d)) {
            Some(d) => format!("filter=deviceUUIDs:{d}"),
            None => String::new(),
        };
        let items = self.list("/health/alerts", &query).await?;
        Ok(items
            .iter()
            .map(|a| {
                // An FMC 7.7 alert has no name or description: the module
                // names it and `details` says what it found, in HTML.
                let module = s(a, "moduleID");
                let details = plain_text(&s(a, "details"));
                let or = |v: String, other: &str| if v.is_empty() { other.to_string() } else { v };
                json!({
                    "device_id": s(a, "deviceUUID"),
                    "module": module,
                    "status": s(a, "status").to_ascii_uppercase(),
                    "name": or(s(a, "name"), &module),
                    "description": or(s(a, "description"), &details),
                    "details": details,
                    "at": s(a, "timestamp"),
                })
            })
            .collect())
    }

    /// A device's physical interfaces, subinterfaces and EtherChannels as
    /// configured (enabled, zone, name, address). The FMC's configuration
    /// does not say whether a link is up; health alerts do.
    pub async fn interfaces(&self, device_id: &str) -> Result<Vec<Value>, ApiError> {
        if !id_ok(device_id) {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        // An interface names its zone by id; the zones say their names.
        let zones = self.list("/object/securityzones", "").await?;
        for (kind, path) in [
            ("physical", "physicalinterfaces"),
            ("subinterface", "subinterfaces"),
            ("etherchannel", "etherchannelinterfaces"),
        ] {
            let mut items = self
                .list(&format!("/devices/devicerecords/{device_id}/{path}"), "")
                .await?;
            super::fmc::name_zones(&mut items, &zones);
            for i in &items {
                let ip = {
                    let a = at(i, "/ipv4/static/address");
                    let m = at(i, "/ipv4/static/netmask");
                    if !a.is_empty() {
                        if m.is_empty() {
                            a
                        } else {
                            format!("{a}/{m}")
                        }
                    } else if i.pointer("/ipv4/dhcp").is_some() {
                        "dhcp".into()
                    } else {
                        String::new()
                    }
                };
                let members: Vec<String> = i
                    .get("selectedInterfaces")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().map(|m| s(m, "name")).collect())
                    .unwrap_or_default();
                out.push(json!({
                    "kind": kind,
                    "id": s(i, "id"),
                    "name": super::fmc::interface_name(i).unwrap_or_default(),
                    "ifname": s(i, "ifname"),
                    "enabled": i.get("enabled").and_then(Value::as_bool).map(|b| if b { "yes" } else { "no" }).unwrap_or(""),
                    "zone": at(i, "/securityZone/name"),
                    "mode": s(i, "mode"),
                    "ip": ip,
                    "mtu": s(i, "MTU"),
                    "vlan": s(i, "vlanId"),
                    "members": members.join(", "),
                    "description": s(i, "description"),
                }));
            }
        }
        Ok(out)
    }

    /// The devices with configuration changed and not yet deployed.
    pub async fn deployable(&self) -> Result<Vec<Value>, ApiError> {
        let items = self.list("/deployment/deployabledevices", "").await?;
        Ok(items
            .iter()
            .map(|d| {
                let pending = super::fmc::pending_policies(d);
                let device = at(d, "/device/name");
                json!({
                    "device_id": at(d, "/device/id"),
                    "device": if device.is_empty() { s(d, "name") } else { device },
                    "up_to_date": d.get("upToDate").and_then(Value::as_bool).map(|b| if b { "yes" } else { "no" }).unwrap_or("no"),
                    "can_deploy": d.get("canBeDeployed").and_then(Value::as_bool).map(|b| if b { "yes" } else { "no" }).unwrap_or(""),
                    "version": s(d, "version"),
                    "interruption": s(d, "trafficInterruption"),
                    "pending": pending.join(", "),
                    "message": s(d, "message"),
                })
            })
            .collect())
    }

    /// The policy of `kind` (`AccessPolicy`, `FTDNatPolicy`) assigned to a device.
    pub async fn assigned(
        &self,
        kind: &str,
        device_id: &str,
    ) -> Result<Option<(String, String)>, ApiError> {
        let items = self.list("/assignment/policyassignments", "").await?;
        Ok(items
            .iter()
            .find(|a| {
                at(a, "/policy/type") == kind
                    && a.get("targets")
                        .and_then(Value::as_array)
                        .map(|t| t.iter().any(|x| s(x, "id") == device_id))
                        .unwrap_or(false)
            })
            .map(|a| (at(a, "/policy/id"), at(a, "/policy/name")))
            .filter(|(id, _)| id_ok(id)))
    }

    /// The network and port objects, by name, for matching an address or
    /// a port against a rule.
    pub async fn objects(&self) -> Result<Objects, ApiError> {
        let mut o = Objects::default();
        for a in self.list("/object/networkaddresses", "").await? {
            o.networks
                .entry(s(&a, "name"))
                .or_default()
                .push(s(&a, "value"));
        }
        for g in self.list("/object/networkgroups", "").await? {
            let entry = o.networks.entry(s(&g, "name")).or_default();
            for m in g
                .get("objects")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                entry.push(s(m, "name"));
            }
            for l in g
                .get("literals")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                entry.push(s(l, "value"));
            }
        }
        for p in self.list("/object/protocolportobjects", "").await? {
            o.ports
                .entry(s(&p, "name"))
                .or_default()
                .push((proto_word(&s(&p, "protocol")), s(&p, "port")));
        }
        for g in self.list("/object/portobjectgroups", "").await? {
            let members: Vec<String> = g
                .get("objects")
                .and_then(Value::as_array)
                .map(|a| a.iter().map(|m| s(m, "name")).collect())
                .unwrap_or_default();
            o.port_groups.insert(s(&g, "name"), members);
        }
        Ok(o)
    }

    /// The access rules of the device's access policy, in order, each with
    /// its hit count on that device. `path` marks each rule as matching
    /// the flow or not (`yes`, `no`, `unknown`).
    pub async fn access_rules(
        &self,
        device_id: &str,
        objects: &Objects,
        path: Option<&Flow>,
    ) -> Result<Option<(String, String, Vec<Value>)>, ApiError> {
        let Some((policy_id, policy)) = self.assigned("AccessPolicy", device_id).await? else {
            return Ok(None);
        };
        let rules = self
            .list(
                &format!("/policy/accesspolicies/{policy_id}/accessrules"),
                "",
            )
            .await?;
        // Hit counts on this device. An FMC too old for them still has its rules read.
        let hits: HashMap<String, (String, String)> =
            match self.hit_counts(&policy_id, device_id).await {
                Ok(items) => items
                    .iter()
                    .map(|h| {
                        (
                            at(h, "/rule/id"),
                            // A rule never hit has `" "` for its last hit.
                            (
                                s(h, "hitCount"),
                                s(h, "lastHitTimeStamp").trim().to_string(),
                            ),
                        )
                    })
                    .collect(),
                Err(ApiError::Auth(e)) => return Err(ApiError::Auth(e)),
                Err(_) => HashMap::new(),
            };
        let mut out = Vec::new();
        for (i, r) in rules.iter().enumerate() {
            let id = s(r, "id");
            let index = r
                .pointer("/metadata/ruleIndex")
                .and_then(Value::as_u64)
                .unwrap_or(i as u64 + 1);
            let sources = names_and_literals(r, "sourceNetworks");
            let destinations = names_and_literals(r, "destinationNetworks");
            let ports = names_and_literals(r, "destinationPorts");
            let (count, last) = hits
                .get(&id)
                .cloned()
                .unwrap_or_else(|| ("unknown".into(), String::new()));
            let matched = path
                .map(|f| {
                    f.rule_matches(objects, &sources, &destinations, &ports)
                        .to_string()
                })
                .unwrap_or_default();
            out.push(json!({
                "policy_id": policy_id,
                "policy": policy,
                "rule_id": id,
                "index": index.to_string(),
                "name": s(r, "name"),
                "action": s(r, "action").to_ascii_uppercase(),
                "enabled": if r.get("enabled").and_then(Value::as_bool).unwrap_or(true) { "yes" } else { "no" },
                "src_zones": names_and_literals(r, "sourceZones").join(", "),
                "dst_zones": names_and_literals(r, "destinationZones").join(", "),
                "sources": sources.join(", "),
                "destinations": destinations.join(", "),
                "ports": ports.join(", "),
                "source_ports": names_and_literals(r, "sourcePorts").join(", "),
                "hits": count,
                "last_hit": last,
                "path_match": matched,
            }));
        }
        Ok(Some((policy_id, policy, out)))
    }

    /// The access policy's hit counts on one device. The FMC fetches them
    /// from the device on the first request and answers any other request
    /// in the meantime with HTTP 400 "Hit count operation is already under
    /// process"; that read is made again, a few times, a few seconds apart.
    /// Nothing else is.
    async fn hit_counts(&self, policy_id: &str, device_id: &str) -> Result<Vec<Value>, ApiError> {
        let path = format!("/policy/accesspolicies/{policy_id}/operational/hitcounts");
        let query = format!("filter=deviceId:{device_id}");
        let mut tries = 0;
        loop {
            match self.list(&path, &query).await {
                Err(ApiError::Status(400, said))
                    if said.contains("already under process") && tries < HIT_COUNT_TRIES =>
                {
                    tries += 1;
                    tokio::time::sleep(HIT_COUNT_PAUSE).await;
                }
                other => return other,
            }
        }
    }

    /// The device's NAT rules: the auto NAT rules (network object NAT) and
    /// the manual (twice) NAT rules of its NAT policy.
    pub async fn nat(
        &self,
        device_id: &str,
        objects: &Objects,
        path: Option<&Flow>,
    ) -> Result<Option<(String, String, Vec<Value>)>, ApiError> {
        let Some((policy_id, policy)) = self.assigned("FTDNatPolicy", device_id).await? else {
            return Ok(None);
        };
        let mut out = Vec::new();
        for (kind, sub) in [("manual", "manualnatrules"), ("auto", "autonatrules")] {
            let rules = self
                .list(&format!("/policy/ftdnatpolicies/{policy_id}/{sub}"), "")
                .await?;
            for r in &rules {
                // The rule translates to (or for) the interface's own address
                // rather than an object: shown as `interface`, and matched as nothing.
                let iface_flag = |k: &str| r.get(k).and_then(Value::as_bool) == Some(true);
                let shown = |name: &str, flag: &str| {
                    if name.is_empty() && iface_flag(flag) {
                        "interface".to_string()
                    } else {
                        name.to_string()
                    }
                };
                let (os, od, ts, td) = if kind == "auto" {
                    (
                        object_name(r, "originalNetwork"),
                        String::new(),
                        object_name(r, "translatedNetwork"),
                        String::new(),
                    )
                } else {
                    (
                        object_name(r, "originalSource"),
                        object_name(r, "originalDestination"),
                        object_name(r, "translatedSource"),
                        object_name(r, "translatedDestination"),
                    )
                };
                let matched = path
                    .map(|f| {
                        let hit = |name: &str, ip: Ipv4Addr| -> Option<bool> {
                            if name.is_empty() {
                                Some(false)
                            } else {
                                objects.net_matches(&[name.to_string()], ip)
                            }
                        };
                        let all = [
                            hit(&os, f.src),
                            hit(&od, f.dst),
                            hit(&td, f.dst),
                            hit(&os, f.dst),
                            hit(&ts, f.src),
                        ];
                        if all.contains(&Some(true)) {
                            "yes"
                        } else if all.contains(&None) {
                            "unknown"
                        } else {
                            "no"
                        }
                        .to_string()
                    })
                    .unwrap_or_default();
                // An FMC 7.7 puts the section in the metadata (BEFORE_AUTO, AFTER_AUTO).
                let section = match s(r, "section") {
                    top if top.is_empty() => at(r, "/metadata/section"),
                    top => top,
                };
                out.push(json!({
                    "policy_id": policy_id,
                    "policy": policy,
                    "rule_id": s(r, "id"),
                    "kind": kind,
                    "sub": sub,
                    "section": section,
                    "nat_type": s(r, "natType"),
                    "enabled": if r.get("enabled").and_then(Value::as_bool).unwrap_or(true) { "yes" } else { "no" },
                    "src_if": object_name(r, "sourceInterface"),
                    "dst_if": object_name(r, "destinationInterface"),
                    "orig_src": os,
                    "orig_dst": shown(&od, "interfaceInOriginalDestination"),
                    "trans_src": shown(&ts, "interfaceInTranslatedSource"),
                    "trans_dst": td,
                    "orig_port": object_name(r, if kind == "auto" { "originalPort" } else { "originalDestinationPort" }),
                    "trans_port": object_name(r, if kind == "auto" { "translatedPort" } else { "translatedDestinationPort" }),
                    "path_match": matched,
                }));
            }
        }
        Ok(Some((policy_id, policy, out)))
    }

    /// The device's IPv4 static routes; `covers_dst` says whether each
    /// covers the flow's destination.
    pub async fn static_routes(
        &self,
        device_id: &str,
        objects: &Objects,
        path: Option<&Flow>,
    ) -> Result<Vec<Value>, ApiError> {
        if !id_ok(device_id) {
            return Ok(Vec::new());
        }
        let items = self
            .list(
                &format!("/devices/devicerecords/{device_id}/routing/ipv4staticroutes"),
                "",
            )
            .await?;
        Ok(items
            .iter()
            .map(|r| {
                let networks: Vec<String> = r
                    .get("selectedNetworks")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().map(|n| s(n, "name")).collect())
                    .unwrap_or_default();
                let gateway = {
                    let o = at(r, "/gateway/object/name");
                    if o.is_empty() {
                        at(r, "/gateway/literal/value")
                    } else {
                        o
                    }
                };
                let covers = path
                    .map(|f| match objects.net_matches(&networks, f.dst) {
                        Some(true) => "yes",
                        Some(false) => "no",
                        None => "unknown",
                    })
                    .unwrap_or("")
                    .to_string();
                json!({
                    "route_id": s(r, "id"),
                    "interface": s(r, "interfaceName"),
                    "networks": networks.join(", "),
                    "gateway": gateway,
                    "metric": s(r, "metricValue"),
                    "tunneled": s(r, "isTunneled"),
                    "covers_dst": covers,
                })
            })
            .collect())
    }

    /// Site-to-site VPN topologies, each tunnel's state where the FMC
    /// reports it, and what each topology negotiates.
    pub async fn vpn(&self) -> Result<Vec<Value>, ApiError> {
        let topologies = self.list("/policy/ftds2svpns", "").await?;
        let mut out = Vec::new();
        for t in &topologies {
            let id = s(t, "id");
            let base = json!({
                "topology": s(t, "name"),
                "topology_id": id,
                "topology_type": s(t, "topologyType"),
                "route_based": s(t, "routeBased"),
                "ike_v1": s(t, "ikeV1Enabled"),
                "ike_v2": s(t, "ikeV2Enabled"),
            });
            let statuses: Vec<Value> = if id_ok(&id) {
                // The listing filtered by topology: every tunnel of it. (A GET
                // of `/health/tunnelstatuses/{id}` with an id the FMC 7.7 does
                // not know answers a body that is not JSON.)
                match self
                    .list(
                        "/health/tunnelstatuses",
                        &format!("filter=vpnTopologyId:{id}"),
                    )
                    .await
                {
                    Ok(list) => list,
                    Err(ApiError::Auth(e)) => return Err(ApiError::Auth(e)),
                    Err(_) => Vec::new(),
                }
            } else {
                Vec::new()
            };
            if statuses.is_empty() {
                let mut row = base.clone();
                row["state"] = json!("UNKNOWN");
                row["message"] = json!("the FMC reported no tunnel status for this topology");
                out.push(row);
                continue;
            }
            for st in &statuses {
                let ip = |peer: &str| {
                    st.pointer(&format!("/{peer}/ipAddresses/v4"))
                        .and_then(Value::as_array)
                        .and_then(|a| a.first())
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string()
                };
                let mut row = base.clone();
                row["peer_a"] = json!(at(st, "/peerA/device/name"));
                row["peer_a_ip"] = json!(ip("peerA"));
                row["peer_b"] = json!(at(st, "/peerB/device/name"));
                row["peer_b_ip"] = json!(ip("peerB"));
                row["state"] = json!(s(st, "state").to_ascii_uppercase());
                row["message"] = json!(s(st, "message"));
                row["last_change"] = json!(s(st, "lastChange"));
                out.push(row);
            }
        }
        Ok(out)
    }

    /// The FTD HA pairs and which unit of each is active.
    pub async fn ha_pairs(&self) -> Result<Vec<Value>, ApiError> {
        let items = self.list("/devicehapairs/ftddevicehapairs", "").await?;
        Ok(items
            .iter()
            .map(|p| {
                json!({
                    "pair_id": s(p, "id"),
                    "name": s(p, "name"),
                    "primary": at(p, "/primary/name"),
                    "secondary": at(p, "/secondary/name"),
                    "primary_status": at(p, "/metadata/primaryStatus/currentStatus"),
                    "secondary_status": at(p, "/metadata/secondaryStatus/currentStatus"),
                })
            })
            .collect())
    }

    /// The newest audit records, at most `limit`.
    pub async fn audit(&self, limit: usize) -> Result<Vec<Value>, ApiError> {
        let url = self.url(&format!(
            "/api/fmc_platform/v1/domain/{}/audit/auditrecords?expanded=true&limit={}",
            self.domain,
            limit.clamp(1, 200)
        ));
        let body = self.get(&url).await?;
        Ok(body
            .get("items")
            .and_then(Value::as_array)
            .map(|l| {
                l.iter()
                    .map(|a| {
                        // An FMC 7.7 writes `subSystem`.
                        let subsystem = match s(a, "subSystem") {
                            v if v.is_empty() => s(a, "subsystem"),
                            v => v,
                        };
                        json!({
                            "time": s(a, "time"),
                            "user": s(a, "username"),
                            "subsystem": subsystem,
                            "message": s(a, "message"),
                            "source": s(a, "source"),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }
}

// ---------------------------------------------------------- matching a flow

/// A flow to look up: source and destination address, protocol and port.
#[derive(Debug, Clone)]
pub struct Flow {
    pub src: Ipv4Addr,
    pub dst: Ipv4Addr,
    pub proto: String,
    pub port: Option<u16>,
}

/// The FMC's network and port objects, by name.
#[derive(Debug, Default, Clone)]
pub struct Objects {
    /// Name → values (an address, a network, a range, or another object's name).
    pub networks: BTreeMap<String, Vec<String>>,
    /// Name → (protocol, port or range).
    pub ports: BTreeMap<String, Vec<(String, String)>>,
    /// Name → member port objects.
    pub port_groups: BTreeMap<String, Vec<String>>,
}

fn in_value(value: &str, ip: Ipv4Addr) -> Option<bool> {
    let v = value.trim();
    if v.eq_ignore_ascii_case("any") || v.eq_ignore_ascii_case("any-ipv4") {
        return Some(true);
    }
    if let Some((a, z)) = v.split_once('-') {
        let (a, z) = (
            a.trim().parse::<Ipv4Addr>().ok()?,
            z.trim().parse::<Ipv4Addr>().ok()?,
        );
        return Some(u32::from(a) <= u32::from(ip) && u32::from(ip) <= u32::from(z));
    }
    let (addr, len) = match v.split_once('/') {
        Some((a, l)) => {
            let len = match l.parse::<u8>() {
                Ok(n) if n <= 32 => n,
                _ => {
                    // A dotted mask.
                    let m: Ipv4Addr = l.parse().ok()?;
                    u32::from(m).count_ones() as u8
                }
            };
            (a.parse::<Ipv4Addr>().ok()?, len)
        }
        None => (v.parse::<Ipv4Addr>().ok()?, 32),
    };
    let mask = if len == 0 {
        0
    } else {
        u32::MAX << (32 - len as u32)
    };
    Some(u32::from(addr) & mask == u32::from(ip) & mask)
}

impl Objects {
    /// Whether any of `entries` (object names or literal values) holds
    /// `ip`: `Some(true)`, `Some(false)` when every one is known and none
    /// does, `None` when one could not be resolved (an FQDN, say). An
    /// empty list is any.
    pub fn net_matches(&self, entries: &[String], ip: Ipv4Addr) -> Option<bool> {
        if entries.is_empty() {
            return Some(true);
        }
        let mut unknown = false;
        for e in entries {
            match self.net_one(e, ip, 0) {
                Some(true) => return Some(true),
                Some(false) => {}
                None => unknown = true,
            }
        }
        if unknown {
            None
        } else {
            Some(false)
        }
    }

    fn net_one(&self, entry: &str, ip: Ipv4Addr, depth: u8) -> Option<bool> {
        if let Some(r) = in_value(entry, ip) {
            return Some(r);
        }
        if depth > 4 {
            return None;
        }
        let values = self.networks.get(entry)?;
        let mut unknown = false;
        for v in values {
            match self.net_one(v, ip, depth + 1) {
                Some(true) => return Some(true),
                Some(false) => {}
                None => unknown = true,
            }
        }
        if unknown {
            None
        } else {
            Some(false)
        }
    }

    /// As [`Objects::net_matches`], for a protocol and port.
    pub fn port_matches(&self, entries: &[String], proto: &str, port: Option<u16>) -> Option<bool> {
        if entries.is_empty() {
            return Some(true);
        }
        let mut unknown = false;
        for e in entries {
            match self.port_one(e, proto, port, 0) {
                Some(true) => return Some(true),
                Some(false) => {}
                None => unknown = true,
            }
        }
        if unknown {
            None
        } else {
            Some(false)
        }
    }

    fn port_one(&self, entry: &str, proto: &str, port: Option<u16>, depth: u8) -> Option<bool> {
        let pair = |p: &str, range: &str| -> Option<bool> {
            if proto_word(p) != proto_word(proto) {
                return Some(false);
            }
            if range.is_empty() {
                return Some(true);
            }
            let port = port?;
            let (a, z) = match range.split_once('-') {
                Some((a, z)) => (a.trim().parse::<u16>().ok()?, z.trim().parse::<u16>().ok()?),
                None => {
                    let n = range.trim().parse::<u16>().ok()?;
                    (n, n)
                }
            };
            Some(a <= port && port <= z)
        };
        if let Some((p, r)) = entry.split_once('/') {
            if matches!(p, "tcp" | "udp" | "icmp") {
                return pair(p, r);
            }
        }
        if matches!(entry, "tcp" | "udp" | "icmp") {
            return pair(entry, "");
        }
        if let Some(list) = self.ports.get(entry) {
            let mut unknown = false;
            for (p, r) in list {
                match pair(p, r) {
                    Some(true) => return Some(true),
                    Some(false) => {}
                    None => unknown = true,
                }
            }
            return if unknown { None } else { Some(false) };
        }
        if depth < 4 {
            if let Some(members) = self.port_groups.get(entry) {
                let r = self.port_matches(members, proto, port);
                return r;
            }
        }
        None
    }
}

impl Flow {
    /// `yes`, `no` or `unknown`: whether a rule with these sources,
    /// destinations and destination ports takes this flow.
    pub fn rule_matches(
        &self,
        objects: &Objects,
        sources: &[String],
        destinations: &[String],
        ports: &[String],
    ) -> &'static str {
        let parts = [
            objects.net_matches(sources, self.src),
            objects.net_matches(destinations, self.dst),
            objects.port_matches(ports, &self.proto, self.port),
        ];
        if parts.contains(&Some(false)) {
            "no"
        } else if parts.contains(&None) {
            "unknown"
        } else {
            "yes"
        }
    }
}
