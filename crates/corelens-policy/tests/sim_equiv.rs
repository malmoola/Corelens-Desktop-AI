//! A translation of a simulated firewall read back and compared with its
//! source in Corelens's model.

mod sim;

use std::path::PathBuf;
use std::sync::Arc;

use corelens_catalog::Catalog;
use corelens_collect::run::RunOptions;
use corelens_policy::equiv::CAP;
use corelens_policy::{compare, emit, Map, PolicySet, Reading, Target};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn catalog(os: &str) -> Catalog {
    corelens_catalog::load_dir(&repo().join("resources/catalog"))
        .unwrap()
        .into_iter()
        .find(|c| c.os == os)
        .unwrap()
}

fn options() -> RunOptions {
    RunOptions {
        engine: Some(Arc::new(corelens_catalog::textfsm::Engine::new(
            repo().join("resources/templates/ntc"),
        ))),
        ..Default::default()
    }
}

fn asa_map() -> Map {
    Map::new(&[
        ("outside", "port1"),
        ("inside", "port2"),
        ("dmz", "port3"),
        ("management", "mgmt"),
    ])
}

fn asa_identity() -> Map {
    Map::new(&[
        ("outside", "outside"),
        ("inside", "inside"),
        ("dmz", "dmz"),
        ("management", "management"),
    ])
}

/// The FortiOS text without the policy named `name`.
fn drop_policy(text: &str, name: &str) -> String {
    let at = text
        .find(&format!("        set name \"{name}\"\n"))
        .unwrap_or_else(|| panic!("no {name} in\n{text}"));
    let start = text[..at].rfind("    edit ").unwrap();
    let end = at + text[at..].find("    next\n").unwrap() + "    next\n".len();
    format!("{}{}", &text[..start], &text[end..])
}

/// The site's ASA written as an ASA, every interface mapped to itself:
/// every class compared is decided the same, within the cap, and the result
/// says it is equivalence in the model only.
#[test]
fn an_identity_translation_gives_no_difference() {
    let devices = sim::collected("site-asa");
    let d = sim::device(&devices, "fw-1");
    let set = PolicySet::read(d);
    let (cat, options) = (catalog("cisco_asa"), options());
    let map = asa_identity();
    let r = emit(&set, Target::Asa, &map);
    let e = compare(
        d,
        &set,
        &r,
        Target::Asa,
        &map,
        &Reading {
            catalog: &cat,
            options: &options,
        },
    );
    assert_eq!(
        e.statement,
        "Equivalent in Corelens's model, not proven on a device."
    );
    assert!(
        e.differences.is_empty() && e.by_rule.is_empty(),
        "{:#?}",
        e.differences
    );
    assert!(e.unread.is_empty(), "{:?}", e.unread);
    assert!(e.not_sampled.is_empty(), "{:?}", e.not_sampled);
    // The cap is held and stated, and the rules with classes left are named.
    assert_eq!((e.cap, e.compared), (CAP, CAP));
    assert!(e.capped && !e.not_all_compared.is_empty());
    assert_eq!(e.equal + e.undetermined, e.compared);
    assert!(
        e.limits[0].contains("At most 400 flow classes"),
        "{:?}",
        e.limits
    );
    // An ASA's NAT is compared on the policy sets only, and between two ASAs it is not translated.
    assert!(e
        .limits
        .iter()
        .any(|l| l.contains("NAT is compared on the policy sets only")));
    assert_eq!(e.nat.len(), 4);
    assert!(
        e.nat
            .iter()
            .all(|n| n.outcome == "not_carried" && !n.cites.is_empty()),
        "{:#?}",
        e.nat
    );
    // Nothing of the site's own rules is shadowed or redundant.
    assert!(e.shadowed.is_empty(), "{:#?}", e.shadowed);
}

/// The ASA written as FortiOS: what was translated decides as the ASA
/// does, and the published web server's virtual IP, read back from the
/// text, publishes what the ASA's static NAT does.
#[test]
fn the_asa_as_fortios_decides_as_the_asa_does() {
    let devices = sim::collected("site-asa");
    let d = sim::device(&devices, "fw-1");
    let set = PolicySet::read(d);
    let (cat, options) = (catalog("fortios"), options());
    let r = emit(&set, Target::Fortios, &asa_map());
    let e = compare(
        d,
        &set,
        &r,
        Target::Fortios,
        &asa_map(),
        &Reading {
            catalog: &cat,
            options: &options,
        },
    );
    assert!(e.differences.is_empty(), "{:#?}", e.differences);
    assert!(e.unread.is_empty(), "{:?}", e.unread);
    let web = e
        .nat
        .iter()
        .find(|n| n.subject == "NAT section 2 rule 1")
        .unwrap();
    assert_eq!(web.outcome, "carried", "{web:#?}");
    assert!(
        web.detail.contains("172.20.50.10") && web.detail.contains("198.51.100.12"),
        "{}",
        web.detail
    );
    assert_eq!(web.cites.len(), 2);
}

/// A policy taken out of the text on purpose: the flows its source rule
/// allowed are listed under that rule, with the rule's row, each allowed
/// by the ASA and denied by the text.
#[test]
fn a_rule_dropped_on_purpose_lists_its_flows() {
    let devices = sim::collected("site-asa");
    let d = sim::device(&devices, "fw-1");
    let set = PolicySet::read(d);
    let (cat, options) = (catalog("fortios"), options());
    let mut r = emit(&set, Target::Fortios, &asa_map());
    r.text = drop_policy(&r.text, "inside_access_in-2");
    let e = compare(
        d,
        &set,
        &r,
        Target::Fortios,
        &asa_map(),
        &Reading {
            catalog: &cat,
            options: &options,
        },
    );
    assert_eq!(e.by_rule.len(), 1, "{:#?}", e.by_rule);
    let erp = &e.by_rule[0];
    assert_eq!(erp.rule.as_deref(), Some("inside_access_in line 2"));
    let line2 = set
        .rules
        .iter()
        .find(|x| x.label() == "inside_access_in line 2")
        .unwrap();
    assert_eq!(erp.cites, vec![line2.cite.clone()]);
    assert_eq!(
        erp.cites[0].command.as_deref(),
        Some("show running-config access-list")
    );
    assert!(!erp.flows.is_empty());
    // Its flows: from the site's users to the HQ data centre on the ERP ports.
    for f in &erp.flows {
        assert_eq!((f.from.as_str(), f.protocol), ("inside", 6), "{f:?}");
        assert!(
            f.src.starts_with("10.50.")
                && f.dst.starts_with("10.100.")
                && matches!(f.port, Some(443) | Some(8443)),
            "{}",
            f.text()
        );
    }
    for x in &e.differences {
        assert_eq!(
            (x.source.verdict, x.target.verdict),
            (
                corelens_path::firewall::Verdict::Allow,
                corelens_path::firewall::Verdict::Deny
            ),
            "{x:#?}"
        );
        assert_eq!(x.source.rule.as_deref(), Some("inside_access_in (2)"));
    }
}

/// A Palo Alto written as FortiOS: the rule written by object names
/// decides as the Palo Alto does; each rule matching applications is not
/// translated, and its flows are listed under it.
#[test]
fn the_palo_alto_s_object_rule_is_equivalent_and_its_app_id_rules_list_their_flows() {
    let devices = sim::collected("edge-paloalto");
    let d = sim::device(&devices, "pa-edge-1");
    let set = PolicySet::read(d);
    let (cat, options) = (catalog("fortios"), options());
    let map = Map::new(&[
        ("trust", "inside"),
        ("untrust", "outside"),
        ("dmz", "dmz"),
        ("vpn", "vpn"),
    ]);
    let r = emit(&set, Target::Fortios, &map);
    let e = compare(
        d,
        &set,
        &r,
        Target::Fortios,
        &map,
        &Reading {
            catalog: &cat,
            options: &options,
        },
    );
    let rules: Vec<&str> = e.by_rule.iter().filter_map(|x| x.rule.as_deref()).collect();
    assert!(!rules.contains(&"it-to-dmz-mgmt (10)"), "{rules:?}");
    assert!(
        rules.contains(&"trust-to-internet-web (1)") && rules.contains(&"trust-to-dmz-admin (6)"),
        "{rules:?}"
    );
    for x in &e.by_rule {
        let gap = r
            .not_mapped
            .iter()
            .find(|n| Some(n.subject.as_str()) == x.rule.as_deref());
        assert!(
            gap.is_some_and(|g| g.code == "app_id"),
            "{:?} differs and is not listed as App-ID: {:#?}",
            x.rule,
            x.flows
        );
    }
}

/// An ASA list with two lines added after the site's own: a copy of an
/// earlier permit, which never decides, and a permit after the list's
/// `deny ip any any`, which never does what it says.
#[test]
fn a_shadowed_rule_and_a_redundant_one_are_reported_with_the_rules_before_them() {
    let mut devices = sim::collected("site-asa");
    let fw = devices.iter_mut().find(|d| d.device_id == "fw-1").unwrap();
    let rows = fw.tables.get_mut("fw_policy").unwrap();
    let line = |rows: &Vec<corelens_topology::Row>, n: &str| {
        rows.iter()
            .find(|r| r.get("name") == Some("inside_access_in") && r.get("seq") == Some(n))
            .cloned()
            .unwrap()
    };
    let mut copy = line(rows, "2");
    copy.columns.insert("seq".into(), "15".into());
    let mut late = line(rows, "14");
    late.columns.insert("seq".into(), "16".into());
    late.columns.insert("action".into(), "permit".into());
    late.columns
        .insert("src_addr".into(), "10.50.10.0/24".into());
    late.columns
        .insert("dst_addr".into(), "198.51.100.0/24".into());
    late.columns.insert("services".into(), "tcp/22".into());
    rows.push(copy);
    rows.push(late);
    let set = PolicySet::read(fw);
    let found = corelens_policy::equiv::shadowed(&set);
    assert_eq!(found.len(), 2, "{found:#?}");
    let redundant = &found[0];
    assert_eq!(
        (redundant.rule.as_str(), redundant.kind.as_str()),
        ("inside_access_in line 15", "redundant")
    );
    assert_eq!(redundant.by, vec!["inside_access_in line 2".to_string()]);
    let shadowed = &found[1];
    assert_eq!(
        (shadowed.rule.as_str(), shadowed.kind.as_str()),
        ("inside_access_in line 16", "shadowed")
    );
    assert!(
        shadowed
            .by
            .contains(&"inside_access_in line 14".to_string()),
        "{shadowed:#?}"
    );
    assert!(
        shadowed.reason.contains("never decides"),
        "{}",
        shadowed.reason
    );
    // Each cites its own row first, then the rows of the rules before it.
    let own = set
        .rules
        .iter()
        .find(|r| r.label() == "inside_access_in line 16")
        .unwrap();
    assert_eq!(shadowed.cites[0], own.cite);
    assert_eq!(shadowed.cites.len(), 1 + shadowed.by.len());
}

/// A Palo Alto rule matching only by ports after an App-ID rule on the same
/// ports still decides every flow of another application, so it is never
/// reported as never deciding because of the App-ID rule.
#[test]
fn a_port_rule_after_an_app_id_rule_on_the_same_ports_is_not_reported_as_never_deciding() {
    let mut devices = sim::collected("edge-paloalto");
    let fw = devices
        .iter_mut()
        .find(|d| d.device_id == "pa-edge-1")
        .unwrap();
    let rows = fw.tables.get_mut("fw_policy").unwrap();
    let dns = rows
        .iter_mut()
        .find(|r| r.get("name") == Some("trust-to-internet-dns"))
        .unwrap();
    dns.columns.insert("services".into(), "tcp/443".into());
    dns.columns.insert("applications".into(), "any".into());
    let set = PolicySet::read(fw);
    let web = set
        .rules
        .iter()
        .find(|r| r.name.as_deref() == Some("trust-to-internet-web"))
        .unwrap();
    assert!(
        web.concepts
            .iter()
            .any(|c| matches!(c, corelens_policy::model::Concept::AppId { .. })),
        "{web:#?}"
    );
    let found = corelens_policy::equiv::shadowed(&set);
    assert!(
        !found.iter().any(|s| s.rule == "trust-to-internet-dns (2)"),
        "{found:#?}"
    );
    assert!(
        !found
            .iter()
            .any(|s| s.by.iter().any(|b| b == "trust-to-internet-web (1)")),
        "{found:#?}"
    );
}
