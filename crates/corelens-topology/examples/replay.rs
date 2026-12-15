//! Replays kept replies through the catalog's parsers, the table normaliser
//! and the topology builder, and prints what each command gave and what the
//! graph became. A lab harness: it reads replies from a folder, sends
//! nothing and writes nothing.
//!
//! ```text
//! cargo run -p corelens-topology --example replay -- [--rows <table>[,<table>...]] [--json] <os>=<dir> [<os>=<dir> ...]
//! ```
//!
//! Each `<dir>` holds one device's replies as `NNN-<command>.txt`, the
//! command with every character that is not a letter or a digit written
//! as `-`, as a collection's diagnostic folder keeps them; `<os>` is the
//! catalog that reads them and the folder's name is the address the device
//! was reached on. A reply that starts with a `#` comment block is read from
//! the first blank line on. `--rows` also prints every row of the tables it
//! names; `--json` prints the whole graph as JSON after the summary.
//!
//! The graph is printed in an order of its own (nodes by kind and name,
//! links and the rest sorted), so two replays of the same devices given in
//! a different order can be compared line by line.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use corelens_catalog::load_dir;
use corelens_catalog::schema::Catalog;
use corelens_catalog::textfsm::Engine;
use corelens_collect::capabilities::role_hint;
use corelens_collect::follow::found_in_rows;
use corelens_collect::reply::{rows_from_reply, step_of};
use corelens_collect::run::RunOptions;
use corelens_collect::tables::{across_commands, Normalised};
use corelens_topology::*;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A command as a kept reply's file names it.
fn slug(cmd: &str) -> String {
    cmd.to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// The reply itself, without the comment block a capture may start with.
fn reply_text(raw: &str) -> String {
    if !raw.starts_with('#') {
        return raw.to_string();
    }
    let mut lines = raw.lines();
    for l in lines.by_ref() {
        if l.trim().is_empty() {
            break;
        }
    }
    lines.collect::<Vec<_>>().join("\n")
}

/// One device's kept replies read as a collection reads them, and what
/// each command gave printed on the way.
fn device(
    catalog: &Catalog,
    dir: &Path,
    options: &RunOptions,
    show: &BTreeSet<String>,
) -> DeviceIn {
    let host = dir
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    println!("\n=== {host} as {}", catalog.os);
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "txt"))
        .collect();
    files.sort();
    let probe = catalog.fingerprint.as_ref().map(|f| slug(&f.probe));
    let mut version_text = String::new();
    let mut stored: Vec<(String, Normalised)> = Vec::new();
    for file in files {
        let name = file
            .file_stem()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let Some((_, said)) = name.split_once('-') else {
            continue;
        };
        let Some(command) = catalog.commands.iter().find(|c| slug(&c.cmd) == said) else {
            println!("  {said:<55} no catalog command");
            continue;
        };
        let raw = match std::fs::read_to_string(&file) {
            Ok(raw) => reply_text(&raw),
            Err(e) => {
                println!("  {:<55} not read: {e}", command.cmd);
                continue;
            }
        };
        if version_text.is_empty() && probe.as_deref() == Some(said) {
            version_text = raw.clone();
        }
        let mut step = step_of(command);
        step.parser = command.ssh_parser().to_string();
        let reply = rows_from_reply(&step, &raw, catalog, options);
        let mut per_table: BTreeMap<&str, usize> = BTreeMap::new();
        for n in &reply.rows {
            *per_table.entry(n.table.as_str()).or_default() += 1;
        }
        println!(
            "  {:<55} {:>5} lines  {:<11} {:>4} rows by {}  {:?}{}",
            step.cmd,
            raw.lines().count(),
            reply.outcome.status,
            reply.outcome.rows.len(),
            step.parser,
            per_table,
            reply
                .outcome
                .error
                .as_deref()
                .map(|e| format!("  ({e})"))
                .unwrap_or_default()
        );
        stored.extend(reply.rows.into_iter().map(|n| (step.id.clone(), n)));
    }
    across_commands(&mut stored, |s| s.as_str());
    let found = found_in_rows(&stored.iter().map(|(_, n)| n.clone()).collect::<Vec<_>>());
    println!("  its own addresses: {:?}", found.own);
    println!("  to collect next: {:?}", found.next);
    println!("  named without an address: {:?}", found.unreachable);
    let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    for (command, n) in stored {
        if show.contains(&n.table) {
            println!("    {} {:?}", n.table, n.columns);
        }
        tables.entry(n.table).or_default().push(Row {
            command,
            columns: n.columns,
            extra: n.extra,
            at: None,
        });
    }
    println!(
        "  tables: {}",
        tables
            .iter()
            .map(|(t, rows)| format!("{t} {}", rows.len()))
            .collect::<Vec<_>>()
            .join(", ")
    );
    DeviceIn {
        device_id: host.clone(),
        host,
        os: Some(catalog.os.clone()),
        role: Some(role_hint(catalog, &version_text)).filter(|r| r != "unknown"),
        prompt: String::new(),
        version_text,
        tables,
    }
}

fn print_graph(graph: &Graph) {
    println!(
        "\n=== graph: {} nodes, {} links, {} layer-3 adjacencies, {} endpoints, {} unplaced",
        graph.nodes.len(),
        graph.links.len(),
        graph.l3.len(),
        graph.endpoints.len(),
        graph.unplaced.len()
    );
    let name = |id: &str| {
        graph
            .node(id)
            .map(|n| n.name.clone())
            .unwrap_or_else(|| id.to_string())
    };
    for n in &graph.nodes {
        println!(
            "  node {:<28} {:?} os={} model={} mgmt={} addresses={} macs={}",
            n.name,
            n.kind,
            n.os.as_deref().unwrap_or("-"),
            n.model.as_deref().unwrap_or("-"),
            n.mgmt_ip.as_deref().unwrap_or("-"),
            n.addresses.len(),
            n.macs.len()
        );
    }
    let end = |e: &End| format!("{} {}", name(&e.node), e.port.as_deref().unwrap_or("-"));
    let mut lines: Vec<String> = graph
        .links
        .iter()
        .map(|l| {
            let (a, b) = (end(&l.a), end(&l.b));
            let (a, b) = if a <= b { (a, b) } else { (b, a) };
            format!(
                "  link {a} <-> {b}  {:?} {:.2} from {} rows",
                l.kind,
                l.confidence,
                l.evidence.len()
            )
        })
        .collect();
    lines.extend(graph.l3.iter().map(|l| {
        let side = |node: &str, iface: &Option<String>| {
            format!("{} {}", name(node), iface.as_deref().unwrap_or("-"))
        };
        let (a, b) = (side(&l.a, &l.a_if), side(&l.b, &l.b_if));
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        format!(
            "  layer 3 {a} <-> {b}  {} {:.2} {:?}",
            l.subnet, l.confidence, l.confirmed_by
        )
    }));
    lines.extend(graph.l3_segments.iter().map(|s| {
        let mut members: Vec<String> = s
            .members
            .iter()
            .map(|m| format!("{} {}", name(&m.node), m.iface.as_deref().unwrap_or("-")))
            .collect();
        members.sort();
        format!("  segment {}: {}", s.subnet, members.join(", "))
    }));
    lines.sort();
    for line in lines {
        println!("{line}");
    }
    // What a device administers with no port named: a relation, no cable.
    let mut managed: Vec<String> = graph
        .managed
        .iter()
        .map(|m| {
            format!(
                "  managed {} manages {} ({}{})",
                name(&m.controller),
                name(&m.node),
                m.kind,
                m.via
                    .as_deref()
                    .map(|v| format!(" over {v}"))
                    .unwrap_or_default()
            )
        })
        .collect();
    managed.sort();
    for line in managed {
        println!("{line}");
    }
    // By the place and by the kind of table that placed them there.
    let mut per_port: BTreeMap<(String, Sighting), usize> = BTreeMap::new();
    for e in &graph.endpoints {
        *per_port
            .entry((format!("{} {}", name(&e.switch), e.port), e.source))
            .or_default() += 1;
    }
    for ((port, source), count) in per_port {
        let from = match source {
            Sighting::MacTable => "a forwarding table",
            Sighting::Arp => "an ARP table",
            Sighting::Wireless => "a list of wireless clients",
            Sighting::DeviceList => "a device's own list of hosts",
        };
        println!("  endpoints on {} from {from}: {count}", port.trim_end());
    }
    let mut unplaced: Vec<String> = graph
        .unplaced
        .iter()
        .map(|u| {
            let mut seen: Vec<String> = u
                .seen_on
                .iter()
                .map(|(node, port)| format!("{} {port}", name(node)))
                .collect();
            seen.sort();
            format!("  unplaced {} seen on {}", u.mac, seen.join(", "))
        })
        .collect();
    unplaced.sort();
    for line in unplaced {
        println!("{line}");
    }
    let mut findings: Vec<String> = graph
        .findings
        .iter()
        .map(|f| format!("  finding {}: {}", f.kind, f.note))
        .collect();
    findings.sort();
    for line in findings {
        println!("{line}");
    }
}

fn main() {
    let catalogs = load_dir(&repo().join("resources/catalog")).expect("the catalogs load");
    let options = RunOptions {
        engine: Some(Arc::new(Engine::new(
            repo().join("resources/templates/ntc"),
        ))),
        ..Default::default()
    };
    let mut show: BTreeSet<String> = BTreeSet::new();
    let mut json = false;
    let mut devices = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--json" {
            json = true;
            continue;
        }
        if arg == "--rows" {
            let tables = args.next().expect("--rows <table>[,<table>...]");
            show.extend(tables.split(',').map(|t| t.trim().to_string()));
            continue;
        }
        let (os, dir) = arg
            .split_once('=')
            .unwrap_or_else(|| panic!("{arg}: expected <os>=<dir>"));
        let catalog = catalogs
            .iter()
            .find(|c| c.os == os)
            .unwrap_or_else(|| panic!("no catalog named {os}"));
        devices.push(device(catalog, Path::new(dir), &options, &show));
    }
    if devices.is_empty() {
        eprintln!(
            "usage: replay [--rows <table>[,<table>...]] [--json] <os>=<dir> [<os>=<dir> ...]"
        );
        std::process::exit(2);
    }
    let graph = build(&devices);
    print_graph(&graph);
    if json {
        println!("\n=== graph as JSON");
        println!(
            "{}",
            serde_json::to_string_pretty(&graph).expect("the graph is plain data")
        );
    }
}
