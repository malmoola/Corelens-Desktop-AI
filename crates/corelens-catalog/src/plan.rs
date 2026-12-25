//! The collection plan: given a catalog and what the probes found, which
//! commands will be sent, in what order, expanded over which contexts —
//! and which will not, with the reason. This is what the operator sees
//! before a run and what the collector executes.

use serde::Serialize;

use crate::allowlist::{verdict, Verdict};
use crate::gate::{Facts, Gate};
use crate::schema::{Catalog, Command, Verified, Weight};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Step {
    pub id: String,
    /// The command as it will be sent, placeholders filled.
    pub cmd: String,
    pub gate: String,
    /// The flags and roles the gate read, so the preview can say why.
    pub because: Vec<String>,
    pub parser: String,
    pub feeds: Vec<String>,
    pub weight: Weight,
    pub timeout: u32,
    pub verified: Verified,
    /// `Some(("vrf", "CUST-A"))` when expanded from a `foreach`.
    pub context: Option<(String, String)>,
    /// `Some("global")` when the command runs in the OS's global context.
    pub scope: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Skipped {
    pub id: String,
    pub cmd: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
pub struct Plan {
    pub steps: Vec<Step>,
    pub skipped: Vec<Skipped>,
}

/// Build the plan. Light commands first, heavy last, catalog order within
/// each, except that the forwarding table follows the ARP table. A command whose gate does not hold, whose `foreach` has nothing
/// to expand over, or that the allowlist refuses is skipped and says why.
/// The suffix an OS wants on a command whose answer is read as
/// structured output — Junos `| display xml`, EOS and NX-OS `| json` —
/// from the session's `structured.suffix`, when it declares one.
pub fn structured_suffix(catalog: &Catalog) -> Option<String> {
    catalog
        .session
        .rest
        .get("structured")?
        .get("suffix")?
        .as_str()
        .map(str::to_string)
        .filter(|s| !s.trim().is_empty())
}

/// The command as it is sent: a `parser: json` or `xml` command gains the
/// OS's structured-output suffix unless it already ends with it; every
/// other command is sent as written.
pub fn send_as(catalog: &Catalog, parser: &str, cmd: String) -> String {
    if parser != "json" && parser != "xml" {
        return cmd;
    }
    let Some(suffix) = structured_suffix(catalog) else {
        return cmd;
    };
    if cmd.trim_end().ends_with(suffix.trim()) {
        return cmd;
    }
    format!("{}{suffix}", cmd.trim_end())
}

pub fn plan(catalog: &Catalog, facts: &Facts) -> Plan {
    let mut out = Plan::default();
    let mut ordered: Vec<&Command> = catalog.commands.iter().collect();
    ordered.sort_by_key(|c| match c.weight() {
        Weight::Light => 0,
        Weight::Heavy => 1,
    });
    for command in ordered {
        let gate = match Gate::parse(&command.gate) {
            Ok(g) => g,
            Err(e) => {
                out.skipped.push(Skipped {
                    id: command.id.clone(),
                    cmd: command.cmd.clone(),
                    reason: format!("gate does not parse: {e}"),
                });
                continue;
            }
        };
        if !gate.eval(facts) {
            out.skipped.push(Skipped {
                id: command.id.clone(),
                cmd: command.cmd.clone(),
                reason: format!("gate `{}` is not met", command.gate),
            });
            continue;
        }
        // An `api` command is the API collector's. One with a `cli_parser`
        // is asked over SSH instead when the run does not read this OS
        // through its API, and only then, so its table is never filled
        // by both.
        let parser = match (&*command.parser, &command.cli_parser) {
            ("api", Some(cli)) if !facts.api.contains(&catalog.os) => cli.clone(),
            ("api", Some(_)) => {
                out.skipped.push(Skipped {
                    id: command.id.clone(),
                    cmd: command.cmd.clone(),
                    reason:
                        "answered by the API collector, which this run reads the device through"
                            .into(),
                });
                continue;
            }
            ("api", None) => {
                out.skipped.push(Skipped {
                    id: command.id.clone(),
                    cmd: command.cmd.clone(),
                    reason: "answered by the API collector, not over SSH".into(),
                });
                continue;
            }
            (p, _) => p.to_string(),
        };
        if let Verdict::Refused(reason) = verdict(&command.cmd) {
            out.skipped.push(Skipped {
                id: command.id.clone(),
                cmd: command.cmd.clone(),
                reason: format!("refused by the read-only allowlist: {reason}"),
            });
            continue;
        }
        if command.foreach.is_none() && command.cmd.contains('{') {
            out.skipped.push(Skipped {
                id: command.id.clone(),
                cmd: command.cmd.clone(),
                reason: "has a placeholder nothing fills".into(),
            });
            continue;
        }
        let because = gate.names();
        let mut push = |cmd: String, context: Option<(String, String)>| {
            out.steps.push(Step {
                id: command.id.clone(),
                cmd: send_as(catalog, &parser, cmd),
                gate: command.gate.clone(),
                because: because.clone(),
                parser: parser.clone(),
                feeds: command.feeds.clone(),
                weight: command.weight(),
                timeout: command.timeout(),
                verified: command.verified,
                context,
                scope: command.context.clone(),
            });
        };
        match &command.foreach {
            None => push(command.cmd.clone(), None),
            Some(kind) => {
                let names = facts.contexts.get(kind).cloned().unwrap_or_default();
                // A device context (a FortiGate VDOM, an ASA security
                // context) that the device does not have is not a reason to
                // skip: a unit with VDOMs off is one VDOM, and the command is
                // sent once, as the device is.
                let device_context = catalog
                    .session
                    .contexts
                    .as_ref()
                    .map(|c| &c.kind == kind)
                    .unwrap_or(false);
                if names.is_empty() && device_context && !command.cmd.contains('{') {
                    push(command.cmd.clone(), None);
                    continue;
                }
                if names.is_empty() {
                    out.skipped.push(Skipped {
                        id: command.id.clone(),
                        cmd: command.cmd.clone(),
                        reason: format!("no {kind} known to expand over"),
                    });
                    continue;
                }
                for name in names {
                    let filled = command
                        .cmd
                        .replace(&format!("{{{kind}}}"), &name)
                        .replace("{vr}", &name)
                        .replace("{ri}", &name)
                        .replace("{ctx}", &name);
                    push(filled, Some((kind.clone(), name)));
                }
            }
        }
    }
    forwarding_after_arp(&mut out.steps);
    out
}

/// The forwarding-table commands moved to straight after the last ARP
/// command. Reading ARP makes the device talk to its gateway and the
/// collector, so each forwarding table read next holds their MACs, which
/// is what placing devices by their MACs relies on; and the two tables
/// then describe one moment rather than minutes apart.
fn forwarding_after_arp(steps: &mut Vec<Step>) {
    let feeds = |s: &Step, t: &str| s.feeds.iter().any(|f| f == t);
    let Some(last_arp) = steps.iter().rposition(|s| feeds(s, "arp")) else {
        return;
    };
    let mut before: Vec<Step> = Vec::new();
    let mut macs: Vec<Step> = Vec::new();
    let mut after: Vec<Step> = Vec::new();
    for (i, s) in std::mem::take(steps).into_iter().enumerate() {
        if feeds(&s, "mac_table") && !feeds(&s, "arp") {
            macs.push(s);
        } else if i <= last_arp {
            before.push(s);
        } else {
            after.push(s);
        }
    }
    steps.extend(before);
    steps.extend(macs);
    steps.extend(after);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load::load_str;

    const CATALOG: &str = r#"
vendor: Test
os: test_os
name: Test OS
phase: 1
session: {}
role_hint: []
role_defaults: {}
caps_probe: []
live_path: []
commands:
  - { id: version, cmd: show version, gate: always, parser: textfsm:test_show_version, feeds: [device], weight: light, verified: lab }
  - { id: config, cmd: show running-config, gate: always, parser: raw, feeds: [raw_config], weight: heavy, verified: docs }
  - { id: routes, cmd: 'show ip route vrf {vrf}', gate: cap.vrf, foreach: vrf, parser: textfsm:test_show_ip_route, feeds: [route], weight: heavy, verified: lab }
  - { id: bgp, cmd: show bgp summary, gate: cap.bgp, parser: none, feeds: [routing_neighbor], verified: unverified }
  - { id: api_only, cmd: /api/v2/monitor/system/status, gate: always, parser: api, feeds: [device], verified: docs }
  - { id: bad, cmd: reload, gate: always, parser: none, feeds: [device], verified: docs }
  - { id: light_last, cmd: show clock, gate: always, parser: none, feeds: [device], weight: light, verified: docs }
"#;

    /// A FortiGate with VDOMs off has no VDOM to expand over, and
    /// its per-VDOM commands are still its commands — sent once, as the
    /// device is. A command per VRF with no VRF known is still skipped.
    /// A `parser: xml` or `json` command on an OS whose session
    /// declares a structured-output suffix is sent with it — Junos `| display
    /// xml`, EOS and NX-OS `| json` — and no other command is touched.
    #[test]
    fn a_structured_command_is_sent_with_its_suffix() {
        let dir =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog");
        let catalogs = crate::load::load_dir(&dir).unwrap();
        let sent = |os: &str, id: &str| -> String {
            let c = catalogs.iter().find(|c| c.os == os).unwrap();
            let p = plan(
                c,
                &Facts::with_caps(["routing", "switching", "lldp", "vrf", "bgp"]),
            );
            p.steps
                .iter()
                .find(|s| s.id == id)
                .unwrap_or_else(|| panic!("{os} {id} not planned: {:?}", p.skipped))
                .cmd
                .clone()
        };
        assert_eq!(
            sent("juniper_junos", "show_route"),
            "show route | display xml"
        );
        assert_eq!(sent("cisco_nxos", "show_version"), "show version | json");
        assert_eq!(sent("arista_eos", "show_version"), "show version | json");
        assert_eq!(
            sent("cisco_ios", "show_version"),
            "show version",
            "a template command is sent as written"
        );
        let junos = catalogs.iter().find(|c| c.os == "juniper_junos").unwrap();
        assert_eq!(
            send_as(
                junos,
                "xml",
                "show configuration security address-book | display xml".into()
            ),
            "show configuration security address-book | display xml",
            "a command that already carries it is not doubled"
        );
        assert_eq!(
            send_as(
                junos,
                "reader:junos_fbf",
                "show configuration firewall | display xml".into()
            ),
            "show configuration firewall | display xml",
            "a reader's command is sent as written"
        );
    }

    /// An FTD answers the ASA catalog's fingerprint and is opened with the
    /// catalog's FTD session, its bare `>` prompt and no `enable`; an ASA,
    /// or a run that started from a known OS, with the catalog's own. A
    /// hint may name the FTD itself. The session engine is never given
    /// the variants themselves.
    #[test]
    fn an_ftd_is_opened_with_the_asa_catalog_s_ftd_session() {
        let dir =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog");
        let catalogs = crate::load::load_dir(&dir).unwrap();
        let asa = catalogs.iter().find(|c| c.os == "cisco_asa").unwrap();
        let fp = regex::Regex::new(&format!(
            "(?m){}",
            asa.fingerprint.as_ref().unwrap().match_regex
        ))
        .unwrap();
        let ftd = "-------------------[ FTD-1 ]--------------------\nModel                     : Cisco Firepower 1120 Threat Defense (77) Version 7.4.1 (Build 172)\n";
        assert!(fp.is_match(ftd) && fp.is_match("Cisco Firepower Threat Defense for VMware v7.4"));
        let (os, spec) = asa.session_spec_for(ftd);
        assert_eq!(os, "cisco_ftd");
        assert_eq!(spec["prompt_pattern"], r"^>\s?$");
        assert!(
            spec.get("privilege_levels")
                .is_none_or(|l| l.as_object().is_some_and(|o| o.is_empty()))
                && spec.get("default_privilege").is_none_or(|d| d.is_null())
        );
        assert_eq!(
            spec["paging"]["answer_more"], true,
            "no paging command is sent to an FTD"
        );
        assert!(
            spec.get("on_open")
                .is_none_or(|o| o.as_array().is_some_and(|a| a.is_empty())),
            "nothing is typed on an FTD before its commands"
        );
        let markers: Vec<&str> = spec["failed_when_contains"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|m| m.as_str())
            .collect();
        assert!(
            markers.contains(&"Invalid command:")
                && markers.contains(&"Syntax error:")
                && markers.contains(&"% Invalid input detected"),
            "{markers:?}"
        );
        let (os, spec) = asa.session_spec_for(
            "Cisco Adaptive Security Appliance Software Version 9.16(4)57\nHardware:   ASA5516",
        );
        assert_eq!(os, "cisco_asa");
        assert_eq!(spec["default_privilege"], "privilege_exec");
        assert!(spec.get("variants").is_none());
        assert_eq!(asa.session_spec_for("").0, "cisco_asa");
        // A run from a hint names the form itself.
        assert!(
            asa.answers_to("cisco_ftd")
                && asa.answers_to("cisco_asa")
                && !asa.answers_to("fortios")
        );
        assert_eq!(
            asa.session_spec_as("cisco_ftd").1["prompt_pattern"],
            r"^>\s?$"
        );
        assert_eq!(
            asa.session_spec_as("cisco_asa").1["default_privilege"],
            "privilege_exec"
        );
        // A reply read without its session counts every form's refusals.
        assert!(
            asa.refusal_markers().any(|m| m == "Invalid command:")
                && asa
                    .refusal_markers()
                    .any(|m| m == "% Invalid input detected")
        );
        assert!(
            crate::load::problems(asa, None).is_empty(),
            "{:?}",
            crate::load::problems(asa, None)
        );
    }

    /// A variant must name another OS, compile, and hold no variants itself.
    #[test]
    fn a_session_variant_is_checked_like_the_session() {
        let base = |variant: &str| {
            format!(
                "vendor: V\nos: v_os\nname: V\nphase: 1\nsession:\n  prompt_pattern: '^x>$'\n  variants:\n{variant}\ncommands: []\n"
            )
        };
        let ok = load_str(&base(
            "    - {when: 'Other', os: v_other, session: {prompt_pattern: '^>$'}}",
        ))
        .unwrap();
        assert!(
            crate::load::problems(&ok, None).is_empty(),
            "{:?}",
            crate::load::problems(&ok, None)
        );
        assert_eq!(ok.session_spec_for("an Other device").0, "v_other");
        let same = load_str(&base("    - {when: 'Other', os: v_os, session: {}}")).unwrap();
        assert!(crate::load::problems(&same, None)
            .iter()
            .any(|p| p.contains("names another OS")));
        let bad = load_str(&base("    - {when: '(', os: v_other, session: {}}")).unwrap();
        assert!(crate::load::problems(&bad, None)
            .iter()
            .any(|p| p.contains("does not compile")));
        let nested = load_str(&base("    - {when: 'Other', os: v_other, session: {variants: [{when: 'x', os: v_x, session: {}}]}}")).unwrap();
        assert!(crate::load::problems(&nested, None)
            .iter()
            .any(|p| p.contains("no variants of its own")));
    }

    #[test]
    fn a_device_without_contexts_runs_its_per_context_commands_once() {
        let catalog = load_str(r#"
vendor: Test
os: test_vdom
name: Test VDOM
phase: 1
session:
  contexts:
    kind: vdom
    detect: { cmd: get system status, match: "^Virtual domain configuration: enable" }
    enter: [config vdom, "edit {vdom}"]
    leave: [end]
role_hint: []
role_defaults: {}
caps_probe: []
live_path: []
commands:
  - { id: routes, cmd: get router info routing-table all, gate: always, foreach: vdom, parser: none, feeds: [route], verified: unverified }
  - { id: vrf_routes, cmd: 'get router info routing-table vrf {vrf}', gate: always, foreach: vrf, parser: none, feeds: [route], verified: unverified }
"#).unwrap();
        let p = plan(&catalog, &Facts::default());
        assert_eq!(
            p.steps
                .iter()
                .map(|s| (s.cmd.as_str(), s.context.clone()))
                .collect::<Vec<_>>(),
            vec![("get router info routing-table all", None)]
        );
        assert_eq!(
            p.skipped.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            vec!["vrf_routes"]
        );
        // With VDOMs, one per VDOM, as before.
        let p = plan(&catalog, &Facts::default().context("vdom", ["root", "dmz"]));
        assert_eq!(p.steps.len(), 2);
        assert_eq!(p.steps[1].context, Some(("vdom".into(), "dmz".into())));
    }

    /// A FortiGate's policy and objects are REST commands that can also be
    /// asked over SSH. Without the API they are planned over SSH with their
    /// CLI reader, once per VDOM the device enumerated and never under a
    /// name it did not (`edit` would create that VDOM); with the API, only
    /// the API collector asks them, so the table is filled once.
    #[test]
    fn an_api_command_is_asked_over_ssh_only_when_the_api_is_not_read() {
        let dir =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog");
        let catalogs = crate::load::load_dir(&dir).unwrap();
        let fortios = catalogs.iter().find(|c| c.os == "fortios").unwrap();
        let cli = [
            "show_firewall_policy",
            "show_firewall_address",
            "show_firewall_addrgrp",
            "show_firewall_vip",
            "show_firewall_ippool",
        ];

        let p = plan(fortios, &Facts::default().role("firewall"));
        for id in cli {
            let s = p
                .steps
                .iter()
                .find(|s| s.id == id)
                .unwrap_or_else(|| panic!("{id} is asked over SSH: {:?}", p.skipped));
            assert_eq!(
                (s.parser.as_str(), s.context.clone()),
                ("reader:fortios_cli", None),
                "{id}"
            );
            assert!(s.cmd.starts_with("show firewall "), "{id}: {}", s.cmd);
        }
        // The REST-only commands stay with the API collector.
        assert!(
            p.skipped
                .iter()
                .any(|s| s.id == "monitor_firewall_address_fqdns"),
            "{:?}",
            p.skipped
        );
        assert!(!p.steps.iter().any(|s| s.parser == "api"));

        let p = plan(
            fortios,
            &Facts::default()
                .role("firewall")
                .context("vdom", ["root", "dmz"]),
        );
        let policy: Vec<Option<(String, String)>> = p
            .steps
            .iter()
            .filter(|s| s.id == "show_firewall_policy")
            .map(|s| s.context.clone())
            .collect();
        assert_eq!(
            policy,
            vec![
                Some(("vdom".into(), "root".into())),
                Some(("vdom".into(), "dmz".into()))
            ],
            "one per enumerated VDOM, no other"
        );

        let mut facts = Facts::default().role("firewall");
        facts.api.insert("fortios".into());
        let p = plan(fortios, &facts);
        for id in cli {
            assert!(
                !p.steps.iter().any(|s| s.id == id),
                "{id} is not asked over SSH as well"
            );
            let skipped = p
                .skipped
                .iter()
                .find(|s| s.id == id)
                .unwrap_or_else(|| panic!("{id} is said to be skipped"));
            assert!(
                skipped.reason.contains("API collector"),
                "{}",
                skipped.reason
            );
        }
        // Another OS's API changes nothing here.
        let mut other = Facts::default().role("firewall");
        other.api.insert("aoscx".into());
        assert!(plan(fortios, &other)
            .steps
            .iter()
            .any(|s| s.id == "show_firewall_policy"));
    }

    #[test]
    fn light_before_heavy_gates_expanded_and_refusals_named() {
        let catalog = load_str(CATALOG).unwrap();
        let facts = Facts::with_caps(["vrf"]).context("vrf", ["CUST-A", "CUST-B"]);
        let p = plan(&catalog, &facts);
        let cmds: Vec<&str> = p.steps.iter().map(|s| s.cmd.as_str()).collect();
        assert_eq!(
            cmds,
            vec![
                "show version",
                "show clock",
                "show running-config",
                "show ip route vrf CUST-A",
                "show ip route vrf CUST-B"
            ]
        );
        assert_eq!(p.steps[3].context, Some(("vrf".into(), "CUST-A".into())));
        assert_eq!(p.steps[3].because, vec!["cap.vrf"]);
        let reasons: Vec<(&str, &str)> = p
            .skipped
            .iter()
            .map(|s| (s.id.as_str(), s.reason.as_str()))
            .collect();
        assert_eq!(
            reasons,
            vec![
                ("bgp", "gate `cap.bgp` is not met"),
                ("api_only", "answered by the API collector, not over SSH"),
                (
                    "bad",
                    "refused by the read-only allowlist: first word is not a read verb"
                ),
            ]
        );
    }

    /// The forwarding table is read straight after the ARP table, whatever
    /// their weights and wherever the catalog lists them: the ARP read has
    /// just made the device talk to its gateway and the collector, so every
    /// forwarding table holds their MACs, and the two describe one moment.
    #[test]
    fn the_forwarding_table_is_read_right_after_arp() {
        const C: &str = r#"
vendor: Test
os: test_os
name: Test OS
phase: 1
session: {}
role_hint: []
role_defaults: {}
caps_probe: []
live_path: []
commands:
  - { id: version, cmd: show version, gate: always, parser: none, feeds: [device], weight: light, verified: docs }
  - { id: macs, cmd: show mac address-table, gate: always, parser: none, feeds: [mac_table], weight: light, verified: docs }
  - { id: ifs, cmd: show interfaces, gate: always, parser: none, feeds: [interface], weight: light, verified: docs }
  - { id: routes, cmd: show ip route, gate: always, parser: none, feeds: [route], weight: heavy, verified: docs }
  - { id: arp, cmd: show ip arp, gate: always, parser: none, feeds: [arp], weight: heavy, verified: docs }
  - { id: config, cmd: show running-config, gate: always, parser: raw, feeds: [raw_config], weight: heavy, verified: docs }
"#;
        let p = plan(&load_str(C).unwrap(), &Facts::default());
        let ids: Vec<&str> = p.steps.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["version", "ifs", "routes", "arp", "macs", "config"]
        );
    }

    #[test]
    fn a_foreach_with_nothing_to_expand_is_skipped_and_says_so() {
        let catalog = load_str(CATALOG).unwrap();
        let p = plan(&catalog, &Facts::with_caps(["vrf"]));
        assert!(p
            .skipped
            .iter()
            .any(|s| s.id == "routes" && s.reason == "no vrf known to expand over"));
        assert!(!p.steps.iter().any(|s| s.id == "routes"));
    }

    /// A command asked once for each name a device lists is skipped until
    /// the names are known, then sent once for each, in the scope it names.
    #[test]
    fn a_command_per_listed_name_waits_for_the_names_and_is_sent_for_each() {
        const C: &str = r#"
vendor: Test
os: test_os
name: Test OS
phase: 1
session: {}
commands:
  - { id: nics, cmd: get hardware nic, gate: always, context: global, parser: none, feeds: [interface], verified: docs }
  - { id: nic, cmd: 'get hardware nic {nic}', gate: always, foreach: nic, names_from: nics, context: global, parser: none, feeds: [interface], verified: docs }
"#;
        let catalog = load_str(C).unwrap();
        let mut facts = Facts::default();
        let before = plan(&catalog, &facts);
        assert_eq!(
            before.steps.iter().map(|s| &*s.cmd).collect::<Vec<_>>(),
            ["get hardware nic"]
        );
        assert!(before
            .skipped
            .iter()
            .any(|s| s.id == "nic" && s.reason == "no nic known to expand over"));
        facts
            .contexts
            .insert("nic".into(), vec!["wan1".into(), "internal1".into()]);
        let after = plan(&catalog, &facts);
        let each: Vec<String> = after
            .steps
            .iter()
            .filter(|s| s.id == "nic")
            .map(|s| format!("{} | {:?} | {:?}", s.cmd, s.context, s.scope))
            .collect();
        assert_eq!(
            each,
            [
                r#"get hardware nic wan1 | Some(("nic", "wan1")) | Some("global")"#,
                r#"get hardware nic internal1 | Some(("nic", "internal1")) | Some("global")"#,
            ]
        );
    }

    #[test]
    fn timeouts_follow_weight_when_not_given() {
        let catalog = load_str(CATALOG).unwrap();
        let p = plan(&catalog, &Facts::default());
        let by = |id: &str| p.steps.iter().find(|s| s.id == id).unwrap();
        assert_eq!(by("version").timeout, 30);
        assert_eq!(by("config").timeout, 120);
    }
}
