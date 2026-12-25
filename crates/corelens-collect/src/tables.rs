//! Rows into the discovery tables. A template's field names differ by
//! platform (`address` here, `ip_address` there, `ip-addr-out` in NX-OS's
//! JSON), so each table's columns carry the names that mean them, and
//! whatever a row holds beyond those is kept beside it as `extra` rather
//! than dropped. Structured answers are flattened first: NX-OS `TABLE_x /
//! ROW_x`, EOS objects keyed by name, Junos and PAN-OS XML.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::{json, Map, Value};

/// One row bound for one table.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Normalised {
    pub table: String,
    pub columns: BTreeMap<String, String>,
    pub extra: Map<String, Value>,
}

/// Every column a row of a table can be given: what a store has to keep
/// for nothing to be lost between a collection and what reads it. A source
/// name that is no column's is carried in the row's `extra` instead.
pub fn columns(table: &str) -> Vec<&'static str> {
    synonyms(table).iter().map(|(column, _)| *column).collect()
}

/// Each table's columns and the source names that mean them, in order of preference.
fn synonyms(table: &str) -> &'static [(&'static str, &'static [&'static str])] {
    match table {
        "device" => &[
            (
                "hostname",
                &[
                    "hostname",
                    "host_name",
                    "name",
                    "sysname",
                    "system_name",
                    "device_name",
                    "host",
                ],
            ),
            ("vendor", &["vendor", "manufacturer"]),
            (
                "os_version",
                &[
                    "version",
                    "software_version",
                    "sw_version",
                    "os_version",
                    "os",
                    "software",
                    "nxos_ver_str",
                    "kickstart_ver_str",
                    "kickstart",
                    "product_version",
                    "sys_ver_str",
                    "release",
                    "junos_version",
                ],
            ),
            (
                "model",
                &[
                    "model",
                    // Before the platform: RouterOS names its maker there
                    // and the board here.
                    "board_name",
                    "model_name",
                    "hardware",
                    "hardware_model",
                    "platform",
                    "chassis",
                    "product_name",
                    "product",
                    "chassis_id",
                    "pid",
                    "device_model",
                    "board_type",
                    "sc_model",
                    "device_type",
                    "product_model",
                    "hardware_model",
                ],
            ),
            (
                "serial",
                &[
                    "serial",
                    "serial_number",
                    "serialnum",
                    "sn",
                    "chassis_sn",
                    "proc_board_id",
                    "serial_no",
                    "chassis_serial",
                    "system_serial",
                ],
            ),
            ("mgmt_ip", &["mgmt_ip", "management_ip", "ip_address", "ip"]),
            ("uptime", &["uptime", "up_time", "kern_uptm_days"]),
            (
                "base_mac",
                &[
                    "mac",
                    "mac_address",
                    "base_mac",
                    "system_mac",
                    "chassis_mac",
                    "hw_mac_addr_start",
                ],
            ),
        ],
        "interface" => &[
            (
                "name",
                &[
                    "interface",
                    "intf",
                    "port",
                    "name",
                    "interface_name",
                    "local_interface",
                    "intf_name",
                    "phys_intf",
                    "ifname",
                ],
            ),
            (
                "admin",
                &[
                    "admin_state",
                    "admin_status",
                    "link_status",
                    "status",
                    "admin",
                ],
            ),
            (
                "oper",
                &[
                    "oper_status",
                    "protocol",
                    "line_protocol",
                    "link",
                    "link_state",
                    "linkstate",
                    "oper",
                    "state",
                    "operational",
                ],
            ),
            ("speed", &["speed", "bandwidth", "eth_speed", "eth_bw"]),
            ("duplex", &["duplex", "eth_duplex"]),
            (
                "mac",
                &[
                    "mac",
                    "mac_address",
                    "address",
                    "hardware_address",
                    "bia",
                    "eth_hw_addr",
                    "physical_address",
                    "macaddress",
                    "current_physical_address",
                ],
            ),
            (
                "descr",
                &[
                    "description",
                    "descr",
                    "desc",
                    "name_alias",
                    "alias",
                    "interface_description",
                ],
            ),
            ("mtu", &["mtu", "eth_mtu"]),
            (
                "vlan",
                &["vlan", "vlan_id", "access_vlan", "native_vlan", "vlan_tag"],
            ),
            (
                "mode",
                &[
                    "mode",
                    "switchport_mode",
                    "interface_mode",
                    "admin_mode",
                    "operational_mode",
                    "switchport",
                    "type",
                ],
            ),
            (
                "lag_parent",
                &[
                    "lag",
                    "port_channel",
                    "channel_group",
                    "bundle",
                    "aggregate",
                    "member_of",
                    "lag_parent",
                ],
            ),
        ],
        "ip_address" => &[
            (
                "interface",
                &[
                    "interface",
                    "intf",
                    "name",
                    "port",
                    "intf_name",
                    "ifname",
                    "vlan_name",
                ],
            ),
            (
                "ip",
                &[
                    "ip",
                    "ip_address",
                    "ipaddr",
                    "address",
                    "ipv4",
                    "primary_ip",
                    "ip_addr",
                    "prefix",
                    "ip_address_prefix",
                    "ipv6_address",
                    "ipaddress",
                    "ipv4_address",
                ],
            ),
            (
                "prefixlen",
                &[
                    "prefix_length",
                    "prefixlen",
                    "mask",
                    "netmask",
                    "subnet_mask",
                    "subnet",
                    "masklen",
                    "prefix_len",
                    "ipv4_netmask",
                ],
            ),
            (
                "vrf",
                &[
                    "vrf",
                    "vrf_name",
                    "routing_instance",
                    "instance",
                    "vpn_instance",
                    "vrf_name_out",
                    "vpn",
                ],
            ),
            ("kind", &["kind", "type", "address_type"]),
        ],
        "neighbor" => &[
            (
                "local_if",
                &[
                    "local_interface",
                    "local_port",
                    "local_intf",
                    "intf_id",
                    "interface",
                    "port",
                    "intf",
                    "local_port_id",
                    "local_intf_name",
                    "l_port_id",
                    "port_id_local",
                    "lldp_local_port_id",
                    "lldp_local_interface",
                ],
            ),
            (
                "rem_sysname",
                &[
                    "neighbor",
                    "neighbor_name",
                    "device_id",
                    "system_name",
                    "neighbor_sysname",
                    "chassis_id_name",
                    "hostname",
                    "remote_system_name",
                    "destination_host",
                    "sys_name",
                    "neighbor_hostname",
                    "remote_device",
                    "lldp_remote_system_name",
                    "name",
                ],
            ),
            (
                "rem_chassis_id",
                &[
                    "chassis_id",
                    "neighbor_chassis_id",
                    "remote_chassis_id",
                    "device_mac",
                    "chassis",
                    "remote_chassis",
                    "lldp_remote_chassis_id",
                ],
            ),
            (
                "rem_port_id",
                &[
                    "neighbor_interface",
                    "neighbor_port_id",
                    "remote_port",
                    "port_id",
                    "neighbor_port",
                    "remote_interface",
                    "remote_port_id",
                    "neighbor_portid",
                    "remote_intf",
                    "lldp_remote_port_id",
                    "port",
                ],
            ),
            (
                "rem_port_descr",
                &[
                    "neighbor_port_description",
                    "neighbor_interface_description",
                    "port_description",
                    "remote_port_description",
                    "port_desc",
                    "remote_port_desc",
                    "lldp_remote_port_description",
                ],
            ),
            (
                "rem_mgmt_ip",
                &[
                    "management_ip",
                    "mgmt_address",
                    "neighbor_ip",
                    "mgmt_ip",
                    "management_address",
                    "ip_address",
                    "remote_ip",
                    "mgmt_addr",
                    "v4mgmtaddr",
                    "lldp_remote_management_address",
                    "address",
                    "ip",
                    "v4addr",
                ],
            ),
            (
                "rem_platform",
                &[
                    "platform",
                    "neighbor_platform",
                    "system_description",
                    "remote_platform",
                    "model",
                    "hardware",
                    "sys_desc",
                    "system_desc",
                    "neighbor_model",
                    "lldp_remote_system_description",
                    "neighbor_description",
                ],
            ),
            (
                "rem_caps",
                &[
                    "capabilities",
                    "neighbor_capabilities",
                    "capability",
                    "system_capabilities",
                    "sys_capability",
                    "capabilities_supported",
                ],
            ),
            ("proto", &["proto", "protocol"]),
        ],
        "mac_table" => &[
            (
                "vlan",
                &["vlan", "vlan_id", "vlanid", "vlan_name", "disp_vlan"],
            ),
            (
                "mac",
                &[
                    "mac",
                    "mac_address",
                    "destination_address",
                    "mac_addr",
                    "address",
                    "macaddr",
                    "disp_mac_addr",
                ],
            ),
            (
                "interface",
                &[
                    "interface",
                    "destination_port",
                    "ports",
                    "port",
                    "interfaces",
                    "intf",
                    "port_name",
                    "ifname",
                    "dev",
                    "disp_port",
                ],
            ),
            (
                "type",
                &[
                    "type",
                    "entry_type",
                    "mac_type",
                    "kind",
                    "state",
                    "disp_type",
                ],
            ),
            ("age", &["age", "aging", "disp_age"]),
        ],
        "arp" => &[
            (
                "ip",
                &[
                    "ip",
                    "ip_address",
                    "address",
                    "ipaddr",
                    "ip_addr",
                    "ip_addr_out",
                    "dst",
                    "destination",
                    "neighbor",
                    "ipaddress",
                ],
            ),
            (
                "mac",
                &[
                    "mac",
                    "mac_address",
                    "hardware_addr",
                    "hw_address",
                    "mac_addr",
                    "hardware_address",
                    "lladdr",
                ],
            ),
            (
                "interface",
                &[
                    "interface",
                    "intf",
                    "port",
                    "intf_out",
                    "port_id",
                    "dev",
                    "name",
                ],
            ),
            ("age", &["age", "age_min", "age_sec", "time_stamp"]),
            ("vrf", &["vrf", "vrf_name", "vrf_name_out", "vr", "vpn"]),
        ],
        "vlan" => &[
            (
                "vlan_id",
                &["vlan_id", "vlan", "id", "vlanid", "vlanshowbr_vlanid"],
            ),
            ("name", &["name", "vlan_name", "vlanshowbr_vlanname"]),
            ("state", &["status", "state", "vlanshowbr_vlanstate"]),
            (
                "ports",
                &[
                    "interfaces",
                    "ports",
                    "member_ports",
                    "port",
                    "untagged",
                    "tagged",
                    "vlanshowplist_ifidx",
                ],
            ),
        ],
        "lag" => &[
            (
                "name",
                &[
                    "bundle_name",
                    "bundle_iface",
                    "group",
                    "po_name",
                    "name",
                    "aggregate",
                    "lag",
                    "lag_name",
                    "lagnameshort",
                    "port_channel",
                    "po",
                    "trunk",
                    "trunk_group",
                    "interface",
                    "aggregate_name",
                    "port_channel_name",
                    "config_master",
                ],
            ),
            (
                "proto",
                &[
                    "protocol",
                    "bundle_protocol",
                    "mode",
                    "proto",
                    "type",
                    "lagtype",
                ],
            ),
            (
                "members",
                &[
                    "member_interface",
                    "member_intf",
                    "interfaces",
                    "members",
                    "member",
                    "ports",
                    "port",
                    "member_interfaces",
                    "member_ports",
                    "local_port",
                    "portlist",
                    "agg_mbr",
                ],
            ),
            (
                "state",
                &["bundle_status", "status", "state", "flags", "member_status"],
            ),
        ],
        "stp" => &[
            (
                "instance",
                &["vlan_id", "vlan", "instance", "mst_id", "msti"],
            ),
            (
                "root_bridge",
                &[
                    "root_mac",
                    "root_bridge_mac",
                    "root_id",
                    "root_bridge",
                    "root_address",
                    "rootbridgeid",
                ],
            ),
            ("root_port", &["root_port", "rootport"]),
            (
                "bridge_prio",
                &[
                    "bridge_priority",
                    "priority",
                    "root_priority",
                    "bridge_prio",
                    "priorityhex",
                ],
            ),
            ("interface", &["interface", "port", "intf"]),
            ("role", &["role", "port_role"]),
            ("state", &["status", "state", "port_state"]),
            ("cost", &["cost", "path_cost"]),
        ],
        "vrf" => &[
            (
                "name",
                &[
                    "name",
                    "vrf",
                    "vrf_name",
                    "routing_instance",
                    "instance",
                    "vpn_instance",
                    "vrf_name_out",
                ],
            ),
            ("rd", &["rd", "default_rd", "route_distinguisher", "vrf_rd"]),
            ("interfaces", &["interfaces", "interface", "intf", "ifaces"]),
            ("rt_import", &["import_rt", "rt_import", "import_targets"]),
            ("rt_export", &["export_rt", "rt_export", "export_targets"]),
        ],
        "route" => &[
            (
                "vrf",
                &[
                    "vrf",
                    "vrf_name",
                    "routing_instance",
                    "table",
                    "vrf_name_out",
                    "table_name",
                    "vr",
                    "virtual_router",
                ],
            ),
            (
                "prefix",
                &[
                    "network",
                    "prefix",
                    "destination",
                    "dest",
                    "route",
                    "network_prefix",
                    "ipprefix",
                    "ip_prefix",
                    "ip_address",
                    "dst",
                    "ip_mask",
                    "rt_destination",
                ],
            ),
            (
                "mask",
                &[
                    "mask",
                    "prefixlen",
                    "prefix_length",
                    "netmask",
                    "subnet",
                    "masklen",
                    "prefix_len",
                ],
            ),
            (
                "proto",
                // NX-OS's `clientname` before `type`, which beside it says
                // only `intra` or `internal`.
                &[
                    "protocol",
                    "clientname",
                    "type",
                    "source_proto",
                    "route_source",
                    "source",
                    "route_type",
                    "status",
                    "protocol_name",
                    "code",
                ],
            ),
            (
                "ad",
                &["distance", "admin_distance", "ad", "preference", "pref"],
            ),
            ("metric", &["metric", "cost"]),
            (
                "next_hop",
                &[
                    "nexthop_ip",
                    "next_hop",
                    "nexthop",
                    "gateway",
                    "via",
                    "next_hop_ip",
                    "nh",
                    "ipnexthop",
                    "gw",
                    "nexthopip",
                    "nh_to",
                    "nexthop_addr",
                ],
            ),
            (
                "interface",
                &[
                    "nexthop_if",
                    "interface",
                    "outgoing_interface",
                    "nexthop_interface",
                    "out_interface",
                    "exit_interface",
                    "next_hop_interface",
                    "ifname",
                    "intf",
                    "dev",
                    "nexthopif",
                    "vlan_name",
                    "nh_via",
                ],
            ),
            ("age", &["uptime", "age", "time"]),
        ],
        // The forwarding table — the RIB's columns, a label, and the
        // adjacency kind (`attached`, `receive`, `drop`; Junos's `ucst`,
        // `locl`, `rjct`), which `fib_fixups` turns into a protocol or Null0.
        "fib" => &[
            (
                "vrf",
                &[
                    "vrf",
                    "vrf_name",
                    "routing_instance",
                    "table",
                    "vrf_name_out",
                    "table_name",
                    "vr",
                    "virtual_router",
                    "tab",
                ],
            ),
            (
                "prefix",
                &[
                    "network",
                    "prefix",
                    "destination",
                    "dest",
                    "route",
                    "network_prefix",
                    "ipprefix",
                    "ip_prefix",
                    "ip_address",
                    "dst",
                    "ip_mask",
                    "rt_destination",
                ],
            ),
            (
                "mask",
                &[
                    "mask",
                    "prefixlen",
                    "prefix_length",
                    "netmask",
                    "subnet",
                    "masklen",
                    "prefix_len",
                ],
            ),
            (
                "proto",
                &[
                    "protocol",
                    "proto",
                    "source_proto",
                    "route_source",
                    "source",
                    "protocol_name",
                ],
            ),
            (
                "ad",
                &["distance", "admin_distance", "ad", "preference", "pref"],
            ),
            ("metric", &["metric", "cost"]),
            (
                "next_hop",
                &[
                    "nexthop_ip",
                    "next_hop",
                    "nexthop",
                    "gateway",
                    "via",
                    "next_hop_ip",
                    "nh",
                    "ipnexthop",
                    "gw",
                    "nexthopip",
                    "nh_to",
                    "nexthop_addr",
                    "gwy",
                ],
            ),
            (
                "interface",
                &[
                    "nexthop_if",
                    "interface",
                    "outgoing_interface",
                    "nexthop_interface",
                    "out_interface",
                    "exit_interface",
                    "next_hop_interface",
                    "ifname",
                    "intf",
                    "dev",
                    "nexthopif",
                    "vlan_name",
                    "nh_via",
                ],
            ),
            (
                "label",
                &[
                    "label",
                    "labels",
                    "out_label",
                    "outgoing_label",
                    "local_label",
                    "mpls_label",
                ],
            ),
            (
                "adjacency",
                &[
                    "adjacency",
                    "adj",
                    "rewrite",
                    "nh_type",
                    "nh_nh_type",
                    "nexthop_type",
                    "destination_type",
                    "flags",
                ],
            ),
        ],
        "routing_neighbor" => &[
            ("proto", &["proto", "protocol"]),
            (
                "neighbor_id",
                &[
                    "neighbor_id",
                    "router_id",
                    "neighbor",
                    "neighbor_address",
                    "peer",
                    "peer_id",
                    "bgp_neigh",
                    "remote_router_id",
                    "system_id",
                    "neighbor_system_id",
                    "neighborid",
                    "peer_address",
                    "rid",
                ],
            ),
            (
                "neighbor_ip",
                &[
                    "address",
                    "ip_address",
                    "neighbor_ip",
                    "neighbor_address",
                    "ip",
                    "neighboraddr",
                    "remote_address",
                    "peer_ip",
                    "addr",
                ],
            ),
            (
                "local_if",
                &["interface", "intf", "local_interface", "port", "ifname"],
            ),
            (
                "state",
                &[
                    "state",
                    "status",
                    "state_pfxrcd",
                    "session_state",
                    "adjacency_state",
                    "neighbor_state",
                    "prefix_received",
                ],
            ),
            (
                "area_or_as",
                &[
                    "area",
                    "remote_as",
                    "as",
                    "neighbor_as",
                    "peer_as",
                    "circuit_id",
                    "asn",
                    "remote_asn",
                    "neighboras",
                ],
            ),
            ("vrf", &["vrf", "vrf_name", "vrf_name_out"]),
            (
                "uptime",
                &[
                    "uptime",
                    "up_down",
                    "dead_time",
                    "hold_time",
                    "updown",
                    "time",
                ],
            ),
        ],
        "fhrp" => &[
            ("proto", &["proto", "protocol"]),
            (
                "group",
                &[
                    "group",
                    "vr_id",
                    "vrrp_id",
                    "grp",
                    "virtual_router",
                    "vrid",
                    "group_id",
                    "sh_group_num",
                ],
            ),
            (
                "interface",
                &["interface", "iface", "intf", "port", "sh_if_index"],
            ),
            (
                "vip",
                &[
                    "virtual_ip",
                    "vip",
                    "virtual_address",
                    "virtual_ip_address",
                    "address",
                    "ip",
                    "sh_vip",
                ],
            ),
            ("prio", &["priority", "prio", "sh_prio"]),
            ("state", &["state", "status", "sh_group_state"]),
            (
                "peer_ip",
                &[
                    "standby_router",
                    "active_router",
                    "master_router",
                    "peer",
                    "standby_ip",
                    "active_ip",
                    "sh_standby_router_addr",
                    "sh_active_router_addr",
                ],
            ),
        ],
        // Access lists, a row per rule with its hit count. Source and
        // destination are put together from the template's parts by
        // `acl_fixups`.
        "acl" => &[
            ("name", &["acl_name", "name", "acl"]),
            ("type", &["acl_type", "type"]),
            ("seq", &["line_num", "seq", "sn", "sequence"]),
            ("action", &["action"]),
            ("proto", &["protocol", "proto", "service_object_group_name"]),
            ("src", &["src", "source"]),
            ("src_port", &["src_port_spec"]),
            ("dst", &["dst", "destination"]),
            ("dst_port", &["dst_port_spec"]),
            ("hits", &["matches", "hits", "hit_count"]),
        ],
        // RADIUS and TACACS+ servers and whether the device holds them up.
        "aaa_server" => &[
            ("proto", &["proto", "protocol", "type"]),
            ("name", &["name", "hostname", "server_name"]),
            (
                "address",
                &["address", "host", "server", "ip", "server_address"],
            ),
            ("auth_port", &["auth_port", "authentication_port"]),
            ("acct_port", &["acct_port", "accounting_port"]),
            ("state", &["state", "status"]),
        ],
        "trunk" => &[
            ("interface", &["interface", "port", "intf", "name"]),
            ("mode", &["mode", "trunk_mode"]),
            ("encapsulation", &["encapsulation", "encap"]),
            ("status", &["status", "trunk_status", "state"]),
            ("native_vlan", &["native_vlan", "native"]),
            (
                "allowed_vlans",
                &["allowed_vlans", "vlans_allowed", "trunk_vlans"],
            ),
            ("active_vlans", &["active_vlans", "vlans_active"]),
            (
                "forwarding_vlans",
                &["forwarding_vlans", "vlans_forwarding"],
            ),
        ],
        "tunnel" => &[
            (
                "name",
                &[
                    "name",
                    "tunnel",
                    "interface",
                    "peer",
                    "tunnel_name",
                    "vni",
                    "nve",
                    "system_ip",
                ],
            ),
            ("kind", &["kind", "type"]),
            (
                "local_ip",
                &["local_ip", "local", "local_address", "source", "src"],
            ),
            (
                "remote_ip",
                &[
                    "remote_ip",
                    "remote",
                    "peer_ip",
                    "peer_address",
                    "destination",
                    "dst",
                    "peer_ip_address",
                    "public_ip",
                ],
            ),
            ("state", &["state", "status"]),
        ],
        // The ASA template's names last. Cisco writes twice NAT as
        // `destination static <mapped> <real>`, and the template names that
        // pair by position, so its `destination_real` is the address the
        // packet arrives with — `orig_dst` here — and `destination_mapped`
        // the one it leaves with.
        "nat_rule" => &[
            (
                "seq",
                &["seq", "id", "index", "line", "line_number", "rule", "name"],
            ),
            ("type", &["type", "kind", "nat_type", "source_type"]),
            (
                "orig_src",
                &[
                    "orig_src",
                    "source",
                    "src",
                    "real_src",
                    "original_source",
                    "srcaddr",
                    "source_real",
                ],
            ),
            (
                "orig_dst",
                &[
                    "orig_dst",
                    "destination",
                    "dst",
                    "real_dst",
                    "original_destination",
                    "dstaddr",
                    "extip",
                    "destination_real",
                ],
            ),
            (
                "trans_src",
                &[
                    "trans_src",
                    "translated_source",
                    "mapped_src",
                    "snat",
                    "translated_src",
                    "poolname",
                    "source_mapped",
                    "startip",
                ],
            ),
            (
                "trans_dst",
                &[
                    "trans_dst",
                    "translated_destination",
                    "mapped_dst",
                    "dnat",
                    "translated_dst",
                    "mappedip",
                    "destination_mapped",
                ],
            ),
            (
                "in_zone_if",
                &[
                    "in_zone_if",
                    "from",
                    "source_zone",
                    "real_ifc",
                    "srcintf",
                    "from_zone",
                    "source_interface",
                ],
            ),
            (
                "out_zone_if",
                &[
                    "out_zone_if",
                    "to",
                    "destination_zone",
                    "mapped_ifc",
                    "dstintf",
                    "to_zone",
                    "destination_interface",
                ],
            ),
            ("service", &["service", "port", "protocol", "proto"]),
        ],
        "fw_policy" => &[
            (
                "seq",
                &["seq", "id", "policyid", "index", "line", "rule_id"],
            ),
            ("name", &["name", "rule_name", "policy_name"]),
            (
                "src_zones",
                &[
                    "src_zones",
                    "from",
                    "source_zone",
                    "srcintf",
                    "from_zone",
                    "source_zones",
                ],
            ),
            (
                "dst_zones",
                &[
                    "dst_zones",
                    "to",
                    "destination_zone",
                    "dstintf",
                    "to_zone",
                    "destination_zones",
                ],
            ),
            (
                "src_addr",
                &["src_addr", "source", "src", "srcaddr", "source_address"],
            ),
            (
                "dst_addr",
                &[
                    "dst_addr",
                    "destination",
                    "dst",
                    "dstaddr",
                    "destination_address",
                ],
            ),
            ("services", &["services", "service", "application", "port"]),
            ("action", &["action", "verdict"]),
            ("enabled", &["enabled", "status", "disabled", "state"]),
            // FortiOS per-policy source NAT and the IP pool it uses.
            ("nat", &["nat"]),
            ("pool", &["pool", "poolname", "ippool_name"]),
        ],
        "fw_zone" => &[
            ("name", &["name", "zone", "zone_name"]),
            (
                "interfaces",
                &["interfaces", "interface", "members", "intf"],
            ),
        ],
        // Where a policy applies — ASA `access-group`.
        "fw_binding" => &[
            ("policy", &["access_list", "policy", "acl"]),
            ("interface", &["interface", "intf"]),
            ("direction", &["direction", "dir"]),
        ],
        // The address and service objects rules name.
        "fw_object" => &[
            ("name", &["name", "object_name"]),
            // `address`, `address-group`, `service` or `service-group`,
            // where the reader knows which.
            ("kind", &["kind"]),
            ("type", &["type"]),
            ("host", &["host"]),
            ("network", &["network", "subnet"]),
            ("mask", &["netmask", "prefix_length", "mask"]),
            ("range_start", &["start_ip", "range_start"]),
            ("range_end", &["end_ip", "range_end"]),
            (
                "member",
                &[
                    "net_object",
                    "grp_object",
                    "svc_obj_name",
                    "grp_obj_name",
                    "member",
                ],
            ),
            ("protocol", &["protocol", "svc_protocol", "grp_protocol"]),
            // `port_op` itself is what the FMC collector writes.
            ("port_op", &["port_op", "dst_operator", "port_operator"]),
            ("port_start", &["dst_port_start", "port_start"]),
            ("port_end", &["dst_port_end", "port_end"]),
            ("fqdn", &["fqdn"]),
        ],
        "policy_route" => &[
            (
                "seq",
                &["seq", "id", "sequence", "index", "line", "rule", "name"],
            ),
            (
                "in_if",
                &[
                    "in_if",
                    "interface",
                    "input_device",
                    "ingress",
                    "from",
                    "srcintf",
                    "input",
                ],
            ),
            (
                "src",
                &["src", "source", "srcaddr", "source_address", "match_source"],
            ),
            (
                "dst",
                &[
                    "dst",
                    "destination",
                    "dstaddr",
                    "destination_address",
                    "match_destination",
                ],
            ),
            ("proto", &["proto", "protocol"]),
            ("port", &["port", "dport", "destination_port", "service"]),
            (
                "action_nh",
                &[
                    "action_nh",
                    "next_hop",
                    "nexthop",
                    "gateway",
                    "set_ip_next_hop",
                    "ip_next_hop",
                    "gw",
                ],
            ),
            (
                "action_if",
                &[
                    "action_if",
                    "output_device",
                    "set_interface",
                    "egress",
                    "outdev",
                    "output",
                ],
            ),
            (
                "action_vrf",
                &[
                    "action_vrf",
                    "set_vrf",
                    "routing_instance",
                    "set_global",
                    "target_vrf",
                ],
            ),
            ("vrf", &["vrf", "vrf_name"]),
        ],
        "ha_pair" => &[
            ("kind", &["kind", "type", "mode"]),
            (
                "member",
                &[
                    "member",
                    "switch",
                    "switch_id",
                    "slot",
                    "id",
                    "unit",
                    "module",
                    "member_id",
                    "vsx_role",
                    "peer",
                    "node",
                ],
            ),
            (
                "role",
                &[
                    "role",
                    "state",
                    "status",
                    "priority",
                    "current_state",
                    "ha_role",
                ],
            ),
            ("mac", &["mac", "mac_address", "system_mac"]),
            ("model", &["model", "hardware", "type"]),
            ("serial", &["serial", "serial_number", "sn"]),
            (
                "peer_link",
                &[
                    "peer_link",
                    "peer_link_status",
                    "keepalive",
                    "isl",
                    "peerlink_ifindex",
                ],
            ),
        ],
        "ap" => &[
            ("ap_name", &["ap_name", "name", "ap", "hostname"]),
            ("ap_ip", &["ap_ip", "ip", "ip_address", "address"]),
            (
                "ap_mac",
                &["ap_mac", "mac", "mac_address", "ethernet_mac", "radio_mac"],
            ),
            ("model", &["model", "ap_model", "type"]),
            (
                "nbr_switch",
                &[
                    "nbr_switch",
                    "neighbor",
                    "neighbor_name",
                    "device_id",
                    "switch",
                ],
            ),
            (
                "nbr_port",
                &[
                    "nbr_port",
                    "neighbor_port",
                    "port",
                    "interface",
                    "neighbor_interface",
                ],
            ),
            // The switch port's LLDP port ID, where it is a name of its
            // own: `nbr_port` is the port description, which is free text
            // on a switch that lets a port be described.
            ("nbr_port_id", &["nbr_port_id", "neighbor_port_id"]),
            // What the AP's own CDP/LLDP says of its switch — the
            // address and chassis find a switch whose hostname differs.
            (
                "nbr_ip",
                &[
                    "nbr_ip",
                    "neighbor_ip",
                    "neighbor_address",
                    "nbr_address",
                    "neighbor_mgmt_ip",
                ],
            ),
            (
                "nbr_chassis",
                &[
                    "nbr_chassis",
                    "neighbor_chassis",
                    "chassis_id",
                    "neighbor_chassis_id",
                    "neighbor_mac",
                ],
            ),
            (
                "nbr_platform",
                &["nbr_platform", "neighbor_platform", "platform"],
            ),
            (
                "local_port",
                &["local_port", "local_interface", "ap_port", "ap_interface"],
            ),
            ("state", &["state", "status", "operation_state"]),
        ],
        "endpoint" => &[
            (
                "mac",
                &[
                    "mac",
                    "mac_address",
                    "client_mac",
                    "hardware_addr",
                    "macaddr",
                ],
            ),
            ("ip", &["ip", "ip_address", "client_ip", "address"]),
            ("vlan", &["vlan", "vlan_id"]),
            ("switch", &["switch", "device", "ap_name"]),
            ("port", &["port", "interface", "intf"]),
            ("seen_via", &["seen_via", "source", "type"]),
        ],
        "poe" => &[
            ("interface", &["interface", "port", "intf"]),
            ("admin", &["admin_status", "admin"]),
            (
                "oper",
                &["operational_status", "oper_status", "oper", "status"],
            ),
            ("watts", &["power", "watts", "power_used", "power_drawn"]),
            ("device", &["device", "pd_description", "device_type"]),
            ("class", &["class", "power_class"]),
            ("max", &["max", "max_power"]),
        ],
        "port_auth" => &[
            ("interface", &["interface", "session_port", "port", "intf"]),
            ("mac", &["mac_address", "mac", "client_mac"]),
            ("method", &["method", "auth_method"]),
            ("domain", &["domain"]),
            ("status", &["status", "state"]),
            ("session", &["session", "session_id"]),
            ("user", &["user", "username", "user_name", "client_name"]),
        ],
        "endpoint_profile" => &[
            ("mac", &["mac", "mac_address"]),
            ("interface", &["interface", "port", "intf"]),
            ("host_name", &["host_name", "hostname", "dhcp_host_name"]),
            (
                "vendor_class",
                &["vendor_class", "class_identifier", "dhcp_vendor_class"],
            ),
            ("platform", &["platform", "platform_type"]),
            ("system_name", &["system_name", "device_name"]),
            (
                "system_description",
                &["system_description", "software_version"],
            ),
            ("capabilities", &["capabilities"]),
            ("user_agent", &["user_agent"]),
        ],
        _ => &[],
    }
}

fn scalar(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        // FortiOS (and AOS-CX) lists are `[{"name": …, "q_origin_key": …}]`;
        // each such object stands for its name.
        Value::Array(a) => a
            .iter()
            .map(|x| {
                x.get("name")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| scalar(x))
            })
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(", "),
        Value::Object(_) => v.to_string(),
    }
}

/// A key the way the synonyms are written: lower-case snake_case — `-`, `.`,
/// spaces and `/` become `_`, and a camelCase hump (`physicalAddress`) gets one.
fn canon(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 4);
    let mut prev_lower = false;
    for c in key.trim().chars() {
        if c.is_ascii_uppercase() {
            if prev_lower {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
            prev_lower = false;
        } else if matches!(c, '-' | '.' | ' ' | '/') {
            out.push('_');
            prev_lower = false;
        } else {
            out.push(c);
            prev_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        }
    }
    out
}

/// A `disabled` flag said the other way round, for the `enabled` column.
fn flipped(v: &str) -> String {
    match v.trim().to_ascii_lowercase().as_str() {
        "yes" | "true" | "1" | "on" => "no".into(),
        "no" | "false" | "0" | "off" => "yes".into(),
        other => format!("disabled: {other}"),
    }
}

/// The templates disagree on what `neighbor_interface` holds. Where a
/// template also has `neighbor_port_id` (IOS, AOS-CX), the port id is there
/// and `neighbor_interface` is the Port Description, and IOS's
/// `neighbor_description` is the neighbour's *system* description. Where it
/// has no port id field (NX-OS, EOS), `neighbor_interface` is the port id.
fn lldp_port_fixup(out: &mut Normalised, canonical: &BTreeMap<String, &Value>) {
    let field = |k: &str| {
        canonical
            .get(k)
            .map(|v| scalar(v))
            .filter(|s| !s.is_empty())
    };
    let (Some(port_id), Some(port_descr)) =
        (field("neighbor_port_id"), field("neighbor_interface"))
    else {
        return;
    };
    out.columns.insert("rem_port_id".into(), port_id);
    out.columns.insert("rem_port_descr".into(), port_descr);
    out.extra.remove("neighbor_port_id");
    out.extra.remove("neighbor_interface");
    if let Some(system) = canonical.get("neighbor_description") {
        out.extra
            .insert("system_description".into(), (*system).clone());
    }
}

/// `show interfaces status err-disabled` names the port's state in its
/// Status column, which the interface table reads as the admin state: an
/// err-disabled port is up by configuration and down by the switch's
/// doing, so it is the operational state, with the reason beside it.
fn err_disabled_fixup(out: &mut Normalised) {
    if out
        .columns
        .get("admin")
        .is_some_and(|s| s.eq_ignore_ascii_case("err-disabled"))
    {
        let state = out.columns.remove("admin").unwrap_or_default();
        out.columns.insert("oper".into(), state);
    }
}

/// One end of an access-list rule from the IOS template's parts: a host
/// as `/32`, a network with a contiguous wildcard as its prefix, `any`, or
/// an object group by name; and its port test (`eq 22`, `range 1 2`).
fn acl_fixups(out: &mut Normalised, canonical: &BTreeMap<String, &Value>) {
    let field = |k: &str| {
        canonical
            .get(k)
            .map(|v| scalar(v))
            .filter(|s| !s.is_empty())
    };
    for (side, col, port_col) in [("src", "src", "src_port"), ("dst", "dst", "dst_port")] {
        if !out.columns.contains_key(col) {
            let end = if let Some(h) = field(&format!("{side}_host")) {
                Some(format!("{h}/32"))
            } else if field(&format!("{side}_any")).is_some() {
                Some("any".to_string())
            } else if let Some(net) = field(&format!("{side}_network")) {
                let wild = field(&format!("{side}_wildcard")).unwrap_or_default();
                Some(match wildcard_len(&wild) {
                    Some(len) => format!("{net}/{len}"),
                    None => format!("{net} {wild}"),
                })
            } else {
                field(&format!("{side}_network_object_group_name"))
                    .map(|g| format!("object-group {g}"))
            };
            if let Some(e) = end {
                out.columns.insert(col.into(), e);
            }
        }
        if !out.columns.contains_key(port_col) {
            if let Some(op) = field(&format!("{side}_port_match")) {
                let spec = match (
                    field(&format!("{side}_port_range_start")),
                    field(&format!("{side}_port_range_end")),
                ) {
                    (Some(a), Some(b)) => format!("{op} {a} {b}"),
                    _ => format!(
                        "{op} {}",
                        field(&format!("{side}_port")).unwrap_or_default()
                    )
                    .trim()
                    .to_string(),
                };
                out.columns.insert(port_col.into(), spec);
            }
        }
    }
}

/// `0.0.0.255` → 24; a wildcard that is not contiguous has no length.
pub(crate) fn wildcard_len(w: &str) -> Option<u32> {
    let ip: std::net::Ipv4Addr = w.trim().parse().ok()?;
    let host_bits = u32::from(ip);
    (host_bits.wrapping_add(1) & host_bits == 0).then(|| 32 - host_bits.count_ones())
}

/// PAN-OS's `show running security-policy` and `show running nat-policy`
/// print each rule as `"<name>; index: <n>" { … }`, a list as `[ a b ]`,
/// and a service as `application/protocol/source-port/destination-port`
/// (`0:` before it in a NAT rule). The name and its position are split,
/// lists become comma-separated, and a service becomes `protocol/port` with
/// the applications kept beside it, so a rule reads like every other
/// vendor's. A row without the `; index:` form is left alone.
fn panos_rule_fixups(table: &str, out: &mut Normalised) {
    let at = if table == "fw_policy" { "name" } else { "seq" };
    let Some(raw) = out.columns.get(at).cloned() else {
        return;
    };
    let Some((name, index)) = raw.trim().trim_matches('"').rsplit_once("; index: ") else {
        return;
    };
    let (name, index) = (name.to_string(), index.trim().to_string());
    out.columns.insert("seq".into(), index);
    if table == "fw_policy" {
        out.columns.insert("name".into(), name);
    } else {
        out.extra.insert("name".into(), Value::String(name));
    }
    for c in [
        "src_zones",
        "dst_zones",
        "src_addr",
        "dst_addr",
        "orig_src",
        "orig_dst",
        "in_zone_if",
        "out_zone_if",
    ] {
        if let Some(v) = out.columns.get(c) {
            let v = pan_list(v).join(", ");
            out.columns.insert(c.into(), v);
        }
    }
    if table == "fw_policy" {
        if let Some(list) = out.extra.get("application_service").map(scalar) {
            let entries = pan_list(&list);
            let mut services: Vec<String> = entries.iter().map(|e| pan_service(e, true)).collect();
            services.dedup();
            // An application is the first of an entry's four parts; an
            // entry that is one name (a service object) names none.
            let apps: Vec<&str> = entries
                .iter()
                .filter(|e| e.split('/').count() == 4)
                .filter_map(|e| e.split('/').next())
                .filter(|a| !a.is_empty() && *a != "any")
                .collect();
            out.columns.insert("services".into(), services.join(", "));
            if !apps.is_empty() {
                out.extra
                    .insert("applications".into(), Value::String(apps.join(", ")));
            }
        }
    } else {
        if let Some(v) = out.columns.get("service") {
            let v = pan_service(v, false);
            out.columns.insert("service".into(), v);
        }
        if let Some(t) = out.extra.get("translate_to").map(scalar) {
            // `dst: 172.20.60.10`, `src: 203.0.113.13 (static-ip)`.
            for (prefix, column) in [("dst:", "trans_dst"), ("src:", "trans_src")] {
                if let Some(rest) = t.trim().strip_prefix(prefix) {
                    if let Some(addr) = rest.split_whitespace().next() {
                        out.columns.insert(column.into(), addr.to_string());
                    }
                }
            }
        }
    }
}

/// `[ a b ]` or `a` as its items.
fn pan_list(v: &str) -> Vec<String> {
    v.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

/// `ssl/tcp/any/443` → `tcp/443`; `0:tcp/any/443` → `tcp/443`;
/// `0:any/any/any` → `any`; a protocol
/// with any port is the protocol alone. With `keep_source`, a source port
/// other than `any` follows as `source <ports>`: `any/udp/514/514` →
/// `udp/514 source 514`. Any other form is kept as written.
fn pan_service(s: &str, keep_source: bool) -> String {
    let s = s.trim();
    let s = match s.split_once(':') {
        Some((n, rest)) if n.chars().all(|c| c.is_ascii_digit()) => rest,
        _ => s,
    };
    let parts: Vec<&str> = s.split('/').collect();
    // A security rule's entries name the application first; a NAT rule's do not.
    let (proto, source, port) = match parts[..] {
        [_, proto, source, port] | [proto, source, port] => (proto, source, port),
        _ => return s.to_string(),
    };
    let service = match (proto, port) {
        ("any", _) => return "any".into(),
        (p, "any") => p.to_string(),
        (p, port) => format!("{p}/{port}"),
    };
    match source.trim() {
        src if keep_source && !src.is_empty() && src != "any" => format!("{service} source {src}"),
        _ => service,
    }
}

/// One parsed row into one table. Columns take the first synonym present
/// and non-empty; every other key is kept in `extra`.
pub fn normalise(table: &str, row: &Value) -> Normalised {
    let mut out = Normalised {
        table: table.to_string(),
        columns: BTreeMap::new(),
        extra: Map::new(),
    };
    let Some(obj) = row.as_object() else {
        out.extra.insert("value".into(), row.clone());
        return out;
    };
    let canonical: BTreeMap<String, &Value> = obj.iter().map(|(k, v)| (canon(k), v)).collect();
    let mut used = std::collections::BTreeSet::new();
    for (column, names) in synonyms(table) {
        for name in *names {
            if let Some(v) = canonical.get(*name) {
                let s = scalar(v);
                if !s.is_empty() {
                    // `disabled: yes` is a rule that is off.
                    let s = if *column == "enabled" && *name == "disabled" {
                        flipped(&s)
                    } else {
                        s
                    };
                    out.columns.insert((*column).to_string(), s);
                    used.insert((*name).to_string());
                    break;
                }
            }
        }
    }
    for (k, v) in &canonical {
        if !used.contains(k) {
            out.extra.insert(k.clone(), (*v).clone());
        }
    }
    if table == "neighbor" {
        lldp_port_fixup(&mut out, &canonical);
    }
    if table == "device" {
        described_model(&mut out);
    }
    if table == "interface" {
        err_disabled_fixup(&mut out);
    }
    if table == "acl" {
        acl_fixups(&mut out, &canonical);
    }
    if table == "fw_policy" || table == "nat_rule" {
        panos_rule_fixups(table, &mut out);
    }
    if table == "route" {
        panos_route_origin(&mut out.columns, &out.extra);
        route_fixups(&mut out.columns);
        linux_route_fixups(&mut out.columns, &out.extra);
    }
    if table == "fib" {
        route_fixups(&mut out.columns);
        fib_fixups(&mut out.columns);
        linux_route_fixups(&mut out.columns, &out.extra);
    }
    out
}

/// A Palo Alto's routing table says how it learned a route in flags beside
/// it (`A S`, active and static; `A?B`), and in no column of its own: the
/// protocol, from the legend the table prints. Flags of any other alphabet
/// are another device's and say nothing here.
fn panos_route_origin(c: &mut BTreeMap<String, String>, extra: &Map<String, Value>) {
    if c.contains_key("proto") {
        return;
    }
    let Some(flags) = extra.get("flags").and_then(Value::as_str) else {
        return;
    };
    let words: Vec<&str> = flags.split_whitespace().collect();
    let known = |w: &&str| {
        matches!(
            *w,
            "A" | "?"
                | "A?"
                | "C"
                | "H"
                | "S"
                | "~"
                | "R"
                | "O"
                | "Oi"
                | "Oo"
                | "O1"
                | "O2"
                | "B"
                | "E"
                | "M"
        ) || w.strip_prefix("A?").is_some_and(|o| {
            matches!(
                o,
                "C" | "H" | "S" | "R" | "B" | "O" | "Oi" | "Oo" | "O1" | "O2"
            )
        })
    };
    if words.is_empty() || !words.iter().all(known) {
        return;
    }
    let origin = words.iter().find_map(|w| match w.trim_start_matches("A?") {
        "C" => Some("connected"),
        "H" => Some("local"),
        "S" => Some("static"),
        "R" => Some("rip"),
        "O" | "Oi" | "Oo" | "O1" | "O2" => Some("ospf"),
        "B" => Some("bgp"),
        _ => None,
    });
    if let Some(p) = origin {
        c.insert("proto".into(), p.into());
    }
}

/// A small business switch names its model in its system description alone
/// (`SG300-28 28-Port Gigabit Managed Switch`). Only on the row that is the
/// system's own, with its name and its MAC address: an inventory describes
/// parts.
fn described_model(out: &mut Normalised) {
    let own = out.columns.contains_key("hostname") && out.columns.contains_key("base_mac");
    if out.columns.contains_key("model") || !own {
        return;
    }
    let model = out
        .extra
        .get("description")
        .and_then(Value::as_str)
        .and_then(corelens_discover::model::model_named);
    if let Some(m) = model {
        out.columns.insert("model".into(), m);
    }
}

/// AOS-CX lists next hops and exit interfaces together (`via
/// 172.25.0.189` and `via vlan3564` are one field), its protocol once per
/// next hop, and distance with metric as `[20/0]`. Addresses go to
/// `next_hop`, names stay in `interface`, a repeated protocol is said once,
/// and the bracket pair fills `ad` and `metric`.
fn route_fixups(c: &mut BTreeMap<String, String>) {
    if !c.contains_key("next_hop") {
        if let Some(list) = c.get("interface").cloned() {
            let items: Vec<&str> = list
                .split(',')
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .collect();
            let (hops, names): (Vec<&str>, Vec<&str>) = items
                .iter()
                .partition(|x| x.parse::<std::net::IpAddr>().is_ok());
            if !hops.is_empty() {
                c.insert("next_hop".into(), hops.join(", "));
                if names.is_empty() {
                    c.remove("interface");
                } else {
                    c.insert("interface".into(), names.join(", "));
                }
            }
        }
    }
    if let Some(p) = c.get("proto").cloned() {
        let mut words: Vec<&str> = p
            .split(',')
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .collect();
        words.dedup();
        if words.len() == 1 {
            c.insert("proto".into(), words[0].to_string());
        }
    }
    if !c.contains_key("ad") {
        if let Some(m) = c.get("metric").cloned() {
            let first = m.split(',').next().unwrap_or("").trim();
            if let Some((a, z)) = first
                .strip_prefix('[')
                .and_then(|x| x.strip_suffix(']'))
                .and_then(|x| x.split_once('/'))
            {
                c.insert("ad".into(), a.trim().to_string());
                c.insert("metric".into(), z.trim().to_string());
            }
        }
    }
}

/// A forwarding table says where a packet goes in its own words —
/// CEF's `attached`, `receive`, `drop`, `no route`; NX-OS's `Attached`,
/// `Receive`, `Drop`; Junos's `ucst`, `locl`, `rjct`, `dscd`; a kernel's
/// `unreachable`. Those become the RIB's vocabulary: a connected or local
/// prefix, a Null0 interface, or a next hop kept as it is.
fn fib_fixups(c: &mut BTreeMap<String, String>) {
    let mut proto = c.get("proto").cloned().unwrap_or_default();
    let mut null = false;
    let mut hops: Vec<String> = Vec::new();
    if let Some(nh) = c.get("next_hop").cloned() {
        for h in nh.split(',').map(str::trim).filter(|h| !h.is_empty()) {
            match h.to_ascii_lowercase().as_str() {
                "attached" | "connected" | "direct" => {
                    if proto.is_empty() {
                        proto = "connected".into();
                    }
                }
                "receive" | "local" | "locl" | "identity" => {
                    if proto.is_empty() {
                        proto = "local".into();
                    }
                }
                "drop" | "discard" | "no route" | "noroute" | "null" | "null0" | "rjct"
                | "dscd" | "blackhole" | "unreachable" | "broadcast" | "bcst" | "mcst" | "mdsc" => {
                    null = true
                }
                _ => hops.push(h.to_string()),
            }
        }
    }
    if let Some(adj) = c.get("adjacency").map(|a| a.to_ascii_lowercase()) {
        match adj.as_str() {
            "locl" | "receive" | "local" => {
                if proto.is_empty() {
                    proto = "local".into();
                }
            }
            "intf" | "attached" | "connected" => {
                if proto.is_empty() {
                    proto = "connected".into();
                }
            }
            "rjct" | "dscd" | "drop" | "discard" | "unreachable" => null = true,
            _ => {}
        }
    }
    let hops: Vec<String> = hops
        .into_iter()
        .filter(|h| {
            h.parse::<std::net::IpAddr>()
                .map(|a| !a.is_unspecified())
                .unwrap_or(false)
                || h.contains('%')
        })
        .collect();
    if hops.is_empty() {
        c.remove("next_hop");
    } else {
        c.insert("next_hop".into(), hops.join(", "));
    }
    if null && !c.contains_key("interface") {
        c.insert("interface".into(), "Null0".into());
    }
    if !proto.is_empty() {
        c.insert("proto".into(), proto);
    }
}

/// Iproute2's words. `scope: link` with no gateway is a connected
/// subnet, `type: local` the box's own address, `type: unreachable` /
/// `blackhole` / `prohibit` a drop — none of which the `protocol` column
/// (`kernel`, `boot`) says.
///
/// A route with several next hops has no gateway and no device of its own:
/// they are a list, `nexthops`, and are joined here in their order, the
/// gateways into the next hop and the devices into the interface. Left in
/// the list, the route was stored with no next hop at all.
fn linux_route_fixups(c: &mut BTreeMap<String, String>, extra: &Map<String, Value>) {
    if let Some(hops) = extra.get("nexthops").and_then(Value::as_array) {
        let said = |field: &str| {
            hops.iter()
                .filter_map(|h| h.get(field).and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join(", ")
        };
        for (column, field) in [("next_hop", "gateway"), ("interface", "dev")] {
            let joined = said(field);
            if !c.contains_key(column) && !joined.is_empty() {
                c.insert(column.into(), joined);
            }
        }
    }
    let word = |k: &str| {
        extra
            .get(k)
            .and_then(Value::as_str)
            .map(|v| v.to_ascii_lowercase())
            .unwrap_or_default()
    };
    let proto = c.get("proto").cloned().unwrap_or_default();
    let plain = proto.is_empty() || matches!(proto.as_str(), "kernel" | "boot" | "static" | "dhcp");
    match word("type").as_str() {
        "local" => {
            if plain {
                c.insert("proto".into(), "local".into());
            }
        }
        "unreachable" | "blackhole" | "prohibit" => {
            c.entry("interface".into())
                .or_insert_with(|| "Null0".into());
        }
        _ => {
            if word("scope") == "link" && !c.contains_key("next_hop") && plain {
                c.insert("proto".into(), "connected".into());
            }
        }
    }
}

/// An interface's secondary addresses arrive as a list beside its first
/// address (AOS-CX `show interface` prints `IPv4 address 192.0.2.5/30
/// secondary` under the first, each with its own length). An address is a
/// row, so each is a row of its own on that interface, marked secondary.
fn with_secondary_addresses(row: &Value) -> Vec<Value> {
    let Some(o) = row.as_object() else {
        return vec![row.clone()];
    };
    let Some((list_key, list)) = o
        .iter()
        .find(|(k, v)| canon(k) == "secondary_ip_address" && v.is_array())
    else {
        return vec![row.clone()];
    };
    let first_key = o
        .keys()
        .find(|k| canon(k) == "ip_address")
        .cloned()
        .unwrap_or_else(|| "ip_address".to_string());
    let mut out = vec![row.clone()];
    for address in list
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|a| !a.is_empty())
    {
        let mut another = o.clone();
        another.remove(list_key);
        another.insert(first_key.clone(), json!(address));
        another.insert("secondary".into(), json!(true));
        out.push(Value::Object(another));
    }
    out
}

/// IOS `show ip interface` names an interface's inbound and outbound
/// access lists on one row; a binding is one list in one direction, so each
/// list that is set is a row of its own, and an interface with neither set
/// is none. A row that names no such list (an ASA `access-group`) is
/// already one binding.
fn interface_acl_bindings(row: &Value) -> Vec<Value> {
    let Some(o) = row.as_object() else {
        return vec![row.clone()];
    };
    let get = |k: &str| {
        o.iter()
            .find(|(key, _)| canon(key) == k)
            .map(|(_, v)| scalar(v))
    };
    if get("inbound_acl").is_none() && get("outgoing_acl").is_none() {
        return vec![row.clone()];
    }
    let interface = get("interface").unwrap_or_default();
    [("inbound_acl", "in"), ("outgoing_acl", "out")]
        .into_iter()
        .filter_map(|(k, direction)| {
            let acl = get(k)?.trim().to_string();
            (!acl.is_empty() && !acl.eq_ignore_ascii_case("not set")).then(|| serde_json::json!({"access_list": acl, "interface": interface, "direction": direction}))
        })
        .collect()
}

/// The key a reader's row names its one table by.
pub const TABLE_KEY: &str = "_table";

/// The rows of one answer that belong in `table`. A reader whose one reply
/// holds facts of two kinds (a Junos firewall configuration: its filters'
/// terms, and the terms that steer traffic into another instance) names
/// each row's table in `_table`; such a row goes only there, without the
/// name. A row that names none goes into every table the command feeds.
/// `None` when no row names a table, so the rows are used as they are.
fn rows_for_table(table: &str, rows: &[Value]) -> Option<Vec<Value>> {
    if !rows.iter().any(|r| r.get(TABLE_KEY).is_some()) {
        return None;
    }
    Some(
        rows.iter()
            .filter_map(|r| match r.get(TABLE_KEY).and_then(Value::as_str) {
                None => Some(r.clone()),
                Some(t) if t == table => {
                    let mut r = r.clone();
                    if let Some(o) = r.as_object_mut() {
                        o.remove(TABLE_KEY);
                    }
                    Some(r)
                }
                Some(_) => None,
            })
            .collect(),
    )
}

/// A wireless client a controller's station list gives with a BSSID of the
/// AP it is on (`ap_bssid`) and no AP serial: the serial of the `ap` row
/// with the radio whose base BSSID (`radio_bssids`) the BSSID lies nearest
/// above. A FortiGate's station list numbers its APs as its AP list does
/// not; the BSSIDs are what the two share.
fn access_points_by_bssid<S>(rows: &mut [(S, Normalised)]) {
    let radios: Vec<(String, String)> = rows
        .iter()
        .filter(|(_, n)| n.table == "ap")
        .flat_map(|(_, n)| {
            let serial = n.extra.get("serial").and_then(Value::as_str);
            n.extra
                .get("radio_bssids")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter_map(move |b| Some((serial?.to_string(), b.to_string())))
        })
        .collect();
    if radios.is_empty() {
        return;
    }
    for (_, n) in rows.iter_mut().filter(|(_, n)| n.table == "endpoint") {
        if n.extra.contains_key("ap_serial") {
            continue;
        }
        let Some(bssid) = n.extra.get("ap_bssid").and_then(Value::as_str) else {
            continue;
        };
        let nearest = radios
            .iter()
            .filter_map(|(serial, base)| {
                corelens_discover::fortigate_wifi::bssid_offset(base, bssid).map(|d| (d, serial))
            })
            .min_by_key(|(d, _)| *d)
            .map(|(_, serial)| serial.clone());
        if let Some(serial) = nearest {
            n.extra.insert("ap_serial".into(), Value::String(serial));
        }
    }
}

/// A counter's packets and bytes, summed over its copies, and the command
/// that gave them.
struct Counted {
    packets: Option<u64>,
    bytes: Option<u64>,
    from: String,
}

/// One device's rows once every command it was asked has answered, each
/// with where it came from: what one command's rows complete in another's
/// is joined here, before they are kept. `step_of` names a row's command.
///
/// Junos counts a filter's packets by the counter a term names (`then
/// count <name>`), and `show firewall` gives them by counter, not by term.
/// A counter one term counts into becomes that term's hits (and bytes),
/// saying which command they came from, and is no row of its own. One
/// that several terms share is none of theirs alone: each keeps the total
/// as `counter_hits`, with the terms it shares it with. An
/// `interface-specific` filter is counted per interface, as `<filter>-
/// <unit>-i|o` with counters `<counter>-<unit>-i|o`; those copies add up.
/// A counter no term names (a filter the configuration read did not hold)
/// is kept as it came. `show firewall` names no family, so one filter
/// name in `inet` and `inet6` counting into one counter name is a counter
/// those terms share, the other family's term named with its family.
pub fn across_commands<S>(rows: &mut Vec<(S, Normalised)>, step_of: impl Fn(&S) -> &str) {
    access_points_by_bssid(rows);
    let is_counter = |n: &Normalised| {
        n.table == "acl" && n.columns.get("type").map(String::as_str) == Some("counter")
    };
    let counter_of = |n: &Normalised| {
        n.extra
            .get("counter")
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    // Each term that counts: (filter, counter) → the rows' places.
    let mut terms: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    for (i, (_, n)) in rows.iter().enumerate() {
        if n.table == "acl" && !is_counter(n) {
            if let (Some(f), Some(c)) = (n.columns.get("name"), counter_of(n)) {
                terms.entry((f.clone(), c)).or_default().push(i);
            }
        }
    }
    if terms.is_empty() {
        return;
    }
    let filters: std::collections::BTreeSet<&str> = terms.keys().map(|(f, _)| f.as_str()).collect();
    // A counter row's filter and counter as the configuration names them.
    let named = |filter: &str, counter: &str| -> Option<(String, String)> {
        if filters.contains(filter) {
            return Some((filter.to_string(), counter.to_string()));
        }
        let base = filters
            .iter()
            .filter(|f| {
                filter.len() > f.len() + 3
                    && filter.starts_with(**f)
                    && filter.as_bytes()[f.len()] == b'-'
            })
            .max_by_key(|f| f.len())?;
        let suffix = &filter[base.len()..];
        (suffix.ends_with("-i") || suffix.ends_with("-o")).then_some(())?;
        Some((base.to_string(), counter.strip_suffix(suffix)?.to_string()))
    };
    let num = |v: Option<&str>| v.and_then(|s| s.trim().parse::<u64>().ok());
    let add = |sum: &mut Option<u64>, v: Option<u64>| {
        if let Some(v) = v {
            *sum = Some(sum.unwrap_or(0) + v);
        }
    };
    let mut counted: BTreeMap<(String, String), Counted> = BTreeMap::new();
    let mut joined = vec![false; rows.len()];
    for (i, (s, n)) in rows.iter().enumerate() {
        if !is_counter(n) {
            continue;
        }
        let (Some(f), Some(c)) = (n.columns.get("name"), counter_of(n)) else {
            continue;
        };
        let Some(key) = named(f, &c).filter(|k| terms.contains_key(k)) else {
            continue;
        };
        let e = counted.entry(key).or_insert_with(|| Counted {
            packets: None,
            bytes: None,
            from: step_of(s).to_string(),
        });
        add(
            &mut e.packets,
            num(n.columns.get("hits").map(String::as_str)),
        );
        add(
            &mut e.bytes,
            num(n.extra.get("bytes").and_then(Value::as_str)),
        );
        joined[i] = true;
    }
    for (key, c) in counted {
        let at = &terms[&key];
        for &i in at {
            // A term of another family (one filter name in `inet` and
            // `inet6`) is named with its family, since its name may be this one's.
            let family = rows[i].1.columns.get("type").cloned();
            let others: Vec<String> = at
                .iter()
                .filter(|&&j| j != i)
                .filter_map(|&j| {
                    let other = &rows[j].1;
                    let seq = other.columns.get("seq")?;
                    Some(match other.columns.get("type") {
                        Some(t) if Some(t) != family.as_ref() => format!("{seq} ({t})"),
                        _ => seq.clone(),
                    })
                })
                .collect();
            let n = &mut rows[i].1;
            if others.is_empty() {
                if let Some(p) = c.packets {
                    n.columns.insert("hits".into(), p.to_string());
                }
                if let Some(b) = c.bytes {
                    n.extra.insert("bytes".into(), json!(b.to_string()));
                }
            } else {
                if let Some(p) = c.packets {
                    n.extra.insert("counter_hits".into(), json!(p.to_string()));
                }
                if let Some(b) = c.bytes {
                    n.extra.insert("counter_bytes".into(), json!(b.to_string()));
                }
                n.extra
                    .insert("counter_shared_with".into(), json!(others.join(", ")));
            }
            n.extra.insert("hits_from".into(), json!(c.from));
        }
    }
    let mut i = 0;
    rows.retain(|_| {
        i += 1;
        !joined[i - 1]
    });
}

/// Every row of one answer into every table the command feeds.
pub fn normalise_all(feeds: &[String], rows: &[Value]) -> Vec<Normalised> {
    let mut out = Vec::new();
    for table in feeds {
        if table == "raw_config" || table == "path_probe" {
            continue;
        }
        let routed = rows_for_table(table, rows);
        let rows = routed.as_deref().unwrap_or(rows);
        let split: Vec<Value>;
        let rows = if table == "fw_binding" {
            split = rows.iter().flat_map(interface_acl_bindings).collect();
            &split[..]
        } else if table == "ip_address" {
            split = rows.iter().flat_map(with_secondary_addresses).collect();
            &split[..]
        } else {
            rows
        };
        let rows: Vec<Normalised> = rows.iter().map(|row| normalise(table, row)).collect();
        // An access list's header line is a row of its own in the IOS
        // template; where the list has rules it says nothing they do not.
        let with_rules: std::collections::BTreeSet<String> = rows
            .iter()
            .filter(|n| n.table == "acl" && n.columns.contains_key("seq"))
            .filter_map(|n| n.columns.get("name").cloned())
            .collect();
        out.extend(rows.into_iter().filter(|n| {
            n.table != "acl"
                || n.columns.contains_key("seq")
                || !n
                    .columns
                    .get("name")
                    .is_some_and(|name| with_rules.contains(name))
        }));
    }
    out
}

/// The `protocol` of the one row a device that says it runs no spanning tree
/// gives: a reply with no tree in it is otherwise the same as none at all,
/// and whether nothing blocks a port or nobody asked is not the same thing.
pub const NO_SPANNING_TREE: &str = "none";

/// The rows a reply gives, from where the parser left them: a structured
/// reply (`json`, `xml`) arrives as one wrapped document and is unwrapped
/// here; everything else is rows already. A reply that says spanning tree is
/// not running is a row saying so.
pub fn rows_of(parser: &str, outcome: &crate::run::CommandOutcome) -> Vec<Value> {
    let rows = parsed_rows(parser, outcome);
    // Only a command that is asked for its trees stores the row: it names
    // the table it belongs to.
    if (rows.is_empty() || parser == "json")
        && corelens_discover::stp::says_it_runs_none(&outcome.raw)
    {
        return vec![json!({ TABLE_KEY: "stp", "protocol": NO_SPANNING_TREE })];
    }
    rows
}

fn parsed_rows(parser: &str, outcome: &crate::run::CommandOutcome) -> Vec<Value> {
    match parser {
        "json" => outcome
            .rows
            .first()
            .and_then(|r| r.get("json"))
            .map(rows_from_json)
            .unwrap_or_else(|| outcome.rows.clone()),
        // A reply that is not XML (a CLI answering in text) is no facts.
        "xml" => match outcome
            .rows
            .first()
            .and_then(|r| r.get("xml"))
            .and_then(Value::as_str)
        {
            Some(x) => rows_from_xml(x).unwrap_or_default(),
            None => outcome.rows.clone(),
        },
        _ => outcome.rows.clone(),
    }
}

/// A row read inside a context. A VRF's routes carry its name. A
/// FortiGate VDOM or an ASA security context is a routing domain of its own,
/// so its routing rows are kept apart as a VRF of that name too, and every
/// row remembers where it was read, so a live check asks inside the same one.
pub fn tag_context(kind: &str, name: &str, n: &mut Normalised) {
    // A step asked about one AAA server: its rows are that server's.
    if let Some((_, proto)) = crate::run::SERVER_KINDS.iter().find(|(k, _)| *k == kind) {
        if n.table == "aaa_server" {
            n.columns
                .entry("address".into())
                .or_insert_with(|| name.to_string());
            n.columns
                .entry("proto".into())
                .or_insert_with(|| proto.to_string());
        }
        return;
    }
    // A step asked about one thing the device listed (a NIC): the name is
    // a word in the command, no context the rows were read inside.
    if crate::run::is_item_kind(kind) {
        return;
    }
    let routed = n.table == "route"
        || n.table == "fib"
        || n.table == "arp"
        || n.table == "routing_neighbor"
        || n.table == "ip_address";
    if kind == "vrf" && !n.columns.contains_key("vrf") && routed {
        n.columns.insert("vrf".into(), name.to_string());
    }
    if kind != "vrf" && kind != "instance" {
        n.extra.insert(
            "_context".into(),
            serde_json::json!(format!("{kind}:{name}")),
        );
        if (kind == "vdom" || kind == "context") && !n.columns.contains_key("vrf") && routed {
            n.columns.insert("vrf".into(), name.to_string());
        }
    }
}

/// One step's rows as the collection stores them: normalised into every
/// table the step feeds, tagged with the context it ran in, and a
/// neighbour or routing row given the protocol its command names. The app
/// and the lab harness both store through this.
pub fn rows_for_step(step: &corelens_catalog::Step, rows: &[Value]) -> Vec<Normalised> {
    let mut out = Vec::new();
    // An inventory names each item it lists (`Chassis`, `Switch 1`, `module
    // 0/RSP0/CPU0`), never the device itself. The name is kept as the
    // item's: it says which row is the chassis, which is not always the
    // first.
    let inventory = step
        .cmd
        .split_whitespace()
        .collect::<Vec<_>>()
        .windows(2)
        .any(|w| w == ["show", "inventory"]);
    for mut n in normalise_all(&step.feeds, rows) {
        if inventory && n.table == "device" {
            if let Some(item) = n.columns.remove("hostname") {
                n.extra.insert("inventory_item".into(), Value::String(item));
            }
        }
        if let Some((kind, name)) = &step.context {
            tag_context(kind, name, &mut n);
        }
        if n.table == "neighbor" && !n.columns.contains_key("proto") {
            let proto = if step.cmd.contains("cdp") {
                "cdp"
            } else if step.cmd.contains("lldp") {
                "lldp"
            } else {
                "api"
            };
            n.columns.insert("proto".into(), proto.into());
        }
        if (n.table == "routing_neighbor" || n.table == "fhrp") && !n.columns.contains_key("proto")
        {
            for p in [
                "ospf", "eigrp", "bgp", "isis", "rip", "standby", "hsrp", "vrrp", "glbp", "magp",
                "ldp", "omp",
            ] {
                if step.cmd.contains(p) {
                    n.columns.insert(
                        "proto".into(),
                        if p == "standby" {
                            "hsrp".into()
                        } else {
                            p.into()
                        },
                    );
                    break;
                }
            }
        }
        out.push(n);
    }
    out
}

// ------------------------------------------------------------ structured

/// Rows out of a platform's own JSON. NX-OS wraps tables as
/// `TABLE_x: { ROW_x: [..] }` (or a single object); EOS answers an object
/// whose values are objects keyed by name; a plain list of objects is rows
/// already. The key an object was under becomes `name` when the row has none.
pub fn rows_from_json(value: &Value) -> Vec<Value> {
    let stp = eos_stp_rows(value);
    if !stp.is_empty() {
        return stp;
    }
    if let Some(rows) = eos_lldp_neighbors(value) {
        return rows;
    }
    if let Some(rows) = eos_port_channels(value) {
        return rows;
    }
    // EOS `show mac address-table`: the rows are the unicast table's
    // entries, one object down, beside a multicast table and a list of
    // VLANs that learn nothing, neither of which is a row.
    if let Some(entries) = value
        .pointer("/unicastTable/tableEntries")
        .and_then(Value::as_array)
    {
        let mut out = Vec::new();
        collect_json(&Value::Array(entries.clone()), None, &mut out, 0);
        return out;
    }
    let mut out = Vec::new();
    collect_json(value, None, &mut out, 0);
    let partners = eos_lacp_partners(value);
    if !partners.is_empty() {
        for r in &mut out {
            if let Value::Object(o) = r {
                o.insert(TABLE_KEY.into(), Value::String("lag".into()));
            }
        }
        out.extend(partners);
        return out;
    }
    if out.is_empty() {
        if let Value::Object(o) = value {
            out.push(Value::Object(o.clone()));
        }
    }
    out
}

/// A JSON leaf as text: a string trimmed, a number as written.
fn json_text(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// A MAC that is one: all zeros is a redacted or unset address.
fn real_mac(m: Option<String>) -> Option<String> {
    m.filter(|m| m.chars().any(|c| c.is_ascii_hexdigit() && c != '0'))
}

/// A spanning-tree port ID as `priority.number`, the way IOS prints it.
fn stp_port_id(priority: Option<String>, number: Option<String>) -> Option<String> {
    match (priority, number) {
        (Some(p), Some(n)) => Some(format!("{p}.{n}")),
        (None, Some(n)) => Some(n),
        _ => None,
    }
}

/// EOS `show spanning-tree` and `show spanning-tree detail` in JSON:
/// `spanningTreeInstances.<instance>` (`spanningTreeMstInstances` for the
/// `mst` forms) holds the bridge's own `bridge`, the `rootBridge`, the
/// `rootPort`, and `interfaces.<port>`: the port's own `priority` and
/// `portNumber`, its role, state and cost, and under `detail` the
/// designated bridge and port it hears. One row per instance and port,
/// each with the instance's bridge and root; an instance without ports is
/// one row of those. Laid out after a published cEOS-lab capture and a
/// DCS-7050TX-64 recording of `show spanning-tree detail`. A port's own
/// priority is kept as `port_priority`, never as the bridge's. Empty for
/// any other document.
fn eos_stp_rows(value: &Value) -> Vec<Value> {
    let Some(instances) = ["spanningTreeInstances", "spanningTreeMstInstances"]
        .iter()
        .find_map(|k| value.get(*k))
        .and_then(Value::as_object)
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (instance, body) in instances {
        let mut common = Map::new();
        common.insert("instance".into(), json!(instance));
        let put = |m: &mut Map<String, Value>, k: &str, v: Option<String>| {
            if let Some(v) = v {
                m.insert(k.into(), json!(v));
            }
        };
        put(&mut common, "protocol", json_text(body.get("protocol")));
        put(
            &mut common,
            "bridge_mac",
            real_mac(json_text(body.pointer("/bridge/macAddress"))),
        );
        put(
            &mut common,
            "bridge_priority",
            json_text(body.pointer("/bridge/priority")),
        );
        put(
            &mut common,
            "root_bridge",
            real_mac(json_text(body.pointer("/rootBridge/macAddress"))),
        );
        put(
            &mut common,
            "root_bridge_priority",
            json_text(body.pointer("/rootBridge/priority")),
        );
        put(
            &mut common,
            "root_port",
            json_text(body.pointer("/rootPort/interface")),
        );
        let ports = body.get("interfaces").and_then(Value::as_object);
        if ports.is_none_or(|p| p.is_empty()) {
            out.push(Value::Object(common));
            continue;
        }
        for (port, p) in ports.into_iter().flatten() {
            let mut row = common.clone();
            row.insert("interface".into(), json!(port));
            put(&mut row, "role", json_text(p.get("role")));
            put(&mut row, "state", json_text(p.get("state")));
            put(&mut row, "cost", json_text(p.get("cost")));
            put(&mut row, "port_priority", json_text(p.get("priority")));
            put(
                &mut row,
                "port_id",
                stp_port_id(json_text(p.get("priority")), json_text(p.get("portNumber"))),
            );
            put(
                &mut row,
                "designated_bridge_mac",
                real_mac(json_text(p.pointer("/detail/designatedBridgeAddress"))),
            );
            put(
                &mut row,
                "designated_bridge_priority",
                json_text(p.pointer("/detail/designatedBridgePriority")),
            );
            put(
                &mut row,
                "designated_port_id",
                stp_port_id(
                    json_text(p.pointer("/detail/designatedPortPriority")),
                    json_text(p.pointer("/detail/designatedPortNumber")),
                ),
            );
            out.push(Value::Object(row));
        }
    }
    out
}

/// EOS `show port-channel summary` and `show port-channel` in JSON:
/// `portChannels.<bundle>` with its member ports as the keys of
/// `activePorts` and `inactivePorts`. One row per bundle, its members
/// joined. Layout as in ANTA's test data. `None` for any other document,
/// `show lacp neighbor`'s `portChannels.<bundle>.interfaces` among them.
fn eos_port_channels(value: &Value) -> Option<Vec<Value>> {
    let bundles = value.get("portChannels")?.as_object()?;
    if bundles.is_empty()
        || !bundles
            .values()
            .all(|b| b.get("activePorts").is_some() || b.get("inactivePorts").is_some())
    {
        return None;
    }
    let mut out = Vec::new();
    for (name, b) in bundles {
        let members: Vec<&String> = ["activePorts", "inactivePorts"]
            .iter()
            .filter_map(|k| b.get(*k).and_then(Value::as_object))
            .flat_map(|m| m.keys())
            .collect();
        let mut row = Map::new();
        row.insert("bundle_name".into(), json!(name));
        if let Some(p) = json_text(b.get("protocol")) {
            row.insert("protocol".into(), json!(p));
        }
        if let Some(f) = json_text(b.get("flags")) {
            row.insert("flags".into(), json!(f));
        }
        let mut names: Vec<&str> = members.iter().map(|m| m.as_str()).collect();
        names.sort();
        names.dedup();
        row.insert("members".into(), json!(names.join(", ")));
        out.push(Value::Object(row));
    }
    Some(out)
}

/// EOS `show lldp neighbors detail` in JSON: `lldpNeighbors.<port>` holds
/// `lldpNeighborInfo`, a list of the neighbours heard on that port, each
/// with its chassis, name, description, capabilities (each a name with
/// whether it is enabled), management addresses and, under
/// `neighborInterfaceInfo`, its port: an interface name in double quotes,
/// or a MAC. One neighbour row each; a port that hears nobody is none.
/// Layout as in NAPALM's EOS test data. `None` for any other document.
fn eos_lldp_neighbors(value: &Value) -> Option<Vec<Value>> {
    let ports = value.get("lldpNeighbors")?.as_object()?;
    if !ports.values().all(|p| p.get("lldpNeighborInfo").is_some()) {
        return None;
    }
    let mut out = Vec::new();
    for (local, p) in ports {
        for n in p
            .get("lldpNeighborInfo")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let mut row = Map::new();
            row.insert("local_interface".into(), json!(local));
            row.insert("proto".into(), json!("lldp"));
            let mut put = |k: &str, v: Option<String>| {
                if let Some(v) = v {
                    row.insert(k.into(), json!(v));
                }
            };
            put("system_name", json_text(n.get("systemName")));
            put("chassis_id", json_text(n.get("chassisId")));
            put("system_description", json_text(n.get("systemDescription")));
            put(
                "remote_port_id",
                json_text(n.pointer("/neighborInterfaceInfo/interfaceId"))
                    .map(|p| p.trim_matches('"').to_string()),
            );
            put(
                "remote_port_description",
                json_text(n.pointer("/neighborInterfaceInfo/interfaceDescription")),
            );
            put(
                "management_address",
                n.get("managementAddresses")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .find_map(|a| json_text(a.get("address"))),
            );
            let caps: Vec<String> = n
                .get("systemCapabilities")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .filter(|(_, on)| on.as_bool() == Some(true))
                .map(|(k, _)| match k.as_str() {
                    "wlanAccessPoint" => "wlan".to_string(),
                    "stationOnly" => "station".to_string(),
                    other => other.to_ascii_lowercase(),
                })
                .collect();
            if !caps.is_empty() {
                put("capabilities", Some(caps.join(", ")));
            }
            out.push(Value::Object(row));
        }
    }
    Some(out)
}

/// EOS `show lacp neighbor`'s partners, as Arista documents its JSON:
/// `portChannels.<bundle>.interfaces.<member>` with `partnerSystemId`
/// (`priority,MAC`) and `partnerPortId`. Each member is a neighbour row of
/// protocol LACP, which names the far switch and its member port where LLDP
/// is off. Empty for any other document.
fn eos_lacp_partners(value: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    let Some(bundles) = value.get("portChannels").and_then(Value::as_object) else {
        return out;
    };
    for (bundle, b) in bundles {
        let Some(members) = b.get("interfaces").and_then(Value::as_object) else {
            continue;
        };
        for (member, m) in members {
            let Some(system) = m.get("partnerSystemId").and_then(Value::as_str) else {
                continue;
            };
            let (priority, mac) = system.split_once(',').unwrap_or(("", system));
            let port = match m.get("partnerPortId") {
                Some(Value::Number(n)) => n.to_string(),
                Some(Value::String(t)) => t.clone(),
                _ => String::new(),
            };
            out.push(serde_json::json!({
                TABLE_KEY: "neighbor",
                "local_interface": member,
                "proto": "lacp",
                "group": bundle,
                "partner_priority": priority,
                "remote_chassis_id": mac,
                "remote_port_id": port,
                "partner_key": m.get("partnerOperKey"),
            }));
        }
    }
    out
}

fn collect_json(value: &Value, key: Option<&str>, out: &mut Vec<Value>, depth: usize) {
    if depth > 8 {
        return;
    }
    match value {
        Value::Array(items) => {
            for item in items {
                if item.is_object() {
                    push_row(item, key, out);
                } else {
                    collect_json(item, key, out, depth + 1);
                }
            }
        }
        Value::Object(map) => {
            // NX-OS: descend TABLE_* → ROW_*.
            let tables: Vec<(&String, &Value)> = map
                .iter()
                .filter(|(k, _)| k.starts_with("TABLE_"))
                .collect();
            if !tables.is_empty() {
                // A document with facts of its own beside a table (`show
                // version`: host name, version, serial beside the package
                // list) is a row too, before the table's rows.
                let own: Map<String, Value> = map
                    .iter()
                    .filter(|(k, v)| !k.starts_with("TABLE_") && !v.is_object() && !v.is_array())
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                if own.len() >= 3 {
                    push_row(&Value::Object(own), key, out);
                }
                for (name, t) in tables {
                    nxos_table(name, t, &Map::new(), out, depth);
                }
                return;
            }
            // EOS writes a VRF as a key: `vrfs.<name>.…`. What each VRF
            // holds is the rows, each with the VRF's name; where no VRF
            // holds any (`show vrf`), the VRFs themselves are, below.
            if let Some(Value::Object(vrfs)) = map.get("vrfs").filter(|v| {
                v.as_object()
                    .is_some_and(|o| !o.is_empty() && o.values().all(Value::is_object))
            }) {
                let mut held = Vec::new();
                for (name, body) in vrfs {
                    let mut rows = Vec::new();
                    eos_vrf_rows(body, &mut rows, depth + 1);
                    for mut row in rows {
                        if let Value::Object(o) = &mut row {
                            o.entry("vrf")
                                .or_insert_with(|| Value::String(name.clone()));
                        }
                        held.push(row);
                    }
                }
                if !held.is_empty() {
                    out.extend(held);
                    return;
                }
            }
            // EOS keys its VLANs by number, each with a name of its own, and
            // its ports as keys again: `vlans.10.{name, interfaces.Et3}`.
            if let Some(Value::Object(vlans)) = map.get("vlans").filter(|v| {
                v.as_object().is_some_and(|o| {
                    !o.is_empty()
                        && o.iter()
                            .all(|(k, v)| k.parse::<u16>().is_ok() && v.is_object())
                })
            }) {
                for (number, vlan) in vlans {
                    let mut row = vlan.as_object().cloned().unwrap_or_default();
                    if let Some(Value::Object(ports)) = row.get("interfaces") {
                        let ports = ports.keys().cloned().map(Value::String).collect();
                        row.insert("interfaces".into(), Value::Array(ports));
                    }
                    row.entry("vlan_id")
                        .or_insert_with(|| Value::String(number.clone()));
                    push_row(&Value::Object(row), None, out);
                }
                return;
            }
            // EOS and friends: `{ "interfaces": { "Ethernet1": {...}, ... } }` or `{ "Ethernet1": {...} }`.
            let all_objects = !map.is_empty() && map.values().all(Value::is_object);
            if all_objects && map.len() == 1 {
                let (k, v) = map.iter().next().unwrap();
                collect_json(v, Some(k), out, depth + 1);
                return;
            }
            if all_objects {
                for (k, v) in map {
                    push_row(v, Some(k), out);
                }
                return;
            }
            if let Some(list) = map
                .values()
                .find(|v| v.is_array() && v.as_array().unwrap().iter().all(Value::is_object))
            {
                collect_json(list, key, out, depth + 1);
            }
        }
        _ => {}
    }
}

/// A field of a device's own JSON that holds a secret — by its name
/// (`psksecret`, `password`, `auth-password-l1`, `api-key`, …) or by its
/// value (FortiOS's `ENC …` blobs). The CLI's secrets are scrubbed by
/// `scrub`; these never reach a row at all.
fn is_secret_field(key: &str, value: &Value) -> bool {
    let k = canon(key);
    if matches!(
        k.as_str(),
        "api_key" | "private_key" | "key_string" | "ipsec_key"
    ) {
        return true;
    }
    if k.split('_').any(|part| {
        matches!(
            part,
            "password"
                | "passwd"
                | "secret"
                | "psk"
                | "psksecret"
                | "presharedkey"
                | "passphrase"
                | "community"
                | "token"
        )
    }) {
        return true;
    }
    value.as_str().is_some_and(|v| v.starts_with("ENC "))
}

/// NX-OS tables that are a scope and not the rows: one row a VRF, an
/// address family, a routing process. What such a row holds in its own
/// nested tables is the rows, and each carries what the scope says of
/// itself (its VRF's name). A table of anything else is rows, and what is
/// nested in one of them is a detail of it, left in it.
// `TABLE_af` and `TABLE_saf` are BGP's address family and sub-family: a
// summary's neighbours are listed inside them.
const NXOS_SCOPES: &[&str] = &[
    "TABLE_vrf",
    "TABLE_addrf",
    "TABLE_ctx",
    "TABLE_af",
    "TABLE_saf",
];

/// The rows of one NX-OS table, with what the scopes above it said.
///
/// Rows were taken from the outermost table of a reply, so `show ip arp vrf
/// all | json` gave one row a VRF with its ARP table still inside it, and
/// nothing unpacked that: a Nexus's ARP entries and its routes never
/// reached their tables.
fn nxos_table(
    name: &str,
    table: &Value,
    carried: &Map<String, Value>,
    out: &mut Vec<Value>,
    depth: usize,
) {
    let Value::Object(tm) = table else { return };
    for rv in tm
        .iter()
        .filter(|(k, _)| k.starts_with("ROW_"))
        .map(|(_, v)| v)
    {
        let rows: Vec<&Value> = match rv {
            Value::Array(rows) => rows.iter().collect(),
            other => vec![other],
        };
        for r in rows {
            let Some(row) = r.as_object() else {
                push_row(r, None, out);
                continue;
            };
            let nested: Vec<(&String, &Value)> = row
                .iter()
                .filter(|(k, _)| k.starts_with("TABLE_"))
                .collect();
            if NXOS_SCOPES.contains(&name) && !nested.is_empty() && depth < 6 {
                let mut down = carried.clone();
                for (k, v) in row
                    .iter()
                    .filter(|(k, v)| !k.starts_with("TABLE_") && !v.is_object() && !v.is_array())
                {
                    down.insert(k.clone(), v.clone());
                }
                for (inner, t) in nested {
                    nxos_table(inner, t, &down, out, depth + 1);
                }
                continue;
            }
            let mut whole = carried.clone();
            for (k, v) in row {
                // A prefix's paths are its next hops: said on its own row.
                if k == "TABLE_path" {
                    let paths: Vec<&Value> = match v.get("ROW_path") {
                        Some(Value::Array(paths)) => paths.iter().collect(),
                        Some(one) => vec![one],
                        None => Vec::new(),
                    };
                    fold_rows(&paths, &mut whole);
                } else {
                    whole.insert(k.clone(), v.clone());
                }
            }
            // A port channel (`show port-channel summary`): the bundle by
            // its interface name rather than its bare group number, and its
            // member ports as one list beside the nested table.
            if name == "TABLE_channel" {
                if let Some(po) = row.get("port-channel").filter(|v| v.is_string()) {
                    whole.insert("bundle_iface".into(), po.clone());
                }
                if let Some(m) = row.get("TABLE_member").and_then(|t| t.get("ROW_member")) {
                    let rows: Vec<&Value> = match m {
                        Value::Array(a) => a.iter().collect(),
                        one => vec![one],
                    };
                    let ports: Vec<Value> =
                        rows.iter().filter_map(|r| r.get("port").cloned()).collect();
                    whole.insert("member_interface".into(), Value::Array(ports));
                }
            }
            push_row(&Value::Object(whole), None, out);
        }
    }
}

/// What a list of small rows says, on the row they belong to: each of
/// their fields once when they agree on it, and as a list, in their order,
/// when they do not (two next hops and their two interfaces).
fn fold_rows(rows: &[&Value], into: &mut Map<String, Value>) {
    let mut keys: Vec<&String> = Vec::new();
    for row in rows {
        for k in row.as_object().into_iter().flat_map(|o| o.keys()) {
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
    }
    for k in keys {
        let said: Vec<Value> = rows
            .iter()
            .filter_map(|r| r.get(k.as_str()))
            .filter(|v| !v.is_null() && !v.is_object() && !v.is_array())
            .cloned()
            .collect();
        match said.as_slice() {
            [] => {}
            [first, rest @ ..] if rest.iter().all(|v| v == first) => {
                into.entry(k.clone()).or_insert_with(|| first.clone());
            }
            _ => {
                into.entry(k.clone()).or_insert(Value::Array(said));
            }
        }
    }
}

/// The rows one EOS VRF holds. Its routes are keyed by prefix, each with
/// its next hops in `vias`; anything else is found as rows are found
/// anywhere, or in the one child that is entities keyed by name.
fn eos_vrf_rows(body: &Value, out: &mut Vec<Value>, depth: usize) {
    let Some(map) = body.as_object() else { return };
    if let Some(Value::Object(routes)) = map.get("routes") {
        for (prefix, route) in routes {
            let Some(route) = route.as_object() else {
                continue;
            };
            let mut row = Map::new();
            row.insert("prefix".into(), Value::String(prefix.clone()));
            for (k, v) in route {
                match v {
                    Value::Array(vias) if k == "vias" => {
                        fold_rows(&vias.iter().collect::<Vec<_>>(), &mut row)
                    }
                    _ => {
                        row.insert(k.clone(), v.clone());
                    }
                }
            }
            push_row(&Value::Object(row), None, out);
        }
        return;
    }
    let before = out.len();
    collect_json(body, None, out, depth);
    if out.len() == before {
        let keyed: Vec<&Value> = map
            .values()
            .filter(|v| {
                v.as_object()
                    .is_some_and(|o| !o.is_empty() && o.values().all(Value::is_object))
            })
            .collect();
        if let [one] = keyed.as_slice() {
            collect_json(one, None, out, depth + 1);
        }
    }
}

fn push_row(row: &Value, key: Option<&str>, out: &mut Vec<Value>) {
    let mut flat = Map::new();
    flatten_into(row, "", &mut flat, 0);
    for (k, v) in flat.iter_mut() {
        if is_secret_field(k, v) {
            *v = Value::String("<removed-by-corelens>".into());
        }
    }
    if let Some(k) = key {
        if !flat.contains_key("name") {
            flat.insert("name".into(), Value::String(k.to_string()));
        }
    }
    out.push(Value::Object(flat));
}

fn flatten_into(v: &Value, prefix: &str, out: &mut Map<String, Value>, depth: usize) {
    match v {
        Value::Object(m) if depth < 4 => {
            for (k, val) in m {
                let key = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}_{k}")
                };
                // Nested TABLE_/ROW_ inside a row (NX-OS next hops) are kept as JSON, not exploded.
                if k.starts_with("TABLE_") {
                    out.insert(key, val.clone());
                } else {
                    flatten_into(val, &key, out, depth + 1);
                }
            }
        }
        other => {
            if !prefix.is_empty() {
                out.insert(prefix.to_string(), other.clone());
            }
        }
    }
}

/// Whether a structured reply (`json`, `xml`) says a device's `table`
/// holds nothing: it names the table, or is a whole answer with nothing in
/// it. A reply that decodes and says something else (an error, a command
/// the device does not answer in that form) is no word on the table. `raw`
/// is the reply as the device gave it.
pub fn says_none(table: &str, parser: &str, raw: &str) -> bool {
    match parser {
        "json" if raw.trim().is_empty() => true,
        "json" => crate::pyjson::loads(raw).is_ok_and(|v| json_says_none(table, &v)),
        "xml" => roxmltree::Document::parse(raw.trim())
            .is_ok_and(|d| xml_says_none(table, d.root_element())),
        _ => false,
    }
}

fn json_says_none(table: &str, value: &Value) -> bool {
    /// The table's parts found with nothing in them, and with something.
    #[derive(Default)]
    struct Found {
        empty: usize,
        full: usize,
    }
    fn bare(v: &Value) -> bool {
        v.as_object().is_some_and(Map::is_empty) || v.as_array().is_some_and(Vec::is_empty)
    }
    fn look(table: &str, v: &Value, found: &mut Found, depth: usize) {
        if depth > 8 {
            return;
        }
        match v {
            Value::Array(items) => {
                for i in items {
                    look(table, i, found, depth + 1);
                }
            }
            Value::Object(map) => {
                for (k, v) in map {
                    match (table, k.as_str()) {
                        // EOS: `vrfs.<name>.routes`, keyed by prefix.
                        ("route", "routes") | ("vlan", "vlans") => match bare(v) {
                            true => found.empty += 1,
                            false => found.full += 1,
                        },
                        ("route", "vrfs") if bare(v) => found.empty += 1,
                        // NX-OS: a row an address family, its prefixes in
                        // a table of their own where it has any.
                        ("route", "ROW_addrf") => {
                            let rows = match v {
                                Value::Array(rows) => rows.as_slice(),
                                one => std::slice::from_ref(one),
                            };
                            for r in rows {
                                match r.get("TABLE_prefix") {
                                    Some(_) => found.full += 1,
                                    None => found.empty += 1,
                                }
                            }
                        }
                        _ => look(table, v, found, depth + 1),
                    }
                }
            }
            _ => {}
        }
    }
    if bare(value) {
        return true;
    }
    let mut found = Found::default();
    look(table, value, &mut found, 0);
    found.empty > 0 && found.full == 0
}

/// Junos: `route-information` with no route in any table, or a reply with
/// nothing in it but the CLI's own banner, which is how a command with
/// nothing to list answers.
fn xml_says_none(table: &str, root: roxmltree::Node) -> bool {
    let any = |names: &[&str]| {
        root.descendants()
            .any(|n| n.is_element() && names.contains(&n.tag_name().name()))
    };
    let blank = root.tag_name().name() == "rpc-reply"
        && xml_elements(root).is_empty()
        && root
            .children()
            .filter(|c| c.is_text())
            .all(|c| c.text().is_none_or(|t| t.trim().is_empty()));
    blank || (table == "route" && any(&["route-information"]) && !any(&["rt", "rt-entry"]))
}

/// Rows out of XML: the repeated element under the document's root (Junos
/// `<physical-interface>`, PAN-OS `<entry>`), each flattened leaf by tag.
/// When nothing repeats, the whole document is one row.
pub fn rows_from_xml(text: &str) -> Result<Vec<Value>, String> {
    let doc = roxmltree::Document::parse(text.trim()).map_err(|e| format!("xml: {e}"))?;
    let root = doc.root_element();
    // Junos's routing table nests twice — `route-table` per table,
    // `rt` per prefix, `rt-entry` per protocol — and the generic rule
    // flattened a whole table into one row.
    if root
        .descendants()
        .any(|n| n.is_element() && n.tag_name().name() == "route-table")
    {
        return Ok(junos_route_rows(root));
    }
    // Junos's hardware inventory is the chassis and every module in it,
    // each with a `name` of its own (`Chassis`, `FPC 0`, `Routing Engine
    // 0`): an item's name, never the device's. Its facts are the chassis's
    // serial and model, one row.
    if let Some(chassis) = root.descendants().find(|n| {
        n.is_element()
            && n.tag_name().name() == "chassis"
            && n.parent_element()
                .is_some_and(|p| p.tag_name().name() == "chassis-inventory")
    }) {
        return Ok(junos_chassis_row(chassis));
    }
    // Junos spanning tree: a port per `stp-interface-entry`, an instance
    // per bridge-parameters block. The generic rule made one row of all.
    if root
        .descendants()
        .any(|n| n.is_element() && n.tag_name().name() == "stp-interface-entry")
    {
        return Ok(junos_stp_interface_rows(root));
    }
    if root
        .descendants()
        .any(|n| n.is_element() && n.tag_name().name() == "stp-bridge")
    {
        let rows = junos_stp_bridge_rows(root);
        if !rows.is_empty() {
            return Ok(rows);
        }
    }
    let mut node = root;
    // Junos ends a reply with `<cli><banner>…</banner></cli>` beside the
    // answer: the CLI's own, never part of a row.
    // Walk down single-child chains (rpc-reply → interface-information → ...).
    loop {
        let kids = xml_elements(node);
        if kids.len() == 1 && kids[0].children().any(|c| c.is_element()) {
            node = kids[0];
        } else {
            break;
        }
    }
    let kids = xml_elements(node);
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for k in &kids {
        *counts.entry(k.tag_name().name().to_string()).or_default() += 1;
    }
    let repeated = counts
        .iter()
        .filter(|(_, n)| **n > 1)
        .map(|(k, _)| k.clone())
        .next();
    let mut rows = Vec::new();
    match repeated {
        Some(tag) => {
            for k in kids.iter().filter(|k| k.tag_name().name() == tag) {
                let mut m = Map::new();
                flatten_xml(*k, "", &mut m, 0);
                rows.push(Value::Object(m));
            }
        }
        None => {
            let mut m = Map::new();
            flatten_xml(node, "", &mut m, 0);
            rows.push(Value::Object(m));
        }
    }
    Ok(rows)
}

fn xml_elements<'a, 'i>(n: roxmltree::Node<'a, 'i>) -> Vec<roxmltree::Node<'a, 'i>> {
    let reply = n.tag_name().name() == "rpc-reply";
    n.children()
        .filter(|c| c.is_element() && !(reply && c.tag_name().name() == "cli"))
        .collect()
}

/// The trimmed text of `node`'s child element `tag`, when it has some.
fn xml_leaf(node: roxmltree::Node, tag: &str) -> Option<String> {
    node.children()
        .find(|c| c.is_element() && c.tag_name().name() == tag)
        .and_then(|c| c.text())
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

/// `node`'s child element `tag`.
fn xml_child<'a, 'i>(node: roxmltree::Node<'a, 'i>, tag: &str) -> Option<roxmltree::Node<'a, 'i>> {
    node.children()
        .find(|c| c.is_element() && c.tag_name().name() == tag)
}

/// A Junos bridge MAC, without a `priority.` in front should one be there.
fn junos_bridge_mac(raw: Option<String>) -> Option<String> {
    let raw = raw?;
    let mac = match raw.split_once('.') {
        Some((p, m)) if p.chars().all(|c| c.is_ascii_digit()) && m.contains(':') => m.to_string(),
        _ => raw,
    };
    real_mac(Some(mac))
}

/// Junos `show spanning-tree interface | display xml`
/// (`get-stp-interface-information`): each `stp-interface-entry` under its
/// `stp-instance` is one `stp` row with the port's own priority and number,
/// its role, state and cost, and the designated bridge and port it hears.
/// Element names from Juniper's YANG for the RPC; no capture has met it.
/// A logical unit (`ge-0/0/1.0`) stands for its port, which the cable is
/// on. Rows go to the `stp` table only: the command feeds `interface` too,
/// and a spanning-tree port says nothing an interface row would.
fn junos_stp_interface_rows(root: roxmltree::Node) -> Vec<Value> {
    let mut rows = Vec::new();
    for e in root
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "stp-interface-entry")
    {
        let Some(name) = xml_leaf(e, "interface-name") else {
            continue;
        };
        let name = match name.rsplit_once('.') {
            Some((port, unit)) if !unit.is_empty() && unit.chars().all(|c| c.is_ascii_digit()) => {
                port.to_string()
            }
            _ => name,
        };
        let instance = e
            .ancestors()
            .find(|a| a.is_element() && a.tag_name().name() == "stp-instance")
            .and_then(|i| xml_leaf(i, "vlan-id").or_else(|| xml_leaf(i, "instance-id")));
        let mut m = Map::new();
        m.insert(TABLE_KEY.into(), json!("stp"));
        m.insert("interface".into(), json!(name));
        let mut put = |k: &str, v: Option<String>| {
            if let Some(v) = v {
                m.insert(k.into(), json!(v));
            }
        };
        put("instance", instance);
        put("role", xml_leaf(e, "port-role"));
        put("state", xml_leaf(e, "port-state"));
        put("cost", xml_leaf(e, "port-cost"));
        put("link_type", xml_leaf(e, "link-type"));
        put(
            "port_id",
            stp_port_id(xml_leaf(e, "port-priority"), xml_leaf(e, "port-number")),
        );
        put(
            "designated_bridge_mac",
            junos_bridge_mac(xml_leaf(e, "designated-bridge-mac")),
        );
        put(
            "designated_bridge_priority",
            xml_leaf(e, "designated-bridge-priority"),
        );
        put(
            "designated_port_id",
            stp_port_id(
                xml_leaf(e, "designated-port-priority"),
                xml_leaf(e, "designated-port-number"),
            ),
        );
        rows.push(Value::Object(m));
    }
    rows
}

/// Junos `show spanning-tree bridge | display xml`
/// (`get-stp-bridge-information`): one `stp` row per instance, the CIST's
/// `cist-bridge-parameters`, each MSTI's `msti-bridge-parameters`, each
/// VLAN's `vst-bridge-parameters`, with the bridge's own MAC and priority
/// (`this-bridge`), the root bridge and the root port. Element names from
/// Juniper's YANG for the RPC; no capture has met it.
fn junos_stp_bridge_rows(root: roxmltree::Node) -> Vec<Value> {
    let mut rows = Vec::new();
    for b in root
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "stp-bridge")
    {
        let protocol = xml_leaf(b, "protocol");
        for p in b.children().filter(|c| c.is_element()) {
            let instance = match p.tag_name().name() {
                "cist-bridge-parameters" => xml_leaf(p, "cist-id").or_else(|| Some("0".into())),
                "msti-bridge-parameters" => xml_leaf(p, "msti-id"),
                "vst-bridge-parameters" => xml_leaf(p, "vlan-id"),
                _ => continue,
            };
            let mut m = Map::new();
            m.insert(TABLE_KEY.into(), json!("stp"));
            let mut put = |k: &str, v: Option<String>| {
                if let Some(v) = v {
                    m.insert(k.into(), json!(v));
                }
            };
            put("instance", instance);
            put("protocol", protocol.clone());
            put("root_port", xml_leaf(p, "root-port"));
            put("root_cost", xml_leaf(p, "root-cost"));
            let root_bridge =
                xml_child(p, "root-bridge").or_else(|| xml_child(p, "msti-regional-root-bridge"));
            put(
                "root_bridge",
                junos_bridge_mac(root_bridge.and_then(|r| xml_leaf(r, "bridge-mac"))),
            );
            put(
                "root_bridge_priority",
                root_bridge.and_then(|r| xml_leaf(r, "bridge-priority")),
            );
            let this = xml_child(p, "this-bridge");
            put(
                "bridge_mac",
                junos_bridge_mac(this.and_then(|t| xml_leaf(t, "bridge-mac"))),
            );
            put(
                "bridge_priority",
                this.and_then(|t| xml_leaf(t, "bridge-priority")),
            );
            rows.push(Value::Object(m));
        }
    }
    rows
}

/// The chassis's own serial and model from `show chassis hardware | display
/// xml`; the modules under it are left out.
fn junos_chassis_row(chassis: roxmltree::Node) -> Vec<Value> {
    let leaf = |tag: &str| {
        chassis
            .children()
            .find(|c| c.is_element() && c.tag_name().name() == tag)
            .and_then(|c| c.text())
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
    };
    let mut m = Map::new();
    if let Some(s) = leaf("serial-number") {
        m.insert("serial_number".into(), Value::String(s));
    }
    if let Some(d) = leaf("description") {
        m.insert("model".into(), Value::String(d));
    }
    if m.is_empty() {
        return Vec::new();
    }
    vec![Value::Object(m)]
}

/// Junos `show route | display xml`: one row per active `rt-entry` (every
/// entry when none is marked active), the table's name on each, the
/// entry's leaves flattened without a prefix — `protocol_name`,
/// `preference`, `nh_to`, `nh_via` — so an ECMP entry's hops are a list.
fn junos_route_rows(root: roxmltree::Node) -> Vec<Value> {
    let mut rows = Vec::new();
    for table in root
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "route-table")
    {
        let name = table
            .children()
            .find(|c| c.is_element() && c.tag_name().name() == "table-name")
            .and_then(|c| c.text())
            .unwrap_or("")
            .trim()
            .to_string();
        // `show route forwarding-table` has `rt-entry` straight under the
        // table, each carrying its own `rt-destination`; the RIB wraps them in `rt`.
        for e in table
            .children()
            .filter(|c| c.is_element() && c.tag_name().name() == "rt-entry")
        {
            let mut m = Map::new();
            flatten_xml(e, "", &mut m, 0);
            m.insert("table_name".into(), Value::String(name.clone()));
            // What the entry does: a next-hop type that decides on its own
            // (local, reject, discard), else the destination type (interface,
            // user, permanent).
            let nh_type = m
                .get("nh_nh_type")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let dest_type = m
                .get("destination_type")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let adjacency = if matches!(
                nh_type.as_str(),
                "locl" | "rjct" | "dscd" | "bcst" | "mcst" | "mdsc"
            ) {
                nh_type
            } else {
                dest_type
            };
            m.insert("adjacency".into(), Value::String(adjacency));
            rows.push(Value::Object(m));
        }
        for rt in table
            .children()
            .filter(|c| c.is_element() && c.tag_name().name() == "rt")
        {
            let dest = rt
                .children()
                .find(|c| c.is_element() && c.tag_name().name() == "rt-destination")
                .and_then(|c| c.text())
                .unwrap_or("")
                .trim()
                .to_string();
            let entries: Vec<roxmltree::Node> = rt
                .children()
                .filter(|c| c.is_element() && c.tag_name().name() == "rt-entry")
                .collect();
            let is_active = |e: &roxmltree::Node| {
                e.children().any(|c| {
                    c.is_element()
                        && (c.tag_name().name() == "current-active"
                            || (c.tag_name().name() == "active-tag"
                                && c.text().map(str::trim) == Some("*")))
                })
            };
            let active: Vec<roxmltree::Node> = entries.iter().copied().filter(is_active).collect();
            for e in if active.is_empty() { entries } else { active } {
                let mut m = Map::new();
                flatten_xml(e, "", &mut m, 0);
                m.insert("rt_destination".into(), Value::String(dest.clone()));
                m.insert("table_name".into(), Value::String(name.clone()));
                rows.push(Value::Object(m));
            }
        }
    }
    rows
}

fn flatten_xml(node: roxmltree::Node, prefix: &str, out: &mut Map<String, Value>, depth: usize) {
    for attr in node.attributes() {
        if attr.name() == "name" {
            out.entry("name".to_string())
                .or_insert_with(|| Value::String(attr.value().to_string()));
        }
    }
    let kids: Vec<roxmltree::Node> = node.children().filter(|n| n.is_element()).collect();
    if kids.is_empty() {
        let text = node.text().unwrap_or("").trim().to_string();
        if !prefix.is_empty() {
            match out.get_mut(prefix) {
                Some(Value::Array(a)) => a.push(Value::String(text)),
                Some(existing) => {
                    let first = existing.clone();
                    *existing = Value::Array(vec![first, Value::String(text)]);
                }
                None => {
                    out.insert(prefix.to_string(), Value::String(text));
                }
            }
        }
        return;
    }
    if depth >= 5 {
        return;
    }
    for k in kids {
        let name = k.tag_name().name().replace('-', "_");
        let key = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}_{name}")
        };
        flatten_xml(k, &key, out, depth + 1);
    }
}

#[cfg(test)]
mod tests {
    /// A FortiGate's REST replies carry `ENC …` blobs and
    /// passwords in fields no column maps, which `extra` would keep.
    /// A structured reply is a table with nothing in it only where it names
    /// the table: an error decodes just as well, and a command that is not
    /// answered in that form gives text.
    #[test]
    fn a_structured_reply_says_a_table_is_empty_or_says_nothing_of_it() {
        for (table, parser, raw) in [
            (
                "route",
                "json",
                r#"{"vrfs": {"default": {"routes": {}, "routingDisabled": true}}}"#,
            ),
            (
                "route",
                "json",
                r#"{"vrfs": {"default": {"routes": {}}, "MGMT": {"routes": {}}}}"#,
            ),
            (
                "route",
                "json",
                r#"{"TABLE_vrf": {"ROW_vrf": {"vrf-name-out": "default", "TABLE_addrf": {"ROW_addrf": {"addrf": "ipv4"}}}}}"#,
            ),
            ("vlan", "json", r#"{"sourceDetail": "", "vlans": {}}"#),
            ("vlan", "json", " \n"),
            ("route", "json", "[]"),
            (
                "route",
                "xml",
                "<rpc-reply><route-information/><cli><banner>{master:0}</banner></cli></rpc-reply>",
            ),
            (
                "vlan",
                "xml",
                "<rpc-reply><cli><banner></banner></cli></rpc-reply>",
            ),
        ] {
            assert!(says_none(table, parser, raw), "{table}: {raw}");
        }
        for (table, parser, raw) in [
            ("route", "json", r#"{"vrfs": {"default": {"routes": {}}, "MGMT": {"routes": {"192.0.2.0/24": {}}}}}"#),
            ("route", "json", r#"{"errors": ["This is an unconverted command"]}"#),
            ("route", "json", "% Invalid input"),
            ("vlan", "json", r#"{"vlans": {"10": {"name": "USERS"}}}"#),
            ("vlan", "json", r#"{"routes": {}}"#),
            ("route", "xml", "error: command is not valid on this device"),
            ("route", "xml", ""),
            ("route", "xml", "<rpc-reply>error: no answer</rpc-reply>"),
            ("route", "xml", "<rpc-reply><route-information><route-table><rt><rt-destination>192.0.2.0/24</rt-destination></rt></route-table></route-information></rpc-reply>"),
            ("route", "none", ""),
        ] {
            assert!(!says_none(table, parser, raw), "{table}: {raw}");
        }
    }

    #[test]
    fn secrets_in_api_json_never_reach_a_row() {
        let body = json!({"results": [
            {"name": "to-branch", "interface": "wan1", "psksecret": "ENC AAAAfakefakefake==", "remote-gw": "203.0.113.9", "ike-version": "2"},
            {"name": "wan2", "mode": "pppoe", "username": "isp-user", "password": "ENC BBBBfakefake==", "ip": "0.0.0.0 0.0.0.0"},
            {"name": "x", "ppk-secret": "plain-fixture-value", "q_origin_key": "x", "api-key": "fixture", "token": "fixture"},
        ]});
        let rows = rows_from_json(&body["results"]);
        let text = serde_json::to_string(&rows).unwrap();
        for leaked in [
            "ENC AAAA",
            "ENC BBBB",
            "plain-fixture-value",
            "\"api-key\":\"fixture\"",
            "\"token\":\"fixture\"",
        ] {
            assert!(!text.contains(leaked), "{leaked} in {text}");
        }
        assert_eq!(rows[0]["psksecret"], "<removed-by-corelens>");
        assert_eq!(rows[0]["remote-gw"], "203.0.113.9", "the rest is kept");
        assert_eq!(
            rows[1]["username"], "isp-user",
            "a username is not a secret"
        );
        assert_eq!(
            rows[2]["q_origin_key"], "x",
            "`key` inside another word is not a secret"
        );
    }

    use super::*;
    use serde_json::json;

    /// An ASA `show nat` row, as ntc's template writes it (the
    /// fixture's second rule), must land in the NAT columns.
    #[test]
    fn a_list_of_named_objects_is_its_names() {
        let n = normalise(
            "fw_policy",
            &json!({"policyid": 25, "name": "Default", "srcintf": [{"name": "internal", "q_origin_key": "internal"}, {"name": "Printers", "q_origin_key": "Printers"}], "srcaddr": [{"name": "Printers address", "q_origin_key": "Printers address"}]}),
        );
        assert_eq!(
            n.columns.get("src_zones").map(String::as_str),
            Some("internal, Printers")
        );
        assert_eq!(
            n.columns.get("src_addr").map(String::as_str),
            Some("Printers address")
        );
    }

    #[test]
    fn an_asa_nat_row_lands_in_the_nat_columns() {
        let n = normalise(
            "nat_rule",
            &json!({"nat_section_number": "1", "line_number": "2", "source_interface": "any", "destination_interface": "outside", "source_type": "dynamic", "source_real": "test1", "source_mapped": "test2", "destination_real": "test3", "destination_mapped": "test4", "inactive": "inactive"}),
        );
        assert_eq!(n.columns.get("orig_src").map(String::as_str), Some("test1"));
        assert_eq!(
            n.columns.get("trans_src").map(String::as_str),
            Some("test2")
        );
        // `destination static <mapped> <real>`: the template's first is what the packet arrives with.
        assert_eq!(n.columns.get("orig_dst").map(String::as_str), Some("test3"));
        assert_eq!(
            n.columns.get("trans_dst").map(String::as_str),
            Some("test4")
        );
        assert_eq!(n.columns.get("in_zone_if").map(String::as_str), Some("any"));
        assert_eq!(
            n.columns.get("out_zone_if").map(String::as_str),
            Some("outside")
        );
        assert_eq!(n.columns.get("type").map(String::as_str), Some("dynamic"));
        assert_eq!(n.columns.get("seq").map(String::as_str), Some("2"));
    }

    /// What an access point's own LLDP says of its switch port: the port
    /// ID and the description are two columns, and the address the switch
    /// advertised is a column too.
    #[test]
    fn an_access_point_s_switch_port_id_and_address_are_columns() {
        let n = normalise(
            "ap",
            &json!({"ap_name": "AP-SOUTH", "nbr_switch": "SW-C.example.net", "nbr_port": "AP-desk-uplink", "nbr_port_id": "Gi0/8", "nbr_ip": "192.0.2.7", "nbr_chassis": "02:00:00:00:c7:80"}),
        );
        assert_eq!(
            n.columns.get("nbr_port_id").map(String::as_str),
            Some("Gi0/8")
        );
        assert_eq!(
            n.columns.get("nbr_port").map(String::as_str),
            Some("AP-desk-uplink")
        );
        assert_eq!(
            n.columns.get("nbr_ip").map(String::as_str),
            Some("192.0.2.7")
        );
        assert!(n.extra.is_empty(), "{:?}", n.extra);
    }

    /// `cisco_asa_show_route`'s own fixture row.
    #[test]
    fn an_asa_route_keeps_its_next_hop_and_interface() {
        let n = normalise(
            "route",
            &json!({"protocol": "S", "type": "", "network": "10.54.6.0", "netmask": "255.255.255.0", "distance": "1", "metric": "0", "nexthopip": "10.0.5.12", "nexthopif": "outside", "uptime": ""}),
        );
        assert_eq!(
            n.columns.get("next_hop").map(String::as_str),
            Some("10.0.5.12")
        );
        assert_eq!(
            n.columns.get("interface").map(String::as_str),
            Some("outside")
        );
    }

    /// `aruba_aoscx_show_ip_route_all-vrfs`'s own fixture rows.
    #[test]
    fn an_aoscx_route_has_its_prefix_next_hops_protocol_and_distance() {
        let bgp = normalise(
            "route",
            &json!({"interface": ["172.25.0.189", "172.25.0.185"], "ip_address": "0.0.0.0", "metric": ["[20/0]", "[20/0]"], "prefix_length": "0", "status": ["bgp", "bgp"], "vrf": "default"}),
        );
        assert_eq!(
            bgp.columns.get("prefix").map(String::as_str),
            Some("0.0.0.0")
        );
        assert_eq!(bgp.columns.get("mask").map(String::as_str), Some("0"));
        assert_eq!(
            bgp.columns.get("next_hop").map(String::as_str),
            Some("172.25.0.189, 172.25.0.185")
        );
        assert_eq!(
            bgp.columns.get("interface"),
            None,
            "next hops are not interfaces"
        );
        assert_eq!(bgp.columns.get("proto").map(String::as_str), Some("bgp"));
        assert_eq!(
            (
                bgp.columns.get("ad").map(String::as_str),
                bgp.columns.get("metric").map(String::as_str)
            ),
            (Some("20"), Some("0"))
        );
        let connected = normalise(
            "route",
            &json!({"interface": ["vlan3564"], "ip_address": "10.252.22.128", "metric": ["[0/0]"], "prefix_length": "26", "status": ["connected"], "vrf": "default"}),
        );
        assert_eq!(
            connected.columns.get("interface").map(String::as_str),
            Some("vlan3564")
        );
        assert_eq!(connected.columns.get("next_hop"), None);
        assert_eq!(
            connected.columns.get("proto").map(String::as_str),
            Some("connected")
        );
    }

    /// `aruba_aoscx_show_arp_all-vrfs` names the interface `port_id`.
    #[test]
    fn an_aoscx_arp_row_has_its_interface() {
        let n = normalise(
            "arp",
            &json!({"ip_address": "192.0.2.1", "mac_address": "00:00:00:00:00:01", "port_id": "vlan10", "physical_port": "1/1/1", "state": "reachable", "vrf": "default"}),
        );
        assert_eq!(
            n.columns.get("interface").map(String::as_str),
            Some("vlan10")
        );
    }

    /// AOS-S names the interface `vlan_name`, a trunk member `local_port`.
    #[test]
    fn aoss_addresses_routes_and_trunks_keep_their_ports() {
        let ip = normalise(
            "ip_address",
            &json!({"vlan_name": "DEFAULT_VLAN", "config": "Manual", "ip_address": "192.0.2.10", "subnet_mask": "255.255.255.0", "proxy": "No", "local": "No"}),
        );
        assert_eq!(
            ip.columns.get("interface").map(String::as_str),
            Some("DEFAULT_VLAN")
        );
        assert_eq!(
            ip.columns.get("prefixlen").map(String::as_str),
            Some("255.255.255.0")
        );
        let route = normalise(
            "route",
            &json!({"destination": "192.0.2.0/24", "gateway": "DEFAULT_VLAN", "vlan_name": "1", "type": "connected", "subtype": "", "metric": "1", "distance": "0"}),
        );
        assert_eq!(
            route.columns.get("interface").map(String::as_str),
            Some("1")
        );
        let trunk = normalise(
            "lag",
            &json!({"local_port": "A1", "int_name": "", "int_type": "100/1000T", "trunk": "Trk1", "trunk_type": "LACP"}),
        );
        assert_eq!(trunk.columns.get("members").map(String::as_str), Some("A1"));
        assert_eq!(trunk.columns.get("name").map(String::as_str), Some("Trk1"));
    }

    /// The JSON a Linux host answers with, from iproute2's documentation —
    /// not captured.
    #[test]
    fn host_json_lands_in_the_tables() {
        let n = normalise(
            "arp",
            &json!({"dst": "192.0.2.1", "dev": "eth0", "lladdr": "00:00:00:00:00:01", "state": ["REACHABLE"]}),
        );
        assert_eq!(
            (
                n.columns["ip"].as_str(),
                n.columns["mac"].as_str(),
                n.columns["interface"].as_str()
            ),
            ("192.0.2.1", "00:00:00:00:00:01", "eth0")
        );
        let r = normalise(
            "route",
            &json!({"dst": "default", "gateway": "192.0.2.1", "dev": "eth0", "protocol": "dhcp", "table": "main"}),
        );
        assert_eq!(
            (
                r.columns["prefix"].as_str(),
                r.columns["next_hop"].as_str(),
                r.columns["interface"].as_str(),
                r.columns["vrf"].as_str()
            ),
            ("default", "192.0.2.1", "eth0", "main")
        );
        let f = normalise(
            "mac_table",
            &json!({"mac": "00:00:00:00:00:02", "ifname": "tap100i0", "vlan": 10, "state": "reachable"}),
        );
        assert_eq!(f.columns["interface"], "tap100i0");
    }

    #[test]
    fn a_vdoms_routes_are_a_vrf_of_its_name_and_every_row_says_where_it_was_read() {
        let mut route = normalise(
            "route",
            &json!({"network": "0.0.0.0/0", "nexthop_ip": "192.0.2.254"}),
        );
        tag_context("vdom", "dmz", &mut route);
        assert_eq!(route.columns.get("vrf").map(String::as_str), Some("dmz"));
        assert_eq!(route.extra["_context"], "vdom:dmz");
        let mut zone = normalise("fw_zone", &json!({"name": "lan"}));
        tag_context("vdom", "dmz", &mut zone);
        assert!(!zone.columns.contains_key("vrf"));
        assert_eq!(zone.extra["_context"], "vdom:dmz");
        // A vsys is not a routing domain: PAN-OS routes by virtual router.
        let mut pan = normalise("route", &json!({"destination": "0.0.0.0/0"}));
        tag_context("vsys", "vsys2", &mut pan);
        assert!(!pan.columns.contains_key("vrf"));
        // A VRF's own name is kept where the row already has one.
        let mut vrf = normalise("route", &json!({"network": "0.0.0.0/0", "vrf": "BLUE"}));
        tag_context("vrf", "RED", &mut vrf);
        assert_eq!(vrf.columns.get("vrf").map(String::as_str), Some("BLUE"));
    }

    /// A step sent once for each NIC a device listed puts the NIC's name
    /// into the command and enters nothing: its rows are read at the same
    /// prompt as any other and say no context.
    #[test]
    fn a_row_read_for_one_listed_item_says_no_context() {
        let mut nic = normalise("interface", &json!({"name": "port1", "speed": "1000"}));
        tag_context("nic", "port1", &mut nic);
        assert!(!nic.extra.contains_key("_context"), "{:?}", nic.extra);
        assert!(!nic.columns.contains_key("vrf"));
        // An AAA server's rows still take the server they were asked about.
        let mut server = normalise("aaa_server", &json!({"state": "up"}));
        tag_context("radius_server", "192.0.2.9", &mut server);
        assert_eq!(server.columns["address"], "192.0.2.9");
        assert!(!server.extra.contains_key("_context"));
    }

    /// PAN-OS says `disabled: yes` of a rule that is off. Stored as
    /// `enabled: yes`, the path builder would count a disabled rule.
    #[test]
    fn a_rule_that_says_disabled_is_stored_as_not_enabled() {
        let off = normalise(
            "fw_policy",
            &json!({"name": "rule-a", "disabled": "yes", "action": "allow"}),
        );
        assert_eq!(off.columns["enabled"], "no");
        let on = normalise(
            "fw_policy",
            &json!({"name": "rule-b", "disabled": "no", "action": "allow"}),
        );
        assert_eq!(on.columns["enabled"], "yes");
        let fortios = normalise("fw_policy", &json!({"policyid": "3", "status": "enable"}));
        assert_eq!(fortios.columns["enabled"], "enable");
    }

    #[test]
    fn an_ios_arp_row_lands_in_the_arp_table_with_its_extras_kept() {
        let n = normalise(
            "arp",
            &json!({"protocol": "Internet", "ip_address": "192.0.2.1", "age": "0", "mac_address": "0000.0000.0001", "type": "ARPA", "interface": "Vlan10"}),
        );
        assert_eq!(n.columns["ip"], "192.0.2.1");
        assert_eq!(n.columns["mac"], "0000.0000.0001");
        assert_eq!(n.columns["interface"], "Vlan10");
        assert_eq!(n.columns["age"], "0");
        assert_eq!(n.extra["protocol"], "Internet");
        assert_eq!(n.extra["type"], "ARPA");
    }

    #[test]
    fn a_route_with_list_next_hops_is_joined_and_a_neighbor_reads_lldp_names() {
        let r = normalise(
            "route",
            &json!({"vrf": "", "protocol": "S", "network": "0.0.0.0", "mask": "0", "distance": "1", "metric": "0", "nexthop_ip": ["192.0.2.1", "192.0.2.2"], "nexthop_if": [], "uptime": "1w2d"}),
        );
        assert_eq!(r.columns["next_hop"], "192.0.2.1, 192.0.2.2");
        assert_eq!(r.columns["prefix"], "0.0.0.0");
        assert!(
            !r.columns.contains_key("vrf"),
            "an empty value is not a column"
        );
        let n = normalise(
            "neighbor",
            &json!({"neighbor_name": "SW2", "local_interface": "Gi1/0/1", "neighbor_interface": "Gi1/0/24", "management_ip": "192.0.2.9", "platform": "cisco WS-C2960X", "capabilities": "Switch IGMP"}),
        );
        assert_eq!(n.columns["rem_sysname"], "SW2");
        assert_eq!(n.columns["local_if"], "Gi1/0/1");
        assert_eq!(n.columns["rem_port_id"], "Gi1/0/24");
        assert_eq!(n.columns["rem_mgmt_ip"], "192.0.2.9");
    }

    /// A Palo Alto's routing table names how it learned a route by a letter
    /// in its flags. Another device's flags are not that alphabet.
    #[test]
    fn a_palo_altos_route_flags_say_its_protocol() {
        let proto = |flags: &str| {
            normalise(
                "route",
                &json!({"network": "192.0.2.0", "prefix_length": "24", "nexthop_ip": "198.51.100.1", "flags": flags}),
            )
            .columns
            .get("proto")
            .cloned()
        };
        for (flags, word) in [
            ("A S", "static"),
            ("A C", "connected"),
            ("A H", "local"),
            ("A Oi", "ospf"),
            ("A?B", "bgp"),
            ("A S E", "static"),
        ] {
            assert_eq!(proto(flags).as_deref(), Some(word), "{flags}");
        }
        for flags in ["UG", "U H", "", "A"] {
            assert_eq!(proto(flags), None, "{flags}");
        }
    }

    /// NX-OS gives a route's protocol as `clientname`, and beside it a
    /// `type` that says only whether it is internal to the protocol.
    #[test]
    fn an_nx_os_routes_protocol_is_its_clientname() {
        let n = normalise(
            "route",
            &json!({"ipprefix": "192.0.2.0/24", "ipnexthop": "198.51.100.1", "clientname": "bgp-65001", "type": "internal"}),
        );
        assert_eq!(n.columns["proto"], "bgp-65001");
        assert_eq!(n.extra["type"], "internal");
    }

    /// A table of VRFs is not the rows: what each VRF holds is. The rows of
    /// a reply were taken from the outermost table, so `show ip arp vrf all
    /// | json` gave one row a VRF with its ARP table still inside it, and
    /// nothing unpacked that: a Nexus's ARP entries and its routes never
    /// reached their tables. The shapes are NX-OS's documented ones.
    #[test]
    fn nxos_rows_under_a_table_of_vrfs_are_the_rows_each_with_its_vrf() {
        let v = json!({"TABLE_vrf": {"ROW_vrf": [
            {"vrf-name-out": "default", "TABLE_adj": {"ROW_adj": [{"intf-out": "Vlan10", "ip-addr-out": "192.0.2.1", "time-stamp": "00:01:02", "mac": "0000.0000.0001"}]}},
            {"vrf-name-out": "TENANT-A", "TABLE_adj": {"ROW_adj": {"intf-out": "Vlan20", "ip-addr-out": "198.51.100.9", "mac": "0000.0000.0002"}}},
        ]}});
        let rows = rows_from_json(&v);
        assert_eq!(rows.len(), 2, "{rows:?}");
        let n = normalise("arp", &rows[0]);
        assert_eq!(
            (
                n.columns["ip"].as_str(),
                n.columns["interface"].as_str(),
                n.columns["mac"].as_str(),
                n.columns["vrf"].as_str()
            ),
            ("192.0.2.1", "Vlan10", "0000.0000.0001", "default")
        );
        let n = normalise("arp", &rows[1]);
        assert_eq!(
            (n.columns["ip"].as_str(), n.columns["vrf"].as_str()),
            ("198.51.100.9", "TENANT-A"),
            "a table with one row is written as that row alone"
        );

        // The routing table: a VRF, an address family, the prefixes, and
        // under each prefix its paths, which are its next hops.
        let v = json!({"TABLE_vrf": {"ROW_vrf": {"vrf-name-out": "default", "TABLE_addrf": {"ROW_addrf": {"addrf": "ipv4", "TABLE_prefix": {"ROW_prefix": [
            {"ipprefix": "10.2.2.0/24", "ucast-nhops": "2", "TABLE_path": {"ROW_path": [
                {"ipnexthop": "198.51.100.2", "ifname": "Eth1/49", "pref": "110", "metric": "41", "clientname": "ospf-1"},
                {"ipnexthop": "198.51.100.6", "ifname": "Eth1/50", "pref": "110", "metric": "41", "clientname": "ospf-1"},
            ]}},
            {"ipprefix": "192.0.2.0/24", "ucast-nhops": "1", "attached": "true", "TABLE_path": {"ROW_path": {"ipnexthop": "192.0.2.1", "ifname": "Vlan10", "pref": "0", "metric": "0", "clientname": "direct"}}},
        ]}}}}}});
        let rows = rows_from_json(&v);
        assert_eq!(rows.len(), 2, "{rows:?}");
        let n = normalise("route", &rows[0]);
        assert_eq!(n.columns["prefix"], "10.2.2.0/24");
        assert_eq!(n.columns["next_hop"], "198.51.100.2, 198.51.100.6");
        assert_eq!(n.columns["interface"], "Eth1/49, Eth1/50");
        assert_eq!(
            (
                n.columns["proto"].as_str(),
                n.columns["vrf"].as_str(),
                n.columns["ad"].as_str()
            ),
            ("ospf-1", "default", "110")
        );
        let n = normalise("route", &rows[1]);
        assert_eq!(
            (
                n.columns["prefix"].as_str(),
                n.columns["next_hop"].as_str(),
                n.columns["proto"].as_str()
            ),
            ("192.0.2.0/24", "192.0.2.1", "direct")
        );

        // A table that is not a table of VRFs is rows as it always was,
        // with what is nested in a row left in it: a port channel's members.
        let v = json!({"TABLE_channel": {"ROW_channel": [{"group": "1", "port-channel": "Po1", "TABLE_member": {"ROW_member": [{"port": "Eth1/1"}, {"port": "Eth1/2"}]}}]}});
        let rows = rows_from_json(&v);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].get("TABLE_member").is_some());
    }

    /// NX-OS 10.4 `show port-channel summary | json`, as a Nexus 9300v
    /// answered it in a lab: the group number is not the bundle's name, and
    /// a bundle of one member gives that member as an object, not a list.
    #[test]
    fn an_nx_os_port_channel_is_its_interface_with_its_members() {
        let v: Value = serde_json::from_str(r#"{"TABLE_channel": {"ROW_channel": [{"group": "10", "port-channel": "port-channel10", "layer": "S", "status": "U", "type": "Eth", "prtcl": "LACP", "TABLE_member": {"ROW_member": {"port": "Ethernet1/3", "port-status": "P"}}}, {"group": "100", "port-channel": "port-channel100", "layer": "S", "status": "U", "type": "Eth", "prtcl": "LACP", "TABLE_member": {"ROW_member": [{"port": "Ethernet1/1", "port-status": "P"}, {"port": "Ethernet1/2", "port-status": "P"}]}}]}}"#).unwrap();
        let lags: Vec<(String, String)> = rows_from_json(&v)
            .iter()
            .map(|r| normalise("lag", r))
            .map(|n| (n.columns["name"].clone(), n.columns["members"].clone()))
            .collect();
        assert_eq!(
            lags,
            [
                ("port-channel10".to_string(), "Ethernet1/3".to_string()),
                (
                    "port-channel100".to_string(),
                    "Ethernet1/1, Ethernet1/2".to_string()
                ),
            ]
        );
    }

    /// EOS writes a VRF as a key: `vrfs.<name>.routes.<prefix>`. No list of
    /// objects stands anywhere in that, so the whole reply was one row and
    /// no route of an Arista switch was ever read. Arista's documented shape.
    #[test]
    fn eos_rows_under_vrfs_are_the_rows_each_with_its_vrf() {
        let v = json!({"vrfs": {
            "default": {"routingDisabled": false, "allRoutesProgrammedHardware": true, "defaultRouteState": "notSet", "routes": {
                "10.2.2.0/24": {"routeType": "eBGP", "preference": 200, "metric": 0, "vias": [{"nexthopAddr": "198.51.100.2", "interface": "Ethernet49/1"}, {"nexthopAddr": "198.51.100.6", "interface": "Ethernet50/1"}]},
                "192.0.2.0/24": {"routeType": "connected", "directlyConnected": true, "vias": [{"interface": "Vlan10"}]},
            }},
            "MGMT": {"routingDisabled": false, "routes": {"0.0.0.0/0": {"routeType": "static", "preference": 1, "vias": [{"nexthopAddr": "203.0.113.1", "interface": "Management1"}]}}},
        }});
        let rows = rows_from_json(&v);
        assert_eq!(rows.len(), 3, "{rows:?}");
        let route = |prefix: &str| {
            rows.iter()
                .map(|r| normalise("route", r))
                .find(|n| n.columns.get("prefix").map(String::as_str) == Some(prefix))
                .unwrap_or_else(|| panic!("{prefix} is a route: {rows:?}"))
        };
        let n = route("10.2.2.0/24");
        assert_eq!(
            (
                n.columns["next_hop"].as_str(),
                n.columns["interface"].as_str(),
                n.columns["vrf"].as_str()
            ),
            (
                "198.51.100.2, 198.51.100.6",
                "Ethernet49/1, Ethernet50/1",
                "default"
            )
        );
        assert_eq!(n.columns["proto"], "eBGP");
        let n = route("192.0.2.0/24");
        assert_eq!(
            (n.columns["interface"].as_str(), n.columns.get("next_hop")),
            ("Vlan10", None)
        );
        assert_eq!(route("0.0.0.0/0").columns["vrf"], "MGMT");
    }

    /// A route with several next hops has no gateway of its own in what
    /// iproute2 prints: they are a list, `nexthops`. Stored with no next
    /// hop, such a route ended a trace through a Cumulus, SONiC or Linux
    /// box with "names no next hop or interface", and in a leaf and spine
    /// fabric almost every route to somewhere else is one.
    #[test]
    fn a_kernel_route_with_several_next_hops_keeps_them() {
        let row = json!({"dst": "10.2.2.0/24", "protocol": "bgp", "metric": 20, "nexthops": [{"gateway": "10.0.0.1", "dev": "swp51", "weight": 1}, {"gateway": "10.0.0.5", "dev": "swp52", "weight": 1}]});
        for table in ["fib", "route"] {
            let n = normalise(table, &row);
            assert_eq!(n.columns["prefix"], "10.2.2.0/24");
            assert_eq!(n.columns["next_hop"], "10.0.0.1, 10.0.0.5", "{table}");
            assert_eq!(n.columns["interface"], "swp51, swp52", "{table}");
        }
        // A route with one next hop says it as it always did.
        let n = normalise(
            "fib",
            &json!({"dst": "10.3.3.0/24", "gateway": "10.0.0.1", "dev": "swp51", "protocol": "bgp"}),
        );
        assert_eq!(
            (
                n.columns["next_hop"].as_str(),
                n.columns["interface"].as_str()
            ),
            ("10.0.0.1", "swp51")
        );
    }

    /// EOS `show mac address-table` in JSON: the rows are
    /// `unicastTable.tableEntries`, beside an empty `multicastTable` and,
    /// on later releases, a `disabledMacLearningVlans` list. Layout as in
    /// NAPALM's EOS test data (`test_get_mac_address_table`, Apache-2.0),
    /// which reads the same two keys; values invented.
    #[test]
    fn eos_mac_table_json_is_a_row_per_unicast_entry() {
        let entry = |mac: &str, port: &str| {
            json!({"macAddress": mac, "lastMove": 1757324600.0, "interface": port,
                   "moves": 1, "entryType": "dynamic", "vlanId": 10})
        };
        let entries = json!([
            entry("02:00:0a:00:10:30", "Ethernet3"),
            entry("02:00:0a:00:10:31", "Port-Channel1")
        ]);
        for v in [
            json!({"multicastTable": {"tableEntries": []},
                   "unicastTable": {"tableEntries": entries}}),
            json!({"multicastTable": {"tableEntries": []},
                   "unicastTable": {"tableEntries": entries},
                   "disabledMacLearningVlans": []}),
        ] {
            let rows = rows_from_json(&v);
            assert_eq!(rows.len(), 2, "{rows:#?}");
            let n = normalise("mac_table", &rows[0]);
            assert_eq!(n.columns["mac"], "02:00:0a:00:10:30");
            assert_eq!(n.columns["interface"], "Ethernet3");
            assert_eq!(n.columns["vlan"], "10");
        }
    }

    /// EOS `show lldp neighbors detail` in JSON: `lldpNeighbors.<port>.lldpNeighborInfo[]`,
    /// each neighbour's port under `neighborInterfaceInfo`, its name in
    /// double quotes when it is an interface name. Layout as in NAPALM's
    /// EOS test data (`test_get_lldp_neighbors_detail`, Apache-2.0), which
    /// strips the same quotes; values invented. A port with no neighbour
    /// is no row.
    #[test]
    fn eos_lldp_detail_json_is_a_row_per_neighbour() {
        let v = json!({"lldpNeighbors": {
            "Ethernet1": {"lldpNeighborInfo": [{
                "chassisIdType": "macAddress",
                "chassisId": "0200.9200.0301",
                "systemName": "ACC-A",
                "systemDescription": "Cisco IOS Software, Catalyst L3 Switch Software",
                "systemCapabilities": {"bridge": true, "router": true, "stationOnly": false},
                "neighborInterfaceInfo": {
                    "interfaceIdType": "interfaceName",
                    "interfaceId": "\"Te1/1/1\"",
                    "interfaceDescription": "uplink"
                },
                "managementAddresses": [{"address": "192.0.2.3", "addressType": "ipv4"}],
                "ttl": 120
            }]},
            "Ethernet22": {"lldpNeighborInfo": [{
                "chassisIdType": "macAddress",
                "chassisId": "0200.9200.0099",
                "systemName": "host-a",
                "neighborInterfaceInfo": {
                    "interfaceIdType": "macAddress",
                    "interfaceId": "0200.9200.0099",
                    "interfaceDescription": "eth0"
                }
            }]},
            "Ethernet48": {"lldpNeighborInfo": []}
        }});
        let rows = rows_from_json(&v);
        assert_eq!(rows.len(), 2, "{rows:#?}");
        let n = normalise("neighbor", &rows[0]);
        assert_eq!(n.columns["local_if"], "Ethernet1");
        assert_eq!(n.columns["rem_sysname"], "ACC-A");
        assert_eq!(n.columns["rem_chassis_id"], "0200.9200.0301");
        assert_eq!(n.columns["rem_port_id"], "Te1/1/1");
        assert_eq!(n.columns["rem_port_descr"], "uplink");
        assert_eq!(n.columns["rem_mgmt_ip"], "192.0.2.3");
        assert_eq!(n.columns["rem_caps"], "bridge, router");
        assert_eq!(n.columns["proto"], "lldp");
        let host = normalise("neighbor", &rows[1]);
        assert_eq!(host.columns["local_if"], "Ethernet22");
        assert_eq!(host.columns["rem_port_id"], "0200.9200.0099");
    }

    /// EOS `show port-channel summary` (and `show port-channel`) in JSON:
    /// `portChannels.<bundle>` with its members under `activePorts` and
    /// `inactivePorts`, keyed by name. One bundle row each, its members
    /// listed. Layout as in ANTA's unit-test data for `show port-channel`
    /// (Apache-2.0); values invented.
    #[test]
    fn eos_port_channel_json_is_a_bundle_with_its_members() {
        let v = json!({"portChannels": {
            "Port-Channel1": {"protocol": "lacp", "flags": "U",
                "activePorts": {"Ethernet1": {"protocol": "lacp", "lacpMode": "active", "weight": 0},
                                "Ethernet2": {"protocol": "lacp", "lacpMode": "active", "weight": 0}},
                "inactivePorts": {"Ethernet9": {}}},
            "Port-Channel5": {"activePorts": {}, "inactivePorts": {}, "minLinks": 0}
        }, "numberOfChannelsInUse": 1, "numberOfAggregators": 2});
        let rows = rows_from_json(&v);
        assert_eq!(rows.len(), 2, "{rows:#?}");
        let n = normalise("lag", &rows[0]);
        assert_eq!(n.columns["name"], "Port-Channel1");
        assert_eq!(rows[0]["members"], "Ethernet1, Ethernet2, Ethernet9");
        assert_eq!(normalise("lag", &rows[1]).columns["name"], "Port-Channel5");
    }

    #[test]
    fn eos_json_objects_keyed_by_name_become_rows() {
        let v = json!({"interfaces": {"Ethernet1": {"lineProtocolStatus": "up", "interfaceStatus": "connected", "physicalAddress": "00:00:00:00:00:01", "mtu": 9214}, "Ethernet2": {"lineProtocolStatus": "down", "interfaceStatus": "notconnect", "physicalAddress": "00:00:00:00:00:02", "mtu": 9214}}});
        let rows = rows_from_json(&v);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["name"], "Ethernet1");
        let n = normalise("interface", &rows[0]);
        assert_eq!(n.columns["name"], "Ethernet1");
        assert_eq!(n.columns["mac"], "00:00:00:00:00:01");
        assert_eq!(n.columns["mtu"], "9214");
    }

    /// `show vlan | json` as EOS writes it: the number is the key, and what
    /// it holds has a name of its own. The number was lost with the key.
    #[test]
    fn eos_vlan_json_is_a_row_per_vlan_with_its_number_and_ports() {
        let v = json!({"sourceDetail": "", "vlans": {
            "10": {"name": "STAFF", "dynamic": false, "status": "active", "interfaces": {"Ethernet3": {"privatePromoted": false}, "Port-Channel1": {"privatePromoted": false}}},
            "20": {"name": "FINANCE", "dynamic": false, "status": "active", "interfaces": {}},
        }});
        let rows = rows_from_json(&v);
        assert_eq!(rows.len(), 2);
        let n = normalise("vlan", &rows[0]);
        assert_eq!(n.columns["vlan_id"], "10");
        assert_eq!(n.columns["name"], "STAFF");
        assert_eq!(n.columns["state"], "active");
        assert!(
            n.columns["ports"].contains("Ethernet3")
                && n.columns["ports"].contains("Port-Channel1"),
            "{:?}",
            n.columns
        );
        assert_eq!(normalise("vlan", &rows[1]).columns["vlan_id"], "20");
    }

    /// The `result` of `show spanning-tree detail` in JSON from a cEOS-lab
    /// 4.28.14M container, as published with its capture metadata at
    /// https://github.com/svaj/vibe-arista-webui/blob/38857ab1c7590b79667d8be64d2a467048f9792a/arista-api-client/test/fixtures/live/ceos-4.28.14M/show-spanning-tree-detail.json
    /// (MIT). Its publisher zeroed every value under a key naming a MAC,
    /// which is why the bridge's own address reads as zeros here. The
    /// same layout, `detail` and `rootPort` included, is in that
    /// project's DCS-7050TX-64 4.28.13.1M recording.
    ///
    /// That sample is used under its licence:
    ///
    /// MIT License
    ///
    /// Copyright (c) 2026 Chris Svajlenka DBA Devhax Heavy Industries
    ///
    /// Permission is hereby granted, free of charge, to any person obtaining a copy
    /// of this software and associated documentation files (the "Software"), to deal
    /// in the Software without restriction, including without limitation the rights
    /// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
    /// copies of the Software, and to permit persons to whom the Software is
    /// furnished to do so, subject to the following conditions:
    ///
    /// The above copyright notice and this permission notice shall be included in all
    /// copies or substantial portions of the Software.
    ///
    /// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
    /// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
    /// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
    /// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
    /// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
    /// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
    /// SOFTWARE.
    const EOS_STP_DETAIL_CEOS: &str = r#"{
  "spanningTreeInstances": {
    "MST0": {
      "bridge": {"priority": 4096, "macAddress": "00:00:00:00:00:00", "systemIdExtension": 0,
        "detail": {"transmitHoldCount": 6}, "forwardDelay": 15, "helloTime": 2, "maxAge": 20},
      "protocol": "mstp",
      "interfaces": {
        "Ethernet1": {
          "priority": 128, "linkType": "p2p", "state": "forwarding", "cost": 20000, "role": "designated",
          "inconsistentFeatures": {"loopGuard": false, "rootGuard": false, "mstPvstBorder": false, "bridgeAssurance": false},
          "portNumber": 1, "isEdgePort": true,
          "detail": {
            "messageAge": 0, "designatedBridgePriority": 4096, "rateLimitInterval": 10,
            "features": {"linkType": {"default": true, "value": "p2p"}, "bpduGuard": {"default": false, "value": "enabled"}, "bpduFilter": {"default": false, "value": "disabled"}},
            "designatedBridgeAddress": "0e:70:6d:d7:03:fa", "forwardDelay": 15, "maxAge": 20,
            "designatedRootAddress": "0e:70:6d:d7:03:fa", "rateLimitMaxCount": 400, "rateLimitEnabled": true,
            "transitionsToForwarding": 1, "designatedRootPriority": 4096, "designatedPortNumber": 1,
            "designatedPortPriority": 128, "designatedPathCost": {"internalCost": 0, "externalCost": 0},
            "counters": {"bpduRateLimitCount": 0, "bpduOtherError": 0, "bpduReceived": 0, "bpduTaggedError": 0, "bpduSent": 11}
          },
          "boundaryType": "none"
        }
      },
      "detail": {"topologyChanges": 0}
    }
  }
}"#;

    /// A switch that says it runs no spanning tree is a row saying so, where
    /// the command is asked for its trees; one that refuses the command, and
    /// one whose reply has a tree, are not.
    #[test]
    fn a_reply_that_spanning_tree_is_off_is_a_row_that_says_so() {
        let reply = |parser: &str, raw: &str, rows: Vec<Value>| {
            let outcome = crate::run::CommandOutcome {
                status: "ok".into(),
                raw: raw.into(),
                rows,
                duration_ms: 0,
                error: None,
                engine: None,
                finished_ms: 0,
                stall: None,
            };
            rows_of(parser, &outcome)
        };
        let off = "No spanning tree instance exists.\n";
        for (parser, raw, rows) in [
            ("json", off, vec![]),
            ("textfsm:cisco_ios_show_spanning-tree", off, vec![]),
            (
                "json",
                "{\"spanningTreeInstances\": {}}",
                vec![json!({"json": {"spanningTreeInstances": {}}})],
            ),
        ] {
            let rows = reply(parser, raw, rows);
            let n = normalise_all(&["stp".to_string()], &rows);
            assert_eq!(n.len(), 1, "{raw}");
            assert!(n[0].columns.is_empty(), "{:?}", n[0]);
            assert_eq!(n[0].extra["protocol"], NO_SPANNING_TREE);
            assert!(normalise_all(&["interface".to_string()], &rows).is_empty());
        }
        assert!(reply("json", "% Invalid command", vec![]).is_empty());
        let tree: Value = serde_json::from_str(EOS_STP_DETAIL_CEOS).unwrap();
        let rows = reply("json", EOS_STP_DETAIL_CEOS, vec![json!({ "json": tree })]);
        assert_eq!(normalise("stp", &rows[0]).columns["interface"], "Ethernet1");
    }

    /// EOS's spanning tree in JSON is one row per instance and port: the
    /// port's own priority and number, its role and state, and, in
    /// `detail`, the bridge and port it hears, which name the far end of
    /// the cable. A port's own priority is never the bridge's. It was one
    /// row of nested objects, which no column read.
    #[test]
    fn eos_spanning_tree_detail_is_a_row_per_port_with_the_bridge_and_port_it_hears() {
        let v: Value = serde_json::from_str(EOS_STP_DETAIL_CEOS).unwrap();
        let rows = rows_from_json(&v);
        assert_eq!(rows.len(), 1, "{rows:#?}");
        let n = normalise("stp", &rows[0]);
        assert_eq!(n.columns["instance"], "MST0");
        assert_eq!(n.columns["interface"], "Ethernet1");
        assert_eq!(n.columns["role"], "designated");
        assert_eq!(n.columns["state"], "forwarding");
        assert_eq!(n.columns["cost"], "20000");
        assert_eq!(n.columns["bridge_prio"], "4096");
        assert_eq!(n.extra["port_id"], "128.1");
        assert_eq!(n.extra["designated_bridge_mac"], "0e:70:6d:d7:03:fa");
        assert_eq!(n.extra["designated_bridge_priority"], "4096");
        assert_eq!(n.extra["designated_port_id"], "128.1");
        // Zeros are no address: the publisher's redaction, never a bridge.
        assert!(!n.extra.contains_key("bridge_mac"), "{:?}", n.extra);

        // The plain `show spanning-tree` has no `detail`; a root port and
        // the root bridge are said once per instance and reach each row.
        let plain = json!({"spanningTreeInstances": {"MST0": {
        "protocol": "rstp",
        "bridge": {"priority": 32768, "macAddress": "02:00:00:00:00:3c"},
        "rootBridge": {"priority": 4096, "macAddress": "02:00:00:00:00:01"},
        "rootPort": {"portNumber": 13, "interface": "Ethernet13"},
        "interfaces": {
            "Ethernet13": {"priority": 128, "portNumber": 13, "role": "root", "state": "forwarding", "cost": 2000},
            "Ethernet14": {"priority": 128, "portNumber": 14, "role": "alternate", "state": "discarding", "cost": 2000}
        }}}});
        let rows: Vec<Normalised> = rows_from_json(&plain)
            .iter()
            .map(|r| normalise("stp", r))
            .collect();
        assert_eq!(rows.len(), 2, "{rows:#?}");
        let alt = rows
            .iter()
            .find(|n| n.columns["interface"] == "Ethernet14")
            .unwrap();
        assert_eq!(alt.columns["state"], "discarding");
        assert_eq!(alt.columns["root_bridge"], "02:00:00:00:00:01");
        assert_eq!(alt.columns["root_port"], "Ethernet13");
        assert_eq!(alt.extra["bridge_mac"], "02:00:00:00:00:3c");
        assert_eq!(alt.extra["port_id"], "128.14");
        assert!(!alt.extra.contains_key("designated_port_id"));
    }

    /// Junos `show spanning-tree interface | display xml`, reconstructed
    /// from documentation: the element names are those of Juniper's own
    /// YANG for the `get-stp-interface-information` RPC
    /// (https://github.com/Juniper/yang/blob/master/23.2/23.2R1/junos-ex/rpc/junos-ex-rpc-spanning-tree%402023-01-01.yang),
    /// the values invented. Not a capture: unverified until one replaces it.
    const JUNOS_STP_INTERFACE: &str = r#"<rpc-reply xmlns:junos="http://xml.juniper.net/junos/23.2R1/junos">
<stp-interface-information>
<stp-instance>
<instance-id>0</instance-id>
<stp-interfaces>
<stp-interface-entry>
<interface-name>ge-0/0/46</interface-name>
<port-number>559</port-number>
<designated-port-number>513</designated-port-number>
<designated-bridge-mac>02:00:00:00:0d:01</designated-bridge-mac>
<port-cost>20000</port-cost>
<port-state>FWD</port-state>
<port-role>ROOT</port-role>
<port-priority>128</port-priority>
<designated-port-priority>128</designated-port-priority>
<designated-bridge-priority>4096</designated-bridge-priority>
<link-type>Pt-Pt/NONEDGE</link-type>
</stp-interface-entry>
<stp-interface-entry>
<interface-name>ge-0/0/47.0</interface-name>
<port-number>560</port-number>
<designated-port-number>514</designated-port-number>
<designated-bridge-mac>02:00:00:00:0d:01</designated-bridge-mac>
<port-cost>20000</port-cost>
<port-state>BLK</port-state>
<port-role>ALT</port-role>
<port-priority>128</port-priority>
<designated-port-priority>128</designated-port-priority>
<designated-bridge-priority>4096</designated-bridge-priority>
<link-type>Pt-Pt/NONEDGE</link-type>
</stp-interface-entry>
</stp-interfaces>
</stp-instance>
</stp-interface-information>
<cli><banner>{master:0}</banner></cli>
</rpc-reply>"#;

    /// Junos `show spanning-tree bridge | display xml`, reconstructed from
    /// the same YANG (`get-stp-bridge-information`): the CIST's own bridge
    /// and root bridge. Values invented.
    const JUNOS_STP_BRIDGE: &str = r#"<rpc-reply xmlns:junos="http://xml.juniper.net/junos/23.2R1/junos">
<stp-bridge>
<context-id>0</context-id>
<protocol>RSTP</protocol>
<cist-bridge-parameters>
<cist-id>0</cist-id>
<root-port>ge-0/0/46</root-port>
<root-cost>20000</root-cost>
<root-bridge><bridge-priority>4096</bridge-priority><bridge-mac>02:00:00:00:0d:01</bridge-mac></root-bridge>
<this-bridge><bridge-priority>32768</bridge-priority><bridge-mac>02:00:00:00:0a:01</bridge-mac></this-bridge>
<msg-age>1</msg-age>
</cist-bridge-parameters>
</stp-bridge>
<cli><banner>{master:0}</banner></cli>
</rpc-reply>"#;

    /// Each Junos spanning-tree port is a row of the `stp` table only,
    /// with its own port ID and the designated bridge and port it hears;
    /// a logical unit's name is its port's. The bridge reply gives the
    /// bridge's own MAC and the root. Both were one row of everything, in
    /// keys no column or link read.
    #[test]
    fn junos_spanning_tree_xml_names_each_ports_designated_bridge_and_port() {
        let rows = normalise_all(
            &["interface".to_string(), "stp".to_string()],
            &rows_from_xml(JUNOS_STP_INTERFACE).unwrap(),
        );
        assert!(
            rows.iter().all(|n| n.table == "stp"),
            "a spanning-tree port is no interface row: {rows:#?}"
        );
        assert_eq!(rows.len(), 2, "{rows:#?}");
        let root = &rows[0];
        assert_eq!(root.columns["interface"], "ge-0/0/46");
        assert_eq!(root.columns["instance"], "0");
        assert_eq!(root.columns["role"], "ROOT");
        assert_eq!(root.columns["state"], "FWD");
        assert_eq!(root.columns["cost"], "20000");
        assert_eq!(root.extra["port_id"], "128.559");
        assert_eq!(root.extra["designated_bridge_mac"], "02:00:00:00:0d:01");
        assert_eq!(root.extra["designated_port_id"], "128.513");
        assert_eq!(rows[1].columns["interface"], "ge-0/0/47");
        assert_eq!(rows[1].columns["state"], "BLK");

        let bridge: Vec<Normalised> = rows_from_xml(JUNOS_STP_BRIDGE)
            .unwrap()
            .iter()
            .map(|r| normalise("stp", r))
            .collect();
        assert_eq!(bridge.len(), 1, "{bridge:#?}");
        assert_eq!(bridge[0].columns["instance"], "0");
        assert_eq!(bridge[0].columns["root_bridge"], "02:00:00:00:0d:01");
        assert_eq!(bridge[0].columns["root_port"], "ge-0/0/46");
        assert_eq!(bridge[0].columns["bridge_prio"], "32768");
        assert_eq!(bridge[0].extra["bridge_mac"], "02:00:00:00:0a:01");
    }

    #[test]
    fn junos_xml_repeated_elements_become_rows() {
        let xml = r#"<rpc-reply><interface-information><physical-interface><name>ge-0/0/0</name><admin-status>up</admin-status><oper-status>up</oper-status><current-physical-address>00:00:00:00:00:01</current-physical-address></physical-interface><physical-interface><name>ge-0/0/1</name><admin-status>up</admin-status><oper-status>down</oper-status></physical-interface></interface-information></rpc-reply>"#;
        let rows = rows_from_xml(xml).unwrap();
        assert_eq!(rows.len(), 2);
        let n = normalise("interface", &rows[0]);
        assert_eq!(n.columns["name"], "ge-0/0/0");
        assert_eq!(n.columns["admin"], "up");
        assert_eq!(n.columns["oper"], "up");
        assert_eq!(
            n.columns["mac"], "00:00:00:00:00:01",
            "a Junos interface's current address is its MAC"
        );
    }

    /// A Junos router's `show route | display xml` — two tables, a
    /// prefix with an active static and an inactive OSPF entry, ECMP next
    /// hops — reaches the `route` table one row per active entry, the table
    /// name as the VRF. It did not: `rt-destination` had no synonym and the
    /// repeated `route-table` swallowed every `rt` into one row.
    #[test]
    fn junos_route_xml_becomes_one_route_row_per_active_entry() {
        let xml = r#"<rpc-reply><route-information>
          <route-table><table-name>inet.0</table-name><destination-count>2</destination-count>
            <rt><rt-destination>10.0.0.0/24</rt-destination>
              <rt-entry><active-tag>*</active-tag><current-active/><protocol-name>Static</protocol-name><preference>5</preference><age seconds="100">00:01:40</age>
                <nh><selected-next-hop/><to>192.0.2.1</to><via>ge-0/0/0.0</via></nh><nh><to>192.0.2.5</to><via>ge-0/0/1.0</via></nh></rt-entry>
              <rt-entry><protocol-name>OSPF</protocol-name><preference>10</preference><metric>2</metric><nh><to>192.0.2.9</to><via>ge-0/0/2.0</via></nh></rt-entry>
            </rt>
            <rt><rt-destination>0.0.0.0/0</rt-destination><rt-entry><active-tag>*</active-tag><current-active/><protocol-name>Static</protocol-name><preference>5</preference><nh><to>192.0.2.254</to><via>ge-0/0/3.0</via></nh></rt-entry></rt>
          </route-table>
          <route-table><table-name>CUST-A.inet.0</table-name>
            <rt><rt-destination>172.16.0.0/16</rt-destination><rt-entry><active-tag>*</active-tag><current-active/><protocol-name>BGP</protocol-name><preference>170</preference><nh><to>192.0.2.17</to><via>ge-0/0/4.0</via></nh></rt-entry></rt>
          </route-table>
        </route-information></rpc-reply>"#;
        let rows = rows_from_xml(xml).unwrap();
        assert_eq!(rows.len(), 3, "{rows:?}");
        let r: Vec<Normalised> = rows.iter().map(|r| normalise("route", r)).collect();
        assert_eq!(r[0].columns["prefix"], "10.0.0.0/24");
        assert_eq!(r[0].columns["vrf"], "inet.0");
        assert_eq!(r[0].columns["proto"], "Static");
        assert_eq!(r[0].columns["ad"], "5");
        assert_eq!(r[0].columns["next_hop"], "192.0.2.1, 192.0.2.5");
        assert_eq!(r[0].columns["interface"], "ge-0/0/0.0, ge-0/0/1.0");
        assert_eq!(r[1].columns["prefix"], "0.0.0.0/0");
        assert_eq!(r[2].columns["vrf"], "CUST-A.inet.0");
        assert_eq!(r[2].columns["proto"], "BGP");
        assert_eq!(r[2].columns["next_hop"], "192.0.2.17");
    }

    /// Forwarding tables in their own words become the RIB's.
    #[test]
    fn a_forwarding_table_row_speaks_the_ribs_vocabulary() {
        // IOS `show ip cef`: attached, receive, drop, an ECMP pair, a plain next hop.
        let cef = |nh: &[&str], ifs: &[&str]| json!({"ip_address": "10.0.0.0", "prefix_length": "24", "nexthop": nh, "interface": ifs});
        let n = normalise("fib", &cef(&["attached"], &["GigabitEthernet0/1"]));
        assert_eq!(
            (
                n.columns["proto"].as_str(),
                n.columns["interface"].as_str(),
                n.columns.get("next_hop")
            ),
            ("connected", "GigabitEthernet0/1", None)
        );
        let n = normalise("fib", &cef(&["receive"], &["GigabitEthernet0/1"]));
        assert_eq!(n.columns["proto"], "local");
        let n = normalise("fib", &cef(&["drop"], &[]));
        assert_eq!(
            (n.columns["interface"].as_str(), n.columns.get("next_hop")),
            ("Null0", None)
        );
        let n = normalise("fib", &cef(&["no route"], &[]));
        assert_eq!(n.columns["interface"], "Null0");
        let n = normalise(
            "fib",
            &cef(
                &["192.0.2.1", "192.0.2.5"],
                &["GigabitEthernet0/1", "GigabitEthernet0/2"],
            ),
        );
        assert_eq!(
            (
                n.columns["next_hop"].as_str(),
                n.columns["interface"].as_str(),
                n.columns["prefix"].as_str(),
                n.columns["mask"].as_str()
            ),
            (
                "192.0.2.1, 192.0.2.5",
                "GigabitEthernet0/1, GigabitEthernet0/2",
                "10.0.0.0",
                "24"
            )
        );
        // NX-OS `show forwarding ipv4 route`.
        let n = normalise(
            "fib",
            &json!({"ip_address": "10.1.0.0", "prefix_length": "16", "nexthop": ["Attached"], "interface": ["Vlan10"]}),
        );
        assert_eq!(n.columns["proto"], "connected");
        // Junos `show route forwarding-table`: the nh-type decides.
        let xml = r#"<rpc-reply><forwarding-table-information><route-table><table-name>default.inet</table-name><address-family>Internet</address-family>
          <rt-entry><rt-destination>default</rt-destination><destination-type>perm</destination-type><nh><nh-type>rjct</nh-type><nh-index>36</nh-index></nh></rt-entry>
          <rt-entry><rt-destination>10.0.0.0/24</rt-destination><destination-type>user</destination-type><nh><nh-type>ucst</nh-type><nh-index>581</nh-index><to>192.0.2.1</to><via>ge-0/0/0.0</via></nh></rt-entry>
          <rt-entry><rt-destination>192.0.2.0/30</rt-destination><destination-type>intf</destination-type><nh><nh-type>rslv</nh-type><nh-index>582</nh-index><via>ge-0/0/0.0</via></nh></rt-entry>
          <rt-entry><rt-destination>192.0.2.2/32</rt-destination><destination-type>intf</destination-type><nh><nh-type>locl</nh-type><nh-index>583</nh-index></nh></rt-entry>
        </route-table></forwarding-table-information></rpc-reply>"#;
        let rows = rows_from_xml(xml).unwrap();
        let r: Vec<Normalised> = rows.iter().map(|r| normalise("fib", r)).collect();
        assert_eq!(r.len(), 4, "{rows:?}");
        assert_eq!(
            (
                r[0].columns["prefix"].as_str(),
                r[0].columns["interface"].as_str(),
                r[0].columns["vrf"].as_str()
            ),
            ("default", "Null0", "default.inet")
        );
        assert_eq!(
            (
                r[1].columns["prefix"].as_str(),
                r[1].columns["next_hop"].as_str(),
                r[1].columns["interface"].as_str()
            ),
            ("10.0.0.0/24", "192.0.2.1", "ge-0/0/0.0")
        );
        assert_eq!(
            (
                r[2].columns["proto"].as_str(),
                r[2].columns["interface"].as_str()
            ),
            ("connected", "ge-0/0/0.0")
        );
        assert_eq!(r[3].columns["proto"], "local");
    }

    /// A kernel's routes say what they are in iproute2's words.
    #[test]
    fn iproute2_rows_say_connected_local_and_drop() {
        for table in ["route", "fib"] {
            let n = normalise(
                table,
                &json!({"dst": "192.0.2.0/24", "dev": "eth0", "protocol": "kernel", "scope": "link", "prefsrc": "192.0.2.11"}),
            );
            assert_eq!(
                (
                    n.columns["proto"].as_str(),
                    n.columns["interface"].as_str(),
                    n.columns.get("next_hop")
                ),
                ("connected", "eth0", None),
                "{table}"
            );
            let n = normalise(
                table,
                &json!({"type": "local", "dst": "192.0.2.11", "dev": "eth0", "table": "local", "protocol": "kernel", "scope": "host"}),
            );
            assert_eq!(n.columns["proto"], "local");
            let n = normalise(
                table,
                &json!({"type": "blackhole", "dst": "10.0.0.0/8", "protocol": "static"}),
            );
            assert_eq!(n.columns["interface"], "Null0");
            let n = normalise(
                table,
                &json!({"dst": "default", "gateway": "192.0.2.1", "dev": "eth0", "protocol": "dhcp", "metric": 100}),
            );
            assert_eq!(
                (n.columns["proto"].as_str(), n.columns["next_hop"].as_str()),
                ("dhcp", "192.0.2.1")
            );
        }
    }

    /// The ASA's `show interface` and the AireOS controller's
    /// `show interface summary` carry addresses their catalogs never fed.
    #[test]
    fn an_asa_and_an_aireos_interface_row_give_an_address() {
        let asa = normalise(
            "ip_address",
            &json!({"interface": "GigabitEthernet0/0", "interface_zone": "outside", "link_status": "up", "protocol_status": "up", "mac_address": "0000.0000.0a01", "mtu": "1500", "ip_address": "198.51.100.2", "netmask": "255.255.255.0"}),
        );
        assert_eq!(
            (
                asa.columns["interface"].as_str(),
                asa.columns["ip"].as_str(),
                asa.columns["prefixlen"].as_str()
            ),
            ("GigabitEthernet0/0", "198.51.100.2", "255.255.255.0")
        );
        assert_eq!(asa.extra["interface_zone"], "outside");
        let wlc = normalise(
            "ip_address",
            &json!({"int_count": "3", "name": "management", "port": "1", "vlan_id": "10", "ip_address": "192.0.2.5", "type": "Static", "ap_mgr": "Yes", "guest": "No"}),
        );
        assert_eq!(
            (
                wlc.columns["interface"].as_str(),
                wlc.columns["ip"].as_str()
            ),
            ("management", "192.0.2.5")
        );
    }

    /// A command read as XML that answered in text (PAN-OS's CLI over SSH,
    /// where only the XML API answers in XML) gives no facts, not one row
    /// holding the whole reply.
    /// CDP's `neighbor_description` is the neighbour's software version,
    /// and most LLDP templates' the system description: never a port's.
    #[test]
    fn a_cdp_neighbour_s_software_version_is_not_its_port_description() {
        let cdp = json!({"neighbor_name": "ACC-C1", "local_interface": "TenGigabitEthernet1/1/1", "neighbor_interface": "TenGigabitEthernet1/1/1", "platform": "cisco C9200-48P", "neighbor_description": "Cisco IOS Software [Cupertino], Catalyst L3 Switch Software (CAT9K_LITE_IOSXE), Version 17.9.4a"});
        let n = normalise("neighbor", &cdp);
        assert_eq!(n.columns.get("rem_port_descr"), None, "{n:?}");
        assert_eq!(
            n.columns.get("rem_platform").map(String::as_str),
            Some("cisco C9200-48P")
        );
        let eos = json!({"local_interface": "Ethernet1", "neighbor_interface": "Ethernet49/1", "neighbor_name": "SPINE-1", "neighbor_description": "Arista Networks EOS version 4.31.2F running on an Arista Networks DCS-7050SX3"});
        let n = normalise("neighbor", &eos);
        assert_eq!(n.columns.get("rem_port_descr"), None, "{n:?}");
        assert!(
            n.columns
                .get("rem_platform")
                .is_some_and(|p| p.starts_with("Arista Networks EOS")),
            "{n:?}"
        );
    }

    /// An IOS access list's rules, as ntc's template reads them, with one
    /// source, one destination and their ports.
    #[test]
    fn an_access_list_rule_has_one_source_and_one_destination() {
        let ext = json!({"acl_type": "Extended", "acl_name": "MGMT-SSH", "line_num": "10", "action": "permit", "protocol": "tcp", "src_network": "10.255.1.0", "src_wildcard": "0.0.0.255", "dst_any": "any", "dst_port_match": "eq", "dst_port": "22", "matches": "412"});
        let n = normalise("acl", &ext);
        assert_eq!(
            (
                n.columns["name"].as_str(),
                n.columns["seq"].as_str(),
                n.columns["src"].as_str(),
                n.columns["dst"].as_str(),
                n.columns["dst_port"].as_str(),
                n.columns["hits"].as_str()
            ),
            ("MGMT-SSH", "10", "10.255.1.0/24", "any", "eq 22", "412")
        );
        let host = normalise(
            "acl",
            &json!({"acl_type": "Standard", "acl_name": "NTP", "line_num": "10", "action": "permit", "src_host": "10.100.0.10"}),
        );
        assert_eq!(host.columns["src"], "10.100.0.10/32");
        let odd = normalise(
            "acl",
            &json!({"acl_name": "X", "line_num": "5", "action": "deny", "protocol": "ip", "src_network": "10.0.0.0", "src_wildcard": "0.255.0.255", "dst_network_object_group_name": "SERVERS", "dst_port_match": "range", "dst_port_range_start": "1000", "dst_port_range_end": "2000"}),
        );
        assert_eq!(
            (
                odd.columns["src"].as_str(),
                odd.columns["dst"].as_str(),
                odd.columns["dst_port"].as_str()
            ),
            (
                "10.0.0.0 0.255.0.255",
                "object-group SERVERS",
                "range 1000 2000"
            )
        );
    }

    /// An err-disabled port's state is operational, its reason kept.
    #[test]
    fn an_err_disabled_port_is_down_by_the_switch_s_doing_with_its_reason() {
        let n = normalise(
            "interface",
            &json!({"interface": "Gi1/0/5", "name": "USER-PORT", "status": "err-disabled", "port_error": "bpduguard"}),
        );
        assert_eq!(
            n.columns.get("oper").map(String::as_str),
            Some("err-disabled"),
            "{n:?}"
        );
        assert_eq!(n.columns.get("admin"), None);
        assert_eq!(n.extra["port_error"], "bpduguard");
    }

    /// Junos closes a reply with `<cli><banner>{master:0}</banner></cli>`
    /// beside the answer; that is the CLI's, not a row.
    #[test]
    fn a_junos_reply_s_cli_banner_is_not_part_of_its_rows() {
        let xml = r#"<rpc-reply xmlns:junos="http://xml.juniper.net/junos/21.4R0/junos">
    <lldp-neighbors-information junos:style="brief">
        <lldp-neighbor-information><lldp-local-port-id>ge-0/1/0</lldp-local-port-id><lldp-remote-port-id>Gi1/0/1</lldp-remote-port-id></lldp-neighbor-information>
        <lldp-neighbor-information><lldp-local-port-id>ge-0/0/0</lldp-local-port-id><lldp-remote-port-id>513</lldp-remote-port-id></lldp-neighbor-information>
    </lldp-neighbors-information>
    <cli>
        <banner>{master:0}</banner>
    </cli>
</rpc-reply>"#;
        let rows = rows_from_xml(xml).unwrap();
        assert_eq!(rows.len(), 2, "{rows:#?}");
        assert_eq!(rows[1]["lldp_local_port_id"], "ge-0/0/0");
        let one = r#"<rpc-reply><system-information><host-name>ACC-J1</host-name><serial-number>FAKEJN0071</serial-number></system-information><cli><banner>{master:0}</banner></cli></rpc-reply>"#;
        let rows = rows_from_xml(one).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["host_name"], "ACC-J1");
    }

    #[test]
    fn a_text_answer_to_an_xml_command_is_no_rows() {
        let outcome = crate::run::CommandOutcome {
            status: "ok".into(),
            rows: vec![json!({"xml": "Name: eth1\nState: up\n"})],
            ..Default::default()
        };
        assert!(rows_of("xml", &outcome).is_empty());
        let outcome = crate::run::CommandOutcome {
            status: "ok".into(),
            rows: vec![json!({"xml": "<r><a><n>1</n></a><a><n>2</n></a></r>"})],
            ..Default::default()
        };
        assert_eq!(rows_of("xml", &outcome).len(), 2);
    }

    /// `show ip interface` through its template: an interface with a list
    /// applied each way is two bindings, one with none is no binding.
    #[test]
    fn an_interface_s_inbound_and_outbound_lists_are_a_binding_each() {
        let rows = vec![
            json!({"INTERFACE": "GigabitEthernet0/0/0", "INBOUND_ACL": "WAN-IN", "OUTGOING_ACL": "101"}),
            json!({"INTERFACE": "GigabitEthernet0/0/1", "INBOUND_ACL": "", "OUTGOING_ACL": ""}),
        ];
        let got: Vec<(String, String, String)> = normalise_all(&["fw_binding".to_string()], &rows)
            .iter()
            .map(|n| {
                (
                    n.columns["policy"].clone(),
                    n.columns["interface"].clone(),
                    n.columns["direction"].clone(),
                )
            })
            .collect();
        assert_eq!(
            got,
            vec![
                (
                    "WAN-IN".to_string(),
                    "GigabitEthernet0/0/0".to_string(),
                    "in".to_string()
                ),
                ("101".into(), "GigabitEthernet0/0/0".into(), "out".into())
            ]
        );
        let asa = normalise_all(
            &["fw_binding".to_string()],
            &[json!({"access_list": "outside_in", "direction": "in", "interface": "outside"})],
        );
        assert_eq!(asa.len(), 1);
    }

    /// A reply with facts of two kinds: a row that names its table goes
    /// only there, and the name is not kept as one of its facts.
    #[test]
    fn a_row_that_names_its_table_goes_only_there() {
        let rows = vec![
            json!({"_table": "acl", "acl_name": "MGMT-IN", "seq": "allow-ssh", "action": "permit"}),
            json!({"_table": "policy_route", "seq": "FBF to-isp-b", "action_vrf": "ISP-B"}),
        ];
        let n = normalise_all(&["acl".to_string(), "policy_route".to_string()], &rows);
        let got: Vec<(&str, &str)> = n
            .iter()
            .map(|n| (n.table.as_str(), n.columns["seq"].as_str()))
            .collect();
        assert_eq!(
            got,
            vec![("acl", "allow-ssh"), ("policy_route", "FBF to-isp-b")]
        );
        assert!(n.iter().all(|n| !n.extra.contains_key("_table")), "{n:#?}");
    }

    /// A Junos device's filters read from its configuration and its
    /// counters from `show firewall`, joined once both have answered: a
    /// counter one term counts into is that term's hits, from the counters'
    /// command; one two terms share is neither's own, so each keeps the
    /// total beside it; an interface-specific filter's copies, one per
    /// interface, add up; a counter no term names stays as it came. No
    /// counter is a rule of its own once its term has it.
    #[test]
    fn a_junos_counter_becomes_the_hits_of_the_term_that_counts_into_it() {
        let config = crate::readers::junos::filters(
            r#"<rpc-reply><configuration><firewall><family><inet>
              <filter><name>MGMT-IN</name>
                <term><name>allow-ssh</name><from><protocol>tcp</protocol><destination-port>ssh</destination-port></from><then><count>mgmt-accepted</count><accept/></then></term>
                <term><name>allow-snmp</name><from><protocol>udp</protocol><destination-port>snmp</destination-port></from><then><count>mgmt-accepted</count><accept/></then></term>
                <term><name>allow-icmp</name><from><protocol>icmp</protocol></from><then><accept/></then></term>
                <term><name>deny-rest</name><then><count>mgmt-denied</count><discard/></then></term>
              </filter>
              <filter><name>EDGE-IN</name><interface-specific/>
                <term><name>drop-bogons</name><from><source-prefix-list><name>BOGONS</name></source-prefix-list></from><then><count>bogons</count><discard/></then></term>
              </filter>
            </inet></family></firewall></configuration></rpc-reply>"#,
        );
        let counters = crate::readers::junos::firewall_counters(
            r#"<rpc-reply><firewall-information>
              <filter-information><filter-name>MGMT-IN</filter-name>
                <counter><counter-name>mgmt-accepted</counter-name><byte-count>9000</byte-count><packet-count>100</packet-count></counter>
                <counter><counter-name>mgmt-denied</counter-name><byte-count>600</byte-count><packet-count>7</packet-count></counter>
              </filter-information>
              <filter-information><filter-name>EDGE-IN-ge-0/0/0.0-i</filter-name>
                <counter><counter-name>bogons-ge-0/0/0.0-i</counter-name><byte-count>400</byte-count><packet-count>5</packet-count></counter>
              </filter-information>
              <filter-information><filter-name>EDGE-IN-ge-0/0/1.0-i</filter-name>
                <counter><counter-name>bogons-ge-0/0/1.0-i</counter-name><byte-count>240</byte-count><packet-count>3</packet-count></counter>
              </filter-information>
              <filter-information><filter-name>UNREAD</filter-name>
                <counter><counter-name>elsewhere</counter-name><byte-count>64</byte-count><packet-count>1</packet-count></counter>
              </filter-information>
            </firewall-information></rpc-reply>"#,
        );
        let mut rows: Vec<(&str, Normalised)> = normalise_all(&["acl".to_string()], &config)
            .into_iter()
            .map(|n| ("show_configuration_firewall", n))
            .collect();
        rows.extend(
            normalise_all(&["acl".to_string()], &counters)
                .into_iter()
                .map(|n| ("show_firewall", n)),
        );
        across_commands(&mut rows, |s| s);
        let got: Vec<[String; 4]> = rows
            .iter()
            .map(|(s, n)| {
                [
                    s.to_string(),
                    n.columns["name"].clone(),
                    n.columns["seq"].clone(),
                    n.columns.get("hits").cloned().unwrap_or_default(),
                ]
            })
            .collect();
        let want = [
            ["show_configuration_firewall", "MGMT-IN", "allow-ssh", ""],
            ["show_configuration_firewall", "MGMT-IN", "allow-snmp", ""],
            ["show_configuration_firewall", "MGMT-IN", "allow-icmp", ""],
            ["show_configuration_firewall", "MGMT-IN", "deny-rest", "7"],
            ["show_configuration_firewall", "EDGE-IN", "drop-bogons", "8"],
            ["show_firewall", "UNREAD", "counter elsewhere", "1"],
        ];
        assert_eq!(got, want.map(|r| r.map(String::from)));
        let (deny, shared, bogons) = (&rows[3].1, &rows[0].1, &rows[4].1);
        assert_eq!(
            (deny.extra.get("bytes"), deny.extra.get("hits_from")),
            (Some(&json!("600")), Some(&json!("show_firewall")))
        );
        assert_eq!(
            (
                shared.extra.get("counter_hits"),
                shared.extra.get("counter_shared_with")
            ),
            (Some(&json!("100")), Some(&json!("allow-snmp")))
        );
        assert_eq!(
            rows[1].1.extra.get("counter_shared_with"),
            Some(&json!("allow-ssh"))
        );
        assert_eq!(bogons.extra.get("bytes"), Some(&json!("640")));
        assert!(
            rows[2].1.extra.get("hits_from").is_none(),
            "a term that counts nothing has no hits"
        );
    }

    /// One filter name in `family inet` and in `family inet6`, each with a
    /// term counting into a counter of one name (reconstructed from the
    /// firewall filter documentation, not captured). `show firewall` names
    /// a counter by its filter and its own name only, so which family
    /// counted what cannot be told: neither term's hits are its own, each
    /// keeps the total beside it, and the term it shares it with is named
    /// with its family, since its name alone is this term's own.
    #[test]
    fn a_counter_named_in_two_families_is_neither_term_s_own() {
        let config = crate::readers::junos::filters(
            r#"<rpc-reply><configuration><firewall><family>
              <inet><filter><name>PROTECT-RE</name><term><name>deny-rest</name><then><count>denied</count><discard/></then></term></filter></inet>
              <inet6><filter><name>PROTECT-RE</name><term><name>deny-rest</name><then><count>denied</count><discard/></then></term></filter></inet6>
            </family></firewall></configuration></rpc-reply>"#,
        );
        let counters = crate::readers::junos::firewall_counters(
            r#"<rpc-reply><firewall-information>
              <filter-information><filter-name>PROTECT-RE</filter-name><counter><counter-name>denied</counter-name><byte-count>600</byte-count><packet-count>7</packet-count></counter></filter-information>
              <filter-information><filter-name>PROTECT-RE</filter-name><counter><counter-name>denied</counter-name><byte-count>400</byte-count><packet-count>5</packet-count></counter></filter-information>
            </firewall-information></rpc-reply>"#,
        );
        let mut rows: Vec<(&str, Normalised)> = normalise_all(&["acl".to_string()], &config)
            .into_iter()
            .map(|n| ("show_configuration_firewall", n))
            .collect();
        rows.extend(
            normalise_all(&["acl".to_string()], &counters)
                .into_iter()
                .map(|n| ("show_firewall", n)),
        );
        across_commands(&mut rows, |s| s);
        assert_eq!(rows.len(), 2, "{rows:#?}");
        let (v4, v6) = (&rows[0].1, &rows[1].1);
        assert_eq!(
            (v4.columns.get("hits"), v6.columns.get("hits")),
            (None, None)
        );
        assert_eq!(
            (v4.extra.get("counter_hits"), v6.extra.get("counter_hits")),
            (Some(&json!("12")), Some(&json!("12")))
        );
        assert_eq!(
            (
                v4.extra.get("counter_shared_with"),
                v6.extra.get("counter_shared_with")
            ),
            (
                Some(&json!("deny-rest (ipv6)")),
                Some(&json!("deny-rest (ipv4)"))
            )
        );
    }

    /// An inventory names each item it lists (`module 0/RSP0/CPU0`,
    /// `Chassis`, `Switch 1`), never the device: from any vendor's `show
    /// inventory` the device takes its serial and model, and no host name.
    /// EOS `show lacp neighbor | json`, in the shape Arista documents and
    /// the simulator answers with: each member's partner is a neighbour row
    /// of protocol LACP, its system ID's MAC and its port number, and the
    /// bundles are still bundles.
    #[test]
    fn an_eos_lacp_partner_is_a_neighbour_row() {
        let raw = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../corelens-sim/networks/site-ftd-eos/core-sw/show-lacp-neighbor-json.txt"),
        )
        .unwrap();
        let doc: Value = serde_json::from_str(&raw).unwrap();
        let step = corelens_catalog::Step {
            id: "show_lacp_neighbor".into(),
            cmd: "show lacp neighbor".into(),
            gate: "always".into(),
            because: vec![],
            parser: "json".into(),
            feeds: vec!["lag".into(), "neighbor".into()],
            weight: corelens_catalog::schema::Weight::Light,
            timeout: 30,
            verified: corelens_catalog::schema::Verified::Docs,
            context: None,
            scope: None,
        };
        let got = rows_for_step(&step, &rows_from_json(&doc));
        let n: Vec<_> = got.iter().filter(|n| n.table == "neighbor").collect();
        assert_eq!(n.len(), 2, "{got:#?}");
        let col = |i: usize, k: &str| n[i].columns.get(k).cloned().unwrap_or_default();
        assert_eq!(col(0, "local_if"), "Ethernet1");
        assert_eq!(col(0, "proto"), "lacp");
        assert_eq!(col(0, "rem_chassis_id"), "02-00-92-00-03-01");
        assert_eq!(col(0, "rem_port_id"), "3");
        assert_eq!(col(1, "local_if"), "Ethernet2");
        assert_eq!(col(1, "rem_port_id"), "4");
        assert!(got.iter().any(|n| n.table == "lag"), "{got:#?}");
        assert!(
            got.iter()
                .filter(|n| n.table == "neighbor")
                .all(|n| n.columns.contains_key("rem_chassis_id")),
            "a bundle row reached the neighbour table: {got:#?}"
        );
    }

    #[test]
    fn an_inventory_item_s_name_is_never_the_device_s_host_name() {
        for cmd in [
            "show inventory",
            "admin show inventory",
            "show inventory all",
        ] {
            let step = corelens_catalog::Step {
                id: "show_inventory".into(),
                cmd: cmd.into(),
                gate: "always".into(),
                because: vec![],
                parser: "textfsm:cisco_xr_admin_show_inventory".into(),
                feeds: vec!["device".into()],
                weight: corelens_catalog::schema::Weight::Light,
                timeout: 30,
                verified: corelens_catalog::schema::Verified::Lab,
                context: None,
                scope: None,
            };
            let rows = vec![
                serde_json::json!({"name": "module 0/RSP0/CPU0", "descr": "Route Switch Processor", "pid": "A9K-RSP440-SE", "vid": "V05", "sn": "FAKE0RSP001"}),
            ];
            let got = rows_for_step(&step, &rows);
            assert!(!got.is_empty(), "{cmd}");
            assert!(
                got.iter().all(|n| !n.columns.contains_key("hostname")),
                "{cmd}: {got:#?}"
            );
            // It is kept as what it is, the item's name: it says which of
            // the rows is the chassis.
            assert!(
                got.iter()
                    .all(|n| n.extra.get("inventory_item").and_then(|v| v.as_str())
                        == Some("module 0/RSP0/CPU0")),
                "{cmd}: {got:#?}"
            );
        }
    }

    /// A chassis with its modules, as `show chassis hardware | display xml`
    /// prints one (reconstructed from Junos documentation, not captured):
    /// one row, the chassis's serial and model, and no hostname, since
    /// `Chassis`, `Routing Engine 0` and `FPC 0` name the items.
    #[test]
    fn a_junos_chassis_inventory_is_one_row_of_serial_and_model() {
        let x = r#"<rpc-reply xmlns:junos="http://xml.juniper.net/junos/21.4R0/junos"><chassis-inventory xmlns="http://xml.juniper.net/junos/21.4R0/junos-chassis"><chassis junos:style="inventory"><name>Chassis</name><serial-number>FAKEJN0001</serial-number><description>MX204</description><chassis-module><name>Routing Engine 0</name><serial-number>FAKERE0001</serial-number><description>RE-S-1600x8</description></chassis-module><chassis-module><name>FPC 0</name><serial-number>FAKEFPC001</serial-number><description>MPC-4XQ-12XE</description><chassis-sub-module><name>PIC 0</name><description>4xQSFP28</description></chassis-sub-module></chassis-module></chassis></chassis-inventory><cli><banner></banner></cli></rpc-reply>"#;
        let rows = rows_from_xml(x).unwrap();
        assert_eq!(rows.len(), 1, "{rows:#?}");
        let n = normalise("device", &rows[0]);
        assert_eq!(
            (
                n.columns.get("serial").map(String::as_str),
                n.columns.get("model").map(String::as_str)
            ),
            (Some("FAKEJN0001"), Some("MX204"))
        );
        assert!(!n.columns.contains_key("hostname"), "{n:#?}");
    }

    /// A PAN-OS security rule's service entry is
    /// `application/protocol/source-port/destination-port`; a source port
    /// other than `any` is kept beside the service, as `source <ports>`.
    /// A NAT rule's entries are left as they were.
    #[test]
    fn a_panos_rule_keeps_a_service_s_source_port() {
        let n = normalise(
            "fw_policy",
            &json!({"name": "\"syslog-in; index: 3\"", "application_service": "[ any/udp/514/514 ssl/tcp/any/443 any/tcp/1024-65535/any ]"}),
        );
        assert_eq!(
            n.columns.get("services").map(String::as_str),
            Some("udp/514 source 514, tcp/443, tcp source 1024-65535"),
            "{n:#?}"
        );
        let n = normalise(
            "nat_rule",
            &json!({"seq": "\"dnat-web; index: 1\"", "service": "0:tcp/any/443"}),
        );
        assert_eq!(
            n.columns.get("service").map(String::as_str),
            Some("tcp/443"),
            "{n:#?}"
        );
    }

    #[test]
    fn panos_xml_entries_carry_their_name_attribute() {
        let xml = r#"<response status="success"><result><entries><entry name="ethernet1/1"><zone>trust</zone><ip>192.0.2.1/24</ip></entry><entry name="ethernet1/2"><zone>untrust</zone><ip>198.51.100.1/24</ip></entry></entries></result></response>"#;
        let rows = rows_from_xml(xml).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1]["name"], "ethernet1/2");
        assert_eq!(rows[1]["zone"], "untrust");
    }

    #[test]
    fn every_feed_gets_every_row_and_the_raw_config_none() {
        let all = normalise_all(
            &["interface".into(), "ip_address".into(), "raw_config".into()],
            &[
                json!({"interface": "Vlan10", "ip_address": "192.0.2.1", "status": "up", "proto": "up"}),
            ],
        );
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].table, "interface");
        assert_eq!(all[1].table, "ip_address");
        assert_eq!(all[1].columns["ip"], "192.0.2.1");
    }
}
