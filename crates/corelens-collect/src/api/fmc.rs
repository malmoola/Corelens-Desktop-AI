//! Cisco FMC REST: an FTD's access policy, read from the FMC that
//! manages it. Built from Cisco's FMC REST API documentation, then run
//! against an FMC 7.7 (virtual) managing two FTDs, whose answers corrected
//! it: an interface names its zone by id alone, and a subinterface's
//! record names its parent and its number apart.
//!
//! One login — `POST /api/fmc_platform/v1/auth/generatetoken` with HTTP
//! Basic, the documented way to get a token, which answers with the token
//! and the domain in headers — and GETs after it, nothing else:
//!
//! - the device records, to find the FTD the collection reached (by its
//!   address or its name);
//! - the policy assignments, to find the access policy on that device;
//! - that policy (its default action) and its rules, expanded;
//! - the device's physical interfaces and subinterfaces, and the security
//!   zones, for the zone each is in (an interface names its zone by id);
//! - the network and port objects and groups the rules name.
//!
//! What comes back is rows in the collection's own shapes: each enabled rule
//! a `fw_policy` row in rule order (a MONITOR rule logs and does not decide,
//! so it is left out), the default action last; each interface in a zone a
//! `fw_zone` row naming both its interface name and its `nameif`; each object
//! an `fw_object` row. A value the documentation does not promise is left
//! out rather than guessed.

use std::time::Instant;

use serde_json::{json, Value};

use super::{ApiClient, ApiError, ApiOutcome};

pub fn verified_against_hardware() -> bool {
    true
}

/// A signed-in session: the token and the domain the FMC named.
#[derive(Debug, Clone)]
pub struct Session {
    pub token: String,
    pub domain: String,
}

pub async fn login(
    client: &ApiClient,
    username: &str,
    password: &str,
) -> Result<Session, ApiError> {
    let resp = client
        .client
        .post(client.url("/api/fmc_platform/v1/auth/generatetoken"))
        .basic_auth(username, Some(password))
        .send()
        .await
        .map_err(|e| super::transport(e, &client.pin))?;
    let status = resp.status().as_u16();
    if status == 401 || status == 403 {
        return Err(ApiError::Auth(format!("HTTP {status}")));
    }
    if status >= 400 {
        return Err(ApiError::Status(
            status,
            "the token request was refused".into(),
        ));
    }
    let header = |name: &str| {
        resp.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    };
    let token = header("X-auth-access-token")
        .ok_or_else(|| ApiError::Auth("the FMC gave no access token".into()))?;
    let domain =
        header("DOMAIN_UUID").ok_or_else(|| ApiError::Auth("the FMC named no domain".into()))?;
    Ok(Session { token, domain })
}

/// Every item of a listing, following `paging.next` (at most 50 pages).
async fn items(
    client: &ApiClient,
    s: &Session,
    path: &str,
) -> Result<(Vec<Value>, String), ApiError> {
    let mut url = client.url(&format!("/api/fmc_config/v1/domain/{}{path}", s.domain));
    url.push_str(if url.contains('?') { "&" } else { "?" });
    url.push_str("expanded=true&limit=1000");
    let mut out = Vec::new();
    let mut raw = String::new();
    for _ in 0..50 {
        let body = get_json(client, s, &url).await?;
        raw.push_str(&body.to_string());
        raw.push('\n');
        if let Some(list) = body.get("items").and_then(Value::as_array) {
            out.extend(list.iter().cloned());
        }
        match body.pointer("/paging/next/0").and_then(Value::as_str) {
            // Only a page of the same FMC is followed.
            Some(next) if next.starts_with(&client.url("/")) => url = next.to_string(),
            _ => break,
        }
    }
    Ok((out, raw))
}

async fn get_json(client: &ApiClient, s: &Session, url: &str) -> Result<Value, ApiError> {
    let resp = client
        .client
        .get(url)
        .header("X-auth-access-token", &s.token)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| super::transport(e, &client.pin))?;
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

fn s(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(|x| match x {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    })
}

fn proto_name(p: &str) -> String {
    match p.trim().to_ascii_uppercase().as_str() {
        "6" | "TCP" => "tcp".into(),
        "17" | "UDP" => "udp".into(),
        "1" | "ICMP" => "icmp".into(),
        other => other.to_ascii_lowercase(),
    }
}

/// `443` → `tcp/443`, `1000-2000` → `tcp/1000-2000`.
fn port_item(protocol: &str, port: Option<String>) -> String {
    match port {
        Some(p) if !p.is_empty() => format!("{}/{}", proto_name(protocol), p),
        _ => proto_name(protocol),
    }
}

/// A rule's `sourceNetworks` (or the like) as one list: object names and literal values.
fn network_list(rule: &Value, key: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(objs) = rule
        .pointer(&format!("/{key}/objects"))
        .and_then(Value::as_array)
    {
        out.extend(objs.iter().filter_map(|o| s(o, "name")));
    }
    if let Some(lits) = rule
        .pointer(&format!("/{key}/literals"))
        .and_then(Value::as_array)
    {
        out.extend(lits.iter().filter_map(|l| s(l, "value")));
    }
    out
}

fn port_list(rule: &Value, key: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(objs) = rule
        .pointer(&format!("/{key}/objects"))
        .and_then(Value::as_array)
    {
        out.extend(objs.iter().filter_map(|o| s(o, "name")));
    }
    if let Some(lits) = rule
        .pointer(&format!("/{key}/literals"))
        .and_then(Value::as_array)
    {
        out.extend(
            lits.iter()
                .filter_map(|l| s(l, "protocol").map(|p| port_item(&p, s(l, "port")))),
        );
    }
    out
}

fn zone_list(rule: &Value, key: &str) -> Vec<String> {
    rule.pointer(&format!("/{key}/objects"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|o| s(o, "name")).collect())
        .unwrap_or_default()
}

fn verdict_word(action: &str) -> Option<&'static str> {
    match action.trim().to_ascii_uppercase().as_str() {
        "ALLOW" | "TRUST" => Some("allow"),
        "BLOCK" | "BLOCK_RESET" | "BLOCK_INTERACTIVE" | "BLOCK_RESET_INTERACTIVE" => Some("deny"),
        // MONITOR logs and lets evaluation go on: it decides nothing.
        _ => None,
    }
}

/// A policy's rules as `fw_policy` rows, then its default action.
pub fn policy_rows(rules: &[Value], default_action: Option<&str>) -> Vec<Value> {
    let mut out = Vec::new();
    let mut last = 0u64;
    for (i, r) in rules.iter().enumerate() {
        let index = r
            .pointer("/metadata/ruleIndex")
            .and_then(Value::as_u64)
            .unwrap_or(i as u64 + 1);
        last = last.max(index);
        let Some(action) = s(r, "action").as_deref().and_then(verdict_word) else {
            continue;
        };
        let enabled = r.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let mut services = port_list(r, "destinationPorts");
        if services.is_empty() {
            services.push("any".into());
        }
        let mut row = json!({
            "name": s(r, "name").unwrap_or_default(),
            "seq": index.to_string(),
            "src_zones": zone_list(r, "sourceZones").join(", "),
            "dst_zones": zone_list(r, "destinationZones").join(", "),
            "source": network_list(r, "sourceNetworks").join(", "),
            "destination": network_list(r, "destinationNetworks").join(", "),
            "service": services.join(", "),
            "action": action,
            "enabled": if enabled { "yes" } else { "no" },
        });
        // Source ports, where the rule has any: both lists must match.
        let source_ports = port_list(r, "sourcePorts");
        if !source_ports.is_empty() {
            row["source_ports"] = json!(source_ports.join(", "));
        }
        out.push(row);
    }
    if let Some(d) = default_action {
        // Anything but a block lets traffic through (trust, or an intrusion policy).
        let action = if verdict_word(d) == Some("deny") {
            "deny"
        } else {
            "allow"
        };
        out.push(json!({"name": "default action", "seq": (last + 1).to_string(), "source": "any", "destination": "any", "service": "any", "action": action, "enabled": "yes"}));
    }
    out
}

/// An interface's own name. A subinterface's record names its parent
/// (`GigabitEthernet0/1`) and its number apart (`subIntfId`), as the FMC
/// 7.7 answers it; its name is both, `GigabitEthernet0/1.46`.
pub fn interface_name(i: &Value) -> Option<String> {
    let name = s(i, "name")?;
    match (s(i, "type").as_deref(), s(i, "subIntfId")) {
        (Some("SubInterface"), Some(n)) if !name.ends_with(&format!(".{n}")) => {
            Some(format!("{name}.{n}"))
        }
        _ => Some(name),
    }
}

/// What waits to be deployed on one device, from its entry in
/// `/deployment/deployabledevices?expanded=true`: each part of
/// `policyStatusList` that is not up to date, as `name (type)`.
///
/// An FMC 7.7 names its policies but not the device's own settings: an
/// interface edit is listed as `{"policy": {"id", "type":
/// "PG.PLATFORM.PixInterface"}}`, once on its own and again under a
/// nameless `DeviceConfiguration` in its `referredPolicyList`. A nameless
/// part takes a name from its type, a wrapper gives way to what it refers
/// to, each part is listed once, and who last changed it
/// (`modifiedUserInfoList`) is added where the FMC says.
pub fn pending_policies(item: &Value) -> Vec<String> {
    fn stale(p: &Value) -> bool {
        p.get("upToDate").and_then(Value::as_bool) == Some(false)
    }
    fn label(p: &Value) -> String {
        let field = |ptr: &str| {
            p.pointer(ptr)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_string()
        };
        let (name, kind) = (field("/policy/name"), field("/policy/type"));
        let name = if name.is_empty() {
            settings_name(&kind)
        } else {
            name
        };
        let mut out = match (name.is_empty(), kind.is_empty()) {
            (_, true) => name,
            (true, false) => kind,
            (false, false) => format!("{name} ({kind})"),
        };
        let mut by: Vec<&str> = Vec::new();
        for u in p
            .get("modifiedUserInfoList")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(n) = u.get("userName").and_then(Value::as_str) {
                if !n.is_empty() && !by.contains(&n) {
                    by.push(n);
                }
            }
        }
        if !by.is_empty() {
            out.push_str(&format!(", changed by {}", by.join(", ")));
        }
        out
    }
    let mut out: Vec<String> = Vec::new();
    let mut add = |l: String| {
        if !l.is_empty() && !out.contains(&l) {
            out.push(l);
        }
    };
    for p in item
        .get("policyStatusList")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let referred: Vec<&Value> = p
            .get("referredPolicyList")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|r| stale(r))
            .collect();
        let named = p
            .pointer("/policy/name")
            .and_then(Value::as_str)
            .is_some_and(|n| !n.trim().is_empty());
        if stale(p) && (named || referred.is_empty()) {
            add(label(p));
        }
        for r in referred {
            add(label(r));
        }
    }
    out
}

/// A name for one of a device's own settings pages, from its FMC type
/// (`PG.PLATFORM.PixInterface` and the like); empty where none is known.
fn settings_name(kind: &str) -> String {
    let last = kind.rsplit('.').next().unwrap_or_default();
    let known = match last {
        "PixInterface" => "Interfaces",
        "DeviceConfiguration" => "Device configuration",
        "PixStaticRouteTablePage" => "Static routes",
        "F1IPv6StaticRouteTablePage" => "IPv6 static routes",
        "NgfwVirtualRouterPage" => "Virtual routers",
        "NgfwPolicyBasedRouteTablePage" => "Policy-based routing",
        "NgfwECMPZonePage" => "ECMP zones",
        "AsaBGPPage" => "BGP",
        "PixOSPFPage" => "OSPF",
        "AsaOSPFv3Page" => "OSPFv3",
        "PixAsaEigrpPage" => "EIGRP",
        "PixRipPix72Page" => "RIP",
        "NgfwBFDPage" => "BFD",
        "PixIGMPPage" => "IGMP",
        "PixPIMPage" => "PIM",
        "PixMroutePage" => "Multicast routes",
        "PixMBoundaryPage" => "Multicast boundaries",
        "PixDhcpdPage" => "DHCP server",
        "PixDhcpRelayPage" => "DHCP relay",
        "PixDDnsPage" => "DDNS",
        "NgfwInlineSetPage" => "Inline sets",
        "NgfwNetworkVirtualizationEndPoint" => "VXLAN tunnel endpoints",
        "AutomaticApplicationBypassPage" => "Automatic application bypass",
        "NetworkDiscovery" => "Network discovery",
        _ => "",
    };
    known.to_string()
}

/// Puts the zone's name into each interface's `securityZone`. An FMC 7.7
/// names an interface's zone by its id alone (`{"id", "type"}`), so the
/// name comes from the zone list (`/object/securityzones`).
pub fn name_zones(interfaces: &mut [Value], zones: &[Value]) {
    for i in interfaces.iter_mut() {
        let Some(id) = i.pointer("/securityZone/id").and_then(Value::as_str) else {
            continue;
        };
        if i.pointer("/securityZone/name").is_some() {
            continue;
        }
        if let Some(name) = zones
            .iter()
            .find(|z| z.get("id").and_then(Value::as_str) == Some(id))
            .and_then(|z| s(z, "name"))
        {
            i["securityZone"]["name"] = json!(name);
        }
    }
}

/// Each interface in a security zone, as a zone row naming both its
/// interface name and its `nameif` (the name routes and NAT use). The
/// zone's name is read from the interface; [`name_zones`] puts it there
/// where the FMC gave only its id.
pub fn zone_rows(interfaces: &[Value]) -> Vec<Value> {
    interfaces
        .iter()
        .filter_map(|i| {
            let zone = i.pointer("/securityZone/name").and_then(Value::as_str)?;
            let mut names: Vec<String> = Vec::new();
            names.extend(interface_name(i));
            names.extend(s(i, "ifname"));
            (!names.is_empty()).then(|| json!({"name": zone, "interfaces": names.join(", ")}))
        })
        .collect()
}

/// Network and port objects and groups as `fw_object` rows, each with
/// the `kind` that tells a port object from a network one (`address`,
/// `address-group`, `service`, `service-group`): the step lists both.
pub fn object_rows(
    addresses: &[Value],
    net_groups: &[Value],
    ports: &[Value],
    port_groups: &[Value],
) -> Vec<Value> {
    let mut out = Vec::new();
    for o in addresses {
        if let (Some(name), Some(value)) = (s(o, "name"), s(o, "value")) {
            out.push(json!({"name": name, "kind": "address", "host": value}));
        }
    }
    for g in net_groups {
        let Some(name) = s(g, "name") else { continue };
        for m in g
            .get("objects")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(child) = s(m, "name") {
                out.push(json!({"name": name, "kind": "address-group", "member": child}));
            }
        }
        for l in g
            .get("literals")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(value) = s(l, "value") {
                out.push(json!({"name": name, "kind": "address-group", "host": value}));
            }
        }
    }
    for p in ports {
        let (Some(name), Some(protocol)) = (s(p, "name"), s(p, "protocol")) else {
            continue;
        };
        let row = match s(p, "port") {
            Some(port) => match port.split_once('-') {
                Some((a, z)) => {
                    json!({"name": name, "kind": "service", "protocol": proto_name(&protocol), "port_op": "range", "port_start": a.trim(), "port_end": z.trim()})
                }
                None => {
                    json!({"name": name, "kind": "service", "protocol": proto_name(&protocol), "port_op": "eq", "port_start": port.trim()})
                }
            },
            None => json!({"name": name, "kind": "service", "protocol": proto_name(&protocol)}),
        };
        out.push(row);
    }
    for g in port_groups {
        let Some(name) = s(g, "name") else { continue };
        for m in g
            .get("objects")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(child) = s(m, "name") {
                out.push(json!({"name": name, "kind": "service-group", "member": child}));
            }
        }
    }
    out
}

/// What one FTD's policy came to: the three listings as outcomes, one per
/// table, in the order the collection records them.
#[derive(Debug, Default)]
pub struct DevicePolicy {
    /// The FMC's name for the device it matched.
    pub device: String,
    pub policy: Option<String>,
    pub rules: ApiOutcome,
    pub zones: ApiOutcome,
    pub objects: ApiOutcome,
}

/// Read the access policy of the FTD whose address or name is one of `names`.
pub async fn device_policy(
    client: &ApiClient,
    s_: &Session,
    names: &[String],
) -> Result<Option<DevicePolicy>, ApiError> {
    let started = Instant::now();
    let (devices, _) = items(client, s_, "/devices/devicerecords").await?;
    let want: Vec<String> = names
        .iter()
        .map(|n| n.trim().to_ascii_lowercase())
        .filter(|n| !n.is_empty())
        .collect();
    let found = devices.iter().find(|d| {
        ["hostName", "name"].iter().any(|k| {
            s(d, k)
                .map(|v| want.contains(&v.trim().to_ascii_lowercase()))
                .unwrap_or(false)
        })
    });
    let Some(device) = found else { return Ok(None) };
    let device_id = s(device, "id").unwrap_or_default();
    let mut out = DevicePolicy {
        device: s(device, "name").unwrap_or_default(),
        ..Default::default()
    };
    let (assignments, _) = items(client, s_, "/assignment/policyassignments").await?;
    let policy = assignments.iter().find(|a| {
        a.pointer("/policy/type").and_then(Value::as_str) == Some("AccessPolicy")
            && a.get("targets")
                .and_then(Value::as_array)
                .map(|t| {
                    t.iter()
                        .any(|x| s(x, "id").as_deref() == Some(device_id.as_str()))
                })
                .unwrap_or(false)
    });
    if let Some(p) = policy {
        let id = p
            .pointer("/policy/id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        out.policy = p
            .pointer("/policy/name")
            .and_then(Value::as_str)
            .map(str::to_string);
        let head = get_json(
            client,
            s_,
            &client.url(&format!(
                "/api/fmc_config/v1/domain/{}/policy/accesspolicies/{id}",
                s_.domain
            )),
        )
        .await?;
        let default_action = head
            .pointer("/defaultAction/action")
            .and_then(Value::as_str)
            .map(str::to_string);
        let (rules, raw) = items(
            client,
            s_,
            &format!("/policy/accesspolicies/{id}/accessrules"),
        )
        .await?;
        out.rules = ApiOutcome {
            status: "ok".into(),
            rows: policy_rows(&rules, default_action.as_deref()),
            raw,
            duration_ms: started.elapsed().as_millis() as u64,
            error: None,
        };
    } else {
        out.rules = ApiOutcome {
            status: "unsupported".into(),
            error: Some("no access policy is assigned to this device in the FMC".into()),
            ..Default::default()
        };
    }
    let (mut ifaces, raw) = items(
        client,
        s_,
        &format!("/devices/devicerecords/{device_id}/physicalinterfaces"),
    )
    .await?;
    // Subinterfaces and the zone list add to what the physical interfaces
    // say; where either cannot be read, the zones are made without it.
    let (subs, raw_subs) = items(
        client,
        s_,
        &format!("/devices/devicerecords/{device_id}/subinterfaces"),
    )
    .await
    .unwrap_or_default();
    ifaces.extend(subs);
    let (zones, raw_zones) = items(client, s_, "/object/securityzones")
        .await
        .unwrap_or_default();
    name_zones(&mut ifaces, &zones);
    out.zones = ApiOutcome {
        status: "ok".into(),
        rows: zone_rows(&ifaces),
        raw: [raw, raw_subs, raw_zones].concat(),
        duration_ms: started.elapsed().as_millis() as u64,
        error: None,
    };
    let (addresses, r1) = items(client, s_, "/object/networkaddresses").await?;
    let (groups, r2) = items(client, s_, "/object/networkgroups").await?;
    let (ports, r3) = items(client, s_, "/object/protocolportobjects").await?;
    let (port_groups, r4) = items(client, s_, "/object/portobjectgroups").await?;
    out.objects = ApiOutcome {
        status: "ok".into(),
        rows: object_rows(&addresses, &groups, &ports, &port_groups),
        raw: [r1, r2, r3, r4].concat(),
        duration_ms: started.elapsed().as_millis() as u64,
        error: None,
    };
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Shapes from Cisco's FMC REST API documentation, not a capture.
    fn rule(name: &str, index: u64, action: &str) -> Value {
        json!({
            "name": name, "action": action, "enabled": true, "metadata": {"ruleIndex": index},
            "sourceZones": {"objects": [{"name": "OUTSIDE", "type": "SecurityZone"}]},
            "destinationZones": {"objects": [{"name": "INSIDE", "type": "SecurityZone"}]},
            "destinationNetworks": {"objects": [{"name": "WEB-SERVERS", "type": "NetworkGroup"}], "literals": [{"type": "Host", "value": "10.9.9.21"}]},
            "destinationPorts": {"objects": [{"name": "HTTPS", "type": "ProtocolPortObject"}], "literals": [{"type": "PortLiteral", "port": "8443", "protocol": "6"}]},
        })
    }

    #[test]
    fn rules_become_policy_rows_in_order_with_the_default_action_last() {
        let rows = policy_rows(
            &[
                rule("web-in", 1, "ALLOW"),
                rule("watch", 2, "MONITOR"),
                rule("drop-rest", 3, "BLOCK"),
            ],
            Some("BLOCK"),
        );
        assert_eq!(rows.len(), 3, "a monitor rule decides nothing");
        assert_eq!(rows[0]["src_zones"], "OUTSIDE");
        assert_eq!(rows[0]["destination"], "WEB-SERVERS, 10.9.9.21");
        assert_eq!(rows[0]["service"], "HTTPS, tcp/8443");
        assert_eq!(rows[0]["action"], "allow");
        assert_eq!(rows[1]["action"], "deny");
        assert_eq!(
            (
                rows[2]["name"].as_str(),
                rows[2]["seq"].as_str(),
                rows[2]["action"].as_str()
            ),
            (Some("default action"), Some("4"), Some("deny"))
        );
    }

    /// A rule's source ports are kept beside its destination ports.
    #[test]
    fn a_rule_s_source_ports_are_kept() {
        let mut r = rule("syslog-in", 1, "ALLOW");
        r["sourcePorts"] = json!({"objects": [{"name": "SYSLOG-SRC", "type": "ProtocolPortObject"}], "literals": [{"type": "PortLiteral", "port": "514", "protocol": "17"}]});
        let rows = policy_rows(&[r, rule("web-in", 2, "ALLOW")], None);
        assert_eq!(rows[0]["source_ports"], "SYSLOG-SRC, udp/514");
        assert!(rows[1].get("source_ports").is_none(), "{:?}", rows[1]);
    }

    #[test]
    fn interfaces_zones_and_objects() {
        let z = zone_rows(&[
            json!({"name": "GigabitEthernet0/0", "ifname": "outside", "securityZone": {"name": "OUTSIDE"}}),
            json!({"name": "GigabitEthernet0/2", "ifname": "spare"}),
        ]);
        assert_eq!(
            z,
            vec![json!({"name": "OUTSIDE", "interfaces": "GigabitEthernet0/0, outside"})]
        );
        let o = object_rows(
            &[json!({"name": "WEB-01", "value": "10.9.9.20", "type": "Host"})],
            &[
                json!({"name": "WEB-SERVERS", "objects": [{"name": "WEB-01"}], "literals": [{"type": "Network", "value": "10.9.10.0/24"}]}),
            ],
            &[
                json!({"name": "HTTPS", "protocol": "TCP", "port": "443"}),
                json!({"name": "HIGH", "protocol": "UDP", "port": "5000-5010"}),
            ],
            &[],
        );
        assert_eq!(
            o[0],
            json!({"name": "WEB-01", "kind": "address", "host": "10.9.9.20"})
        );
        assert_eq!(
            o[1],
            json!({"name": "WEB-SERVERS", "kind": "address-group", "member": "WEB-01"})
        );
        assert_eq!(
            o[2],
            json!({"name": "WEB-SERVERS", "kind": "address-group", "host": "10.9.10.0/24"})
        );
        assert_eq!(
            o[3],
            json!({"name": "HTTPS", "kind": "service", "protocol": "tcp", "port_op": "eq", "port_start": "443"})
        );
        assert_eq!(o[4]["port_op"], "range");
    }

    /// Stored the way a collection stores them, each object says what it
    /// is and a port object keeps its operator: the path model reads a
    /// port object as a service only by these.
    #[test]
    fn objects_are_stored_with_their_kind_and_a_port_s_operator() {
        let o = object_rows(
            &[json!({"name": "WEB-01", "value": "10.9.9.20", "type": "Host"})],
            &[json!({"name": "WEB-SERVERS", "objects": [{"name": "WEB-01"}]})],
            &[
                json!({"name": "TLS-443", "protocol": "TCP", "port": "443"}),
                json!({"name": "HIGH", "protocol": "UDP", "port": "5000-5010"}),
            ],
            &[json!({"name": "WEB-PORTS", "objects": [{"name": "TLS-443"}]})],
        );
        let stored = crate::tables::normalise_all(&["fw_object".to_string()], &o);
        let col = |name: &str, c: &str| {
            stored
                .iter()
                .find(|n| n.columns.get("name").map(String::as_str) == Some(name))
                .and_then(|n| n.columns.get(c))
                .cloned()
        };
        assert_eq!(col("WEB-01", "kind").as_deref(), Some("address"));
        assert_eq!(col("WEB-SERVERS", "kind").as_deref(), Some("address-group"));
        assert_eq!(col("TLS-443", "kind").as_deref(), Some("service"));
        assert_eq!(col("WEB-PORTS", "kind").as_deref(), Some("service-group"));
        assert_eq!(
            (
                col("TLS-443", "port_op").as_deref(),
                col("TLS-443", "port_start").as_deref()
            ),
            (Some("eq"), Some("443"))
        );
        assert_eq!(
            (
                col("HIGH", "port_op").as_deref(),
                col("HIGH", "port_start").as_deref(),
                col("HIGH", "port_end").as_deref()
            ),
            (Some("range"), Some("5000"), Some("5010"))
        );
        assert!(
            stored.iter().all(|n| !n.extra.contains_key("port_op")),
            "{stored:?}"
        );
    }
}
