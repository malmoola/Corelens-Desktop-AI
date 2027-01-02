//! Schema 6: the discovery tables the catalog-driven collector
//! fills. Every row carries `run_id`, `device_id` and `collected_at`; the
//! typed tables carry the spec's columns as TEXT plus `extra`, the JSON of
//! whatever the parser returned beyond them. Raw replies are not in here:
//! they go, redacted, to the run's diagnostic folder when the operator
//! asked for one, and `command_log.raw_ref` points at the file.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

/// The typed tables and their columns — the same names `corelens_collect::tables` emits.
pub const TABLES: &[(&str, &[&str])] = &[
    (
        "device",
        &[
            "hostname",
            "vendor",
            "os_version",
            "model",
            "serial",
            "mgmt_ip",
            "uptime",
            "base_mac",
        ],
    ),
    (
        "interface",
        &[
            "name",
            "admin",
            "oper",
            "speed",
            "duplex",
            "mac",
            "descr",
            "mtu",
            "vlan",
            "mode",
            "lag_parent",
        ],
    ),
    (
        "ip_address",
        &["interface", "ip", "prefixlen", "vrf", "kind"],
    ),
    (
        "neighbor",
        &[
            "local_if",
            "proto",
            "rem_sysname",
            "rem_chassis_id",
            "rem_port_id",
            "rem_port_descr",
            "rem_mgmt_ip",
            "rem_platform",
            "rem_caps",
        ],
    ),
    ("mac_table", &["vlan", "mac", "interface", "type", "age"]),
    ("arp", &["vrf", "ip", "mac", "interface", "age"]),
    ("vlan", &["vlan_id", "name", "state", "ports"]),
    ("lag", &["name", "proto", "members", "state"]),
    (
        "stp",
        &[
            "instance",
            "root_bridge",
            "root_port",
            "bridge_prio",
            "interface",
            "role",
            "state",
            "cost",
        ],
    ),
    (
        "vrf",
        &["name", "rd", "rt_import", "rt_export", "interfaces"],
    ),
    (
        "route",
        &[
            "vrf",
            "prefix",
            "mask",
            "proto",
            "ad",
            "metric",
            "next_hop",
            "interface",
            "age",
        ],
    ),
    // The forwarding table, the RIB's columns plus a label and the adjacency kind.
    (
        "fib",
        &[
            "vrf",
            "prefix",
            "mask",
            "proto",
            "ad",
            "metric",
            "next_hop",
            "interface",
            "label",
            "adjacency",
        ],
    ),
    (
        "routing_neighbor",
        &[
            "vrf",
            "proto",
            "neighbor_id",
            "neighbor_ip",
            "local_if",
            "state",
            "area_or_as",
            "uptime",
        ],
    ),
    (
        "fhrp",
        &[
            "proto",
            "group",
            "interface",
            "vip",
            "prio",
            "state",
            "peer_ip",
        ],
    ),
    // A policy that sends the packet to another table (Junos's
    // filter-based forwarding, IOS's `set vrf`).
    (
        "policy_route",
        &[
            "vrf",
            "seq",
            "in_if",
            "src",
            "dst",
            "proto",
            "port",
            "action_nh",
            "action_if",
            "action_vrf",
        ],
    ),
    (
        "nat_rule",
        &[
            "seq",
            "type",
            "orig_src",
            "orig_dst",
            "trans_src",
            "trans_dst",
            "in_zone_if",
            "out_zone_if",
            "service",
        ],
    ),
    ("fw_zone", &["name", "interfaces"]),
    (
        "fw_policy",
        &[
            "seq",
            "name",
            "src_zones",
            "dst_zones",
            "src_addr",
            "dst_addr",
            "services",
            "action",
            "enabled",
            // A policy's own source NAT and the address pool it takes from.
            "nat",
            "pool",
        ],
    ),
    // Where a policy applies, and the objects rules name.
    ("fw_binding", &["policy", "interface", "direction"]),
    (
        "fw_object",
        &[
            "name",
            "kind",
            "type",
            "host",
            "network",
            "mask",
            "range_start",
            "range_end",
            "member",
            "protocol",
            "port_op",
            "port_start",
            "port_end",
            "fqdn",
        ],
    ),
    (
        "tunnel",
        &["name", "kind", "local_ip", "remote_ip", "state"],
    ),
    // A trunk's VLANs, as the switch reports them: allowed, active, and
    // forwarding and not pruned, beside its native VLAN.
    (
        "trunk",
        &[
            "interface",
            "mode",
            "encapsulation",
            "status",
            "native_vlan",
            "allowed_vlans",
            "active_vlans",
            "forwarding_vlans",
        ],
    ),
    // Access lists, a rule a row with its hit count.
    (
        "acl",
        &[
            "name", "type", "seq", "action", "proto", "src", "src_port", "dst", "dst_port", "hits",
        ],
    ),
    // RADIUS and TACACS+ servers and whether the device holds them up.
    (
        "aaa_server",
        &[
            "proto",
            "name",
            "address",
            "auth_port",
            "acct_port",
            "state",
        ],
    ),
    (
        "ha_pair",
        &[
            "kind",
            "member",
            "role",
            "mac",
            "model",
            "serial",
            "peer_link",
        ],
    ),
    // Nbr_ip, nbr_chassis, nbr_platform and local_port, which the
    // builder read and nothing stored; nbr_port_id, the switch port's own
    // name beside its description.
    (
        "ap",
        &[
            "ap_name",
            "ap_ip",
            "ap_mac",
            "model",
            "nbr_switch",
            "nbr_port",
            "state",
            "nbr_ip",
            "nbr_chassis",
            "nbr_platform",
            "local_port",
            "nbr_port_id",
        ],
    ),
    (
        "endpoint",
        &["mac", "ip", "vlan", "switch", "port", "seen_via"],
    ),
    (
        "poe",
        &[
            "interface",
            "admin",
            "oper",
            "watts",
            "device",
            "class",
            "max",
        ],
    ),
    (
        "port_auth",
        &[
            "interface",
            "mac",
            "method",
            "domain",
            "status",
            "session",
            "user",
        ],
    ),
    (
        "endpoint_profile",
        &[
            "mac",
            "interface",
            "host_name",
            "vendor_class",
            "platform",
            "system_name",
            "system_description",
            "capabilities",
            "user_agent",
        ],
    ),
];

/// The migration: the run, device and command log tables, and one typed
/// table per entry of `TABLES`. `IF NOT EXISTS` throughout, so a database
/// that already has them is left alone.
pub fn discovery_tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS collection_runs (
            id TEXT PRIMARY KEY,
            project_id TEXT NOT NULL,
            seed TEXT NOT NULL,
            started_ms INTEGER NOT NULL,
            finished_ms INTEGER,
            status TEXT NOT NULL,
            plan_only INTEGER NOT NULL DEFAULT 0,
            diagnostic_dir TEXT,
            source TEXT NOT NULL DEFAULT 'live',
            left_out TEXT,
            scope TEXT
        );
        CREATE INDEX IF NOT EXISTS collection_runs_project ON collection_runs (project_id, started_ms);

        CREATE TABLE IF NOT EXISTS collection_devices (
            run_id TEXT NOT NULL REFERENCES collection_runs (id) ON DELETE CASCADE,
            device_id TEXT NOT NULL,
            host TEXT NOT NULL,
            os TEXT,
            role TEXT,
            caps TEXT NOT NULL DEFAULT '[]',
            version_text TEXT NOT NULL DEFAULT '',
            prompt TEXT NOT NULL DEFAULT '',
            context_kind TEXT,
            contexts TEXT NOT NULL DEFAULT '[]',
            failure TEXT,
            log TEXT NOT NULL DEFAULT '[]',
            plan TEXT,
            collected_at INTEGER NOT NULL,
            PRIMARY KEY (run_id, device_id)
        );

        CREATE TABLE IF NOT EXISTS command_log (
            run_id TEXT NOT NULL REFERENCES collection_runs (id) ON DELETE CASCADE,
            device_id TEXT NOT NULL,
            seq INTEGER NOT NULL,
            step_id TEXT NOT NULL,
            cmd TEXT NOT NULL,
            kind TEXT NOT NULL,
            context_kind TEXT,
            context_name TEXT,
            gate TEXT NOT NULL DEFAULT '',
            parser TEXT NOT NULL DEFAULT '',
            feeds TEXT NOT NULL DEFAULT '[]',
            status TEXT NOT NULL,
            duration_ms INTEGER NOT NULL DEFAULT 0,
            rows INTEGER NOT NULL DEFAULT 0,
            raw_ref TEXT,
            error TEXT,
            verified TEXT,
            collected_at INTEGER NOT NULL,
            PRIMARY KEY (run_id, device_id, seq)
        );
        "#,
    )?;
    for (table, columns) in TABLES {
        let cols: Vec<String> = columns.iter().map(|c| format!("\"{c}\" TEXT")).collect();
        conn.execute_batch(&format!(
            "CREATE TABLE IF NOT EXISTS d_{table} (
                run_id TEXT NOT NULL REFERENCES collection_runs (id) ON DELETE CASCADE,
                device_id TEXT NOT NULL,
                command_id TEXT NOT NULL,
                {},
                extra TEXT NOT NULL DEFAULT '{{}}',
                collected_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS d_{table}_run ON d_{table} (run_id, device_id);",
            cols.join(",\n                ")
        ))?;
    }
    Ok(())
}

/// A column added to a typed table after a database was made:
/// `CREATE TABLE IF NOT EXISTS` leaves an existing table as it was, so each
/// of `TABLES`' columns is checked for and added.
pub fn typed_columns(conn: &Connection) -> rusqlite::Result<()> {
    for (table, columns) in TABLES {
        let have: Vec<String> = conn
            .prepare(&format!("PRAGMA table_info(d_{table})"))?
            .query_map([], |r| r.get::<_, String>(1))?
            .filter_map(|r| r.ok())
            .collect();
        for col in *columns {
            if !have.iter().any(|c| c == col) {
                conn.execute(
                    &format!("ALTER TABLE d_{table} ADD COLUMN \"{col}\" TEXT"),
                    [],
                )?;
            }
        }
    }
    Ok(())
}

/// How many of a project's newest collection runs keep their replies.
/// Older runs keep their facts and their command log; the reply text is
/// what goes, because it is most of the database's size.
pub const RAW_KEPT_RUNS: usize = 10;

/// Every reply of a run, as it was answered (redacted by the caller before
/// it gets here), so the evidence a fact rests on outlives its parsing.
/// Keyed by the run and the command log's `raw_ref`; deflate-compressed.
pub fn raw_table(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS command_raw (
            run_id TEXT NOT NULL REFERENCES collection_runs (id) ON DELETE CASCADE,
            raw_ref TEXT NOT NULL,
            body BLOB NOT NULL,
            PRIMARY KEY (run_id, raw_ref)
        );",
    )
}

pub fn write_raw(
    conn: &Connection,
    run_id: &str,
    raw_ref: &str,
    text: &str,
) -> rusqlite::Result<()> {
    use std::io::Write;
    let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(text.as_bytes())
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    let body = z
        .finish()
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    conn.execute(
        "INSERT OR REPLACE INTO command_raw (run_id, raw_ref, body) VALUES (?1, ?2, ?3)",
        params![run_id, raw_ref, body],
    )?;
    Ok(())
}

pub fn read_raw(
    conn: &Connection,
    run_id: &str,
    raw_ref: &str,
) -> rusqlite::Result<Option<String>> {
    use std::io::Read;
    let body: Option<Vec<u8>> = conn
        .query_row(
            "SELECT body FROM command_raw WHERE run_id = ?1 AND raw_ref = ?2",
            params![run_id, raw_ref],
            |r| r.get(0),
        )
        .optional()?;
    let Some(body) = body else { return Ok(None) };
    let mut text = String::new();
    flate2::read::DeflateDecoder::new(body.as_slice())
        .read_to_string(&mut text)
        .map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Blob, Box::new(e))
        })?;
    Ok(Some(text))
}

/// Drops the replies of every run of `project_id` but the newest `keep`
/// and those pinned.
pub fn prune_raw(conn: &Connection, project_id: &str, keep: usize) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM command_raw WHERE run_id IN (
            SELECT id FROM collection_runs WHERE project_id = ?1
            AND id NOT IN (SELECT id FROM collection_runs WHERE project_id = ?1 ORDER BY started_ms DESC, id DESC LIMIT ?2)
            AND id NOT IN (SELECT run_id FROM run_marks WHERE pinned = 1))",
        params![project_id, keep as i64],
    )
}

/// How many runs of a project may be pinned. A pinned run keeps its
/// replies on top of the newest `RAW_KEPT_RUNS`.
pub const MAX_PINNED_RUNS: usize = 20;

/// The longest note a mark keeps, in characters.
pub const MARK_NOTE_MAX: usize = 500;

/// What the engineer said about a run: that the network was working when
/// it was taken (`known_good`), that its replies are to be kept
/// (`pinned`), and a note. One row per marked run; it goes with the run.
pub fn run_marks_table(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS run_marks (
            run_id TEXT PRIMARY KEY REFERENCES collection_runs (id) ON DELETE CASCADE,
            known_good INTEGER NOT NULL DEFAULT 0,
            pinned INTEGER NOT NULL DEFAULT 0,
            note TEXT NOT NULL DEFAULT '',
            marked_at INTEGER NOT NULL
        );",
    )
}

/// A run's mark.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunMark {
    pub known_good: bool,
    pub pinned: bool,
    pub note: String,
    pub marked_at: i64,
}

/// Every mark of a project's runs, by run.
pub fn run_marks(
    conn: &Connection,
    project_id: &str,
) -> rusqlite::Result<std::collections::BTreeMap<String, RunMark>> {
    let mut stmt = conn.prepare(
        "SELECT m.run_id, m.known_good, m.pinned, m.note, m.marked_at FROM run_marks m
         JOIN collection_runs r ON r.id = m.run_id WHERE r.project_id = ?1",
    )?;
    let rows = stmt.query_map(params![project_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            RunMark {
                known_good: r.get::<_, i64>(1)? != 0,
                pinned: r.get::<_, i64>(2)? != 0,
                note: r.get(3)?,
                marked_at: r.get(4)?,
            },
        ))
    })?;
    rows.collect()
}

/// Sets a run's mark, or removes it when it says nothing. Refused for a
/// run that does not exist, a run that only planned its commands, a note
/// longer than `MARK_NOTE_MAX`, a new pin on a finished run that holds no
/// reply any more, and a pin past `MAX_PINNED_RUNS` in its project. The
/// note is stored as given: the caller makes it safe first.
pub fn set_run_mark(
    conn: &Connection,
    run_id: &str,
    known_good: bool,
    pinned: bool,
    note: &str,
    at: i64,
) -> Result<Option<RunMark>, String> {
    let err = |e: rusqlite::Error| e.to_string();
    let run: Option<(String, bool, bool)> = conn
        .query_row("SELECT project_id, plan_only, finished_ms IS NOT NULL FROM collection_runs WHERE id = ?1", params![run_id], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? != 0, r.get(2)?)))
        .optional()
        .map_err(err)?;
    let Some((project_id, plan_only, finished)) = run else {
        return Err("That collection run no longer exists.".into());
    };
    let note = note.trim();
    if note.chars().count() > MARK_NOTE_MAX {
        return Err(format!(
            "A run's note is at most {MARK_NOTE_MAX} characters."
        ));
    }
    if !known_good && !pinned && note.is_empty() {
        conn.execute("DELETE FROM run_marks WHERE run_id = ?1", params![run_id])
            .map_err(err)?;
        return Ok(None);
    }
    if plan_only {
        return Err("That run only planned its commands: it has nothing to mark or keep.".into());
    }
    if pinned && finished {
        // A finished run with no reply kept has nothing a pin could keep:
        // pushed out of the newest runs before it was pinned, or none
        // stored. One already pinned keeps its pin.
        let already: bool = conn
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM run_marks WHERE run_id = ?1 AND pinned = 1)",
                params![run_id],
                |r| r.get(0),
            )
            .map_err(err)?;
        let holds: bool = conn
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM command_raw WHERE run_id = ?1)",
                params![run_id],
                |r| r.get(0),
            )
            .map_err(err)?;
        if !already && !holds {
            return Err("That run no longer holds its replies, so pinning it would keep nothing. It can still be marked known-good.".into());
        }
    }
    if pinned {
        let others: i64 = conn
            .query_row("SELECT COUNT(*) FROM run_marks m JOIN collection_runs r ON r.id = m.run_id WHERE r.project_id = ?1 AND m.pinned = 1 AND m.run_id <> ?2", params![project_id, run_id], |r| r.get(0))
            .map_err(err)?;
        if others as usize >= MAX_PINNED_RUNS {
            return Err(format!("At most {MAX_PINNED_RUNS} runs of a project can be pinned. Unpin one to pin this run."));
        }
    }
    conn.execute(
        "INSERT INTO run_marks (run_id, known_good, pinned, note, marked_at) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (run_id) DO UPDATE SET known_good = excluded.known_good, pinned = excluded.pinned, note = excluded.note, marked_at = excluded.marked_at",
        params![run_id, known_good as i64, pinned as i64, note, at],
    )
    .map_err(err)?;
    Ok(Some(RunMark {
        known_good,
        pinned,
        note: note.to_string(),
        marked_at: at,
    }))
}

/// What a run did not visit, kept with the run: a column added to
/// `collection_runs` after databases were made.
/// Where each fact came from, added after databases were made: every
/// typed table's `command_seq` (the command log's line) and `ran_at` (when
/// the reply arrived), and the command log's own `ran_at`. A fact cites the
/// command and the moment it rests on.
pub fn provenance_columns(conn: &Connection) -> rusqlite::Result<()> {
    let has = |table: &str, col: &str| -> rusqlite::Result<bool> {
        let cols: Vec<String> = conn
            .prepare(&format!("PRAGMA table_info({table})"))?
            .query_map([], |r| r.get::<_, String>(1))?
            .filter_map(|r| r.ok())
            .collect();
        Ok(cols.iter().any(|c| c == col))
    };
    if !has("command_log", "ran_at")? {
        conn.execute("ALTER TABLE command_log ADD COLUMN ran_at INTEGER", [])?;
    }
    for (table, _) in TABLES {
        let t = format!("d_{table}");
        if !has(&t, "command_seq")? {
            conn.execute(
                &format!("ALTER TABLE {t} ADD COLUMN command_seq INTEGER"),
                [],
            )?;
        }
        if !has(&t, "ran_at")? {
            conn.execute(&format!("ALTER TABLE {t} ADD COLUMN ran_at INTEGER"), [])?;
        }
    }
    Ok(())
}

pub fn run_columns(conn: &Connection) -> rusqlite::Result<()> {
    let have: Vec<String> = conn
        .prepare("PRAGMA table_info(collection_runs)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .filter_map(|r| r.ok())
        .collect();
    if !have.iter().any(|c| c == "left_out") {
        conn.execute("ALTER TABLE collection_runs ADD COLUMN left_out TEXT", [])?;
    }
    // What a live run was pointed at, so it can be collected again.
    if !have.iter().any(|c| c == "scope") {
        conn.execute("ALTER TABLE collection_runs ADD COLUMN scope TEXT", [])?;
    }
    Ok(())
}

/// The port of its own each device was logged in to on, and whether over
/// telnet. Nought for a device the run knows no port of (reached through
/// another's `ssh`, read over an API, not logged in to), and null for every
/// device of a run from before this was kept.
pub fn login_port_columns(conn: &Connection) -> rusqlite::Result<()> {
    let have: Vec<String> = conn
        .prepare("PRAGMA table_info(collection_devices)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .filter_map(|r| r.ok())
        .collect();
    for col in ["login_port", "login_telnet"] {
        if !have.iter().any(|c| c == col) {
            conn.execute(
                &format!("ALTER TABLE collection_devices ADD COLUMN {col} INTEGER"),
                [],
            )?;
        }
    }
    Ok(())
}

/// Keeps the port a run's device was logged in to on.
pub fn set_login_port(
    conn: &Connection,
    run_id: &str,
    device_id: &str,
    port: u16,
    telnet: bool,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE collection_devices SET login_port = ?3, login_telnet = ?4 WHERE run_id = ?1 AND device_id = ?2",
        params![run_id, device_id, port, telnet],
    )?;
    Ok(())
}

/// Says that the run knows no port of a device: what the run was pointed at
/// is then not taken for one, as it is for a run that kept neither.
pub fn set_no_login_port(conn: &Connection, run_id: &str, device_id: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE collection_devices SET login_port = 0, login_telnet = NULL WHERE run_id = ?1 AND device_id = ?2",
        params![run_id, device_id],
    )?;
    Ok(())
}

/// The port each device of a run was logged in to on, by its id in the
/// run, and whether over telnet; not a device it knows none of.
pub fn login_ports(
    conn: &Connection,
    run_id: &str,
) -> rusqlite::Result<std::collections::BTreeMap<String, (u16, bool)>> {
    let mut stmt = conn.prepare("SELECT device_id, login_port, COALESCE(login_telnet, 0) FROM collection_devices WHERE run_id = ?1 AND login_port > 0")?;
    let rows = stmt.query_map(params![run_id], |r| {
        Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?)))
    })?;
    rows.collect()
}

/// The SSH port each device of a run answered on, by its id in the run:
/// the one it was logged in to on, or, in a run from before that was kept,
/// the one the whole run was pointed at.
pub fn ssh_ports_met(
    conn: &Connection,
    run_id: &str,
) -> rusqlite::Result<std::collections::BTreeMap<String, u16>> {
    let mut stmt = conn.prepare(
        "SELECT d.device_id, COALESCE(d.login_port, json_extract(r.scope, '$.port'))
         FROM collection_devices d JOIN collection_runs r ON r.id = d.run_id
         WHERE d.run_id = ?1
           AND COALESCE(d.login_port, json_extract(r.scope, '$.port')) > 0
           AND COALESCE(d.login_telnet, COALESCE(json_extract(r.scope, '$.transport'), 'ssh') = 'telnet') = 0
           AND (d.login_port IS NOT NULL OR (d.failure IS NULL AND r.source = 'live'))",
    )?;
    let rows = stmt.query_map(params![run_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}

/// Stamps a run with what it was pointed at: the targets, limits, subnets
/// and saved logins by vault id. Never a secret: the collection's input
/// carries none.
pub fn set_scope(conn: &Connection, run_id: &str, scope: &impl Serialize) -> rusqlite::Result<()> {
    let json = serde_json::to_string(scope).unwrap_or_else(|_| "null".into());
    conn.execute(
        "UPDATE collection_runs SET scope = ?2 WHERE id = ?1",
        params![run_id, json],
    )?;
    Ok(())
}

/// An address a device named that the run did not visit, and why.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NotFollowed {
    pub address: String,
    pub reason: String,
    /// A host's, by the tables that place it: worked out when the topology
    /// is built, not kept with the run.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub host: bool,
}

/// What a run left unvisited: the device limit when that is what ended
/// it with addresses still waiting, and every neighbour not followed with
/// its reason (the limit, the hops, the subnet boundary, a kind not logged
/// into, no address to reach it on).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LeftOut {
    pub device_limit: Option<usize>,
    #[serde(default)]
    pub not_followed: Vec<NotFollowed>,
    /// What the run's tables named and nothing follows: routing
    /// neighbours, ARP entries with a network maker's MAC, routed networks
    /// no subnet of the run covers. Worked out when the topology is built,
    /// not kept with the run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unreached: Vec<corelens_topology::unreached::Unreached>,
}

pub fn set_left_out(conn: &Connection, run_id: &str, left: &LeftOut) -> rusqlite::Result<()> {
    let json = serde_json::to_string(left).unwrap_or_else(|_| "{}".into());
    conn.execute(
        "UPDATE collection_runs SET left_out = ?2 WHERE id = ?1",
        params![run_id, json],
    )?;
    Ok(())
}

/// What the run left unvisited; nothing, for a run from before this was kept.
pub fn left_out(conn: &Connection, run_id: &str) -> rusqlite::Result<LeftOut> {
    let json: Option<String> = conn
        .query_row(
            "SELECT left_out FROM collection_runs WHERE id = ?1",
            params![run_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    Ok(json
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default())
}

/// Schema 7: which engine answered each command (`engine`), and two
/// columns earlier versions filled while they read every reply with two
/// parsers: the verdict (`match`, `mismatch` or `error`) and what differed
/// first. Nothing writes those two any more; a run stored then keeps them.
pub fn shadow_columns(conn: &Connection) -> rusqlite::Result<()> {
    let have: Vec<String> = conn
        .prepare("PRAGMA table_info(command_log)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .filter_map(|r| r.ok())
        .collect();
    for col in ["shadow", "shadow_detail", "engine"] {
        if !have.iter().any(|c| c == col) {
            conn.execute(
                &format!("ALTER TABLE command_log ADD COLUMN {col} TEXT"),
                [],
            )?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSummary {
    pub id: String,
    pub project_id: String,
    pub seed: String,
    pub started_ms: i64,
    pub finished_ms: Option<i64>,
    pub status: String,
    pub plan_only: bool,
    pub diagnostic_dir: Option<String>,
    pub source: String,
    /// The devices the run read anything from: the ones its tables and its
    /// topology are built from. An address that failed before anything
    /// answered (it never answered, the login was refused, the session
    /// would not open though its platform was named) is listed with the
    /// run and is not counted here; a device that failed, or that the run
    /// was stopped on, after it had answered something is.
    pub devices: i64,
    /// The devices read to their end: no failure. With `failed` and
    /// `stopped` it is what a person is told of the run, wherever the run
    /// is named: every device of the run is in exactly one of the three.
    #[serde(default)]
    pub read: i64,
    /// The devices that failed, whatever they had answered by then.
    #[serde(default)]
    pub failed: i64,
    /// The devices the run was stopped on.
    #[serde(default)]
    pub stopped: i64,
    /// What a live run was pointed at, as `RunScope` in collection.rs
    /// writes it; none for an import or a run from before it was kept.
    pub scope: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSummary {
    pub device_id: String,
    pub host: String,
    pub os: Option<String>,
    pub role: Option<String>,
    pub caps: Vec<String>,
    pub version_text: String,
    pub prompt: String,
    pub context_kind: Option<String>,
    pub contexts: Vec<String>,
    pub failure: Option<String>,
    pub log: Vec<String>,
    pub plan: Option<serde_json::Value>,
    pub collected_at: i64,
    /// The commands it answered and nothing was read from, each once, in
    /// the order they were asked.
    #[serde(default)]
    pub unread: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub device_id: String,
    pub seq: i64,
    pub step_id: String,
    pub cmd: String,
    pub kind: String,
    pub context_kind: Option<String>,
    pub context_name: Option<String>,
    pub gate: String,
    pub parser: String,
    pub feeds: Vec<String>,
    pub status: String,
    pub duration_ms: i64,
    pub rows: i64,
    pub raw_ref: Option<String>,
    pub error: Option<String>,
    pub verified: Option<String>,
    #[serde(default)]
    pub shadow: Option<String>,
    #[serde(default)]
    pub shadow_detail: Option<String>,
    #[serde(default)]
    pub engine: Option<String>,
    /// When the reply arrived (ms since the epoch); None for a step not sent.
    #[serde(default)]
    pub ran_at: Option<i64>,
}

/// Where a fact came from: the catalog step, its line in the command log
/// (so the exact command sent, with its context), and when the reply
/// arrived.
#[derive(Clone, Copy)]
pub struct Source<'a> {
    pub step_id: &'a str,
    pub seq: i64,
    pub ran_at: Option<i64>,
}

/// A fact known only by its step (tests, and rows no command log line
/// stands behind): no log line, no time.
impl<'a> From<&'a str> for Source<'a> {
    fn from(step_id: &'a str) -> Self {
        Source {
            step_id,
            seq: 0,
            ran_at: None,
        }
    }
}

pub fn open_run(
    conn: &Connection,
    id: &str,
    project_id: &str,
    seed: &str,
    plan_only: bool,
    diagnostic_dir: Option<&str>,
    source: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO collection_runs (id, project_id, seed, started_ms, status, plan_only, diagnostic_dir, source) VALUES (?1, ?2, ?3, ?4, 'running', ?5, ?6, ?7)",
        params![id, project_id, seed, crate::db::now_ms(), plan_only as i64, diagnostic_dir, source],
    )?;
    Ok(())
}

pub fn finish_run(conn: &Connection, id: &str, status: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE collection_runs SET status = ?2, finished_ms = ?3 WHERE id = ?1",
        params![id, status, crate::db::now_ms()],
    )?;
    Ok(())
}

/// Closes one run as failed if it is still marked running; how many rows
/// that was, none when the run had ended by itself.
pub fn fail_if_running(conn: &Connection, id: &str) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE collection_runs SET status = 'failed', finished_ms = ?2 WHERE id = ?1 AND status = 'running'",
        params![id, crate::db::now_ms()],
    )
}

/// Run once at start-up, when this is the only copy of the application:
/// nothing can still be collecting, so a run left `running` is one the
/// process closed, crashed or was put to sleep under. It is kept with the
/// devices it had read and marked aborted, which every reader of a run
/// treats as it treats a cancelled one. Its end is the time its last
/// device was stored, not now: that time is read as how old the run's
/// data is.
pub fn mark_abandoned_runs(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE collection_runs SET status = 'aborted',
            finished_ms = COALESCE((SELECT MAX(d.collected_at) FROM collection_devices d WHERE d.run_id = collection_runs.id), started_ms)
         WHERE status = 'running'",
        [],
    )
}

/// Whether a run's device `d` answered anything: it did not fail, or it was
/// recognised and its version or one of its commands answered. A platform
/// named for it beforehand is no answer: a session that would not open
/// still has one. Nor is the version a device gave to be recognised by
/// where it then refused the login or its enable password: nothing of it
/// was read.
const ANSWERED: &str = "(d.failure IS NULL OR (d.os IS NOT NULL AND ((d.version_text <> '' AND d.failure NOT IN ('auth', 'enable_refused', 'enable_missing')) OR EXISTS (SELECT 1 FROM command_log l WHERE l.run_id = d.run_id AND l.device_id = d.device_id AND l.status = 'ok'))))";

/// The devices of a run that answered anything, by their id in the run:
/// the ones its tables are read for. A device that failed with nothing
/// answered has no table to read, whatever platform was named for it.
pub fn answered_devices(
    conn: &Connection,
    run_id: &str,
) -> rusqlite::Result<std::collections::BTreeSet<String>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT d.device_id FROM collection_devices d WHERE d.run_id = ?1 AND {ANSWERED}"
    ))?;
    let rows = stmt.query_map(params![run_id], |r| r.get::<_, String>(0))?;
    rows.collect()
}

/// When a run began and, once it has, when it ended.
pub fn run_began_and_ended(
    conn: &Connection,
    run_id: &str,
) -> rusqlite::Result<(i64, Option<i64>)> {
    conn.query_row(
        "SELECT started_ms, finished_ms FROM collection_runs WHERE id = ?1",
        params![run_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
}

pub fn list_runs(conn: &Connection, project_id: &str) -> rusqlite::Result<Vec<RunSummary>> {
    let mut stmt = conn.prepare(
        &format!(
            "SELECT r.id, r.project_id, r.seed, r.started_ms, r.finished_ms, r.status, r.plan_only, r.diagnostic_dir, r.source,
                (SELECT COUNT(*) FROM collection_devices d WHERE d.run_id = r.id AND {ANSWERED}), r.scope,
                (SELECT COUNT(*) FROM collection_devices d WHERE d.run_id = r.id AND d.failure IS NOT NULL AND d.failure <> 'stopped'),
                (SELECT COUNT(*) FROM collection_devices d WHERE d.run_id = r.id AND d.failure IS NULL),
                (SELECT COUNT(*) FROM collection_devices d WHERE d.run_id = r.id AND d.failure = 'stopped')
         FROM collection_runs r WHERE r.project_id = ?1 ORDER BY r.started_ms DESC"
        ),
    )?;
    let rows = stmt.query_map(params![project_id], |r| {
        Ok(RunSummary {
            id: r.get(0)?,
            project_id: r.get(1)?,
            seed: r.get(2)?,
            started_ms: r.get(3)?,
            finished_ms: r.get(4)?,
            status: r.get(5)?,
            plan_only: r.get::<_, i64>(6)? != 0,
            diagnostic_dir: r.get(7)?,
            source: r.get(8)?,
            devices: r.get(9)?,
            read: r.get(12)?,
            failed: r.get(11)?,
            stopped: r.get(13)?,
            scope: r
                .get::<_, Option<String>>(10)?
                .and_then(|j| serde_json::from_str(&j).ok())
                .filter(|v: &serde_json::Value| v.is_object()),
        })
    })?;
    rows.collect()
}

pub fn run_project(conn: &Connection, run_id: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT project_id FROM collection_runs WHERE id = ?1",
        params![run_id],
        |r| r.get(0),
    )
    .optional()
}

/// One device's outcome, written whole when its run ends (a run that dies
/// mid-device loses that device only).
#[allow(clippy::too_many_arguments)] // one row, one call
pub fn write_device(
    conn: &Connection,
    run_id: &str,
    device_id: &str,
    host: &str,
    os: Option<&str>,
    role: Option<&str>,
    caps: &[String],
    version_text: &str,
    prompt: &str,
    context_kind: Option<&str>,
    contexts: &[String],
    failure: Option<&str>,
    log: &[String],
    plan: Option<&serde_json::Value>,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO collection_devices (run_id, device_id, host, os, role, caps, version_text, prompt, context_kind, contexts, failure, log, plan, collected_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            run_id,
            device_id,
            host,
            os,
            role,
            serde_json::to_string(caps).unwrap_or_else(|_| "[]".into()),
            version_text,
            prompt,
            context_kind,
            serde_json::to_string(contexts).unwrap_or_else(|_| "[]".into()),
            failure,
            serde_json::to_string(log).unwrap_or_else(|_| "[]".into()),
            plan.map(|p| p.to_string()),
            crate::db::now_ms()
        ],
    )?;
    Ok(())
}

/// Takes a device off a run: its row and its command log. For an address
/// that did not answer and turned out to be another of a device the run
/// read; it has no row in any table.
pub fn forget_device(conn: &Connection, run_id: &str, device_id: &str) -> rusqlite::Result<()> {
    for table in ["command_log", "collection_devices"] {
        conn.execute(
            &format!("DELETE FROM {table} WHERE run_id = ?1 AND device_id = ?2"),
            params![run_id, device_id],
        )?;
    }
    Ok(())
}

/// By device, the commands of a run whose replies were answered and not
/// read, as the run's log has them; with `table`, only the ones that would
/// have fed it.
pub fn unread_by_device(
    conn: &Connection,
    run_id: &str,
    table: Option<&str>,
) -> rusqlite::Result<std::collections::BTreeMap<String, Vec<String>>> {
    let mut out: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    let mut stmt = conn.prepare(
        "SELECT device_id, cmd, status, error, feeds FROM command_log
         WHERE run_id = ?1 AND kind = 'command' AND (status = 'parse_error' OR error IS NOT NULL)
         ORDER BY device_id, seq",
    )?;
    let mut rows = stmt.query(params![run_id])?;
    while let Some(r) = rows.next()? {
        let (status, error): (String, Option<String>) = (r.get(2)?, r.get(3)?);
        if !corelens_collect::unread::is_unread(&status, error.as_deref()) {
            continue;
        }
        if let Some(table) = table {
            let feeds: String = r.get(4)?;
            let feeds: Vec<String> = serde_json::from_str(&feeds).unwrap_or_default();
            if !feeds.iter().any(|t| t == table) {
                continue;
            }
        }
        let cmd: String = r.get(1)?;
        let of = out.entry(r.get(0)?).or_default();
        if !of.contains(&cmd) {
            of.push(cmd);
        }
    }
    Ok(out)
}

pub fn list_devices(conn: &Connection, run_id: &str) -> rusqlite::Result<Vec<DeviceSummary>> {
    let mut unread = unread_by_device(conn, run_id, None)?;
    let mut stmt = conn.prepare("SELECT device_id, host, os, role, caps, version_text, prompt, context_kind, contexts, failure, log, plan, collected_at FROM collection_devices WHERE run_id = ?1 ORDER BY collected_at")?;
    let rows = stmt.query_map(params![run_id], |r| {
        let caps: String = r.get(4)?;
        let contexts: String = r.get(8)?;
        let log: String = r.get(10)?;
        let plan: Option<String> = r.get(11)?;
        Ok(DeviceSummary {
            device_id: r.get(0)?,
            host: r.get(1)?,
            os: r.get(2)?,
            role: r.get(3)?,
            caps: serde_json::from_str(&caps).unwrap_or_default(),
            version_text: r.get(5)?,
            prompt: r.get(6)?,
            context_kind: r.get(7)?,
            contexts: serde_json::from_str(&contexts).unwrap_or_default(),
            failure: r.get(9)?,
            log: serde_json::from_str(&log).unwrap_or_default(),
            plan: plan.and_then(|p| serde_json::from_str(&p).ok()),
            collected_at: r.get(12)?,
            unread: Vec::new(),
        })
    })?;
    rows.map(|d| {
        d.map(|mut d| {
            d.unread = unread.remove(&d.device_id).unwrap_or_default();
            d
        })
    })
    .collect()
}

#[allow(clippy::too_many_arguments)] // one row, one call
pub fn write_log(
    conn: &Connection,
    run_id: &str,
    device_id: &str,
    seq: i64,
    e: &LogEntry,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO command_log (run_id, device_id, seq, step_id, cmd, kind, context_kind, context_name, gate, parser, feeds, status, duration_ms, rows, raw_ref, error, verified, collected_at, shadow, shadow_detail, engine, ran_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22)",
        params![
            run_id,
            device_id,
            seq,
            e.step_id,
            e.cmd,
            e.kind,
            e.context_kind,
            e.context_name,
            e.gate,
            e.parser,
            serde_json::to_string(&e.feeds).unwrap_or_else(|_| "[]".into()),
            e.status,
            e.duration_ms,
            e.rows,
            e.raw_ref,
            e.error,
            e.verified,
            crate::db::now_ms(),
            e.shadow,
            e.shadow_detail,
            e.engine,
            e.ran_at
        ],
    )?;
    Ok(())
}

/// Per host, the step ids the device refused the last time it was asked
/// them in this project (`unsupported`: the device said it has no such
/// command), so the next run does not ask them again.
///
/// It is the last time each command was asked that counts, not the host's
/// latest run: a run that did not ask the command says nothing about it.
/// The run after a refusal leaves the command out (`skipped`), captures
/// read in from a folder are no answer of the device's, and a preview of
/// the plan asks nothing; going by the latest run alone, each of those
/// forgot the refusal and the command was asked again. A device that ended
/// with a failure is not consulted, as before.
pub fn unsupported_by_host(
    conn: &Connection,
    project_id: &str,
) -> rusqlite::Result<std::collections::BTreeMap<String, std::collections::BTreeSet<String>>> {
    let mut out: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> =
        std::collections::BTreeMap::new();
    let mut stmt = conn.prepare(
        "WITH asked AS (
           SELECT d.host AS host, l.step_id AS step, l.status AS status,
                  DENSE_RANK() OVER (
                    PARTITION BY d.host, l.step_id
                    ORDER BY d.collected_at DESC, r.started_ms DESC, l.run_id DESC) AS latest
           FROM command_log l
           JOIN collection_devices d ON d.run_id = l.run_id AND d.device_id = l.device_id
           JOIN collection_runs r ON r.id = l.run_id
           WHERE r.project_id = ?1 AND r.source <> 'import' AND d.failure IS NULL
             AND l.status <> 'skipped')
         SELECT DISTINCT host, step FROM asked WHERE latest = 1 AND status = 'unsupported'",
    )?;
    let rows = stmt.query_map([project_id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    for row in rows {
        let (host, step) = row?;
        out.entry(host).or_default().insert(step);
    }
    Ok(out)
}

/// The hosts whose latest SSH login in this project was on another port than
/// `port`. What answered there can be another box (a port forward has one
/// behind each), so what earlier runs learned of the host by its address,
/// its platform and the commands it refused, is not taken for this one's.
pub fn hosts_met_on_another_port(
    conn: &Connection,
    project_id: &str,
    port: u16,
) -> rusqlite::Result<std::collections::BTreeSet<String>> {
    let mut last: std::collections::BTreeMap<String, u16> = std::collections::BTreeMap::new();
    let mut stmt = conn.prepare(
        "SELECT d.host, d.login_port
         FROM collection_devices d JOIN collection_runs r ON r.id = d.run_id
         WHERE r.project_id = ?1 AND d.login_port > 0 AND COALESCE(d.login_telnet, 0) = 0
         ORDER BY d.collected_at, r.started_ms, d.rowid",
    )?;
    let rows = stmt.query_map([project_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    for row in rows {
        let (host, port) = row?;
        last.insert(host, port);
    }
    Ok(last
        .into_iter()
        .filter(|(_, p)| *p != port)
        .map(|(host, _)| host)
        .collect())
}

/// Per host, the catalog `os` its latest device row in this project was
/// identified as, where that row ended without a failure. A host whose
/// latest row failed is left out, so a device that changed, and failed for
/// it, is fingerprinted afresh on the next run.
pub fn last_os_by_host(
    conn: &Connection,
    project_id: &str,
) -> rusqlite::Result<std::collections::BTreeMap<String, String>> {
    let mut out = std::collections::BTreeMap::new();
    let mut stmt = conn.prepare(
        "SELECT d.host, d.os, d.failure
         FROM collection_devices d JOIN collection_runs r ON r.id = d.run_id
         WHERE r.project_id = ?1
         ORDER BY d.collected_at, r.started_ms, d.rowid",
    )?;
    let rows = stmt.query_map([project_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?,
        ))
    })?;
    for row in rows {
        match row? {
            (host, Some(os), None) if !os.trim().is_empty() => {
                out.insert(host, os);
            }
            (host, _, _) => {
                out.remove(&host);
            }
        }
    }
    Ok(out)
}

pub fn list_log(
    conn: &Connection,
    run_id: &str,
    device_id: Option<&str>,
) -> rusqlite::Result<Vec<LogEntry>> {
    let mut stmt = conn.prepare("SELECT device_id, seq, step_id, cmd, kind, context_kind, context_name, gate, parser, feeds, status, duration_ms, rows, raw_ref, error, verified, shadow, shadow_detail, engine, ran_at FROM command_log WHERE run_id = ?1 AND (?2 IS NULL OR device_id = ?2) ORDER BY device_id, seq")?;
    let rows = stmt.query_map(params![run_id, device_id], |r| {
        let feeds: String = r.get(9)?;
        Ok(LogEntry {
            device_id: r.get(0)?,
            seq: r.get(1)?,
            step_id: r.get(2)?,
            cmd: r.get(3)?,
            kind: r.get(4)?,
            context_kind: r.get(5)?,
            context_name: r.get(6)?,
            gate: r.get(7)?,
            parser: r.get(8)?,
            feeds: serde_json::from_str(&feeds).unwrap_or_default(),
            status: r.get(10)?,
            duration_ms: r.get(11)?,
            rows: r.get(12)?,
            raw_ref: r.get(13)?,
            error: r.get(14)?,
            verified: r.get(15)?,
            shadow: r.get(16)?,
            shadow_detail: r.get(17)?,
            engine: r.get(18)?,
            ran_at: r.get(19)?,
        })
    })?;
    rows.collect()
}

/// One normalised row into its typed table. Unknown tables are refused —
/// the catalog test already holds `feeds` to the spec's list.
pub fn write_row<'a>(
    conn: &Connection,
    run_id: &str,
    device_id: &str,
    source: impl Into<Source<'a>>,
    row: &corelens_collect::tables::Normalised,
) -> rusqlite::Result<bool> {
    let source = source.into();
    let Some((table, columns)) = TABLES.iter().find(|(t, _)| *t == row.table) else {
        return Ok(false);
    };
    let names: Vec<&str> = columns.to_vec();
    let placeholders: Vec<String> = (0..names.len() + 7)
        .map(|i| format!("?{}", i + 1))
        .collect();
    // Quoted, because `group` and `state` are SQL words as well as column names.
    let quoted: Vec<String> = names.iter().map(|c| format!("\"{c}\"")).collect();
    let sql = format!(
        "INSERT INTO d_{table} (run_id, device_id, command_id, command_seq, ran_at, {}, extra, collected_at) VALUES ({})",
        quoted.join(", "),
        placeholders.join(", ")
    );
    let mut values: Vec<rusqlite::types::Value> = vec![
        rusqlite::types::Value::Text(run_id.to_string()),
        rusqlite::types::Value::Text(device_id.to_string()),
        rusqlite::types::Value::Text(source.step_id.to_string()),
        if source.seq > 0 {
            rusqlite::types::Value::Integer(source.seq)
        } else {
            rusqlite::types::Value::Null
        },
        source
            .ran_at
            .map(rusqlite::types::Value::Integer)
            .unwrap_or(rusqlite::types::Value::Null),
    ];
    for c in &names {
        values.push(match row.columns.get(*c) {
            Some(v) => rusqlite::types::Value::Text(v.clone()),
            None => rusqlite::types::Value::Null,
        });
    }
    values.push(
        serde_json::Value::Object(row.extra.clone())
            .to_string()
            .into(),
    );
    values.push(crate::db::now_ms().into());
    conn.execute(&sql, rusqlite::params_from_iter(values))?;
    Ok(true)
}

/// Every row of one table for a run, as JSON objects (columns and extra merged, `_device` and `_command` added).
/// `_h` is the row's hash, which its evidence handle names it by (`cite`).
pub fn read_table(
    conn: &Connection,
    run_id: &str,
    table: &str,
    device_id: Option<&str>,
) -> rusqlite::Result<Vec<serde_json::Value>> {
    let Some((table, columns)) = TABLES.iter().find(|(t, _)| *t == table) else {
        return Ok(Vec::new());
    };
    let quoted: Vec<String> = columns.iter().map(|c| format!("d.\"{c}\"")).collect();
    // Each fact with the command it rests on and when its reply arrived:
    // its line in the command log.
    let sql = format!(
        "SELECT d.device_id, d.command_id, {}, d.extra, d.command_seq, COALESCE(d.ran_at, l.ran_at), l.cmd
         FROM d_{table} d LEFT JOIN command_log l ON l.run_id = d.run_id AND l.device_id = d.device_id AND l.seq = d.command_seq
         WHERE d.run_id = ?1 AND (?2 IS NULL OR d.device_id = ?2) ORDER BY d.rowid",
        quoted.join(", ")
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![run_id, device_id], |r| {
        let mut obj = serde_json::Map::new();
        obj.insert("_device".into(), serde_json::Value::String(r.get(0)?));
        obj.insert("_command".into(), serde_json::Value::String(r.get(1)?));
        let mut stored: Vec<(&str, Option<String>)> = Vec::with_capacity(columns.len());
        for (i, c) in columns.iter().enumerate() {
            let v: Option<String> = r.get(i + 2)?;
            if let Some(v) = &v {
                obj.insert((*c).to_string(), serde_json::Value::String(v.clone()));
            }
            stored.push((c, v));
        }
        let n = columns.len() + 2;
        if let Some(seq) = r.get::<_, Option<i64>>(n + 1)? {
            obj.insert("_seq".into(), seq.into());
        }
        if let Some(at) = r.get::<_, Option<i64>>(n + 2)? {
            obj.insert("_ran_at".into(), at.into());
        }
        if let Some(cmd) = r.get::<_, Option<String>>(n + 3)? {
            obj.insert("_cmd".into(), serde_json::Value::String(cmd));
        }
        let extra: String = r.get(columns.len() + 2)?;
        let extra = serde_json::from_str::<serde_json::Value>(&extra)
            .unwrap_or(serde_json::Value::String(extra));
        obj.insert(
            "_h".into(),
            serde_json::Value::String(crate::cite::row_hash(&stored, &extra)),
        );
        if let serde_json::Value::Object(e) = extra {
            if !e.is_empty() {
                obj.insert("_extra".into(), serde_json::Value::Object(e));
            }
        }
        Ok(serde_json::Value::Object(obj))
    })?;
    rows.collect()
}

/// How many rows each table has for a run — the "populates all tables" check.
pub fn table_counts(conn: &Connection, run_id: &str) -> rusqlite::Result<Vec<(String, i64)>> {
    let mut out = Vec::new();
    for (table, _) in TABLES {
        let n: i64 = conn.query_row(
            &format!("SELECT COUNT(*) FROM d_{table} WHERE run_id = ?1"),
            params![run_id],
            |r| r.get(0),
        )?;
        out.push(((*table).to_string(), n));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use corelens_collect::tables::normalise;
    use serde_json::json;

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        discovery_tables(&c).unwrap();
        shadow_columns(&c).unwrap();
        typed_columns(&c).unwrap();
        provenance_columns(&c).unwrap();
        raw_table(&c).unwrap();
        run_marks_table(&c).unwrap();
        c
    }

    /// A run the application closed or crashed under is still marked
    /// running at the next start. It is then marked aborted, as old as the
    /// last device it stored (or its own start, with none), and its devices
    /// stay; a run that ended by itself is left as it ended.
    #[test]
    fn a_run_left_running_is_aborted_at_start_up_as_old_as_its_last_device() {
        let c = conn();
        for run in ["died", "empty", "done"] {
            open_run(&c, run, "p1", "192.0.2.1", false, None, "live").unwrap();
            c.execute(
                "UPDATE collection_runs SET started_ms = 1000 WHERE id = ?1",
                params![run],
            )
            .unwrap();
        }
        for (device, at) in [("192.0.2.1", 4000_i64), ("192.0.2.2", 7000)] {
            write_device(
                &c,
                "died",
                device,
                device,
                None,
                None,
                &[],
                "",
                "",
                None,
                &[],
                None,
                &[],
                None,
            )
            .unwrap();
            c.execute(
                "UPDATE collection_devices SET collected_at = ?2 WHERE run_id = 'died' AND device_id = ?1",
                params![device, at],
            )
            .unwrap();
        }
        finish_run(&c, "done", "cancelled").unwrap();
        let ended_at: Option<i64> = c
            .query_row(
                "SELECT finished_ms FROM collection_runs WHERE id = 'done'",
                [],
                |r| r.get(0),
            )
            .unwrap();

        assert_eq!(mark_abandoned_runs(&c).unwrap(), 2);

        let runs = list_runs(&c, "p1").unwrap();
        let of = |id: &str| runs.iter().find(|r| r.id == id).unwrap();
        assert_eq!(
            (of("died").status.as_str(), of("died").finished_ms),
            ("aborted", Some(7000))
        );
        assert_eq!(of("died").devices, 2, "what it had read is kept");
        assert_eq!(
            (of("empty").status.as_str(), of("empty").finished_ms),
            ("aborted", Some(1000))
        );
        assert_eq!(
            (of("done").status.as_str(), of("done").finished_ms),
            ("cancelled", ended_at)
        );
        // Nothing is left to do a second time.
        assert_eq!(mark_abandoned_runs(&c).unwrap(), 0);
    }

    /// Only a run still marked running is closed as failed.
    #[test]
    fn only_a_run_still_running_is_closed_as_failed() {
        let c = conn();
        open_run(&c, "r1", "p1", "seed", false, None, "live").unwrap();
        open_run(&c, "r2", "p1", "seed", false, None, "live").unwrap();
        finish_run(&c, "r2", "finished").unwrap();
        assert_eq!(fail_if_running(&c, "r1").unwrap(), 1);
        assert_eq!(fail_if_running(&c, "r2").unwrap(), 0);
        assert_eq!(fail_if_running(&c, "r1").unwrap(), 0);
        let runs = list_runs(&c, "p1").unwrap();
        let status = |id: &str| runs.iter().find(|r| r.id == id).unwrap().status.clone();
        assert_eq!(
            (status("r1").as_str(), status("r2").as_str()),
            ("failed", "finished")
        );
    }

    /// Every reply is kept with its run, redacted by the caller and
    /// compressed here, and reads back as it was written; a project keeps
    /// the replies of its newest runs, and a run's go with it.
    #[test]
    fn a_reply_is_kept_with_its_run_and_only_the_newest_runs_keep_theirs() {
        let c = conn();
        let reply = "Cisco IOS XE Software, Version 17.09.04a\n".repeat(200);
        for (n, run) in ["r1", "r2", "r3"].iter().enumerate() {
            open_run(&c, run, "p1", "seed", false, None, "live").unwrap();
            c.execute(
                "UPDATE collection_runs SET started_ms = ?2 WHERE id = ?1",
                params![run, 1000 + n as i64],
            )
            .unwrap();
            write_raw(&c, run, "h/001-show-version.txt", &reply).unwrap();
        }
        open_run(&c, "other", "p2", "seed", false, None, "live").unwrap();
        write_raw(&c, "other", "h/001-show-version.txt", "x").unwrap();
        assert_eq!(
            read_raw(&c, "r1", "h/001-show-version.txt")
                .unwrap()
                .as_deref(),
            Some(reply.as_str())
        );
        let stored: i64 = c
            .query_row(
                "SELECT length(body) FROM command_raw WHERE run_id = 'r1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            (stored as usize) < reply.len() / 4,
            "kept compressed: {stored} bytes for {}",
            reply.len()
        );
        assert_eq!(read_raw(&c, "r1", "h/002-show-clock.txt").unwrap(), None);

        prune_raw(&c, "p1", 2).unwrap();
        assert_eq!(
            read_raw(&c, "r1", "h/001-show-version.txt").unwrap(),
            None,
            "the oldest run's replies go"
        );
        assert!(read_raw(&c, "r2", "h/001-show-version.txt")
            .unwrap()
            .is_some());
        assert!(read_raw(&c, "r3", "h/001-show-version.txt")
            .unwrap()
            .is_some());
        assert!(
            read_raw(&c, "other", "h/001-show-version.txt")
                .unwrap()
                .is_some(),
            "another project's are its own"
        );

        c.execute("DELETE FROM collection_runs WHERE id = 'r3'", [])
            .unwrap();
        assert_eq!(
            read_raw(&c, "r3", "h/001-show-version.txt").unwrap(),
            None,
            "a run's replies go with it"
        );
    }

    /// A run opened at `n` with one reply, pruned as a run's end prunes.
    fn a_run_with_a_reply(c: &Connection, run: &str, n: i64) {
        open_run(c, run, "p1", "seed", false, None, "live").unwrap();
        c.execute(
            "UPDATE collection_runs SET started_ms = ?2 WHERE id = ?1",
            params![run, 1000 + n],
        )
        .unwrap();
        write_raw(c, run, "h/001-show-version.txt", "Cisco IOS XE Software").unwrap();
        prune_raw(c, "p1", RAW_KEPT_RUNS).unwrap();
    }

    /// A pinned run keeps its replies when eleven newer runs have pushed
    /// it out of the newest ten; an unpinned one of the same age does not.
    #[test]
    fn a_pinned_run_keeps_its_replies_past_the_newest_runs() {
        let c = conn();
        a_run_with_a_reply(&c, "pinned", 0);
        a_run_with_a_reply(&c, "plain", 1);
        set_run_mark(&c, "pinned", false, true, "", 5).unwrap();
        for n in 0..11 {
            a_run_with_a_reply(&c, &format!("later-{n:02}"), 2 + n);
        }
        assert!(
            read_raw(&c, "pinned", "h/001-show-version.txt")
                .unwrap()
                .is_some(),
            "the pinned run keeps its replies"
        );
        assert_eq!(
            read_raw(&c, "plain", "h/001-show-version.txt").unwrap(),
            None,
            "the unpinned run's replies go"
        );
        assert_eq!(
            read_raw(&c, "later-00", "h/001-show-version.txt").unwrap(),
            None,
            "the newest ten are counted without the pin"
        );
        assert!(read_raw(&c, "later-01", "h/001-show-version.txt")
            .unwrap()
            .is_some());

        // Unpinned, it is pruned with the rest at the next run's end.
        set_run_mark(&c, "pinned", true, false, "", 6).unwrap();
        a_run_with_a_reply(&c, "later-11", 13);
        assert_eq!(
            read_raw(&c, "pinned", "h/001-show-version.txt").unwrap(),
            None
        );
        assert!(
            run_marks(&c, "p1").unwrap()["pinned"].known_good,
            "the mark itself stays"
        );
    }

    /// A run whose replies are already gone cannot be pinned: the pin
    /// would keep nothing. A run that still holds them, one still
    /// collecting, and a run already pinned can; the gone run can still be
    /// marked known-good.
    #[test]
    fn a_pin_on_a_run_whose_replies_are_gone_is_refused() {
        let c = conn();
        a_run_with_a_reply(&c, "old", 0);
        c.execute(
            "UPDATE collection_runs SET finished_ms = 1001, status = 'done' WHERE id = 'old'",
            [],
        )
        .unwrap();
        a_run_with_a_reply(&c, "kept-pin", 1);
        c.execute(
            "UPDATE collection_runs SET finished_ms = 1002, status = 'done' WHERE id = 'kept-pin'",
            [],
        )
        .unwrap();
        set_run_mark(&c, "kept-pin", false, true, "", 1).unwrap();
        for n in 0..10 {
            a_run_with_a_reply(&c, &format!("later-{n:02}"), 2 + n);
        }
        assert_eq!(
            read_raw(&c, "old", "h/001-show-version.txt").unwrap(),
            None,
            "pushed out of the newest ten"
        );
        let refused = set_run_mark(&c, "old", true, true, "", 2).unwrap_err();
        assert!(refused.contains("no longer holds its replies"), "{refused}");
        assert!(
            !run_marks(&c, "p1").unwrap().contains_key("old"),
            "nothing was written"
        );
        set_run_mark(&c, "old", true, false, "", 2).expect("marked known-good without a pin");
        set_run_mark(&c, "kept-pin", true, true, "still pinned", 3)
            .expect("a pinned run marked again");
        set_run_mark(&c, "later-09", false, true, "", 3)
            .expect("a run that still holds its replies");
        open_run(&c, "running", "p1", "seed", false, None, "live").unwrap();
        set_run_mark(&c, "running", false, true, "", 3).expect("a run still collecting");
    }

    /// Twenty runs of a project can be pinned and a twenty-first cannot;
    /// another project's pins are its own, and re-pinning a pinned run or
    /// unpinning one is not a new pin.
    #[test]
    fn a_twenty_first_pin_is_refused() {
        let c = conn();
        for n in 0..=MAX_PINNED_RUNS {
            open_run(&c, &format!("r{n:02}"), "p1", "seed", false, None, "live").unwrap();
        }
        open_run(&c, "elsewhere", "p2", "seed", false, None, "live").unwrap();
        for n in 0..MAX_PINNED_RUNS {
            set_run_mark(&c, &format!("r{n:02}"), false, true, "", 1).unwrap();
        }
        let refused = set_run_mark(&c, "r20", false, true, "", 2).unwrap_err();
        assert!(refused.contains("At most 20 runs"), "{refused}");
        assert!(
            !run_marks(&c, "p1").unwrap().contains_key("r20"),
            "nothing was written"
        );
        set_run_mark(&c, "r20", true, false, "", 2).expect("marked known-good without a pin");
        set_run_mark(&c, "r00", true, true, "still pinned", 3).expect("a pinned run marked again");
        set_run_mark(&c, "elsewhere", false, true, "", 3).expect("another project's pin");
        set_run_mark(&c, "r01", false, false, "", 4).unwrap();
        assert!(
            !run_marks(&c, "p1").unwrap().contains_key("r01"),
            "a mark that says nothing is removed"
        );
        set_run_mark(&c, "r20", true, true, "", 5).expect("a pin freed by unpinning");
        assert_eq!(
            run_marks(&c, "p1")
                .unwrap()
                .values()
                .filter(|m| m.pinned)
                .count(),
            MAX_PINNED_RUNS
        );
    }

    /// A mark belongs to a run that exists and collected something, and
    /// goes with it.
    #[test]
    fn a_mark_needs_a_run_and_goes_with_it() {
        let c = conn();
        open_run(&c, "plan", "p1", "seed", true, None, "live").unwrap();
        open_run(&c, "real", "p1", "seed", false, None, "live").unwrap();
        assert!(set_run_mark(&c, "missing", true, false, "", 1)
            .unwrap_err()
            .contains("no longer exists"));
        assert!(set_run_mark(&c, "plan", true, false, "", 1)
            .unwrap_err()
            .contains("only planned"));
        assert!(
            set_run_mark(&c, "real", true, false, &"x".repeat(MARK_NOTE_MAX + 1), 1)
                .unwrap_err()
                .contains("at most 500")
        );
        let mark = set_run_mark(&c, "real", true, false, "  after the core swap  ", 7)
            .unwrap()
            .unwrap();
        assert_eq!(
            mark,
            RunMark {
                known_good: true,
                pinned: false,
                note: "after the core swap".into(),
                marked_at: 7
            }
        );
        assert_eq!(run_marks(&c, "p1").unwrap()["real"], mark);
        c.execute("DELETE FROM collection_runs WHERE id = 'real'", [])
            .unwrap();
        assert_eq!(
            c.query_row("SELECT COUNT(*) FROM run_marks", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            0,
            "the mark goes with its run"
        );
    }

    /// A fact read back names the command it came from, as sent (the VRF
    /// filled in), and when the reply arrived: what a diagnosis cites.
    #[test]
    fn a_fact_reads_back_with_the_command_sent_and_the_time_it_was_answered() {
        let c = conn();
        open_run(&c, "run-1", "p1", "seed", false, None, "live").unwrap();
        let at = 1_796_000_000_123_i64;
        let e = LogEntry {
            device_id: "dev-1".into(),
            seq: 7,
            step_id: "show_ip_arp_vrf".into(),
            cmd: "show ip arp vrf BLUE".into(),
            kind: "command".into(),
            context_kind: Some("vrf".into()),
            context_name: Some("BLUE".into()),
            gate: "cap.vrf".into(),
            parser: "textfsm:x".into(),
            feeds: vec!["arp".into()],
            status: "ok".into(),
            duration_ms: 12,
            rows: 1,
            raw_ref: None,
            error: None,
            verified: None,
            shadow: None,
            shadow_detail: None,
            engine: None,
            ran_at: Some(at),
        };
        write_log(&c, "run-1", "dev-1", 7, &e).unwrap();
        let arp = normalise(
            "arp",
            &json!({"address": "192.0.2.5", "mac": "0200.0000.0005", "interface": "Vlan10"}),
        );
        write_row(
            &c,
            "run-1",
            "dev-1",
            Source {
                step_id: "show_ip_arp_vrf",
                seq: 7,
                ran_at: Some(at),
            },
            &arp,
        )
        .unwrap();
        let rows = read_table(&c, "run-1", "arp", None).unwrap();
        assert_eq!(rows[0]["_cmd"], "show ip arp vrf BLUE");
        assert_eq!(rows[0]["_seq"], 7);
        assert_eq!(rows[0]["_ran_at"], at);
        assert_eq!(rows[0]["_command"], "show_ip_arp_vrf");
        // A row written without its log line still reads back, with no command.
        write_row(&c, "run-1", "dev-1", "show_ip_arp", &arp).unwrap();
        let rows = read_table(&c, "run-1", "arp", None).unwrap();
        assert!(rows[1].get("_cmd").is_none() && rows[1].get("_seq").is_none());
    }

    /// A run stored by an earlier version reads back as it was written:
    /// the engine that answered each command, `sidecar` among them, and
    /// what two parsers compared made of a reply.
    #[test]
    fn a_log_line_from_an_earlier_version_reads_back_as_it_was_stored() {
        let c = conn();
        open_run(&c, "run-1", "p1", "seed", false, None, "live").unwrap();
        write_device(
            &c,
            "run-1",
            "dev-1",
            "h",
            Some("cisco_ios"),
            None,
            &[],
            "",
            "",
            None,
            &[],
            None,
            &[],
            None,
        )
        .unwrap();
        let entry = |seq: i64, cmd: &str, shadow: Option<&str>, detail: Option<&str>| LogEntry {
            device_id: "dev-1".into(),
            seq,
            step_id: cmd.replace(' ', "_"),
            cmd: cmd.into(),
            kind: "command".into(),
            context_kind: None,
            context_name: None,
            gate: "always".into(),
            parser: "textfsm:t".into(),
            feeds: vec![],
            status: "ok".into(),
            duration_ms: 1,
            rows: 1,
            raw_ref: None,
            error: None,
            verified: None,
            shadow: shadow.map(Into::into),
            shadow_detail: detail.map(Into::into),
            engine: Some("sidecar".into()),
            ran_at: None,
        };
        write_log(
            &c,
            "run-1",
            "dev-1",
            1,
            &entry(1, "show ip arp", Some("match"), None),
        )
        .unwrap();
        write_log(
            &c,
            "run-1",
            "dev-1",
            2,
            &entry(
                2,
                "show ip arp",
                Some("mismatch"),
                Some("row 0 field age: \"0\" vs \"-\""),
            ),
        )
        .unwrap();
        write_log(&c, "run-1", "dev-1", 3, &entry(3, "show clock", None, None)).unwrap();
        let log = list_log(&c, "run-1", None).unwrap();
        assert_eq!(
            log.iter()
                .map(|l| (l.engine.as_deref(), l.shadow.as_deref()))
                .collect::<Vec<_>>(),
            [
                (Some("sidecar"), Some("match")),
                (Some("sidecar"), Some("mismatch")),
                (Some("sidecar"), None),
            ]
        );
        assert!(log[1]
            .shadow_detail
            .as_deref()
            .is_some_and(|d| d.contains("field age")));
        assert_eq!(log[2].shadow_detail, None);
    }

    /// Every column the normaliser can give a row of any table is a column
    /// the store keeps. `write_row` writes the columns the store lists and
    /// no others, so one named on one side only is lost between the
    /// collection and whatever reads the run, with nothing to show for it.
    #[test]
    fn every_column_a_row_can_be_given_is_kept() {
        // A column left out on purpose is named here, with the reason.
        // There is none: a value with no column travels in `extra`.
        const NOT_STORED: &[(&str, &str)] = &[];
        // Tables a command may feed that the normaliser gives no row of:
        // a configuration is kept as the reply it came in, and a path
        // probe is read by the live checks, never from the store.
        const NO_ROWS: &[&str] = &["raw_config", "path_probe"];
        let mut lost = Vec::new();
        for table in corelens_catalog::schema::TABLES {
            let named = corelens_collect::tables::columns(table);
            if NO_ROWS.contains(table) {
                assert!(named.is_empty(), "{table} has columns: {named:?}");
                continue;
            }
            assert!(!named.is_empty(), "{table} has no columns");
            let stored = TABLES
                .iter()
                .find(|(t, _)| t == table)
                .map(|(_, columns)| *columns)
                .unwrap_or(&[]);
            for column in named {
                if !stored.contains(&column) && !NOT_STORED.contains(&(*table, column)) {
                    lost.push(format!("{table}.{column}"));
                }
            }
        }
        assert!(lost.is_empty(), "named and not stored: {lost:?}");
        for (table, column) in NOT_STORED {
            assert!(
                corelens_collect::tables::columns(table).contains(column),
                "{table}.{column} is no column any more"
            );
        }
    }

    /// Every column the normaliser gives an access point's row is stored
    /// and read back: one it names and the store does not keep is lost
    /// between the collection and the builder.
    #[test]
    fn an_access_point_s_row_is_read_back_whole() {
        let c = conn();
        open_run(&c, "run-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        write_device(
            &c,
            "run-1",
            "dev-1",
            "192.0.2.1",
            Some("fortios"),
            Some("firewall"),
            &[],
            "FortiOS",
            "FW-A #",
            None,
            &[],
            None,
            &[],
            None,
        )
        .unwrap();
        let row = normalise(
            "ap",
            &json!({"ap_name": "AP-SOUTH", "ap_ip": "192.0.2.53", "nbr_switch": "SW-C.example.net", "nbr_port": "AP-desk-uplink", "nbr_port_id": "Gi0/8", "nbr_ip": "192.0.2.7", "nbr_chassis": "02:00:00:00:c7:80", "local_port": "eth1"}),
        );
        assert!(row.extra.is_empty(), "{:?}", row.extra);
        assert!(write_row(&c, "run-1", "dev-1", "wtp_status", &row).unwrap());
        let back = read_table(&c, "run-1", "ap", None).unwrap();
        for (column, value) in &row.columns {
            assert_eq!(
                back[0].get(column).and_then(|v| v.as_str()),
                Some(value.as_str()),
                "{column} is not read back: {:?}",
                back[0]
            );
        }
    }

    #[test]
    fn every_typed_table_exists_and_takes_a_normalised_row() {
        let c = conn();
        open_run(&c, "run-1", "p1", "192.0.2.10", false, None, "live").unwrap();
        write_device(
            &c,
            "run-1",
            "dev-1",
            "192.0.2.10",
            Some("cisco_ios"),
            Some("switch"),
            &["switching".into()],
            "Cisco IOS",
            "SW#",
            None,
            &[],
            None,
            &[],
            None,
        )
        .unwrap();
        let arp = normalise(
            "arp",
            &json!({"ip_address": "192.0.2.1", "mac_address": "0000.0000.0001", "interface": "Vlan10", "age": "0", "protocol": "Internet"}),
        );
        assert!(write_row(&c, "run-1", "dev-1", "show_ip_arp", &arp).unwrap());
        let got = read_table(&c, "run-1", "arp", None).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0]["ip"], "192.0.2.1");
        assert_eq!(got[0]["_extra"]["protocol"], "Internet");
        assert_eq!(got[0]["_device"], "dev-1");
        for (table, _) in TABLES {
            let n: i64 = c
                .query_row(&format!("SELECT COUNT(*) FROM d_{table}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(n, if *table == "arp" { 1 } else { 0 }, "{table}");
        }
        let counts = table_counts(&c, "run-1").unwrap();
        assert_eq!(counts.iter().find(|(t, _)| t == "arp").unwrap().1, 1);
        assert!(!write_row(
            &c,
            "run-1",
            "dev-1",
            "x",
            &normalise("no_such_table", &json!({}))
        )
        .unwrap());
    }

    /// What a host refused on its latest run, and only its latest.
    #[test]
    fn what_each_host_refused_on_its_latest_run() {
        let c = conn();
        let entry = |step: &str, status: &str| LogEntry {
            device_id: "dev-1".into(),
            seq: 1,
            step_id: step.into(),
            cmd: step.into(),
            kind: "command".into(),
            context_kind: None,
            context_name: None,
            gate: "always".into(),
            parser: "none".into(),
            feeds: vec![],
            status: status.into(),
            duration_ms: 1,
            rows: 0,
            raw_ref: None,
            error: None,
            verified: None,
            shadow: None,
            shadow_detail: None,
            engine: None,
            ran_at: None,
        };
        // Run 1: the switch refused `show switch`.
        open_run(&c, "run-1", "p1", "h", false, None, "live").unwrap();
        write_device(
            &c,
            "run-1",
            "dev-1",
            "192.0.2.7",
            Some("cisco_ios"),
            None,
            &[],
            "",
            "",
            None,
            &[],
            None,
            &[],
            None,
        )
        .unwrap();
        write_log(
            &c,
            "run-1",
            "dev-1",
            1,
            &entry("show_switch", "unsupported"),
        )
        .unwrap();
        write_log(&c, "run-1", "dev-1", 2, &entry("show_version", "ok")).unwrap();
        finish_run(&c, "run-1", "finished").unwrap();
        let first = unsupported_by_host(&c, "p1").unwrap();
        assert_eq!(
            first
                .get("192.0.2.7")
                .map(|s| s.iter().cloned().collect::<Vec<_>>()),
            Some(vec!["show_switch".to_string()])
        );
        // Run 2, later: `show switch` answered after all, and `show module` was refused.
        c.execute("UPDATE collection_devices SET collected_at = collected_at - 10000 WHERE run_id = 'run-1'", []).unwrap();
        open_run(&c, "run-2", "p1", "h", false, None, "live").unwrap();
        write_device(
            &c,
            "run-2",
            "dev-1",
            "192.0.2.7",
            Some("cisco_ios"),
            None,
            &[],
            "",
            "",
            None,
            &[],
            None,
            &[],
            None,
        )
        .unwrap();
        write_log(&c, "run-2", "dev-1", 1, &entry("show_switch", "ok")).unwrap();
        write_log(
            &c,
            "run-2",
            "dev-1",
            2,
            &entry("show_module", "unsupported"),
        )
        .unwrap();
        finish_run(&c, "run-2", "finished").unwrap();
        let latest = unsupported_by_host(&c, "p1").unwrap();
        assert_eq!(
            latest
                .get("192.0.2.7")
                .map(|s| s.iter().cloned().collect::<Vec<_>>()),
            Some(vec!["show_module".to_string()])
        );
        // Another project's hosts are not consulted.
        assert!(unsupported_by_host(&c, "p2").unwrap().is_empty());
    }

    /// What a device refused stays refused until it is asked again and
    /// answers. A run that did not ask it forgets nothing: the next run,
    /// which leaves the command out because it was refused; captures read
    /// in from a folder; a preview of the plan. Only a run that asks the
    /// command again and is answered takes it off the list.
    #[test]
    fn what_a_host_refused_is_not_forgotten_by_a_run_that_did_not_ask_it() {
        let c = conn();
        let entry = |step: &str, status: &str| LogEntry {
            device_id: "dev-1".into(),
            seq: 1,
            step_id: step.into(),
            cmd: step.into(),
            kind: "command".into(),
            context_kind: None,
            context_name: None,
            gate: "always".into(),
            parser: "none".into(),
            feeds: vec![],
            status: status.into(),
            duration_ms: 1,
            rows: 0,
            raw_ref: None,
            error: None,
            verified: None,
            shadow: None,
            shadow_detail: None,
            engine: None,
            ran_at: None,
        };
        // A run of the host at its time, with what its commands came to.
        let run = |id: &str, source: &str, plan_only: bool, at: i64, steps: &[(&str, &str)]| {
            open_run(&c, id, "p1", "h", plan_only, None, source).unwrap();
            write_device(
                &c,
                id,
                "dev-1",
                "192.0.2.7",
                Some("cisco_ios"),
                None,
                &[],
                "",
                "",
                None,
                &[],
                None,
                &[],
                None,
            )
            .unwrap();
            c.execute(
                "UPDATE collection_devices SET collected_at = ?2 WHERE run_id = ?1",
                params![id, at],
            )
            .unwrap();
            for (n, (step, status)) in steps.iter().enumerate() {
                write_log(&c, id, "dev-1", n as i64 + 1, &entry(step, status)).unwrap();
            }
            finish_run(&c, id, "finished").unwrap();
        };
        let refused = || {
            unsupported_by_host(&c, "p1")
                .unwrap()
                .remove("192.0.2.7")
                .map(|s| s.into_iter().collect::<Vec<_>>())
                .unwrap_or_default()
        };
        run(
            "run-1",
            "live",
            false,
            1000,
            &[("show_switch", "unsupported"), ("show_version", "ok")],
        );
        assert_eq!(refused(), ["show_switch"]);
        // The next run leaves it out, as told: it is still refused after it.
        run(
            "run-2",
            "live",
            false,
            2000,
            &[("show_switch", "skipped"), ("show_version", "ok")],
        );
        assert_eq!(refused(), ["show_switch"], "after the run that left it out");
        // Captures read in from a folder are no answer of the device's to this.
        run("run-3", "import", false, 3000, &[("show_version", "ok")]);
        assert_eq!(refused(), ["show_switch"], "after an import");
        // A preview of the plan asks none of the commands.
        run("run-4", "live", true, 4000, &[]);
        assert_eq!(refused(), ["show_switch"], "after a preview of the plan");
        // Asked again and answered: it is refused no longer.
        run(
            "run-5",
            "live",
            false,
            5000,
            &[("show_switch", "ok"), ("show_version", "ok")],
        );
        assert!(refused().is_empty(), "{:?}", refused());
    }

    /// Each host's OS from its latest device row in the project; a host
    /// whose latest row failed is forgotten, and another project's hosts
    /// are not consulted.
    #[test]
    fn a_hosts_last_identified_os_is_its_latest_rows() {
        let c = conn();
        let device = |run: &str, host: &str, os: Option<&str>, failure: Option<&str>| {
            write_device(
                &c,
                run,
                &format!("dev-{host}"),
                host,
                os,
                None,
                &[],
                "",
                "",
                None,
                &[],
                failure,
                &[],
                None,
            )
            .unwrap();
        };
        open_run(&c, "run-1", "p1", "h", false, None, "live").unwrap();
        device("run-1", "192.0.2.1", Some("cisco_ios"), None);
        device("run-1", "192.0.2.2", Some("arista_eos"), None);
        device("run-1", "192.0.2.3", None, Some("timeout"));
        c.execute(
            "UPDATE collection_devices SET collected_at = collected_at - 10000 WHERE run_id = 'run-1'",
            [],
        )
        .unwrap();
        open_run(&c, "run-2", "p1", "h", false, None, "live").unwrap();
        // Replaced by another vendor's, and found so.
        device("run-2", "192.0.2.1", Some("juniper_junos"), None);
        // Failed this time: forgotten.
        device("run-2", "192.0.2.2", Some("arista_eos"), Some("auth"));
        open_run(&c, "run-3", "p2", "h", false, None, "live").unwrap();
        device("run-3", "192.0.2.9", Some("cisco_nxos"), None);
        let last = last_os_by_host(&c, "p1").unwrap();
        assert_eq!(
            last.into_iter().collect::<Vec<_>>(),
            vec![("192.0.2.1".to_string(), "juniper_junos".to_string())]
        );
    }

    /// A run's devices are the ones it read anything from: an address that
    /// never answered, or whose login was refused, is not a device of the
    /// run, and a device that failed part-way is. What a person is told of
    /// the run counts each device once: read to its end, failed, or stopped
    /// on. And the run's tables are read for the devices that answered and
    /// no others: one whose platform was only named beforehand is not among
    /// them.
    #[test]
    fn a_run_counts_the_devices_it_read_and_not_the_addresses_that_failed() {
        let c = conn();
        open_run(&c, "run-1", "p1", "seed", false, None, "live").unwrap();
        let device = |id: &str, os: Option<&str>, failure: Option<&str>| {
            write_device(
                &c,
                "run-1",
                id,
                id,
                os,
                None,
                &[],
                "",
                "",
                None,
                &[],
                failure,
                &[],
                None,
            )
            .unwrap();
        };
        device("192.0.2.1", Some("cisco_ios"), None);
        // Failed part-way: one of its commands had answered.
        device("192.0.2.2", Some("cisco_ios"), Some("timeout"));
        c.execute(
            "INSERT INTO command_log (run_id, device_id, seq, step_id, cmd, kind, status, collected_at)
             VALUES ('run-1', '192.0.2.2', 0, 's1', 'show version', 'command', 'ok', 0)",
            [],
        )
        .unwrap();
        for n in 3..=6 {
            device(&format!("192.0.2.{n}"), None, Some("timeout"));
        }
        // Its platform named beforehand, and its session never opened:
        // nothing of it answered.
        device("192.0.2.7", Some("cisco_ios"), Some("error"));
        // The run was stopped on two: one had answered a command, the
        // other had not been recognised yet.
        device("192.0.2.8", Some("cisco_ios"), Some("stopped"));
        c.execute(
            "INSERT INTO command_log (run_id, device_id, seq, step_id, cmd, kind, status, collected_at)
             VALUES ('run-1', '192.0.2.8', 0, 's1', 'show version', 'command', 'ok', 0)",
            [],
        )
        .unwrap();
        device("192.0.2.9", None, Some("stopped"));
        let runs = list_runs(&c, "p1").unwrap();
        // The devices it has anything from: read, failed part-way, stopped part-way.
        assert_eq!(runs[0].devices, 3);
        // What is told of it: every device once.
        assert_eq!(
            (runs[0].read, runs[0].failed, runs[0].stopped),
            (1, 6, 2),
            "read, failed, stopped"
        );
        // Every address it tried is still listed with the run.
        assert_eq!(list_devices(&c, "run-1").unwrap().len(), 9);
        // Its tables are read for the devices that answered, and for none
        // of the others: not the one whose platform was only named.
        let mut read: Vec<String> = topology_input(&c, "run-1")
            .unwrap()
            .into_iter()
            .map(|d| d.host)
            .collect();
        read.sort();
        assert_eq!(read, ["192.0.2.1", "192.0.2.2", "192.0.2.8"]);
        assert_eq!(
            answered_devices(&c, "run-1")
                .unwrap()
                .into_iter()
                .collect::<Vec<_>>(),
            ["192.0.2.1", "192.0.2.2", "192.0.2.8"]
        );
        // When it began, and that it has not ended.
        let (began, ended) = run_began_and_ended(&c, "run-1").unwrap();
        assert_eq!((began, ended), (runs[0].started_ms, None));
        finish_run(&c, "run-1", "finished").unwrap();
        let ended = run_began_and_ended(&c, "run-1").unwrap().1;
        assert_eq!(ended, list_runs(&c, "p1").unwrap()[0].finished_ms);
        assert!(ended.is_some());
    }

    #[test]
    fn a_run_its_devices_and_its_log_read_back_and_cascade() {
        let c = conn();
        open_run(&c, "run-1", "p1", "seed", true, Some("/tmp/diag"), "live").unwrap();
        write_device(
            &c,
            "run-1",
            "dev-1",
            "h",
            None,
            None,
            &[],
            "",
            "",
            Some("vdom"),
            &["root".into()],
            Some("auth"),
            &["no".into()],
            Some(&json!({"steps": []})),
        )
        .unwrap();
        let e = LogEntry {
            device_id: "dev-1".into(),
            seq: 1,
            step_id: "show_version".into(),
            cmd: "show version".into(),
            kind: "command".into(),
            context_kind: None,
            context_name: None,
            gate: "always".into(),
            parser: "textfsm:x".into(),
            feeds: vec!["device".into()],
            status: "ok".into(),
            duration_ms: 12,
            rows: 1,
            raw_ref: Some("h/001-show-version.txt".into()),
            error: None,
            verified: Some("lab".into()),
            shadow: None,
            shadow_detail: None,
            engine: Some("rust".into()),
            ran_at: None,
        };
        write_log(&c, "run-1", "dev-1", 1, &e).unwrap();
        finish_run(&c, "run-1", "finished").unwrap();
        let runs = list_runs(&c, "p1").unwrap();
        assert_eq!(runs.len(), 1);
        // Its one address refused the login: listed with the run below, and
        // not a device the run read.
        assert!(
            runs[0].plan_only
                && runs[0].devices == 0
                && runs[0].status == "finished"
                && runs[0].finished_ms.is_some()
        );
        let devices = list_devices(&c, "run-1").unwrap();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].contexts, vec!["root"]);
        assert_eq!(devices[0].failure.as_deref(), Some("auth"));
        assert_eq!(devices[0].plan.as_ref().unwrap()["steps"], json!([]));
        let log = list_log(&c, "run-1", Some("dev-1")).unwrap();
        assert_eq!(log[0].raw_ref.as_deref(), Some("h/001-show-version.txt"));
        assert_eq!(run_project(&c, "run-1").unwrap().as_deref(), Some("p1"));
        c.execute("DELETE FROM collection_runs WHERE id = 'run-1'", [])
            .unwrap();
        assert!(list_devices(&c, "run-1").unwrap().is_empty());
        assert!(list_log(&c, "run-1", None).unwrap().is_empty());
    }
}

/// A database made new today must have what a migrated one has.
/// The runner stamps a new database with the current version without
/// running the steps, so a table that only a migration creates was never
/// made on a fresh install.
#[cfg(test)]
mod fresh {
    #[test]
    fn a_brand_new_database_has_the_collection_tables_and_the_shadow_columns() {
        let dir = std::env::temp_dir().join(format!(
            "cv-fresh-{}-{}",
            std::process::id(),
            crate::db::now_ms()
        ));
        let conn = crate::db::open(&dir.join("corelens.db")).unwrap();
        for table in [
            "collection_runs",
            "collection_devices",
            "command_log",
            "command_raw",
            "d_arp",
            "d_route",
            "d_neighbor",
            "d_link",
            "d_l3_adjacency",
        ] {
            let n: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    [table],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(n, 1, "a fresh database has no {table}");
        }
        let cols: Vec<String> = conn
            .prepare("PRAGMA table_info(command_log)")
            .unwrap()
            .query_map([], |r| r.get::<_, String>(1))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        for c in ["shadow", "shadow_detail", "engine"] {
            assert!(
                cols.iter().any(|x| x == c),
                "a fresh command_log has no {c}"
            );
        }
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A database made before `ap` had its neighbour columns gets
    /// them on open, and a row with them is written whole.
    #[test]
    fn a_typed_table_made_without_a_column_gains_it() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE d_ap (run_id TEXT NOT NULL, device_id TEXT NOT NULL, command_id TEXT NOT NULL, ap_name TEXT, ap_ip TEXT, extra TEXT NOT NULL DEFAULT '{}', collected_at INTEGER NOT NULL);").unwrap();
        super::discovery_tables(&conn).unwrap();
        super::typed_columns(&conn).unwrap();
        let cols: Vec<String> = conn
            .prepare("PRAGMA table_info(d_ap)")
            .unwrap()
            .query_map([], |r| r.get::<_, String>(1))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        for c in [
            "nbr_switch",
            "nbr_ip",
            "nbr_chassis",
            "nbr_platform",
            "local_port",
            "nbr_port_id",
        ] {
            assert!(
                cols.iter().any(|x| x == c),
                "d_ap still has no {c}: {cols:?}"
            );
        }
    }
}

/// Schema 8: the spec's `link` and `l3_adjacency`, written by the
/// topology builder for a collection run. Evidence is kept whole, as JSON.
pub fn topology_tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS d_link (
            run_id TEXT NOT NULL REFERENCES collection_runs (id) ON DELETE CASCADE,
            a_dev TEXT NOT NULL, a_if TEXT, b_dev TEXT NOT NULL, b_if TEXT,
            kind TEXT NOT NULL, confidence REAL NOT NULL, both_directions INTEGER NOT NULL,
            lag_group TEXT, evidence TEXT NOT NULL DEFAULT '[]'
        );
        CREATE INDEX IF NOT EXISTS d_link_run ON d_link (run_id);
        CREATE TABLE IF NOT EXISTS d_l3_adjacency (
            run_id TEXT NOT NULL REFERENCES collection_runs (id) ON DELETE CASCADE,
            a_dev TEXT NOT NULL, a_if TEXT, a_vrf TEXT, b_dev TEXT NOT NULL, b_if TEXT, b_vrf TEXT,
            subnet TEXT NOT NULL, proto TEXT, confidence REAL NOT NULL
        );
        CREATE INDEX IF NOT EXISTS d_l3_adjacency_run ON d_l3_adjacency (run_id);
        "#,
    )
}

/// Replace a run's links and layer-3 adjacencies with the graph's.
pub fn write_topology(
    conn: &Connection,
    run_id: &str,
    graph: &corelens_topology::Graph,
) -> rusqlite::Result<()> {
    let name = |id: &str| {
        graph
            .node(id)
            .map(|n| n.name.clone())
            .unwrap_or_else(|| id.to_string())
    };
    conn.execute("DELETE FROM d_link WHERE run_id = ?1", params![run_id])?;
    conn.execute(
        "DELETE FROM d_l3_adjacency WHERE run_id = ?1",
        params![run_id],
    )?;
    for l in &graph.links {
        conn.execute(
            "INSERT INTO d_link (run_id, a_dev, a_if, b_dev, b_if, kind, confidence, both_directions, lag_group, evidence) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                run_id,
                name(&l.a.node),
                l.a.port,
                name(&l.b.node),
                l.b.port,
                serde_json::to_value(l.kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default(),
                l.confidence as f64,
                l.both_directions as i64,
                l.bundle.as_ref().and_then(|b| b.a_name.clone()),
                serde_json::to_string(&l.evidence).unwrap_or_else(|_| "[]".into())
            ],
        )?;
    }
    for a in &graph.l3 {
        conn.execute(
            "INSERT INTO d_l3_adjacency (run_id, a_dev, a_if, a_vrf, b_dev, b_if, b_vrf, subnet, proto, confidence) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![run_id, name(&a.a), a.a_if, a.vrf, name(&a.b), a.b_if, a.vrf, a.subnet, a.confirmed_by.join(","), a.confidence as f64],
        )?;
    }
    Ok(())
}

/// Everything the builder reads for one run: each device and its rows by table.
pub fn topology_input(
    conn: &Connection,
    run_id: &str,
) -> rusqlite::Result<Vec<corelens_topology::DeviceIn>> {
    run_input(conn, run_id, false, None)
}

/// `topology_input` with only `tables` read: what a question across many
/// runs needs, without each run's whole set of tables.
pub fn tables_input(
    conn: &Connection,
    run_id: &str,
    tables: &[&str],
) -> rusqlite::Result<Vec<corelens_topology::DeviceIn>> {
    run_input(conn, run_id, false, Some(tables))
}

/// `topology_input` with each row's hash kept beside its extra
/// (`corelens_query::cite::HASH`), so a question asked of the run cites
/// each row by the handle `read_table` gives it.
pub fn query_input(
    conn: &Connection,
    run_id: &str,
) -> rusqlite::Result<Vec<corelens_topology::DeviceIn>> {
    run_input(conn, run_id, true, None)
}

fn run_input(
    conn: &Connection,
    run_id: &str,
    keep_hash: bool,
    only: Option<&[&str]>,
) -> rusqlite::Result<Vec<corelens_topology::DeviceIn>> {
    let mut out = Vec::new();
    // A device that failed with nothing answered is no device of the run's
    // tables: one never recognised, and one whose platform was named
    // beforehand (a hint, or what its last run found) and whose session
    // then would not open. Neither was read.
    let answered = answered_devices(conn, run_id)?;
    for d in list_devices(conn, run_id)? {
        if !answered.contains(&d.device_id) {
            continue;
        }
        let mut tables = std::collections::BTreeMap::new();
        for (table, _) in TABLES {
            if only.is_some_and(|o| !o.contains(table)) {
                continue;
            }
            let rows: Vec<corelens_topology::Row> =
                read_table(conn, run_id, table, Some(&d.device_id))?
                    .into_iter()
                    .filter_map(|v| {
                        let mut o = v.as_object()?.clone();
                        let command = o
                            .remove("_command")
                            .and_then(|c| c.as_str().map(str::to_string))
                            .unwrap_or_default();
                        o.remove("_device");
                        let hash = o.remove("_h");
                        let mut extra = o
                            .remove("_extra")
                            .and_then(|e| e.as_object().cloned())
                            .unwrap_or_default();
                        if let Some(h) = hash.filter(|_| keep_hash) {
                            extra.insert(corelens_query::cite::HASH.into(), h);
                        }
                        // The row's line in the command log, which `reply_of` reads.
                        if let Some(seq) = o.remove("_seq") {
                            extra.insert(SEQ.into(), seq);
                        }
                        // When the reply arrived: forwarding tables read minutes
                        // apart may disagree, and the builder says so.
                        let at = o.remove("_ran_at").and_then(|v| v.as_i64());
                        let columns = o
                            .into_iter()
                            .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_string())))
                            .collect();
                        Some(corelens_topology::Row {
                            command,
                            columns,
                            extra,
                            at,
                        })
                    })
                    .collect();
            if !rows.is_empty() {
                tables.insert((*table).to_string(), rows);
            }
        }
        out.push(corelens_topology::DeviceIn {
            device_id: d.device_id,
            host: d.host,
            os: d.os,
            role: d.role,
            prompt: d.prompt,
            version_text: d.version_text,
            tables,
        });
    }
    Ok(out)
}

/// When a reply was read, and the command as it was sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RanAt {
    /// The command as sent, context included (`show ip route vrf A`); the
    /// step's id where no command log line stands behind the rows.
    pub cmd: String,
    /// When the reply arrived, in ms since the epoch: this computer's clock
    /// when Corelens received it, not a time the device reported.
    pub at: i64,
}

/// The key under which `topology_input` keeps a row's command log line in
/// `Row::extra`. No template returns a field of that name.
const SEQ: &str = "_seq";

/// The reply a row of `topology_input` was read from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reply {
    /// Its line in the device's command log: one reply, even where the
    /// same step was sent once per VRF or context.
    Line(i64),
    /// A row with no log line behind it, known only by its step (`Row::command`).
    Step(String),
}

/// Which reply `row`, as `topology_input` returns it, was read from.
pub fn reply_of(row: &corelens_topology::Row) -> Reply {
    match row.extra.get(SEQ).and_then(serde_json::Value::as_i64) {
        Some(seq) => Reply::Line(seq),
        None => Reply::Step(row.command.clone()),
    }
}

/// A run's rows by device and the reply they were read from (`reply_of`)
/// to when that reply arrived and the command as sent, so a fact the
/// builder reads can cite its command and its time. `topology_input` keeps
/// only text columns, so the time travels beside it rather than in the row.
/// Each row's own command log line answers for it, so a step sent once per
/// VRF cites each VRF's reply, and a reply that produced no row (one that
/// failed or timed out) is cited by nothing. A row with a time of its own
/// and no log line is known by its step, at the latest such time.
pub fn run_times(
    conn: &Connection,
    run_id: &str,
) -> rusqlite::Result<std::collections::BTreeMap<(String, Reply), RanAt>> {
    let mut out: std::collections::BTreeMap<(String, Reply), RanAt> =
        std::collections::BTreeMap::new();
    for (table, _) in TABLES {
        // The same time and command `read_table` gives the row.
        let mut stmt = conn.prepare(&format!(
            "SELECT DISTINCT d.device_id, d.command_seq, COALESCE(d.ran_at, l.ran_at), COALESCE(l.cmd, d.command_id)
             FROM d_{table} d LEFT JOIN command_log l ON l.run_id = d.run_id AND l.device_id = d.device_id AND l.seq = d.command_seq
             WHERE d.run_id = ?1 AND d.command_seq IS NOT NULL AND COALESCE(d.ran_at, l.ran_at) IS NOT NULL"
        ))?;
        for r in stmt.query_map(params![run_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
            ))
        })? {
            let (device, seq, at, cmd) = r?;
            out.insert((device, Reply::Line(seq)), RanAt { cmd, at });
        }
        let mut stmt = conn.prepare(&format!("SELECT device_id, command_id, MAX(ran_at) FROM d_{table} WHERE run_id = ?1 AND command_seq IS NULL AND ran_at IS NOT NULL GROUP BY device_id, command_id"))?;
        for r in stmt.query_map(params![run_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })? {
            let (device, step, at) = r?;
            let slot = out
                .entry((device, Reply::Step(step.clone())))
                .or_insert(RanAt {
                    cmd: step.clone(),
                    at,
                });
            if at > slot.at {
                slot.at = at;
            }
        }
    }
    Ok(out)
}

/// End to end below the page: rows as a collection writes them, read
/// back as the builder's input, built, written to `d_link`, and stored as a
/// crawl run the review screen reads.
#[cfg(test)]
mod topology_tests {
    use super::*;
    use corelens_collect::tables::normalise;
    use serde_json::json;

    #[test]
    fn a_runs_rows_become_links_and_a_crawl_run() {
        let dir = std::env::temp_dir().join(format!(
            "cv-topo-{}-{}",
            std::process::id(),
            crate::db::now_ms()
        ));
        let conn = crate::db::open(&dir.join("corelens.db")).unwrap();
        conn.execute(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1','P',0,0)",
            [],
        )
        .unwrap();
        open_run(&conn, "col-1", "p1", "192.0.2.1", false, None, "live").unwrap();
        for (dev, host, name, peer, peer_ip, local, remote) in [
            (
                "dev-a",
                "192.0.2.1",
                "SW-A",
                "SW-B",
                "192.0.2.2",
                "Gi1/0/1",
                "Gi1/0/2",
            ),
            (
                "dev-b",
                "192.0.2.2",
                "SW-B",
                "SW-A",
                "192.0.2.1",
                "Gi1/0/2",
                "Gi1/0/1",
            ),
        ] {
            write_device(
                &conn,
                "col-1",
                dev,
                host,
                Some("cisco_ios"),
                Some("switch"),
                &[],
                "",
                &format!("{name}#"),
                None,
                &[],
                None,
                &[],
                None,
            )
            .unwrap();
            write_row(
                &conn,
                "col-1",
                dev,
                "show_version",
                &normalise(
                    "device",
                    &json!({"hostname": name, "serial": format!("FAKE-{name}")}),
                ),
            )
            .unwrap();
            write_row(&conn, "col-1", dev, "show_cdp_neighbors_detail", &{
                let mut n = normalise("neighbor", &json!({"neighbor_name": peer, "local_interface": local, "neighbor_interface": remote, "mgmt_address": peer_ip}));
                n.columns.insert("proto".into(), "cdp".into());
                n
            })
            .unwrap();
            write_row(&conn, "col-1", dev, "show_ip_route", &normalise("route", &json!({"protocol": "S", "network": "0.0.0.0", "prefix_length": "0", "nexthop_ip": "192.0.2.254"}))).unwrap();
        }
        let input = topology_input(&conn, "col-1").unwrap();
        assert_eq!(input.len(), 2);
        assert_eq!(
            input[0].rows("neighbor")[0].command,
            "show_cdp_neighbors_detail"
        );
        let graph = corelens_topology::build(&input);
        // One cable; and each switch's default route leaves by the same
        // public address, the way out, which is no cable.
        let cables: Vec<&corelens_topology::Link> =
            graph.links.iter().filter(|l| l.kind.is_cable()).collect();
        assert_eq!(cables.len(), 1);
        assert!(cables[0].both_directions);
        assert_eq!(graph.links.len(), 3, "{:#?}", graph.links);
        write_topology(&conn, "col-1", &graph).unwrap();
        let (n, conf): (i64, f64) = conn
            .query_row(
                "SELECT COUNT(*), MAX(confidence) FROM d_link WHERE run_id = 'col-1' AND kind != 'default_route'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((n, conf), (1, 1.0));
        let ways_out: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM d_link WHERE run_id = 'col-1' AND kind = 'default_route' AND b_dev = '192.0.2.254'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(ways_out, 2);
        // Stored as a crawl run the way collection_topology stores it, and read back as the review reads one.
        let view = corelens_topology::crawl_view::view(&graph);
        crate::db::open_crawl_run(&conn, "topo-1", "p1", 1, "collection col-1").unwrap();
        for d in &view.devices {
            crate::db::append_crawl_device(&conn, "topo-1", &serde_json::to_string(d).unwrap())
                .unwrap();
        }
        crate::db::close_crawl_run(
            &conn,
            "topo-1",
            "complete",
            &json!({"notVisited": view.not_visited, "failures": [], "cancelled": false})
                .to_string(),
        )
        .unwrap();
        let back = crate::db::crawl_run_result(&conn, "topo-1", "p1")
            .unwrap()
            .unwrap();
        let devices = back["devices"].as_array().unwrap();
        assert_eq!(devices.len(), 2);
        let a = devices.iter().find(|d| d["hostname"] == "SW-A").unwrap();
        assert_eq!(a["neighbors"][0]["shortName"], "SW-B");
        assert_eq!(a["neighbors"][0]["localInterface"], "Gi1/0/1");
        // `details` is flattened into the device, as the crawl writes it.
        assert_eq!(
            a["routes"][0]["prefix"], "0.0.0.0/0",
            "Path-Trace reads routes from the newest run"
        );
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Below the page: route, address and ARP rows as a collection
    /// stores them (the IOS templates' own field names), read back and traced.
    #[test]
    fn a_runs_stored_rows_are_traced() {
        let dir = std::env::temp_dir().join(format!(
            "cv-path-{}-{}",
            std::process::id(),
            crate::db::now_ms()
        ));
        let conn = crate::db::open(&dir.join("corelens.db")).unwrap();
        conn.execute(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1','P',0,0)",
            [],
        )
        .unwrap();
        open_run(&conn, "col-2", "p1", "192.0.2.1", false, None, "live").unwrap();
        let row = |dev: &str, cmd: &str, table: &str, v: serde_json::Value| {
            write_row(&conn, "col-2", dev, cmd, &normalise(table, &v)).unwrap()
        };
        write_device(
            &conn,
            "col-2",
            "r1",
            "192.0.2.1",
            Some("cisco_ios"),
            Some("router"),
            &[],
            "",
            "R1#",
            None,
            &[],
            None,
            &[],
            None,
        )
        .unwrap();
        row(
            "r1",
            "show_version",
            "device",
            json!({"hostname": "R1", "serial": "FAKE-R1"}),
        );
        row(
            "r1",
            "show_ip_route",
            "route",
            json!({"protocol": "C", "network": "192.0.2.0", "prefix_length": "24", "nexthop_if": "GigabitEthernet0/0"}),
        );
        row(
            "r1",
            "show_ip_route",
            "route",
            json!({"protocol": "C", "network": "198.51.100.0", "prefix_length": "30", "nexthop_if": "GigabitEthernet0/1"}),
        );
        row(
            "r1",
            "show_ip_route",
            "route",
            json!({"protocol": "S", "network": "203.0.113.0", "prefix_length": "24", "nexthop_ip": "198.51.100.2"}),
        );
        write_device(
            &conn,
            "col-2",
            "r2",
            "198.51.100.2",
            Some("cisco_ios"),
            Some("router"),
            &[],
            "",
            "R2#",
            None,
            &[],
            None,
            &[],
            None,
        )
        .unwrap();
        row(
            "r2",
            "show_version",
            "device",
            json!({"hostname": "R2", "serial": "FAKE-R2"}),
        );
        row(
            "r2",
            "show_ip_interface_brief",
            "ip_address",
            json!({"interface": "GigabitEthernet0/1", "ip_address": "198.51.100.2"}),
        );
        row(
            "r2",
            "show_ip_route",
            "route",
            json!({"protocol": "C", "network": "198.51.100.0", "prefix_length": "30", "nexthop_if": "GigabitEthernet0/1"}),
        );
        row(
            "r2",
            "show_ip_route",
            "route",
            json!({"protocol": "C", "network": "203.0.113.0", "prefix_length": "24", "nexthop_if": "GigabitEthernet0/2"}),
        );
        row(
            "r2",
            "show_ip_arp",
            "arp",
            json!({"address": "203.0.113.9", "mac_address": "0000.0000.0309", "interface": "GigabitEthernet0/2"}),
        );
        let input = topology_input(&conn, "col-2").unwrap();
        let out = corelens_path::trace_run(
            &input,
            &corelens_path::Request {
                from: "192.0.2.10".into(),
                to: "203.0.113.9".into(),
                ..Default::default()
            },
        );
        let p = &out.forward.paths[0];
        assert_eq!(
            p.hops.iter().map(|h| h.device.as_str()).collect::<Vec<_>>(),
            vec!["R1", "R2"],
            "{:#?}",
            out.forward
        );
        assert_eq!(p.hops[0].next_hop.as_deref(), Some("198.51.100.2"));
        assert_eq!(
            p.hops[0].out_interface.as_deref(),
            Some("GigabitEthernet0/1")
        );
        assert_eq!(p.hops[1].next_hop_mac.as_deref(), Some("000000000309"));
        assert!(matches!(
            p.ending,
            corelens_path::walk::Ending::Delivered { .. }
        ));
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
