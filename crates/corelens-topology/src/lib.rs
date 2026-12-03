//! P2's topology builder.
//!
//! The discovery tables of one collection run in; one graph out. Devices are
//! one node per box, found by serial and MAC rather than by the address a
//! collection happened to reach them on (`identity`). Every CDP/LLDP row is a
//! claim about a cable; two claims about the same cable from its two ends
//! are one link at confidence 1.0, one claim is 0.7, and each keeps the rows
//! it came from (`links`). Cables inside a bundle fold into it, a stack is
//! one node (`collapse`). A device with no LLDP is placed where its MAC is
//! learned — 0.6 and drawn as inferred; one that names no MAC of its own is
//! known by the MAC a neighbour's ARP gives its address — and a port with a
//! crowd behind it and nobody announcing is an unknown switch (`inferred`).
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
//! (`l3`); tunnels and VXLAN peers are overlays (`overlay`). `crawl_view`
//! turns the graph into the crawl result the review screen and the diagram
//! already draw.

pub mod aps;
pub mod crawl_view;
pub mod diff;
pub mod filters;
pub mod fdb;
pub mod ha;
pub mod identity;
pub mod ifname;
pub mod inferred;
pub mod l3;
pub mod links;
pub mod stp;
pub mod model;

pub use model::*;

/// Build the graph for one run's devices.
pub fn build(devices: &[DeviceIn]) -> Graph {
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
    identity::macs_from_arp(devices, &mut graph, &mut ids);
    inferred::mac_placements(devices, &mut graph, &mut ids);
    l3::shared_subnets(devices, &mut graph, &ids);
    l3::overlays(devices, &mut graph, &ids);
    filters::unidirectional(devices, &mut graph, &ids);
    filters::duplicates(devices, &mut graph, &ids);
    filters::not_collected(&mut graph);
    graph.nodes.sort_by(|a, b| (a.kind, &a.name).cmp(&(b.kind, &b.name)));
    graph
}
