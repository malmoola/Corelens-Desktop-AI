//! Who made a device, from the first three bytes of its MAC.
//!
//! A network has things on it that answer no discovery protocol and have no
//! name worth showing — a chassis id of `7456.3c00.0001` on a switch port
//! tells an operator nothing. The IEEE registry turns that into "Ubiquiti",
//! which is enough to know what you are looking at.
//!
//! Deliberately only the manufacturer. A vendor does not tell you what a
//! device *is*: Hewlett Packard makes printers and servers and switches, and
//! guessing between them would put wrong glyphs on a diagram with no way for
//! the operator to know it had been guessed.
//!
//! The table is bundled rather than fetched. Everything about this app works
//! without a network it did not ask for.

use crate::oui_data::{OUI, OUI_28, OUI_36, VENDORS};

/// The organisation that registered a MAC's prefix.
///
/// **Longest prefix first.** IEEE sells address space in three sizes, and the
/// smaller two are carved out of blocks it keeps in its own name. Ask the
/// 24-bit table about a MAC from one of those and the honest answer is "IEEE
/// Registration Authority", which is not a manufacturer and tells an operator
/// nothing — a Proxmox host on a real network reported exactly
/// that until the 36- and 28-bit registries were consulted ahead of it.
///
/// **A virtual router's address has no maker.** VRRP's block is registered
/// to the address registry itself and HSRP's and GLBP's to the vendor that
/// wrote the protocol, and neither built the router answering on one: the
/// answer for those is `None`, and [`virtual_router`] says what the address
/// is.
pub fn vendor(mac: &str) -> Option<&'static str> {
    let hex: String = mac
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if hex.len() < 6 || virtual_router(mac).is_some() {
        return None;
    }
    if hex.len() >= 9 {
        if let Ok(prefix) = u64::from_str_radix(&hex[..9], 16) {
            if let Ok(at) = OUI_36.binary_search_by_key(&prefix, |(p, _)| *p) {
                return VENDORS.get(OUI_36[at].1 as usize).copied();
            }
        }
    }
    if hex.len() >= 7 {
        if let Ok(prefix) = u32::from_str_radix(&hex[..7], 16) {
            if let Ok(at) = OUI_28.binary_search_by_key(&prefix, |(p, _)| *p) {
                return VENDORS.get(OUI_28[at].1 as usize).copied();
            }
        }
    }
    let prefix = u32::from_str_radix(&hex[..6], 16).ok()?;
    let at = OUI.binary_search_by_key(&prefix, |(p, _)| *p).ok()?;
    VENDORS.get(OUI[at].1 as usize).copied()
}

/// The address a group of routers answers on together: the protocol that
/// reserves it and the group it stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VirtualRouter {
    /// `VRRP`, `HSRP` or `GLBP`.
    pub protocol: &'static str,
    pub group: u16,
}

/// What a MAC is where it is a virtual router's, which no one box owns.
///
/// VRRP's are `00-00-5E-00-01-xx` for IPv4 and `00-00-5E-00-02-xx` for IPv6
/// (RFC 5798), the group in the last byte. The rest are as Cisco documents
/// them, not from captured output: HSRP version 1 `00-00-0C-07-AC-xx`,
/// version 2 `00-00-0C-9F-Fx-xx` and, for IPv6, `00-05-73-A0-0x-xx`, the
/// group in the last twelve bits; GLBP `00-07-B4-0x-xx-yy`, six zero bits,
/// ten of group, then the forwarder's number. A MAC must be written whole
/// to be one: a prefix alone names no group.
pub fn virtual_router(mac: &str) -> Option<VirtualRouter> {
    let hex: String = mac
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if hex.len() != 12 {
        return None;
    }
    let tail = |from: usize| u16::from_str_radix(&hex[from..], 16).ok();
    let (protocol, group) = if hex.starts_with("00005e0001") || hex.starts_with("00005e0002") {
        ("VRRP", tail(10)?)
    } else if hex.starts_with("00000c07ac") {
        ("HSRP", tail(10)?)
    } else if hex.starts_with("00000c9ff") || hex.starts_with("000573a00") {
        ("HSRP", tail(9)?)
    } else if hex.starts_with("0007b40") && matches!(hex.as_bytes()[7], b'0'..=b'3') {
        ("GLBP", u16::from_str_radix(&hex[6..10], 16).ok()?)
    } else {
        return None;
    };
    Some(VirtualRouter { protocol, group })
}

/// A label for something that has no name of its own.
///
/// "Fortinet device" beats "e81c.ba00.0002" on a diagram, and beats inventing
/// a name that implies more is known than is.
pub fn describe(mac: &str) -> Option<String> {
    vendor(mac).map(|v| format!("{v} device"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_makers_on_a_real_network() {
        // Every one of these is from the ARP table of the switch this was
        // built against.
        assert_eq!(vendor("cc7f.7500.0003"), Some("Cisco Systems"));
        assert_eq!(vendor("74ac.b900.0005"), Some("Ubiquiti"));
        assert_eq!(vendor("e81c.ba00.0002"), Some("Fortinet"));
        assert_eq!(vendor("b827.eb5f.3ae6"), Some("Raspberry Pi Foundation"));
    }

    #[test]
    fn reads_a_mac_however_it_is_written() {
        let want = Some("Fortinet");
        assert_eq!(vendor("e81c.ba00.0002"), want);
        assert_eq!(vendor("E8:1C:BA:00:00:02"), want);
        assert_eq!(vendor("e8-1c-ba-00-00-02"), want);
        // The prefix alone is enough.
        assert_eq!(vendor("e81cba"), want);
    }

    #[test]
    fn says_nothing_rather_than_guessing() {
        // A locally administered address is registered to nobody.
        assert_eq!(vendor("0201.0203.0405"), None);
        assert_eq!(vendor("LABDESKTOP01"), None);
        assert_eq!(vendor(""), None);
        assert_eq!(vendor("ab"), None);
    }

    /// A virtual router's address is registered to whoever keeps the
    /// protocol's block, and that is not who built the router: it has no
    /// maker, and says which protocol and group it is instead. Its
    /// neighbours in the same registrations keep theirs.
    #[test]
    fn a_virtual_routers_address_has_no_maker() {
        for (mac, protocol, group) in [
            ("00:00:5e:00:01:2a", "VRRP", 42),
            ("0000.5e00.0201", "VRRP", 1),
            ("00-00-0C-07-AC-0A", "HSRP", 10),
            ("0000.0c9f.f12c", "HSRP", 300),
            ("0005.73a0.0001", "HSRP", 1),
            ("0007.b400.0a02", "GLBP", 10),
            ("0007.b401.2c01", "GLBP", 300),
        ] {
            assert_eq!(vendor(mac), None, "{mac}");
            assert_eq!(describe(mac), None, "{mac}");
            assert_eq!(
                virtual_router(mac),
                Some(VirtualRouter { protocol, group }),
                "{mac}"
            );
        }
        // The registry's documentation block and the vendor's ordinary
        // addresses are not a protocol's.
        for mac in ["00:00:5e:00:53:01", "0000.0c12.3456", "0007.b4ff.0001"] {
            assert_eq!(virtual_router(mac), None, "{mac}");
            assert!(vendor(mac).is_some(), "{mac}");
        }
        assert_eq!(
            virtual_router("00005e0001"),
            None,
            "a prefix names no group"
        );
    }

    #[test]
    fn describes_something_with_no_name() {
        assert_eq!(
            describe("74ac.b900.0005").as_deref(),
            Some("Ubiquiti device")
        );
        assert_eq!(describe("0201.0203.0405"), None);
    }

    #[test]
    fn the_table_is_sorted_and_large_enough_to_be_the_real_registry() {
        // Binary search on an unsorted table returns wrong answers silently.
        assert!(
            OUI.windows(2).all(|w| w[0].0 < w[1].0),
            "the table must be sorted"
        );
        assert!(
            OUI.len() > 30_000,
            "only {} entries — is this the whole registry?",
            OUI.len()
        );
        // Every index has to point at a name, or a lookup silently returns
        // None for a prefix that is in the registry.
        assert!(
            OUI.iter().all(|(_, i)| (*i as usize) < VENDORS.len()),
            "an index points past the end of VENDORS"
        );
    }
}
