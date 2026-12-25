//! A Cisco ASA and an FTD on the path. They write an interface two ways, by
//! its name (`GigabitEthernet1/1`) where its address is and by its `nameif`
//! (`outside`) where a route, a translation or an IPsec tunnel is, and both
//! are the one interface: a path goes on through it to the route's next hop,
//! and its translations are applied with the objects and addresses the run
//! holds.

mod common;

use std::sync::OnceLock;

use corelens_path::walk::{Ending, Hop, Request};
use corelens_path::Outcome;
use corelens_topology::DeviceIn;

fn asa() -> &'static [DeviceIn] {
    static D: OnceLock<Vec<DeviceIn>> = OnceLock::new();
    D.get_or_init(|| common::collected(&common::network("site-asa")))
}

fn ftd() -> &'static [DeviceIn] {
    static D: OnceLock<Vec<DeviceIn>> = OnceLock::new();
    D.get_or_init(|| common::collected(&common::network("site-ftd-eos")))
}

fn trace(d: &[DeviceIn], from: &str, to: &str) -> Outcome {
    corelens_path::trace_run(
        d,
        &Request {
            from: from.into(),
            to: to.into(),
            protocol: Some("tcp".into()),
            port: Some(443),
            ..Default::default()
        },
    )
}

/// The one path's hop on the firewall, and how the path ends.
fn at<'a>(o: &'a Outcome, firewall: &str) -> (&'a Hop, &'a Ending) {
    assert_eq!(o.forward.paths.len(), 1, "{:#?}", o.forward);
    let p = &o.forward.paths[0];
    let h = p.hops.iter().find(|h| h.device == firewall);
    (h.unwrap_or_else(|| panic!("{p:#?}")), &p.ending)
}

/// Both hold an IPsec security association on `outside`, whose crypto map
/// picks what goes to headquarters. `outside` stays the port it is.
#[test]
fn the_run_holds_the_ipsec_associations_of_the_outside_interface() {
    for (d, fw) in [(asa(), "FW-1"), (ftd(), "FTD-1")] {
        let d = d.iter().find(|d| d.device_id == fw).unwrap();
        assert!(
            d.rows("tunnel")
                .iter()
                .any(|r| r.get("name") == Some("outside")
                    && r.get("local_ip") == Some("198.51.100.10")),
            "{:?}",
            d.rows("tunnel")
        );
    }
}

#[test]
fn the_internet_is_by_the_default_route_and_from_the_outside_address() {
    for (d, fw) in [(asa(), "FW-1"), (ftd(), "FTD-1")] {
        let o = trace(d, "10.50.10.21", "198.51.100.200");
        let (h, ending) = at(&o, fw);
        assert_eq!(h.next_hop.as_deref(), Some("198.51.100.9"), "{h:#?}");
        assert_eq!(h.nat.len(), 1, "{h:#?}");
        assert_eq!(
            (h.nat[0].was.as_str(), h.nat[0].now.as_str()),
            ("10.50.10.21", "198.51.100.10")
        );
        assert_eq!(h.nat[0].rule, "2 in section 2");
        assert!(
            matches!(ending, Ending::Unmanaged { at, next_hop, .. } if at == fw && next_hop == "198.51.100.9"),
            "{ending:?}"
        );
        assert!(
            !h.notes
                .iter()
                .any(|n| n.contains("not collected") || n.contains("not in the collected tables")),
            "{:?}",
            h.notes
        );
    }
}

/// Rule 1 is for the site's networks towards headquarters, each kept as it
/// is: the flow is that rule's, and the translation to the outside address
/// after it is not asked. The rule's objects are groups the run holds.
#[test]
fn a_flow_the_first_rule_exempts_keeps_its_source() {
    for (d, fw) in [(asa(), "FW-1"), (ftd(), "FTD-1")] {
        let o = trace(d, "10.50.20.31", "10.100.0.30");
        let (h, _) = at(&o, fw);
        assert_eq!(h.next_hop.as_deref(), Some("198.51.100.9"), "{h:#?}");
        assert!(h.nat.is_empty(), "{h:#?}");
        assert!(
            h.notes
                .iter()
                .any(|n| n.starts_with("NAT rule 1 in section 1 is for this flow")),
            "{:?}",
            h.notes
        );
        assert!(
            !h.notes
                .iter()
                .any(|n| n.contains("may translate") || n.contains("not collected")),
            "{:?}",
            h.notes
        );
    }
}

/// The same rule read from the other side: what headquarters sends to the
/// site keeps its address, and so does what comes for the published server.
#[test]
fn from_outside_the_exempted_networks_keep_their_addresses() {
    let from_outside = |to: &str| {
        let b = corelens_path::model::Box_::of_device(
            asa().iter().find(|d| d.device_id == "FW-1").unwrap(),
        );
        corelens_path::firewall::dnat(
            &b,
            &b.zones_of(Some("GigabitEthernet1/1")),
            None,
            "10.100.0.30".parse().unwrap(),
            to.parse().unwrap(),
            Some(6),
            Some(443),
        )
    };
    assert_eq!(from_outside("10.50.20.31"), Ok(None));
    assert_eq!(
        from_outside("198.51.100.12").unwrap().map(|r| r.now),
        Some("172.20.50.10".into())
    );
}
