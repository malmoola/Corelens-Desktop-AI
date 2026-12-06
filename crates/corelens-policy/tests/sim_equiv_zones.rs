//! The PAN-OS and Juniper SRX translations of the simulated firewalls read
//! back and compared with their sources in Corelens's model. There is no
//! SRX among the simulated networks: the SRX texts are the ASA's, the
//! FortiGate's and the Palo Alto's policies written in the syntax of
//! Juniper's documentation, and read back by Corelens's own reading of it.

mod sim;

use std::path::PathBuf;
use std::sync::Arc;

use corelens_catalog::Catalog;
use corelens_collect::run::RunOptions;
use corelens_path::firewall::Verdict;
use corelens_policy::equiv::{Equivalence, CAP};
use corelens_policy::{compare, emit, Map, PolicySet, Reading, Report, Target};
use corelens_topology::DeviceIn;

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
        ("outside", "untrust"),
        ("inside", "trust"),
        ("dmz", "dmz"),
        ("management", "mgmt"),
    ])
}

fn check(d: &DeviceIn, set: &PolicySet, r: &Report, target: Target, map: &Map) -> Equivalence {
    let (cat, options) = (catalog(target.os()), options());
    compare(
        d,
        set,
        r,
        target,
        map,
        &Reading {
            catalog: &cat,
            options: &options,
        },
    )
}

/// The text without the lines of the policies or rules named `name`, and its copies for other zone pairs.
fn drop_rule(text: &str, name: &str) -> String {
    let srx = format!(" policy {name}");
    let pan = format!(" rules {name} ");
    let out: Vec<&str> = text
        .lines()
        .filter(|l| {
            !(l.contains(&pan)
                || l.split(&srx)
                    .nth(1)
                    .is_some_and(|rest| rest.starts_with(' ') || rest.starts_with('-')))
        })
        .collect();
    format!("{}\n", out.join("\n"))
}

/// The site's ASA written for PAN-OS and for an SRX: every class compared
/// is decided as the ASA decides it, within the cap; the SRX's static NAT,
/// read back, publishes what the ASA's does, and PAN-OS's is not written.
#[test]
fn the_asa_as_panos_and_srx_decides_as_the_asa_does() {
    let devices = sim::collected("site-asa");
    let d = sim::device(&devices, "fw-1");
    let set = PolicySet::read(d);
    for target in [Target::Panos, Target::Srx] {
        let r = emit(&set, target, &asa_map());
        let e = check(d, &set, &r, target, &asa_map());
        assert_eq!(
            e.statement,
            "Equivalent in Corelens's model, not proven on a device."
        );
        assert!(
            e.differences.is_empty() && e.by_rule.is_empty(),
            "{target:?}: {:#?}",
            e.differences
        );
        assert!(e.unread.is_empty(), "{target:?}: {:?}", e.unread);
        assert!(e.not_sampled.is_empty(), "{target:?}: {:?}", e.not_sampled);
        assert_eq!((e.cap, e.compared), (CAP, CAP), "{target:?}");
        assert!(e.capped, "{target:?}");
        assert_eq!(e.equal + e.undetermined, e.compared, "{target:?}");
        assert_eq!(e.undetermined, 0, "{target:?}: {:#?}", e.unjudged);
        assert!(
            e.limits
                .iter()
                .any(|l| l.contains("documented `set` syntax") && l.contains("has met a device")),
            "{target:?}: {:?}",
            e.limits
        );
        let web = e
            .nat
            .iter()
            .find(|n| n.subject == "NAT section 2 rule 1")
            .unwrap();
        match target {
            Target::Srx => {
                assert_eq!(web.outcome, "carried", "{web:#?}");
                assert!(
                    web.detail.contains("172.20.50.10") && web.detail.contains("198.51.100.12"),
                    "{}",
                    web.detail
                );
            }
            _ => assert_eq!(web.outcome, "not_carried", "{web:#?}"),
        }
        assert_eq!(web.cites.len(), 2);
    }
}

/// A rule taken out of each text on purpose: its flows are listed under
/// the source rule, with its row, allowed by the ASA and denied by the text.
#[test]
fn a_rule_dropped_on_purpose_lists_its_flows() {
    let devices = sim::collected("site-asa");
    let d = sim::device(&devices, "fw-1");
    let set = PolicySet::read(d);
    let line2 = set
        .rules
        .iter()
        .find(|x| x.label() == "inside_access_in line 2")
        .unwrap();
    for target in [Target::Panos, Target::Srx] {
        let mut r = emit(&set, target, &asa_map());
        let before = r.text.lines().count();
        r.text = drop_rule(&r.text, "inside_access_in-2");
        assert!(
            r.text.lines().count() < before,
            "{target:?}: nothing dropped"
        );
        let e = check(d, &set, &r, target, &asa_map());
        assert_eq!(e.by_rule.len(), 1, "{target:?}: {:#?}", e.by_rule);
        let erp = &e.by_rule[0];
        assert_eq!(
            erp.rule.as_deref(),
            Some("inside_access_in line 2"),
            "{target:?}"
        );
        assert_eq!(erp.cites, vec![line2.cite.clone()]);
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
        assert!(
            e.differences
                .iter()
                .all(|x| (x.source.verdict, x.target.verdict) == (Verdict::Allow, Verdict::Deny)),
            "{target:?}: {:#?}",
            e.differences
        );
    }
}

/// The FortiGate and the Palo Alto written for both: the only rules whose
/// flows differ are the rules listed as not translated (the policy with
/// security profiles; the rules matching applications), and the rule
/// written by object names decides as the Palo Alto does.
#[test]
fn only_the_rules_listed_as_not_translated_differ() {
    let fgt_map = Map::new(&[
        ("VL10-USERS", "trust"),
        ("VL20-VOICE", "voice"),
        ("VL99-MGMT", "mgmt"),
        ("virtual-wan-link", "untrust"),
        ("HQ-VPN", "vpn"),
    ]);
    let pan_map = Map::new(&[
        ("trust", "trust"),
        ("untrust", "untrust"),
        ("dmz", "dmz"),
        ("vpn", "vpn"),
    ]);
    for (net, dev, map) in [
        ("branch-fortigate", "fgt-1", fgt_map),
        ("edge-paloalto", "pa-edge-1", pan_map),
    ] {
        let devices = sim::collected(net);
        let d = sim::device(&devices, dev);
        let set = PolicySet::read(d);
        for target in [Target::Panos, Target::Srx] {
            let r = emit(&set, target, &map);
            let e = check(d, &set, &r, target, &map);
            assert!(e.unread.is_empty(), "{dev} {target:?}: {:?}", e.unread);
            assert!(!e.by_rule.is_empty(), "{dev} {target:?}");
            for x in &e.by_rule {
                let listed = r
                    .not_mapped
                    .iter()
                    .any(|n| Some(n.subject.as_str()) == x.rule.as_deref());
                assert!(
                    listed,
                    "{dev} {target:?}: {:?} differs and is not listed: {:#?}",
                    x.rule, x.flows
                );
            }
            let rules: Vec<&str> = e.by_rule.iter().filter_map(|x| x.rule.as_deref()).collect();
            assert!(
                !rules.contains(&"it-to-dmz-mgmt (10)") && !rules.contains(&"LAN-to-HQ (2)"),
                "{dev} {target:?}: {rules:?}"
            );
        }
    }
}

/// A FortiGate letting its LAN out with NAT: on an SRX the policy's NAT is a
/// source NAT rule set, read back from the text; its virtual IP is listed
/// and so not carried.
#[test]
fn an_srx_source_nat_rule_set_is_read_back() {
    use corelens_topology::Row;
    let row = |command: &str, cols: &[(&str, &str)], extra: serde_json::Value| Row {
        command: command.into(),
        columns: cols
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        extra: extra.as_object().cloned().unwrap_or_default(),
        at: Some(1),
    };
    let d = DeviceIn {
        device_id: "fgt".into(),
        os: Some("fortios".into()),
        tables: [
            (
                "fw_policy".to_string(),
                vec![
                    row(
                        "show_firewall_policy",
                        &[
                            ("seq", "1"),
                            ("name", "WEB-IN"),
                            ("src_zones", "wan1"),
                            ("dst_zones", "lan"),
                            ("src_addr", "all"),
                            ("dst_addr", "WEB-VIP"),
                            ("services", "HTTPS"),
                            ("action", "accept"),
                            ("enabled", "enable"),
                            ("nat", "disable"),
                        ],
                        serde_json::json!({"logtraffic": "all", "schedule": "always"}),
                    ),
                    row(
                        "show_firewall_policy",
                        &[
                            ("seq", "2"),
                            ("name", "LAN-OUT"),
                            ("src_zones", "lan"),
                            ("dst_zones", "wan1"),
                            ("src_addr", "LAN"),
                            ("dst_addr", "all"),
                            ("services", "ALL"),
                            ("action", "accept"),
                            ("enabled", "enable"),
                            ("nat", "enable"),
                        ],
                        serde_json::json!({"logtraffic": "disable", "schedule": "always"}),
                    ),
                ],
            ),
            (
                "fw_object".to_string(),
                vec![
                    row(
                        "show_firewall_address",
                        &[("name", "LAN"), ("network", "10.0.0.0 255.255.255.0")],
                        serde_json::Value::Null,
                    ),
                    row(
                        "show_firewall_address",
                        &[("name", "all"), ("network", "0.0.0.0 0.0.0.0")],
                        serde_json::Value::Null,
                    ),
                ],
            ),
            (
                "nat_rule".to_string(),
                vec![row(
                    "show_firewall_vip",
                    &[
                        ("seq", "WEB-VIP"),
                        ("type", "vip static-nat"),
                        ("orig_dst", "203.0.113.5"),
                        ("trans_dst", "10.0.0.5"),
                        ("in_zone_if", "wan1"),
                    ],
                    serde_json::Value::Null,
                )],
            ),
        ]
        .into(),
        ..Default::default()
    };
    let set = PolicySet::read(&d);
    let map = Map::new(&[("wan1", "untrust"), ("lan", "trust")]);
    let r = emit(&set, Target::Srx, &map);
    let e = check(&d, &set, &r, Target::Srx, &map);
    assert!(e.unread.is_empty(), "{:?}", e.unread);
    let out = e.nat.iter().find(|n| n.subject == "LAN-OUT (2)").unwrap();
    assert_eq!(out.outcome, "carried", "{out:#?}");
    let vip = e.nat.iter().find(|n| n.subject == "NAT WEB-VIP").unwrap();
    assert_eq!(vip.outcome, "not_carried", "{vip:#?}");
    // The LAN's way out decides as the FortiGate does; the published server's policy is the one rule that differs, and it is listed.
    let rules: Vec<Option<&str>> = e.by_rule.iter().map(|x| x.rule.as_deref()).collect();
    assert!(rules.iter().all(|x| *x == Some("WEB-IN (1)")), "{rules:?}");
}

/// Traffic that enters and leaves an ASA by one interface is compared, as
/// the ASA denies it: both texts decide it so, and a PAN-OS text without its
/// deny within a zone lets an inside rule allow it, which is listed under
/// that rule.
#[test]
fn an_asa_interface_s_own_traffic_is_compared() {
    let devices = sim::collected("site-asa");
    let d = sim::device(&devices, "fw-1");
    let set = PolicySet::read(d);
    for target in [Target::Panos, Target::Srx] {
        let r = emit(&set, target, &asa_map());
        let e = check(d, &set, &r, target, &asa_map());
        assert!(e.differences.is_empty(), "{target:?}: {:#?}", e.differences);
        assert!(
            e.limits
                .iter()
                .any(|l| l.contains("from a zone to itself is compared")),
            "{target:?}: {:?}",
            e.limits
        );
    }
    let mut r = emit(&set, Target::Panos, &asa_map());
    let before = r.text.lines().count();
    r.text = drop_rule(&r.text, "same-interface-trust");
    assert_eq!(r.text.lines().count() + 1, before, "{}", r.text);
    let e = check(d, &set, &r, Target::Panos, &asa_map());
    assert!(!e.differences.is_empty());
    for x in &e.differences {
        assert_eq!(
            (x.flow.from.as_str(), x.flow.to.as_str()),
            ("inside", "inside"),
            "{x:#?}"
        );
        assert_eq!(
            (x.source.verdict, x.target.verdict),
            (Verdict::Deny, Verdict::Allow),
            "{x:#?}"
        );
        assert!(
            x.source_rule
                .as_deref()
                .is_some_and(|l| l.starts_with("inside_access_in line ")),
            "{x:#?}"
        );
    }
}

/// A disabled FortiOS policy's NAT translates nothing: on an SRX its source
/// NAT rule set is written deactivated and read back as translating
/// nothing; written active, it is said to differ. On an ASA its NAT rule is
/// written `inactive`.
#[test]
fn a_disabled_policy_s_nat_is_written_inactive() {
    use corelens_topology::Row;
    let row = |command: &str, cols: &[(&str, &str)], extra: serde_json::Value| Row {
        command: command.into(),
        columns: cols
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        extra: extra.as_object().cloned().unwrap_or_default(),
        at: Some(1),
    };
    let d = DeviceIn {
        device_id: "fgt".into(),
        os: Some("fortios".into()),
        tables: [
            (
                "fw_policy".to_string(),
                vec![
                    row(
                        "show_firewall_policy",
                        &[
                            ("seq", "1"),
                            ("name", "LAN-OUT"),
                            ("src_zones", "lan"),
                            ("dst_zones", "wan1"),
                            ("src_addr", "LAN"),
                            ("dst_addr", "all"),
                            ("services", "ALL"),
                            ("action", "accept"),
                            ("enabled", "disable"),
                            ("nat", "enable"),
                        ],
                        serde_json::json!({"logtraffic": "disable", "schedule": "always"}),
                    ),
                    row(
                        "show_firewall_policy",
                        &[
                            ("seq", "2"),
                            ("name", "LAN-OUT-2"),
                            ("src_zones", "lan"),
                            ("dst_zones", "wan1"),
                            ("src_addr", "LAN"),
                            ("dst_addr", "all"),
                            ("services", "ALL"),
                            ("action", "accept"),
                            ("enabled", "enable"),
                            ("nat", "disable"),
                        ],
                        serde_json::json!({"logtraffic": "disable", "schedule": "always"}),
                    ),
                ],
            ),
            (
                "fw_object".to_string(),
                vec![
                    row(
                        "show_firewall_address",
                        &[("name", "LAN"), ("network", "10.0.0.0 255.255.255.0")],
                        serde_json::Value::Null,
                    ),
                    row(
                        "show_firewall_address",
                        &[("name", "all"), ("network", "0.0.0.0 0.0.0.0")],
                        serde_json::Value::Null,
                    ),
                ],
            ),
        ]
        .into(),
        ..Default::default()
    };
    let set = PolicySet::read(&d);
    let map = Map::new(&[("wan1", "untrust"), ("lan", "trust")]);
    let mut r = emit(&set, Target::Srx, &map);
    assert!(
        r.text
            .contains("deactivate security nat source rule-set LAN-OUT-nat\n"),
        "{}",
        r.text
    );
    let e = check(&d, &set, &r, Target::Srx, &map);
    assert!(e.unread.is_empty(), "{:?}", e.unread);
    let out = e.nat.iter().find(|n| n.subject == "LAN-OUT (1)").unwrap();
    assert_eq!(out.outcome, "carried", "{out:#?}");
    assert!(out.detail.contains("disabled"), "{}", out.detail);
    r.text = r
        .text
        .replace("deactivate security nat source rule-set LAN-OUT-nat\n", "");
    let e = check(&d, &set, &r, Target::Srx, &map);
    let out = e.nat.iter().find(|n| n.subject == "LAN-OUT (1)").unwrap();
    assert_eq!(out.outcome, "differs", "{out:#?}");

    let r = emit(
        &set,
        Target::Asa,
        &Map::new(&[("wan1", "outside"), ("lan", "inside")]),
    );
    assert!(
        r.text
            .contains("nat (inside,outside) after-auto source dynamic LAN interface inactive\n"),
        "{}",
        r.text
    );
}
