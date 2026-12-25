//! Corelens's own readers, for output no ntc template reads in every form
//! a device prints it. A playbook names one as `parser: { reader: <name> }`.

use std::sync::OnceLock;

use regex::Regex;
use serde_json::Value;

use crate::parse::Row;

/// Every reader a playbook may name.
pub const NAMES: &[&str] = &["fortios_ha_status", "junos_show_route"];

/// The rows reader `name` makes of `raw`, or `None` for no such reader.
pub fn read(name: &str, raw: &str) -> Option<Vec<Row>> {
    match name {
        "fortios_ha_status" => Some(fortios_ha_status(raw)),
        "junos_show_route" => Some(junos_show_route(raw)),
        _ => None,
    }
}

/// Whether reader `name` has met a device's output: `None` for no such
/// reader. Every reader here was built from documentation, not from a
/// device's capture, and says `false` until one replaces its fixtures.
pub fn verified_against_hardware(name: &str) -> Option<bool> {
    NAMES.contains(&name).then_some(false)
}

fn put(row: &mut Row, key: &str, value: impl Into<String>) {
    row.insert(key.to_string(), Value::String(value.into()));
}

/// Junos `show route <destination>`: the active route of each routing table
/// that has one.
///
/// Junos prints every route of the prefix it matched, in every table that
/// matched: the active one is marked `*` or `+`, a backup (a discard at a
/// worse preference, kept for when the first goes) is not, and an
/// instance's own table follows `inet.0`. Built from Juniper's
/// documentation of the command, not from a device.
///
/// One row to an active route: `table`, `network`, `protocol`, `interface`
/// (`Discard` or `Reject` for a route that drops, else the interface it
/// leaves by), `drop` (`yes` or `no`), and `used` (`yes` for the one the
/// packet is taken to be routed by: `inet.0`'s, and where that has none the
/// first table's, unless the tables disagree on whether it is dropped).
fn junos_show_route(raw: &str) -> Vec<Row> {
    static TABLE: OnceLock<Regex> = OnceLock::new();
    static ENTRY: OnceLock<Regex> = OnceLock::new();
    let table_re =
        TABLE.get_or_init(|| Regex::new(r"^(\S+): \d+ destinations?,").expect("a fixed pattern"));
    let entry_re = ENTRY.get_or_init(|| {
        Regex::new(r"^(\d+\.\d+\.\d+\.\d+/\d+)?\s*([*+#@-]?)\[([^\]/]+)/\d+\]")
            .expect("a fixed pattern")
    });
    let mut out: Vec<Row> = Vec::new();
    let (mut table, mut network) = (String::new(), String::new());
    let mut in_active = false;
    for line in raw.lines() {
        if let Some(c) = table_re.captures(line) {
            table = c[1].to_string();
            in_active = false;
        } else if let Some(c) = entry_re.captures(line) {
            if let Some(n) = c.get(1) {
                network = n.as_str().to_string();
            }
            // `#` is forwarded by alone; `@` only routed by, `-` no longer.
            in_active = matches!(&c[2], "*" | "+" | "#");
            if in_active {
                let mut row = Row::new();
                put(&mut row, "table", table.as_str());
                put(&mut row, "network", network.as_str());
                put(&mut row, "protocol", &c[3]);
                put(&mut row, "drop", "no");
                put(&mut row, "used", "no");
                out.push(row);
            }
        } else if let Some(row) = out.last_mut().filter(|_| in_active) {
            let t = line.trim();
            if t == "Discard" || t == "Reject" {
                put(row, "drop", "yes");
                put(row, "interface", t);
            } else if let Some((_, via)) = t.split_once(" via ") {
                put(
                    row,
                    "interface",
                    via.split([',', ' ']).next().unwrap_or(via),
                );
            }
        }
    }
    let drops = |r: &Row| r.get("drop").and_then(Value::as_str) == Some("yes");
    let global = out
        .iter()
        .position(|r| matches!(r.get("table").and_then(Value::as_str), Some("inet.0" | "")));
    let agree = out.iter().all(drops) || !out.iter().any(drops);
    if let Some(row) = global.or(agree.then_some(0)).and_then(|i| out.get_mut(i)) {
        put(row, "used", "yes");
    }
    out
}

/// The part of a member line's serial before `(updated …)`.
fn updated_serial(line: &str) -> Option<&str> {
    let (serial, rest) = line.trim().split_once("(updated")?;
    let serial = serial.trim();
    (!serial.is_empty() && !serial.contains(' ') && rest.contains(')')).then_some(serial)
}

/// FortiOS `get system ha status`, in the forms of 6.4, 7.0, 7.2 and 7.4.
///
/// Built from Fortinet's documentation of the command, not from a device:
/// the "Check HA synchronization status" pages of the FortiOS
/// administration guides,
/// <https://docs.fortinet.com/document/fortigate/6.4.6/administration-guide/63913>,
/// <https://docs.fortinet.com/document/fortigate/7.0.0/administration-guide/63913>,
/// <https://docs.fortinet.com/document/fortigate/7.2.0/administration-guide/63913> and
/// <https://docs.fortinet.com/document/fortigate/7.4.0/administration-guide/63913/check-ha-synchronization-status>;
/// Fortinet's technical tips on the health line of a lost member
/// (<https://community.fortinet.com/t5/FortiGate/Technical-Tip-How-to-restore-HA-Health-status/ta-p/215236>)
/// and on the reasons printed under `Primary selected using:`
/// (<https://community.fortinet.com/t5/FortiGate/Technical-Tip-Understading-FortiGate-HA-failover-causes-from-HA/ta-p/264123>);
/// and the shapes of ntc-templates' captured fixtures of the command.
/// [`verified_against_hardware`] says `false` until a capture from a
/// device replaces the fixtures.
///
/// What 7.4 prints differently, and why ntc's template stops on it:
/// `Group Name:` and `Group ID:` where earlier releases print `Group:`,
/// a `chksum dump:` line under each member's configuration status, a
/// health status split over indented `WARNING:`/`ERROR:` lines, the
/// primary's selection listed per virtual cluster and `override:` given
/// per virtual cluster on lines of its own.
///
/// Rows, every value text:
/// - one `kind: cluster` row: `ha_health` (the health status, its
///   indented lines joined with spaces), `ha_mode` as printed and `mode`
///   (`a-p`, `a-a` or `standalone`), `model`, `group_name`, `group_id`,
///   `cluster_uptime`, `state_change_time`, `ses_pickup`, `override`,
///   `members` (how many members the configuration status lists, or the
///   member lines where it lists none), `in_sync`, `out_of_sync`, `primary`
///   and `ha_master_unit_name` (the primary's host name, else serial),
///   `lost` (serials the health status says are lost), `heartbeat_down`
///   (heartbeat ports down), and `last_failover_at` and
///   `last_failover_reason`, the newest line under `Primary selected
///   using:` (its time, and what follows `because`);
/// - one `kind: member` row per member: `serial`, `member` (host name,
///   else serial), `role` (`primary`/`secondary`, from `Primary :`/
///   `Secondary :` or the older `Master`/`Slave` lines), `cluster_index`,
///   `sync` (`in-sync`/`out-of-sync`), `checksum` (7.4's checksum dump),
///   `sessions`, `memory`;
/// - one `kind: heartbeat` row per member and heartbeat port, and one
///   `kind: monitor` row per member and monitored port: `serial`,
///   `member`, `interface`, `state` (`up`/`down`), `link`.
///
/// The per-member priority is not printed by this command (it is in
/// `get system ha`); what the selection line says of it is in
/// `last_failover_reason`.
pub fn fortios_ha_status(raw: &str) -> Vec<Row> {
    #[derive(PartialEq)]
    enum Block {
        None,
        Health,
        Selected,
        Override,
        Config,
        Usage,
        Hb,
        Mon,
    }
    let mut cluster = Row::new();
    put(&mut cluster, "kind", "cluster");
    let mut health: Vec<String> = Vec::new();
    let mut overrides: Vec<String> = Vec::new();
    // Serial → its member row, in the order first seen.
    let mut members: Vec<Row> = Vec::new();
    let mut ports: Vec<Row> = Vec::new();
    let mut listed_in_config = 0usize;
    let mut newest: Option<(String, String)> = None;
    let mut block = Block::None;
    let mut current: Option<String> = None;

    fn member<'a>(members: &'a mut Vec<Row>, serial: &str) -> &'a mut Row {
        let at = match members
            .iter()
            .position(|m| m.get("serial").and_then(Value::as_str) == Some(serial))
        {
            Some(i) => i,
            None => {
                let mut m = Row::new();
                put(&mut m, "kind", "member");
                put(&mut m, "serial", serial);
                members.push(m);
                members.len() - 1
            }
        };
        &mut members[at]
    }

    for line in raw.lines() {
        let indented = line.starts_with([' ', '\t']) || line.starts_with('<');
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t == "..." {
            continue;
        }
        if !indented {
            // A heading or a `key: value` line ends whatever block was open.
            block = Block::None;
            current = None;
            if let Some(v) = t.strip_prefix("HA Health Status:") {
                let v = v.trim();
                if !v.is_empty() {
                    health.push(v.to_string());
                }
                block = Block::Health;
                continue;
            }
            if t.ends_with("selected using:") {
                block = Block::Selected;
                continue;
            }
            match t {
                "Configuration Status:" => {
                    block = Block::Config;
                    continue;
                }
                "System Usage stats:" => {
                    block = Block::Usage;
                    continue;
                }
                "HBDEV stats:" => {
                    block = Block::Hb;
                    continue;
                }
                "MONDEV stats:" => {
                    block = Block::Mon;
                    continue;
                }
                "override:" => {
                    block = Block::Override;
                    continue;
                }
                _ => {}
            }
            let Some((key, value)) = t.split_once(':') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            match key {
                "Model" => put(&mut cluster, "model", value),
                "Mode" => put(&mut cluster, "ha_mode", value),
                // 6.4 to 7.2 print the group's id as `Group:`.
                "Group" | "Group ID" => put(&mut cluster, "group_id", value),
                "Group Name" => put(&mut cluster, "group_name", value),
                "Cluster Uptime" => put(&mut cluster, "cluster_uptime", value),
                "Cluster state change time" => put(&mut cluster, "state_change_time", value),
                "ses_pickup" => put(
                    &mut cluster,
                    "ses_pickup",
                    value.split(',').next().unwrap_or("").trim(),
                ),
                "override" => put(&mut cluster, "override", value),
                "Primary" | "Secondary" | "Master" | "Slave" => {
                    let role = if matches!(key, "Primary" | "Master") {
                        "primary"
                    } else {
                        "secondary"
                    };
                    let parts: Vec<&str> = value.split(',').map(str::trim).collect();
                    // `name, serial, HA cluster index = n` or, per virtual
                    // cluster, `serial, HA operating index = n`.
                    let (name, serial, index) = match parts.as_slice() {
                        [name, serial, index] => (Some(*name), *serial, *index),
                        [serial, _] => (None, *serial, ""),
                        _ => continue,
                    };
                    if serial.is_empty() || serial.contains(' ') {
                        continue;
                    }
                    let m = member(&mut members, serial);
                    if let Some(n) = name.filter(|n| !n.is_empty()) {
                        put(m, "member", n);
                        put(m, "role", role);
                        if let Some(i) = index.rsplit('=').next().filter(|_| index.contains('=')) {
                            put(m, "cluster_index", i.trim());
                        }
                    } else if !m.contains_key("role") {
                        put(m, "role", role);
                    }
                }
                _ => {}
            }
            continue;
        }
        match block {
            Block::Health => {
                health.push(t.to_string());
            }
            Block::Selected => {
                // `<2026/09/07 08:14:22> vcluster-1: FG… is selected as the
                // primary because …`; the newest is listed first.
                if let Some((at, rest)) = t.strip_prefix('<').and_then(|r| r.split_once('>')) {
                    if let Some((_, why)) = rest.split_once(" because ") {
                        let why = why.trim().trim_end_matches('.').to_string();
                        let at = at.trim().to_string();
                        if newest.as_ref().is_none_or(|(n, _)| at > *n) {
                            newest = Some((at, why));
                        }
                    }
                }
            }
            Block::Override => overrides.push(t.to_string()),
            Block::Config => {
                if let Some(serial) = updated_serial(t) {
                    listed_in_config += 1;
                    let state = t.rsplit(':').next().unwrap_or("").trim();
                    let m = member(&mut members, serial);
                    if !state.is_empty() {
                        put(m, "sync", state);
                    }
                } else if let Some((serial, dump)) = t.split_once(" chksum dump:") {
                    put(member(&mut members, serial.trim()), "checksum", dump.trim());
                }
            }
            Block::Usage => {
                if let Some(serial) = updated_serial(t) {
                    current = Some(serial.to_string());
                } else if let Some(s) = &current {
                    let m = member(&mut members, s);
                    for part in t.split(", ") {
                        if let Some(v) = part.strip_prefix("sessions=") {
                            put(m, "sessions", v);
                        } else if let Some(v) = part.strip_prefix("memory=") {
                            put(m, "memory", v.trim_end_matches('%'));
                        }
                    }
                }
            }
            Block::Hb | Block::Mon => {
                if let Some(serial) = updated_serial(t) {
                    current = Some(serial.to_string());
                    continue;
                }
                let (Some(serial), Some((port, rest))) = (&current, t.split_once(": ")) else {
                    continue;
                };
                let fields: Vec<&str> = rest.split(", ").map(str::trim).collect();
                let mut p = Row::new();
                put(
                    &mut p,
                    "kind",
                    if block == Block::Hb {
                        "heartbeat"
                    } else {
                        "monitor"
                    },
                );
                put(&mut p, "serial", serial.as_str());
                put(&mut p, "interface", port.trim());
                put(&mut p, "link", *fields.first().unwrap_or(&""));
                put(&mut p, "state", *fields.get(1).unwrap_or(&""));
                ports.push(p);
            }
            Block::None => {}
        }
    }

    let health = health.join(" ");
    let mode_raw = crate::parse::text(&cluster, "ha_mode");
    let lower = mode_raw.to_ascii_lowercase();
    let mode = if lower.contains("a-p") {
        "a-p"
    } else if lower.contains("a-a") {
        "a-a"
    } else if lower.contains("standalone") || lower.is_empty() {
        "standalone"
    } else {
        lower.as_str()
    };
    put(&mut cluster, "mode", mode);
    put(&mut cluster, "ha_health", health.clone());
    if !overrides.is_empty() && !cluster.contains_key("override") {
        put(&mut cluster, "override", overrides.join(", "));
    }
    // `ERROR: FG… is lost @ 2022/06/21 15:59:36`
    let lost: Vec<&str> = health
        .split("ERROR:")
        .skip(1)
        .filter_map(|s| s.split_once(" is lost").map(|(sn, _)| sn.trim()))
        .collect();
    put(&mut cluster, "lost", lost.join(", "));
    for m in &mut members {
        if !m.contains_key("member") {
            let sn = crate::parse::text(m, "serial");
            put(m, "member", sn);
        }
    }
    let count = if listed_in_config > 0 {
        listed_in_config
    } else {
        members.len()
    };
    put(&mut cluster, "members", count.to_string());
    let sync_count = |state: &str| {
        members
            .iter()
            .filter(|m| crate::parse::text(m, "sync").eq_ignore_ascii_case(state))
            .count()
            .to_string()
    };
    put(&mut cluster, "in_sync", sync_count("in-sync"));
    put(&mut cluster, "out_of_sync", sync_count("out-of-sync"));
    if let Some(p) = members
        .iter()
        .find(|m| crate::parse::text(m, "role") == "primary")
    {
        let name = crate::parse::text(p, "member");
        put(&mut cluster, "primary", name.clone());
        put(&mut cluster, "ha_master_unit_name", name);
    }
    let names: Vec<(String, String)> = members
        .iter()
        .map(|m| {
            (
                crate::parse::text(m, "serial"),
                crate::parse::text(m, "member"),
            )
        })
        .collect();
    for p in &mut ports {
        let sn = crate::parse::text(p, "serial");
        let name = names
            .iter()
            .find(|(s, _)| *s == sn)
            .map(|(_, n)| n.clone())
            .unwrap_or(sn);
        put(p, "member", name);
    }
    put(
        &mut cluster,
        "heartbeat_down",
        ports
            .iter()
            .filter(|p| {
                crate::parse::text(p, "kind") == "heartbeat"
                    && crate::parse::text(p, "state").eq_ignore_ascii_case("down")
            })
            .count()
            .to_string(),
    );
    if let Some((at, why)) = newest {
        put(&mut cluster, "last_failover_at", at);
        put(&mut cluster, "last_failover_reason", why);
    }

    let mut out = vec![cluster];
    out.extend(members);
    out.extend(ports);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::text;

    fn cluster(rows: &[Row]) -> &Row {
        rows.iter().find(|r| text(r, "kind") == "cluster").unwrap()
    }

    fn of_kind<'a>(rows: &'a [Row], kind: &str) -> Vec<&'a Row> {
        rows.iter().filter(|r| text(r, "kind") == kind).collect()
    }

    fn field(rows: &[&Row], f: &str) -> Vec<String> {
        rows.iter().map(|r| text(r, f)).collect()
    }

    // The layout of the FortiOS 6.4 administration guide's example, with
    // invented serials and names.
    const FOS_6_4: &str = "HA Health Status: OK
Model: FortiGate-VM64
Mode: HA A-P
Group: 0
Debug: 0
Cluster Uptime: 0 days 0:29:2
Cluster state change time: 2026-09-25 08:23:09
Primary selected using:
    <2026/09/25 08:23:09> FAKEFGVM0000001 is selected as the primary because it has the largest value of override priority.
    <2026/09/25 08:23:09> FAKEFGVM0000002 is selected as the primary because it's the only member in the cluster.
ses_pickup: disable
override: disable
Configuration Status:
    FAKEFGVM0000001(updated 2 seconds ago): in-sync
    FAKEFGVM0000002(updated 4 seconds ago): in-sync
System Usage stats:
    FAKEFGVM0000001(updated 2 seconds ago):
        sessions=11, average-cpu-user/nice/system/idle=1%/0%/1%/98%, memory=69%
    FAKEFGVM0000002(updated 4 seconds ago):
        sessions=1, average-cpu-user/nice/system/idle=0%/0%/1%/99%, memory=69%
HBDEV stats:
    FAKEFGVM0000001(updated 2 seconds ago):
        port1: physical/1000auto, up, rx-bytes/packets/dropped/errors=60578029/155605/0/0, tx=13360110/25218/0/0
    FAKEFGVM0000002(updated 4 seconds ago):
        port1: physical/1000auto, up, rx-bytes/packets/dropped/errors=7006310/19328/0/0, tx=6220835/13974/0/0
MONDEV stats:
    FAKEFGVM0000001(updated 2 seconds ago):
        port2: physical/1000auto, up, rx-bytes/packets/dropped/errors=70459776/175970/0/0, tx=36854/226/0/0
    FAKEFGVM0000002(updated 4 seconds ago):
        port2: physical/1000auto, up, rx-bytes/packets/dropped/errors=7197677/20580/0/0, tx=29200/83/0/0
Primary     : FW-A            , FAKEFGVM0000001, HA cluster index = 0
Secondary   : FW-B            , FAKEFGVM0000002, HA cluster index = 1
number of vcluster: 1
vcluster 1: work 169.254.0.1
Primary: FAKEFGVM0000001, HA operating index = 0
Secondary: FAKEFGVM0000002, HA operating index = 1
";

    #[test]
    fn fortios_6_4_a_healthy_pair() {
        let rows = fortios_ha_status(FOS_6_4);
        let c = cluster(&rows);
        assert_eq!(text(c, "mode"), "a-p");
        assert_eq!(text(c, "ha_mode"), "HA A-P");
        assert_eq!(text(c, "ha_health"), "OK");
        assert_eq!(text(c, "group_id"), "0");
        assert_eq!(text(c, "group_name"), "");
        assert_eq!(text(c, "cluster_uptime"), "0 days 0:29:2");
        assert_eq!(text(c, "override"), "disable");
        assert_eq!(text(c, "ses_pickup"), "disable");
        assert_eq!(text(c, "members"), "2");
        assert_eq!(text(c, "in_sync"), "2");
        assert_eq!(text(c, "out_of_sync"), "0");
        assert_eq!(text(c, "primary"), "FW-A");
        assert_eq!(text(c, "ha_master_unit_name"), "FW-A");
        assert_eq!(text(c, "last_failover_at"), "2026/09/25 08:23:09");
        assert_eq!(
            text(c, "last_failover_reason"),
            "it has the largest value of override priority"
        );
        let m = of_kind(&rows, "member");
        assert_eq!(field(&m, "serial"), ["FAKEFGVM0000001", "FAKEFGVM0000002"]);
        assert_eq!(field(&m, "member"), ["FW-A", "FW-B"]);
        assert_eq!(field(&m, "role"), ["primary", "secondary"]);
        assert_eq!(field(&m, "cluster_index"), ["0", "1"]);
        assert_eq!(field(&m, "sync"), ["in-sync", "in-sync"]);
        assert_eq!(field(&m, "sessions"), ["11", "1"]);
        let hb = of_kind(&rows, "heartbeat");
        assert_eq!(field(&hb, "interface"), ["port1", "port1"]);
        assert_eq!(field(&hb, "state"), ["up", "up"]);
        assert_eq!(field(&hb, "member"), ["FW-A", "FW-B"]);
        assert_eq!(
            field(&of_kind(&rows, "monitor"), "interface"),
            ["port2", "port2"]
        );
        assert_eq!(text(c, "heartbeat_down"), "0");
    }

    // The 7.0 and 7.2 guides print the same layout as 6.4; their
    // out-of-sync example, with invented serials and names.
    const FOS_7_0_OUT_OF_SYNC: &str = "HA Health Status: OK
Model: FortiGate-VM64
Mode: HA A-P
Group: 0
Debug: 0
Cluster Uptime: 0 days 2:24:46
Cluster state change time: 2026-04-29 13:17:03
Primary selected using:
    <2026/04/29 13:17:03> FAKEFGVM0000001 is selected as the primary because its uptime is larger than peer member FAKEFGVM0000002.
    <2026/04/29 12:37:17> FAKEFGVM0000001 is selected as the primary because it's the only member in the cluster.
ses_pickup: disable
override: disable
Configuration Status:
    FAKEFGVM0000001(updated 0 seconds ago): in-sync
    FAKEFGVM0000002(updated 3 seconds ago): out-of-sync
System Usage stats:
    FAKEFGVM0000001(updated 0 seconds ago):
        sessions=11, average-cpu-user/nice/system/idle=1%/0%/0%/99%, memory=67%
    FAKEFGVM0000002(updated 3 seconds ago):
        sessions=0, average-cpu-user/nice/system/idle=0%/0%/0%/100%, memory=65%
HBDEV stats:
    FAKEFGVM0000001(updated 0 seconds ago):
        port2: physical/1000auto, up, rx-bytes/packets/dropped/errors=22257271/64684/0/0, tx=24404848/69893/0/0
        port4: physical/1000auto, up, rx-bytes/packets/dropped/errors=12026623/29407/0/0, tx=12200664/29417/0/0
    FAKEFGVM0000002(updated 3 seconds ago):
        port2: physical/1000auto, up, rx-bytes/packets/dropped/errors=24401109/69877/0/0, tx=22245634/64666/0/0
        port4: physical/1000auto, up, rx-bytes/packets/dropped/errors=12195025/29401/0/0, tx=12018480/29390/0/0
MONDEV stats:
    FAKEFGVM0000001(updated 0 seconds ago):
        port3: physical/1000auto, up, rx-bytes/packets/dropped/errors=4610/15/0/0, tx=1224/21/0/0
    FAKEFGVM0000002(updated 3 seconds ago):
        port3: physical/1000auto, up, rx-bytes/packets/dropped/errors=1200/20/0/0, tx=630/10/0/0
Primary     : FW-P            , FAKEFGVM0000001, HA cluster index = 0
Secondary   : FW-S            , FAKEFGVM0000002, HA cluster index = 1
number of vcluster: 1
vcluster 1: work 169.254.0.1
Primary: FAKEFGVM0000001, HA operating index = 0
Secondary: FAKEFGVM0000002, HA operating index = 1
";

    #[test]
    fn fortios_7_0_and_7_2_an_out_of_sync_secondary() {
        let rows = fortios_ha_status(FOS_7_0_OUT_OF_SYNC);
        let c = cluster(&rows);
        assert_eq!(text(c, "out_of_sync"), "1");
        assert_eq!(text(c, "in_sync"), "1");
        assert_eq!(
            text(c, "last_failover_reason"),
            "its uptime is larger than peer member FAKEFGVM0000002"
        );
        let m = of_kind(&rows, "member");
        assert_eq!(field(&m, "sync"), ["in-sync", "out-of-sync"]);
        assert_eq!(field(&m, "member"), ["FW-P", "FW-S"]);
        assert_eq!(field(&m, "role"), ["primary", "secondary"]);
        assert_eq!(field(&of_kind(&rows, "heartbeat"), "interface").len(), 4);
    }

    #[test]
    fn the_older_master_and_slave_lines_name_the_roles() {
        let raw = FOS_7_0_OUT_OF_SYNC
            .replace("Primary     :", "Master:")
            .replace("Secondary   :", "Slave :");
        let m = fortios_ha_status(&raw);
        let m = of_kind(&m, "member");
        assert_eq!(field(&m, "role"), ["primary", "secondary"]);
        assert_eq!(field(&m, "member"), ["FW-P", "FW-S"]);
    }

    // The 7.4 guide's virtual-cluster example: group name and id, checksum
    // dumps, a health status over several lines, the selection per virtual
    // cluster and `override:` per virtual cluster. Invented serials.
    const FOS_7_4_VCLUSTERS: &str = "HA Health Status:
    WARNING: FAKEFG101F00007 has hbdev down;
    WARNING: FAKEFG101F00009 has hbdev down;
Model: FortiGate-101F
Mode: HA A-P
Group Name: DOCS-HA
Group ID: 5
Debug: 0
Cluster Uptime: 0 days 0:8:29
Cluster state change time: 2026-05-24 15:00:56
Primary selected using:
  virtual cluster 1:
<2026/05/24 14:53:11> vcluster-1: FAKEFG101F00007 is selected as the primary because its override priority is larger than peer member FAKEFG101F00009.
  virtual cluster 2:
<2026/05/24 15:00:56> vcluster-2: FAKEFG101F00009 is selected as the primary because its override priority is larger than peer member FAKEFG101F00007.
<2026/05/24 15:00:55> vcluster-2: FAKEFG101F00007 is selected as the primary because its override priority is larger than peer member FAKEFG101F00009.
ses_pickup: disable
override:
    vcluster_1 disable
    vcluster_2 disable
Configuration Status:
    FAKEFG101F00007(updated 2 seconds ago): in-sync
    FAKEFG101F00007 chksum dump: bb 79 03 7c bf 28 16 dc 14 99 23 9f 53 94 1a f0
    FAKEFG101F00009(updated 1 seconds ago): out-of-sync
    FAKEFG101F00009 chksum dump: 92 24 8c 43 db ed a3 f2 6f 6c cc 06 56 f5 0f 76
System Usage stats:
    FAKEFG101F00007(updated 2 seconds ago):
        sessions=11, average-cpu-user/nice/system/idle=0%/0%/0%/99%, memory=33%
    FAKEFG101F00009(updated 1 seconds ago):
        sessions=0, average-cpu-user/nice/system/idle=0%/0%/0%/99%, memory=32%
HBDEV stats:
    FAKEFG101F00007(updated 2 seconds ago):
        ha1: physical/1000auto, up, rx-bytes/packets/dropped/errors=8490968/16615/0/0, tx=3116622/7352/0/0
        ha2: physical/00, down, rx-bytes/packets/dropped/errors=0/0/0/0, tx=0/0/0/0
    FAKEFG101F00009(updated 1 seconds ago):
        ha1: physical/1000auto, up, rx-bytes/packets/dropped/errors=7359328/16036/0/0, tx=4369340/8183/0/0
        ha2: physical/00, down, rx-bytes/packets/dropped/errors=0/0/0/0, tx=0/0/0/0
Primary     : FortiGate-101F  , FAKEFG101F00007, HA cluster index = 0
Secondary   : FortiGate-101F  , FAKEFG101F00009, HA cluster index = 1
number of vcluster: 2
vcluster 1: work 169.254.0.1
Primary: FAKEFG101F00007, HA operating index = 0
Secondary: FAKEFG101F00009, HA operating index = 1
vcluster 2: standby 169.254.0.2
Secondary: FAKEFG101F00007, HA operating index = 1
Primary: FAKEFG101F00009, HA operating index = 0
";

    #[test]
    fn fortios_7_4_virtual_clusters_checksums_and_warnings() {
        let rows = fortios_ha_status(FOS_7_4_VCLUSTERS);
        let c = cluster(&rows);
        assert_eq!(
            text(c, "ha_health"),
            "WARNING: FAKEFG101F00007 has hbdev down; WARNING: FAKEFG101F00009 has hbdev down;"
        );
        assert_eq!(text(c, "model"), "FortiGate-101F");
        assert_eq!(text(c, "group_name"), "DOCS-HA");
        assert_eq!(text(c, "group_id"), "5");
        assert_eq!(
            text(c, "override"),
            "vcluster_1 disable, vcluster_2 disable"
        );
        assert_eq!(text(c, "members"), "2");
        assert_eq!(text(c, "out_of_sync"), "1");
        assert_eq!(text(c, "heartbeat_down"), "2");
        assert_eq!(text(c, "last_failover_at"), "2026/05/24 15:00:56");
        assert_eq!(
            text(c, "last_failover_reason"),
            "its override priority is larger than peer member FAKEFG101F00007"
        );
        let m = of_kind(&rows, "member");
        assert_eq!(m.len(), 2);
        // The cluster's own roles stand; a virtual cluster's swapped ones do not.
        assert_eq!(field(&m, "role"), ["primary", "secondary"]);
        assert_eq!(field(&m, "sync"), ["in-sync", "out-of-sync"]);
        assert_eq!(
            field(&m, "checksum"),
            [
                "bb 79 03 7c bf 28 16 dc 14 99 23 9f 53 94 1a f0",
                "92 24 8c 43 db ed a3 f2 6f 6c cc 06 56 f5 0f 76"
            ]
        );
        let hb = of_kind(&rows, "heartbeat");
        assert_eq!(field(&hb, "state"), ["up", "down", "up", "down"]);
    }

    #[test]
    fn fortios_7_4_a_lost_secondary() {
        // The health line Fortinet documents for a member that left the
        // cluster, on 7.4's layout; the primary is the only member left.
        let raw = "HA Health Status:
    ERROR: FAKEFGT100F002 is lost @ 2026/12/01 09:41:07
Model: FortiGate-100F
Mode: HA A-P
Group Name: BR-HA
Group ID: 0
Debug: 0
Cluster Uptime: 86 days 1:16:43
Cluster state change time: 2026-12-01 09:41:07
Primary selected using:
    <2026/12/01 09:41:07> vcluster-1: FAKEFGT100F001 is selected as the primary because it's the only member in the cluster.
    <2026/09/07 08:14:22> vcluster-1: FAKEFGT100F001 is selected as the primary because its priority is larger than peer member FAKEFGT100F002.
ses_pickup: disable
override: disable
Configuration Status:
    FAKEFGT100F001(updated 1 seconds ago): in-sync
    FAKEFGT100F001 chksum dump: 4c 70 36 0b 3e 81 1a 18 7d 69 0a 0f 06 5d 5f ec
System Usage stats:
    FAKEFGT100F001(updated 1 seconds ago):
        sessions=48, npu-sessions=6, average-cpu-user/nice/system/idle=1%/0%/1%/97%, memory=34%
HBDEV stats:
    FAKEFGT100F001(updated 1 seconds ago):
        ha1: physical/1000auto, up, rx-bytes/packets/dropped/errors=1902877112/12884531/0/0, tx=2203119804/13090017/0/0
        ha2: physical/1000auto, up, rx-bytes/packets/dropped/errors=1899102332/12880110/0/0, tx=2200981230/13088120/0/0
Primary     : FGT-1          , FAKEFGT100F001, HA cluster index = 0
number of vcluster: 1
vcluster 1: work 169.254.0.1
Primary: FAKEFGT100F001, HA operating index = 0
";
        let rows = fortios_ha_status(raw);
        let c = cluster(&rows);
        assert_eq!(text(c, "mode"), "a-p");
        assert_eq!(text(c, "members"), "1");
        assert_eq!(text(c, "lost"), "FAKEFGT100F002");
        assert_eq!(
            text(c, "ha_health"),
            "ERROR: FAKEFGT100F002 is lost @ 2026/12/01 09:41:07"
        );
        assert_eq!(text(c, "last_failover_at"), "2026/12/01 09:41:07");
        assert_eq!(
            text(c, "last_failover_reason"),
            "it's the only member in the cluster"
        );
        assert_eq!(field(&of_kind(&rows, "member"), "role"), ["primary"]);
    }

    #[test]
    fn a_standalone_unit_is_one_cluster_row_with_no_members() {
        // 6.x's standalone layout (ntc's captured fixture) and 7.4's, where
        // the group has a name line and an id line.
        for raw in [
            "HA Health Status: OK
Model: FortiGate-60F
Mode: Standalone
Group: 0
Debug: 0
Cluster Uptime: 0 days 0:0:0
Cluster state change time: N/A
ses_pickup: enable, ses_pickup_delay=disable
override: enable
System Usage stats:
HBDEV stats:
number of vcluster: 0
",
            "HA Health Status: OK
Model: FortiGate-60F
Mode: Standalone
Group Name:
Group ID: 0
Debug: 0
Cluster Uptime: 0 days 0h:0m:0s
Cluster state change time: N/A
ses_pickup: disable
override: disable
System Usage stats:
HBDEV stats:
number of member: 0
number of vcluster: 0
",
        ] {
            let rows = fortios_ha_status(raw);
            assert_eq!(rows.len(), 1, "{rows:?}");
            let c = cluster(&rows);
            assert_eq!(text(c, "mode"), "standalone");
            assert_eq!(text(c, "members"), "0");
            assert_eq!(text(c, "ha_health"), "OK");
            assert_eq!(text(c, "primary"), "");
        }
    }

    #[test]
    fn the_simulated_fortigate_s_reply_reads_whole() {
        let raw = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../corelens-sim/networks/branch-fortigate/fgt-1/get-system-ha-status.txt"),
        )
        .unwrap();
        let rows = fortios_ha_status(&raw);
        let c = cluster(&rows);
        assert_eq!(text(c, "group_name"), "BR-HA");
        assert_eq!(text(c, "members"), "2");
        assert_eq!(text(c, "in_sync"), "2");
        let m = of_kind(&rows, "member");
        assert_eq!(field(&m, "member"), ["FGT-1", "FGT-2"]);
        assert_eq!(field(&of_kind(&rows, "heartbeat"), "state"), ["up"; 4]);
        assert_eq!(of_kind(&rows, "monitor").len(), 6);
    }

    /// The routes a packet is not sent by say nothing of it: a discard kept
    /// as a backup, and another table's own.
    #[test]
    fn a_junos_discard_counts_only_as_the_active_route_of_the_table_in_use() {
        let head = |t: &str| {
            format!("\n{t}: 9 destinations, 10 routes (9 active, 0 holddown, 0 hidden)\n+ = Active Route, - = Last Active, * = Both\n\n")
        };
        let bgp = "0.0.0.0/0          *[BGP/170] 1d 02:03:04, localpref 100\n                      AS path: 64500 I, validation-state: unverified\n                    >  to 192.0.2.1 via ge-0/0/0.0\n";
        let backup =
            "                    [Static/250] 2w0d 10:00:00\n                       Discard\n";
        let discard =
            "0.0.0.0/0          *[Static/5] 3w0d 04:11:09\n                       Discard\n";
        let dropped = |raw: &str| {
            junos_show_route(raw)
                .iter()
                .any(|r| text(r, "used") == "yes" && text(r, "drop") == "yes")
        };
        let global = head("inet.0");
        let tenant = head("TENANT.inet.0");
        assert!(dropped(&format!("{global}{discard}")));
        assert!(!dropped(&format!("{global}{bgp}{backup}")));
        assert!(!dropped(&format!("{global}{bgp}{tenant}{discard}")));
        // The management instance's own default does not hide a null route.
        assert!(dropped(&format!(
            "{global}{discard}{}{bgp}",
            head("mgmt_junos.inet.0")
        )));
        // Without a global route, only what every table says is known.
        assert!(dropped(&format!("{tenant}{discard}")));
        assert!(!dropped(&format!(
            "{tenant}{discard}{}{bgp}",
            head("OTHER.inet.0")
        )));
        let rows = junos_show_route(&format!("{global}{bgp}{backup}"));
        assert_eq!(rows.len(), 1);
        assert_eq!(text(&rows[0], "interface"), "ge-0/0/0.0");
        assert!(junos_show_route("\n").is_empty());
    }

    #[test]
    fn every_reader_is_named_and_unverified() {
        for n in NAMES {
            assert!(read(n, "").is_some());
            assert_eq!(verified_against_hardware(n), Some(false));
        }
        assert!(read("no_such_reader", "").is_none());
    }
}
