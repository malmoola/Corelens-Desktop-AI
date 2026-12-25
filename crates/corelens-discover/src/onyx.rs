//! NVIDIA Onyx, which older Mellanox switches call MLNX-OS.
//!
//! **Built from NVIDIA's Onyx User Manual, not from a switch met here.**
//! [`verified_against_hardware`] says `false` until one is a capture.
//!
//! - The prompt is the host name, the switch's part in its cluster in
//!   brackets, and the mark: `sw1 [standalone: master] >`. `enable` asks
//!   for no password.
//! - `show version` — `Product name: Onyx`, `Product release: 3.10.4504`.
//! - `show inventory` — the `CHASSIS` row's part number and serial.
//! - `show lldp remote` — Local Interface, Device ID, Port ID, System Name.
//! - `terminal length` takes 5 to 999; 0 is refused.

use crate::arp::normalise_mac;
use crate::cdp::short_name;
use crate::types::{DeviceClass, Neighbor, Protocol};

/// This platform has not met a device.
pub fn verified_against_hardware() -> bool {
    false
}

/// `CHASSIS    MSN2010-CB2F       MT0000X00001   N/A   B3`.
pub fn inventory_identity(inventory: &str) -> (Option<String>, Vec<String>) {
    inventory
        .lines()
        .find_map(|l| {
            let words: Vec<&str> = l.split_whitespace().collect();
            match words.as_slice() {
                [item, part, serial, ..] if item.eq_ignore_ascii_case("chassis") => {
                    Some((Some(part.to_string()), vec![serial.to_string()]))
                }
                _ => None,
            }
        })
        .unwrap_or_default()
}

/// `show lldp remote`: a row for each neighbour. The Device ID is its
/// chassis ID, and `Not Advertised` says it gave no name.
///
/// ```text
/// Local Interface      Device ID            Port ID              System Name
/// ------------------------------------------------------------------------------
/// Eth1/21              02:00:5e:00:53:01    ethernet1/1/49       SW-2
/// ```
pub fn parse_lldp_remote(out: &str) -> Vec<Neighbor> {
    const NAMES: [&str; 4] = ["Local Interface", "Device ID", "Port ID", "System Name"];
    let lines: Vec<&str> = out.lines().collect();
    let Some(at) = lines
        .iter()
        .position(|l| NAMES.iter().all(|n| l.contains(n)))
    else {
        return Vec::new();
    };
    let Some(columns) = crate::dell::columns_from_header(lines[at], &NAMES) else {
        return Vec::new();
    };
    lines[at + 1..]
        .iter()
        .filter(|l| !l.trim().is_empty() && !l.trim().starts_with('-'))
        .filter_map(|row| {
            let cell = |n: usize| crate::dell::cell(row, columns[n]);
            let given = |s: String| {
                (!s.is_empty() && !s.eq_ignore_ascii_case("not advertised")).then_some(s)
            };
            let (local, chassis) = (given(cell(0))?, cell(1));
            let device_id = given(cell(3)).or_else(|| given(chassis.clone()))?;
            let mac = normalise_mac(&chassis);
            Some(Neighbor {
                serial: None,
                short_name: short_name(&device_id),
                device_id,
                addresses: Vec::new(),
                local_interface: Some(local),
                remote_interface: given(cell(2)),
                platform: None,
                capabilities: Vec::new(),
                version: None,
                class: DeviceClass::Unknown,
                discovered_by: Protocol::Lldp,
                vendor: mac
                    .as_deref()
                    .and_then(crate::oui::vendor)
                    .map(str::to_string),
                chassis_id: mac,
                peer_mac: None,
                address_source: None,
            })
        })
        .collect()
}

/// `show interfaces port-channel summary`: NX-OS's table without its
/// column for the kind of interface.
///
/// ```text
/// 1 Po1(U)         LACP       Eth1/21(P) Eth1/22(P)
/// ```
pub fn parse_port_channel_summary(out: &str) -> Vec<crate::etherchannel::PortChannel> {
    let named = |word: &str| word.split('(').next().unwrap_or(word).to_string();
    out.lines()
        .filter_map(|l| {
            let words: Vec<&str> = l.split_whitespace().collect();
            let [group, bundle, protocol, members @ ..] = words.as_slice() else {
                return None;
            };
            let numbered = group.chars().all(|c| c.is_ascii_digit()) && bundle.starts_with("Po");
            numbered.then(|| crate::etherchannel::PortChannel {
                name: named(bundle),
                protocol: if protocol.eq_ignore_ascii_case("none") {
                    "-".to_string()
                } else {
                    protocol.to_string()
                },
                members: members
                    .iter()
                    .filter(|m| m.contains('/'))
                    .map(|m| named(m))
                    .collect(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chassis_row_names_the_model_and_the_serial() {
        let (model, serials) = inventory_identity(
            "Module     Part Number        Serial Number        Asic Rev.    HW Rev.\nCHASSIS    MSN2010-CB2F       FAKE0000001          N/A          B3\nPS1        MTEF-PSF-AC-A      FAKE0000002          N/A          A1\n",
        );
        assert_eq!(model.as_deref(), Some("MSN2010-CB2F"));
        assert_eq!(serials, ["FAKE0000001"]);
        assert_eq!(inventory_identity(""), (None, Vec::new()));
    }

    #[test]
    fn a_neighbour_has_its_name_its_ports_and_its_chassis() {
        let out = "\
------------------------------------------------------------------------------
Local Interface      Device ID            Port ID              System Name
------------------------------------------------------------------------------
Eth1/2               02:00:5e:00:53:02    02:00:5e:00:53:02    Not Advertised
Eth1/21              02:00:5e:00:53:01    ethernet1/1/49       SW-2.example.net
";
        let found = parse_lldp_remote(out);
        assert_eq!(found.len(), 2);
        assert_eq!(found[1].short_name, "SW-2");
        assert_eq!(found[1].local_interface.as_deref(), Some("Eth1/21"));
        assert_eq!(found[1].remote_interface.as_deref(), Some("ethernet1/1/49"));
        assert!(found[0].device_id.contains("02:00:5e:00:53:02"));
        assert!(parse_lldp_remote("% Unrecognized command \"show\".\n").is_empty());
    }
}
