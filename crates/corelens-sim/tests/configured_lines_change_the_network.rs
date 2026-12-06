//! Configuration lines typed on a simulated device change what the network
//! says: an effect's lines, typed in one session, change every session's
//! replies at once; a copy to flash and `configure replace` from it put the
//! recorded replies back; a session that never types them sees the network
//! as recorded. Driven through the app's own SSH client, on loopback only.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::{Credentials, Device, Secret, SshOptions};
use corelens_sim::{Effects, Network, Simulator};

const ACC_1: &str = "127.31.1.21";
const DIST_1: &str = "127.31.1.11";
const EFFECT: &str = "acc-1-user-port-shut";

fn campus() -> Network {
    Network::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks/campus")).unwrap()
}

fn login() -> Credentials {
    Credentials {
        username: "sim".into(),
        password: Secret::new("not-a-real-password"),
        enable_password: Some(Secret::new("not-a-real-enable")),
    }
}

async fn connect(sim: &Simulator, host: &str) -> Device {
    assert!(
        host.parse::<std::net::Ipv4Addr>().unwrap().is_loopback(),
        "only loopback is dialled: {host}"
    );
    let options = SshOptions {
        port: sim.port(),
        connect_timeout: Duration::from_secs(5),
        auth_timeout: Duration::from_secs(10),
        command_timeout: Duration::from_secs(10),
        ..SshOptions::default()
    };
    Device::connect(
        host,
        &login(),
        options,
        Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
        None,
    )
    .await
    .unwrap()
}

/// The replies the effect changes, as a session reads them.
const READS: [&str; 4] = [
    "show interfaces status",
    "show ip interface brief",
    "show interfaces",
    "show running-config",
];

async fn read_all(dev: &mut Device) -> Vec<String> {
    let mut out = Vec::new();
    for c in READS {
        out.push(dev.run(c).await.unwrap());
    }
    out
}

fn port_line<'a>(reply: &'a str, port: &str) -> &'a str {
    reply
        .lines()
        .find(|l| l.starts_with(port))
        .unwrap_or_else(|| panic!("no `{port}` in {reply}"))
}

fn every_listener_is_on_loopback(sim: &Simulator) {
    assert!(
        sim.listening().iter().all(|(_, a)| a.ip().is_loopback()),
        "{:?}",
        sim.listening()
    );
}

#[tokio::test]
async fn typing_the_trigger_in_one_session_changes_another_session_s_replies_at_once() {
    let net = campus();
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    every_listener_is_on_loopback(&sim);
    let mut pusher = connect(&sim, ACC_1).await;
    let mut reader = connect(&sim, ACC_1).await;
    let mut neighbour = connect(&sim, DIST_1).await;
    let before = read_all(&mut reader).await;
    let neighbour_before = neighbour.run("show interfaces status").await.unwrap();
    assert!(
        port_line(&before[0], "Gi1/0/3 ").contains("connected"),
        "{}",
        before[0]
    );

    pusher.run("configure terminal").await.unwrap();
    pusher.run("interface GigabitEthernet1/0/3").await.unwrap();
    assert!(
        sim.effects_in_force().is_empty(),
        "the first line alone sets nothing off"
    );
    pusher.run("shutdown").await.unwrap();
    // The pushing session is still in configuration mode: the effect is in
    // force from its last line, not from the session's end.
    assert_eq!(sim.effects_in_force(), vec![EFFECT]);

    let after = read_all(&mut reader).await;
    assert!(
        port_line(&after[0], "Gi1/0/3 ").contains("disabled"),
        "{}",
        after[0]
    );
    assert!(
        port_line(&after[0], "Gi1/0/4 ").contains("connected"),
        "only the one port moves: {}",
        after[0]
    );
    assert!(
        port_line(&after[1], "GigabitEthernet1/0/3 ").contains("administratively down down"),
        "{}",
        after[1]
    );
    assert!(
        after[2].contains(
            "GigabitEthernet1/0/3 is administratively down, line protocol is down (disabled)"
        ),
        "{}",
        after[2]
    );
    let section = reader
        .run("show running-config | section GigabitEthernet1/0/3$")
        .await
        .unwrap();
    assert!(
        section.lines().any(|l| l.trim() == "shutdown"),
        "the running configuration carries the line: {section}"
    );
    assert!(
        after[3].contains(" switchport voice vlan 20\n shutdown\n")
            || after[3].contains(" switchport voice vlan 20\r\n shutdown\r\n"),
        "{}",
        after[3]
    );
    assert_eq!(
        reader.run("show run").await.unwrap(),
        after[3],
        "an alias reads the same overlay"
    );
    let startup = reader.run("show startup-config").await.unwrap();
    assert!(
        !startup.contains(" switchport voice vlan 20\n shutdown")
            && !startup.contains(" switchport voice vlan 20\r\n shutdown"),
        "not saved"
    );
    assert_eq!(
        neighbour.run("show interfaces status").await.unwrap(),
        neighbour_before,
        "a device the effect does not name is unchanged"
    );

    // Its own undo lines take it back.
    pusher.run("interface GigabitEthernet1/0/3").await.unwrap();
    pusher.run("no shutdown").await.unwrap();
    pusher.run("end").await.unwrap();
    assert!(sim.effects_in_force().is_empty());
    assert_eq!(read_all(&mut reader).await, before);
    pusher.close().await;
    reader.close().await;
    neighbour.close().await;
}

#[tokio::test]
async fn configure_replace_from_the_flash_copy_restores_the_base_replies() {
    let net = campus();
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let mut dev = connect(&sim, ACC_1).await;
    let before = read_all(&mut dev).await;

    let timer = dev.run("show archive config rollback timer").await.unwrap();
    assert!(timer.contains("Archive feature not enabled"), "{timer:?}");
    let missing = dev
        .run("configure replace flash:corelens-never-copied.cfg force")
        .await
        .unwrap();
    assert!(
        missing.contains("%Error opening flash:corelens-never-copied.cfg"),
        "{missing:?}"
    );

    let copied = dev
        .run_answering(
            "copy running-config flash:corelens-test.cfg",
            &[("destination filename", b"\n")],
        )
        .await
        .unwrap();
    assert!(
        copied.contains("Destination filename [corelens-test.cfg]?")
            && copied.contains("bytes copied"),
        "{copied:?}"
    );

    dev.run("configure terminal").await.unwrap();
    dev.run("interface GigabitEthernet1/0/3").await.unwrap();
    dev.run(" shutdown").await.unwrap();
    dev.run("end").await.unwrap();
    assert_eq!(sim.effects_in_force(), vec![EFFECT]);
    assert_ne!(read_all(&mut dev).await, before);

    // What restoring the copy would change, read before it is restored:
    // the port's shutdown, under its own interface, and nothing else.
    let preview = dev
        .run("show archive config differences flash:corelens-test.cfg system:running-config")
        .await
        .unwrap();
    let marked: Vec<&str> = preview
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with('+') || l.starts_with('-'))
        .collect();
    assert_eq!(marked, ["+shutdown"], "{preview:?}");
    assert!(
        preview.contains("Contextual Config Diffs:")
            && preview.contains("interface GigabitEthernet1/0/3"),
        "{preview:?}"
    );
    let none = dev
        .run(
            "show archive config differences flash:corelens-never-copied.cfg system:running-config",
        )
        .await
        .unwrap();
    assert!(
        none.contains("%Error opening flash:corelens-never-copied.cfg"),
        "{none:?}"
    );
    assert_eq!(
        sim.effects_in_force(),
        vec![EFFECT],
        "a preview changes nothing"
    );

    let replaced = dev
        .run_answering(
            "configure replace flash:corelens-test.cfg force",
            &[("[no]", b"yes\n")],
        )
        .await
        .unwrap();
    assert!(replaced.contains("Rollback Done"), "{replaced:?}");
    assert!(sim.effects_in_force().is_empty());
    let mut other = connect(&sim, ACC_1).await;
    assert_eq!(
        read_all(&mut other).await,
        before,
        "another session reads the recorded replies again"
    );
    assert_eq!(read_all(&mut dev).await, before);

    // Without `force` the device asks first, and a copy taken while the
    // effect was in force brings it back.
    dev.run("configure terminal").await.unwrap();
    dev.run("interface GigabitEthernet1/0/3").await.unwrap();
    dev.run("shutdown").await.unwrap();
    dev.run("end").await.unwrap();
    dev.run_answering(
        "copy running-config flash:corelens-shut.cfg",
        &[("destination filename", b"\n")],
    )
    .await
    .unwrap();
    dev.run_answering(
        "configure replace flash:corelens-test.cfg",
        &[("[no]", b"yes\n")],
    )
    .await
    .unwrap();
    assert!(sim.effects_in_force().is_empty());
    let back = dev
        .run_answering(
            "configure replace flash:corelens-shut.cfg",
            &[("[no]", b"yes\n")],
        )
        .await
        .unwrap();
    assert!(back.contains("Rollback Done"), "{back:?}");
    assert_eq!(sim.effects_in_force(), vec![EFFECT]);

    let asked = sim.asked();
    assert!(asked
        .iter()
        .any(|a| a.command == "copy running-config flash:corelens-test.cfg" && a.answered));
    assert!(asked
        .iter()
        .any(|a| a.command == "configure replace flash:corelens-test.cfg force" && a.answered));
    dev.close().await;
    other.close().await;
}

#[tokio::test]
async fn a_session_that_never_types_the_trigger_sees_only_the_base_replies() {
    let net = campus();
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let mut dev = connect(&sim, ACC_1).await;
    let before = read_all(&mut dev).await;
    dev.run("configure terminal").await.unwrap();
    // The port's interface line, then another port's shutdown: not the
    // trigger. Nor is a shutdown typed after leaving configuration mode.
    dev.run("interface GigabitEthernet1/0/3").await.unwrap();
    dev.run("description spare").await.unwrap();
    dev.run("interface GigabitEthernet1/0/4").await.unwrap();
    dev.run("shutdown").await.unwrap();
    dev.run("interface GigabitEthernet1/0/3").await.unwrap();
    dev.run("end").await.unwrap();
    dev.run("configure terminal").await.unwrap();
    dev.run("shutdown").await.unwrap();
    dev.run("end").await.unwrap();
    assert!(sim.effects_in_force().is_empty());
    assert_eq!(read_all(&mut dev).await, before);
    let mut other = connect(&sim, ACC_1).await;
    assert_eq!(read_all(&mut other).await, before);
    dev.close().await;
    other.close().await;
}

#[test]
fn every_effect_names_replies_that_exist_over_the_network_and_every_scenario() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks");
    let mut found = 0;
    for entry in std::fs::read_dir(&root).unwrap() {
        let path = entry.unwrap().path();
        if !path.join("network.yaml").is_file() {
            continue;
        }
        let net = Network::load(&path).unwrap();
        let effects = net.effects().unwrap_or_else(|e| panic!("{e}"));
        found += effects.len();
        // Under a scenario an effect is left out only where it edits a
        // reply the scenario changed.
        for s in net.scenarios().unwrap() {
            let under = net.with(&s).unwrap();
            let fx = Effects::under(&net, &under, &effects)
                .unwrap_or_else(|e| panic!("{}/{}: {e}", net.spec.name, s.name));
            for (name, why) in fx.left_out() {
                let e = effects.iter().find(|e| &e.name == name).unwrap();
                let changed = touched(e).iter().any(|(d, c)| {
                    let key = corelens_sim::network::slug(c);
                    net.device(d).unwrap().replies.get(&key)
                        != under.device(d).unwrap().replies.get(&key)
                });
                assert!(
                    changed,
                    "{}/{}: {name} left out though the scenario changes none of its replies: {why}",
                    net.spec.name, s.name
                );
            }
        }
    }
    assert!(found >= 1, "the campus has its effect");
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn an_effect_that_names_a_reply_or_text_the_device_lacks_is_refused_on_load() {
    let root = std::env::temp_dir().join(format!("corelens-sim-effects-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    write(&root.join("network.yaml"), "name: tiny\nsource: authored\nlogin: {username: sim, password: not-a-real-password}\ndevices:\n  - {name: SW-1, address: 127.31.0.1, platform: cisco_ios}\n");
    write(&root.join("sw-1/show-version.txt"), "Fake OS 1.0\n");
    write(
        &root.join("sw-1/show-interfaces-status.txt"),
        "Gi1/0/1  connected\n",
    );
    let effect = |overrides: &str| {
        format!("name: e\nwhen: {{device: SW-1, lines: [interface Gi1/0/1, shutdown]}}\nmoves: [{{device: SW-1, table: interface, keys: [Gi1/0/1], kind: predicted}}]\noverrides:\n{overrides}\nundone_by: configure_replace\n")
    };

    write(&root.join("effects/e.yaml"), &effect("  - {device: SW-1, command: show interfaces status, replace: [{from: connected, to: disabled}]}"));
    assert_eq!(Network::load(&root).unwrap().effects().unwrap().len(), 1);

    write(
        &root.join("effects/e.yaml"),
        &effect(
            "  - {device: SW-1, command: show ip interface brief, replace: [{from: up, to: down}]}",
        ),
    );
    let err = Network::load(&root)
        .unwrap()
        .effects()
        .unwrap_err()
        .to_string();
    assert!(err.contains("show ip interface brief"), "{err}");

    write(&root.join("effects/e.yaml"), &effect("  - {device: SW-1, command: show interfaces status, replace: [{from: notconnect, to: disabled}]}"));
    let err = Network::load(&root)
        .unwrap()
        .effects()
        .unwrap_err()
        .to_string();
    assert!(err.contains("notconnect"), "{err}");

    write(
        &root.join("effects/e.yaml"),
        &effect("  - {device: SW-9, command: show version, text: x}"),
    );
    let err = Network::load(&root)
        .unwrap()
        .effects()
        .unwrap_err()
        .to_string();
    assert!(err.contains("SW-9"), "{err}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn an_effect_whose_replaces_undo_each_other_is_refused_on_load() {
    let root =
        std::env::temp_dir().join(format!("corelens-sim-effects-order-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    write(&root.join("network.yaml"), "name: tiny\nsource: authored\nlogin: {username: sim, password: not-a-real-password}\ndevices:\n  - {name: SW-1, address: 127.31.0.1, platform: cisco_ios}\n");
    write(&root.join("sw-1/show-version.txt"), "Fake OS 1.0\n");
    write(
        &root.join("sw-1/show-interfaces-status.txt"),
        "Gi1/0/1  USER  connected\nGi1/0/2  USER  connected\n",
    );
    let effect = |name: &str, port: &str, overrides: &str| {
        format!("name: {name}\nwhen: {{device: SW-1, lines: [interface {port}, shutdown]}}\nmoves: [{{device: SW-1, table: interface, keys: [{port}], kind: predicted}}]\noverrides:\n{overrides}\nundone_by: configure_replace\n")
    };

    // The first replace has already taken the second's text away by the
    // time the second runs.
    write(&root.join("effects/a.yaml"), &effect("a", "Gi1/0/1", "  - {device: SW-1, command: show interfaces status, replace: [{from: connected, to: disabled}, {from: 'Gi1/0/1  USER  connected', to: 'Gi1/0/1  USER  err-disabled'}]}"));
    let err = Network::load(&root)
        .unwrap()
        .effects()
        .unwrap_err()
        .to_string();
    assert!(err.contains("Gi1/0/1  USER  connected"), "{err}");

    // Two overrides of one reply in one effect run one after the other too.
    write(&root.join("effects/a.yaml"), &effect("a", "Gi1/0/1", "  - {device: SW-1, command: show interfaces status, replace: [{from: 'USER  connected', to: 'USER  disabled'}]}\n  - {device: SW-1, command: show interfaces status, replace: [{from: 'Gi1/0/2  USER  connected', to: 'Gi1/0/2  USER  disabled'}]}"));
    let err = Network::load(&root)
        .unwrap()
        .effects()
        .unwrap_err()
        .to_string();
    assert!(err.contains("Gi1/0/2  USER  connected"), "{err}");

    // Each alone is sound, but either in force first takes away the text
    // the other replaces.
    write(&root.join("effects/a.yaml"), &effect("a", "Gi1/0/1", "  - {device: SW-1, command: show interfaces status, replace: [{from: 'Gi1/0/1  USER  connected', to: 'Gi1/0/1  USER  disabled'}]}"));
    write(&root.join("effects/b.yaml"), &effect("b", "Gi1/0/2", "  - {device: SW-1, command: show interfaces status, replace: [{from: 'USER  connected', to: 'USER  disabled'}]}"));
    let err = Network::load(&root)
        .unwrap()
        .effects()
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("effect a") && err.contains("effect b"),
        "{err}"
    );

    // Two effects on one reply that leave each other's text alone load.
    write(&root.join("effects/b.yaml"), &effect("b", "Gi1/0/2", "  - {device: SW-1, command: show interfaces status, replace: [{from: 'Gi1/0/2  USER  connected', to: 'Gi1/0/2  USER  disabled'}]}"));
    assert_eq!(Network::load(&root).unwrap().effects().unwrap().len(), 2);
    let _ = std::fs::remove_dir_all(root);
}

// The routing and VLAN effects. Each is written from what OSPF and spanning
// tree do with the campus as it is drawn in network.yaml, and the replies
// of every router must agree with each other while it is in force.

const UPLINK: &str = "dist-1-uplink-shut";
const REGRESSION: &str = "dist-1-uplink-shut-core-1-svi-down";
const VLAN: &str = "dist-1-po13-vlan-30-removed";
const UPLINK_LINES: [&str; 2] = ["interface TwentyFiveGigE1/1/1", "shutdown"];

async fn type_config(dev: &mut Device, lines: &[&str]) {
    dev.run("configure terminal").await.unwrap();
    for l in lines {
        dev.run(l).await.unwrap();
    }
    dev.run("end").await.unwrap();
}

/// The devices running OSPF in area 0, from what the network says.
fn area_0_routers(net: &Network) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for d in &net.devices {
        let Some(brief) = d.replies.get("show-ip-ospf-interface-brief") else {
            continue;
        };
        if brief
            .lines()
            .skip(1)
            .any(|l| l.split_whitespace().nth(2) == Some("0"))
        {
            out.push((d.spec.name.clone(), d.spec.address.clone()));
        }
    }
    out
}

/// What one router says about its own routing, read in one session.
struct Routing {
    route: String,
    cef: String,
    summary: String,
    neighbors: String,
    brief: String,
    cdp: String,
    lldp: String,
}

async fn routing(dev: &mut Device) -> Routing {
    Routing {
        route: dev.run("show ip route").await.unwrap(),
        cef: dev.run("show ip cef").await.unwrap(),
        summary: dev.run("show ip route summary").await.unwrap(),
        neighbors: dev.run("show ip ospf neighbor").await.unwrap(),
        brief: dev.run("show ip interface brief").await.unwrap(),
        cdp: dev.run("show cdp neighbors detail").await.unwrap(),
        lldp: dev.run("show lldp neighbors detail").await.unwrap(),
    }
}

fn ipv4(s: &str) -> bool {
    s.parse::<std::net::Ipv4Addr>().is_ok()
}

/// Every OSPF path (`[110/…] via <hop>, <age>, <interface>`) in a routing
/// table, as (prefix, metric, hop, interface).
fn ospf_paths(route: &str) -> Vec<(String, String, String, String)> {
    let mut out = Vec::new();
    let mut prefix = String::new();
    for line in route.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        if let Some(p) = words
            .iter()
            .find(|w| w.contains('/') && w.split('/').next().is_some_and(ipv4))
        {
            prefix = p.to_string();
        }
        let Some(at) = words.iter().position(|w| w.starts_with("[110/")) else {
            continue;
        };
        assert_eq!(words.get(at + 1), Some(&"via"), "{line}");
        let hop = words[at + 2].trim_end_matches(',');
        out.push((
            prefix.clone(),
            words[at].to_string(),
            hop.to_string(),
            words[at + 4].to_string(),
        ));
    }
    out
}

/// The paths of one prefix.
fn paths_of(route: &str, prefix: &str) -> Vec<(String, String, String)> {
    ospf_paths(route)
        .into_iter()
        .filter(|p| p.0 == prefix)
        .map(|(_, m, h, i)| (m, h, i))
        .collect()
}

/// `show ip route summary`'s total of subnets.
fn total_subnets(summary: &str) -> usize {
    let total = summary
        .lines()
        .find(|l| l.starts_with("Total"))
        .unwrap_or_else(|| panic!("{summary}"));
    total.split_whitespace().nth(2).unwrap().parse().unwrap()
}

/// The entries of a routing table: a prefix with its code, connected and
/// local ones included, the default and anything outside 10/8 too.
fn table_entries(route: &str) -> usize {
    route
        .lines()
        .filter(|l| {
            l.split_whitespace()
                .nth(1)
                .is_some_and(|w| w.contains('/') && w.split('/').next().is_some_and(ipv4))
                && !l.starts_with(' ')
        })
        .count()
}

/// The routers agree with each other and with themselves: every OSPF path
/// leaves by an interface that is up, towards a neighbour that is FULL on
/// that interface, and the summary counts the routes the table lists.
fn agrees(name: &str, r: &Routing) {
    let full: Vec<(String, String)> = r
        .neighbors
        .lines()
        .filter(|l| l.contains("FULL"))
        .map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            (w[w.len() - 2].to_string(), w[w.len() - 1].to_string())
        })
        .collect();
    let paths = ospf_paths(&r.route);
    assert!(!paths.is_empty(), "{name}: {}", r.route);
    for (prefix, _, hop, intf) in paths {
        assert!(
            full.contains(&(hop.clone(), intf.clone())),
            "{name}: {prefix} via {hop} on {intf}, which is not a FULL neighbour: {full:?}"
        );
        let state = r
            .brief
            .lines()
            .find(|l| l.split_whitespace().next() == Some(intf.as_str()))
            .unwrap_or_else(|| panic!("{name}: no {intf} in {}", r.brief));
        assert!(
            state.trim_end().ends_with("up                    up"),
            "{name}: {prefix} leaves by {intf}, which is {state}"
        );
    }
    // A summary's subnets: every entry but the default (a network) and
    // the classful header lines.
    let entries = table_entries(&r.route);
    let networks = r
        .route
        .lines()
        .filter(|l| l.contains(" 0.0.0.0/0 "))
        .count();
    assert_eq!(
        total_subnets(&r.summary),
        entries - networks,
        "{name}: the summary counts what the table lists\n{}\n{}",
        r.route,
        r.summary
    );
}

#[tokio::test]
async fn the_shut_uplink_is_withdrawn_from_every_area_0_router_and_the_routers_agree() {
    let net = campus();
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    every_listener_is_on_loopback(&sim);
    let routers = area_0_routers(&net);
    let names: Vec<&str> = routers.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["CORE-1", "CORE-2", "DIST-1", "DIST-2"]);
    let mut sessions = Vec::new();
    for (name, address) in &routers {
        sessions.push((name.clone(), connect(&sim, address).await));
    }
    let mut before = Vec::new();
    for (name, dev) in &mut sessions {
        let r = routing(dev).await;
        assert!(
            r.route.contains("10.0.1.2/31") && r.cef.contains("10.0.1.2/31"),
            "{name} holds the link's /31 before the change"
        );
        agrees(name, &r);
        before.push(r);
    }

    let mut pusher = connect(&sim, DIST_1).await;
    type_config(&mut pusher, &UPLINK_LINES).await;
    assert_eq!(
        sim.effects_in_force(),
        vec![UPLINK],
        "the shutdown alone sets off no regression"
    );

    let mut after = Vec::new();
    for (name, dev) in &mut sessions {
        let r = routing(dev).await;
        for line in r.route.lines().chain(r.cef.lines()) {
            assert!(
                !line.contains("10.0.1.2/31") && !line.contains("10.0.1.3/32"),
                "{name} still holds the link: {line}"
            );
        }
        for (prefix, _, hop, _) in ospf_paths(&r.route) {
            assert!(
                hop != "10.0.1.2" && hop != "10.0.1.3",
                "{name}: {prefix} still via the shut link's far end"
            );
        }
        agrees(name, &r);
        after.push(r);
    }
    let [core_1, core_2, dist_1, dist_2] = &after[..] else {
        unreachable!()
    };
    let via = |m: &str, h: &str, i: &str| (m.to_string(), h.to_string(), i.to_string());
    // DIST-1: what it shared between its uplinks narrows to Twe1/1/2; what
    // went to CORE-1 alone goes round by CORE-2, one cost further.
    for prefix in ["0.0.0.0/0", "10.0.0.12/32", "10.0.1.0/31", "10.100.0.0/24"] {
        let before_paths = paths_of(&before[2].route, prefix);
        assert_eq!(
            before_paths.len(),
            2,
            "DIST-1 {prefix} was equal-cost: {before_paths:?}"
        );
        assert_eq!(
            paths_of(&dist_1.route, prefix),
            vec![(
                before_paths[1].0.clone(),
                "10.0.1.6".into(),
                "TwentyFiveGigE1/1/2".into()
            )],
            "DIST-1 {prefix}"
        );
    }
    assert_eq!(
        paths_of(&dist_1.route, "10.0.0.1/32"),
        vec![via("[110/6]", "10.0.1.6", "TwentyFiveGigE1/1/2")]
    );
    assert_eq!(
        paths_of(&dist_1.route, "10.0.1.4/31"),
        vec![via("[110/9]", "10.0.1.6", "TwentyFiveGigE1/1/2")]
    );
    assert!(dist_1
        .route
        .contains("Gateway of last resort is 10.0.1.6 to network 0.0.0.0"));
    // CORE-1 reaches DIST-1 through CORE-2, and the user networks through
    // DIST-2 alone.
    assert_eq!(
        paths_of(&core_1.route, "10.0.0.11/32"),
        vec![via("[110/6]", "10.0.1.1", "HundredGigE1/0/25")]
    );
    for prefix in [
        "10.10.0.0/24",
        "10.20.0.0/24",
        "10.30.0.0/24",
        "10.255.1.0/24",
    ] {
        assert_eq!(
            paths_of(&core_1.route, prefix),
            vec![via("[110/104]", "10.0.1.5", "TwentyFiveGigE1/0/2")],
            "CORE-1 {prefix}"
        );
    }
    // DIST-2's two paths to DIST-1's loopback narrow to the one through
    // CORE-2; CORE-2 loses only the /31.
    assert_eq!(
        paths_of(&dist_2.route, "10.0.0.11/32"),
        vec![via("[110/9]", "10.0.1.8", "TwentyFiveGigE1/1/2")]
    );
    assert_eq!(
        ospf_paths(&core_2.route).len(),
        ospf_paths(&before[1].route).len() - 1
    );
    // Nothing else moves on CORE-2 or DIST-2.
    for (i, name) in [(1, "CORE-2"), (3, "DIST-2")] {
        assert_eq!(after[i].neighbors, before[i].neighbors, "{name}");
        assert_eq!(after[i].cdp, before[i].cdp, "{name}");
        assert_eq!(after[i].brief, before[i].brief, "{name}");
    }
    // Both ends lose the adjacency and the neighbour across the link.
    assert!(
        !dist_1.neighbors.contains("10.0.0.1 ") && dist_1.neighbors.contains("10.0.0.2 "),
        "{}",
        dist_1.neighbors
    );
    assert!(
        !core_1.neighbors.contains("10.0.0.11 ") && core_1.neighbors.contains("10.0.0.12 "),
        "{}",
        core_1.neighbors
    );
    assert!(!dist_1.cdp.contains("Device ID: CORE-1") && dist_1.cdp.contains("Device ID: CORE-2"));
    assert!(!core_1.cdp.contains("Device ID: DIST-1") && core_1.cdp.contains("Device ID: DIST-2"));
    assert!(
        !dist_1.lldp.contains("System Name: CORE-1")
            && !core_1.lldp.contains("System Name: DIST-1")
    );
    assert!(
        dist_1
            .brief
            .lines()
            .any(|l| l.starts_with("TwentyFiveGigE1/1/1 ")
                && l.contains("administratively down down")),
        "{}",
        dist_1.brief
    );
    assert!(
        core_1
            .brief
            .lines()
            .any(|l| l.starts_with("TwentyFiveGigE1/0/1 ")
                && l.trim_end().ends_with("down                  down")),
        "{}",
        core_1.brief
    );

    // Its own undo puts every router's replies back as recorded.
    type_config(
        &mut pusher,
        &["interface TwentyFiveGigE1/1/1", "no shutdown"],
    )
    .await;
    assert!(sim.effects_in_force().is_empty());
    for ((name, dev), was) in sessions.iter_mut().zip(&before) {
        let r = routing(dev).await;
        assert_eq!(
            (
                r.route,
                r.cef,
                r.summary,
                r.neighbors,
                r.brief,
                r.cdp,
                r.lldp
            ),
            (
                was.route.clone(),
                was.cef.clone(),
                was.summary.clone(),
                was.neighbors.clone(),
                was.brief.clone(),
                was.cdp.clone(),
                was.lldp.clone()
            ),
            "{name}"
        );
    }
    pusher.close().await;
    for (_, dev) in sessions {
        dev.close().await;
    }
}

#[tokio::test]
async fn the_regression_case_downs_an_svi_on_core_1_the_change_does_not_reach() {
    let net = campus();
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    every_listener_is_on_loopback(&sim);
    let mut core_1 = connect(&sim, "127.31.1.1").await;
    let mut core_2 = connect(&sim, "127.31.1.2").await;
    let mut dist_2 = connect(&sim, "127.31.1.12").await;
    let mut dist_1 = connect(&sim, DIST_1).await;
    let reads = [
        "show ip interface brief",
        "show standby brief",
        "show ip route",
        "show ip cef",
        "show ip route summary",
        "show running-config",
        "show ip ospf neighbor",
    ];
    async fn read(dev: &mut Device, reads: &[&str]) -> Vec<String> {
        let mut out = Vec::new();
        for c in reads {
            out.push(dev.run(c).await.unwrap());
        }
        out
    }
    let before = [
        read(&mut core_1, &reads).await,
        read(&mut core_2, &reads).await,
        read(&mut dist_2, &reads).await,
        read(&mut dist_1, &reads).await,
    ];

    dist_1
        .run_answering(
            "copy running-config flash:corelens-before.cfg",
            &[("destination filename", b"\n")],
        )
        .await
        .unwrap();
    type_config(&mut dist_1, &UPLINK_LINES).await;
    assert_eq!(sim.effects_in_force(), vec![UPLINK]);
    let uplink_only = read(&mut dist_1, &reads).await;
    // The same change with the port's description restated after its
    // shutdown.
    type_config(
        &mut dist_1,
        &[
            "interface TwentyFiveGigE1/1/1",
            "shutdown",
            "description TO-CORE-1-Twe1/0/1",
        ],
    )
    .await;
    assert_eq!(
        sim.effects_in_force(),
        vec![UPLINK, REGRESSION],
        "laid over the uplink change, which its lines set off first"
    );
    let after = [
        read(&mut core_1, &reads).await,
        read(&mut core_2, &reads).await,
        read(&mut dist_2, &reads).await,
        read(&mut dist_1, &reads).await,
    ];

    // CORE-1's Vlan100 is down, though nothing typed reached CORE-1.
    assert!(
        after[0][0]
            .lines()
            .any(|l| l.starts_with("Vlan100 ") && l.contains("administratively down down")),
        "{}",
        after[0][0]
    );
    assert!(
        after[0][1].contains("Vl100       100  110 P Init    unknown"),
        "{}",
        after[0][1]
    );
    assert!(
        after[1][1].contains("Vl100       100  100 P Active  local"),
        "CORE-2 takes over: {}",
        after[1][1]
    );
    assert_eq!(
        paths_of(&after[0][2], "10.100.0.0/24"),
        vec![(
            "[110/101]".to_string(),
            "10.0.1.1".to_string(),
            "HundredGigE1/0/25".to_string()
        )]
    );
    assert_eq!(
        paths_of(&after[2][2], "10.100.0.0/24"),
        vec![(
            "[110/104]".to_string(),
            "10.0.1.8".to_string(),
            "TwentyFiveGigE1/1/2".to_string()
        )]
    );
    assert!(
        after[0][5].contains(" ip ospf 1 area 0\n shutdown\n!\nrouter ospf 1")
            || after[0][5].contains(" ip ospf 1 area 0\r\n shutdown\r\n!\r\nrouter ospf 1"),
        "{}",
        after[0][5]
    );
    // And the uplink's own effect still stands under it.
    assert!(
        !after[0][2].contains("10.0.1.2/31")
            && !after[2][2].contains("10.0.1.2/31")
            && !after[3][2].contains("10.0.1.2/31")
    );
    assert_eq!(
        after[3], uplink_only,
        "DIST-1 answers as under the uplink change alone"
    );
    for (name, r) in ["CORE-1", "CORE-2", "DIST-2", "DIST-1"].iter().zip(&after) {
        let routing = Routing {
            route: r[2].clone(),
            cef: r[3].clone(),
            summary: r[4].clone(),
            neighbors: r[6].clone(),
            brief: r[0].clone(),
            cdp: String::new(),
            lldp: String::new(),
        };
        agrees(name, &routing);
    }

    // Its lines cannot take it back; configure replace from the copy can.
    type_config(
        &mut dist_1,
        &["interface TwentyFiveGigE1/1/1", "no shutdown"],
    )
    .await;
    assert_eq!(sim.effects_in_force(), vec![REGRESSION]);
    let replaced = dist_1
        .run_answering(
            "configure replace flash:corelens-before.cfg force",
            &[("[no]", b"yes\n")],
        )
        .await
        .unwrap();
    assert!(replaced.contains("Rollback Done"), "{replaced:?}");
    assert!(sim.effects_in_force().is_empty());
    let back = [
        read(&mut core_1, &reads).await,
        read(&mut core_2, &reads).await,
        read(&mut dist_2, &reads).await,
        read(&mut dist_1, &reads).await,
    ];
    assert_eq!(back, before, "every reply as recorded");
    for dev in [core_1, core_2, dist_2, dist_1] {
        dev.close().await;
    }
}

#[tokio::test]
async fn the_vlan_removed_from_the_trunk_answers_as_the_scenario_does() {
    let net = campus();
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let scenario = net.scenario("vlan-missing-on-trunk").unwrap();
    let faulty = Simulator::start(&net, Some(&scenario), 0).await.unwrap();
    every_listener_is_on_loopback(&sim);
    every_listener_is_on_loopback(&faulty);
    let changed: Vec<(String, String)> = net
        .effects()
        .unwrap()
        .into_iter()
        .find(|e| e.name == VLAN)
        .unwrap()
        .overrides
        .iter()
        .map(|o| (o.device.clone(), o.command.clone().unwrap()))
        .collect();
    let address = |name: &str| net.device(name).unwrap().spec.address.clone();
    let mut before = Vec::new();
    for (device, command) in &changed {
        let mut dev = connect(&sim, &address(device)).await;
        before.push(dev.run(command).await.unwrap());
        dev.close().await;
    }

    let mut dist_1 = connect(&sim, DIST_1).await;
    type_config(
        &mut dist_1,
        &[
            "interface Port-channel13",
            "switchport trunk allowed vlan remove 30",
        ],
    )
    .await;
    assert_eq!(sim.effects_in_force(), vec![VLAN]);
    for (device, command) in &changed {
        let mut dev = connect(&sim, &address(device)).await;
        let mut seen = connect(&faulty, &address(device)).await;
        assert_eq!(
            dev.run(command).await.unwrap(),
            seen.run(command).await.unwrap(),
            "{device}: {command}"
        );
        dev.close().await;
        seen.close().await;
    }
    let mut acc_3 = connect(&sim, "127.31.1.23").await;
    let stp = acc_3.run("show spanning-tree").await.unwrap();
    assert!(
        stp.lines()
            .any(|l| l.starts_with("Te1/1/3") && l.contains("Root FWD")),
        "ACC-3's uplink to DIST-2 carries VLAN 30 now: {stp}"
    );

    type_config(
        &mut dist_1,
        &[
            "interface Port-channel13",
            "switchport trunk allowed vlan add 30",
        ],
    )
    .await;
    assert!(sim.effects_in_force().is_empty());
    for ((device, command), was) in changed.iter().zip(&before) {
        let mut dev = connect(&sim, &address(device)).await;
        assert_eq!(&dev.run(command).await.unwrap(), was, "{device}: {command}");
        dev.close().await;
    }
    dist_1.close().await;
    acc_3.close().await;
}

/// What every area-0 router says, read in one session each.
async fn routing_of_all(sim: &Simulator, routers: &[(String, String)]) -> Vec<Routing> {
    let mut out = Vec::new();
    for (_, address) in routers {
        let mut dev = connect(sim, address).await;
        out.push(routing(&mut dev).await);
        dev.close().await;
    }
    out
}

#[tokio::test]
async fn the_svi_stays_down_and_the_link_comes_back_when_the_uplink_is_undone_by_its_lines() {
    let net = campus();
    let routers = area_0_routers(&net);
    let names: Vec<&str> = routers.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["CORE-1", "CORE-2", "DIST-1", "DIST-2"]);

    // The regression case, then the uplink's own undo: the port comes back,
    // CORE-1's SVI does not.
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    every_listener_is_on_loopback(&sim);
    let mut dist_1 = connect(&sim, DIST_1).await;
    type_config(&mut dist_1, &UPLINK_LINES).await;
    type_config(
        &mut dist_1,
        &[
            "interface TwentyFiveGigE1/1/1",
            "shutdown",
            "description TO-CORE-1-Twe1/0/1",
        ],
    )
    .await;
    assert_eq!(sim.effects_in_force(), vec![UPLINK, REGRESSION]);
    type_config(
        &mut dist_1,
        &["interface TwentyFiveGigE1/1/1", "no shutdown"],
    )
    .await;
    assert_eq!(sim.effects_in_force(), vec![REGRESSION]);
    let undone = routing_of_all(&sim, &routers).await;
    dist_1.close().await;

    for (name, r) in names.iter().zip(&undone) {
        assert!(
            r.route.contains("10.0.1.2/31") && r.cef.contains("10.0.1.2/31"),
            "{name} holds the link's /31 again:\n{}\n{}",
            r.route,
            r.cef
        );
        agrees(name, r);
    }
    let [core_1, _, dist_1r, dist_2] = &undone[..] else {
        unreachable!()
    };
    let via = |m: &str, h: &str, i: &str| vec![(m.to_string(), h.to_string(), i.to_string())];
    assert!(
        core_1
            .brief
            .lines()
            .any(|l| l.starts_with("Vlan100 ") && l.contains("administratively down down")),
        "{}",
        core_1.brief
    );
    assert!(
        core_1
            .brief
            .lines()
            .any(|l| l.starts_with("TwentyFiveGigE1/0/1 ")
                && l.trim_end().ends_with("up                    up")),
        "{}",
        core_1.brief
    );
    assert_eq!(
        paths_of(&core_1.route, "10.0.0.11/32"),
        via("[110/5]", "10.0.1.3", "TwentyFiveGigE1/0/1"),
        "CORE-1 reaches DIST-1 over the link again"
    );
    assert_eq!(
        paths_of(&core_1.route, "10.100.0.0/24"),
        via("[110/101]", "10.0.1.1", "HundredGigE1/0/25")
    );
    // Through CORE-1 the server network now costs one more than through
    // CORE-2, so each distribution switch's two paths narrow to CORE-2.
    assert_eq!(
        paths_of(&dist_1r.route, "10.100.0.0/24"),
        via("[110/104]", "10.0.1.6", "TwentyFiveGigE1/1/2")
    );
    assert_eq!(
        paths_of(&dist_2.route, "10.100.0.0/24"),
        via("[110/104]", "10.0.1.8", "TwentyFiveGigE1/1/2")
    );
    assert_eq!(
        paths_of(&dist_2.route, "10.0.0.11/32").len(),
        2,
        "DIST-2 reaches DIST-1's loopback both ways again: {}",
        dist_2.route
    );

    // The regression's lines with the shutdown already taken back set it
    // off alone, and the network answers as above.
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let mut dist_1 = connect(&sim, DIST_1).await;
    type_config(
        &mut dist_1,
        &[
            "interface TwentyFiveGigE1/1/1",
            "shutdown",
            "no shutdown",
            "description TO-CORE-1-Twe1/0/1",
        ],
    )
    .await;
    assert_eq!(sim.effects_in_force(), vec![REGRESSION]);
    let alone = routing_of_all(&sim, &routers).await;
    dist_1.close().await;
    for ((name, a), u) in names.iter().zip(&alone).zip(&undone) {
        assert_eq!(
            (&a.route, &a.cef, &a.summary, &a.neighbors, &a.brief),
            (&u.route, &u.cef, &u.summary, &u.neighbors, &u.brief),
            "{name}"
        );
    }
}

/// The replies an effect edits, as (device, command).
fn touched(e: &corelens_sim::Effect) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for o in e
        .overrides
        .iter()
        .chain(e.alongside.iter().flat_map(|a| a.overrides.iter()))
    {
        let t = (o.device.clone(), o.command.clone().unwrap());
        if !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

#[test]
fn the_replies_depend_on_which_effects_are_in_force_not_the_order_they_were_set_off() {
    let net = campus();
    let effects = net.effects().unwrap();
    let mut pairs = 0;
    for (i, a) in effects.iter().enumerate() {
        for b in effects.iter().skip(i + 1) {
            let (ta, tb) = (touched(a), touched(b));
            let shared: Vec<&(String, String)> = ta.iter().filter(|t| tb.contains(t)).collect();
            if shared.is_empty() {
                continue;
            }
            let set_off = |first: &corelens_sim::Effect, second: &corelens_sim::Effect| {
                let fx = Effects::new(&net, &effects).unwrap();
                for e in [first, second] {
                    // Each effect's lines in a session of their own.
                    type_lines(
                        &fx,
                        &e.when.device,
                        &e.when.lines.iter().map(String::as_str).collect::<Vec<_>>(),
                    );
                }
                fx
            };
            let (ab, ba) = (set_off(a, b), set_off(b, a));
            // The regression's lines set the uplink off too.
            let (mut in_ab, mut in_ba) = (ab.active(), ba.active());
            in_ab.sort();
            in_ba.sort();
            assert!(
                in_ab.contains(&a.name) && in_ab.contains(&b.name) && in_ab == in_ba,
                "{} and {}: {in_ab:?} {in_ba:?}",
                a.name,
                b.name
            );
            pairs += 1;
            for (d, c) in &shared {
                assert_eq!(
                    reply_now(&net, &ab, d, c),
                    reply_now(&net, &ba, d, c),
                    "{} and {}: {d} {c}",
                    a.name,
                    b.name
                );
            }
        }
    }
    assert!(pairs >= 2, "{pairs}");

    // The uplink shut, then VLAN 30 taken off Po13: DIST-1's configuration
    // and log hold both.
    let fx = Effects::new(&net, &effects).unwrap();
    type_lines(&fx, "DIST-1", &UPLINK_LINES);
    type_lines(
        &fx,
        "DIST-1",
        &[
            "interface Port-channel13",
            "switchport trunk allowed vlan remove 30",
        ],
    );
    assert_eq!(fx.active(), vec![UPLINK, VLAN]);
    let config = reply_now(&net, &fx, "DIST-1", "show running-config").unwrap();
    assert!(config.contains(" ip address 10.0.1.3 255.255.255.254\n ip ospf network point-to-point\n ip ospf 1 area 0\n shutdown\n!"), "the uplink's shutdown is kept");
    assert!(
        config.contains("interface Port-channel13\n")
            && config.contains(" switchport trunk allowed vlan 10,20,99\n"),
        "VLAN 30 is off the trunk to ACC-3"
    );
    let log = reply_now(&net, &fx, "DIST-1", "show logging").unwrap();
    assert!(log.contains("%LINK-5-CHANGED: Interface TwentyFiveGigE1/1/1, changed state to administratively down") && log.contains("%SYS-5-CONFIG_I: Configured from console by netadmin on vty0"), "{log}");
}

#[tokio::test]
async fn an_effect_that_would_answer_over_what_a_scenario_changed_is_left_out_under_it() {
    // Under ospf-exstart DIST-2 and CORE-2 never become FULL; the uplink's
    // routes, worked out from the healthy network, would send DIST-2
    // through that neighbour.
    let net = campus();
    let scenario = net.scenario("ospf-exstart").unwrap();
    let sim = Simulator::start(&net, Some(&scenario), 0).await.unwrap();
    every_listener_is_on_loopback(&sim);
    let mut dist_2 = connect(&sim, "127.31.1.12").await;
    let recorded = dist_2.run("show ip route").await.unwrap();
    let mut dist_1 = connect(&sim, DIST_1).await;
    type_config(&mut dist_1, &UPLINK_LINES).await;
    assert!(
        sim.effects_in_force().is_empty(),
        "{:?}",
        sim.effects_in_force()
    );
    assert_eq!(dist_2.run("show ip route").await.unwrap(), recorded);
    let left_out: Vec<String> = sim
        .effects_left_out()
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert!(
        left_out.contains(&UPLINK.to_string()) && !left_out.contains(&EFFECT.to_string()),
        "{left_out:?}"
    );
    // The healthy network leaves none out.
    assert!(Simulator::start(&net, None, 0)
        .await
        .unwrap()
        .effects_left_out()
        .is_empty());
    // An effect the scenario leaves alone still runs.
    let mut acc_1 = connect(&sim, ACC_1).await;
    type_config(&mut acc_1, &["interface GigabitEthernet1/0/3", "shutdown"]).await;
    assert_eq!(sim.effects_in_force(), vec![EFFECT]);
    for dev in [dist_1, dist_2, acc_1] {
        dev.close().await;
    }
}

/// `lines` typed one by one on `device`, as a session types them.
fn type_lines(fx: &Effects, device: &str, lines: &[&str]) {
    let mut typed = Vec::new();
    for l in lines {
        typed.push(corelens_sim::effects::normalise(l));
        fx.typed(device, &typed);
    }
}

/// A reply as the effects in force leave it.
fn reply_now(net: &Network, fx: &Effects, device: &str, command: &str) -> Option<String> {
    let key = corelens_sim::network::slug(command);
    let base = net.device(device).unwrap().replies.get(&key);
    fx.reply(device, &key, base)
        .unwrap_or_else(|| base.cloned())
}

#[test]
fn every_effect_leaves_the_recorded_replies_as_they_were() {
    // The files an effect brings and every reply it edits are read, never
    // written: loading the effects and setting each off and back changes
    // nothing on disk or in the network as loaded.
    let net = campus();
    let effects = net.effects().unwrap();
    let on_disk = Network::load(&net.root).unwrap();
    assert!(effects.len() >= 4, "the campus has its effects");
    for e in &effects {
        let fx = Effects::new(&net, &effects).unwrap();
        let lines: Vec<&str> = e.when.lines.iter().map(String::as_str).collect();
        fx.copied(&e.when.device, "flash:before.cfg");
        type_lines(&fx, &e.when.device, &lines);
        assert!(fx.active().contains(&e.name), "{}", e.name);
        let touched: Vec<(String, String)> = e
            .overrides
            .iter()
            .map(|o| (o.device.clone(), o.command.clone().unwrap()))
            .collect();
        assert!(
            touched.iter().any(|(d, c)| reply_now(&net, &fx, d, c)
                != net
                    .device(d)
                    .unwrap()
                    .replies
                    .get(&corelens_sim::network::slug(c))
                    .cloned()),
            "{} changes something",
            e.name
        );
        assert!(fx.replaced(&e.when.device, "flash:before.cfg"));
        assert!(fx.active().is_empty(), "{}", e.name);
        for (d, c) in &touched {
            assert_eq!(
                reply_now(&net, &fx, d, c),
                net.device(d)
                    .unwrap()
                    .replies
                    .get(&corelens_sim::network::slug(c))
                    .cloned(),
                "{}: {d} {c}",
                e.name
            );
        }
    }
    for (a, b) in net.devices.iter().zip(&on_disk.devices) {
        assert_eq!(a.replies, b.replies, "{}", a.spec.name);
    }
}

#[test]
fn an_effect_that_lists_no_fact_or_moves_one_where_it_changes_nothing_is_refused_on_load() {
    let root =
        std::env::temp_dir().join(format!("corelens-sim-effects-moves-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    write(&root.join("network.yaml"), "name: tiny\nsource: authored\nlogin: {username: sim, password: not-a-real-password}\ndevices:\n  - {name: SW-1, address: 127.31.0.1, platform: cisco_ios}\n  - {name: SW-2, address: 127.31.0.2, platform: cisco_ios}\n");
    write(&root.join("sw-1/show-version.txt"), "Fake OS 1.0\n");
    write(
        &root.join("sw-1/show-interfaces-status.txt"),
        "Gi1/0/1  connected\n",
    );
    write(&root.join("sw-2/show-version.txt"), "Fake OS 1.0\n");
    let effect = |moves: &str| {
        format!("name: e\nwhen: {{device: SW-1, lines: [interface Gi1/0/1, shutdown]}}\n{moves}\noverrides:\n  - {{device: SW-1, command: show interfaces status, replace: [{{from: connected, to: disabled}}]}}\nundone_by: configure_replace\n")
    };

    write(
        &root.join("effects/e.yaml"),
        &effect("moves: [{device: SW-1, table: interface, keys: [Gi1/0/1], kind: predicted}]"),
    );
    assert_eq!(
        Network::load(&root).unwrap().effects().unwrap()[0].moves[0].kind,
        corelens_sim::MoveKind::Predicted
    );

    write(&root.join("effects/e.yaml"), &effect(""));
    let err = Network::load(&root)
        .unwrap()
        .effects()
        .unwrap_err()
        .to_string();
    assert!(err.contains("moves"), "{err}");

    write(&root.join("effects/e.yaml"), &effect("moves: []"));
    let err = Network::load(&root)
        .unwrap()
        .effects()
        .unwrap_err()
        .to_string();
    assert!(err.contains("lists no fact"), "{err}");

    write(
        &root.join("effects/e.yaml"),
        &effect("moves: [{device: SW-2, table: interface, keys: [Gi1/0/1], kind: unpredicted}]"),
    );
    let err = Network::load(&root)
        .unwrap()
        .effects()
        .unwrap_err()
        .to_string();
    assert!(err.contains("SW-2"), "{err}");

    write(
        &root.join("effects/e.yaml"),
        &effect("moves: [{device: SW-1, table: interface, keys: [], kind: regression}]"),
    );
    let err = Network::load(&root)
        .unwrap()
        .effects()
        .unwrap_err()
        .to_string();
    assert!(err.contains("no table or key"), "{err}");

    write(
        &root.join("effects/e.yaml"),
        &effect("moves: [{device: SW-1, table: interface, keys: [Gi1/0/1], kind: maybe}]"),
    );
    assert!(Network::load(&root).unwrap().effects().is_err());
    let _ = std::fs::remove_dir_all(root);
}

/// The collection's tables a reply feeds, as rows without the columns that
/// move while nothing changes, read through the IOS catalog the way the
/// collector reads them.
struct Tables {
    catalog: corelens_catalog::Catalog,
    engine: corelens_catalog::textfsm::Engine,
    also: std::collections::BTreeMap<String, Vec<String>>,
}

type Rows = std::collections::BTreeMap<String, Vec<std::collections::BTreeMap<String, String>>>;

impl Tables {
    fn new() -> Tables {
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let ntc = repo.join("resources/templates/ntc");
        let catalog = corelens_catalog::load_dir(&repo.join("resources/catalog"))
            .unwrap()
            .into_iter()
            .find(|c| c.os == "cisco_ios")
            .unwrap();
        Tables {
            catalog,
            engine: corelens_catalog::textfsm::Engine::new(&ntc),
            also: corelens_catalog::textfsm::also_from_index(&ntc).unwrap_or_default(),
        }
    }

    /// The catalog commands whose replies are named `key`.
    fn commands(&self, key: &str) -> Vec<&corelens_catalog::Command> {
        self.catalog
            .commands
            .iter()
            .filter(|c| !c.cmd.contains('{') && corelens_sim::network::slug(&c.cmd) == key)
            .collect()
    }

    fn rows(&self, cmd: &corelens_catalog::Command, raw: &str) -> Rows {
        let parser = cmd.parser.to_string();
        let parsed: Vec<serde_json::Value> = if let Some(t) = parser.strip_prefix("textfsm:") {
            let also = self.also.get(t).cloned().unwrap_or_default();
            self.engine
                .parse(t, &also, raw)
                .unwrap_or_else(|e| panic!("`{}`: {e}", cmd.cmd))
                .into_iter()
                .map(serde_json::Value::Object)
                .collect()
        } else if let Some(r) = parser.strip_prefix("reader:") {
            corelens_collect::readers::read(r, raw).unwrap_or_else(|e| panic!("`{}`: {e}", cmd.cmd))
        } else {
            Vec::new()
        };
        let mut out = Rows::new();
        // Stored as the collection stores a step's rows: a neighbour or
        // routing row given the protocol its command names.
        let step = corelens_catalog::Step {
            id: cmd.id.clone(),
            cmd: cmd.cmd.clone(),
            gate: cmd.gate.clone(),
            because: Vec::new(),
            parser: cmd.parser.clone(),
            feeds: cmd.feeds.clone(),
            weight: cmd.weight(),
            timeout: cmd.timeout(),
            verified: cmd.verified,
            context: None,
            scope: cmd.context.clone(),
        };
        for n in corelens_collect::tables::rows_for_step(&step, &parsed) {
            let row = n
                .columns
                .into_iter()
                .filter(|(c, _)| !["age", "uptime", "hits"].contains(&c.as_str()))
                .collect();
            out.entry(n.table).or_default().push(row);
        }
        for rows in out.values_mut() {
            rows.sort();
        }
        out
    }
}

#[test]
fn every_effect_moves_the_facts_it_lists_and_no_other() {
    // Each effect's replies, read as the collection reads them and keyed as
    // two runs are compared, against the network before its last line: the
    // facts that differ are exactly those its `moves` names, device by
    // device and table by table. Every reply of a table that moved is read,
    // since a fact gathers its rows from every command that feeds it.
    use std::collections::{BTreeMap, BTreeSet};
    let net = campus();
    let effects = net.effects().unwrap();
    let tables = Tables::new();
    let mut wrong = Vec::new();
    for e in &effects {
        let lines: Vec<&str> = e.when.lines.iter().map(String::as_str).collect();
        let before = Effects::new(&net, &effects).unwrap();
        type_lines(&before, &e.when.device, &lines[..lines.len() - 1]);
        let after = Effects::new(&net, &effects).unwrap();
        type_lines(&after, &e.when.device, &lines);
        assert!(
            after.active().contains(&e.name) && !before.active().contains(&e.name),
            "{}",
            e.name
        );
        let mut moved: BTreeSet<(String, String, String)> = BTreeSet::new();
        let devices: BTreeSet<String> = touched(e).into_iter().map(|(d, _)| d).collect();
        for device in &devices {
            let dev = net.device(device).unwrap();
            let replies: Vec<(String, Option<String>, Option<String>)> = dev
                .replies
                .keys()
                .map(|key| {
                    let base = dev.replies.get(key);
                    (
                        key.clone(),
                        before
                            .reply(device, key, base)
                            .unwrap_or_else(|| base.cloned()),
                        after
                            .reply(device, key, base)
                            .unwrap_or_else(|| base.cloned()),
                    )
                })
                .collect();
            let affected: BTreeSet<&String> = replies
                .iter()
                .filter(|(_, was, is)| was != is)
                .flat_map(|(key, _, _)| tables.commands(key))
                .flat_map(|c| c.feeds.iter())
                .collect();
            let (mut was_rows, mut is_rows): (
                BTreeMap<String, Vec<corelens_topology::Row>>,
                BTreeMap<String, Vec<corelens_topology::Row>>,
            ) = Default::default();
            for (key, was, is) in &replies {
                for cmd in tables
                    .commands(key)
                    .into_iter()
                    .filter(|c| c.feeds.iter().any(|f| affected.contains(f)))
                {
                    for (side, reply) in [(&mut was_rows, was), (&mut is_rows, is)] {
                        let Some(reply) = reply else { continue };
                        for (table, rows) in tables.rows(cmd, reply) {
                            side.entry(table).or_default().extend(rows.into_iter().map(
                                |columns| corelens_topology::Row {
                                    command: cmd.cmd.clone(),
                                    columns,
                                    extra: Default::default(),
                                    at: None,
                                },
                            ));
                        }
                    }
                }
            }
            let none = Vec::new();
            for table in was_rows
                .keys()
                .chain(is_rows.keys())
                .collect::<BTreeSet<_>>()
            {
                let fb =
                    corelens_topology::diff::facts_of(table, was_rows.get(table).unwrap_or(&none));
                let fa =
                    corelens_topology::diff::facts_of(table, is_rows.get(table).unwrap_or(&none));
                for key in fb.keys().chain(fa.keys()) {
                    if fb.get(key) != fa.get(key) {
                        moved.insert((device.clone(), table.clone(), key.clone()));
                    }
                }
            }
        }
        let listed: BTreeSet<(String, String, String)> = e
            .moves
            .iter()
            .flat_map(|m| {
                m.keys
                    .iter()
                    .map(|k| (m.device.clone(), m.table.clone(), k.clone()))
            })
            .collect();
        if listed != moved {
            wrong.push(format!(
                "{}: listed but not moved {:?}; moved but not listed {:?}",
                e.name,
                listed.difference(&moved).collect::<Vec<_>>(),
                moved.difference(&listed).collect::<Vec<_>>()
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
