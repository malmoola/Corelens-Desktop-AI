//! What a device can do: the role hint from the version text, the role's
//! default flags, then every `caps_probe` answer run through its flag
//! regexes. The probe wins over the hint — a switch that answers `show ip
//! protocols` with OSPF is routing whatever its model number says.

use std::collections::BTreeSet;

use corelens_catalog::{Catalog, Command, Facts, Gate};
use fancy_regex::Regex;

/// The role the model regexes suggest, or `unknown`.
pub fn role_hint(catalog: &Catalog, version_text: &str) -> String {
    for hint in &catalog.role_hint {
        if Regex::new(&format!("(?m){}", hint.match_regex))
            .map(|r| r.is_match(version_text).unwrap_or(false))
            .unwrap_or(false)
        {
            return hint.role.clone();
        }
    }
    "unknown".to_string()
}

/// Start from the role and its defaults, before any probe has answered.
pub fn initial_facts(catalog: &Catalog, version_text: &str, role_override: Option<&str>) -> Facts {
    let role = role_override
        .map(str::to_string)
        .unwrap_or_else(|| role_hint(catalog, version_text));
    let mut facts = Facts::default().role(&role);
    if let Some(defaults) = catalog.role_defaults.get(&role) {
        for f in defaults {
            facts.caps.insert(f.clone());
        }
    }
    if catalog.structured_output.is_some() {
        facts.caps.insert("structured_output".into());
    }
    facts
}

/// Apply one probe's answer: every flag whose regex matches is set.
/// Returns the flags this answer set, for the run log.
pub fn apply_probe(
    catalog: &Catalog,
    probe_id: &str,
    answer: &str,
    facts: &mut Facts,
) -> Vec<String> {
    let mut set = Vec::new();
    let Some(probe) = catalog.caps_probe.iter().find(|p| p.id == probe_id) else {
        return set;
    };
    for (flag, re) in &probe.flags {
        let matched = Regex::new(&format!("(?m){re}"))
            .map(|r| r.is_match(answer).unwrap_or(false))
            .unwrap_or(false);
        if matched && facts.caps.insert(flag.clone()) {
            set.push(flag.clone());
        }
    }
    set
}

/// The facts to plan the reading of capture files by: the device's own,
/// and for each command a file was captured of whose gate they do not
/// meet, the capabilities that gate asks for, so that the file is read
/// whatever the probes in the capture say.
///
/// They are for the plan alone and say nothing of the device. A gate names
/// a capability it needs absent (`!cap.x`), which is never added: adding it
/// would shut the very command out. And it names either of two
/// (`cap.a || cap.b`): a file of such a command does not show the device to
/// have both. What a device is reported able to do stays what its probes
/// said, as on the run that captured the files.
pub fn facts_to_read_captures(
    catalog: &Catalog,
    facts: &Facts,
    captured: impl Fn(&Command) -> bool,
) -> Facts {
    let mut plan = facts.clone();
    for command in catalog.commands.iter().filter(|c| captured(c)) {
        let Ok(gate) = Gate::parse(&command.gate) else {
            continue;
        };
        if !gate.eval(&plan) {
            asked_for(&gate, false, &mut plan.caps);
        }
    }
    plan
}

/// The capabilities a gate asks a device to have, the ones it asks it not
/// to have left out.
fn asked_for(gate: &Gate, absent: bool, caps: &mut BTreeSet<String>) {
    match gate {
        Gate::Cap(c) if !absent => {
            caps.insert(c.clone());
        }
        Gate::Not(g) => asked_for(g, !absent, caps),
        Gate::And(a, b) | Gate::Or(a, b) => {
            asked_for(a, absent, caps);
            asked_for(b, absent, caps);
        }
        Gate::Always | Gate::Cap(_) | Gate::Role(_) => {}
    }
}

#[cfg(test)]
mod tests {
    /// A real 6200 on 10.18 names no model in `show
    /// version`; it is a switch, and gets a switch's default flags.
    #[test]
    fn an_aos_cx_banner_without_a_model_is_a_switch() {
        let catalogs = corelens_catalog::load_dir(
            &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog"),
        )
        .unwrap();
        let cx = catalogs.iter().find(|c| c.os == "aoscx").unwrap();
        let banner = "AOS-CX\n(c) Copyright 2017-2026 Hewlett Packard Enterprise Development LP\nVersion      : ML.10.18.1002\n";
        assert_eq!(role_hint(cx, banner), "switch");
        assert!(initial_facts(cx, banner, None).caps.contains("switching"));
    }

    use super::*;
    use corelens_catalog::load_dir;

    fn catalog(os: &str) -> Catalog {
        load_dir(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../resources/catalog"
        )))
        .unwrap()
        .into_iter()
        .find(|c| c.os == os)
        .unwrap()
    }

    /// A branch router with switch ports of its own is a router by the
    /// number on its processor's line.
    #[test]
    fn a_cisco_branch_router_s_number_hints_a_router() {
        let c = catalog("cisco_ios");
        for (line, role) in [
            ("Cisco C921-4P (revision 1.0) with 1005568K/42971K bytes of memory.", "router"),
            ("Cisco C931-4P (revision 1.0) with 1005568K/42971K bytes of memory.", "router"),
            ("cisco C891F-K9 (revision 1.0) with 488524K/35763K bytes of memory.", "router"),
            ("cisco WS-C2960X-24TS-L (APM86XXX) processor (revision B0) with 524288K bytes of memory.", "switch"),
        ] {
            assert_eq!(role_hint(&c, line), role, "{line}");
        }
    }

    /// Junos prints its model in lower case (`Model: ex4550-32f`), as
    /// every capture of it does.
    #[test]
    fn a_junos_model_names_its_role_in_any_case() {
        let c = catalog("juniper_junos");
        let dir = std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../resources/templates/tests/juniper_junos/show_version"
        ));
        for (file, role) in [
            ("juniper_junos_show_version_ex.raw", "switch"),
            ("juniper_junos_show_version_qfx5100.raw", "switch"),
            ("juniper_junos_show_version_srx_cluster.raw", "firewall"),
            ("juniper_junos_show_version.raw", "router"),
        ] {
            let text = std::fs::read_to_string(dir.join(file)).unwrap();
            assert_eq!(role_hint(&c, &text), role, "{file}");
        }
    }

    /// The FortiOS status probe reads its flags from the reply's text and
    /// asks for no template: the template of its name ends in an error on
    /// any line it does not know, and a newer release prints such lines
    /// (`IPS-MLDB:` here), so the probe opened every run with a parse error.
    #[test]
    fn the_fortios_status_probe_reads_its_flags_from_the_text_alone() {
        let c = catalog("fortios");
        let probe = c
            .caps_probe
            .iter()
            .find(|p| p.id == "get_system_status")
            .unwrap();
        assert_eq!(probe.parser, None);
        let reply = "Version: FortiGate-60F v7.6.1,build0001,250101 (GA.M)\n\
                     IPS-MLDB: 0.00000(2001-01-01 00:00)\n\
                     Virtual domain configuration: multiple\n\
                     Current HA mode: a-p, primary\n";
        let mut facts = initial_facts(&c, reply, None);
        let mut set = apply_probe(&c, "get_system_status", reply, &mut facts);
        set.sort();
        assert_eq!(set, ["ha", "vdom"]);
    }

    #[test]
    fn a_catalyst_is_a_switch_and_a_router_answer_makes_it_route() {
        let c = catalog("cisco_ios");
        let mut facts = initial_facts(
            &c,
            "Cisco IOS Software, C2960X Software\ncisco WS-C2960X-24TS-L (APM86XXX) processor",
            None,
        );
        assert_eq!(facts.role.as_deref(), Some("switch"));
        assert!(facts.caps.contains("switching") && facts.caps.contains("cdp"));
        assert!(!facts.caps.contains("ospf"));
        let set = apply_probe(
            &c,
            "show_ip_protocols",
            "Routing Protocol is \"ospf 1\"\n  Outgoing update filter list",
            &mut facts,
        );
        assert_eq!(set, vec!["ospf", "routing"]);
        assert!(facts.caps.contains("routing"));
    }

    #[test]
    fn the_nexus_feature_table_sets_flags_by_line() {
        let c = catalog("cisco_nxos");
        let mut facts = initial_facts(&c, "cisco Nexus9000 C93180YC-EX chassis", None);
        let answer = "Feature Name          Instance  State\n--------------------  --------  --------\nbgp                   1         enabled\nhsrp_engine           1         enabled\nlacp                  1         enabled\nospf                  1         disabled\nvpc                   1         enabled\nnv overlay            1         enabled\n";
        let set = apply_probe(&c, "show_feature", answer, &mut facts);
        for f in [
            "bgp",
            "fhrp",
            "vpc",
            "vpc_mlag_vsx",
            "vxlan_evpn",
            "routing",
        ] {
            assert!(set.contains(&f.to_string()), "{f} in {set:?}");
        }
        assert!(!facts.caps.contains("ospf"));
    }

    #[test]
    fn a_fortigate_with_vdoms_and_the_operator_override() {
        let c = catalog("fortios");
        let mut facts = initial_facts(&c, "Version: FortiGate-60F v7.2.8", Some("router"));
        assert_eq!(facts.role.as_deref(), Some("router"));
        let set = apply_probe(
            &c,
            "get_system_status",
            "Virtual domain configuration: multiple\nCurrent HA mode: a-p, primary",
            &mut facts,
        );
        assert_eq!(set, vec!["ha", "vdom"]);
    }

    /// A Palo Alto prints `show config running` in whichever output format
    /// the session asked for: the hierarchical one by default, `set`
    /// commands once `set cli config-output-format set` has run (a session
    /// opened through a jump host runs it), XML when asked. Each sets the
    /// same flags. Reconstructed from the PAN-OS CLI documentation, not
    /// from a captured firewall; invented names, documentation addresses.
    #[test]
    fn a_palo_alto_s_running_config_sets_its_flags_in_every_output_format() {
        let c = catalog("panos");
        let set = "set deviceconfig system hostname PA-LAB-1
set network interface ethernet ethernet1/1 layer3 ip 203.0.113.10/24
set network interface tunnel units tunnel.1 ip 169.254.10.1/30
set network ike crypto-profiles ike-crypto-profiles default encryption aes-128-cbc
set network ike crypto-profiles ipsec-crypto-profiles default esp encryption aes-128-cbc
set network ike gateway GW-HQ protocol ikev2 ike-crypto-profile default
set network ike gateway GW-HQ peer-address ip 192.0.2.30
set network tunnel ipsec TUN-HQ auto-key ike-gateway GW-HQ
set network tunnel ipsec TUN-HQ tunnel-interface tunnel.1
set network virtual-router default interface [ ethernet1/1 tunnel.1 ]
set network virtual-router default routing-table ip static-route to-hq destination 10.50.0.0/16
set network virtual-router default protocol bgp enable yes
set network virtual-router default protocol bgp router-id 203.0.113.10
set network virtual-router default protocol ospf enable yes
set rulebase nat rules outbound-snat from trust
set rulebase pbf rules via-isp-b from zone trust
";
        let brace = "config {
  devices {
    localhost.localdomain {
      network {
        interface {
          tunnel {
            units {
              tunnel.1 {
                ip {
                  169.254.10.1/30;
                }
              }
            }
          }
        }
        ike {
          crypto-profiles {
            ipsec-crypto-profiles {
              default {
                esp {
                  encryption aes-128-cbc;
                }
              }
            }
          }
          gateway {
            GW-HQ {
              peer-address {
                ip 192.0.2.30;
              }
            }
          }
        }
        tunnel {
          ipsec {
            TUN-HQ {
              tunnel-interface tunnel.1;
            }
          }
        }
        virtual-router {
          default {
            protocol {
              bgp {
                enable yes;
                router-id 203.0.113.10;
              }
              ospf {
                enable yes;
              }
            }
          }
        }
      }
      vsys {
        vsys1 {
          rulebase {
            nat {
              rules {
                outbound-snat {
                  from trust;
                }
              }
            }
            pbf {
              rules {
                via-isp-b {
                  action forward;
                }
              }
            }
          }
        }
      }
    }
  }
}
";
        let xml = "<config><devices><entry name=\"localhost.localdomain\"><network><ike><gateway><entry name=\"GW-HQ\"/></gateway></ike><tunnel><ipsec><entry name=\"TUN-HQ\"/></ipsec></tunnel><virtual-router><entry name=\"default\"><protocol><bgp><enable>yes</enable></bgp><ospf><enable>yes</enable></ospf></protocol></entry></virtual-router></network><vsys><entry name=\"vsys1\"><rulebase><nat><rules><entry name=\"outbound-snat\"/></rules></nat><pbf><rules/></pbf></rulebase></entry></vsys></entry></devices></config>";
        for (format, text) in [("set", set), ("hierarchical", brace), ("xml", xml)] {
            let mut facts = corelens_catalog::Facts::default().role("firewall");
            apply_probe(&c, "show_config_running", text, &mut facts);
            for f in ["ipsec", "bgp", "ospf", "routing", "nat", "pbr", "gre"] {
                assert!(
                    facts.caps.contains(f),
                    "{format}: {f} not set from the running config: {:?}",
                    facts.caps
                );
            }
        }
        // A firewall with no tunnels, BGP off and OSPF off: the IPsec crypto
        // profile every configuration holds is no tunnel.
        let quiet_set = "set network ike crypto-profiles ipsec-crypto-profiles default esp encryption aes-128-cbc
set network virtual-router default protocol bgp enable no
set network virtual-router default protocol ospf enable no
";
        let quiet_brace = "network {\n  ike {\n    crypto-profiles {\n      ipsec-crypto-profiles {\n        default;\n      }\n    }\n  }\n  virtual-router {\n    default {\n      protocol {\n        bgp {\n          enable no;\n        }\n        ospf {\n          enable no;\n        }\n      }\n    }\n  }\n}\n";
        for text in [quiet_set, quiet_brace] {
            let mut facts = corelens_catalog::Facts::default().role("firewall");
            apply_probe(&c, "show_config_running", text, &mut facts);
            for f in ["ipsec", "bgp", "ospf"] {
                assert!(!facts.caps.contains(f), "{f} set from {text}");
            }
        }
    }

    /// Planning the reading of capture files: a command with a file is
    /// planned whatever its gate asks for, a capability a gate asks to be
    /// absent is never added, a gate already met adds nothing, and the
    /// device's own facts are left as they were.
    #[test]
    fn a_capture_s_files_are_planned_without_changing_what_the_device_can_do() {
        let c = catalog("panos");
        let legacy = c
            .commands
            .iter()
            .find(|x| x.gate == "cap.routing && !cap.advanced_routing")
            .expect("a command asked where the advanced routing engine is off");
        let own = Facts::with_caps(["nat"]);
        let plan = facts_to_read_captures(&c, &own, |x| x.id == legacy.id);
        assert_eq!(own, Facts::with_caps(["nat"]));
        assert!(plan.caps.contains("routing"), "{:?}", plan.caps);
        assert!(!plan.caps.contains("advanced_routing"), "{:?}", plan.caps);
        assert!(Gate::parse(&legacy.gate).unwrap().eval(&plan));

        let ios = catalog("cisco_ios");
        let either = ios
            .commands
            .iter()
            .find(|x| x.gate.contains("cap.switching || cap.routing"))
            .expect("a command asked of a device that switches or routes");
        // Met already by a switch: nothing is added for it.
        let switch = Facts::with_caps(["switching"]);
        assert_eq!(
            facts_to_read_captures(&ios, &switch, |x| x.id == either.id),
            switch
        );
        // Not met: the plan takes both, and the device's own facts neither.
        let nothing = Facts::default();
        let plan = facts_to_read_captures(&ios, &nothing, |x| x.id == either.id);
        assert!(Gate::parse(&either.gate).unwrap().eval(&plan));
        assert_eq!(nothing, Facts::default());
        // No file, no change.
        assert_eq!(facts_to_read_captures(&ios, &nothing, |_| false), nothing);
    }
}
