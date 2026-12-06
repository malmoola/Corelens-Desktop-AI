//! RADIUS and TACACS+ servers, and the groups that use them, read from
//! the configuration as NX-OS, EOS and IOS write it; and on NX-OS, each
//! server's state from its statistics.
//!
//! **Built from vendor documentation, not from captured devices**: the
//! `radius-server host`, `tacacs-server host`, `radius server` / `tacacs
//! server` and `aaa group server` syntax of the NX-OS security configuration
//! guide, the EOS manual and the IOS-XE AAA guides, and the `show
//! radius-server statistics` / `show tacacs-server statistics` output of the
//! Nexus 9000 NX-API CLI reference. No device met yet. A configuration says
//! nothing of whether a server answers, so no configuration row has a
//! state; IOS's `show aaa servers` and NX-OS's per-server statistics are
//! where one comes from.

use serde_json::{json, Map, Value};

#[derive(Default)]
struct Server {
    proto: &'static str,
    address: Option<String>,
    name: Option<String>,
    auth_port: Option<String>,
    acct_port: Option<String>,
    vrf: Option<String>,
    timeout: Option<String>,
    groups: Vec<String>,
}

fn proto_of(word: &str) -> Option<&'static str> {
    match word {
        "radius" | "radius-server" => Some("radius"),
        "tacacs+" | "tacacs" | "tacacs-server" => Some("tacacs+"),
        _ => None,
    }
}

/// The value after `key` among a line's words.
fn after<'a>(w: &[&'a str], key: &str) -> Option<&'a str> {
    w.iter()
        .position(|x| *x == key)
        .and_then(|i| w.get(i + 1).copied())
}

/// The server of this protocol at this address in this VRF, made if it is
/// new. One address can be a server in two VRFs (EOS configures each
/// apart), so a line that names its VRF is that VRF's server, and a line
/// that names none is the server named without one (on NX-OS, whose group
/// gives its servers' VRF in `use-vrf`, every line is such a line).
fn server<'a>(
    servers: &'a mut Vec<Server>,
    proto: &'static str,
    address: &str,
    vrf: Option<&str>,
) -> &'a mut Server {
    let at = match servers.iter().position(|s| {
        s.proto == proto && s.address.as_deref() == Some(address) && s.vrf.as_deref() == vrf
    }) {
        Some(i) => i,
        None => {
            servers.push(Server {
                proto,
                address: Some(address.to_string()),
                vrf: vrf.map(str::to_string),
                ..Default::default()
            });
            servers.len() - 1
        }
    };
    &mut servers[at]
}

/// A host line's options: the ports, VRF and timeout. A key is never read.
fn options(s: &mut Server, w: &[&str]) {
    for (k, slot) in [
        ("auth-port", &mut s.auth_port),
        ("acct-port", &mut s.acct_port),
        ("vrf", &mut s.vrf),
        ("timeout", &mut s.timeout),
    ] {
        if let Some(v) = after(w, k) {
            *slot = Some(v.to_string());
        }
    }
    // TACACS+ has one port, the one it is asked on.
    if let Some(p) = after(w, "port") {
        s.auth_port = Some(p.to_string());
    }
}

enum Context {
    None,
    /// `aaa group server <proto> <name>`, with the VRF its servers are reached in.
    Group(&'static str, String),
    /// IOS's `radius server <name>` / `tacacs server <name>` block.
    Named(&'static str, String),
}

/// Every RADIUS and TACACS+ server the configuration names, a row each:
/// its protocol, address, name (IOS's named servers), ports, VRF and the
/// groups it belongs to. Read from `radius-server host <a> [auth-port n]
/// [acct-port n] [vrf v] …` and `tacacs-server host <a> [port n] [vrf v]
/// …`; from IOS's `radius server <name>` and `tacacs server <name>` blocks
/// with their `address ipv4 <a>`; and from `aaa group server radius|tacacs+
/// <group>` with its `server <a> [vrf v]`, `server name <name>`,
/// `server-private <a> …`, `use-vrf <v>` or `ip vrf forwarding <v>`. A
/// shared secret is never read.
pub fn config_aaa_servers(raw: &str) -> Vec<Value> {
    let mut servers: Vec<Server> = Vec::new();
    // Group members named before the server they name is defined.
    let mut by_name: Vec<(&'static str, String, String)> = Vec::new();
    let mut group_vrf: Vec<(&'static str, String, String)> = Vec::new();
    let mut ctx = Context::None;
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('!') {
            continue;
        }
        let w: Vec<&str> = t.split_whitespace().collect();
        if !line.starts_with(char::is_whitespace) {
            ctx = Context::None;
            match w.as_slice() {
                [kind @ ("radius-server" | "tacacs-server"), "host", addr, rest @ ..] => {
                    let s = server(
                        &mut servers,
                        proto_of(kind).unwrap_or("radius"),
                        addr,
                        after(rest, "vrf"),
                    );
                    options(s, rest);
                }
                ["aaa", "group", "server", kind, name, ..] => {
                    if let Some(p) = proto_of(kind) {
                        ctx = Context::Group(p, name.to_string());
                    }
                }
                [kind @ ("radius" | "tacacs"), "server", name, ..] => {
                    let p = proto_of(kind).unwrap_or("radius");
                    if !servers
                        .iter()
                        .any(|s| s.proto == p && s.name.as_deref() == Some(*name))
                    {
                        servers.push(Server {
                            proto: p,
                            name: Some(name.to_string()),
                            ..Default::default()
                        });
                    }
                    ctx = Context::Named(p, name.to_string());
                }
                _ => {}
            }
            continue;
        }
        match &ctx {
            Context::None => {}
            Context::Group(p, group) => match (*p, w.as_slice()) {
                (p, ["server", "name", name, ..]) => {
                    by_name.push((p, name.to_string(), group.clone()))
                }
                (p, ["server" | "server-private", addr, rest @ ..]) => {
                    let s = server(&mut servers, p, addr, after(rest, "vrf"));
                    if !s.groups.contains(group) {
                        s.groups.push(group.clone());
                    }
                    options(s, rest);
                }
                (p, ["use-vrf", v, ..] | ["vrf", v, ..] | ["ip", "vrf", "forwarding", v, ..]) => {
                    group_vrf.push((p, group.clone(), v.to_string()))
                }
                _ => {}
            },
            Context::Named(p, name) => {
                let Some(s) = servers
                    .iter_mut()
                    .find(|s| s.proto == *p && s.name.as_deref() == Some(name.as_str()))
                else {
                    continue;
                };
                match w.as_slice() {
                    ["address", "ipv4" | "ipv6", addr, rest @ ..] => {
                        s.address = Some(addr.to_string());
                        options(s, rest);
                    }
                    ["port", port, ..] => s.auth_port = Some(port.to_string()),
                    ["timeout", n, ..] => s.timeout = Some(n.to_string()),
                    _ => {}
                }
            }
        }
    }
    for (p, name, group) in by_name {
        if let Some(s) = servers
            .iter_mut()
            .find(|s| s.proto == p && s.name.as_deref() == Some(name.as_str()))
        {
            if !s.groups.contains(&group) {
                s.groups.push(group);
            }
        }
    }
    // A group's VRF is the one its servers are reached in, unless a server names its own.
    for (p, group, vrf) in group_vrf {
        for s in servers
            .iter_mut()
            .filter(|s| s.proto == p && s.groups.contains(&group) && s.vrf.is_none())
        {
            s.vrf = Some(vrf.clone());
        }
    }
    servers
        .into_iter()
        .filter(|s| s.address.is_some())
        .map(|s| {
            let mut row = Map::new();
            row.insert("proto".into(), json!(s.proto));
            for (k, v) in [
                ("address", s.address),
                ("name", s.name),
                ("auth_port", s.auth_port),
                ("acct_port", s.acct_port),
                ("vrf", s.vrf),
                ("timeout", s.timeout),
            ] {
                if let Some(v) = v {
                    row.insert(k.into(), json!(v));
                }
            }
            if !s.groups.is_empty() {
                row.insert("group".into(), json!(s.groups.join(", ")));
            }
            Value::Object(row)
        })
        .collect()
}

/// NX-OS `show radius-server statistics <server>` and `show tacacs-server
/// statistics <server>`: one row, the server's state as the switch words
/// it after `Server is` (`not monitored` where no test user and dead time
/// are configured, otherwise whether the switch holds the server alive or
/// dead), and its requests, timeouts and failed transactions for
/// authentication, authorization and accounting. The reply names neither
/// the server nor its protocol: the step that asked fills them in from the
/// server it asked about. Layout from the NX-API CLI reference's example
/// and its `server_state` field; the words of a monitored server's state
/// are not in it, so they are kept as the switch prints them.
pub fn nxos_server_statistics(raw: &str) -> Vec<Value> {
    let mut row = Map::new();
    let mut section: Option<&str> = None;
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim();
        if let Some(state) = t.strip_prefix("Server is ") {
            row.insert(
                "state".into(),
                json!(state.trim().trim_end_matches('.').to_ascii_lowercase()),
            );
            continue;
        }
        let lower = t.to_ascii_lowercase();
        if lower.ends_with("statistics") && !t.contains(':') {
            section = if lower.starts_with("authentication") {
                Some("auth")
            } else if lower.starts_with("authorization") {
                Some("author")
            } else if lower.starts_with("accounting") {
                Some("acct")
            } else {
                None
            };
            continue;
        }
        let (Some(prefix), Some((key, value))) = (section, t.split_once(':')) else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() || !value.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let key = key.trim().to_ascii_lowercase();
        let col = match key.as_str() {
            "requests sent" => "requests",
            "requests timed out" => "timeouts",
            "failed transactions" => "failures",
            // The reference prints `sucessfull` where a release misspells it.
            k if k.starts_with("suc") && k.ends_with("transactions") => "successes",
            _ => continue,
        };
        row.insert(format!("{prefix}_{col}"), json!(value));
    }
    if row.is_empty() {
        return Vec::new();
    }
    vec![Value::Object(row)]
}

#[cfg(test)]
mod tests {
    //! Each fixture is reconstructed from the vendor's configuration
    //! guide with invented names, addresses and keys; none was captured.
    use super::*;
    use crate::tables::normalise_all;

    fn servers(raw: &str) -> Vec<[String; 6]> {
        normalise_all(&["aaa_server".to_string()], &config_aaa_servers(raw))
            .iter()
            .map(|n| {
                [
                    "proto",
                    "address",
                    "name",
                    "auth_port",
                    "acct_port",
                    "state",
                ]
                .map(|c| n.columns.get(c).cloned().unwrap_or_default())
            })
            .collect()
    }

    /// NX-OS, from the security configuration guide: a RADIUS host with
    /// its ports and a TACACS+ host, each in a group reached through the
    /// management VRF. The key is not among the facts.
    #[test]
    fn nx_os_servers_carry_their_ports_group_and_vrf() {
        let raw = r#"radius-server host 10.255.32.245 key 7 "FAKEKEYNOTREAL" auth-port 1812 acct-port 1813 authentication accounting
tacacs-server host 10.255.32.246 key 7 "FAKEKEYNOTREAL" port 49
aaa group server radius RADIUS-MGMT
    server 10.255.32.245
    use-vrf management
aaa group server tacacs+ TACACS-MGMT
    server 10.255.32.246
    use-vrf management
"#;
        let rows = config_aaa_servers(raw);
        assert_eq!(
            servers(raw),
            vec![
                ["radius", "10.255.32.245", "", "1812", "1813", ""].map(String::from),
                ["tacacs+", "10.255.32.246", "", "49", "", ""].map(String::from)
            ]
        );
        assert_eq!(
            (rows[0]["group"].as_str(), rows[0]["vrf"].as_str()),
            (Some("RADIUS-MGMT"), Some("management"))
        );
        assert_eq!(rows[1]["group"], "TACACS-MGMT");
        assert!(
            !serde_json::to_string(&rows).unwrap().contains("FAKEKEY"),
            "no key is read: {rows:?}"
        );
    }

    /// EOS, from its manual: hosts in a VRF, one server in two groups.
    #[test]
    fn eos_servers_and_their_groups() {
        let raw = "tacacs-server host 10.255.40.21 vrf MGMT key 7 FAKEKEYNOTREAL
radius-server host 10.255.40.11 vrf MGMT auth-port 1812 acct-port 1813 key 7 FAKEKEYNOTREAL
aaa group server tacacs+ TAC-ADMIN
   server 10.255.40.21 vrf MGMT
aaa group server tacacs+ TAC-OPS
   server 10.255.40.21 vrf MGMT
aaa group server radius RAD-DOT1X
   server 10.255.40.11 vrf MGMT
";
        let rows = config_aaa_servers(raw);
        assert_eq!(rows.len(), 2, "{rows:#?}");
        assert_eq!(
            (
                rows[0]["proto"].as_str(),
                rows[0]["group"].as_str(),
                rows[0]["vrf"].as_str()
            ),
            (Some("tacacs+"), Some("TAC-ADMIN, TAC-OPS"), Some("MGMT"))
        );
        assert_eq!(
            (rows[1]["auth_port"].as_str(), rows[1]["group"].as_str()),
            (Some("1812"), Some("RAD-DOT1X"))
        );
    }

    /// EOS, from its manual: one address configured as a server in two
    /// VRFs is two servers, each in its own groups; a group member names
    /// the server in its VRF.
    #[test]
    fn one_address_in_two_vrfs_is_two_servers() {
        let raw = "radius-server host 10.255.40.11 vrf MGMT auth-port 1812 key 7 FAKEKEYNOTREAL
radius-server host 10.255.40.11 auth-port 1645 key 7 FAKEKEYNOTREAL
aaa group server radius RAD-MGMT
   server 10.255.40.11 vrf MGMT
aaa group server radius RAD-DEFAULT
   server 10.255.40.11
";
        let rows = config_aaa_servers(raw);
        let got: Vec<[Option<&str>; 4]> = rows
            .iter()
            .map(|r| ["address", "vrf", "auth_port", "group"].map(|k| r[k].as_str()))
            .collect();
        assert_eq!(
            got,
            vec![
                [
                    Some("10.255.40.11"),
                    Some("MGMT"),
                    Some("1812"),
                    Some("RAD-MGMT")
                ],
                [
                    Some("10.255.40.11"),
                    None,
                    Some("1645"),
                    Some("RAD-DEFAULT")
                ]
            ]
        );
    }

    /// NX-OS names no VRF on a host line or a group's member line: the
    /// group's `use-vrf` is the VRF its servers are reached in.
    #[test]
    fn a_member_line_without_a_vrf_names_the_server_with_none() {
        let raw = "radius-server host 10.255.32.245 key 7 \"FAKEKEYNOTREAL\"
aaa group server radius RADIUS-MGMT
    server 10.255.32.245
    use-vrf management
";
        let rows = config_aaa_servers(raw);
        assert_eq!(rows.len(), 1, "{rows:#?}");
        assert_eq!(
            (rows[0]["group"].as_str(), rows[0]["vrf"].as_str()),
            (Some("RADIUS-MGMT"), Some("management"))
        );
    }

    /// NX-OS, reconstructed from the NX-API CLI reference's example of
    /// `show radius-server statistics <server>` (its misspelling kept), not
    /// captured: a server the switch does not monitor, which timed out on
    /// every request it was sent.
    #[test]
    fn nx_os_statistics_give_a_server_s_state_and_its_timeouts() {
        let raw = "Server is not monitored

Authentication Statistics
        failed transactions: 0
        sucessfull transactions: 3
        requests sent: 3
        requests timed out: 3
        responses with no matching requests: 0
        responses not processed: 0
        responses containing errors: 0

Accounting Statistics
        failed transactions: 0
        successful transactions: 0
        requests sent: 0
        requests timed out: 0
        responses with no matching requests: 0
        responses not processed: 0
        responses containing errors: 0
";
        let rows = nxos_server_statistics(raw);
        assert_eq!(rows.len(), 1, "{rows:#?}");
        let r = &rows[0];
        assert_eq!(
            [
                "state",
                "auth_requests",
                "auth_timeouts",
                "auth_successes",
                "auth_failures",
                "acct_requests"
            ]
            .map(|k| r[k].as_str()),
            [
                Some("not monitored"),
                Some("3"),
                Some("3"),
                Some("3"),
                Some("0"),
                Some("0")
            ]
        );
        // A monitored server's state is kept as the switch words it.
        assert_eq!(
            nxos_server_statistics("Server is dead\n")[0]["state"],
            "dead"
        );
        assert!(nxos_server_statistics("% Invalid ip address\n").is_empty());
    }

    /// IOS-XE's named servers, from its AAA guide: the group names a
    /// server defined after it, which is found by its name.
    #[test]
    fn an_ios_named_server_joins_the_group_that_names_it() {
        let raw = "aaa group server radius ISE
 server name ISE-1
 ip vrf forwarding Mgmt-vrf
radius server ISE-1
 address ipv4 10.100.0.11 auth-port 1812 acct-port 1813
 key 7 FAKEKEYNOTREAL
tacacs server TAC-1
 address ipv4 10.100.0.21
 port 49
";
        let rows = config_aaa_servers(raw);
        assert_eq!(
            servers(raw),
            vec![
                ["radius", "10.100.0.11", "ISE-1", "1812", "1813", ""].map(String::from),
                ["tacacs+", "10.100.0.21", "TAC-1", "49", "", ""].map(String::from)
            ]
        );
        assert_eq!(
            (rows[0]["group"].as_str(), rows[0]["vrf"].as_str()),
            (Some("ISE"), Some("Mgmt-vrf"))
        );
        assert!(config_aaa_servers("").is_empty());
    }
}
