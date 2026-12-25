use super::*;
use serde_json::json;

fn node(id: &str, label: &str, address: &str, more: Value) -> Value {
    let mut data = json!({
        "label": label, "hostname": label, "deviceType": "switch",
        "addresses": [{ "id": "a", "label": "", "address": address, "isPrimary": true }]
    });
    for (k, v) in more.as_object().unwrap() {
        data[k] = v.clone();
    }
    json!({ "id": id, "type": "device", "data": data })
}

fn drawn(nodes: Vec<Value>) -> Vec<Device> {
    project::devices(&json!({ "pages": [{ "id": "p", "name": "Page 1", "nodes": nodes }] }))
}

/// A database holding project `p1` with a collection run at each port, one
/// after another, each having met a device of a name at an address.
fn runs(met: &[(&str, &str, u16)]) -> Connection {
    let conn = crate::db::open(std::path::Path::new(":memory:")).unwrap();
    conn.execute(
        "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1','P',0,0)",
        [],
    )
    .unwrap();
    for (n, (address, name, port)) in met.iter().enumerate() {
        let run = format!("run-{n}");
        crate::collection_db::open_run(&conn, &run, "p1", address, false, None, "live").unwrap();
        crate::collection_db::write_device(
            &conn,
            &run,
            address,
            address,
            None,
            None,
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
        crate::collection_db::set_login_port(&conn, &run, address, *port, false).unwrap();
        conn.execute(
            "UPDATE collection_devices SET collected_at = ?2 WHERE run_id = ?1",
            params![run, n as i64 + 1],
        )
        .unwrap();
    }
    conn
}

#[test]
fn a_typed_port_leads_then_the_devices_own_then_its_runs_then_the_usual_one() {
    assert_eq!(choose(Some(1), Some(2), Some(3), 22), 1);
    assert_eq!(choose(None, Some(2), Some(3), 22), 2);
    assert_eq!(choose(None, None, Some(3), 22), 3);
    assert_eq!(choose(None, None, None, 22), 22);
    // Nought is no port: what an empty number field comes to.
    assert_eq!(choose(Some(0), None, None, 23), 23);
}

#[test]
fn a_devices_own_port_is_read_from_the_document_and_a_bad_one_is_none() {
    assert_eq!(own(&json!({ "sshPort": 2222 }), Over::Ssh), Some(2222));
    assert_eq!(
        own(&json!({ "telnetPort": 2323 }), Over::Telnet),
        Some(2323)
    );
    assert_eq!(own(&json!({ "sshPort": 2222 }), Over::Telnet), None);
    for bad in [json!(0), json!(70000), json!("2222"), json!(null)] {
        assert_eq!(own(&json!({ "sshPort": bad }), Over::Ssh), None);
    }
}

#[test]
fn a_device_with_no_port_of_its_own_is_dialled_where_its_run_reached_it() {
    let conn = runs(&[("192.0.2.1", "EDGE-A", 2222)]);
    let all = drawn(vec![
        node("n1", "EDGE-A", "192.0.2.1", json!({})),
        node("n2", "EDGE-C", "192.0.2.3", json!({})),
    ]);
    let port = |d: &Device, a: &str| of_device(&conn, "p1", &all, d, a, 22);
    assert_eq!(port(&all[0], "192.0.2.1"), 2222);
    assert_eq!(port(&all[1], "192.0.2.3"), 22);
    // Its own leads, whatever a run said.
    let kept = drawn(vec![node(
        "n1",
        "EDGE-A",
        "192.0.2.1",
        json!({ "sshPort": 2200 }),
    )]);
    assert_eq!(
        of_device(&conn, "p1", &kept, &kept[0], "192.0.2.1", 22),
        2200
    );
}

/// Two boxes behind one address: what a run met on one port is never taken
/// for the box that keeps none, whether the other is drawn beside it with
/// that port or only named by the run.
#[test]
fn a_run_that_met_another_box_at_the_address_says_nothing_of_this_one() {
    let conn = runs(&[("192.0.2.1", "EDGE-B", 2202)]);
    let both = drawn(vec![
        node("n1", "EDGE-A", "192.0.2.1", json!({})),
        node("n2", "EDGE-B", "192.0.2.1", json!({ "sshPort": 2202 })),
    ]);
    assert_eq!(of_device(&conn, "p1", &both, &both[0], "192.0.2.1", 22), 22);
    assert_eq!(
        of_device(&conn, "p1", &both, &both[1], "192.0.2.1", 22),
        2202
    );
    let alone = drawn(vec![node("n1", "EDGE-A", "192.0.2.1", json!({}))]);
    assert_eq!(
        of_device(&conn, "p1", &alone, &alone[0], "192.0.2.1", 22),
        22
    );
}

/// The newest run counts, and one on the usual port takes an older one's
/// word away.
#[test]
fn the_newest_run_that_logged_in_there_is_the_one_asked() {
    let conn = runs(&[
        ("192.0.2.1", "EDGE-A", 2222),
        ("192.0.2.1", "EDGE-A", 2200),
        ("192.0.2.2", "EDGE-B", 2222),
        ("192.0.2.2", "EDGE-B", 22),
    ]);
    let port = |a: &str, over| run_at(&conn, "p1", None, a, over);
    assert_eq!(port("192.0.2.1", Over::Ssh), Some(2200));
    assert_eq!(port("192.0.2.2", Over::Ssh), Some(22));
    assert_eq!(port("192.0.2.1", Over::Telnet), None);
}

/// A run of a version that kept only what the whole run was pointed at.
#[test]
fn a_run_from_before_ports_were_kept_speaks_by_what_it_was_pointed_at() {
    let conn = runs(&[("192.0.2.1", "EDGE-A", 2222)]);
    conn.execute(
        "UPDATE collection_devices SET login_port = NULL, login_telnet = NULL",
        [],
    )
    .unwrap();
    let port = |over| run_at(&conn, "p1", None, "192.0.2.1", over);
    assert_eq!(
        port(Over::Ssh),
        None,
        "a run that kept neither says nothing"
    );
    crate::collection_db::set_scope(&conn, "run-0", &json!({ "port": 2022 })).unwrap();
    assert_eq!(port(Over::Ssh), Some(2022));
    crate::collection_db::set_scope(
        &conn,
        "run-0",
        &json!({ "port": 2323, "transport": "telnet" }),
    )
    .unwrap();
    assert_eq!(port(Over::Ssh), None);
    assert_eq!(port(Over::Telnet), Some(2323));
}

/// A crawl keeps each device whole, its port with it.
#[test]
fn a_crawls_device_says_its_port_too() {
    let conn = runs(&[]);
    crate::db::open_crawl_run(&conn, "crawl-1", "p1", 5, "192.0.2.7").unwrap();
    crate::db::append_crawl_device(
        &conn,
        "crawl-1",
        &json!({ "address": "192.0.2.7", "hostname": "EDGE-D", "sshPort": 2022 }).to_string(),
    )
    .unwrap();
    assert_eq!(
        run_at(&conn, "p1", None, "192.0.2.7", Over::Ssh),
        Some(2022)
    );
}

#[test]
fn an_address_is_shown_with_its_port_wherever_that_is_not_22() {
    assert_eq!(place("192.0.2.1", 22), "192.0.2.1");
    assert_eq!(place("192.0.2.1", 2222), "192.0.2.1:2222");
    assert_eq!(place("2001:db8::1", 2222), "[2001:db8::1]:2222");
}

/// The application's own source files with their test modules taken out,
/// by their path under `src`.
fn own_sources() -> Vec<(String, String)> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut dirs = vec![root.clone()];
    let mut out = Vec::new();
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            let name = crate::source_scan::path(path.strip_prefix(&root).unwrap());
            // Fakes, and files that hold tests alone.
            if name.contains("tests")
                || name.contains("fake_device")
                || name.starts_with("mcp/changes/live/")
            {
                continue;
            }
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            if path.extension().is_some_and(|e| e == "rs") {
                let mut code = crate::source_scan::read(&path);
                while let Some(at) = code.find("#[cfg(test)]\nmod ") {
                    let end = match (code[at..].find(" {\n"), code[at..].find(";\n")) {
                        (Some(open), semi) if semi.is_none_or(|s| open < s) => {
                            code[at..].find("\n}\n").map_or(code.len(), |e| at + e + 3)
                        }
                        (_, semi) => at + semi.unwrap_or(0) + 2,
                    };
                    code.replace_range(at..end, "");
                }
                out.push((name, code));
            }
        }
    }
    out
}

/// Every place of the application's own code that opens a session, and the
/// rule it follows. A new one fails here until it is listed with where its
/// port is from: a command about a drawn device that falls back to the
/// usual port without asking reaches nothing, or another box.
#[test]
fn no_session_is_opened_on_a_port_nobody_chose() {
    // The file, how many times it makes session options or dials telnet,
    // and what each takes its port from.
    let known: &[(&str, usize, &str)] = &[
        (
            "device_port.rs",
            1,
            "the rule itself: the port it is handed",
        ),
        (
            "discovery.rs",
            4,
            "a crawl's and a backup's form, each backed-up device's own port being on its target; a trace's time limit over the rule's port; and a crawl the tests drive",
        ),
        (
            "live_compare.rs",
            1,
            "the port the page sends: the device's own, else the form's",
        ),
        (
            "terminal.rs",
            1,
            "a telnet session's time limits alone; its port is the rule's",
        ),
        ("diagnose/session.rs", 1, "handed the prepared login's"),
        ("diagnose/through.rs", 1, "the FortiGate's prepared login's"),
        ("diagnose/wlc.rs", 1, "the controller's prepared login's"),
        ("mcp/show.rs", 1, "handed the prepared login's"),
        (
            "mcp/changes/propose.rs",
            1,
            "the prepared login's, which a change holds to the one it was proposed on",
        ),
    ];
    let mut found: Vec<(String, usize)> = Vec::new();
    for (name, code) in own_sources() {
        let n = code
            .match_indices("SshOptions {")
            .filter(|(i, _)| !code[..*i].ends_with("-> "))
            .count()
            + code.matches("SshOptions::default()").count()
            - code.matches("..SshOptions::default()").count();
        if n > 0 {
            found.push((name, n));
        }
        // The usual port written where a session is opened is the silent
        // fall back this holds off.
        for silent in ["port.unwrap_or(22)", "port.unwrap_or(23)"] {
            assert!(
                !code.contains(silent),
                "{silent} in the application's source"
            );
        }
    }
    let mut listed: Vec<(String, usize)> =
        known.iter().map(|(f, n, _)| (f.to_string(), *n)).collect();
    found.sort();
    listed.sort();
    assert_eq!(found, listed);
}

/// Every command that asks one device something takes a port from the page
/// and gives it to the rule.
#[test]
fn every_command_about_one_device_goes_through_the_rule() {
    let discovery = include_str!("../discovery.rs");
    let terminal = include_str!("../terminal.rs");
    let neighbours = include_str!("../neighbours.rs");
    for (source, command, asks) in [
        (
            discovery,
            "pub async fn ping_from_device(",
            "device_ssh_options(",
        ),
        (
            discovery,
            "pub async fn traceroute_from_device(",
            "device_ssh_options(",
        ),
        (
            discovery,
            "pub async fn ecmp_leg_from_device(",
            "device_ssh_options(",
        ),
        (
            discovery,
            "pub async fn get_device_info(",
            "device_ssh_options(",
        ),
        (
            discovery,
            "pub async fn get_device_links(",
            "device_ssh_options(",
        ),
        (discovery, "fn device_ssh_options(", "for_page("),
        (terminal, "pub async fn ssh_open(", "device_port::for_page("),
        (
            terminal,
            "pub async fn telnet_open(",
            "device_port::for_page(",
        ),
        (terminal, "pub fn ssh_external(", "device_port::for_page("),
        (
            terminal,
            "pub async fn ssh_test_credential(",
            "device_port::for_page(",
        ),
        (
            neighbours,
            "pub async fn device_neighbours_live(",
            "device_port::for_page(",
        ),
    ] {
        let body = &source[source.find(command).expect(command)..];
        let body = &body[..body.find("\n}\n").expect("the command ends")];
        assert!(
            body.contains("port: Option<u16>") || body.contains("input.port"),
            "{command} takes a port"
        );
        assert!(body.contains(asks), "{command} asks the rule");
    }
}

/// The log of logins says the port a login went to where that is not 22:
/// of one device, and of several one line is kept for.
#[test]
fn the_log_of_logins_says_a_port_that_is_not_22() {
    assert_eq!(called_at("SW1", "192.0.2.1", 22), "SW1 (192.0.2.1)");
    assert_eq!(called_at("SW1", "192.0.2.1", 2222), "SW1 (192.0.2.1:2222)");
    assert_eq!(
        called_at("SW1", "2001:db8::1", 2222),
        "SW1 ([2001:db8::1]:2222)"
    );
    assert_eq!(dialled_on("192.0.2.1", [22]), "192.0.2.1");
    assert_eq!(dialled_on("3 devices", [22, 22, 22]), "3 devices");
    assert_eq!(
        dialled_on("192.0.2.1, 192.0.2.0/28", [2222]),
        "192.0.2.1, 192.0.2.0/28 (port 2222)"
    );
    assert_eq!(
        dialled_on("3 devices", [2222, 22, 2222]),
        "3 devices (ports 22, 2222)"
    );
}

/// The name an entry was given because discovery met it at the entry's
/// address is no word for the entry being that box: a login prepared for a
/// device carries those names, and the box behind the other port has one.
#[test]
fn a_name_discovery_found_at_the_address_does_not_lend_the_devices_port() {
    let conn = runs(&[("192.0.2.1", "EDGE-B", 2202)]);
    let mut alone = drawn(vec![node("n1", "EDGE-A", "192.0.2.1", json!({}))]);
    project::with_discovered_names(
        &mut alone,
        &[("192.0.2.1".to_string(), "EDGE-B".to_string()).into()],
    );
    assert_eq!(
        of_device(&conn, "p1", &alone, &alone[0], "192.0.2.1", 22),
        22
    );
    // Drawn with a name alone and no host name, as by hand: the same.
    let mut by_hand = drawn(vec![node(
        "n1",
        "EDGE-A",
        "192.0.2.1",
        json!({ "hostname": "" }),
    )]);
    project::with_discovered_names(
        &mut by_hand,
        &[("192.0.2.1".to_string(), "EDGE-B".to_string()).into()],
    );
    assert_eq!(
        of_device(&conn, "p1", &by_hand, &by_hand[0], "192.0.2.1", 22),
        22
    );
}

/// A run that met the box behind the other port last does not take away
/// what an earlier one said of this one.
#[test]
fn each_box_at_an_address_is_dialled_where_a_run_last_met_that_box() {
    for (met, of_a, of_b) in [
        (
            [("192.0.2.1", "EDGE-A", 2201), ("192.0.2.1", "EDGE-B", 2202)],
            2201,
            2202,
        ),
        (
            [("192.0.2.1", "EDGE-A", 2201), ("192.0.2.1", "EDGE-B", 22)],
            2201,
            22,
        ),
    ] {
        let conn = runs(&met);
        let both = drawn(vec![
            node("n1", "EDGE-A", "192.0.2.1", json!({})),
            node("n2", "EDGE-B", "192.0.2.1", json!({})),
        ]);
        let port = |d: &Device| of_device(&conn, "p1", &both, d, "192.0.2.1", 22);
        assert_eq!((port(&both[0]), port(&both[1])), (of_a, of_b));
    }
}

/// An entry that lists both switches of a pair: asked for at the address
/// another switch was met at, the session is that switch's, and so is the
/// port it was met on.
#[test]
fn another_address_of_an_entry_is_dialled_where_the_box_there_was_met() {
    let conn = runs(&[("192.0.2.2", "CORE-B", 2222)]);
    let pair = drawn(vec![node(
        "n1",
        "CORE-A",
        "192.0.2.1",
        json!({ "addresses": [
            { "id": "a", "label": "", "address": "192.0.2.1", "isPrimary": true },
            { "id": "b", "label": "", "address": "192.0.2.2", "isPrimary": false }
        ] }),
    )]);
    assert_eq!(
        of_device(&conn, "p1", &pair, &pair[0], "192.0.2.2", 22),
        2222
    );
}

/// A run of this version that reached a device through its neighbour knows
/// no port of its own for it: what the whole run was pointed at is not one,
/// and what an earlier run logged in to directly still stands.
#[test]
fn a_device_reached_through_a_neighbour_is_not_given_the_runs_port() {
    let hopped = |conn: &Connection, run: &str, port: u16, at: i64| {
        crate::collection_db::open_run(conn, run, "p1", "192.0.2.9", false, None, "live").unwrap();
        crate::collection_db::set_scope(conn, run, &json!({ "port": port, "hopThrough": true }))
            .unwrap();
        let mut met = corelens_collect::run::DeviceRun {
            host: "192.0.2.3".into(),
            prompt: "INNER#".into(),
            ..Default::default()
        };
        met.logged_in = true;
        crate::collection::persist_for_test(conn, run, &met);
        conn.execute(
            "UPDATE collection_devices SET collected_at = ?2 WHERE run_id = ?1",
            params![run, at],
        )
        .unwrap();
    };
    let inner = drawn(vec![node("n1", "INNER", "192.0.2.3", json!({}))]);
    let conn = runs(&[]);
    hopped(&conn, "hop-1", 2222, 5);
    assert_eq!(
        of_device(&conn, "p1", &inner, &inner[0], "192.0.2.3", 22),
        22
    );
    let conn = runs(&[("192.0.2.3", "INNER", 2202)]);
    hopped(&conn, "hop-1", 22, 5);
    assert_eq!(
        of_device(&conn, "p1", &inner, &inner[0], "192.0.2.3", 22),
        2202
    );
}

/// What the inspector is told an empty field stands for is asked while the
/// device keeps a port as well, or 22 typed over that port is dropped as
/// the usual one and the run's port is dialled again.
#[test]
fn a_device_that_keeps_a_port_is_still_told_its_runs() {
    let conn = runs(&[("192.0.2.1", "EDGE-A", 2202)]);
    let document = |port: Value| json!({ "pages": [{ "id": "p", "name": "Page 1", "nodes": [node("n1", "EDGE-A", "192.0.2.1", port)] }] });
    for port in [
        json!({ "sshPort": 2202 }),
        json!({ "sshPort": 2222 }),
        json!({}),
    ] {
        save(&conn, document(port.clone()));
        assert_eq!(
            run_at(&conn, "p1", Some("n1"), "192.0.2.1", Over::Ssh),
            Some(2202),
            "{port}"
        );
        assert_eq!(
            run_at(&conn, "p1", None, "192.0.2.1", Over::Ssh),
            Some(2202),
            "{port}"
        );
    }
}

/// Keeps `document` as project `p1`'s, as the window saves it.
fn save(conn: &Connection, document: Value) {
    let mut package = crate::db::load_project(conn, "p1").unwrap().unwrap();
    package.document = document;
    crate::db::upsert_project(conn, &package).unwrap();
}
