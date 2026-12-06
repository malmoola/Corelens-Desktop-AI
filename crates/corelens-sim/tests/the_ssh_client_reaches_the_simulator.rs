//! The app's own SSH client (`corelens_discover::ssh::Device`, which the
//! crawl, backups, Diagnose and the AI's show command all use) logs in to
//! simulated devices, is answered from their recorded replies, and meets a
//! scenario's faults: a changed reply, a device down, a refused login.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::{Credentials, Device, Secret, SshError, SshOptions};
use corelens_sim::{Network, Simulator};

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Two devices: an IOS switch that logs in privileged, and an ASA that
/// needs `enable`. Values invented.
fn network(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("corelens-sim-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    write(
        &root.join("network.yaml"),
        "name: tiny\nsource: authored\nlogin: {username: sim, password: not-a-real-password, enable: not-a-real-enable}\n\
         devices:\n\
         \x20 - {name: SW-1, address: 127.31.0.1, platform: cisco_ios}\n\
         \x20 - {name: FW-1, address: 127.31.0.2, platform: cisco_asa, privileged: false}\n",
    );
    write(
        &root.join("sw-1/001-show-version.txt"),
        "Cisco IOS XE Software, Version 17.09.04a\nSW-1 uptime is 3 weeks\n",
    );
    write(&root.join("sw-1/002-show-interfaces-trunk.txt"), "Port        Mode         Encapsulation  Status        Native vlan\nGi1/0/1     on           802.1q         trunking      1\n\nPort        Vlans allowed on trunk\nGi1/0/1     10,20,30\n");
    write(
        &root.join("fw-1/show version.txt"),
        "Cisco Adaptive Security Appliance Software Version 9.18(4)\n",
    );
    write(
        &root.join("scenarios/vlan-30-pruned.yaml"),
        "name: vlan-30-pruned\nfault: VLAN 30 removed from SW-1's uplink\nsymptom: users on VLAN 30 cannot reach their gateway\n\
         expect: {cause: vlan-missing-on-trunk, devices: [SW-1], subject: Gi1/0/1, evidence: ['SW-1: show interfaces trunk']}\n\
         overrides:\n  - device: SW-1\n    command: show interfaces trunk\n    replace: [{from: '10,20,30', to: '10,20'}]\n",
    );
    write(&root.join("scenarios/firewall-down.yaml"), "name: firewall-down\nfault: FW-1 does not answer\nsymptom: nothing gets out\nexpect: {cause: device-down, devices: [FW-1]}\noverrides:\n  - {device: FW-1, down: true}\n");
    write(&root.join("scenarios/switch-refuses.yaml"), "name: switch-refuses\nfault: SW-1 refuses the login\nsymptom: cannot log in\nexpect: {cause: login-refused, devices: [SW-1]}\noverrides:\n  - {device: SW-1, refuse_login: true}\n");
    root
}

fn login() -> Credentials {
    Credentials {
        username: "sim".into(),
        password: Secret::new("not-a-real-password"),
        enable_password: Some(Secret::new("not-a-real-enable")),
    }
}

fn options(port: u16) -> SshOptions {
    SshOptions {
        port,
        connect_timeout: Duration::from_secs(5),
        auth_timeout: Duration::from_secs(10),
        command_timeout: Duration::from_secs(10),
        ..SshOptions::default()
    }
}

async fn connect(host: &str, port: u16) -> Result<Device, SshError> {
    Device::connect(
        host,
        &login(),
        options(port),
        Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
        None,
    )
    .await
}

#[tokio::test]
async fn the_client_logs_in_and_is_answered_from_the_recording() {
    let root = network("plain");
    let net = Network::load(&root).unwrap();
    let sim = Simulator::start(&net, None, 0).await.unwrap();

    let mut sw = connect("127.31.0.1", sim.port()).await.unwrap();
    assert_eq!(sw.hostname(), "SW-1");
    let version = sw.run("show version").await.unwrap();
    assert!(version.contains("Version 17.09.04a"), "{version:?}");
    let trunk = sw.run("show interfaces trunk").await.unwrap();
    assert!(trunk.contains("10,20,30"), "{trunk:?}");
    let unknown = sw.run("show ip bgp summary").await.unwrap_or_default();
    assert!(unknown.contains("Invalid input"), "{unknown:?}");
    sw.close().await;

    let mut fw = connect("127.31.0.2", sim.port()).await.unwrap();
    assert!(
        fw.enable(Some(&Secret::new("not-a-real-enable")))
            .await
            .unwrap(),
        "enable takes the enable password"
    );
    assert!(fw.run("show version").await.unwrap().contains("9.18(4)"));
    fw.close().await;

    let asked = sim.asked();
    assert!(asked
        .iter()
        .any(|a| a.device == "SW-1" && a.command == "show interfaces trunk" && a.answered));
    assert!(asked
        .iter()
        .any(|a| a.device == "SW-1" && a.command == "show ip bgp summary" && !a.answered));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn a_scenario_changes_what_the_device_says() {
    let root = network("fault");
    let net = Network::load(&root).unwrap();
    let scenario = net.scenario("vlan-30-pruned").unwrap();
    let sim = Simulator::start(&net, Some(&scenario), 0).await.unwrap();
    let mut sw = connect("127.31.0.1", sim.port()).await.unwrap();
    let trunk = sw.run("show interfaces trunk").await.unwrap();
    assert!(
        trunk.contains("10,20") && !trunk.contains("10,20,30"),
        "{trunk:?}"
    );
    sw.close().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn a_device_that_is_down_refuses_the_connection_and_the_rest_answer() {
    let root = network("down");
    let net = Network::load(&root).unwrap();
    let sim = Simulator::start(&net, Some(&net.scenario("firewall-down").unwrap()), 0)
        .await
        .unwrap();
    assert!(matches!(
        connect("127.31.0.2", sim.port()).await,
        Err(SshError::Connect { .. }) | Err(SshError::ConnectTimeout { .. })
    ));
    assert!(connect("127.31.0.1", sim.port()).await.is_ok());
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn a_device_that_refuses_the_login_is_an_authentication_failure() {
    let root = network("refuse");
    let net = Network::load(&root).unwrap();
    let sim = Simulator::start(&net, Some(&net.scenario("switch-refuses").unwrap()), 0)
        .await
        .unwrap();
    assert!(matches!(
        connect("127.31.0.1", sim.port()).await,
        Err(SshError::AuthFailed { .. })
    ));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_reply_a_scenario_brings_has_its_management_addresses_rewritten_too() {
    let root = network("mgmt");
    write(
        &root.join("network.yaml"),
        "name: tiny\nsource: authored\nlogin: {username: sim, password: not-a-real-password}\n\
         devices:\n\
         \x20 - {name: SW-1, address: 127.31.0.1, mgmt: 10.255.0.1, platform: cisco_ios}\n\
         \x20 - {name: FW-1, address: 127.31.0.2, mgmt: 10.255.0.2, platform: cisco_asa}\n",
    );
    write(
        &root.join("sw-1/show cdp neighbors detail.txt"),
        "Device ID: FW-1\n  IP address: 10.255.0.2\n",
    );
    write(&root.join("scenarios/moved.yaml"), "name: moved\nfault: x\nsymptom: x\nexpect: {cause: x}\noverrides:\n  - {device: SW-1, command: show cdp neighbors detail, file: moved/cdp.txt}\n");
    write(
        &root.join("scenarios/moved/cdp.txt"),
        "Device ID: FW-1\n  IP address: 10.255.0.2\nDevice ID: SW-1\n  IP address: 10.255.0.1\n",
    );
    let net = Network::load(&root).unwrap();
    assert!(
        net.device("SW-1").unwrap().replies["show-cdp-neighbors-detail"].contains("127.31.0.2")
    );
    let faulty = net.with(&net.scenario("moved").unwrap()).unwrap();
    let cdp = &faulty.device("SW-1").unwrap().replies["show-cdp-neighbors-detail"];
    assert!(
        cdp.contains("127.31.0.2") && cdp.contains("127.31.0.1") && !cdp.contains("10.255.0."),
        "{cdp}"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_scenario_that_names_a_device_the_network_lacks_is_refused_on_load() {
    let root = network("bad");
    write(&root.join("scenarios/typo.yaml"), "name: typo\nfault: x\nsymptom: x\nexpect: {cause: x}\noverrides:\n  - {device: SW-9, down: true}\n");
    let net = Network::load(&root).unwrap();
    let err = net.scenario("typo").unwrap_err().to_string();
    assert!(err.contains("SW-9"), "{err}");
    let _ = std::fs::remove_dir_all(root);
}
