//! Corelens's own readers: output no ntc template reads, read in
//! Rust. A catalog names one as `parser: reader:<name>`; the session is
//! asked for the reply's text alone and the reply is read here, by
//! `run::settle`, the same way for a live collection and an offline import.

pub mod aaa;
pub mod acl;
pub mod aireos;
pub mod aoscx;
pub mod arubaos;
pub mod asa;
pub mod cisco;
pub mod cumulus;
pub mod exos;
pub mod fortigate;
pub mod fortinet;
pub mod fortios_cli;
pub mod fortiswitch;
pub mod frr;
pub mod hosts;
pub mod icx;
pub mod ios_crypto;
pub mod iosxr;
pub mod junos;
pub mod nvue;
pub mod onyx;
pub mod panos;
pub mod panos_objects;
pub mod routers;
pub mod sonic;
pub(crate) mod text;
pub mod unifi;
pub mod viptela;
pub mod vrp;

use serde_json::Value;

/// Read one reply with the named reader. A reader that stops on a reply
/// it cannot read fails that reply only: it is a parse error for the one
/// command, and the device's other commands and the run's other devices
/// go on.
pub fn read(name: &str, raw: &str) -> Result<Vec<Value>, String> {
    contained(name, || read_reply(name, raw))
}

/// What `reading` gives, or, where it panics, an error naming the reader.
/// The panic is still reported by the process's own hook.
fn contained<T>(name: &str, reading: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(reading)).unwrap_or_else(|_| {
        Err(format!(
            "the reader {name} stopped on a reply it could not read"
        ))
    })
}

fn read_reply(name: &str, raw: &str) -> Result<Vec<Value>, String> {
    match name {
        "cisco_ip_policy" => Ok(cisco::ip_policy(raw)),
        "ios_interfaces_trunk" => Ok(cisco::ios_interfaces_trunk(raw)),
        "ios_default_gateway" => Ok(cisco::ios_default_gateway(raw)),
        "config_hostname" => Ok(cisco::config_hostname(raw)),
        "ios_stp_detail" => Ok(cisco::ios_stp_detail(raw)),
        "vrp_display_stp" => Ok(vrp::display_stp(raw)),
        // Comware and Huawei VRP, from their command references.
        "comware_vlan_brief" => Ok(vrp::comware_vlan_brief(raw)),
        "comware_link_aggregation" => Ok(vrp::comware_link_aggregation(raw)),
        "aireos_client_summary" => Ok(aireos::client_summary(raw)),
        "comware_lldp_neighbor" => Ok(vrp::comware_lldp_neighbor(raw)),
        "comware_manuinfo" => Ok(vrp::comware_manuinfo(raw)),
        "huawei_esn" => Ok(vrp::huawei_esn(raw)),
        "comware_version" => Ok(vrp::comware_version(raw)),
        "vrp_ip_interface_brief" => Ok(vrp::ip_interface_brief(raw)),
        "vrp_ospf_peer" => Ok(vrp::ospf_peer(raw)),
        "vrp_vrrp" => Ok(vrp::vrrp(raw)),
        "huawei_arp" => Ok(vrp::huawei_arp(raw)),
        "huawei_routing_table" => Ok(vrp::huawei_routing_table(raw)),
        "huawei_lldp_neighbor" => Ok(vrp::huawei_lldp_neighbor(raw)),
        "huawei_eth_trunk" => Ok(vrp::huawei_eth_trunk(raw)),
        // Other vendors' replies no template reads, from their guides.
        "exos_version" => Ok(exos::version(raw)),
        "exos_switch" => Ok(exos::switch(raw)),
        "exos_lldp_neighbors" => Ok(exos::lldp_neighbors(raw)),
        "exos_iproute" => Ok(exos::iproute(raw)),
        "icx_ip_route" => Ok(icx::ip_route(raw)),
        "icx_lldp_detail" => Ok(icx::lldp_detail(raw)),
        "icx_span" => Ok(icx::span(raw)),
        "arubaos_version" => Ok(arubaos::controller_version(raw)),
        "arubaos_vlan" => Ok(arubaos::controller_vlan(raw)),
        "arubaos_route" => Ok(arubaos::controller_route(raw)),
        "aoss_version" => Ok(arubaos::switch_version(raw)),
        "aoss_modules" => Ok(arubaos::switch_modules(raw)),
        "aoss_spanning_tree" => Ok(arubaos::switch_spanning_tree(raw)),
        "aoss_port_vlans" => Ok(arubaos::switch_port_vlans(raw)),
        "aoss_port_names" => Ok(arubaos::switch_port_names(raw)),
        "aoss_ospf_neighbor" => Ok(arubaos::switch_ospf_neighbor(raw)),
        "aoss_bgp_summary" => Ok(arubaos::switch_bgp_summary(raw)),
        "viptela_system_status" => Ok(viptela::system_status(raw)),
        "viptela_ip_route" => Ok(viptela::ip_route(raw)),
        "iosxr_bgp_summary" => Ok(iosxr::bgp_summary(raw)),
        "iosxr_ipv6_route" => Ok(iosxr::ipv6_route(raw)),
        "routeros_routerboard" => Ok(routers::routeros_routerboard(raw)),
        "routeros_routes" => Ok(routers::routeros_routes(raw)),
        "routeros_bgp_sessions" => Ok(routers::routeros_bgp_sessions(raw)),
        "vyos_version" => Ok(routers::vyos_version(raw)),
        "dell_os10_version" => Ok(routers::dell_os10_version(raw)),
        "ios_aaa_servers" => Ok(cisco::ios_aaa_servers(raw)),
        "ios_ipv6_access_lists" => Ok(cisco::ios_ipv6_access_lists(raw)),
        // Access lists and where they apply, AAA servers: NX-OS, EOS and
        // the configuration lines IOS, NX-OS and EOS share.
        "ios_ipv6_interface_acls" => Ok(acl::ios_ipv6_interface_acls(raw)),
        "nxos_access_lists" => Ok(acl::nxos_access_lists(raw)),
        "eos_access_lists" => Ok(acl::eos_access_lists(raw)),
        "config_acl_bindings" => Ok(acl::config_bindings(raw)),
        "config_aaa_servers" => Ok(aaa::config_aaa_servers(raw)),
        "nxos_aaa_server_statistics" => Ok(aaa::nxos_server_statistics(raw)),
        "ios_glbp_brief" => Ok(cisco::ios_glbp_brief(raw)),
        "ios_stackwise_virtual" => Ok(cisco::ios_stackwise_virtual(raw)),
        "ios_device_tracking" => Ok(cisco::ios_device_tracking(raw)),
        "ios_device_sensor" => Ok(cisco::ios_device_sensor(raw)),
        "iosxe_ap_lldp_neighbors" => Ok(cisco::iosxe_ap_lldp_neighbors(raw)),
        "ios_lacp_neighbor" => Ok(cisco::ios_lacp_neighbor(raw)),
        "ios_lacp_internal" => Ok(cisco::ios_lacp_internal(raw)),
        "ios_lacp_sys_id" => Ok(cisco::ios_lacp_sys_id(raw)),
        "asa_access_list" => Ok(asa::access_list(raw)),
        "aoscx_lldp_detail" => Ok(aoscx::lldp_detail(raw)),
        "iosxr_lldp_detail" => Ok(iosxr::lldp_detail(raw)),
        "iosxr_bundle" => Ok(iosxr::bundle(raw)),
        "aoscx_interface_brief" => Ok(aoscx::interface_brief(raw)),
        "aoscx_spanning_tree" => Ok(aoscx::spanning_tree(raw)),
        "aoscx_lacp_interfaces" => Ok(aoscx::lacp_interfaces(raw)),
        "asa_access_group" => Ok(asa::access_group(raw)),
        "asa_nameif" => Ok(asa::nameif(raw)),
        "asa_failover" => Ok(asa::failover(raw)),
        "asa_nat_detail" => Ok(asa::nat_detail(raw)),
        "asa_version" => Ok(asa::version(raw)),
        "iosxe_wireless_clients" => Ok(cisco::iosxe_wireless_clients(raw)),
        "linux_ip_addr" => Ok(hosts::ip_addr(raw)),
        "linux_lldp" => Ok(hosts::lldp(raw)),
        "ios_ifmib_ifindex" => Ok(cisco::ios_ifmib_ifindex(raw)),
        "routeros_neighbors" => Ok(routers::routeros_neighbors(raw)),
        "routeros_interfaces" => Ok(routers::routeros_interfaces(raw)),
        "lldpd_detail" => Ok(routers::lldpd_detail(raw)),
        "panos_lacp" => Ok(panos::lacp(raw)),
        "fortios_system_status" => Ok(fortinet::system_status(raw)),
        "fortios_routing_table" => Ok(fortinet::routing_table(raw)),
        "fortiswitch_lldp_summary" => Ok(fortinet::lldp_neighbors_summary(raw)),
        "fortiswitch_mac_list" => Ok(fortinet::mac_address_list(raw)),
        "fortiswitch_interfaces" => Ok(fortinet::interface_physical(raw)),
        "fortios_interfaces" => Ok(fortinet::system_interface(raw)),
        "fortios_ha_status" => Ok(fortinet::ha_status(raw)),
        "fortios_proute_list" => Ok(fortinet::proute_list(raw)),
        "fortios_performance_status" => Ok(fortinet::performance_status(raw)),
        "fortios_wtp_status" => Ok(fortinet::wtp_status(raw)),
        "fortios_wlac_wtp" => Ok(fortinet::wlac_wtp(raw)),
        "fortios_wlac_sta" => Ok(fortinet::wlac_sta(raw)),
        // A FortiGate's policy and objects over SSH, in the REST reply's rows.
        "fortios_cli" => fortios_cli::read(raw),
        // PAN-OS over SSH, its text or its XML.
        "panos_routing_fib" => Ok(panos::routing_fib(raw)),
        "panos_routing_interface" => Ok(panos::routing_interface(raw)),
        "panos_vpn_tunnel" => Ok(panos::vpn_tunnel(raw)),
        "panos_vpn_flow" => Ok(panos::vpn_flow(raw)),
        "panos_vpn_ipsec_sa" => Ok(panos::vpn_ipsec_sa(raw)),
        "panos_ha_state" => Ok(panos::ha_state(raw)),
        "panos_pbf_rules" => Ok(panos::pbf_rules(raw)),
        "panos_vpn_ike_sa" => Ok(panos::vpn_ike_sa(raw)),
        "panos_vpn_gateway" => Ok(panos::vpn_gateway(raw)),
        "panos_vlan_all" => Ok(panos::vlan_all(raw)),
        "panos_ospf_neighbor" => Ok(panos::ospf_neighbor(raw)),
        "panos_bgp_peer" => Ok(panos::bgp_peer(raw)),
        // Its address and service objects and zones, from the running configuration.
        "panos_objects" => Ok(panos_objects::read(raw)),
        // IOS and IOS-XE IPsec, from Cisco's command references.
        "ios_crypto_isakmp_sa" => Ok(ios_crypto::isakmp_sa(raw)),
        "ios_crypto_ikev2_sa" => Ok(ios_crypto::ikev2_sa(raw)),
        "ios_crypto_ipsec_sa" => Ok(ios_crypto::ipsec_sa(raw)),
        // NVIDIA Onyx, from its manual.
        "onyx_version" => Ok(onyx::version(raw)),
        "onyx_inventory" => Ok(onyx::inventory(raw)),
        "onyx_system_type" => Ok(onyx::system_type(raw)),
        "onyx_hosts" => Ok(onyx::hosts(raw)),
        "onyx_interfaces_status" => Ok(onyx::interfaces_status(raw)),
        "onyx_interface_blocks" => Ok(onyx::interface_blocks(raw)),
        "onyx_switchport" => Ok(onyx::switchport(raw)),
        "onyx_vlan" => Ok(onyx::vlan(raw)),
        "onyx_mac_table" => Ok(onyx::mac_table(raw)),
        "onyx_lldp_remote" => Ok(onyx::lldp_remote(raw)),
        "onyx_lldp_interface_remote" => Ok(onyx::lldp_interface_remote(raw)),
        "onyx_ip_interface_brief" => Ok(onyx::ip_interface_brief(raw)),
        "onyx_ip_route" => Ok(onyx::ip_route(raw)),
        "onyx_ip_arp" => Ok(onyx::ip_arp(raw)),
        "onyx_vrf" => Ok(onyx::vrf(raw)),
        "onyx_ospf_neighbors" => Ok(onyx::ospf_neighbors(raw)),
        "onyx_bgp_summary" => Ok(onyx::bgp_summary(raw)),
        "onyx_port_channel_summary" => Ok(onyx::port_channel_summary(raw)),
        "onyx_mlag" => Ok(onyx::mlag(raw)),
        "onyx_mlag_vip" => Ok(onyx::mlag_vip(raw)),
        "onyx_vrrp" => Ok(onyx::vrrp(raw)),
        "onyx_magp" => Ok(onyx::magp(raw)),
        "onyx_nve" => Ok(onyx::nve(raw)),
        "onyx_nve_peers" => Ok(onyx::nve_peers(raw)),
        "onyx_spanning_tree" => Ok(onyx::spanning_tree(raw)),
        // FRR, Cumulus NCLU and SONiC, from their documentation.
        "frr_ip_route" => Ok(frr::ip_route(raw)),
        "frr_bgp_summary" => Ok(frr::bgp_summary(raw)),
        "frr_ospf_neighbor" => Ok(frr::ospf_neighbor(raw)),
        "cumulus_system" => Ok(cumulus::system(raw)),
        "cumulus_lldp" => Ok(cumulus::lldp(raw)),
        "cumulus_bonds" => Ok(cumulus::bonds(raw)),
        "cumulus_clag" => Ok(cumulus::clag(raw)),
        "cumulus_vrf" => Ok(cumulus::vrf(raw)),
        "cumulus_nv_system" => Ok(cumulus::nv_system(raw)),
        // Cumulus 5's NVUE, JSON or table, through the parser
        // the classic crawler reads with too.
        "nvue_identity" => Ok(nvue::identity(raw)),
        "nvue_interfaces" => Ok(nvue::interfaces(raw)),
        "nvue_lldp" => Ok(nvue::lldp(raw)),
        "nvue_bonds" => Ok(nvue::bonds(raw)),
        "nvue_vlans" => Ok(nvue::vlans(raw)),
        "nvue_port_vlans" => Ok(nvue::port_vlans(raw)),
        "nvue_stp" => Ok(nvue::stp(raw)),
        "nvue_vrf" => Ok(nvue::vrfs(raw)),
        "nvue_rib" => Ok(nvue::rib(raw)),
        "nvue_ospf_neighbors" => Ok(nvue::ospf_neighbors(raw)),
        "nvue_mlag" => Ok(nvue::mlag(raw)),
        "nvue_vxlan" => Ok(nvue::vxlan(raw)),
        "sonic_version" => Ok(sonic::version(raw)),
        "sonic_ip_interfaces" => Ok(sonic::ip_interfaces(raw)),
        "sonic_arp" => Ok(sonic::arp(raw)),
        "sonic_mac" => Ok(sonic::mac(raw)),
        "sonic_portchannel" => Ok(sonic::portchannel(raw)),
        "sonic_lldp_table" => Ok(sonic::lldp_table(raw)),
        "sonic_interfaces_status" => Ok(sonic::interfaces_status(raw)),
        "sonic_vrf" => Ok(sonic::vrf(raw)),
        // Forwarding tables.
        "iosxr_cef" => Ok(cisco::iosxr_cef(raw)),
        "asa_asp_routing" => Ok(cisco::asa_asp_routing(raw)),
        "fortios_kernel_routes" => Ok(fortinet::kernel_routes(raw)),
        "fortios_interface_vrfs" => Ok(fortinet::interface_vrfs(raw)),
        "fortiswitch_lldp_detail" => Ok(fortinet::lldp_neighbors_detail(raw)),
        "fortiswitch_vlan_list" => Ok(fortinet::vlan_list(raw)),
        "fortiswitch_physical_ports" => Ok(fortiswitch::physical_ports(raw)),
        "fortiswitch_switch_interfaces" => Ok(fortiswitch::switch_interfaces(raw)),
        "fortiswitch_vlans" => Ok(fortiswitch::vlans(raw)),
        "fortiswitch_stp_instances" => Ok(fortiswitch::stp_instances(raw)),
        "unifi_info" => Ok(unifi::info(raw)),
        "unifi_mca_dump" => Ok(unifi::mca_dump(raw)),
        "unifi_lldp" => Ok(unifi::lldp(raw)),
        "unifi_mac_table" => Ok(unifi::mac_table(raw)),
        "unifi_poe" => Ok(unifi::poe(raw)),
        "unifi_system_cfg" => Ok(unifi::system_cfg(raw)),
        "fortios_dhcp_lease_list" => Ok(fortigate::dhcp_lease_list(raw)),
        "fortios_user_device_list" => Ok(fortigate::user_device_list(raw)),
        "fortios_switch_conn_status" => Ok(fortigate::switch_conn_status(raw)),
        "fortios_nic_list" => Ok(fortigate::hardware_nic_list(raw)),
        "fortios_nic" => Ok(fortigate::hardware_nic(raw)),
        "fortios_virtual_switch" => Ok(fortigate::virtual_switch(raw)),
        "fortios_aggregate_list" => Ok(fortigate::aggregate_list(raw)),
        "fortios_aggregate" => Ok(fortigate::aggregate(raw)),
        "fortios_system_interface_config" => Ok(fortinet::system_interface_config(raw)),
        // Junos configuration as XML.
        "junos_address_book" => Ok(junos::address_book(raw)),
        "junos_fbf" => Ok(junos::fbf(raw)),
        "junos_firewall" => Ok(junos::firewall(raw)),
        "junos_firewall_counters" => Ok(junos::firewall_counters(raw)),
        "junos_filter_bindings" => Ok(junos::filter_bindings(raw)),
        "junos_aaa_servers" => Ok(junos::aaa_servers(raw)),
        "junos_network_access_radius_servers" => Ok(junos::network_access_radius_servers(raw)),
        other => Err(format!("no Corelens reader is called {other:?}")),
    }
}

/// Whether a reader of that name exists, for the catalog's own checks.
pub fn exists(name: &str) -> bool {
    matches!(
        name,
        "asa_access_list"
            | "asa_access_group"
            | "asa_nameif"
            | "asa_failover"
            | "asa_nat_detail"
            | "asa_version"
            | "iosxe_wireless_clients"
            | "linux_ip_addr"
            | "linux_lldp"
            | "ios_ifmib_ifindex"
            | "routeros_neighbors"
            | "routeros_interfaces"
            | "lldpd_detail"
            | "panos_lacp"
            | "fortios_system_status"
            | "fortios_routing_table"
            | "fortiswitch_lldp_summary"
            | "fortiswitch_mac_list"
            | "fortiswitch_interfaces"
            | "fortios_interfaces"
            | "fortios_ha_status"
            | "fortios_proute_list"
            | "fortios_performance_status"
            | "fortios_wtp_status"
            | "fortios_wlac_wtp"
            | "fortios_wlac_sta"
            | "fortios_cli"
    ) || matches!(
        name,
        "iosxr_cef"
            | "cisco_ip_policy"
            | "ios_interfaces_trunk"
            | "ios_stp_detail"
            | "vrp_display_stp"
            | "ios_aaa_servers"
            | "ios_ipv6_access_lists"
            | "ios_glbp_brief"
            | "ios_stackwise_virtual"
            | "ios_device_tracking"
            | "ios_device_sensor"
            | "config_hostname"
            | "iosxe_ap_lldp_neighbors"
            | "ios_lacp_neighbor"
            | "ios_lacp_internal"
            | "ios_lacp_sys_id"
            | "aoscx_lldp_detail"
            | "iosxr_lldp_detail"
            | "iosxr_bundle"
            | "aoscx_interface_brief"
            | "aoscx_spanning_tree"
            | "aoscx_lacp_interfaces"
            | "asa_asp_routing"
            | "fortios_kernel_routes"
            | "fortios_interface_vrfs"
            | "fortiswitch_lldp_detail"
            | "fortiswitch_vlan_list"
            | "fortiswitch_physical_ports"
            | "fortiswitch_switch_interfaces"
            | "fortiswitch_vlans"
            | "fortiswitch_stp_instances"
            | "unifi_info"
            | "unifi_mca_dump"
            | "unifi_lldp"
            | "unifi_mac_table"
            | "unifi_poe"
            | "unifi_system_cfg"
            | "fortios_dhcp_lease_list"
            | "fortios_user_device_list"
            | "fortios_switch_conn_status"
            | "fortios_nic_list"
            | "fortios_nic"
            | "fortios_virtual_switch"
            | "fortios_aggregate_list"
            | "fortios_aggregate"
            | "fortios_system_interface_config"
            | "junos_address_book"
            | "junos_fbf"
    ) || matches!(
        name,
        "ios_ipv6_interface_acls"
            | "nxos_access_lists"
            | "eos_access_lists"
            | "config_acl_bindings"
            | "config_aaa_servers"
            | "junos_firewall"
            | "junos_firewall_counters"
            | "junos_filter_bindings"
            | "junos_aaa_servers"
            | "nxos_aaa_server_statistics"
            | "junos_network_access_radius_servers"
            | "aireos_client_summary"
            | "iosxr_bgp_summary"
            | "iosxr_ipv6_route"
            | "routeros_routes"
            | "routeros_bgp_sessions"
            | "vyos_version"
            | "dell_os10_version"
            | "routeros_routerboard"
            | "ios_default_gateway"
    ) || (name.starts_with("onyx_")
        || name.starts_with("panos_")
        || name.starts_with("ios_crypto_")
        || name.starts_with("frr_")
        || name.starts_with("cumulus_")
        || name.starts_with("sonic_")
        || name.starts_with("nvue_")
        || name.starts_with("vrp_")
        || name.starts_with("comware_")
        || name.starts_with("huawei_")
        || name.starts_with("exos_")
        || name.starts_with("icx_")
        || name.starts_with("arubaos_")
        || name.starts_with("aoss_")
        || name.starts_with("viptela_"))
        && read(name, "").is_ok()
}

#[cfg(test)]
mod tests {
    /// Every `reader:` a catalog names exists.
    #[test]
    fn every_reader_the_catalogs_name_exists() {
        let dir =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog");
        let catalogs = corelens_catalog::load_dir(&dir).unwrap();
        let mut seen = 0;
        for c in &catalogs {
            for cmd in c.commands.iter().chain(&c.live_path) {
                for parser in std::iter::once(&cmd.parser).chain(&cmd.cli_parser) {
                    if let Some(name) = parser.strip_prefix("reader:") {
                        assert!(super::exists(name), "{} {}: no reader {name}", c.os, cmd.id);
                        seen += 1;
                    }
                }
            }
        }
        assert!(seen >= 3);
    }

    /// A reader that panics fails its own reply with an error, and the
    /// caller goes on to the next.
    #[test]
    fn a_reader_that_panics_is_an_error_for_its_reply_only() {
        let failed: Result<Vec<serde_json::Value>, String> =
            super::contained("made_up_reader", || {
                let cells: Vec<&str> = Vec::new();
                Ok(vec![serde_json::json!(cells[3])])
            });
        let why = failed.unwrap_err();
        assert!(why.contains("made_up_reader"), "{why}");
        // The next reply is read as ever.
        assert!(super::read("sonic_interfaces_status", "").is_ok());
    }

    /// A line cut short, a console message printed into a table, or a
    /// name with an accent in it is a line a reader gets nothing from: it
    /// is passed over, and the lines round it are still read.
    #[test]
    fn a_damaged_line_is_passed_over_and_the_rest_is_read() {
        // A closing bracket before the opening one.
        let rows = super::read(
            "ios_stp_detail",
            " Port 4125 vPC Peer-link) of MST0000 is broken (Bridge Assuran\n Port 1 (GigabitEthernet1/0/1) of VLAN0010 is designated forwarding\n",
        )
        .unwrap();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0]["interface"], "GigabitEthernet1/0/1");

        let rows = super::read(
            "vrp_display_stp",
            "-------[CIST Global Info][Mode MSTP]-------\n----[Port1)GigabitEthernet0/0/1(][FORWARDING]----\n----[Port2(GigabitEthernet0/0/2)][FORWARDING]----\n",
        )
        .unwrap();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0]["interface"], "GigabitEthernet0/0/2");

        // `Admin` before `Oper` under a rule cut short of the last
        // column: no row of it has all three cells.
        let rows = super::read(
            "sonic_interfaces_status",
            "  Interface    Admin    Oper\n-----------  -------\n  Ethernet0       up\n",
        )
        .unwrap();
        assert!(rows.is_empty(), "{rows:?}");
        // The same table whole is read.
        let rows = super::read(
            "sonic_interfaces_status",
            "  Interface    Admin    Oper\n-----------  -------  ------\n  Ethernet4       up      up\n",
        )
        .unwrap();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0]["name"], "Ethernet4");

        // A two-byte character across the byte the `Native` column starts at.
        let header = "Port      Native  Mode   Type           Enabled Status  Reason                  Speed    Description";
        let native = header.find("Native").unwrap();
        let mut row = String::from("1/1/1");
        while row.len() < native - 1 {
            row.push('x');
        }
        row.push('\u{00e9}');
        row.push_str("  1 access 1GbT yes up -- 1000 uplink");
        // A sound line, each word under its heading.
        let mut good = String::new();
        for (heading, word) in [
            ("Port", "1/1/2"),
            ("Native", "1"),
            ("Mode", "access"),
            ("Type", "1GbT"),
            ("Enabled", "yes"),
            ("Status", "up"),
            ("Speed", "1000"),
            ("Description", "server"),
        ] {
            while good.len() < header.find(heading).unwrap() {
                good.push(' ');
            }
            good.push_str(word);
        }
        let rows = super::read(
            "aoscx_interface_brief",
            &format!("{header}\n{}\n{row}\n{good}\n", "-".repeat(header.len())),
        )
        .unwrap();
        assert!(
            rows.iter().any(|r| r["interface"] == "1/1/2"),
            "the line after the damaged one was not read: {rows:?}"
        );
    }
}
