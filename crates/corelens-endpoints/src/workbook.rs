//! The connected-devices workbook: a summary, every device, a sheet per
//! VLAN, the port map a refresh is sized from, each access port's readiness
//! for 802.1X or MAB, what needs a person's look, and what changed.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::{ConnectedDevice, PortRow, Status};
use crate::profile::{Confidence, Kind};
use crate::xlsx::{Cell, Sheet};

#[derive(Debug, Clone, Default)]
pub struct WorkbookOptions {
    /// The identity each device authenticated as. It names people, so it is
    /// left out unless the engineer ticks for it when exporting.
    pub include_usernames: bool,
    /// What the list covers, for the summary: `All switches`, `SW-1`, `VLAN 10`.
    pub scope: String,
    /// The run it was read from, for the summary.
    pub run: String,
    /// Milliseconds since the epoch, when the run finished.
    pub run_ms: Option<i64>,
}

/// `2026-12-14 10:30` in UTC.
pub fn when(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        rem / 3600,
        (rem % 3600) / 60
    )
}

fn status_label(s: Status) -> &'static str {
    match s {
        Status::Same => "same",
        Status::New => "new",
        Status::Moved => "moved",
        Status::Gone => "gone",
        Status::Unknown => "",
    }
}

fn yes_no(v: Option<bool>) -> Cell {
    match v {
        Some(true) => "yes".into(),
        Some(false) => "no".into(),
        None => Cell::Empty,
    }
}

fn device_header(usernames: bool) -> Vec<Cell> {
    let mut h: Vec<&str> = vec![
        "Name",
        "Name from",
        "IP address",
        "Other addresses",
        "MAC",
        "Maker",
        "Private MAC",
        "Kind",
        "Confidence",
        "OS",
        "Evidence",
        "Switch",
        "Switch address",
        "Port",
        "Port description",
        "VLAN",
        "Voice VLAN",
        "Port mode",
        "PoE watts",
        "PoE device",
        "Speed",
        "Duplex",
        "Auth method",
        "Auth state",
        "Auth domain",
    ];
    if usernames {
        h.push("Username");
    }
    h.extend([
        "Suggested access",
        "MAB candidate",
        "Change",
        "Was on",
        "First seen",
        "Last seen",
        "Owner",
        "Location",
        "Notes",
        "Profile notes",
    ]);
    h.into_iter().map(Cell::from).collect()
}

fn device_row(d: &ConnectedDevice, usernames: bool) -> Vec<Cell> {
    let f = &d.facts;
    let p = &d.profile;
    let cfg = f.port_config.clone().unwrap_or_default();
    let auth = f.auth.clone().unwrap_or_default();
    let power = f.power.clone().unwrap_or_default();
    let mut r: Vec<Cell> = vec![
        (&d.name).into(),
        d.name_source.as_str().into(),
        f.ip.clone().into(),
        f.other_ips.join(", ").into(),
        f.mac.as_str().into(),
        f.vendor.clone().into(),
        if f.randomized {
            "yes".into()
        } else {
            Cell::Empty
        },
        p.kind_label.into(),
        p.confidence.label().into(),
        p.os.as_str().into(),
        p.evidence
            .iter()
            .map(|e| e.reason.as_str())
            .collect::<Vec<_>>()
            .join("; ")
            .into(),
        f.switch.as_str().into(),
        f.switch_address.as_str().into(),
        f.port.as_str().into(),
        cfg.description.as_str().into(),
        f.vlan.clone().into(),
        cfg.voice_vlan.clone().into(),
        cfg.mode.as_str().into(),
        power.watts.into(),
        power.device.as_str().into(),
        cfg.speed.as_str().into(),
        cfg.duplex.as_str().into(),
        auth.method.as_str().into(),
        auth.status.as_str().into(),
        auth.domain.as_str().into(),
    ];
    if usernames {
        r.push(auth.username.as_str().into());
    }
    r.extend([
        p.suggested_auth.as_str().into(),
        if p.mab_candidate {
            "yes".into()
        } else {
            Cell::Empty
        },
        status_label(f.status).into(),
        f.was.as_str().into(),
        f.first_seen.map(when).into(),
        f.last_seen.map(when).into(),
        f.owner.as_str().into(),
        f.location.as_str().into(),
        f.notes.as_str().into(),
        p.notes.join("; ").into(),
    ]);
    r
}

fn count_rows<'a>(rows: &mut Vec<Vec<Cell>>, what: &str, values: impl Iterator<Item = &'a str>) {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for v in values {
        *counts.entry(v).or_default() += 1;
    }
    for (v, n) in counts {
        rows.push(vec![
            what.into(),
            (if v.is_empty() { "(none)" } else { v }).into(),
            n.into(),
        ]);
    }
}

/// Every sheet of the workbook, in order.
pub fn sheets(
    devices: &[ConnectedDevice],
    ports: &[PortRow],
    opts: &WorkbookOptions,
) -> Vec<Sheet> {
    let present: Vec<&ConnectedDevice> = devices
        .iter()
        .filter(|d| d.facts.status != Status::Gone)
        .collect();
    let mut out = Vec::new();

    // Summary.
    let mut sum: Vec<Vec<Cell>> = vec![vec!["What".into(), "Value".into(), "Devices".into()]];
    sum.push(vec![
        "Scope".into(),
        opts.scope.as_str().into(),
        Cell::Empty,
    ]);
    sum.push(vec![
        "Read from".into(),
        opts.run.as_str().into(),
        Cell::Empty,
    ]);
    if let Some(ms) = opts.run_ms {
        sum.push(vec![
            "Collected".into(),
            format!("{} UTC", when(ms)).into(),
            Cell::Empty,
        ]);
    }
    sum.push(vec![
        "Connected devices".into(),
        Cell::Empty,
        present.len().into(),
    ]);
    count_rows(
        &mut sum,
        "Switch",
        present.iter().map(|d| d.facts.switch.as_str()),
    );
    count_rows(
        &mut sum,
        "VLAN",
        present
            .iter()
            .map(|d| d.facts.vlan.as_deref().unwrap_or("")),
    );
    count_rows(
        &mut sum,
        "Kind",
        present.iter().map(|d| d.profile.kind_label),
    );
    count_rows(
        &mut sum,
        "Confidence",
        present.iter().map(|d| d.profile.confidence.label()),
    );
    count_rows(
        &mut sum,
        "Maker",
        present
            .iter()
            .map(|d| d.facts.vendor.as_deref().unwrap_or("")),
    );
    sum.push(vec![
        "802.1X working".into(),
        Cell::Empty,
        present
            .iter()
            .filter(|d| d.profile.dot1x_seen)
            .count()
            .into(),
    ]);
    sum.push(vec![
        "MAB candidates".into(),
        Cell::Empty,
        present
            .iter()
            .filter(|d| d.profile.mab_candidate)
            .count()
            .into(),
    ]);
    sum.push(vec![
        "Private MACs".into(),
        Cell::Empty,
        present.iter().filter(|d| d.facts.randomized).count().into(),
    ]);
    let access: Vec<&PortRow> = ports.iter().filter(|p| !p.uplink).collect();
    sum.push(vec![
        "Access ports".into(),
        Cell::Empty,
        access.len().into(),
    ]);
    sum.push(vec![
        "Access ports with nothing learned".into(),
        Cell::Empty,
        access.iter().filter(|p| p.devices == 0).count().into(),
    ]);
    let watts: f64 = ports
        .iter()
        .filter_map(|p| p.power.as_ref().and_then(|w| w.watts))
        .sum();
    if watts > 0.0 {
        sum.push(vec![
            "PoE drawn (W)".into(),
            Cell::Empty,
            ((watts * 10.0).round() / 10.0).into(),
        ]);
    }
    out.push(Sheet {
        name: "Summary".into(),
        rows: sum,
    });

    // Every device.
    let mut all = vec![device_header(opts.include_usernames)];
    all.extend(
        present
            .iter()
            .map(|d| device_row(d, opts.include_usernames)),
    );
    out.push(Sheet {
        name: "All devices".into(),
        rows: all,
    });

    // A sheet per VLAN, in VLAN order.
    let mut vlans: BTreeMap<(u32, String), Vec<&ConnectedDevice>> = BTreeMap::new();
    for d in &present {
        let v = d.facts.vlan.clone().unwrap_or_default();
        let n = v.parse::<u32>().unwrap_or(u32::MAX);
        vlans.entry((n, v)).or_default().push(d);
    }
    for ((_, v), ds) in vlans {
        let mut rows = vec![device_header(opts.include_usernames)];
        rows.extend(ds.iter().map(|d| device_row(d, opts.include_usernames)));
        out.push(Sheet {
            name: if v.is_empty() {
                "No VLAN".into()
            } else {
                format!("VLAN {v}")
            },
            rows,
        });
    }

    // The port map.
    let mut map: Vec<Vec<Cell>> = vec![[
        "Switch",
        "Port",
        "Description",
        "Status",
        "Mode",
        "Access VLAN",
        "Voice VLAN",
        "Speed",
        "Duplex",
        "Media",
        "PoE watts",
        "PoE class",
        "PoE device",
        "802.1X",
        "MAB",
        "Port security",
        "Devices",
        "Leads to",
    ]
    .into_iter()
    .map(Cell::from)
    .collect()];
    for p in ports {
        let c = &p.config;
        let w = p.power.clone().unwrap_or_default();
        map.push(vec![
            p.switch.as_str().into(),
            p.port.as_str().into(),
            c.description.as_str().into(),
            c.status.as_str().into(),
            c.mode.as_str().into(),
            c.access_vlan.clone().into(),
            c.voice_vlan.clone().into(),
            c.speed.as_str().into(),
            c.duplex.as_str().into(),
            c.media.as_str().into(),
            w.watts.into(),
            w.class.as_str().into(),
            w.device.as_str().into(),
            yes_no(c.dot1x),
            yes_no(c.mab),
            yes_no(c.port_security),
            p.devices.into(),
            if p.uplink {
                "another network device".into()
            } else {
                "end devices".into()
            },
        ]);
    }
    out.push(Sheet {
        name: "Port map".into(),
        rows: map,
    });

    // Readiness per access port that has something on it.
    let mut ready: Vec<Vec<Cell>> = vec![[
        "Switch",
        "Port",
        "Description",
        "802.1X configured",
        "MAB configured",
        "Devices",
        "Kinds",
        "Working now",
        "Suggested access",
        "MAB candidates",
        "Readiness",
    ]
    .into_iter()
    .map(Cell::from)
    .collect()];
    let mut on_port: BTreeMap<(&str, &str), Vec<&ConnectedDevice>> = BTreeMap::new();
    for d in &present {
        if !d.facts.port.is_empty() {
            on_port
                .entry((d.facts.switch.as_str(), d.facts.port.as_str()))
                .or_default()
                .push(d);
        }
    }
    for ((switch, port), ds) in &on_port {
        let cfg = ds
            .iter()
            .find_map(|d| d.facts.port_config.clone())
            .unwrap_or_default();
        let kinds: BTreeSet<&str> = ds.iter().map(|d| d.profile.kind_label).collect();
        let suggested: BTreeSet<&str> = ds
            .iter()
            .map(|d| d.profile.suggested_auth.as_str())
            .collect();
        let working: Vec<String> = ds
            .iter()
            .filter_map(|d| {
                d.facts
                    .auth
                    .as_ref()
                    .filter(|a| !a.method.is_empty())
                    .map(|a| format!("{} {}", a.method, a.status))
            })
            .collect();
        let mab: Vec<&str> = ds
            .iter()
            .filter(|d| d.profile.mab_candidate)
            .map(|d| d.facts.mac.as_str())
            .collect();
        let unknown = ds
            .iter()
            .any(|d| matches!(d.profile.confidence, Confidence::Unknown | Confidence::Low));
        let all_dot1x = ds.iter().all(|d| d.profile.dot1x_seen);
        let readiness = if all_dot1x {
            "Done: every device here uses 802.1X"
        } else if unknown {
            "Find out what is here first"
        } else if ds.iter().any(|d| d.facts.randomized) {
            "A private MAC is here: MAB cannot rely on it"
        } else if !mab.is_empty() && cfg.mab != Some(true) {
            "Needs MAB on the port"
        } else if ds.iter().any(|d| d.profile.kind == Kind::Workstation) && cfg.dot1x != Some(true)
        {
            "Needs 802.1X on the port and a supplicant on the workstation"
        } else {
            "Ready"
        };
        ready.push(vec![
            (*switch).into(),
            (*port).into(),
            cfg.description.as_str().into(),
            yes_no(cfg.dot1x),
            yes_no(cfg.mab),
            ds.len().into(),
            kinds.into_iter().collect::<Vec<_>>().join(", ").into(),
            working.join("; ").into(),
            suggested.into_iter().collect::<Vec<_>>().join("; ").into(),
            mab.join(", ").into(),
            readiness.into(),
        ]);
    }
    out.push(Sheet {
        name: "802.1X and MAB readiness".into(),
        rows: ready,
    });

    // What needs a person's look.
    let mut review = vec![device_header(opts.include_usernames)];
    review.extend(
        present
            .iter()
            .filter(|d| {
                matches!(d.profile.confidence, Confidence::Unknown | Confidence::Low)
                    || d.facts.port.is_empty()
                    || d.facts.randomized
            })
            .map(|d| device_row(d, opts.include_usernames)),
    );
    out.push(Sheet {
        name: "Needs review".into(),
        rows: review,
    });

    // What changed since the run before.
    let mut changes = vec![device_header(opts.include_usernames)];
    changes.extend(
        devices
            .iter()
            .filter(|d| matches!(d.facts.status, Status::New | Status::Moved | Status::Gone))
            .map(|d| device_row(d, opts.include_usernames)),
    );
    out.push(Sheet {
        name: "Changes".into(),
        rows: changes,
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Auth, Facts, PortConfig};
    use crate::profile::profile;

    fn device(port: &str, vlan: &str, mac: &str, class: Option<&str>) -> ConnectedDevice {
        let facts = Facts {
            switch: "SW-TEST-1".into(),
            port: port.into(),
            mac: mac.into(),
            vlan: Some(vlan.into()),
            dhcp_class: class.map(str::to_string),
            auth: Some(Auth {
                method: "dot1x".into(),
                status: "Authz Success".into(),
                domain: "DATA".into(),
                username: "EXAMPLE-NOT-A-USER".into(),
            }),
            port_config: Some(PortConfig {
                mode: "access".into(),
                dot1x: Some(true),
                mab: Some(false),
                ..PortConfig::default()
            }),
            ..Facts::default()
        };
        let (name, src) = facts.best_name();
        ConnectedDevice {
            profile: profile(&facts),
            facts,
            name,
            name_source: src.into(),
        }
    }

    fn text(s: &Sheet) -> String {
        format!("{:?}", s.rows)
    }

    #[test]
    fn a_sheet_per_vlan_and_the_usernames_only_when_asked() {
        let ds = vec![
            device("Gi1/0/1", "10", "0000.5e00.5301", Some("MSFT 5.0")),
            device("Gi1/0/2", "20", "0000.5e00.5302", Some("MSFT 5.0")),
            device("Gi1/0/3", "10", "0000.5e00.5303", None),
        ];
        let without = sheets(&ds, &[], &WorkbookOptions::default());
        let names: Vec<&str> = without.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Summary",
                "All devices",
                "VLAN 10",
                "VLAN 20",
                "Port map",
                "802.1X and MAB readiness",
                "Needs review",
                "Changes"
            ]
        );
        assert_eq!(without[2].rows.len(), 3);
        assert!(!without
            .iter()
            .any(|s| text(s).contains("EXAMPLE-NOT-A-USER") || text(s).contains("Username")));
        let with = sheets(
            &ds,
            &[],
            &WorkbookOptions {
                include_usernames: true,
                ..WorkbookOptions::default()
            },
        );
        assert!(text(&with[1]).contains("EXAMPLE-NOT-A-USER"));
    }

    #[test]
    fn readiness_says_done_where_every_device_uses_802_1x() {
        let ds = vec![device("Gi1/0/1", "10", "0000.5e00.5301", Some("MSFT 5.0"))];
        let s = sheets(&ds, &[], &WorkbookOptions::default());
        let ready = s.iter().find(|s| s.name.starts_with("802.1X")).unwrap();
        assert!(text(ready).contains("Done: every device here uses 802.1X"));
    }

    #[test]
    fn a_gone_device_is_only_in_the_changes() {
        let mut d = device("Gi1/0/1", "10", "0000.5e00.5301", Some("MSFT 5.0"));
        d.facts.status = Status::Gone;
        let s = sheets(&[d], &[], &WorkbookOptions::default());
        assert_eq!(s[1].rows.len(), 1);
        assert!(text(s.last().unwrap()).contains("gone"));
    }

    #[test]
    fn utc_minutes() {
        assert_eq!(when(0), "1970-01-01 00:00");
        assert_eq!(when(1_797_244_200_000), "2026-12-14 10:30");
    }
}
