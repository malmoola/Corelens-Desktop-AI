//! The simulated firewalls' policy written for the two zone-based targets,
//! PAN-OS and Juniper SRX: the site-asa ASA, the branch FortiGate and the
//! Palo Alto as each. There is no SRX among the simulated networks, so the
//! SRX text is written from the other vendors' policies, in the syntax of
//! Juniper's documentation. Each rule is in the text or in the report,
//! never neither, and each text says at its top that it is untested on a
//! device and written from documentation.

mod sim;

use corelens_policy::{emit, Map, PolicySet, Report, Target};
use corelens_topology::{DeviceIn, Row};

fn asa() -> PolicySet {
    PolicySet::read(sim::device(&sim::collected("site-asa"), "fw-1"))
}

fn fgt() -> PolicySet {
    PolicySet::read(sim::device(&sim::collected("branch-fortigate"), "fgt-1"))
}

fn pan() -> PolicySet {
    PolicySet::read(sim::device(&sim::collected("edge-paloalto"), "pa-edge-1"))
}

fn asa_map() -> Map {
    Map::new(&[
        ("outside", "untrust"),
        ("inside", "trust"),
        ("dmz", "dmz"),
        ("management", "mgmt"),
    ])
}

fn fgt_map() -> Map {
    Map::new(&[
        ("VL10-USERS", "trust"),
        ("VL20-VOICE", "voice"),
        ("VL99-MGMT", "mgmt"),
        ("virtual-wan-link", "untrust"),
        ("HQ-VPN", "vpn"),
    ])
}

fn pan_map() -> Map {
    Map::new(&[
        ("trust", "trust"),
        ("untrust", "untrust"),
        ("dmz", "dmz"),
        ("vpn", "vpn"),
    ])
}

/// Every source rule is in the text, by its own name, or listed.
fn accounted(set: &PolicySet, r: &Report, written: &dyn Fn(&str) -> bool) {
    let listed: Vec<&str> = r.not_mapped.iter().map(|n| n.subject.as_str()).collect();
    for rule in &set.rules {
        let name = rule
            .name
            .clone()
            .unwrap_or_else(|| rule.label().replace(" line ", "-"));
        let here = written(&name);
        let gone = listed.contains(&rule.label().as_str());
        assert!(
            here != gone,
            "{}: in the text {here}, listed {gone}\n{}",
            rule.label(),
            r.text
        );
    }
}

/// The text without its opening comments, which name what is left out.
fn body(text: &str) -> String {
    text.lines()
        .filter(|l| !l.starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n")
}

fn no_secret_in(text: &str) {
    assert_eq!(corelens_collect::scrub::scrub(text), text);
    assert!(corelens_collect::scrub::looks_clean(text));
}

/// The lines every zone-based text opens with.
fn opens(text: &str, from: &str, vendor: &str, target: &str, docs: &str) {
    let want = format!("# Translated by Corelens from {from} ({vendor}) to {target}, for review.\n# Untested on a device. Corelens has not sent it anywhere.\n# Written from {docs} documentation of the configuration-mode set syntax; not checked against a device.\n");
    assert!(text.starts_with(&want), "{text}");
}

#[test]
fn the_asa_as_panos() {
    let set = asa();
    let r = emit(&set, Target::Panos, &asa_map());
    let text = &r.text;
    opens(text, "FW-1", "Cisco ASA", "PAN-OS", "Palo Alto Networks'");
    // Objects under their names, groups after what they hold.
    assert!(
        text.contains("set address SITE-USERS-10 ip-netmask 10.50.10.0/24\n"),
        "{text}"
    );
    assert!(
        text.contains("set service ERP-CLIENT protocol tcp port 8443\n"),
        "{text}"
    );
    assert!(
        text.contains("set address-group SITE-USERS static [ SITE-USERS-10 SITE-USERS-20 ]\n"),
        "{text}"
    );
    assert!(
        text.contains("set service-group ERP-PORTS members [ ERP-WEB ERP-CLIENT ]\n"),
        "{text}"
    );
    assert!(
        text.find("set address SITE-USERS-10").unwrap()
            < text.find("set address-group SITE-USERS ").unwrap()
    );
    // An inbound list's line: from its interface's zone, to any zone.
    assert!(text.contains("set rulebase security rules inside_access_in-2 from trust to any source SITE-USERS destination HQ-DC application any service ERP-PORTS action allow\n"), "{text}");
    assert!(text.contains("set rulebase security rules inside_access_in-14 from trust to any source any destination any application any service any action deny\n"), "{text}");
    // Within one zone PAN-OS allows what no rule matches; the ASA does not.
    assert!(text.ends_with("set rulebase security rules deny-remaining from any to any source any destination any application any service any action deny\n"), "{text}");
    assert!(r
        .assumptions
        .iter()
        .any(|a| a.text.contains("intrazone-default") && !a.cites.is_empty()));
    accounted(&set, &r, &|n| {
        text.contains(&format!("security rules {n} "))
    });
    // No NAT is written for PAN-OS, and each NAT rule says why, with its rows.
    assert!(!text.contains("rulebase nat"), "{text}");
    let codes: Vec<(&str, &str)> = r
        .not_mapped
        .iter()
        .map(|n| (n.subject.as_str(), n.code.as_str()))
        .collect();
    for want in [
        ("VPN-HQ line 1", "not_applied"),
        ("NAT section 1 rule 1", "twice_nat"),
        ("NAT section 2 rule 1", "nat"),
        ("NAT section 2 rule 2", "nat"),
        ("FW-1's implicit behaviour", "security_levels"),
    ] {
        assert!(codes.contains(&want), "{want:?} in {codes:?}");
    }
    let web = r
        .not_mapped
        .iter()
        .find(|n| n.subject == "NAT section 2 rule 1")
        .unwrap();
    assert!(
        web.reason.contains("before NAT and the zone after it"),
        "{}",
        web.reason
    );
    assert!(
        r.not_mapped.iter().all(|n| !n.cites.is_empty()),
        "{:#?}",
        r.not_mapped
    );
    assert!(text.contains("#   NAT section 2 rule 1 [nat]\n"), "{text}");
    no_secret_in(text);
}

#[test]
fn the_asa_as_srx() {
    let set = asa();
    let r = emit(&set, Target::Srx, &asa_map());
    let text = &r.text;
    opens(text, "FW-1", "Cisco ASA", "Juniper SRX", "Juniper's");
    for z in ["untrust", "trust", "dmz"] {
        assert!(
            text.contains(&format!("set security zones security-zone {z}\n")),
            "{z}\n{text}"
        );
    }
    assert!(
        text.contains("set security address-book global address SITE-USERS-10 10.50.10.0/24\n"),
        "{text}"
    );
    assert!(text.contains("set security address-book global address-set SITE-USERS address SITE-USERS-10\nset security address-book global address-set SITE-USERS address SITE-USERS-20\n"), "{text}");
    assert!(
        text.contains(
            "set applications application ERP-CLIENT protocol tcp destination-port 8443\n"
        ),
        "{text}"
    );
    assert!(
        text.contains("set applications application-set ERP-PORTS application ERP-WEB\n"),
        "{text}"
    );
    // An inbound list's line is written for each zone traffic could leave by.
    let at = "security policies from-zone trust to-zone dmz policy inside_access_in-2";
    assert!(text.contains(&format!("set {at} match source-address SITE-USERS\nset {at} match destination-address HQ-DC\nset {at} match application ERP-PORTS\nset {at} then permit\n")), "{text}");
    for to in ["untrust", "mgmt"] {
        assert!(
            text.contains(&format!(
                "from-zone trust to-zone {to} policy inside_access_in-2-"
            )),
            "{to}\n{text}"
        );
    }
    // Not back out of the interface it came in by, which the ASA denies.
    assert!(!text.contains("from-zone trust to-zone trust "), "{text}");
    let deny = "security policies from-zone trust to-zone untrust policy inside_access_in-14-3";
    assert!(
        text.contains(&format!(
            "set {deny} then deny\nset {deny} then log session-close\n"
        )),
        "{text}"
    );
    assert!(
        text.contains("set security policies default-policy deny-all\n"),
        "{text}"
    );
    // The web server's static NAT, two-way on an SRX as on the ASA.
    assert!(text.contains("set security nat static rule-set static-from-untrust from zone untrust\nset security nat static rule-set static-from-untrust rule DMZ-WEB match destination-address 198.51.100.12/32\nset security nat static rule-set static-from-untrust rule DMZ-WEB then static-nat prefix 172.20.50.10/32\n"), "{text}");
    assert!(
        !r.not_mapped
            .iter()
            .any(|n| n.subject == "NAT section 2 rule 1"),
        "{:#?}",
        r.not_mapped
    );
    assert!(r
        .assumptions
        .iter()
        .any(|a| a.text.contains("two-way") && a.cites.len() == 2));
    let spread = r
        .assumptions
        .iter()
        .find(|a| a.text.contains("once for each pair"))
        .unwrap();
    assert_eq!(spread.cites.len(), 14);
    accounted(&set, &r, &|n| text.contains(&format!(" policy {n} ")));
    let codes: Vec<(&str, &str)> = r
        .not_mapped
        .iter()
        .map(|n| (n.subject.as_str(), n.code.as_str()))
        .collect();
    for want in [
        ("VPN-HQ line 1", "not_applied"),
        ("NAT section 1 rule 1", "twice_nat"),
        ("NAT section 2 rule 2", "nat"),
        ("FW-1's implicit behaviour", "same_security"),
    ] {
        assert!(codes.contains(&want), "{want:?} in {codes:?}");
    }
    no_secret_in(text);
}

#[test]
fn the_fortigate_as_panos_and_srx() {
    let set = fgt();
    let r = emit(&set, Target::Panos, &fgt_map());
    assert!(r.text.contains("set rulebase security rules LAN-to-HQ from [ trust voice mgmt ] to vpn source BRANCH-LANS destination HQ-NET application any service any action allow\n"), "{}", r.text);
    accounted(&set, &r, &|n| {
        r.text.contains(&format!("security rules {n} "))
    });
    // The policy with security profiles is not translated, and its NAT, to an interface the map does not give, is said too.
    let codes: Vec<&str> = r
        .not_mapped
        .iter()
        .filter(|n| n.subject == "LAN-to-Internet (1)")
        .map(|n| n.code.as_str())
        .collect();
    assert_eq!(codes, vec!["attribute", "nat"]);
    no_secret_in(&r.text);

    let r = emit(&set, Target::Srx, &fgt_map());
    for (f, name) in [
        ("trust", "LAN-to-HQ"),
        ("voice", "LAN-to-HQ-2"),
        ("mgmt", "LAN-to-HQ-3"),
    ] {
        let at = format!("security policies from-zone {f} to-zone vpn policy {name}");
        assert!(r.text.contains(&format!("set {at} match source-address BRANCH-LANS\nset {at} match destination-address HQ-NET\nset {at} match application any\nset {at} then permit\nset {at} then log session-close\n")), "{}", r.text);
    }
    accounted(&set, &r, &|n| r.text.contains(&format!(" policy {n} ")));
    assert_eq!(
        r.not_mapped
            .iter()
            .map(|n| (n.subject.as_str(), n.code.as_str()))
            .collect::<Vec<_>>(),
        vec![("LAN-to-Internet (1)", "attribute")]
    );
    no_secret_in(&r.text);
}

#[test]
fn the_palo_alto_as_srx_lists_its_app_id_rules_and_its_intrazone_default() {
    let set = pan();
    let r = emit(&set, Target::Srx, &pan_map());
    let app: Vec<&str> = r
        .not_mapped
        .iter()
        .filter(|n| n.code == "app_id")
        .map(|n| n.subject.as_str())
        .collect();
    assert_eq!(app.len(), 7, "{app:?}");
    assert!(r.not_mapped.iter().filter(|n| n.code == "app_id").all(|n| n
        .reason
        .contains("an SRX policy matches Junos applications by protocol and port")
        && n.cites.len() == 1));
    assert!(r
        .not_mapped
        .iter()
        .any(|n| n.code == "pan_intrazone_allow" && !n.cites.is_empty()));
    let at = "security policies from-zone trust to-zone dmz policy it-to-dmz-mgmt";
    assert!(r.text.contains(&format!("set {at} match source-address IT-NET\nset {at} match destination-address DMZ-SERVERS\nset {at} match application SVC-DMZ-MGMT\nset {at} then permit\n")), "{}", r.text);
    assert!(
        r.text.contains(
            "set applications application SVC-SSH-ALT protocol tcp destination-port 2222\n"
        ),
        "{}",
        r.text
    );
    accounted(&set, &r, &|n| r.text.contains(&format!(" policy {n} ")));
    no_secret_in(&r.text);

    // PAN-OS to PAN-OS keeps the default within a zone, and adds no rule for it.
    let r = emit(&set, Target::Panos, &pan_map());
    assert!(
        !r.text.contains("deny-remaining")
            && !r.not_mapped.iter().any(|n| n.code == "pan_intrazone_allow"),
        "{}",
        r.text
    );
    assert!(r
        .not_mapped
        .iter()
        .filter(|n| n.code == "app_id")
        .all(|n| n.reason.contains("ports resolved")));
    accounted(&set, &r, &|n| {
        r.text.contains(&format!("security rules {n} "))
    });
}

#[test]
fn a_zone_the_map_does_not_name_is_listed_with_its_rules() {
    let set = asa();
    for target in [Target::Panos, Target::Srx] {
        let r = emit(
            &set,
            target,
            &Map::new(&[("outside", "untrust"), ("inside", "trust")]),
        );
        let zone: Vec<&str> = r
            .not_mapped
            .iter()
            .filter(|n| n.code == "zone")
            .map(|n| n.subject.as_str())
            .collect();
        assert!(
            zone.contains(&"dmz_access_in line 2") && zone.contains(&"dmz_access_in line 6"),
            "{target:?}: {zone:?}"
        );
        assert!(
            r.not_mapped.iter().filter(|n| n.code == "zone").all(|n| n
                .reason
                .contains(&format!("no {} zone for dmz", target.label()))),
            "{target:?}: {:#?}",
            r.not_mapped
        );
        assert!(!body(&r.text).contains("dmz_access_in"), "{}", r.text);
    }
}

/// With no zone in the map, nothing can be written for either target, and
/// every rule is listed rather than left out.
#[test]
fn an_empty_map_lists_every_rule() {
    for set in [asa(), pan()] {
        for target in [Target::Panos, Target::Srx] {
            let r = emit(&set, target, &Map::default());
            accounted(&set, &r, &|n| {
                r.text.contains(&format!(" policy {n} "))
                    || r.text.contains(&format!("security rules {n} "))
            });
            assert!(
                r.not_mapped.iter().all(|n| !n.cites.is_empty()),
                "{target:?}: {:#?}",
                r.not_mapped
            );
        }
    }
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

/// A FortiGate publishing a web server through a virtual IP, letting its
/// LAN out with NAT, passing ICMP to a host, and a policy to IPv6 addresses: documentation addresses,
/// written as its REST reply's rows are.
fn fortigate() -> DeviceIn {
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
                        serde_json::json!({"logtraffic": "disable", "schedule": "always"}),
                    ),
                    row(
                        "show_firewall_policy",
                        &[
                            ("seq", "4"),
                            ("name", "V6-OUT"),
                            ("src_zones", "lan"),
                            ("dst_zones", "wan1"),
                            ("src_addr", "LAN"),
                            ("dst_addr", "2001:db8::/32"),
                            ("services", "ALL"),
                            ("action", "accept"),
                            ("enabled", "enable"),
                            ("nat", "disable"),
                        ],
                        serde_json::json!({"logtraffic": "disable", "schedule": "always"}),
                    ),
                    row(
                        "show_firewall_policy",
                        &[
                            ("seq", "3"),
                            ("name", "PING-GW"),
                            ("src_zones", "lan"),
                            ("dst_zones", "wan1"),
                            ("src_addr", "LAN"),
                            ("dst_addr", "GW"),
                            ("services", "PING"),
                            ("action", "accept"),
                            ("enabled", "disable"),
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
                        &[("name", "GW"), ("network", "203.0.113.1 255.255.255.255")],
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

/// On an SRX a policy after destination NAT sees the real address, so a
/// FortiOS virtual IP and the policy naming it are listed, not narrowed or
/// widened; the LAN's NAT becomes a source NAT rule set; FortiOS's `all`
/// stays IPv4 only; a disabled policy is written deactivated.
#[test]
fn a_fortigate_s_virtual_ip_nat_and_ping_as_srx() {
    let set = PolicySet::read(&fortigate());
    let map = Map::new(&[("wan1", "untrust"), ("lan", "trust")]);
    let r = emit(&set, Target::Srx, &map);
    let codes: Vec<(&str, &str)> = r
        .not_mapped
        .iter()
        .map(|n| (n.subject.as_str(), n.code.as_str()))
        .collect();
    assert!(
        codes.contains(&("WEB-IN (1)", "vip_bound")) && codes.contains(&("NAT WEB-VIP", "nat")),
        "{codes:?}"
    );
    assert!(
        !body(&r.text).contains("203.0.113.5") && !body(&r.text).contains("WEB-IN"),
        "{}",
        r.text
    );
    let at = "security policies from-zone trust to-zone untrust policy LAN-OUT";
    assert!(r.text.contains(&format!("set {at} match source-address LAN\nset {at} match destination-address any-ipv4\nset {at} match application any\nset {at} then permit\n")), "{}", r.text);
    let nat = "security nat source rule-set LAN-OUT-nat";
    assert!(
        r.text.contains(&format!("set {nat} from zone trust\nset {nat} to zone untrust\nset {nat} rule LAN-OUT-nat match source-address 10.0.0.0/24\nset {nat} rule LAN-OUT-nat match destination-address 0.0.0.0/0\nset {nat} rule LAN-OUT-nat then source-nat interface\n")),
        "{}",
        r.text
    );
    assert!(r
        .assumptions
        .iter()
        .any(|a| a.text.contains("any-ipv4") && a.cites == vec![set.rules[1].cite.clone()]));
    let ping = "security policies from-zone trust to-zone untrust policy PING-GW";
    assert!(
        r.text
            .contains(&format!("set {ping} match application PING\n"))
            && r.text.contains(&format!("deactivate {ping}\n")),
        "{}",
        r.text
    );
    assert!(
        r.text
            .contains("set applications application PING protocol icmp\n"),
        "{}",
        r.text
    );
    // IPv6 is not written by these translations, and the policy says so.
    for target in [Target::Srx, Target::Panos] {
        let r = emit(&set, target, &map);
        let v6 = r
            .not_mapped
            .iter()
            .find(|n| n.subject == "V6-OUT (4)")
            .unwrap_or_else(|| panic!("{target:?}: {:#?}", r.not_mapped));
        assert_eq!((v6.code.as_str(), v6.cites.len()), ("address", 1));
        assert!(
            v6.reason.contains("IPv6") && !body(&r.text).contains("V6-OUT"),
            "{target:?}: {}",
            v6.reason
        );
    }
    no_secret_in(&r.text);

    // On PAN-OS: ICMP is matched by application, so the ping policy is
    // listed; the NAT to an interface is listed with its rule.
    let r = emit(&set, Target::Panos, &map);
    let codes: Vec<(&str, &str)> = r
        .not_mapped
        .iter()
        .map(|n| (n.subject.as_str(), n.code.as_str()))
        .collect();
    for want in [
        ("WEB-IN (1)", "vip_bound"),
        ("LAN-OUT (2)", "nat"),
        ("PING-GW (3)", "service"),
        ("NAT WEB-VIP", "nat"),
    ] {
        assert!(codes.contains(&want), "{want:?} in {codes:?}");
    }
    assert!(r.text.ends_with("set rulebase security rules deny-remaining from any to any source any destination any application any service any action deny\n"), "{}", r.text);
    assert!(
        !body(&r.text).contains("LAN-OUT") && !body(&r.text).contains("PING-GW"),
        "{}",
        r.text
    );
}

/// An ASA's `any4`, `0.0.0.0/0` or an object holding it matches IPv4 only;
/// PAN-OS's and the SRX's `any` match IPv6 as well, so it is written as an
/// IPv4-only address, while a bare `any` stays `any`.
#[test]
fn an_ipv4_only_any_stays_ipv4_only() {
    let mut set = asa();
    let rule = set
        .rules
        .iter_mut()
        .find(|r| r.label() == "outside_access_in line 2")
        .unwrap();
    assert_eq!(rule.src[0].written, "any");
    rule.src[0].written = "any4".into();
    let cite = rule.cite.clone();
    let r = emit(&set, Target::Panos, &asa_map());
    assert!(
        r.text
            .contains("set address any-ipv4 ip-netmask 0.0.0.0/0\n"),
        "{}",
        r.text
    );
    assert!(r.text.contains("set rulebase security rules outside_access_in-2 from untrust to any source any-ipv4 destination "), "{}", r.text);
    assert!(r.text.contains("set rulebase security rules inside_access_in-14 from trust to any source any destination any "), "{}", r.text);
    assert!(
        r.assumptions.iter().any(|a| a.text.contains("`any4`")
            && a.text.contains("any-ipv4")
            && a.cites == vec![cite.clone()]),
        "{:#?}",
        r.assumptions
    );
    let r = emit(&set, Target::Srx, &asa_map());
    let at = "security policies from-zone untrust to-zone dmz policy outside_access_in-2";
    assert!(
        r.text
            .contains(&format!("set {at} match source-address any-ipv4\n")),
        "{}",
        r.text
    );
    assert!(
        r.text
            .contains("policy inside_access_in-14 match source-address any\n"),
        "{}",
        r.text
    );
    assert!(
        r.assumptions
            .iter()
            .any(|a| a.text.contains("any-ipv4") && a.cites.contains(&cite)),
        "{:#?}",
        r.assumptions
    );
}

/// Two source zones the map puts in one target zone: the rules of both are
/// listed, since in one zone each would match the other's traffic and one
/// zone's last deny would come before the other's rules; the rest is
/// written.
#[test]
fn two_zones_in_one_are_listed_with_their_rules() {
    let set = asa();
    let map = Map::new(&[
        ("outside", "untrust"),
        ("inside", "trust"),
        ("dmz", "trust"),
        ("management", "mgmt"),
    ]);
    for target in [Target::Panos, Target::Srx] {
        let r = emit(&set, target, &map);
        let merged: Vec<&str> = r
            .not_mapped
            .iter()
            .filter(|n| n.code == "zone" && n.reason.contains("in one"))
            .map(|n| n.subject.as_str())
            .collect();
        for want in [
            "inside_access_in line 2",
            "inside_access_in line 14",
            "dmz_access_in line 4",
            "dmz_access_in line 6",
        ] {
            assert!(merged.contains(&want), "{target:?}: {want} in {merged:?}");
        }
        assert!(
            !body(&r.text).contains("inside_access_in") && !body(&r.text).contains("dmz_access_in"),
            "{target:?}: {}",
            r.text
        );
        assert!(
            body(&r.text).contains("outside_access_in"),
            "{target:?}: {}",
            r.text
        );
        accounted(&set, &r, &|n| {
            r.text.contains(&format!(" policy {n} "))
                || r.text.contains(&format!("security rules {n} "))
        });
    }
}

/// An ASA denies traffic that enters and leaves by one interface: PAN-OS
/// opens with a deny within each zone, the SRX writes no policy from a zone
/// to itself, and each says why.
#[test]
fn an_asa_interface_s_own_traffic_stays_denied() {
    let set = asa();
    let r = emit(&set, Target::Panos, &asa_map());
    let body = body(&r.text);
    let first = body
        .lines()
        .find(|l| l.starts_with("set rulebase security rules "))
        .unwrap();
    assert!(
        first.starts_with("set rulebase security rules same-interface-"),
        "{}",
        r.text
    );
    for z in ["untrust", "trust", "dmz", "mgmt"] {
        let deny = format!("set rulebase security rules same-interface-{z} from {z} to {z} source any destination any application any service any action deny\n");
        assert!(
            r.text.contains(&deny) && r.text.find(&deny) < r.text.find("rules inside_access_in-2 "),
            "{z}\n{}",
            r.text
        );
    }
    assert!(
        r.assumptions
            .iter()
            .any(|a| a.text.contains("intra-interface") && !a.cites.is_empty()),
        "{:#?}",
        r.assumptions
    );

    let r = emit(&set, Target::Srx, &asa_map());
    for z in ["untrust", "trust", "dmz", "mgmt"] {
        assert!(
            !r.text.contains(&format!("from-zone {z} to-zone {z} ")),
            "{z}\n{}",
            r.text
        );
    }
    assert!(
        r.assumptions
            .iter()
            .any(|a| a.text.contains("intra-interface") && a.cites.len() == 14),
        "{:#?}",
        r.assumptions
    );
    assert!(
        r.assumptions
            .iter()
            .any(|a| a.text.contains("except from a zone to itself")),
        "{:#?}",
        r.assumptions
    );
}
