//! P2's topology builder.
//!
//! The discovery tables of one collection run in; one graph out. Devices are
//! one node per box, joined by serial, base MAC, owned address and interface
//! MAC unless a serial, a kind of box or a site says otherwise, never by a
//! virtual or anycast MAC; stacks, HA clusters and vPC/MLAG pairs are three
//! kinds of group (`identity`). Every CDP/LLDP row is a
//! claim about a cable; two claims about the same cable from its two ends
//! are one link at confidence 1.0, one claim is 0.7, and each keeps the rows
//! it came from (`links`). Cables inside a bundle fold into it, a stack is
//! one node (`collapse`). A device with no LLDP is placed where its MAC is
//! learned — 0.6 and drawn as inferred; one that names no MAC of its own is
//! known by the MAC a neighbour's ARP gives its address — and a port with a
//! crowd behind it and nobody announcing is an unknown switch, or a
//! hypervisor where its MACs are virtual machines'; a host is placed once, at
//! its edge port, and one learned only on the way to another switch is left
//! unplaced; a host only a firewall's own lists know (its leases, the
//! devices it has identified) is on the interface the list has it on, and
//! a wireless client says which access point it is on where a row does
//! (`inferred`). Links read from interface descriptions by the
//! user's pattern and links entered by hand come last, each marked
//! (`lastresort`).
//! With no neighbour protocol and no spanning tree, the forwarding tables
//! name switch-to-switch cables (`fdb`).
//! A port that hears several neighbours is a shared segment, LLDP outranks
//! CDP on one port, and a neighbour that is the device itself, one named by
//! a MAC or with a null address, or a virtual router's MAC never becomes a
//! link (`filters`, `links`); one-sided cables, neighbours not collected and
//! duplicate addresses and MACs are reported. Interface names are compared
//! by each OS's own rules (`ifname`).
//! Shared subnets are layer-3 adjacencies, a larger subnet with three or
//! more routers one segment, confirmed by a routing neighbour or ARP
//! (`l3`); tunnels and VXLAN peers are overlays (`overlay`). A default
//! route's public next hop is the provider's router, a node of its own kind
//! linked on the interface the route leaves by (`wayout`); what a
//! controller administers with no port named is a relation and no cable
//! (`Graph::managed`). Each collected device's own tables are kept in the
//! shapes a crawl reports them: spanning tree with the ports it holds
//! back, port states, VLAN modes, VLANs, error counters and uptime
//! (`details`), with the addresses it answers for that are nobody's own
//! (`virtuals`). `crawl_view`
//! turns the graph into the crawl result the review screen and the diagram
//! already draw.

pub mod aps;
pub mod crawl_view;
pub mod details;
pub mod diff;
pub mod fdb;
pub mod filters;
pub mod ha;
pub mod identity;
pub mod ifname;
pub mod inferred;
pub mod l3;
pub mod lastresort;
pub mod links;
pub mod model;
pub mod stp;
pub mod unreached;
pub mod virtuals;
pub mod wayout;

/// Whether a MAC table's port is an overlay's, its MACs behind another switch.
pub use corelens_discover::mac_table::is_tunnel_port;
pub use model::*;

/// What the user adds to discovery: a pattern that reads links from
/// interface descriptions, and links entered by hand.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BuildOptions {
    pub description_pattern: Option<String>,
    pub manual_links: Vec<ManualLink>,
}

/// A cable the user knows of: each end a device by its name and a port.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ManualLink {
    pub a: String,
    pub a_port: String,
    pub b: String,
    pub b_port: String,
}

/// Build the graph for one run's devices.
pub fn build(devices: &[DeviceIn]) -> Graph {
    build_with(devices, &BuildOptions::default())
}

/// Build the graph for one run's devices, with what the user added: links
/// read from descriptions only where nothing else cabled the ports, links
/// entered by hand over whatever discovery drew.
///
/// The graph does not depend on the order the devices are given in: they
/// are read in the order of their ids, so which of two devices that report
/// one cable is its first end, the order of a link's evidence, and which
/// of two rows that disagree is believed are the same for the same run
/// however it is listed.
pub fn build_with(devices: &[DeviceIn], options: &BuildOptions) -> Graph {
    let mut ordered: Vec<&DeviceIn> = devices.iter().collect();
    ordered.sort_by(|a, b| (&a.device_id, &a.host).cmp(&(&b.device_id, &b.host)));
    let devices = &ordered[..];
    let mut graph = Graph::default();
    let mut ids = identity::Identities::default();
    identity::collected_nodes(devices, &mut graph, &mut ids);
    links::neighbor_links(devices, &mut graph, &mut ids);
    links::collapse_bundles(devices, &mut graph, &ids);
    identity::stacks_and_pairs(devices, &mut graph, &ids);
    stp::stp_links(devices, &mut graph, &ids);
    ha::heartbeat_links(devices, &mut graph, &ids);
    fdb::fdb_links(devices, &mut graph, &ids);
    aps::access_points(devices, &mut graph, &mut ids);
    identity::addresses_from_arp(devices, &mut graph, &mut ids);
    identity::macs_from_arp(devices, &mut graph, &mut ids);
    wayout::ways_out(devices, &mut graph, &mut ids);
    lastresort::manual_links(devices, &mut graph, &ids, &options.manual_links);
    inferred::mac_placements(devices, &mut graph, &mut ids);
    // After the forwarding tables have placed what they can: a description
    // takes only ports nothing else cabled, and never makes a port an
    // uplink that hides what the forwarding table learned there.
    if let Some(p) = options
        .description_pattern
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        lastresort::description_links(devices, &mut graph, &ids, p);
    }
    lastresort::keep_manual(&mut graph);
    l3::shared_subnets(devices, &mut graph, &ids);
    l3::overlays(devices, &mut graph, &ids);
    filters::unidirectional(devices, &mut graph, &ids);
    filters::duplicates(devices, &mut graph, &ids);
    filters::not_collected(&mut graph);
    filters::tables_apart(devices, &mut graph, &ids);
    details::device_details(devices, &mut graph, &ids);
    virtuals::virtual_addresses(devices, &mut graph, &ids);
    graph
        .nodes
        .sort_by(|a, b| (a.kind, &a.name).cmp(&(b.kind, &b.name)));
    graph
}
