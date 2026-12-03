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
    Credentials { username: "sim".into(), password: Secret::new("not-a-real-password"), enable_password: Some(Secret::new("not-a-real-enable")) }
}

async fn connect(sim: &Simulator, host: &str) -> Device {
    assert!(host.parse::<std::net::Ipv4Addr>().unwrap().is_loopback(), "only loopback is dialled: {host}");
    let options = SshOptions { port: sim.port(), connect_timeout: Duration::from_secs(5), auth_timeout: Duration::from_secs(10), command_timeout: Duration::from_secs(10), ..SshOptions::default() };
    Device::connect(host, &login(), options, Arc::new(std::sync::Mutex::new(HostKeyStore::new())), None).await.unwrap()
}

/// The replies the effect changes, as a session reads them.
const READS: [&str; 4] = ["show interfaces status", "show ip interface brief", "show interfaces", "show running-config"];

async fn read_all(dev: &mut Device) -> Vec<String> {
    let mut out = Vec::new();
    for c in READS {
        out.push(dev.run(c).await.unwrap());
    }
    out
}

fn port_line<'a>(reply: &'a str, port: &str) -> &'a str {
    reply.lines().find(|l| l.starts_with(port)).unwrap_or_else(|| panic!("no `{port}` in {reply}"))
}

fn every_listener_is_on_loopback(sim: &Simulator) {
    assert!(sim.listening().iter().all(|(_, a)| a.ip().is_loopback()), "{:?}", sim.listening());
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
    assert!(port_line(&before[0], "Gi1/0/3 ").contains("connected"), "{}", before[0]);

    pusher.run("configure terminal").await.unwrap();
    pusher.run("interface GigabitEthernet1/0/3").await.unwrap();
    assert!(sim.effects_in_force().is_empty(), "the first line alone sets nothing off");
    pusher.run("shutdown").await.unwrap();
    // The pushing session is still in configuration mode: the effect is in
    // force from its last line, not from the session's end.
    assert_eq!(sim.effects_in_force(), vec![EFFECT]);

    let after = read_all(&mut reader).await;
    assert!(port_line(&after[0], "Gi1/0/3 ").contains("disabled"), "{}", after[0]);
    assert!(port_line(&after[0], "Gi1/0/4 ").contains("connected"), "only the one port moves: {}", after[0]);
    assert!(port_line(&after[1], "GigabitEthernet1/0/3 ").contains("administratively down down"), "{}", after[1]);
    assert!(after[2].contains("GigabitEthernet1/0/3 is administratively down, line protocol is down (disabled)"), "{}", after[2]);
    let section = reader.run("show running-config | section GigabitEthernet1/0/3$").await.unwrap();
    assert!(section.lines().any(|l| l.trim() == "shutdown"), "the running configuration carries the line: {section}");
    assert!(after[3].contains(" switchport voice vlan 20\n shutdown\n") || after[3].contains(" switchport voice vlan 20\r\n shutdown\r\n"), "{}", after[3]);
    assert_eq!(reader.run("show run").await.unwrap(), after[3], "an alias reads the same overlay");
    let startup = reader.run("show startup-config").await.unwrap();
    assert!(!startup.contains(" switchport voice vlan 20\n shutdown") && !startup.contains(" switchport voice vlan 20\r\n shutdown"), "not saved");
    assert_eq!(neighbour.run("show interfaces status").await.unwrap(), neighbour_before, "a device the effect does not name is unchanged");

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
    let missing = dev.run("configure replace flash:corelens-never-copied.cfg force").await.unwrap();
    assert!(missing.contains("%Error opening flash:corelens-never-copied.cfg"), "{missing:?}");

    let copied = dev.run_answering("copy running-config flash:corelens-test.cfg", &[("destination filename", b"\n")]).await.unwrap();
    assert!(copied.contains("Destination filename [corelens-test.cfg]?") && copied.contains("bytes copied"), "{copied:?}");

    dev.run("configure terminal").await.unwrap();
    dev.run("interface GigabitEthernet1/0/3").await.unwrap();
    dev.run(" shutdown").await.unwrap();
    dev.run("end").await.unwrap();
    assert_eq!(sim.effects_in_force(), vec![EFFECT]);
    assert_ne!(read_all(&mut dev).await, before);

    let replaced = dev.run_answering("configure replace flash:corelens-test.cfg force", &[("[no]", b"yes\n")]).await.unwrap();
    assert!(replaced.contains("Rollback Done"), "{replaced:?}");
    assert!(sim.effects_in_force().is_empty());
    let mut other = connect(&sim, ACC_1).await;
    assert_eq!(read_all(&mut other).await, before, "another session reads the recorded replies again");
    assert_eq!(read_all(&mut dev).await, before);

    // Without `force` the device asks first, and a copy taken while the
    // effect was in force brings it back.
    dev.run("configure terminal").await.unwrap();
    dev.run("interface GigabitEthernet1/0/3").await.unwrap();
    dev.run("shutdown").await.unwrap();
    dev.run("end").await.unwrap();
    dev.run_answering("copy running-config flash:corelens-shut.cfg", &[("destination filename", b"\n")]).await.unwrap();
    dev.run_answering("configure replace flash:corelens-test.cfg", &[("[no]", b"yes\n")]).await.unwrap();
    assert!(sim.effects_in_force().is_empty());
    let back = dev.run_answering("configure replace flash:corelens-shut.cfg", &[("[no]", b"yes\n")]).await.unwrap();
    assert!(back.contains("Rollback Done"), "{back:?}");
    assert_eq!(sim.effects_in_force(), vec![EFFECT]);

    let asked = sim.asked();
    assert!(asked.iter().any(|a| a.command == "copy running-config flash:corelens-test.cfg" && a.answered));
    assert!(asked.iter().any(|a| a.command == "configure replace flash:corelens-test.cfg force" && a.answered));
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
        for s in net.scenarios().unwrap() {
            Effects::new(&net.with(&s).unwrap(), &effects).unwrap_or_else(|e| panic!("{}/{}: {e}", net.spec.name, s.name));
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
    write(&root.join("sw-1/show-interfaces-status.txt"), "Gi1/0/1  connected\n");
    let effect = |overrides: &str| format!("name: e\nwhen: {{device: SW-1, lines: [interface Gi1/0/1, shutdown]}}\noverrides:\n{overrides}\nundone_by: configure_replace\n");

    write(&root.join("effects/e.yaml"), &effect("  - {device: SW-1, command: show interfaces status, replace: [{from: connected, to: disabled}]}"));
    assert_eq!(Network::load(&root).unwrap().effects().unwrap().len(), 1);

    write(&root.join("effects/e.yaml"), &effect("  - {device: SW-1, command: show ip interface brief, replace: [{from: up, to: down}]}"));
    let err = Network::load(&root).unwrap().effects().unwrap_err().to_string();
    assert!(err.contains("show ip interface brief"), "{err}");

    write(&root.join("effects/e.yaml"), &effect("  - {device: SW-1, command: show interfaces status, replace: [{from: notconnect, to: disabled}]}"));
    let err = Network::load(&root).unwrap().effects().unwrap_err().to_string();
    assert!(err.contains("notconnect"), "{err}");

    write(&root.join("effects/e.yaml"), &effect("  - {device: SW-9, command: show version, text: x}"));
    let err = Network::load(&root).unwrap().effects().unwrap_err().to_string();
    assert!(err.contains("SW-9"), "{err}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn an_effect_whose_replaces_undo_each_other_is_refused_on_load() {
    let root = std::env::temp_dir().join(format!("corelens-sim-effects-order-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    write(&root.join("network.yaml"), "name: tiny\nsource: authored\nlogin: {username: sim, password: not-a-real-password}\ndevices:\n  - {name: SW-1, address: 127.31.0.1, platform: cisco_ios}\n");
    write(&root.join("sw-1/show-version.txt"), "Fake OS 1.0\n");
    write(&root.join("sw-1/show-interfaces-status.txt"), "Gi1/0/1  USER  connected\nGi1/0/2  USER  connected\n");
    let effect = |name: &str, port: &str, overrides: &str| format!("name: {name}\nwhen: {{device: SW-1, lines: [interface {port}, shutdown]}}\noverrides:\n{overrides}\nundone_by: configure_replace\n");

    // The first replace has already taken the second's text away by the
    // time the second runs.
    write(&root.join("effects/a.yaml"), &effect("a", "Gi1/0/1", "  - {device: SW-1, command: show interfaces status, replace: [{from: connected, to: disabled}, {from: 'Gi1/0/1  USER  connected', to: 'Gi1/0/1  USER  err-disabled'}]}"));
    let err = Network::load(&root).unwrap().effects().unwrap_err().to_string();
    assert!(err.contains("Gi1/0/1  USER  connected"), "{err}");

    // Two overrides of one reply in one effect run one after the other too.
    write(&root.join("effects/a.yaml"), &effect("a", "Gi1/0/1", "  - {device: SW-1, command: show interfaces status, replace: [{from: 'USER  connected', to: 'USER  disabled'}]}\n  - {device: SW-1, command: show interfaces status, replace: [{from: 'Gi1/0/2  USER  connected', to: 'Gi1/0/2  USER  disabled'}]}"));
    let err = Network::load(&root).unwrap().effects().unwrap_err().to_string();
    assert!(err.contains("Gi1/0/2  USER  connected"), "{err}");

    // Each alone is sound, but either in force first takes away the text
    // the other replaces.
    write(&root.join("effects/a.yaml"), &effect("a", "Gi1/0/1", "  - {device: SW-1, command: show interfaces status, replace: [{from: 'Gi1/0/1  USER  connected', to: 'Gi1/0/1  USER  disabled'}]}"));
    write(&root.join("effects/b.yaml"), &effect("b", "Gi1/0/2", "  - {device: SW-1, command: show interfaces status, replace: [{from: 'USER  connected', to: 'USER  disabled'}]}"));
    let err = Network::load(&root).unwrap().effects().unwrap_err().to_string();
    assert!(err.contains("effect a") && err.contains("effect b"), "{err}");

    // Two effects on one reply that leave each other's text alone load.
    write(&root.join("effects/b.yaml"), &effect("b", "Gi1/0/2", "  - {device: SW-1, command: show interfaces status, replace: [{from: 'Gi1/0/2  USER  connected', to: 'Gi1/0/2  USER  disabled'}]}"));
    assert_eq!(Network::load(&root).unwrap().effects().unwrap().len(), 2);
    let _ = std::fs::remove_dir_all(root);
}
