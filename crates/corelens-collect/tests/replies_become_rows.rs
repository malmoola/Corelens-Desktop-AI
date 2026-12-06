//! A reply in hand becomes the rows a collection would store, with no
//! sidecar and no device: a template read by the Rust engine, a Corelens
//! reader, JSON as the sidecar decodes it. A reply nothing reads is said to
//! be compared as text, never passed off as a table with no rows. The
//! replies are the simulated networks' own.

use std::path::PathBuf;
use std::sync::Arc;

use corelens_catalog::textfsm::Engine;
use corelens_catalog::{load_dir, Catalog};
use corelens_collect::reply::{rows_from_reply, step_of, ReplyRows};
use corelens_collect::run::RunOptions;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn catalog(os: &str) -> Catalog {
    load_dir(&repo().join("resources/catalog"))
        .unwrap()
        .into_iter()
        .find(|c| c.os == os)
        .unwrap()
}

fn options() -> RunOptions {
    RunOptions {
        engine: Some(Arc::new(Engine::new(
            repo().join("resources/templates/ntc"),
        ))),
        ..RunOptions::default()
    }
}

fn sim(path: &str) -> String {
    std::fs::read_to_string(repo().join("crates/corelens-sim/networks").join(path)).unwrap()
}

fn read(catalog: &Catalog, cmd: &str, raw: &str, options: &RunOptions) -> ReplyRows {
    let c = catalog
        .commands
        .iter()
        .find(|c| c.cmd == cmd)
        .unwrap_or_else(|| panic!("{} has no `{cmd}`", catalog.os));
    rows_from_reply(&step_of(c), raw, catalog, options)
}

#[test]
fn a_template_s_reply_becomes_its_table_s_rows() {
    let ios = catalog("cisco_ios");
    let reply = read(
        &ios,
        "show interfaces trunk",
        &sim("campus/dist-1/show-interfaces-trunk.txt"),
        &options(),
    );
    assert_eq!(reply.outcome.status, "ok", "{:?}", reply.outcome.error);
    assert!(!reply.as_text);
    let po13 = reply
        .rows
        .iter()
        .find(|n| {
            n.table == "trunk" && n.columns.get("interface").map(String::as_str) == Some("Po13")
        })
        .expect("Po13 is a trunk");
    assert_eq!(
        po13.columns.get("allowed_vlans").map(String::as_str),
        Some("10,20,30,99")
    );

    let reply = read(
        &ios,
        "show ip interface brief",
        &sim("campus/acc-1/show-ip-interface-brief.txt"),
        &options(),
    );
    assert_eq!(reply.outcome.engine.as_deref(), Some("rust"));
    assert!(reply.rows.iter().any(|n| n.table == "interface"));
    assert!(reply.rows.iter().any(|n| n.table == "ip_address"));
}

#[test]
fn routing_neighbours_are_tagged_with_their_protocol_as_a_run_tags_them() {
    let ios = catalog("cisco_ios");
    let reply = read(
        &ios,
        "show ip ospf neighbor",
        &sim("campus/dist-1/show-ip-ospf-neighbor.txt"),
        &options(),
    );
    assert!(!reply.rows.is_empty());
    assert!(
        reply.rows.iter().all(|n| n.table == "routing_neighbor"
            && n.columns.get("proto").map(String::as_str) == Some("ospf")),
        "{:?}",
        reply.rows
    );
}

#[test]
fn json_is_decoded_as_the_sidecar_decodes_it() {
    let nxos = catalog("cisco_nxos");
    let reply = read(
        &nxos,
        "show interface brief",
        &sim("fabric/leaf-1/show-interface-brief-json.txt"),
        &options(),
    );
    assert_eq!(reply.outcome.status, "ok", "{:?}", reply.outcome.error);
    assert!(!reply.as_text);
    assert!(
        reply.rows.iter().filter(|n| n.table == "interface").count() > 1,
        "{:?}",
        reply.rows
    );
    // An empty table asked as JSON prints nothing: no rows, not an error.
    let empty = read(&nxos, "show interface brief", "  \n", &options());
    assert_eq!(empty.outcome.status, "ok");
    assert!(empty.rows.is_empty());
    // A reply that is not JSON is a parse error, as the sidecar says it is.
    let broken = read(
        &nxos,
        "show interface brief",
        "{\"TABLE_interface\": ",
        &options(),
    );
    assert_eq!(broken.outcome.status, "parse_error");
    assert!(broken.rows.is_empty());
}

#[test]
fn a_reply_the_device_refused_is_unsupported_as_the_sidecar_says() {
    // The session's own refusal markers make the sidecar answer
    // `unsupported` before any parser sees the reply.
    let nxos = catalog("cisco_nxos");
    let refused = read(
        &nxos,
        "show interface brief",
        "% Invalid command at '^' marker.",
        &options(),
    );
    assert_eq!(
        refused.outcome.status, "unsupported",
        "{:?}",
        refused.outcome.error
    );
    assert!(refused.rows.is_empty() && refused.outcome.rows.is_empty());

    // A Corelens reader reads anything as rows, so the refusal must be
    // seen before it: otherwise every trunk would seem lost.
    let ios = catalog("cisco_ios");
    for (cmd, opts) in [
        ("show interfaces trunk", options()),
        ("show ip interface brief", options()),
        ("show ip interface brief", RunOptions::default()),
    ] {
        let refused = read(&ios, cmd, "show interfaces trunk\n                    ^\n% Invalid input detected at '^' marker.\n", &opts);
        assert_eq!(
            refused.outcome.status, "unsupported",
            "`{cmd}`: {:?}",
            refused.outcome.error
        );
        assert!(refused.rows.is_empty(), "`{cmd}`");
        assert!(
            refused.outcome.raw.contains("% Invalid input"),
            "the reply is kept as the device gave it"
        );
    }
}

#[test]
fn a_device_made_from_replies_logs_a_refusal_as_unsupported() {
    let ios = catalog("cisco_ios");
    let dir = repo().join("crates/corelens-sim/networks/campus/dist-1");
    let reply = |cmd: &str| -> Option<String> {
        if cmd == "show interfaces trunk" {
            return Some("% Invalid input detected at '^' marker.".into());
        }
        let words: Vec<String> = cmd
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_ascii_lowercase)
            .collect();
        std::fs::read_to_string(dir.join(format!("{}.txt", words.join("-")))).ok()
    };
    let run = corelens_collect::reply::device_run_from_replies(
        &ios,
        "192.0.2.12",
        "DIST-1#",
        reply,
        &options(),
        1,
    );
    let trunk = run
        .results
        .iter()
        .find(|r| r.step.cmd == "show interfaces trunk")
        .expect("the trunk step was planned and answered");
    assert_eq!(trunk.outcome.status, "unsupported");
    assert!(trunk.outcome.rows.is_empty());
    assert!(
        run.results
            .iter()
            .any(|r| r.outcome.status == "ok" && !r.outcome.rows.is_empty()),
        "the other replies are still read"
    );
}

#[test]
fn a_step_without_a_template_is_compared_as_text() {
    let ios = catalog("cisco_ios");
    let config = read(
        &ios,
        "show running-config",
        &sim("campus/acc-1/show-running-config.txt"),
        &options(),
    );
    assert!(config.as_text, "a configuration has no template");
    assert!(config.rows.is_empty());
    assert_eq!(config.outcome.status, "ok");
    // Every step the catalog reads with no template, or that feeds no
    // table, says so; every other does not.
    for c in &ios.commands {
        let reads = c.parser.starts_with("textfsm:")
            || c.parser.starts_with("reader:")
            || c.parser == "json"
            || c.parser == "xml";
        let reply = rows_from_reply(&step_of(c), "", &ios, &options());
        assert_eq!(
            reply.as_text,
            !reads || c.feeds.is_empty(),
            "`{}` ({})",
            c.cmd,
            c.parser
        );
    }
}

#[test]
fn without_the_engine_a_template_is_an_error_not_an_empty_table() {
    let ios = catalog("cisco_ios");
    let reply = read(
        &ios,
        "show interfaces trunk",
        &sim("campus/dist-1/show-interfaces-trunk.txt"),
        &RunOptions::default(),
    );
    // A Corelens reader needs no engine.
    assert_eq!(reply.outcome.status, "ok");
    let reply = read(
        &ios,
        "show ip interface brief",
        &sim("campus/acc-1/show-ip-interface-brief.txt"),
        &RunOptions::default(),
    );
    assert_eq!(reply.outcome.status, "parse_error");
    assert!(reply.outcome.error.is_some());
    assert!(reply.rows.is_empty());
}
