//! Where a path modeled over a collection run stops before the far end, why,
//! and the answers of that run which say so.

use std::net::IpAddr;

use corelens_diagnose::model::{Cite, EndKind, PathEnd};
use corelens_diagnose::report::when;
use corelens_path::model::{vrf_name, Box_};
use corelens_path::walk::{Ending, Hop, Path};
use corelens_path::Net;

use crate::collection_db as cdb;
use crate::commands::AppState;
use crate::vault_commands::db_err;

/// A collection run's command log, for what a path was read from to cite.
pub(super) struct Replies {
    run: String,
    started_ms: i64,
    /// The run's devices, as (the address it was collected at, its id).
    devices: Vec<(String, String)>,
    log: Vec<cdb::LogEntry>,
}

impl Replies {
    pub(super) fn of(state: &AppState, run: &str, started_ms: i64) -> Result<Replies, String> {
        let conn = state.db.lock().map_err(db_err)?;
        Ok(Replies {
            run: run.into(),
            started_ms,
            devices: cdb::list_devices(&conn, run)
                .map_err(db_err)?
                .into_iter()
                .map(|d| (d.host, d.device_id))
                .collect(),
            log: cdb::list_log(&conn, run, None).map_err(db_err)?,
        })
    }

    /// The commands of a device the run logged, in the order they were sent.
    fn sent_to<'a>(&'a self, b: &'a Box_) -> impl Iterator<Item = &'a cdb::LogEntry> {
        self.log.iter().filter(|e| {
            self.devices
                .iter()
                .any(|(host, id)| *host == b.host && *id == e.device_id)
        })
    }

    fn cite(&self, device: &str, command: &str, at: Option<i64>) -> Cite {
        Cite {
            device: device.into(),
            command: command.into(),
            at_ms: at.unwrap_or(self.started_ms),
            run: self.run.clone(),
            collected: true,
            ..Default::default()
        }
    }

    /// The reply to a catalog step. One sent once per VRF is the one of
    /// `vrf`, where the log says which that was.
    fn step(&self, b: &Box_, device: &str, step: &str, vrf: &str) -> Cite {
        let step = step.strip_prefix("fib:").unwrap_or(step);
        let sent: Vec<&cdb::LogEntry> = self.sent_to(b).filter(|e| e.step_id == step).collect();
        let entry = sent
            .iter()
            .find(|e| e.status == "ok" && vrf_name(e.context_name.as_deref()) == vrf)
            .or_else(|| sent.iter().find(|e| e.status == "ok"))
            .or(sent.first());
        match entry {
            Some(e) => self.cite(device, &e.cmd, e.ran_at),
            // Imported replies: no log line stands behind them.
            None => self.cite(device, step, None),
        }
    }

    /// The commands that fill one of `tables` and were sent, answered or
    /// (`answered` false) not; those of `vrf` where some are sent per VRF.
    fn feeding(
        &self,
        b: &Box_,
        device: &str,
        tables: &[&str],
        vrf: Option<&str>,
        answered: bool,
    ) -> Vec<Cite> {
        let all: Vec<&cdb::LogEntry> = self
            .sent_to(b)
            .filter(|e| {
                (e.status == "ok") == answered
                    && e.ran_at.is_some()
                    && e.feeds.iter().any(|f| tables.contains(&f.as_str()))
            })
            .collect();
        let of_vrf: Vec<&cdb::LogEntry> = all
            .iter()
            .copied()
            .filter(|e| vrf.is_some_and(|v| vrf_name(e.context_name.as_deref()) == v))
            .collect();
        let mut out: Vec<Cite> = Vec::new();
        for e in if of_vrf.is_empty() { all } else { of_vrf } {
            let c = self.cite(device, &e.cmd, e.ran_at);
            if !out.contains(&c) {
                out.push(c);
            }
        }
        out
    }
}

/// `text` with each device named as the project names it: `names` is (the
/// collected name, the project's).
fn renamed(text: &str, names: &[(String, String)]) -> String {
    let part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '-' || c == '_');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut before: Option<char> = None;
    while let Some(c) = rest.chars().next() {
        let hit = names
            .iter()
            .filter(|(from, to)| !from.is_empty() && from != to && rest.starts_with(from.as_str()))
            .filter(|(from, _)| {
                let mut after = rest[from.len()..].chars();
                let next = after.next();
                // `SW1.` ends a sentence; `SW1.example` is another name.
                !part(before) && !part(next) && !(next == Some('.') && part(after.next()))
            })
            .max_by_key(|(from, _)| from.len());
        match hit {
            Some((from, to)) => {
                out.push_str(to);
                before = from.chars().last();
                rest = &rest[from.len()..];
            }
            None => {
                out.push(c);
                before = Some(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out
}

/// The route a hop sent the packet by, in words.
fn route_of(hop: &Hop, collected_ms: i64) -> Option<String> {
    let m = hop.matched.as_ref()?;
    let to = m
        .next_hop
        .as_deref()
        .or(hop.out_interface.as_deref())
        .unwrap_or("nothing");
    Some(format!(
        "{}{} goes to {to} in its {} table, as collected {}",
        m.prefix,
        if m.protocol.trim().is_empty() {
            String::new()
        } else {
            format!(" ({})", m.protocol.trim())
        },
        m.table,
        when(collected_ms)
    ))
}

/// Whether a device held a table for the hop's VRF and no route in it to
/// where the packet goes.
fn no_route(b: &Box_, hop: &Hop) -> bool {
    let Ok(dst) = hop.dst.parse::<IpAddr>() else {
        return false;
    };
    let mut of_vrf = b
        .routes
        .iter()
        .chain(&b.fib)
        .filter(|r| r.vrf == hop.vrf)
        .peekable();
    of_vrf.peek().is_some() && !of_vrf.any(|r| r.net.contains(dst))
}

/// Why a modeled path stops before the far end, with the route or rule it
/// was read from and the replies those stand in; `None` for one that
/// arrives. Every device is named by `name`.
pub(super) fn end_of(
    path: &Path,
    net: &Net,
    replies: &Replies,
    name: &dyn Fn(&str) -> String,
) -> Option<PathEnd> {
    let last = path.hops.last()?;
    let sentence = |s: &str| s.trim().trim_end_matches('.').to_string();
    let of = |device: &str| net.find_box(device).map(|b| &net.boxes[b]);
    let at_ms = replies.started_ms;
    let (at, kind, why) = match &path.ending {
        Ending::Delivered { .. } => return None,
        Ending::Dropped { at, reason } => (
            Some(at),
            // A route that was followed and dropped the packet is a null
            // route; without one, the device had none or its port was down.
            if last.matched.is_some() || of(at).is_some_and(|b| no_route(b, last)) {
                EndKind::NoRoute
            } else {
                EndKind::Dropped
            },
            sentence(reason),
        ),
        Ending::Denied { at, policy } => (
            Some(at),
            EndKind::Dropped,
            match policy {
                Some(p) => format!("its policy {p} denies the flow"),
                None => "its policy denies the flow".into(),
            },
        ),
        Ending::Loop { at } => (
            Some(at),
            EndKind::Dropped,
            format!("the packet comes back to {at}, which it had already passed: a routing loop"),
        ),
        Ending::Unmanaged {
            at, next_hop, name, ..
        } => (
            Some(at),
            EndKind::Unknown,
            match name {
                Some(n) => {
                    format!("it hands the packet to {next_hop} ({n}), which was not collected")
                }
                None => format!("it hands the packet to {next_hop}, which was not collected"),
            },
        ),
        Ending::Insufficient { at, reason } => (at.as_ref(), EndKind::Unknown, sentence(reason)),
    };
    let device = at.unwrap_or(&last.device).clone();
    let mut evidence: Vec<String> = Vec::new();
    let mut cites: Vec<Cite> = Vec::new();
    let mut add = |more: Vec<Cite>| {
        for c in more {
            if !cites.contains(&c) {
                cites.push(c);
            }
        }
    };
    // The route each of these hops sent the packet by. A loop is every
    // route in it, from the device the packet comes back to; anything else
    // is the last hop's.
    let around: &[Hop] = if matches!(path.ending, Ending::Loop { .. }) {
        let from = path.hops.iter().position(|h| h.device == device);
        &path.hops[from.unwrap_or(path.hops.len() - 1)..]
    } else {
        std::slice::from_ref(last)
    };
    for h in around {
        let (Some(said), Some(b)) = (route_of(h, at_ms), of(&h.device)) else {
            continue;
        };
        evidence.push(if around.len() > 1 {
            format!("{}: {said}", h.device)
        } else {
            said
        });
        let step = h.matched.as_ref().map(|m| m.command.as_str());
        add(step
            .map(|s| vec![replies.step(b, &name(&h.device), s, &h.vrf)])
            .unwrap_or_default());
    }
    if let Some(b) = of(&device) {
        let shown = name(&device);
        match &path.ending {
            // The rule comes before the route the packet would have gone by.
            Ending::Denied { .. } => {
                let mut rule = Vec::new();
                if let Some(fw) = &last.firewall {
                    evidence.insert(
                        0,
                        format!("{}, as collected {}", sentence(&fw.reason), when(at_ms)),
                    );
                    rule = fw
                        .commands
                        .iter()
                        .map(|s| replies.step(b, &shown, s, &last.vrf))
                        .collect();
                }
                if rule.is_empty() {
                    rule = replies.feeding(b, &shown, &["fw_policy"], None, true);
                }
                rule.append(&mut cites);
                cites = rule;
            }
            Ending::Unmanaged { .. } if last.next_hop_mac.is_some() => {
                add(replies.feeding(b, &shown, &["arp"], Some(&last.vrf), true));
            }
            // No route was matched: the table that was asked for one, the
            // refusals where none came, or what was read of its interfaces.
            _ if evidence.is_empty() => {
                let table = if b.fib.iter().any(|r| r.vrf == last.vrf) {
                    "fib"
                } else {
                    "route"
                };
                let vrf = Some(last.vrf.as_str());
                let held = b.routes.iter().chain(&b.fib).any(|r| r.vrf == last.vrf);
                let mut found = if held {
                    replies.feeding(b, &shown, &[table], vrf, true)
                } else {
                    replies.feeding(b, &shown, &["route", "fib"], vrf, false)
                };
                if found.is_empty() {
                    found = replies.feeding(b, &shown, &["ip_address", "interface"], None, true);
                }
                add(found);
                evidence.push(format!("As collected {}", when(at_ms)));
            }
            _ => {}
        }
    }
    let names: Vec<(String, String)> = path
        .hops
        .iter()
        .map(|h| &h.device)
        .chain([&device])
        .map(|d| (d.clone(), name(d)))
        .collect();
    Some(PathEnd {
        device: name(&device),
        kind,
        why: renamed(&why, &names),
        evidence: evidence.iter().map(|e| renamed(e, &names)).collect(),
        cites,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use corelens_path::firewall::{FwVerdict, Verdict};
    use corelens_path::walk::{Decision, Matched};

    #[test]
    fn a_device_is_named_as_the_project_names_it_and_no_other_word_is_touched() {
        let names = [
            ("SW1".to_string(), "Floor 1 switch".to_string()),
            ("SW1-B".to_string(), "Floor 1 spare".to_string()),
        ];
        assert_eq!(
            renamed("SW1 has no route to 192.0.2.9 in SW1.", &names),
            "Floor 1 switch has no route to 192.0.2.9 in Floor 1 switch."
        );
        assert_eq!(
            renamed("SW1-B, SW10, XSW1 and SW1.example", &names),
            "Floor 1 spare, SW10, XSW1 and SW1.example"
        );
    }

    /// Two routers collected, each asked for its routes in the global table
    /// and in a VRF; the first for its firewall policy too.
    fn collected() -> (Net, Replies) {
        let router = |name: &str, host: &str| Box_ {
            name: name.into(),
            host: host.into(),
            ..Default::default()
        };
        let sent =
            |device: &str, seq: i64, step: &str, cmd: &str, vrf: Option<&str>, feeds: &str| {
                cdb::LogEntry {
                    device_id: device.into(),
                    seq,
                    step_id: step.into(),
                    cmd: cmd.into(),
                    kind: "command".into(),
                    context_kind: vrf.map(|_| "vrf".into()),
                    context_name: vrf.map(str::to_string),
                    gate: "always".into(),
                    parser: "ntc".into(),
                    feeds: vec![feeds.into()],
                    status: "ok".into(),
                    duration_ms: 1,
                    rows: 1,
                    raw_ref: None,
                    error: None,
                    verified: None,
                    shadow: None,
                    shadow_detail: None,
                    engine: None,
                    ran_at: Some(1_000 * seq),
                }
            };
        let route = "show_ip_route";
        (
            Net {
                boxes: vec![router("R1", "192.0.2.1"), router("R2", "192.0.2.2")],
                ..Default::default()
            },
            Replies {
                run: "col-1".into(),
                started_ms: 500,
                devices: vec![
                    ("192.0.2.1".into(), "d1".into()),
                    ("192.0.2.2".into(), "d2".into()),
                ],
                log: vec![
                    sent("d1", 1, route, "show ip route", None, "route"),
                    sent("d1", 2, route, "show ip route vrf A", Some("A"), "route"),
                    sent("d1", 3, "policy", "show policy", None, "fw_policy"),
                    sent("d2", 4, route, "show ip route", None, "route"),
                    sent("d2", 5, route, "show ip route vrf A", Some("A"), "route"),
                ],
            },
        )
    }

    fn hop(device: &str, next: &str) -> Hop {
        Hop {
            device: device.into(),
            in_interface: None,
            vrf: "A".into(),
            src: "192.0.2.9".into(),
            dst: "198.51.100.5".into(),
            decision: Decision::Lpm,
            matched: Some(Matched {
                prefix: "198.51.100.0/24".into(),
                protocol: "S".into(),
                kind: "static".into(),
                distance: None,
                metric: None,
                next_hop: Some(next.into()),
                command: "show_ip_route".into(),
                sent: "show ip route".into(),
                table: "routing".into(),
            }),
            via: vec![],
            out_interface: None,
            next_hop: Some(next.into()),
            next_hop_mac: None,
            next_device: None,
            l2: vec![],
            firewall: None,
            nat: vec![],
            ecmp: 0,
            overlay: None,
            notes: vec![],
            bridged: false,
        }
    }

    /// Two hosts of one subnet: their gateway is on no path between them.
    #[test]
    fn a_gateway_the_packet_passes_by_is_no_step_of_the_path() {
        let step = |device: &str| corelens_path::walk::L2Step {
            device: device.into(),
            in_port: Some("Gi1/0/1".into()),
            out_port: Some("Gi1/0/2".into()),
            vlan: Some("10".into()),
            blocked: false,
            reconverged: false,
        };
        let path = |bridged: bool, l2: Vec<corelens_path::walk::L2Step>| Path {
            hops: vec![Hop {
                bridged,
                l2,
                ..hop("GW", "192.0.2.10")
            }],
            ending: Ending::Delivered {
                device: None,
                endpoint: None,
            },
        };
        let named = |n: &str| Ok::<String, String>(n.to_string());
        let on = |p: &Path| -> Vec<String> {
            super::super::chain_of(p, &named)
                .unwrap()
                .into_iter()
                .map(|s| s.device)
                .collect()
        };
        assert_eq!(
            on(&path(true, vec![step("SW-1"), step("SW-2")])),
            ["SW-1", "SW-2"]
        );
        assert_eq!(on(&path(false, vec![step("SW-1")])), ["GW", "SW-1"]);
        assert_eq!(on(&path(true, vec![])), ["GW"]);
    }

    fn said(end: &PathEnd) -> Vec<(&str, &str, i64)> {
        end.cites
            .iter()
            .map(|c| (c.device.as_str(), c.command.as_str(), c.at_ms))
            .collect()
    }

    /// The route quoted was the last hop's, as if it were the device's the
    /// packet comes back to.
    #[test]
    fn a_loop_is_every_route_in_it_each_on_its_own_device() {
        let (net, replies) = collected();
        let path = Path {
            hops: vec![hop("R1", "203.0.113.2"), hop("R2", "203.0.113.1")],
            ending: Ending::Loop { at: "R1".into() },
        };
        let end = end_of(&path, &net, &replies, &|n| n.replace('R', "Router ")).unwrap();
        assert_eq!(
            (end.device.as_str(), end.kind),
            ("Router 1", EndKind::Dropped)
        );
        assert!(end.why.contains("comes back to Router 1"), "{}", end.why);
        assert_eq!(end.evidence.len(), 2, "{:#?}", end.evidence);
        assert!(
            end.evidence[0].starts_with("Router 1: 198.51.100.0/24 (S) goes to 203.0.113.2")
                && end.evidence[1].starts_with("Router 2: 198.51.100.0/24 (S) goes to 203.0.113.1"),
            "{:#?}",
            end.evidence
        );
        assert_eq!(
            said(&end),
            [
                ("Router 1", "show ip route vrf A", 2_000),
                ("Router 2", "show ip route vrf A", 5_000)
            ]
        );
    }

    #[test]
    fn a_denied_flow_cites_the_policy_before_the_route() {
        let (net, replies) = collected();
        let mut h = hop("R1", "203.0.113.2");
        h.firewall = Some(FwVerdict {
            zone_in: None,
            zone_out: None,
            policy: Some("7".into()),
            action: Some("deny".into()),
            verdict: Verdict::Deny,
            reason: "Policy 7 denies it.".into(),
            commands: vec!["policy".into()],
        });
        let path = Path {
            hops: vec![h],
            ending: Ending::Denied {
                at: "R1".into(),
                policy: Some("7".into()),
            },
        };
        let end = end_of(&path, &net, &replies, &|n| n.to_string()).unwrap();
        assert_eq!(end.kind, EndKind::Dropped);
        assert!(end.evidence[0].starts_with("Policy 7 denies it, as collected"));
        assert_eq!(
            said(&end),
            [
                ("R1", "show policy", 3_000),
                ("R1", "show ip route vrf A", 2_000)
            ]
        );
    }
}
