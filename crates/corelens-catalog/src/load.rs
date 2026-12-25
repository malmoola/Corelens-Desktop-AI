//! Loading catalogs and holding them to their own rules: every gate
//! parses, every parser is a known kind and names a template that exists,
//! every table and flag is one the spec defines, every regex compiles, and
//! every command — probe, collection or live-path — passes the read-only
//! allowlist. A catalog that breaks any of these fails `cargo test`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::allowlist::{verdict, Verdict};
use crate::gate::Gate;
use crate::schema::{Catalog, Parser, FLAGS, FOREACH_KINDS, LISTED_KINDS, TABLES};

#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("{0}: {1}")]
    Read(PathBuf, std::io::Error),
    #[error("{0}: {1}")]
    Yaml(String, serde_yaml_ng::Error),
    #[error("{0}")]
    Invalid(String),
}

pub fn load_str(text: &str) -> Result<Catalog, CatalogError> {
    serde_yaml_ng::from_str(text).map_err(|e| CatalogError::Yaml("<text>".into(), e))
}

pub fn load_file(path: &Path) -> Result<Catalog, CatalogError> {
    let text =
        std::fs::read_to_string(path).map_err(|e| CatalogError::Read(path.to_path_buf(), e))?;
    serde_yaml_ng::from_str(&text).map_err(|e| CatalogError::Yaml(path.display().to_string(), e))
}

/// Every `*.yaml` in a directory, sorted by name. `sessions.json` and
/// `schema.json` beside them are not catalogs and are left alone.
pub fn load_dir(dir: &Path) -> Result<Vec<Catalog>, CatalogError> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| CatalogError::Read(dir.to_path_buf(), e))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("yaml"))
        .collect();
    paths.sort();
    paths.iter().map(|p| load_file(p)).collect()
}

/// The problems a catalog has, all of them, worded for the test output.
/// `templates` is the directory holding `<name>.textfsm`; `None` skips
/// that check.
pub fn problems(catalog: &Catalog, templates: Option<&Path>) -> Vec<String> {
    let mut out = Vec::new();
    let os = &catalog.os;
    let mut ids = BTreeSet::new();
    let check_regex = |what: &str, re: &str, out: &mut Vec<String>| {
        if let Err(e) = regex::Regex::new(&format!("(?m){re}")) {
            out.push(format!("{os}: {what}: regex does not compile: {e}"));
        }
    };
    let check_fancy = |what: &str, re: &str, out: &mut Vec<String>| {
        if let Err(e) = fancy_regex::Regex::new(re) {
            out.push(format!("{os}: {what}: prompt regex does not compile: {e}"));
        }
    };
    if let Some(fp) = &catalog.fingerprint {
        check_regex("fingerprint", &fp.match_regex, &mut out);
        if let Verdict::Refused(r) = verdict(&fp.probe) {
            out.push(format!(
                "{os}: fingerprint probe {:?} refused: {r}",
                fp.probe
            ));
        }
    }
    for hint in &catalog.role_hint {
        check_regex(
            &format!("role_hint {}", hint.role),
            &hint.match_regex,
            &mut out,
        );
    }
    for (role, flags) in &catalog.role_defaults {
        for f in flags {
            if !FLAGS.contains(&f.as_str()) {
                out.push(format!(
                    "{os}: role_defaults.{role}: {f:?} is not a capability flag"
                ));
            }
        }
    }
    if let Some(v) = &catalog.session_verified {
        if v != "unverified" && v != "lab" {
            out.push(format!(
                "{os}: session_verified {v:?} is not unverified or lab"
            ));
        }
    }
    if let Some(p) = &catalog.session.prompt_pattern {
        check_fancy("session.prompt_pattern", p, &mut out);
    }
    for (name, lvl) in &catalog.session.privilege_levels {
        check_fancy(
            &format!("session.privilege_levels.{name}"),
            &lvl.pattern,
            &mut out,
        );
        if let Some(p) = &lvl.escalate_prompt {
            check_fancy(
                &format!("session.privilege_levels.{name}.escalate_prompt"),
                p,
                &mut out,
            );
        }
    }
    for v in &catalog.session.variants {
        check_regex(&format!("session.variants {}", v.os), &v.when, &mut out);
        if v.os.trim().is_empty() || v.os == *os {
            out.push(format!(
                "{os}: session.variants: a variant names another OS for its session"
            ));
        }
        if !v.session.variants.is_empty() {
            out.push(format!(
                "{os}: session.variants {}: a variant has no variants of its own",
                v.os
            ));
        }
        if let Some(p) = &v.session.prompt_pattern {
            check_fancy(
                &format!("session.variants {} prompt_pattern", v.os),
                p,
                &mut out,
            );
        }
        for (name, lvl) in &v.session.privilege_levels {
            check_fancy(
                &format!("session.variants {} privilege_levels.{name}", v.os),
                &lvl.pattern,
                &mut out,
            );
        }
    }
    if let Some(c) = &catalog.session.contexts {
        check_regex("session.contexts.detect", &c.detect.match_regex, &mut out);
        if let Some(l) = &c.list {
            check_regex("session.contexts.list", &l.match_regex, &mut out);
        }
        if c.enter.is_empty() || c.leave.is_empty() {
            out.push(format!(
                "{os}: session.contexts needs enter and leave steps"
            ));
        }
    }
    for probe in &catalog.caps_probe {
        if !ids.insert(format!("probe:{}", probe.id)) {
            out.push(format!("{os}: probe id {:?} repeats", probe.id));
        }
        if let Verdict::Refused(r) = verdict(&probe.cmd) {
            out.push(format!(
                "{os}: probe {:?} refused by the allowlist: {r}",
                probe.cmd
            ));
        }
        if let Some(g) = &probe.gate {
            if let Err(e) = Gate::parse(g) {
                out.push(format!("{os}: probe {}: {e}", probe.id));
            }
        }
        for (flag, re) in &probe.flags {
            if !FLAGS.contains(&flag.as_str()) {
                out.push(format!(
                    "{os}: probe {}: {flag:?} is not a capability flag",
                    probe.id
                ));
            }
            // Flag rules may use look-around (`^vrf context (?!management)`), so they are fancy regexes.
            check_fancy(
                &format!("probe {} flag {flag}", probe.id),
                &format!("(?m){re}"),
                &mut out,
            );
        }
    }
    for (kind, list) in [
        ("command", &catalog.commands),
        ("live_path", &catalog.live_path),
    ] {
        for c in list {
            if !ids.insert(format!("{kind}:{}", c.id)) {
                out.push(format!("{os}: {kind} id {:?} repeats", c.id));
            }
            if let Err(e) = Gate::parse(&c.gate) {
                out.push(format!("{os}: {kind} {}: {e}", c.id));
            }
            // An `api` command is a GET path the Rust collector answers; it
            // is sent over SSH only when it has a `cli_parser`.
            if c.parser != "api" || c.cli_parser.is_some() {
                if let Verdict::Refused(r) = verdict(&c.cmd) {
                    out.push(format!(
                        "{os}: {kind} {:?} refused by the allowlist: {r}",
                        c.cmd
                    ));
                }
            }
            if let Some(cli) = &c.cli_parser {
                if c.parser != "api" {
                    out.push(format!(
                        "{os}: {kind} {}: cli_parser on a command whose parser is not api",
                        c.id
                    ));
                }
                match cli.parse::<Parser>() {
                    Err(e) => out.push(format!("{os}: {kind} {} cli_parser: {e}", c.id)),
                    Ok(Parser::Api) => out.push(format!(
                        "{os}: {kind} {}: cli_parser is api, which is no way to read SSH",
                        c.id
                    )),
                    Ok(Parser::TextFsm(name)) => {
                        if let Some(dir) = templates {
                            if !dir.join(format!("{name}.textfsm")).exists() {
                                out.push(format!("{os}: {kind} {} cli_parser: template {name}.textfsm is not under {}", c.id, dir.display()));
                            }
                        }
                    }
                    Ok(_) => {}
                }
                if c.cmd.starts_with('/') || (c.cmd.contains('{') && c.foreach.is_none()) {
                    out.push(format!(
                        "{os}: {kind} {}: cli_parser on a command that is no CLI command ({:?})",
                        c.id, c.cmd
                    ));
                }
            }
            // The other form is sent too, so it is held to the same rule.
            if let Some(alt) = &c.fallback {
                if let Verdict::Refused(r) = verdict(alt) {
                    out.push(format!(
                        "{os}: {kind} {} fallback {alt:?} refused by the allowlist: {r}",
                        c.id
                    ));
                }
                if c.foreach.is_none() && alt.contains('{') {
                    out.push(format!(
                        "{os}: {kind} {}: fallback has a placeholder nothing fills",
                        c.id
                    ));
                }
            }
            match c.parser() {
                Err(e) => out.push(format!("{os}: {kind} {}: {e}", c.id)),
                Ok(Parser::TextFsm(name)) => {
                    if let Some(dir) = templates {
                        if !dir.join(format!("{name}.textfsm")).exists() {
                            out.push(format!(
                                "{os}: {kind} {}: template {name}.textfsm is not under {}",
                                c.id,
                                dir.display()
                            ));
                        }
                    }
                }
                Ok(Parser::Api) if c.api.is_none() && !c.cmd.starts_with('/') => {
                    out.push(format!("{os}: {kind} {}: parser api but no api path", c.id));
                }
                Ok(_) => {}
            }
            for extra in c.also.iter().chain(c.shadow.iter()) {
                match extra.parse::<Parser>() {
                    Err(e) => out.push(format!("{os}: {kind} {}: {e}", c.id)),
                    Ok(Parser::TextFsm(name)) => {
                        if let Some(dir) = templates {
                            if !dir.join(format!("{name}.textfsm")).exists() {
                                out.push(format!(
                                    "{os}: {kind} {}: template {name}.textfsm is not under {}",
                                    c.id,
                                    dir.display()
                                ));
                            }
                        }
                    }
                    Ok(_) => {}
                }
            }
            if c.feeds.is_empty() {
                out.push(format!("{os}: {kind} {}: feeds nothing", c.id));
            }
            for t in &c.feeds {
                if !TABLES.contains(&t.as_str()) {
                    out.push(format!("{os}: {kind} {}: {t:?} is not a table", c.id));
                }
            }
            // A placeholder over SSH must be filled by a foreach, or the device is
            // sent the braces. Live-path lookups are filled by the path
            // builder, API paths by the API collector.
            if kind == "command"
                && c.ssh_parser() != "api"
                && c.foreach.is_none()
                && c.cmd.contains('{')
            {
                out.push(format!("{os}: {kind} {}: {:?} has a placeholder but no foreach, so it would be sent with the braces in", c.id, c.cmd));
            }
            if let Some(f) = &c.foreach {
                if !FOREACH_KINDS.contains(&f.as_str()) {
                    out.push(format!(
                        "{os}: {kind} {}: foreach {f:?} is not {}",
                        c.id,
                        FOREACH_KINDS.join("|")
                    ));
                }
                if !c.cmd.contains(&format!("{{{f}}}"))
                    && !c.cmd.contains("{vr}")
                    && !c.cmd.contains("{ri}")
                    && !c.cmd.contains("{ctx}")
                    && f != "vdom"
                {
                    out.push(format!(
                        "{os}: {kind} {}: foreach {f} but the command has no {{{f}}} placeholder",
                        c.id
                    ));
                }
            }
            // What a device lists itself is listed by one command, asked
            // once, before the command that is asked for each.
            let listed = c
                .foreach
                .as_deref()
                .is_some_and(|f| LISTED_KINDS.contains(&f));
            match (&c.names_from, listed) {
                (Some(from), true) => match catalog.commands.iter().find(|o| &o.id == from) {
                    None => out.push(format!(
                        "{os}: {kind} {}: names_from {from:?} is no command of this catalog",
                        c.id
                    )),
                    Some(o) if o.foreach.is_some() || o.id == c.id => out.push(format!(
                        "{os}: {kind} {}: names_from {from:?} is itself asked once for each of something",
                        c.id
                    )),
                    Some(_) => {}
                },
                (None, true) => out.push(format!(
                    "{os}: {kind} {}: foreach {} needs names_from, the command whose reply lists them",
                    c.id,
                    c.foreach.as_deref().unwrap_or_default()
                )),
                (Some(_), false) => out.push(format!(
                    "{os}: {kind} {}: names_from without a foreach over what a device lists ({})",
                    c.id,
                    LISTED_KINDS.join("|")
                )),
                (None, false) => {}
            }
            if c.verified == crate::schema::Verified::Unverified
                && c.parser != "none"
                && kind == "command"
            {
                out.push(format!(
                    "{os}: {kind} {}: unverified yet claims parser {}",
                    c.id, c.parser
                ));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn repo() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    /// The routing matrix. Every OS that can route feeds what the
    /// path builder reads — routes, addresses, ARP, interfaces — and every
    /// OS that can do a thing feeds that thing's table: VRFs, FHRP, policy
    /// routes, a firewall's zones, policy, NAT and objects. A catalog with a
    /// hole here is a device the path cannot be traced through.
    #[test]
    fn every_routing_os_feeds_what_the_path_builder_reads() {
        let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
        let mut holes = Vec::new();
        for c in &catalogs {
            if c.commands.is_empty() {
                continue; // a phase-2 shell with nothing yet
            }
            // A kernel's routes (`fib`) are a Linux box's routing table.
            let feeds = |t: &str| {
                c.commands.iter().any(|cmd| {
                    cmd.feeds
                        .iter()
                        .any(|f| f == t || (t == "route" && f == "fib"))
                })
            };
            let roles: BTreeSet<&str> = c
                .role_hint
                .iter()
                .map(|r| r.role.as_str())
                .chain(c.role_defaults.keys().map(String::as_str))
                .collect();
            let flags: BTreeSet<&str> = c
                .caps_probe
                .iter()
                .flat_map(|p| p.flags.keys().map(String::as_str))
                .chain(c.role_defaults.values().flatten().map(String::as_str))
                .collect();
            let routes = roles
                .iter()
                .any(|r| matches!(*r, "router" | "l3_switch" | "firewall"))
                || flags.contains("routing");
            let mut need: Vec<&str> = Vec::new();
            if routes {
                need.extend(["route", "ip_address", "arp", "interface"]);
            }
            if flags.contains("vrf") {
                need.push("vrf");
            }
            if flags.contains("fhrp") {
                need.push("fhrp");
            }
            if flags.contains("pbr") {
                need.push("policy_route");
            }
            if roles.contains("firewall") {
                need.extend(["fw_policy", "fw_zone", "nat_rule", "fw_object"]);
            }
            for t in need {
                if !feeds(t) {
                    holes.push(format!("{}: nothing feeds {t}", c.os));
                }
            }
        }
        // The holes still open, each owned by a roadmap item; a new hole
        // fails here, and a closed one must be struck from this list.
        let known: BTreeSet<&str> = [
            "cisco_iosxr: nothing feeds policy_route", // ABF
        ]
        .into_iter()
        .collect();
        let new: Vec<&String> = holes
            .iter()
            .filter(|h| !known.contains(h.as_str()))
            .collect();
        assert!(
            new.is_empty(),
            "{} new holes in the routing matrix:\n{}",
            new.len(),
            new.iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        );
        let closed: Vec<&&str> = known
            .iter()
            .filter(|k| !holes.iter().any(|h| h == *k))
            .collect();
        assert!(
            closed.is_empty(),
            "closed since, strike them from the list: {closed:?}"
        );
    }

    /// An IOS device whose route-maps are read is asked where it applies
    /// them as well: that no interface applies one is an answer.
    #[test]
    fn ios_is_asked_where_a_route_map_is_applied_wherever_it_is_asked_for_them() {
        let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
        let ios = catalogs.iter().find(|c| c.os == "cisco_ios").unwrap();
        let gate = |id: &str| &ios.commands.iter().find(|c| c.id == id).unwrap().gate;
        assert_eq!(gate("show_ip_policy"), gate("show_route_map"));
    }

    #[test]
    fn every_checked_in_catalog_loads_and_has_no_problems() {
        let dir = repo().join("resources/catalog");
        let catalogs = load_dir(&dir).unwrap_or_else(|e| panic!("{e}"));
        assert!(catalogs.len() >= 12, "{} catalogs", catalogs.len());
        let templates = repo().join("resources/templates/ntc");
        let mut all = Vec::new();
        for c in &catalogs {
            all.extend(problems(c, Some(&templates)));
        }
        assert!(
            all.is_empty(),
            "{} problems:\n{}",
            all.len(),
            all.join("\n")
        );
    }

    /// NX-OS and IOS XR read one word after `| include` or `| section`,
    /// and a `|` in it as the next pipe: a virtual Nexus 9300v on 10.4(8)
    /// answered `show run | include ^ip route |^route-map|…` with `% Invalid
    /// command at '^' marker.`, and a virtual XRv 9000 on 7.2.2 its own
    /// probe with `% Invalid input detected at '^' marker.`, so the routing
    /// probes set no flag. A pattern with a blank or an alternation is
    /// quoted, as both take it.
    #[test]
    fn an_nxos_or_iosxr_filter_pattern_is_one_word_or_quoted() {
        let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
        for os in ["cisco_nxos", "cisco_iosxr"] {
            let nxos = catalogs.iter().find(|c| c.os == os).unwrap();
            let cmds = nxos
                .caps_probe
                .iter()
                .map(|p| p.cmd.as_str())
                .chain(nxos.commands.iter().map(|c| c.cmd.as_str()))
                .chain(nxos.live_path.iter().map(|c| c.cmd.as_str()));
            for cmd in cmds {
                let Some((_, filter)) = cmd.split_once(" | ") else {
                    continue;
                };
                let Some((verb, pattern)) = filter.split_once(' ') else {
                    continue;
                };
                if !["include", "exclude", "section", "begin", "grep", "egrep"].contains(&verb) {
                    continue;
                }
                let quoted =
                    pattern.len() > 1 && pattern.starts_with('"') && pattern.ends_with('"');
                assert!(
                    quoted || !pattern.contains([' ', '|']),
                    "{os}: {cmd}: one word after `{verb}`"
                );
            }
        }
    }

    /// Every OS writes out whether its session has met a device, and only
    /// an OS whose session has (a lab's) says so; every other is
    /// unverified.
    #[test]
    fn only_a_met_os_says_its_session_is_verified() {
        // ASAv 9.24(1), both units of a failover pair.
        const MET: [&str; 1] = ["cisco_asa"];
        let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
        for c in &catalogs {
            let met = MET.contains(&c.os.as_str());
            assert_eq!(
                c.session_verified.as_deref(),
                Some(if met { "lab" } else { "unverified" }),
                "{}: session_verified is written out",
                c.os
            );
            assert_eq!(c.rust_session_met_hardware(), met, "{}", c.os);
        }
    }

    /// A catalog that says nothing is unverified; the key takes only its
    /// own words, and is not the commands' `verified:` (which has `docs`
    /// as well). The keys that named an engine are no longer part of a
    /// catalog: one that still carries either is refused when it is read.
    #[test]
    fn the_session_s_verification_takes_only_its_own_words() {
        let base = "vendor: X\nos: x_os\nname: X\nphase: 2\nsession: {}\n";
        let quiet: Catalog = serde_yaml_ng::from_str(base).unwrap();
        assert!(!quiet.rust_session_met_hardware());
        assert!(
            problems(&quiet, None).is_empty(),
            "{:?}",
            problems(&quiet, None)
        );
        let met: Catalog =
            serde_yaml_ng::from_str(&format!("{base}session_verified: lab\n")).unwrap();
        assert!(met.rust_session_met_hardware());
        assert!(
            problems(&met, None).is_empty(),
            "{:?}",
            problems(&met, None)
        );
        for word in ["docs", "verified", "simulator"] {
            let bad: Catalog =
                serde_yaml_ng::from_str(&format!("{base}session_verified: {word}\n")).unwrap();
            let found = problems(&bad, None);
            assert!(
                found
                    .iter()
                    .any(|p| p.contains("session_verified") && p.contains(word)),
                "session_verified: {word} is refused: {found:?}"
            );
            assert!(!bad.rust_session_met_hardware());
        }
        for gone in ["session_engine: rust", "parser_engine: rust"] {
            assert!(
                serde_yaml_ng::from_str::<Catalog>(&format!("{base}{gone}\n")).is_err(),
                "{gone} is not a key of a catalog"
            );
        }
    }

    #[test]
    fn the_phase_one_platforms_are_all_present_with_a_fingerprint() {
        let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
        for os in [
            "cisco_ios",
            "cisco_nxos",
            "cisco_iosxr",
            "arista_eos",
            "juniper_junos",
            "fortios",
            "panos",
            "aoscx",
            "aoss",
            "cisco_asa",
            "cisco_wlc_aireos",
        ] {
            let c = catalogs
                .iter()
                .find(|c| c.os == os)
                .unwrap_or_else(|| panic!("no catalog for {os}"));
            assert_eq!(c.phase, 1, "{os} is a phase-1 platform");
            assert!(c.fingerprint.is_some(), "{os} has no fingerprint");
            assert!(!c.commands.is_empty(), "{os} has no commands");
        }
    }

    /// Meraki is read through its own Dashboard API client, never through
    /// a catalog: no catalog is for it, and an older copy's file is removed
    /// when an update is installed.
    #[test]
    fn no_catalog_is_for_meraki() {
        let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
        assert!(catalogs.iter().all(|c| c.os != "meraki"));
        assert!(!repo().join("resources/catalog/meraki.yaml").exists());
        let hooks = std::fs::read_to_string(repo().join("src-tauri/windows/hooks.nsh")).unwrap();
        assert!(
            hooks.contains(r#"Delete "$INSTDIR\catalog\meraki.yaml""#),
            "{hooks}"
        );
    }

    #[test]
    fn a_catalog_command_outside_the_allowlist_fails() {
        let text = r#"
vendor: T
os: t
name: T
phase: 1
session: {}
commands:
  - { id: bad, cmd: configure terminal, gate: always, parser: none, feeds: [device], verified: unverified }
"#;
        let c = load_str(text).unwrap();
        let p = problems(&c, None);
        assert!(
            p.iter().any(|m| m.contains("refused by the allowlist")),
            "{p:?}"
        );
    }

    /// A CLI reading of an API command is held to what any SSH command
    /// is: the allowlist, a parser that reads text, a command that is one.
    #[test]
    fn a_cli_parser_is_checked_as_an_ssh_command_is() {
        let text = r#"
vendor: T
os: t
name: T
phase: 1
session: {}
commands:
  - { id: ok, cmd: show firewall policy, gate: always, parser: api, api: /api/v2/cmdb/firewall/policy, cli_parser: 'reader:fortios_cli', feeds: [fw_policy], verified: docs }
  - { id: refused, cmd: config firewall policy, gate: always, parser: api, api: /api/v2/cmdb/firewall/policy, cli_parser: 'reader:fortios_cli', feeds: [fw_policy], verified: docs }
  - { id: not_api, cmd: show firewall policy, gate: always, parser: none, cli_parser: 'reader:fortios_cli', feeds: [fw_policy], verified: docs }
  - { id: api_again, cmd: show firewall address, gate: always, parser: api, api: /api/v2/cmdb/firewall/address, cli_parser: api, feeds: [fw_object], verified: docs }
  - { id: a_path, cmd: /api/v2/cmdb/firewall/vip, gate: always, parser: api, cli_parser: 'reader:fortios_cli', feeds: [nat_rule], verified: docs }
"#;
        let c = load_str(text).unwrap();
        let p = problems(&c, None);
        let about = |id: &str| p.iter().filter(|m| m.contains(id)).count();
        assert_eq!(about(" ok"), 0, "{p:?}");
        assert!(
            p.iter()
                .any(|m| m.contains("\"config firewall policy\" refused by the allowlist")),
            "{p:?}"
        );
        assert!(
            p.iter()
                .any(|m| m.contains("not_api: cli_parser on a command whose parser is not api")),
            "{p:?}"
        );
        assert!(
            p.iter().any(|m| m.contains("api_again: cli_parser is api")),
            "{p:?}"
        );
        assert!(
            p.iter()
                .any(|m| m.contains("a_path: cli_parser on a command that is no CLI command")),
            "{p:?}"
        );
    }

    /// A command asked once for each thing a device lists names the
    /// command that lists them, and only such a command names one.
    #[test]
    fn a_command_asked_for_each_listed_name_says_which_command_lists_them() {
        let text = r#"
vendor: T
os: t
name: T
phase: 1
session: {}
commands:
  - { id: list, cmd: get hardware nic, gate: always, parser: none, feeds: [interface], verified: docs }
  - { id: each, cmd: 'get hardware nic {nic}', gate: always, foreach: nic, names_from: list, parser: none, feeds: [interface], verified: docs }
  - { id: unlisted, cmd: 'get hardware nic {nic}', gate: always, foreach: nic, parser: none, feeds: [interface], verified: docs }
  - { id: nowhere, cmd: 'get hardware nic {nic}', gate: always, foreach: nic, names_from: absent, parser: none, feeds: [interface], verified: docs }
  - { id: circular, cmd: 'get hardware nic {nic}', gate: always, foreach: nic, names_from: each, parser: none, feeds: [interface], verified: docs }
  - { id: per_vrf, cmd: 'show ip route vrf {vrf}', gate: always, foreach: vrf, names_from: list, parser: none, feeds: [route], verified: docs }
  - { id: braces, cmd: get hardware nic, gate: always, foreach: nic, names_from: list, parser: none, feeds: [interface], verified: docs }
"#;
        let c = load_str(text).unwrap();
        let p = problems(&c, None);
        let about = |id: &str| -> Vec<&String> {
            p.iter()
                .filter(|m| m.contains(&format!(" {id}:")))
                .collect()
        };
        assert!(about("list").is_empty(), "{p:?}");
        assert!(about("each").is_empty(), "{p:?}");
        assert!(
            about("unlisted")
                .iter()
                .any(|m| m.contains("needs names_from")),
            "{p:?}"
        );
        assert!(
            about("nowhere")
                .iter()
                .any(|m| m.contains("is no command of this catalog")),
            "{p:?}"
        );
        assert!(
            about("circular")
                .iter()
                .any(|m| m.contains("is itself asked once for each")),
            "{p:?}"
        );
        assert!(
            about("per_vrf")
                .iter()
                .any(|m| m.contains("names_from without a foreach over what a device lists")),
            "{p:?}"
        );
        assert!(
            about("braces")
                .iter()
                .any(|m| m.contains("has no {nic} placeholder")),
            "{p:?}"
        );
    }

    #[test]
    fn a_typo_in_a_command_key_is_an_error_not_a_silence() {
        let text = r#"
vendor: T
os: t
name: T
phase: 1
session: {}
commands:
  - { id: x, cmd: show version, gate: always, parser: none, feeds: [device], verified: unverified, weigth: heavy }
"#;
        assert!(load_str(text).is_err());
    }

    #[test]
    fn unknown_tables_flags_and_parsers_are_named() {
        let text = r#"
vendor: T
os: t
name: T
phase: 1
session: {}
role_defaults: { switch: [switching, warp] }
caps_probe:
  - { id: p, cmd: show feature, flags: { ospf: '^ospf', hyperdrive: 'x' }, timeout: 30 }
commands:
  - { id: a, cmd: show version, gate: always, parser: magic, feeds: [device], verified: docs }
  - { id: b, cmd: show version, gate: always, parser: json, feeds: [devices], verified: docs }
  - { id: c, cmd: show version, gate: cap.x &&, parser: json, feeds: [device], verified: docs }
  - { id: d, cmd: show version, gate: always, parser: json, feeds: [link, l3_adjacency], verified: docs }
"#;
        let c = load_str(text).unwrap();
        let p = problems(&c, None).join("\n");
        assert!(p.contains("\"warp\" is not a capability flag"), "{p}");
        assert!(p.contains("\"hyperdrive\" is not a capability flag"), "{p}");
        assert!(p.contains("\"magic\" is not a parser"), "{p}");
        assert!(p.contains("\"devices\" is not a table"), "{p}");
        // The builder writes `link` and `l3_adjacency`; a command
        // feeding either would have its rows dropped by the store.
        assert!(p.contains("\"link\" is not a table"), "{p}");
        assert!(p.contains("\"l3_adjacency\" is not a table"), "{p}");
        assert!(p.contains("expected a term"), "{p}");
    }
}
