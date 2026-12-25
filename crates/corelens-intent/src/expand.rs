//! An endpoint of a path assertion as the addresses traced for it.
//!
//! A device is traced as itself and an address as itself. A VLAN stands
//! for its subnet: the address of each SVI the run holds for it, and up to
//! [`HOSTS_PER_PREFIX`] hosts the run's ARP tables place in that subnet. A
//! prefix stands for the interface addresses in it and up to as many hosts.
//! Every representative used is listed with the row it was read from, and
//! a verdict over them says it passed for them, never for the whole subnet.

use std::collections::BTreeSet;
use std::net::Ipv4Addr;

use corelens_diagnose::analyses::canon_port;
use corelens_topology::Row;
use serde::{Deserialize, Serialize};

use crate::eval::Over;
use crate::model::Cite;

/// How many hosts at most stand for one prefix or VLAN.
pub const HOSTS_PER_PREFIX: usize = 3;

/// One end of a path assertion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Endpoint {
    /// A collected device, by name.
    Device(String),
    Address(String),
    /// An IPv4 prefix, `10.50.10.0/24`.
    Prefix(String),
    Vlan(u16),
}

impl Endpoint {
    pub fn words(&self) -> String {
        match self {
            Endpoint::Device(d) => d.clone(),
            Endpoint::Address(a) => a.clone(),
            Endpoint::Prefix(p) => p.clone(),
            Endpoint::Vlan(v) => format!("VLAN {v}"),
        }
    }
}

/// What a representative is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stands {
    /// The device named.
    Device,
    /// The address named.
    Address,
    /// A VLAN's SVI address.
    Svi,
    /// An interface address in the prefix.
    Interface,
    /// A host an ARP table places in the subnet.
    Host,
}

/// One address (or device) traced for an endpoint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Representative {
    /// What is traced: an address, or a device's name.
    pub target: String,
    /// The endpoint it stands for, in words.
    pub stands_for: String,
    pub what: Stands,
    /// The device whose row placed it, and the interface.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interface: Option<String>,
    /// The row it was read from.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cites: Vec<Cite>,
}

impl Representative {
    /// The target with where it came from: `10.50.10.1 (CORE-SW Vlan10)`.
    pub fn label(&self) -> String {
        match (&self.device, &self.interface, self.what) {
            (Some(d), Some(i), Stands::Host) => format!("{} (ARP on {d} {i})", self.target),
            (Some(d), Some(i), _) => format!("{} ({d} {i})", self.target),
            _ => self.target.clone(),
        }
    }
}

/// An IPv4 address with its prefix length.
fn parse_prefix(s: &str) -> Option<(Ipv4Addr, u8)> {
    let (a, l) = s.trim().split_once('/')?;
    let len: u8 = l.trim().parse().ok().filter(|l| *l <= 32)?;
    Some((a.trim().parse().ok()?, len))
}

fn mask(len: u8) -> u32 {
    if len == 0 {
        0
    } else {
        u32::MAX << (32 - u32::from(len))
    }
}

fn within(ip: Ipv4Addr, net: Ipv4Addr, len: u8) -> bool {
    u32::from(ip) & mask(len) == u32::from(net) & mask(len)
}

fn addr(r: &Row, col: &str) -> Option<Ipv4Addr> {
    r.get(col)
        .and_then(|v| v.split('/').next())
        .and_then(|v| v.trim().parse().ok())
}

/// A prefix length written as `24` or as a dotted mask.
fn length(v: &str) -> Option<u8> {
    let v = v.trim().trim_start_matches('/');
    if let Ok(n) = v.parse::<u8>() {
        return (n <= 32).then_some(n);
    }
    let m: Ipv4Addr = v.parse().ok()?;
    let bits = u32::from(m);
    (bits.leading_ones() + bits.trailing_zeros() == 32).then_some(bits.leading_ones() as u8)
}

impl Over<'_> {
    /// Every address a device of the run holds itself.
    fn own_addresses(&self) -> BTreeSet<Ipv4Addr> {
        self.run
            .devices
            .iter()
            .flat_map(|d| d.rows("ip_address").iter().filter_map(|r| addr(r, "ip")))
            .collect()
    }

    /// The subnet an interface address is in: its own row's length, or the
    /// connected route the device holds over that interface.
    fn subnet_of(
        &self,
        i: usize,
        interface: &str,
        ip: Ipv4Addr,
    ) -> Option<(Ipv4Addr, u8, Vec<Cite>)> {
        let d = &self.run.devices[i];
        let port = canon_port(interface);
        for r in d.rows("ip_address").iter().filter(|r| {
            r.get("interface").is_some_and(|x| canon_port(x) == port) && addr(r, "ip") == Some(ip)
        }) {
            let len = r.get("prefixlen").and_then(length).or_else(|| {
                r.get("ip")
                    .and_then(|v| v.split_once('/'))
                    .and_then(|(_, l)| length(l))
            });
            if let Some(len) = len {
                return Some((
                    ip,
                    len,
                    vec![self.run.cite(d, &self.names[i], "ip_address", r)],
                ));
            }
        }
        for table in ["route", "fib"] {
            for r in d
                .rows(table)
                .iter()
                .filter(|r| r.get("interface").is_some_and(|x| canon_port(x) == port))
            {
                let Some(net) = addr(r, "prefix") else {
                    continue;
                };
                let len = r.get("mask").and_then(length).or_else(|| {
                    r.get("prefix")
                        .and_then(|v| v.split_once('/'))
                        .and_then(|(_, l)| length(l))
                });
                if let Some(len) = len.filter(|l| *l < 32) {
                    if within(ip, net, len) {
                        return Some((ip, len, vec![self.run.cite(d, &self.names[i], table, r)]));
                    }
                }
            }
        }
        None
    }

    /// Up to [`HOSTS_PER_PREFIX`] hosts the run's ARP tables place in a
    /// subnet, lowest address first, none of them a device's own.
    fn hosts_in(&self, net: Ipv4Addr, len: u8, stands_for: &str) -> Vec<Representative> {
        let own = self.own_addresses();
        let mut found: Vec<(Ipv4Addr, Representative)> = Vec::new();
        for (i, d) in self.run.devices.iter().enumerate() {
            for r in d.rows("arp") {
                let Some(ip) = addr(r, "ip") else { continue };
                let mac = r.get("mac").unwrap_or("").to_ascii_lowercase();
                if !within(ip, net, len)
                    || own.contains(&ip)
                    || mac.is_empty()
                    || mac.contains("incomplete")
                    || found.iter().any(|(a, _)| *a == ip)
                {
                    continue;
                }
                let rep = Representative {
                    target: ip.to_string(),
                    stands_for: stands_for.to_string(),
                    what: Stands::Host,
                    device: Some(self.names[i].clone()),
                    interface: r.get("interface").map(str::to_string),
                    cites: vec![self.run.cite(d, &self.names[i], "arp", r)],
                };
                found.push((ip, rep));
            }
        }
        found.sort_by_key(|(ip, _)| *ip);
        found
            .into_iter()
            .take(HOSTS_PER_PREFIX)
            .map(|(_, r)| r)
            .collect()
    }

    /// The addresses (or device) traced for `e`; why nothing can stand for
    /// it otherwise.
    pub fn expand(&self, e: &Endpoint) -> Result<Vec<Representative>, String> {
        let words = e.words();
        match e {
            Endpoint::Device(name) => match self.device(name) {
                Some(i) => Ok(vec![Representative {
                    target: self.names[i].clone(),
                    stands_for: words,
                    what: Stands::Device,
                    device: None,
                    interface: None,
                    cites: Vec::new(),
                }]),
                None => Err(format!(
                    "The {} has no device called {name}. Its devices: {}.",
                    self.run.named(),
                    self.names.join(", ")
                )),
            },
            Endpoint::Address(a) => match a.trim().parse::<std::net::IpAddr>() {
                Ok(ip) => Ok(vec![Representative {
                    target: ip.to_string(),
                    stands_for: words,
                    what: Stands::Address,
                    device: None,
                    interface: None,
                    cites: Vec::new(),
                }]),
                Err(_) => Err(format!("{a} is not an address.")),
            },
            Endpoint::Prefix(p) => {
                let (net, len) = parse_prefix(p)
                    .ok_or_else(|| format!("{p} is not an IPv4 prefix such as 10.50.10.0/24."))?;
                let mut out: Vec<Representative> = Vec::new();
                let mut ifaces: Vec<(Ipv4Addr, Representative)> = Vec::new();
                for (i, d) in self.run.devices.iter().enumerate() {
                    for r in d.rows("ip_address") {
                        let Some(ip) = addr(r, "ip").filter(|ip| within(*ip, net, len)) else {
                            continue;
                        };
                        if ifaces.iter().any(|(a, _)| *a == ip) {
                            continue;
                        }
                        let rep = Representative {
                            target: ip.to_string(),
                            stands_for: words.clone(),
                            what: Stands::Interface,
                            device: Some(self.names[i].clone()),
                            interface: r.get("interface").map(str::to_string),
                            cites: vec![self.run.cite(d, &self.names[i], "ip_address", r)],
                        };
                        ifaces.push((ip, rep));
                    }
                }
                ifaces.sort_by_key(|(ip, _)| *ip);
                out.extend(ifaces.into_iter().take(HOSTS_PER_PREFIX).map(|(_, r)| r));
                out.extend(self.hosts_in(net, len, &words));
                if out.is_empty() {
                    return Err(format!("Nothing in the {} stands for {p}: no interface address and no ARP entry is in it.", self.run.named()));
                }
                Ok(out)
            }
            Endpoint::Vlan(v) => {
                let svi = canon_port(&format!("Vlan{v}"));
                let mut out: Vec<Representative> = Vec::new();
                let mut subnets: Vec<(Ipv4Addr, u8)> = Vec::new();
                for (i, d) in self.run.devices.iter().enumerate() {
                    for r in d
                        .rows("ip_address")
                        .iter()
                        .filter(|r| r.get("interface").is_some_and(|x| canon_port(x) == svi))
                    {
                        let Some(ip) = addr(r, "ip") else { continue };
                        if out.iter().any(|o| o.target == ip.to_string()) {
                            continue;
                        }
                        let interface = r.get("interface").unwrap_or_default().to_string();
                        let mut cites = vec![self.run.cite(d, &self.names[i], "ip_address", r)];
                        if let Some((ip, len, more)) = self.subnet_of(i, &interface, ip) {
                            cites.extend(
                                more.into_iter()
                                    .filter(|c| !cites.contains(c))
                                    .collect::<Vec<_>>(),
                            );
                            if !subnets
                                .iter()
                                .any(|(n, l)| *l == len && within(ip, *n, len))
                            {
                                subnets.push((ip, len));
                            }
                        }
                        out.push(Representative {
                            target: ip.to_string(),
                            stands_for: words.clone(),
                            what: Stands::Svi,
                            device: Some(self.names[i].clone()),
                            interface: Some(interface),
                            cites,
                        });
                    }
                }
                if out.is_empty() {
                    return Err(format!(
                        "VLAN {v} has no SVI with an address in the {}, so nothing stands for it.",
                        self.run.named()
                    ));
                }
                let mut hosts: Vec<Representative> = Vec::new();
                for (net, len) in subnets {
                    for h in self.hosts_in(net, len, &words) {
                        if hosts.len() < HOSTS_PER_PREFIX
                            && !hosts.iter().any(|x| x.target == h.target)
                        {
                            hosts.push(h);
                        }
                    }
                }
                out.extend(hosts);
                Ok(out)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mask_is_read_as_a_length() {
        assert_eq!(length("24"), Some(24));
        assert_eq!(length("/30"), Some(30));
        assert_eq!(length("255.255.255.0"), Some(24));
        assert_eq!(length("255.0.255.0"), None);
        assert!(within(
            "10.50.10.21".parse().unwrap(),
            "10.50.10.0".parse().unwrap(),
            24
        ));
        assert!(!within(
            "10.50.20.21".parse().unwrap(),
            "10.50.10.0".parse().unwrap(),
            24
        ));
        assert!(within(
            "192.0.2.1".parse().unwrap(),
            "0.0.0.0".parse().unwrap(),
            0
        ));
    }

    #[test]
    fn an_endpoint_is_written_as_one_key() {
        assert_eq!(
            serde_json::to_value(Endpoint::Vlan(10)).unwrap(),
            serde_json::json!({"vlan": 10})
        );
        assert_eq!(
            serde_json::from_value::<Endpoint>(serde_json::json!({"address": "172.20.50.10"}))
                .unwrap(),
            Endpoint::Address("172.20.50.10".into())
        );
    }
}
