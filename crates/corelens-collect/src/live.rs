//! Live mode: one device asked about one flow, with its catalog's
//! `live_path` commands — `show ip route {dst}`, `show ip cef exact-route
//! {src} {dst}`, `get router info routing-table details {dst}`, `test
//! routing fib-lookup …` and the rest. The placeholders are filled from the
//! modeled hop; a command whose placeholders cannot all be filled, or whose
//! values would not be safe on a command line, is skipped with the reason.
//! Every command still leaves through `session::guarded_run`, whose
//! read-only guard is the same as for a collection, and every reply is scrubbed.

use std::collections::BTreeMap;

use corelens_catalog::{Catalog, Command, Step};
use serde::Serialize;
use serde_json::Value;

use crate::run::{session_parser, settle, CommandOutcome, RunOptions, Target};
use crate::scrub::scrub;
use crate::session::{guarded_run, Auth, CollectorSession, ENGINE_FAILED};

/// What the device said to one command, or why it was not asked.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LiveAnswer {
    pub id: String,
    /// The command as sent, or as it would have been.
    pub command: String,
    /// `ok`, `unsupported`, `timeout`, `parse_error`, … or `skipped`.
    pub status: String,
    pub rows: Vec<Value>,
    /// The reply, scrubbed.
    pub raw: String,
    pub reason: Option<String>,
    /// The catalog's `verified` for this command: `lab`, `docs` or `unverified`.
    pub verified: String,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LiveRun {
    pub host: String,
    pub answers: Vec<LiveAnswer>,
    pub host_key: Option<String>,
    pub host_key_first_seen: bool,
    /// Why nothing was asked: `auth`, `host_key`, `timeout`, `engine`, …
    pub failure: Option<String>,
    pub log: Vec<String>,
}

impl LiveRun {
    /// Whether the device refused the login, or the secret its privileged
    /// level asks for.
    pub fn login_refused(&self) -> bool {
        self.failure
            .as_deref()
            .is_some_and(crate::failure::login_refused)
    }
}

/// A value fit for a command line: an address, a name, an interface.
fn safe(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 64
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '/' | '-'))
}

/// The placeholders a command names.
pub fn placeholders(cmd: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = cmd;
    while let Some(i) = rest.find('{') {
        let Some(j) = rest[i..].find('}') else { break };
        out.push(rest[i + 1..i + j].to_string());
        rest = &rest[i + j + 1..];
    }
    out
}

/// What a placeholder stands for, in words.
fn stands_for(name: &str) -> String {
    match name {
        "dst" => "the destination",
        "src" => "the source",
        "nh" => "the next hop",
        "mac" => "the next hop's MAC",
        "vrf" | "ri" | "vr" => "the VRF",
        "in_if" => "the interface it arrives on",
        "if" | "p" => "the interface it leaves by",
        "proto" => "the protocol",
        "sport" | "sp" => "the source port",
        "dport" | "dp" => "the destination port",
        "z1" => "the zone it comes from",
        "z2" => "the zone it goes to",
        other => return other.replace('_', " "),
    }
    .to_string()
}

/// A command that is not sent, as a person reads it: with what the trace
/// gives filled in, and what it does not named in words.
fn unsent(cmd: &str, vars: &BTreeMap<String, String>) -> String {
    placeholders(cmd).iter().fold(cmd.to_string(), |out, n| {
        let v = vars
            .get(n)
            .filter(|v| safe(v))
            .cloned()
            .unwrap_or_else(|| format!("({})", stands_for(n)));
        out.replace(&format!("{{{n}}}"), &v)
    })
}

/// Reads a routing table, so in a VRF it must be told which one.
fn table_bound(cmd: &str) -> bool {
    let l = cmd.to_ascii_lowercase();
    ["route", "cef", "arp", "fib", "hash"]
        .iter()
        .any(|w| l.contains(w))
}

/// The command as it will be sent, or why it will not be.
pub fn fill(c: &Command, vars: &BTreeMap<String, String>) -> Result<String, String> {
    let lower = c.cmd.trim().to_ascii_lowercase();
    if lower.starts_with("traceroute") || lower.starts_with("execute traceroute") {
        return Err("a traceroute is the verify step, taken from the source device".into());
    }
    if c.api.is_some() {
        return Err(
            "answered only over the device's API, which a live check does not use yet".into(),
        );
    }
    let names = placeholders(&c.cmd);
    // An IPv4 command is not asked about an IPv6 destination, nor the reverse.
    if let Some(dst) = vars
        .get("dst")
        .and_then(|d| d.parse::<std::net::IpAddr>().ok())
    {
        let words: Vec<&str> = lower.split_whitespace().collect();
        let says_v6 = words
            .iter()
            .any(|w| w.starts_with("ipv6") || *w == "inet6.0" || w.ends_with(".inet6.0"));
        let says_v4 = words.contains(&"ip");
        if dst.is_ipv6() && says_v4 && !says_v6 {
            return Err("an IPv4 command, and the destination is IPv6".into());
        }
        if dst.is_ipv4() && says_v6 {
            return Err("an IPv6 command, and the destination is IPv4".into());
        }
    }
    let vrf = vars.get("vrf").map(String::as_str).unwrap_or("default");
    let in_vrf = vrf != "default";
    let names_vrf = names.iter().any(|n| n == "vrf" || n == "ri");
    if in_vrf && table_bound(&c.cmd) && !names_vrf && !names.iter().any(|n| n == "vr") {
        return Err(format!(
            "reads the global table, and this hop is in VRF {vrf}"
        ));
    }
    if !in_vrf && names_vrf {
        return Err("asks about a VRF, and this hop is in the global table".into());
    }
    let mut out = c.cmd.clone();
    for n in &names {
        let value = match n.as_str() {
            "ri" | "vrf" => Some(vrf.to_string()),
            other => vars.get(other).cloned(),
        };
        let Some(v) = value.filter(|v| !v.is_empty()) else {
            return Err(format!(
                "needs {}, which the trace does not give",
                stands_for(n)
            ));
        };
        if !safe(&v) {
            return Err(format!(
                "the value for {} is not safe on a command line",
                stands_for(n)
            ));
        }
        out = out.replace(&format!("{{{n}}}"), &v);
    }
    Ok(out)
}

fn step_of(catalog: &Catalog, c: &Command, cmd: String) -> Step {
    Step {
        id: c.id.clone(),
        // A structured command carries the OS's suffix.
        cmd: corelens_catalog::plan::send_as(catalog, &c.parser, cmd),
        gate: c.gate.clone(),
        because: vec![],
        parser: c.parser.clone(),
        feeds: c.feeds.clone(),
        weight: c.weight(),
        timeout: c.timeout(),
        verified: c.verified,
        context: None,
        scope: None,
    }
}

fn verified_word(c: &Command) -> String {
    serde_json::to_value(c.verified)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// Ask one device. One login, as for a collection (never cycled); the OS is
/// known from the collection, so there is no fingerprint pass, except the
/// catalog's probe alone where the OS comes in forms with sessions of their
/// own (an FTD under the ASA catalog), to learn which. `context` is
/// the VDOM, security context or vsys to ask inside, entered the
/// way the collection enters it, with the catalog's own commands.
pub async fn ask<S: CollectorSession>(
    conn: &mut S,
    catalog: &Catalog,
    target: &Target,
    auth: &Auth,
    options: &RunOptions,
    vars: &BTreeMap<String, String>,
    context: Option<(String, String)>,
) -> LiveRun {
    let mut run = LiveRun {
        host: target.host.clone(),
        ..Default::default()
    };
    let mut planned: Vec<(Step, String)> = Vec::new();
    for c in &catalog.live_path {
        match fill(c, vars) {
            Ok(cmd) => planned.push((step_of(catalog, c, cmd), verified_word(c))),
            Err(reason) => run.answers.push(LiveAnswer {
                id: c.id.clone(),
                command: unsent(&c.cmd, vars),
                status: "skipped".into(),
                rows: vec![],
                raw: String::new(),
                reason: Some(reason),
                verified: verified_word(c),
            }),
        }
    }
    if planned.is_empty() {
        return run;
    }
    let session = format!("live-{}", target.host);
    // A catalog whose OS comes in forms with sessions of their own (an FTD
    // under the ASA catalog) opens the one the device's answer to its
    // fingerprint probe names, read first on a session of its own; any
    // other opens its own.
    let mut known = target.known_host_key.clone();
    let (session_os, spec) = if catalog.session.variants.is_empty() {
        catalog.session_spec_as(target.os_hint.as_deref().unwrap_or(&catalog.os))
    } else {
        let mut form = crate::run::DeviceRun {
            host: target.host.clone(),
            ..Default::default()
        };
        let found = crate::run::fingerprint(
            conn,
            std::slice::from_ref(catalog),
            target,
            auth,
            options,
            None,
            &mut form,
        )
        .await;
        run.log.append(&mut form.log);
        if let Some(k) = form.host_key {
            run.host_key = Some(k.clone());
            run.host_key_first_seen = form.host_key_first_seen;
            known = known.or(Some(k));
        }
        match found {
            Ok(Some(id)) => catalog.session_spec_for(&id.answer),
            Ok(None) => catalog.session_spec_as(target.os_hint.as_deref().unwrap_or(&catalog.os)),
            Err(failure) => {
                run.failure = Some(failure);
                return run;
            }
        }
    };
    let opened = match conn
        .open(
            &session,
            &target.host,
            target.port,
            &session_os,
            auth,
            &spec,
            options.connect_ms,
            options.auth_ms,
            known.as_deref(),
            "ssh",
            &[],
        )
        .await
    {
        Ok(r) => r,
        Err(e) => {
            run.failure = Some(ENGINE_FAILED.into());
            run.log.push(e.to_string());
            return run;
        }
    };
    if let Some(k) = opened.extra.get("host_key").and_then(Value::as_str) {
        run.host_key = Some(k.to_string());
        run.host_key_first_seen = target.known_host_key.is_none();
    }
    if opened.status != "ok" {
        run.failure = Some(crate::failure::of_open(&opened));
        run.log.push(opened.error.clone().unwrap_or_default());
        return run;
    }
    if let Some((kind, name)) = &context {
        match conn.switch(&session, kind, Some(name)).await {
            Ok(r) if r.status == "ok" => run.log.push(format!("asked inside {kind} {name}")),
            Ok(r) => {
                run.failure = Some("context".into());
                run.log.push(format!(
                    "could not enter {kind} {name}: {}",
                    r.error.unwrap_or_default()
                ));
                let _ = conn.close(&session).await;
                return run;
            }
            Err(e) => {
                run.failure = Some(ENGINE_FAILED.into());
                run.log.push(e.to_string());
                return run;
            }
        }
    }
    for (step, verified) in planned {
        let also: Vec<String> = catalog
            .live_path
            .iter()
            .find(|c| c.id == step.id)
            .map(|c| c.also.clone())
            .unwrap_or_default();
        let parser = session_parser(&step, options);
        let reply = match guarded_run(
            conn,
            &session,
            &step.cmd,
            &parser,
            &also,
            u64::from(step.timeout) * 1000,
        )
        .await
        {
            Ok(r) => r,
            Err(e) => {
                run.failure = Some(ENGINE_FAILED.into());
                run.log.push(e.to_string());
                break;
            }
        };
        let mut outcome: CommandOutcome = reply.into();
        settle(&mut outcome, &step, &also, options);
        run.answers.push(LiveAnswer {
            id: step.id.clone(),
            command: step.cmd.clone(),
            status: outcome.status.clone(),
            rows: outcome.rows,
            raw: scrub(&outcome.raw),
            reason: outcome.error,
            verified,
        });
    }
    if let Some((kind, _)) = &context {
        let _ = conn.switch(&session, kind, None).await;
    }
    let _ = conn.close(&session).await;
    run
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A catalog command, from the fields a catalog entry must have.
    fn cmd(id: &str, c: &str) -> Command {
        serde_json::from_value(serde_json::json!({"id": id, "cmd": c, "gate": "always", "parser": "none", "feeds": ["path_probe"], "verified": "unverified"})).unwrap()
    }

    fn vars(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn placeholders_are_filled_from_the_hop() {
        let v = vars(&[
            ("dst", "203.0.113.5"),
            ("src", "192.0.2.10"),
            ("vrf", "default"),
        ]);
        assert_eq!(
            fill(&cmd("a", "show ip route {dst}"), &v).unwrap(),
            "show ip route 203.0.113.5"
        );
        assert_eq!(
            fill(&cmd("b", "show ip cef exact-route {src} {dst}"), &v).unwrap(),
            "show ip cef exact-route 192.0.2.10 203.0.113.5"
        );
    }

    #[test]
    fn a_vrf_hop_asks_the_vrf_command_and_skips_the_global_one() {
        let v = vars(&[("dst", "203.0.113.5"), ("vrf", "BLUE")]);
        assert_eq!(
            fill(&cmd("a", "show ip route vrf {vrf} {dst}"), &v).unwrap(),
            "show ip route vrf BLUE 203.0.113.5"
        );
        assert!(fill(&cmd("b", "show ip route {dst}"), &v)
            .unwrap_err()
            .contains("global table"));
        let g = vars(&[("dst", "203.0.113.5"), ("vrf", "default")]);
        assert!(fill(&cmd("c", "show ip route vrf {vrf} {dst}"), &g).is_err());
        // PAN-OS's virtual router is named even when it is the default one.
        assert_eq!(
            fill(
                &cmd("d", "test routing fib-lookup virtual-router {vr} ip {dst}"),
                &vars(&[("dst", "203.0.113.5"), ("vr", "default")])
            )
            .unwrap(),
            "test routing fib-lookup virtual-router default ip 203.0.113.5"
        );
    }

    #[test]
    fn an_ipv6_hop_is_not_asked_ipv4_commands_nor_the_reverse() {
        let v6 = vars(&[("dst", "2001:db8:b::10"), ("vrf", "default")]);
        assert!(fill(&cmd("a", "show ip route {dst}"), &v6)
            .unwrap_err()
            .contains("IPv6"));
        assert_eq!(
            fill(&cmd("b", "show ipv6 route {dst}"), &v6).unwrap(),
            "show ipv6 route 2001:db8:b::10"
        );
        assert_eq!(
            fill(
                &cmd("c", "get router info routing-table details {dst}"),
                &v6
            )
            .unwrap(),
            "get router info routing-table details 2001:db8:b::10"
        );
        let v4 = vars(&[("dst", "203.0.113.5"), ("vrf", "default")]);
        assert!(fill(&cmd("d", "show ipv6 route {dst}"), &v4).is_err());
    }

    #[test]
    fn what_cannot_be_filled_or_is_unsafe_is_skipped_with_the_reason() {
        let v = vars(&[("dst", "203.0.113.5"), ("in_if", "Gi0/1; reload")]);
        assert!(fill(
            &cmd(
                "a",
                "packet-tracer input {in_if} {proto} {src} {sport} {dst} {dport}"
            ),
            &v
        )
        .is_err());
        assert!(fill(&cmd("b", "show ip arp {nh}"), &v)
            .unwrap_err()
            .contains("needs the next hop"));
        // What was not sent is shown as a command, no placeholder in it.
        assert_eq!(unsent("show ip arp {nh}", &v), "show ip arp (the next hop)");
        assert_eq!(
            unsent("traceroute {dst} source {src}", &v),
            "traceroute 203.0.113.5 source (the source)"
        );
        let bad = vars(&[("nh", "192.0.2.1 | include x")]);
        assert!(fill(&cmd("c", "show ip arp {nh}"), &bad)
            .unwrap_err()
            .contains("not safe"));
        assert!(fill(&cmd("d", "traceroute {dst} source {src}"), &v)
            .unwrap_err()
            .contains("verify"));
    }
}
