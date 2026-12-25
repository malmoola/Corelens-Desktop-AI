//! Addresses that are in use and that no one device owns: a first-hop
//! redundancy group's, an anycast gateway's, a firewall's virtual IP, a
//! translated address. A register that does not know them offers a
//! network's own gateway as its first free address.

use std::collections::BTreeSet;
use std::net::IpAddr;

/// One such address, as one device's tables have it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VirtualAddress {
    pub address: String,
    /// The last address, where it is a span: a translation pool.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// `hsrp`, `vrrp`, `glbp`, `magp`; `gateway` where the protocol was not
    /// said; `anycast-gateway`, `anycast`, `vip` or `nat`.
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interface: Option<String>,
    /// What the device calls it: a virtual IP's, a pool's or a rule's name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Whether the device answers for it. One only heard, by the virtual
    /// router's MAC in the device's ARP table, is some other device's or its
    /// own: the table does not say.
    pub own: bool,
}

/// The virtual routers an ARP table names: each address whose MAC is of a
/// block reserved for a redundancy protocol, with the interface it is on
/// where the table was read with one.
pub fn heard<'a>(
    arp: impl IntoIterator<Item = (&'a str, IpAddr, Option<String>)>,
) -> Vec<VirtualAddress> {
    let found: BTreeSet<VirtualAddress> = arp
        .into_iter()
        .filter(|(_, ip, _)| !ip.is_unspecified())
        .filter_map(|(mac, ip, interface)| {
            let v = crate::oui::virtual_router(mac)?;
            Some(VirtualAddress {
                address: ip.to_string(),
                to: None,
                kind: v.protocol.to_ascii_lowercase(),
                group: Some(v.group.to_string()),
                interface,
                name: None,
                own: false,
            })
        })
        .collect();
    found.into_iter().collect()
}
