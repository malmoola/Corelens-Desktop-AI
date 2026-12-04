//! The flows of interest re-traced on a run of the simulated campus with
//! what a change takes down: a routed uplink, where the flow keeps the
//! other core and its equal-cost next hops narrow, and the bundles and
//! trunks between the access and distribution layers, where the layer-2
//! path is found again over the uplink that is left. Every hop is cited.

mod common;

use std::collections::BTreeSet;

use common::*;
use corelens_impact::paths::*;
use corelens_impact::{Change, Object, Run, Touched};
use corelens_path::walk::Ending;
use corelens_path::Net;
use corelens_topology::ifname::key as port_key;

fn campus() -> (Campus, Run, Net) {
    let campus = Campus::new();
    let (run, inputs) = campus.read(&campus.net);
    let net = Net::build(&inputs, &corelens_topology::build(&inputs));
    (campus, run, net)
}

fn shut(device: &str, port: &str) -> Touched {
    Touched { device: device.into(), object: Object::Interface { name: port.into() }, change: Change::Down }
}

/// The devices of each path, hop by hop.
fn routers(paths: &[CitedPath]) -> BTreeSet<Vec<String>> {
    paths.iter().map(|p| p.hops.iter().map(|h| h.hop.device.clone()).collect()).collect()
}

/// Every hop cites a reply, and every reply it cites is a command sent to
/// the device on that hop or a switch after it, at the time that device
/// answered.
fn assert_cited(campus: &Campus, paths: &[CitedPath]) {
    assert!(!paths.is_empty());
    for h in paths.iter().flat_map(|p| &p.hops) {
        assert!(!h.cites.is_empty(), "{h:#?}");
        let on: BTreeSet<&str> = std::iter::once(h.hop.device.as_str()).chain(h.hop.l2.iter().map(|l| l.device.as_str())).collect();
        for c in &h.cites {
            assert!(on.contains(c.device.as_str()), "{c:?} on {on:?}");
            assert!(c.command.starts_with("show "), "{c:?}");
            assert_eq!(c.ran_at, ran_at(campus, &c.device), "{c:?}");
        }
    }
}

/// Whether a path's layer-2 steps leave or enter `device` by `port`.
fn crosses(paths: &[CitedPath], device: &str, port: &str) -> bool {
    paths.iter().flat_map(|p| &p.hops).flat_map(|h| &h.hop.l2).any(|l| l.device == device && [&l.in_port, &l.out_port].iter().any(|p| p.as_deref().is_some_and(|p| port_key(p) == port_key(port))))
}

#[test]
fn shutting_a_routed_uplink_sends_the_flow_by_the_other_core_and_says_its_next_hops_narrow() {
    let (campus, run, net) = campus();
    let flows = flows_of_interest(&[Flow::new("DIST-1", "10.100.0.20", Origin::Proposal)], &[], &[]);
    let out = retrace(&net, &run, &Down::of(&[shut("DIST-1", "Twe1/1/1")]), &flows);
    assert_eq!(out.len(), 1);
    let f = &out[0];

    // Before: the server network by both cores, the route's two next hops.
    let both: BTreeSet<Vec<String>> = [vec!["DIST-1".to_string(), "CORE-1".to_string()], vec!["DIST-1".to_string(), "CORE-2".to_string()]].into_iter().collect();
    assert_eq!(routers(&f.before), both);
    let first = &f.before[0].hops[0].hop;
    assert_eq!(first.matched.as_ref().map(|m| m.prefix.as_str()), Some("10.100.0.0/24"));
    assert_eq!(first.ecmp, 2);

    // After: by CORE-2 only, still delivered, and the narrowing is said.
    assert_eq!(f.verdict, Verdict::Changed);
    let one: BTreeSet<Vec<String>> = [vec!["DIST-1".to_string(), "CORE-2".to_string()]].into_iter().collect();
    assert_eq!(routers(&f.after), one);
    assert!(f.after.iter().all(|p| matches!(p.ending, Ending::Delivered { .. })), "{:?}", f.after);
    assert_eq!(f.after[0].hops[0].hop.out_interface.as_deref().map(port_key), Some(port_key("Twe1/1/2")));
    assert_eq!(f.narrowed.len(), 1, "{:?}", f.narrowed);
    let n = &f.narrowed[0];
    assert_eq!((n.device.as_str(), n.before, n.after), ("DIST-1", 2, 1));
    // The walk follows the forwarding table where one was collected, and
    // cites the reply it was read from.
    assert_eq!(first.matched.as_ref().map(|m| m.table.as_str()), Some("forwarding"));
    let cite = n.cite.as_ref().expect("the narrowed route is cited");
    assert_eq!((cite.device.as_str(), cite.command.as_str(), cite.ran_at), ("DIST-1", "show ip cef", ran_at(&campus, "DIST-1")));

    // The what-if's own warning is kept.
    assert!(f.warnings.iter().any(|w| w.contains("approximates")), "{:?}", f.warnings);
    assert_cited(&campus, &f.before);
    assert_cited(&campus, &f.after);
}

#[test]
fn a_vlan_10_flow_leaves_an_access_uplink_that_goes_down_and_stops_when_both_do() {
    let (campus, run, net) = campus();
    // From DIST-2 to a host on ACC-1's Gi1/0/1 in VLAN 10.
    let flows = [Flow::new("DIST-2", "10.10.0.101", Origin::DiagnoseScope)];

    // As collected: across the distribution pair's bundle to DIST-1, and
    // down ACC-1's bundle to DIST-1; ACC-1's uplink to DIST-2 is blocked.
    let out = retrace(&net, &run, &Down::default(), &flows);
    let f = &out[0];
    assert_eq!(f.verdict, Verdict::Unchanged);
    assert!(crosses(&f.before, "DIST-1", "Po11"), "{:#?}", f.before);
    assert!(crosses(&f.before, "ACC-1", "Po1"), "{:#?}", f.before);
    assert!(!crosses(&f.before, "ACC-1", "Te1/1/3"), "{:#?}", f.before);

    // ACC-1's uplink to DIST-1 down: the flow takes the uplink to DIST-2.
    let out = retrace(&net, &run, &Down::of(&[shut("ACC-1", "Po1")]), &flows);
    let f = &out[0];
    assert_eq!(f.verdict, Verdict::Changed);
    assert!(!crosses(&f.after, "ACC-1", "Po1"), "{:#?}", f.after);
    assert!(!crosses(&f.after, "DIST-1", "Po11"), "{:#?}", f.after);
    assert!(crosses(&f.after, "DIST-2", "Twe1/0/1"), "{:#?}", f.after);
    assert!(crosses(&f.after, "ACC-1", "Te1/1/3"), "{:#?}", f.after);
    let l2 = &f.after[0].hops[0].hop.l2;
    assert!(l2.iter().all(|l| l.reconverged && l.vlan.as_deref() == Some("10")), "{l2:#?}");
    match &f.after[0].ending {
        Ending::Delivered { endpoint: Some(e), .. } => assert_eq!((e.switch.as_str(), port_key(&e.port)), ("ACC-1", port_key("Gi1/0/1"))),
        other => panic!("{other:?}"),
    }
    assert!(f.warnings.iter().any(|w| w.contains("VLAN 10 would reconverge")), "{:?}", f.warnings);
    // A step found again cites the trunk table its allowed list was read from.
    assert!(f.after[0].hops[0].cites.iter().any(|c| c.device == "ACC-1" && c.command == "show interfaces trunk"), "{:?}", f.after[0].hops[0].cites);
    assert_cited(&campus, &f.after);

    // ACC-1's uplink to DIST-2 down alone: the flow never crossed it.
    let out = retrace(&net, &run, &Down::of(&[shut("ACC-1", "Te1/1/3")]), &flows);
    assert_eq!(out[0].verdict, Verdict::Unchanged);
    assert!(!crosses(&out[0].after, "ACC-1", "Te1/1/3"));

    // Both uplinks down, one marked at the far end of its cable: nothing
    // carries VLAN 10 to ACC-1, and the flow stops where it was routed.
    let out = retrace(&net, &run, &Down::of(&[shut("ACC-1", "Po1"), shut("DIST-2", "Twe1/0/1")]), &flows);
    let f = &out[0];
    assert_eq!(f.verdict, Verdict::Stops, "{:#?}", f.after);
    assert!(matches!(&f.after[0].ending, Ending::Dropped { at, reason } if at == "DIST-2" && reason.contains("no cable left carries VLAN 10")), "{:?}", f.after[0].ending);
}

#[test]
fn a_change_the_re_trace_does_not_model_is_said_and_leaves_the_flow_as_it_was() {
    let (_, run, net) = campus();
    let down = Down::of(&[Touched { device: "DIST-1".into(), object: Object::Vlan { vlan: 30 }, change: Change::Removed }]);
    assert_eq!(down.not_modelled.len(), 1);
    let out = retrace(&net, &run, &down, &[Flow::new("DIST-1", "10.100.0.20", Origin::CheckTarget)]);
    assert_eq!(out[0].verdict, Verdict::Unchanged);
    assert!(out[0].narrowed.is_empty());
}

#[test]
fn a_flow_that_cannot_be_traced_is_unknown_rather_than_unchanged() {
    let (_, run, net) = campus();
    let out = retrace(&net, &run, &Down::of(&[shut("DIST-1", "Twe1/1/1")]), &[Flow::new("NO-SUCH-DEVICE", "10.100.0.20", Origin::Proposal)]);
    assert_eq!(out[0].verdict, Verdict::Unknown);
}
