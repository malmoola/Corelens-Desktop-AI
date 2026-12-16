//! Which of a FortiGate's ports belong together: its hardware switches
//! and its aggregates.
//!
//! A 60F's `internal` is one interface over five ports (`a`,
//! `internal1`…`internal4`), a hardware switch, and its FortiLink is an
//! 802.3ad aggregate over `b`. A neighbour heard on `internal2` is on the
//! `internal` network; a cable on `b` is the FortiLink's. `show system
//! virtual-switch` gives the hardware switches and their ports; `diagnose
//! netlink aggregate list` the aggregates and their state, and `diagnose
//! netlink aggregate name <aggregate>` each one's members and theirs.
//!
//! Read from a FortiGate 60F on FortiOS 7.6.8; the fixtures keep its
//! layouts, the one MAC invented.

/// The command that lists the aggregates.
pub const AGGREGATE_LIST: &str = "diagnose netlink aggregate list";
/// The command that describes one aggregate, its name after it.
pub const AGGREGATE_NAME: &str = "diagnose netlink aggregate name";
/// The command that prints the hardware switches.
pub const VIRTUAL_SWITCH: &str = "show system virtual-switch";
/// The most aggregates asked about one by one.
pub const MAX_AGGREGATES: usize = 16;

/// One port of a group, with its link state where the device gave it.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupMember {
    pub port: String,
    pub up: Option<bool>,
}

/// A FortiGate interface made of several ports.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortGroup {
    pub name: String,
    /// `hardware-switch` or `aggregate`.
    pub kind: String,
    /// The aggregate's link state; a hardware switch states none.
    pub up: Option<bool>,
    /// An aggregate's LACP mode: `static`, `active`, `passive`.
    pub lacp_mode: Option<String>,
    pub members: Vec<GroupMember>,
}

impl PortGroup {
    /// The group a port is one of, among these.
    pub fn of<'a>(groups: &'a [PortGroup], port: &str) -> Option<&'a PortGroup> {
        groups
            .iter()
            .find(|g| g.members.iter().any(|m| m.port.eq_ignore_ascii_case(port)))
    }
}

fn unquoted(s: &str) -> String {
    s.trim().trim_matches('"').to_string()
}

/// The hardware switches of `show system virtual-switch`: each `edit` of
/// the block, its ports the `edit`s under its `config port`.
pub fn parse_virtual_switches(out: &str) -> Vec<PortGroup> {
    let mut found: Vec<PortGroup> = Vec::new();
    // 0 outside, 1 in the block, 2 in an entry, 3 in its ports, deeper
    // in anything else.
    let mut depth = 0usize;
    let mut in_ports = false;
    for line in out.lines() {
        let t = line.trim();
        if depth == 0 {
            if t == "config system virtual-switch" {
                depth = 1;
            }
            continue;
        }
        if let Some(name) = t.strip_prefix("edit ") {
            match depth {
                1 => {
                    found.push(PortGroup {
                        name: unquoted(name),
                        kind: "hardware-switch".into(),
                        ..PortGroup::default()
                    });
                    depth = 2;
                }
                3 if in_ports => {
                    if let Some(g) = found.last_mut() {
                        g.members.push(GroupMember {
                            port: unquoted(name),
                            up: None,
                        });
                    }
                    depth = 4;
                }
                _ => depth += 1,
            }
            continue;
        }
        if t == "next" {
            depth = depth.saturating_sub(1).max(1);
            continue;
        }
        if let Some(what) = t.strip_prefix("config ") {
            in_ports = depth == 2 && what.trim() == "port";
            depth += 1;
            continue;
        }
        if t == "end" {
            depth -= 1;
            if depth == 2 {
                in_ports = false;
            }
        }
    }
    found.retain(|g| !g.name.is_empty());
    found
}

/// The aggregates of `diagnose netlink aggregate list`, one line each:
/// ` 1  name Fortilink   status down   algorithm L4  lacp-mode static`.
pub fn parse_aggregate_list(out: &str) -> Vec<PortGroup> {
    out.lines()
        .filter_map(|line| {
            let words: Vec<&str> = line.split_whitespace().collect();
            let after = |key: &str| {
                words
                    .iter()
                    .position(|w| *w == key)
                    .and_then(|i| words.get(i + 1))
                    .map(|w| w.to_string())
            };
            // Each line begins with the aggregate's number.
            words.first()?.parse::<u32>().ok()?;
            let name = after("name")?;
            Some(PortGroup {
                name,
                kind: "aggregate".into(),
                up: after("status").map(|s| s.eq_ignore_ascii_case("up")),
                lacp_mode: after("lacp-mode"),
                members: Vec::new(),
            })
        })
        .collect()
}

/// The members of one aggregate from `diagnose netlink aggregate name
/// <aggregate>`: each `member: <port>` and its `link status` under it.
pub fn parse_aggregate_members(out: &str) -> Vec<GroupMember> {
    let mut members: Vec<GroupMember> = Vec::new();
    for line in out.lines() {
        let Some((label, value)) = line.split_once(':') else {
            continue;
        };
        let (label, value) = (label.trim(), value.trim());
        if label == "member" && !line.starts_with(char::is_whitespace) && !value.is_empty() {
            members.push(GroupMember {
                port: value.to_string(),
                up: None,
            });
        } else if label == "link status" {
            if let Some(m) = members.last_mut() {
                m.up = Some(value.eq_ignore_ascii_case("up"));
            }
        }
    }
    members
}

#[cfg(test)]
mod tests {
    use super::*;

    const SWITCHES: &str =
        include_str!("../fixtures/fortigate_site/show_system_virtual_switch.txt");
    const AGGREGATES: &str =
        include_str!("../fixtures/fortigate_site/diagnose_netlink_aggregate_list.txt");
    const FORTILINK: &str =
        include_str!("../fixtures/fortigate_site/diagnose_netlink_aggregate_name_fortilink.txt");

    #[test]
    fn a_hardware_switch_and_its_ports_are_read() {
        let groups = parse_virtual_switches(SWITCHES);
        assert_eq!(groups.len(), 1, "{groups:#?}");
        assert_eq!(groups[0].name, "internal");
        assert_eq!(groups[0].kind, "hardware-switch");
        assert_eq!(
            groups[0]
                .members
                .iter()
                .map(|m| m.port.as_str())
                .collect::<Vec<_>>(),
            ["a", "internal1", "internal2", "internal3", "internal4"]
        );
        assert_eq!(
            PortGroup::of(&groups, "internal2").map(|g| g.name.as_str()),
            Some("internal")
        );
        assert!(PortGroup::of(&groups, "wan1").is_none());
    }

    #[test]
    fn two_hardware_switches_are_two() {
        let text = "config system virtual-switch\n    edit \"lan\"\n        set physical-switch \"sw0\"\n        config port\n            edit \"port1\"\n                set speed auto\n            next\n            edit \"port2\"\n            next\n        end\n    next\n    edit \"dmz-sw\"\n        set physical-switch \"sw0\"\n        config port\n            edit \"port3\"\n            next\n        end\n    next\nend\n";
        let groups = parse_virtual_switches(text);
        let names: Vec<(&str, Vec<&str>)> = groups
            .iter()
            .map(|g| {
                (
                    g.name.as_str(),
                    g.members.iter().map(|m| m.port.as_str()).collect(),
                )
            })
            .collect();
        assert_eq!(
            names,
            [("lan", vec!["port1", "port2"]), ("dmz-sw", vec!["port3"])]
        );
    }

    #[test]
    fn an_aggregate_its_state_and_its_members_are_read() {
        let mut aggs = parse_aggregate_list(AGGREGATES);
        assert_eq!(aggs.len(), 1);
        assert_eq!(aggs[0].name, "Fortilink");
        assert_eq!(aggs[0].up, Some(false));
        assert_eq!(aggs[0].lacp_mode.as_deref(), Some("static"));
        aggs[0].members = parse_aggregate_members(FORTILINK);
        assert_eq!(
            aggs[0].members,
            [GroupMember {
                port: "b".into(),
                up: Some(false)
            }]
        );
    }

    #[test]
    fn a_refusal_names_no_group() {
        let refused = "Unknown action 0\nCommand fail. Return code -1\n";
        assert!(parse_virtual_switches(refused).is_empty());
        assert!(parse_aggregate_list(refused).is_empty());
        assert!(parse_aggregate_members(refused).is_empty());
    }
}
