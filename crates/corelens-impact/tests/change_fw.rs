//! A proposed change applied to the firewall of a simulated site's run:
//! an access-list entry added ahead of the DMZ permit and removed again,
//! a list unbound, a NAT rule added and removed, and lines the model does
//! not hold. The lines are read as the app reads an ASA's lines, and an
//! entry added as the device's own reader reads its access lists.

mod common;

use std::collections::BTreeMap;

use common::*;
use corelens_impact::edits::*;
use corelens_impact::paths::{CitedPath, Flow, Origin};
use corelens_impact::sweep::FlowVerdict;
use corelens_path::firewall::Verdict;
use corelens_path::walk::Ending;

/// An access-list entry as the ASA reader reads `show running-config access-list`.
fn read_entry(entry: &str) -> Option<BTreeMap<String, String>> {
    let row = corelens_collect::readers::read("asa_access_list", entry)
        .ok()?
        .into_iter()
        .next()?;
    Some(corelens_collect::tables::normalise("fw_policy", &row).columns)
}

fn lines(typed: &[&str]) -> Vec<ProposedLine> {
    asa_lines(
        "FW-1",
        &typed.iter().map(|l| l.to_string()).collect::<Vec<_>>(),
        &read_entry,
    )
}

/// VLAN 10's users to the DMZ web server, on the port the DMZ permit names.
fn to_dmz_web() -> Flow {
    Flow {
        protocol: Some("tcp".into()),
        port: Some(443),
        ..Flow::new("10.50.10.21", "172.20.50.10", Origin::Proposal)
    }
}

const DENY: &str = "access-list inside_access_in line 3 extended deny tcp 10.50.10.0 255.255.255.0 host 172.20.50.10 eq https";
const UNDO: &str = "no access-list inside_access_in extended deny tcp 10.50.10.0 255.255.255.0 host 172.20.50.10 eq https";

/// The firewall's hop on each path, and how its policy decided.
fn at_fw(paths: &[CitedPath]) -> Vec<&corelens_impact::paths::CitedHop> {
    paths
        .iter()
        .flat_map(|p| &p.hops)
        .filter(|h| h.hop.device == "FW-1")
        .collect()
}

fn decided(paths: &[CitedPath]) -> Vec<(Verdict, Option<String>)> {
    at_fw(paths)
        .iter()
        .filter_map(|h| h.hop.firewall.as_ref())
        .map(|f| (f.verdict, f.policy.clone()))
        .collect()
}

#[test]
fn a_deny_added_ahead_of_the_dmz_permit_denies_vlan_10_to_the_web_server_citing_the_line() {
    let site = Campus::network("site-asa");
    let (run, inputs) = site.read(&site.net);
    let c = change(&inputs, &run, "fw-1", &lines(&[DENY]), &[to_dmz_web()]);
    assert_eq!(c.summary, "1 of 1 line modelled.", "{:#?}", c.edits);
    assert!(
        matches!(&c.edits[0].edits[..], [Edit::AclEntryAdd { acl, at: Some(3), .. }] if acl == "inside_access_in"),
        "{:#?}",
        c.edits
    );
    let f = &c.flows[0];
    // Before: delivered, allowed by the DMZ permit, cited by the reply it was read from.
    assert!(
        f.impact
            .before
            .iter()
            .all(|p| matches!(p.ending, Ending::Delivered { .. })),
        "{:#?}",
        f.impact.before
    );
    assert_eq!(
        decided(&f.impact.before),
        vec![(Verdict::Allow, Some("inside_access_in (4)".into()))]
    );
    assert!(
        at_fw(&f.impact.before)[0]
            .cites
            .iter()
            .any(|c| c.command == "show running-config access-list"
                && c.ran_at == ran_at(&site, "FW-1")),
        "{:#?}",
        at_fw(&f.impact.before)[0].cites
    );
    // After: denied at FW-1 by the proposed line, at the line it was put at.
    assert_eq!(f.result, FlowVerdict::VerdictChanged);
    assert!(
        f.impact
            .after
            .iter()
            .all(|p| matches!(&p.ending, Ending::Denied { at, .. } if at == "FW-1")),
        "{:#?}",
        f.impact.after
    );
    assert_eq!(
        decided(&f.impact.after),
        vec![(Verdict::Deny, Some("inside_access_in (3)".into()))]
    );
    let cites = &at_fw(&f.impact.after)[0].cites;
    assert!(
        cites
            .iter()
            .any(|c| c.command == format!("{PROPOSED}{DENY}")
                && c.ran_at == 0
                && c.device == "FW-1"),
        "{cites:#?}"
    );
    assert!(
        !cites
            .iter()
            .any(|c| c.command == "show running-config access-list"),
        "the permit no longer decides: {cites:#?}"
    );
    // The run's own rows are left as collected.
    let (fresh, _) = site.read(&site.net);
    let policy = |r: &corelens_impact::Run| {
        r.device("FW-1")
            .unwrap()
            .rows("fw_policy")
            .iter()
            .map(|c| c.row.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(policy(&run), policy(&fresh));
}

#[test]
fn removing_the_deny_again_restores_allow() {
    let site = Campus::network("site-asa");
    let (run, inputs) = site.read(&site.net);
    // The site as it would be with the deny in place.
    let (inputs, run, edits, _) = apply(&inputs, &run, "FW-1", &lines(&[DENY]));
    assert!(edits[0].modelled);
    let c = change(&inputs, &run, "FW-1", &lines(&[UNDO]), &[to_dmz_web()]);
    assert_eq!(c.summary, "1 of 1 line modelled.", "{:#?}", c.edits);
    assert!(matches!(
        &c.edits[0].edits[..],
        [Edit::AclEntryRemove { .. }]
    ));
    let f = &c.flows[0];
    assert_eq!(
        decided(&f.impact.before),
        vec![(Verdict::Deny, Some("inside_access_in (3)".into()))]
    );
    assert_eq!(f.result, FlowVerdict::VerdictChanged);
    assert!(
        f.impact
            .after
            .iter()
            .all(|p| matches!(p.ending, Ending::Delivered { .. })),
        "{:#?}",
        f.impact.after
    );
    // The permit is back at its own line, cited by its reply.
    assert_eq!(
        decided(&f.impact.after),
        vec![(Verdict::Allow, Some("inside_access_in (4)".into()))]
    );
    assert!(at_fw(&f.impact.after)[0]
        .cites
        .iter()
        .any(|c| c.command == "show running-config access-list"));

    // Added and removed in one change: nothing moves, and it says so.
    let site_run = site.read(&site.net);
    let c = change(
        &site_run.1,
        &site_run.0,
        "FW-1",
        &lines(&[DENY, UNDO]),
        &[to_dmz_web()],
    );
    assert_eq!(c.summary, "2 of 2 lines modelled.");
    assert_eq!(c.flows[0].result, FlowVerdict::Unchanged);
}

#[test]
fn an_entry_placed_after_the_permit_or_one_that_does_not_match_changes_nothing() {
    let site = Campus::network("site-asa");
    let (run, inputs) = site.read(&site.net);
    let later = "access-list inside_access_in line 5 extended deny tcp 10.50.10.0 255.255.255.0 host 172.20.50.10 eq https";
    let other = "access-list inside_access_in line 1 extended deny tcp 10.50.20.0 255.255.255.0 host 172.20.50.10 eq https";
    let c = change(
        &inputs,
        &run,
        "FW-1",
        &lines(&[later, other]),
        &[to_dmz_web()],
    );
    assert_eq!(c.summary, "2 of 2 lines modelled.");
    assert_eq!(
        c.flows[0].result,
        FlowVerdict::Unchanged,
        "{:#?}",
        c.flows[0].impact.after
    );
    // The permit moved down one line for the entry put ahead of it.
    assert_eq!(
        decided(&c.flows[0].impact.after),
        vec![(Verdict::Allow, Some("inside_access_in (5)".into()))]
    );
    // An entry the list already holds changes nothing.
    let held = "access-list inside_access_in extended permit tcp object-group SITE-USERS object DMZ-WEB eq https";
    let c = change(&inputs, &run, "FW-1", &lines(&[held]), &[to_dmz_web()]);
    assert!(
        c.edits[0].modelled
            && c.edits[0]
                .note
                .as_deref()
                .is_some_and(|n| n.contains("already holds")),
        "{:#?}",
        c.edits
    );
}

#[test]
fn a_list_unbound_leaves_the_flow_to_the_security_levels_and_a_missing_entry_is_not_modelled() {
    let site = Campus::network("site-asa");
    let (run, inputs) = site.read(&site.net);
    // Inside (100) to the DMZ (50) with no list bound: ASA allows by its levels.
    let c = change(
        &inputs,
        &run,
        "FW-1",
        &lines(&[DENY, "no access-group inside_access_in in interface inside"]),
        &[to_dmz_web()],
    );
    assert_eq!(c.summary, "2 of 2 lines modelled.", "{:#?}", c.edits);
    assert!(
        matches!(&c.edits[1].edits[..], [Edit::PolicyUnbind { interface: Some(i), direction, .. }] if i == "inside" && direction == "in")
    );
    assert!(
        c.flows[0]
            .impact
            .after
            .iter()
            .all(|p| matches!(p.ending, Ending::Delivered { .. })),
        "{:#?}",
        c.flows[0].impact.after
    );
    assert_eq!(
        decided(&c.flows[0].impact.after).first().map(|d| d.0),
        Some(Verdict::Allow)
    );

    // An entry the list does not hold cannot be removed, and the flow is not judged.
    let c = change(&inputs, &run, "FW-1", &lines(&[UNDO]), &[to_dmz_web()]);
    assert_eq!(c.summary, "0 of 1 line modelled; the rest not shown.");
    assert!(
        matches!(&c.edits[0].edits[..], [Edit::Unknown { reason }] if reason.contains("no entry")),
        "{:#?}",
        c.edits
    );
    assert!(
        matches!(&c.flows[0].result, FlowVerdict::Unjudged { reason } if reason.contains("0 of 1"))
    );
}

#[test]
fn a_nat_rule_added_and_removed_changes_the_translation_and_cites_its_line() {
    let site = Campus::network("site-asa");
    let (run, inputs) = site.read(&site.net);
    // The inside users leave for the DMZ as one address there.
    let pat = "nat (inside,dmz) source dynamic any 172.20.50.99";
    let c = change(&inputs, &run, "FW-1", &lines(&[pat]), &[to_dmz_web()]);
    assert_eq!(c.summary, "1 of 1 line modelled.", "{:#?}", c.edits);
    let f = &c.flows[0];
    assert_eq!(f.result, FlowVerdict::NatChanged, "{:#?}", f.impact.after);
    let hop = at_fw(&f.impact.after)[0];
    assert!(
        hop.hop
            .nat
            .iter()
            .any(|r| r.field == "source" && r.now == "172.20.50.99"),
        "{:#?}",
        hop.hop.nat
    );
    assert!(
        hop.cites
            .iter()
            .any(|c| c.command == format!("{PROPOSED}{pat}")),
        "{:#?}",
        hop.cites
    );
    let fw = |d: &[corelens_topology::DeviceIn]| {
        d.iter().find(|d| d.device_id == "FW-1").unwrap().tables["nat_rule"].clone()
    };
    let (added, ..) = apply(&inputs, &run, "FW-1", &lines(&[pat]));
    let manual: Vec<_> = fw(&added)
        .into_iter()
        .filter(|r| r.extra.get("nat_section_number").and_then(|v| v.as_str()) == Some("1"))
        .collect();
    // Manual NAT, after the section's own rule, numbered as show nat numbers it.
    // Two commands read the section's own rule; the one added is line 2 in each.
    let row = |n: &str, p: bool| (n.to_string(), p);
    assert_eq!(
        manual
            .iter()
            .map(|r| (
                r.get("seq").unwrap().to_string(),
                r.command.starts_with(PROPOSED)
            ))
            .collect::<Vec<_>>(),
        vec![
            row("1", false),
            row("2", true),
            row("1", false),
            row("2", true)
        ]
    );
    // Put at line 1, it comes ahead of the rule in each.
    let first = "nat (inside,dmz) line 1 source dynamic any 172.20.50.99";
    let (added, ..) = apply(&inputs, &run, "FW-1", &lines(&[first]));
    let manual: Vec<_> = fw(&added)
        .into_iter()
        .filter(|r| r.extra.get("nat_section_number").and_then(|v| v.as_str()) == Some("1"))
        .collect();
    assert_eq!(
        manual
            .iter()
            .map(|r| (
                r.get("seq").unwrap().to_string(),
                r.command.starts_with(PROPOSED)
            ))
            .collect::<Vec<_>>(),
        vec![
            row("1", true),
            row("2", false),
            row("1", true),
            row("2", false)
        ]
    );

    // Object NAT removed: the published server no longer answers as 198.51.100.12.
    let typed = [
        "object network DMZ-WEB",
        " no nat (dmz,outside) static 198.51.100.12",
    ];
    let c = change(&inputs, &run, "FW-1", &lines(&typed), &[]);
    assert_eq!(c.summary, "1 of 1 line modelled.", "{:#?}", c.edits);
    assert_eq!(c.edits[0].block.as_deref(), Some("object network DMZ-WEB"));
    let (after, ..) = apply(&inputs, &run, "FW-1", &lines(&typed));
    let nat = |d: &[corelens_topology::DeviceIn]| {
        d.iter().find(|d| d.device_id == "FW-1").unwrap().tables["nat_rule"].clone()
    };
    // Gone as each command read it.
    assert_eq!(nat(&after).len(), nat(&inputs).len() - 2);
    assert!(!nat(&after)
        .iter()
        .any(
            |r| r.extra.get("source_real").and_then(|v| v.as_str()) == Some("DMZ-WEB")
                || r.get("orig_src") == Some("DMZ-WEB")
        ));
    // Numbered again in its section, as show nat numbers it.
    let auto: Vec<String> = nat(&after)
        .iter()
        .filter(|r| r.extra.get("nat_section_number").and_then(|v| v.as_str()) == Some("2"))
        .map(|r| r.get("seq").unwrap().to_string())
        .collect();
    assert_eq!(auto, vec!["1", "2", "1", "2"]);
}

#[test]
fn lines_the_model_does_not_hold_are_counted_and_said() {
    let site = Campus::network("site-asa");
    let (run, inputs) = site.read(&site.net);
    let typed = [
        "object network NEW-HOST",
        " host 172.20.50.20",
        "crypto ikev2 policy 10",
        "access-list inside_access_in webtype permit url any",
    ];
    let c = change(&inputs, &run, "FW-1", &lines(&typed), &[to_dmz_web()]);
    assert_eq!((c.modelled, c.lines), (0, 3), "{:#?}", c.edits);
    assert!(c
        .edits
        .iter()
        .all(|l| !l.modelled && matches!(&l.edits[..], [Edit::Unknown { .. }])));
    assert!(matches!(&c.flows[0].result, FlowVerdict::Unjudged { .. }));
}

#[test]
fn a_router_s_access_list_is_not_in_the_path_model() {
    let campus = Campus::new();
    let (run, inputs) = campus.read(&campus.net);
    let acl = ProposedLine {
        block: Some("ip access-list extended EXAMPLE-ACL".into()),
        line: "ip access-list extended EXAMPLE-ACL".into(),
        touched: vec![corelens_impact::Touched {
            device: "DIST-1".into(),
            object: corelens_impact::Object::Acl {
                name: "EXAMPLE-ACL".into(),
            },
            change: corelens_impact::Change::Changed,
        }],
        ..ProposedLine::default()
    };
    let c = change(&inputs, &run, "DIST-1", &[acl], &[]);
    assert_eq!(c.summary, "0 of 1 line modelled; the rest not shown.");
    assert!(
        matches!(&c.edits[0].edits[..], [Edit::Unknown { reason }] if reason.contains("not in the path model"))
    );
}

/// VLAN 10's users to an address beyond the firewall's outside.
fn to_the_internet(from: &str) -> Flow {
    Flow {
        protocol: Some("tcp".into()),
        port: Some(443),
        ..Flow::new(from, "8.8.8.8", Origin::Proposal)
    }
}

#[test]
fn a_manual_nat_rule_is_read_before_the_object_nat_rules_of_each_command() {
    let site = Campus::network("site-asa");
    let (run, inputs) = site.read(&site.net);
    // The run holds the NAT table twice, once per command; a manual rule
    // goes ahead of section 2 in each, as ASA reads manual NAT first.
    let pat = "nat (inside,outside) source dynamic any 198.51.100.50";
    let c = change(
        &inputs,
        &run,
        "FW-1",
        &lines(&[pat]),
        &[to_the_internet("10.50.10.21")],
    );
    assert_eq!(c.summary, "1 of 1 line modelled.", "{:#?}", c.edits);
    let f = &c.flows[0];
    // The translation changes; the flow then leaves the collected network, so it is not judged further.
    assert_ne!(f.result, FlowVerdict::Unchanged, "{:#?}", f.impact.after);
    let hop = at_fw(&f.impact.after)[0];
    assert!(
        hop.hop
            .nat
            .iter()
            .any(|r| r.field == "source" && r.now == "198.51.100.50" && r.rule == "2 in section 1"),
        "{:#?}",
        hop.hop
    );
    assert!(
        hop.cites
            .iter()
            .any(|c| c.command == format!("{PROPOSED}{pat}")),
        "{:#?}",
        hop.cites
    );
    // Each command's rows hold the rule after their own manual rule and before their object rules.
    let (added, ..) = apply(&inputs, &run, "FW-1", &lines(&[pat]));
    let nat = added.iter().find(|d| d.device_id == "FW-1").unwrap().tables["nat_rule"].clone();
    let section = |r: &corelens_topology::Row| {
        r.extra
            .get("nat_section_number")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    };
    let mut blocks: Vec<Vec<String>> = Vec::new();
    let mut last = String::new();
    for r in &nat {
        let proposed = r.command.starts_with(PROPOSED);
        if !proposed && r.command != last {
            blocks.push(Vec::new());
            last = r.command.clone();
        }
        blocks.last_mut().unwrap().push(format!(
            "{}:{}{}",
            section(r),
            r.get("seq").unwrap_or(""),
            if proposed { "p" } else { "" }
        ));
    }
    assert_eq!(blocks.len(), 2, "{blocks:?}");
    for b in &blocks {
        assert_eq!(&b[..3], &["1:1", "1:2p", "2:1"], "{blocks:?}");
    }
}

#[test]
fn a_nat_rewrite_cites_the_rule_of_its_own_section() {
    let site = Campus::network("site-asa");
    let (run, inputs) = site.read(&site.net);
    // Manual rule 1 that this flow does not match; the DMZ server's object
    // NAT, rule 1 of section 2, still translates it.
    let other = "nat (inside,outside) line 1 source static SITE-USERS-20 SITE-USERS-20 destination static HQ-INFRA HQ-INFRA";
    let c = change(
        &inputs,
        &run,
        "FW-1",
        &lines(&[other]),
        &[to_the_internet("172.20.50.10")],
    );
    assert_eq!(c.summary, "1 of 1 line modelled.", "{:#?}", c.edits);
    let hop = at_fw(&c.flows[0].impact.after)[0];
    assert!(
        hop.hop
            .nat
            .iter()
            .any(|r| r.field == "source" && r.now == "198.51.100.12"),
        "{:#?}",
        hop.hop
    );
    assert!(
        hop.cites.iter().any(|c| c.command == "show nat"),
        "{:#?}",
        hop.cites
    );
    assert!(
        !hop.cites.iter().any(|c| c.command.starts_with(PROPOSED)),
        "the proposed rule translated nothing: {:#?}",
        hop.cites
    );
}

fn nat_rows(d: &[corelens_topology::DeviceIn]) -> Vec<corelens_topology::Row> {
    d.iter().find(|d| d.device_id == "FW-1").unwrap().tables["nat_rule"].clone()
}

/// Two NAT rules that differ only in their service are two rules: the
/// device adds the one without a service beside the one with it, and
/// removing one by its service leaves the other.
#[test]
fn a_nat_rule_differing_only_by_its_service_is_another_rule() {
    let site = Campus::network("site-asa");
    let (run, inputs) = site.read(&site.net);
    let with_svc =
        "nat (inside,outside) source static SITE-USERS-10 SITE-USERS-10 service SVC-A SVC-A";
    let (inputs, run, edits, _) = apply(&inputs, &run, "FW-1", &lines(&[with_svc]));
    assert!(edits[0].modelled, "{edits:#?}");
    let held = nat_rows(&inputs).len();

    let every = "nat (inside,outside) line 1 source static SITE-USERS-10 SITE-USERS-10";
    let (after, _, edits, _) = apply(&inputs, &run, "FW-1", &lines(&[every]));
    assert!(edits[0].modelled, "{edits:#?}");
    assert!(
        !edits[0]
            .note
            .as_deref()
            .is_some_and(|n| n.contains("already holds")),
        "{edits:#?}"
    );
    assert_eq!(
        nat_rows(&after).len(),
        held + 2,
        "one more rule as each command read the table"
    );

    // Removed by another service: the device holds no such rule.
    let other =
        "no nat (inside,outside) source static SITE-USERS-10 SITE-USERS-10 service SVC-B SVC-B";
    let (after, _, edits, _) = apply(&inputs, &run, "FW-1", &lines(&[other]));
    assert!(!edits[0].modelled, "{edits:#?}");
    assert_eq!(nat_rows(&after).len(), held);
    // Removed by its own service: it goes, as each command read it.
    let (after, _, edits, _) = apply(&inputs, &run, "FW-1", &lines(&[&format!("no {with_svc}")]));
    assert!(edits[0].modelled, "{edits:#?}");
    assert_eq!(nat_rows(&after).len(), held - 2);
}

/// ASA reads object NAT's rules static first, then dynamic, each the
/// fewest real addresses first: a rule for a /24 added beside one for
/// the /16 it is in is read first, whatever order they were typed in.
#[test]
fn an_object_nat_rule_is_read_in_asa_s_most_specific_first_order() {
    let site = Campus::network("site-asa");
    let (run, inputs) = site.read(&site.net);
    // The site with VLAN 10's own rule gone and one for all of SITE-NET.
    let setup = [
        "object network SITE-USERS-10",
        " no nat (inside,outside) dynamic interface",
        "object network SITE-NET",
        " nat (inside,outside) dynamic 198.51.100.60",
    ];
    let (inputs, run, edits, _) = apply(&inputs, &run, "FW-1", &lines(&setup));
    assert!(edits.iter().all(|e| e.modelled), "{edits:#?}");
    let c = change(
        &inputs,
        &run,
        "FW-1",
        &lines(&[
            "object network SITE-USERS-10",
            " nat (inside,outside) dynamic 198.51.100.50",
        ]),
        &[to_the_internet("10.50.10.21")],
    );
    let f = &c.flows[0];
    let before = at_fw(&f.impact.before)[0];
    assert!(
        before
            .hop
            .nat
            .iter()
            .any(|r| r.field == "source" && r.now == "198.51.100.60"),
        "{:#?}",
        before.hop.nat
    );
    assert_eq!(c.summary, "1 of 1 line modelled.", "{:#?}", c.edits);
    let hop = at_fw(&f.impact.after)[0];
    assert!(
        hop.hop
            .nat
            .iter()
            .any(|r| r.field == "source" && r.now == "198.51.100.50"),
        "the /24's rule is read before the /16's: {:#?}",
        hop.hop.nat
    );
}

/// A remark removed moves the lines after it up on the device; the policy
/// table holds no remarks, so a `line N` entry later in the same change
/// cannot be placed and is not modelled, rather than put ahead of the
/// rule it would follow.
#[test]
fn an_entry_at_a_line_after_a_remark_removed_is_not_placed_where_the_device_would_not() {
    let site = Campus::network("site-asa");
    let (run, inputs) = site.read(&site.net);
    // Line 3 is the remark over the DMZ permit at line 4.
    let typed = ["no access-list inside_access_in remark public web server in the DMZ", "access-list inside_access_in line 4 extended deny tcp 10.50.10.0 255.255.255.0 host 172.20.50.10 eq https"];
    let c = change(&inputs, &run, "FW-1", &lines(&typed), &[to_dmz_web()]);
    assert!(c.edits[0].modelled, "{:#?}", c.edits);
    // On the device the permit is line 3 now and the deny goes in after it.
    assert_ne!(
        c.flows[0].result,
        FlowVerdict::VerdictChanged,
        "{:#?}",
        c.flows[0].impact.after
    );
    assert!(
        !c.edits[1].modelled
            && matches!(&c.edits[1].edits[..], [Edit::Unknown { reason }] if reason.contains("remark")),
        "{:#?}",
        c.edits
    );
}
