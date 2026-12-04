//! The simulated firewalls' policy read into the model: the ASA of
//! site-asa, the first FortiGate of branch-fortigate (over SSH, with no API
//! login) and the Palo Alto of edge-paloalto, each collected from its
//! replies as a run stores it, with the command and log line behind each
//! row.

mod sim;

use corelens_policy::model::{Addr, Concept, Svc};
use corelens_policy::{not_mapped, PolicySet, Target, Vendor};
use sim::{collected, device};

#[test]
fn every_policy_row_is_one_rule_in_order() {
    for (net, dev, vendor, rules) in [("site-asa", "fw-1", Vendor::Asa, 15), ("branch-fortigate", "fgt-1", Vendor::Fortios, 3), ("edge-paloalto", "pa-edge-1", Vendor::Panos, 10)] {
        let devices = collected(net);
        let d = device(&devices, dev);
        let set = PolicySet::read(d);
        assert_eq!(set.vendor, vendor, "{dev}");
        assert_eq!(d.rows("fw_policy").len(), rules, "{dev}: the rows");
        assert_eq!(set.rules.len() + set.skipped.len(), rules, "{dev}");
        assert!(set.skipped.is_empty(), "{dev}: {:?}", set.skipped);
        // Each rule cites its own row, with the command as sent, its log line and its time.
        for (r, row) in set.rules.iter().zip(d.rows("fw_policy")) {
            assert_eq!(r.cite, corelens_policy::Cite::of(&d.device_id, "fw_policy", row), "{dev} {}", r.label());
            assert!(r.cite.command.is_some() && r.cite.seq.is_some() && r.cite.at.is_some(), "{dev} {}: {:?}", r.label(), r.cite);
        }
    }
    // Every firewall of the three networks, and nothing else.
    for (net, firewalls) in [("site-asa", vec!["fw-1"]), ("branch-fortigate", vec!["fgt-1", "fgt-2"]), ("edge-paloalto", vec!["pa-edge-1"])] {
        let sets = corelens_policy::read_run(&collected(net));
        let got: Vec<&str> = sets.iter().filter(|s| s.vendor != Vendor::Other).map(|s| s.device.as_str()).collect();
        assert_eq!(got, firewalls, "{net}");
    }
}

#[test]
fn the_asa_s_rules_are_where_access_group_binds_them_and_its_objects_resolve() {
    let devices = collected("site-asa");
    let set = PolicySet::read(device(&devices, "fw-1"));
    assert_eq!(set.name, "FW-1");
    let erp = set.rules.iter().find(|r| r.list.as_deref() == Some("inside_access_in") && r.id == "2").unwrap();
    assert_eq!(erp.label(), "inside_access_in line 2");
    assert_eq!(erp.cite.command.as_deref(), Some("show running-config access-list"));
    assert_eq!(erp.from.zones, vec!["inside".to_string()]);
    assert_eq!(erp.from.interfaces, vec!["GigabitEthernet1/2".to_string()]);
    assert!(erp.to.any(), "an inbound list does not say where traffic leaves");
    assert_eq!((erp.src[0].written.as_str(), erp.src[0].named), ("SITE-USERS", true));
    assert_eq!(erp.src[0].resolved, vec![Addr::Net { net: "10.50.10.0/24".into() }, Addr::Net { net: "10.50.20.0/24".into() }]);
    assert_eq!(erp.dst[0].resolved, vec![Addr::Net { net: "10.100.0.0/16".into() }]);
    assert_eq!(erp.services[0].written, "ERP-PORTS");
    assert_eq!(erp.services[0].resolved, vec![Svc::Proto { proto: 6, ports: Some((443, 443)) }, Svc::Proto { proto: 6, ports: Some((8443, 8443)) }]);
    assert_eq!(erp.log.as_deref(), Some("none"));
    let deny = set.rules.iter().find(|r| r.list.as_deref() == Some("inside_access_in") && r.id == "14").unwrap();
    assert_eq!((deny.action.clone(), deny.log.as_deref()), (corelens_policy::model::Action::Deny, Some("log")));
    // The site-to-site list is in no access-group.
    let vpn = set.rules.iter().find(|r| r.list.as_deref() == Some("VPN-HQ")).unwrap();
    assert_eq!(vpn.concepts, vec![Concept::NotApplied { list: "VPN-HQ".into() }]);
    assert!(set.unresolved().is_empty(), "{:?}", set.unresolved());
    // The objects as defined, each with its rows.
    let users = set.object(corelens_policy::model::ObjectKind::Address, "SITE-USERS").unwrap();
    assert_eq!((users.members.clone(), users.cites.len()), (vec!["SITE-USERS-10".to_string(), "SITE-USERS-20".to_string()], 2));
    // `show nat` and `show nat detail` show one rule each, read once and cited twice.
    assert_eq!(set.nat.len(), 4, "{:#?}", set.nat);
    assert!(set.nat.iter().all(|n| n.cites.len() == 2));
    let twice = &set.nat[0];
    assert_eq!((twice.kind.clone(), twice.concepts.clone()), (corelens_policy::model::NatKind::Twice, vec![Concept::TwiceNat { identity: true }]));
    let web = &set.nat[1];
    assert_eq!((web.kind.clone(), web.real_if.as_deref(), web.mapped_if.as_deref()), (corelens_policy::model::NatKind::Static, Some("dmz"), Some("outside")));
    assert_eq!(web.orig_src.as_ref().unwrap().resolved, vec![Addr::Net { net: "172.20.50.10/32".into() }]);
    assert_eq!(set.nat[2].kind, corelens_policy::model::NatKind::Interface);
    // Its levels, and the two interfaces at level 0.
    let levels = set.implicit.iter().find_map(|i| match &i.concept {
        Concept::SecurityLevels { levels, unfiltered } => Some((levels.clone(), unfiltered.clone())),
        _ => None,
    });
    assert_eq!(levels, Some((vec![("outside".into(), 0), ("inside".into(), 100), ("dmz".into(), 50), ("management".into(), 0)], vec!["management".to_string()])));
    assert!(set.implicit.iter().any(|i| i.concept == Concept::SameSecurity { level: 0, interfaces: vec!["outside".into(), "management".into()] }));
}

#[test]
fn the_fortigate_s_policies_name_interfaces_and_groups_and_carry_their_nat() {
    let devices = collected("branch-fortigate");
    let set = PolicySet::read(device(&devices, "fgt-1"));
    let ids: Vec<(&str, Option<&str>)> = set.rules.iter().map(|r| (r.id.as_str(), r.name.as_deref())).collect();
    assert_eq!(ids, vec![("1", Some("LAN-to-Internet")), ("2", Some("LAN-to-HQ")), ("3", Some("HQ-to-LAN"))]);
    let out = &set.rules[0];
    assert_eq!(out.from.zones, vec!["VL10-USERS".to_string(), "VL20-VOICE".to_string()]);
    assert_eq!(out.to.zones, vec!["virtual-wan-link".to_string()]);
    assert_eq!(out.nat, corelens_policy::model::RuleNat::Interface);
    assert_eq!(out.dst[0].resolved, vec![Addr::Any]);
    assert_eq!(out.services[0].resolved, vec![Svc::Any]);
    assert_eq!(out.log.as_deref(), Some("all"));
    // Its security profiles have no place in the model and are kept as written.
    let attrs: Vec<&str> = out.attributes.iter().map(|a| a.key.as_str()).collect();
    assert_eq!(attrs, vec!["av_profile", "ssl_ssh_profile", "utm_status", "webfilter_profile"]);
    assert!(set.rules[1].attributes.is_empty(), "{:?}", set.rules[1].attributes);
    assert_eq!(set.rules[1].src[0].resolved.len(), 3);
    assert!(set.implicit.iter().any(|i| i.concept == Concept::FortiPolicyZero));
    assert!(set.unresolved().is_empty());
}

#[test]
fn a_palo_alto_rule_keeps_its_applications_and_zones() {
    let devices = collected("edge-paloalto");
    let set = PolicySet::read(device(&devices, "pa-edge-1"));
    let web = &set.rules[0];
    assert_eq!((web.id.as_str(), web.name.as_deref()), ("1", Some("trust-to-internet-web")));
    assert_eq!(web.applications, vec!["ssl".to_string(), "web-browsing".to_string()]);
    assert_eq!(web.concepts, vec![Concept::AppId { applications: vec!["ssl".into(), "web-browsing".into()] }]);
    assert_eq!((web.from.zones.clone(), web.to.zones.clone()), (vec!["trust".to_string()], vec!["untrust".to_string()]));
    let deny_all = &set.rules[9];
    assert!(deny_all.from.any() && deny_all.to.any() && deny_all.applications.is_empty());
    assert!(set.implicit.iter().any(|i| i.concept == Concept::PanIntrazoneAllow));
    assert!(set.implicit.iter().any(|i| i.concept == Concept::PanInterzoneDeny));
}

/// A run that did not read the ASA's network groups: every rule that names
/// one is listed with the name, never matched as if it were anything.
#[test]
fn objects_the_run_did_not_read_are_listed_as_unresolved() {
    let mut devices = collected("site-asa");
    let fw = devices.iter_mut().find(|d| d.device_id == "fw-1").unwrap();
    fw.tables.get_mut("fw_object").unwrap().retain(|r| r.command != "show_running_config_object_group_network");
    let set = PolicySet::read(fw);
    let unresolved = set.unresolved();
    let names: Vec<&str> = unresolved.iter().map(|u| u.name.as_str()).collect();
    assert_eq!(names, vec!["SITE-USERS", "SITE-NETWORKS", "HQ-RADIUS"]);
    assert_eq!(unresolved[0].rules, vec!["inside_access_in line 2", "inside_access_in line 4", "inside_access_in line 6", "inside_access_in line 12", "inside_access_in line 13"]);
    assert!(unresolved[0].cites.iter().all(|c| c.table == "fw_policy" && c.command.as_deref() == Some("show running-config access-list")));
    // And the translation lists each of those rules as not translated.
    let gaps = not_mapped(&set, Target::Fortios);
    assert!(gaps.iter().any(|g| g.code == "unresolved" && g.subject == "inside_access_in line 2" && g.reason.contains("\"SITE-USERS\"")), "{gaps:#?}");
}

#[test]
fn what_has_no_form_on_the_other_vendor_is_listed_with_its_rows() {
    // A PAN-OS App-ID rule, to either target.
    let devices = collected("edge-paloalto");
    let pa = PolicySet::read(device(&devices, "pa-edge-1"));
    for target in [Target::Asa, Target::Fortios] {
        let gaps = not_mapped(&pa, target);
        let app = gaps.iter().find(|g| g.code == "app_id" && g.subject == "trust-to-internet-web (1)").unwrap_or_else(|| panic!("{gaps:#?}"));
        assert!(app.reason.contains("ssl, web-browsing"), "{}", app.reason);
        assert_eq!(app.cites, vec![pa.rules[0].cite.clone()]);
        assert_eq!(app.cites[0].command.as_deref(), Some("show running security-policy"));
        // Seven of its ten rules name applications; the other three do not.
        assert_eq!(gaps.iter().filter(|g| g.code == "app_id").count(), 7);
        assert!(gaps.iter().any(|g| g.code == "pan_intrazone_allow"));
        assert!(gaps.iter().filter(|g| g.code == "nat").count() == 4, "{gaps:#?}");
    }

    // The ASA's security-level permit, to FortiOS, cited by its nameif rows.
    let devices = collected("site-asa");
    let asa = PolicySet::read(device(&devices, "fw-1"));
    let gaps = not_mapped(&asa, Target::Fortios);
    let levels = gaps.iter().find(|g| g.code == "security_levels").unwrap_or_else(|| panic!("{gaps:#?}"));
    assert!(levels.reason.contains("management (level 0) has no list inbound"), "{}", levels.reason);
    assert!(levels.cites.iter().any(|c| c.command.as_deref() == Some("show nameif")));
    assert!(gaps.iter().any(|g| g.code == "same_security"));
    assert!(gaps.iter().any(|g| g.code == "not_applied" && g.subject == "VPN-HQ line 1"));
    assert!(gaps.iter().any(|g| g.code == "twice_nat" && g.reason.contains("source and destination together") && g.cites.len() == 2), "{gaps:#?}");
    // The web server's publication becomes a virtual IP; only its way out is listed.
    assert!(gaps.iter().any(|g| g.code == "nat" && g.reason.contains("Not translated in part") && g.reason.contains("172.20.50.10")), "{gaps:#?}");
    // Nothing of the bound lists' rules is lost: only the unbound list is listed.
    assert_eq!(gaps.iter().filter(|g| g.subject.contains(" line ")).count(), 1, "{gaps:#?}");

    // FortiOS to ASA: the policy with security profiles is listed whole.
    let devices = collected("branch-fortigate");
    let fgt = PolicySet::read(device(&devices, "fgt-1"));
    let gaps = not_mapped(&fgt, Target::Asa);
    let utm = gaps.iter().find(|g| g.code == "attribute").unwrap();
    assert_eq!(utm.subject, "LAN-to-Internet (1)");
    assert!(utm.reason.contains("av-profile default") && utm.reason.contains("utm-status enable"), "{}", utm.reason);
    assert_eq!(gaps.len(), 1, "{gaps:#?}");
}

/// An address and a service of one name are two objects: PAN-OS keeps
/// them in two namespaces, and the policy keeps both, each with its own
/// kind and members.
#[test]
fn an_address_and_a_service_of_one_name_are_two_objects() {
    use corelens_policy::model::ObjectKind;
    use corelens_topology::Row;
    let mut devices = collected("edge-paloalto");
    let pa = devices.iter_mut().find(|d| d.device_id == "pa-edge-1").unwrap();
    let row = |cols: &[(&str, &str)]| Row { command: "show_config_running".into(), columns: cols.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), extra: Default::default(), at: None };
    let objects = pa.tables.get_mut("fw_object").unwrap();
    objects.push(row(&[("name", "WEB-SAME"), ("kind", "address"), ("type", "ip-netmask"), ("host", "172.20.60.50")]));
    objects.push(row(&[("name", "WEB-SAME"), ("kind", "service"), ("type", "tcp"), ("protocol", "tcp"), ("port_op", "eq"), ("port_start", "8080")]));
    let set = PolicySet::read(pa);
    let same: Vec<(ObjectKind, Vec<String>)> = set.objects.values().filter(|o| o.name == "WEB-SAME").map(|o| (o.kind, o.members.clone())).collect();
    assert_eq!(same, vec![(ObjectKind::Address, vec!["172.20.60.50".to_string()]), (ObjectKind::Service, vec!["tcp/8080".to_string()])]);
}
