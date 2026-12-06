//! The simulated firewalls' policy written for the other vendor: the
//! site-asa ASA as FortiOS, the branch FortiGate as an ASA, and the Palo
//! Alto as both. Each rule is in the text or in the report, never neither.

mod sim;

use corelens_policy::model::Vendor;
use corelens_policy::{emit, Map, PolicySet, Report, Target};
use corelens_topology::{DeviceIn, Row};

fn asa() -> PolicySet {
    PolicySet::read(sim::device(&sim::collected("site-asa"), "fw-1"))
}

fn fgt() -> PolicySet {
    PolicySet::read(sim::device(&sim::collected("branch-fortigate"), "fgt-1"))
}

fn asa_map() -> Map {
    Map::new(&[
        ("outside", "port1"),
        ("inside", "port2"),
        ("dmz", "port3"),
        ("management", "mgmt"),
    ])
}

fn fgt_map() -> Map {
    Map::new(&[
        ("VL10-USERS", "inside"),
        ("VL20-VOICE", "voice"),
        ("VL99-MGMT", "mgmt"),
        ("virtual-wan-link", "outside"),
        ("HQ-VPN", "outside"),
    ])
}

/// The block of a FortiOS policy that has `set name "<name>"`.
fn policy<'a>(text: &'a str, name: &str) -> &'a str {
    let at = text
        .find(&format!("set name \"{name}\""))
        .unwrap_or_else(|| panic!("no policy {name} in\n{text}"));
    let start = text[..at].rfind("    edit ").unwrap();
    let end = at + text[at..].find("    next\n").unwrap();
    &text[start..end]
}

/// Every rule is a policy of the text or listed as not translated.
fn accounted(set: &PolicySet, r: &Report, policies: usize) {
    let listed: Vec<&str> = r.not_mapped.iter().map(|n| n.subject.as_str()).collect();
    let missing = set
        .rules
        .iter()
        .filter(|x| listed.contains(&x.label().as_str()))
        .count();
    assert_eq!(
        set.rules.len(),
        policies + missing,
        "{}: {policies} written, {missing} listed\n{}",
        set.name,
        r.text
    );
}

/// Corelens's own scrub finds nothing in the text to take out.
fn no_secret_in(text: &str) {
    assert_eq!(corelens_collect::scrub::scrub(text), text);
    assert!(corelens_collect::scrub::looks_clean(text));
}

#[test]
fn the_asa_as_fortios() {
    let set = asa();
    let r = emit(&set, Target::Fortios, &asa_map());
    let text = &r.text;
    assert!(text.starts_with("# Translated by Corelens from FW-1 (Cisco ASA) to FortiOS, for review.\n# Untested on a device. Corelens has not sent it anywhere.\n"), "{text}");
    // Objects as the ASA defines them, under their names.
    assert!(
        text.contains(
            "    edit \"SITE-USERS-10\"\n        set subnet 10.50.10.0 255.255.255.0\n    next\n"
        ),
        "{text}"
    );
    assert!(text.contains("    edit \"SITE-USERS\"\n        set member \"SITE-USERS-10\" \"SITE-USERS-20\"\n    next\n"), "{text}");
    assert!(
        text.contains("    edit \"ERP-CLIENT\"\n        set tcp-portrange 8443\n    next\n"),
        "{text}"
    );
    assert!(
        text.contains(
            "    edit \"ERP-PORTS\"\n        set member \"ERP-WEB\" \"ERP-CLIENT\"\n    next\n"
        ),
        "{text}"
    );
    // Fourteen of the fifteen lines are policies, in the ASA's order; the
    // list no access-group binds is listed instead. Before them, a deny from
    // each interface to itself, which the ASA denies whatever its lists say.
    assert_eq!(
        text.matches("\n    edit ").count() - text.matches("    edit \"").count(),
        18,
        "{text}"
    );
    for (n, i) in ["port3", "port2", "mgmt", "port1"].iter().enumerate() {
        let own = policy(text, &format!("same-interface-{i}"));
        assert!(
            own.starts_with(&format!("    edit {}\n", n + 1))
                && own.contains(&format!(
                    "set srcintf \"{i}\"\n        set dstintf \"{i}\"\n        set action deny\n"
                )),
            "{own}"
        );
    }
    assert!(r
        .assumptions
        .iter()
        .any(|a| a.text.contains("intra-interface") && !a.cites.is_empty()));
    accounted(&set, &r, 14);
    assert!(r
        .not_mapped
        .iter()
        .any(|n| n.subject == "VPN-HQ line 1" && n.code == "not_applied"));
    let erp = policy(text, "inside_access_in-2");
    assert_eq!(
        erp,
        "    edit 6\n        set name \"inside_access_in-2\"\n        set srcintf \"port2\"\n        set dstintf \"any\"\n        set action accept\n        set srcaddr \"SITE-USERS\"\n        set dstaddr \"HQ-DC\"\n        set schedule \"always\"\n        set service \"ERP-PORTS\"\n        set logtraffic disable\n"
    );
    let deny = policy(text, "inside_access_in-14");
    assert!(
        deny.contains("set action deny")
            && deny.contains("set srcaddr \"all\"")
            && deny.contains("set service \"ALL\"")
            && deny.contains("set logtraffic all"),
        "{deny}"
    );
    // The web server published on outside: a virtual IP, and the policy that
    // let the world reach it names it and leaves by the DMZ.
    assert!(text.contains("config firewall vip\n    edit \"DMZ-WEB-vip\"\n        set extip 198.51.100.12\n        set mappedip \"172.20.50.10\"\n        set extintf \"port1\"\n    next\nend\n"), "{text}");
    let web = policy(text, "outside_access_in-2");
    assert!(
        web.contains("set srcintf \"port1\"\n        set dstintf \"port3\"")
            && web.contains("set dstaddr \"DMZ-WEB-vip\"")
            && web.contains("set service \"tcp-443\""),
        "{web}"
    );
    // What did not translate: the exemption, the two PATs, the way out of
    // the static NAT, and the security levels.
    let codes: Vec<(&str, &str)> = r
        .not_mapped
        .iter()
        .map(|n| (n.subject.as_str(), n.code.as_str()))
        .collect();
    for want in [
        ("NAT section 1 rule 1", "twice_nat"),
        ("NAT section 2 rule 1", "nat"),
        ("NAT section 2 rule 2", "nat"),
        ("NAT section 2 rule 3", "nat"),
        ("FW-1's implicit behaviour", "security_levels"),
        ("FW-1's implicit behaviour", "same_security"),
    ] {
        assert!(codes.contains(&want), "{want:?} in {codes:?}");
    }
    assert!(
        r.not_mapped.iter().all(|n| !n.cites.is_empty()),
        "{:#?}",
        r.not_mapped
    );
    // Each not-translated item is named in the text's own header too.
    assert!(text.contains("#   VPN-HQ line 1 [not_applied]\n"), "{text}");
    // What the text takes as given, with the rules it concerns.
    let any_out = r
        .assumptions
        .iter()
        .find(|a| a.text.contains("`dstintf any`"))
        .unwrap();
    assert_eq!(any_out.cites.len(), 13);
    assert!(r.assumptions.iter().any(|a| a.text.contains("policy 0")));
    no_secret_in(text);
}

#[test]
fn the_fortigate_as_an_asa() {
    let set = fgt();
    let r = emit(&set, Target::Asa, &fgt_map());
    let text = &r.text;
    assert!(text.starts_with("! Translated by Corelens from FGT-1 (FortiOS) to Cisco ASA, for review.\n! Untested on a device. Corelens has not sent it anywhere.\n! Not translated (1; the report says why and where each was read):\n!   LAN-to-Internet (1) [attribute]\n"), "{text}");
    assert!(
        text.contains("object network LAN-USERS-NET\n subnet 10.40.10.0 255.255.255.0\n"),
        "{text}"
    );
    assert!(text.contains("object-group network BRANCH-LANS\n network-object object LAN-USERS-NET\n network-object object LAN-VOICE-NET\n network-object object LAN-MGMT-NET\n"), "{text}");
    // LAN-to-HQ is allowed in on each of its three interfaces, HQ-to-LAN on
    // the one it arrives by; each list ends in a deny and is bound inbound.
    for list in ["inside_access_in", "voice_access_in", "mgmt_access_in"] {
        assert!(text.contains(&format!("access-list {list} extended permit ip object-group BRANCH-LANS object HQ-NET log\naccess-list {list} extended deny ip any any\n")), "{list}\n{text}");
    }
    assert!(text.contains("access-list outside_access_in extended permit ip object HQ-NET object-group BRANCH-LANS log\naccess-list outside_access_in extended deny ip any any\naccess-group outside_access_in in interface outside\n"), "{text}");
    // The policy with security profiles is not translated, nor its NAT.
    accounted(&set, &r, 2);
    let utm = r
        .not_mapped
        .iter()
        .find(|n| n.subject == "LAN-to-Internet (1)")
        .unwrap();
    assert_eq!(utm.cites, vec![set.rules[0].cite.clone()]);
    assert!(!text.contains("nat ("), "{text}");
    // An ASA list cannot say where traffic leaves: said for each rule.
    let egress: Vec<&str> = r
        .assumptions
        .iter()
        .filter(|a| a.text.contains("cannot say that"))
        .map(|a| a.text.as_str())
        .collect();
    assert_eq!(egress.len(), 2, "{egress:?}");
    assert!(
        egress[0].starts_with("LAN-to-HQ (2) lets traffic leave only by outside"),
        "{}",
        egress[0]
    );
    no_secret_in(text);
}

#[test]
fn the_palo_alto_as_either() {
    let set = PolicySet::read(sim::device(&sim::collected("edge-paloalto"), "pa-edge-1"));
    let map = Map::new(&[
        ("trust", "inside"),
        ("untrust", "outside"),
        ("dmz", "dmz"),
        ("vpn", "vpn"),
    ]);
    let r = emit(&set, Target::Fortios, &map);
    accounted(&set, &r, 4);
    assert_eq!(
        r.not_mapped.iter().filter(|n| n.code == "app_id").count(),
        7
    );
    // The rule written by object names keeps them, each defined as the
    // configuration defines it.
    let mgmt = policy(&r.text, "it-to-dmz-mgmt");
    assert!(
        mgmt.contains("set srcintf \"inside\"\n        set dstintf \"dmz\"")
            && mgmt.contains("set srcaddr \"IT-NET\"")
            && mgmt.contains("set dstaddr \"DMZ-SERVERS\"")
            && mgmt.contains("set service \"SVC-DMZ-MGMT\""),
        "{mgmt}"
    );
    assert!(r.text.contains("    edit \"DMZ-SERVERS\"\n        set member \"WEB-SERVER\" \"MAIL-RELAY\"\n    next\n"), "{}", r.text);
    assert!(r.text.contains("    edit \"SVC-DMZ-MGMT\"\n        set member \"SVC-WEB-ADMIN\" \"SVC-SSH-ALT\"\n    next\n"), "{}", r.text);
    assert!(
        r.text
            .contains("    edit \"SVC-SSH-ALT\"\n        set tcp-portrange 2222\n    next\n"),
        "{}",
        r.text
    );
    assert!(
        r.text
            .contains("    edit \"SVC-WEB-ADMIN\"\n        set tcp-portrange 8443\n    next\n"),
        "{}",
        r.text
    );
    let hq = policy(&r.text, "trust-to-hq");
    assert!(
        hq.contains("set srcintf \"inside\"\n        set dstintf \"vpn\"")
            && hq.contains("set srcaddr \"n-10.60.0.0_16\""),
        "{hq}"
    );
    no_secret_in(&r.text);
    let r = emit(&set, Target::Asa, &map);
    assert!(r.text.contains("access-list inside_access_in extended permit ip 10.60.0.0 255.255.0.0 10.100.0.0 255.255.0.0\n"), "{}", r.text);
    assert!(r.text.contains("access-list inside_access_in extended permit object-group SVC-DMZ-MGMT object IT-NET object-group DMZ-SERVERS\n"), "{}", r.text);
    assert!(r.text.contains("object-group service SVC-DMZ-MGMT\n service-object object SVC-WEB-ADMIN\n service-object object SVC-SSH-ALT\n"), "{}", r.text);
    // deny-all is from any zone: in every list, once.
    assert_eq!(
        r.text
            .matches("access-list dmz_access_in extended deny ip any any\n")
            .count(),
        1,
        "{}",
        r.text
    );
    no_secret_in(&r.text);
}

#[test]
fn a_zone_the_map_does_not_name_is_listed_with_its_rules() {
    let set = asa();
    let r = emit(
        &set,
        Target::Fortios,
        &Map::new(&[("outside", "port1"), ("inside", "port2")]),
    );
    let zone: Vec<&str> = r
        .not_mapped
        .iter()
        .filter(|n| n.code == "zone")
        .map(|n| n.subject.as_str())
        .collect();
    assert_eq!(
        zone,
        vec![
            "NAT section 2 rule 1",
            "dmz_access_in line 2",
            "dmz_access_in line 4",
            "dmz_access_in line 5",
            "dmz_access_in line 6"
        ]
    );
    assert!(r
        .not_mapped
        .iter()
        .filter(|n| n.code == "zone")
        .all(|n| n.reason.contains("no FortiOS interface for dmz")));
    accounted(&set, &r, 10);
    assert!(!r.text.contains("port3") && !r.text.contains("config firewall vip"));
}

fn row(command: &str, cols: &[(&str, &str)], extra: serde_json::Value) -> Row {
    Row {
        command: command.into(),
        columns: cols
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        extra: extra.as_object().cloned().unwrap_or_default(),
        at: Some(1),
    }
}

/// A FortiGate publishing a web server through a virtual IP, and letting
/// its LAN out with NAT: the documentation addresses, written as its
/// REST reply's rows are.
fn fortigate_with_vip() -> DeviceIn {
    DeviceIn {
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
                        serde_json::json!({"logtraffic": "utm", "schedule": "always"}),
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
    }
}

#[test]
fn a_virtual_ip_and_a_policy_s_nat_as_an_asa() {
    let set = PolicySet::read(&fortigate_with_vip());
    assert_eq!(set.vendor, Vendor::Fortios);
    assert_eq!(
        set.rules[0].dst[0].resolved,
        vec![corelens_policy::model::Addr::Net {
            net: "10.0.0.5/32".into()
        }],
        "a VIP stands for its server"
    );
    let r = emit(
        &set,
        Target::Asa,
        &Map::new(&[("wan1", "outside"), ("lan", "inside")]),
    );
    assert!(r.not_mapped.is_empty(), "{:#?}", r.not_mapped);
    let want = "\
object service HTTPS
 service tcp destination eq 443
object network LAN
 subnet 10.0.0.0 255.255.255.0
object network WEB-VIP-real
 host 10.0.0.5
 nat (any,outside) static 203.0.113.5
access-list inside_access_in extended permit ip object LAN any
access-list inside_access_in extended deny ip any any
access-group inside_access_in in interface inside
access-list outside_access_in extended permit object HTTPS any host 10.0.0.5 log
access-list outside_access_in extended deny ip any any
access-group outside_access_in in interface outside
nat (inside,outside) after-auto source dynamic LAN interface
";
    assert!(r.text.ends_with(want), "{}", r.text);
    assert!(r
        .assumptions
        .iter()
        .any(|a| a.text.contains("only security events")
            && a.cites == vec![set.rules[1].cite.clone()]));
    assert!(r.assumptions.iter().any(|a| a.text.contains("after-auto")));
    no_secret_in(&r.text);
    // A pool, or a NAT that does not cover every destination, is listed.
    let mut d = fortigate_with_vip();
    d.tables.get_mut("fw_policy").unwrap()[1]
        .columns
        .insert("dst_addr".into(), "LAN".into());
    let r = emit(
        &PolicySet::read(&d),
        Target::Asa,
        &Map::new(&[("wan1", "outside"), ("lan", "inside")]),
    );
    assert!(
        r.not_mapped
            .iter()
            .any(|n| n.subject == "LAN-OUT (2)" && n.code == "nat"),
        "{:#?}",
        r.not_mapped
    );
    assert!(!r.text.contains("after-auto"));
}
