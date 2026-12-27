//! What the chat runs at once, what it is refused, and that an assistant
//! over MCP is still held to the lists. The commands are FortiOS's, Cisco's
//! and Palo Alto's own; every address and name is invented.

use super::super::*;
use super::*;
use crate::mcp::fake_device::{FakeDevice, FakeKind, PASSWORD};
use crate::mcp::redact::Secrets;
use corelens_discover::ssh::Secret;

fn chat_takes(f: Family, command: &str) -> Result<(), String> {
    let command = written_out(command);
    super::precheck(&command).and_then(|()| allows(f, &command))
}

#[test]
fn the_chat_runs_every_diagnose_read_on_a_fortigate() {
    for command in [
        "diagnose sys top 2 20 1",
        "diagnose sys top-mem 10",
        "diag sys top-summary",
        "diagnose hardware sysinfo conserve",
        "diagnose hardware sysinfo memory",
        "diagnose sys session list",
        "diagnose sys session stat | grep misc",
        "diagnose sys sdwan health-check",
        "diagnose firewall proute list",
        "diagnose firewall iprope list 100004",
        "diagnose ip rtcache list",
        "diagnose sys ha status",
        "diagnose sys ha checksum cluster",
        "diagnose log kernel-stats",
        "diagnose switch mac-address list",
        "diagnose vpn ike gateway list",
        "diagnose vpn tunnel list",
        "diagnose netlink brctl name host root.b",
        "diagnose switch-controller switch-info mac-table",
        "diagnose wireless-controller wlac -c wtp",
        "diagnose wireless-controller wlac -d sta",
        "diagnose user device list",
        "diagnose user quarantine list",
        "diagnose autoupdate versions",
        "diagnose sys ntp status",
        "diagnose lldprx neighbors summary",
        "diagnose debug crashlog read",
        "diagnose debug config-error-log read",
        "diagnose debug rating",
        "diagnose sniffer packet any 'host 192.0.2.1 and port 443' 4 20 l",
        "diagnose sniffer packet port1 none 1 10",
        "exec ping 192.0.2.1",
        "execute time",
        "get system performance status",
        "sh system interface",
    ] {
        assert_eq!(chat_takes(Family::FortiOs, command), Ok(()), "{command}");
    }
}

#[test]
fn what_acts_on_a_fortigate_is_not_sent_shortened_or_not() {
    for command in [
        "diagnose sys kill 11 1",
        "diagnose sys session clear",
        "diagnose sys sess cl",
        "diag sys ki 11 1",
        "diagnose deb en",
        "diagnose debug enable",
        "diagnose debug application ike -1",
        "diagnose debug crashlog clear",
        "diagnose vpn tunnel up p2-example",
        "diagnose vpn tunnel reset p1-example",
        "diagnose user device del 1",
        "diagnose user quarantine add src4 192.0.2.1 60 admin",
        "diagnose sys ha reset-uptime",
        "diagnose sys ha force-failover",
        "diagnose sys cpuset 100 1",
        "diagnose firewall auth log",
        "diagnose test application ipsmonitor 99",
        "diagnose traffictest run -c 192.0.2.1",
        "diagnose sniffer packet any",
        "diagnose sniffer packet any 'host 192.0.2.1' 6 20",
        "diagnose sniffer packet any 'host 192.0.2.1' 4",
        "diagnose sniffer packet any 'host 192.0.2.1' 4 0",
        "diagnose debug rating | tee x",
        "diagnose sys top 2 20 1 ; execute reboot",
        "execute time 10:00:00",
        "execute reboot",
        "exec factoryreset",
        "config system global",
        "set hostname x",
    ] {
        assert!(chat_takes(Family::FortiOs, command).is_err(), "{command}");
    }
}

#[test]
fn the_other_platforms_simulations_and_listings_run_too() {
    for (f, command) in [
        (Family::CiscoIos, "sh ip int br"),
        (Family::CiscoIos, "show debugging"),
        (Family::CiscoIos, "show debug"),
        (Family::CiscoIos, "dir"),
        (Family::CiscoIos, "dir flash:"),
        (Family::CiscoNxOs, "dir bootflash:/logs | include txt"),
        (
            Family::CiscoAsa,
            "packet-tracer input inside tcp 192.0.2.2 1024 198.51.100.1 443",
        ),
        (
            Family::PanOs,
            "test routing fib-lookup virtual-router default ip 192.0.2.1",
        ),
        (
            Family::PanOs,
            "test security-policy-match source 192.0.2.1 destination 198.51.100.1 protocol 6",
        ),
    ] {
        assert_eq!(chat_takes(f, command), Ok(()), "{command}");
    }
    for (f, command) in [
        (Family::CiscoIos, "reload"),
        (Family::CiscoIos, "clear counters"),
        (Family::CiscoIos, "debug ip packet"),
        (Family::CiscoIos, "configure terminal"),
        (Family::CiscoIos, "dir ftp://192.0.2.1/x"),
        (Family::CiscoIos, "dir flash: | redirect flash:x"),
        (Family::CiscoIos, "show run | redirect flash:x"),
        (Family::CiscoIos, "show key chain"),
        (Family::CiscoIos, "show snmp community"),
        (Family::CiscoIos, "show tech-support"),
        (Family::CiscoIos, "get system status"),
        (Family::CiscoIos, "diagnose sys top"),
        (Family::PanOs, "test vpn ike-sa"),
        (Family::PanOs, "request restart system"),
        (Family::FortiOs, "dir"),
    ] {
        assert!(chat_takes(f, command).is_err(), "{command}");
    }
}

// Nothing the lists let through is lost to the chat.
#[test]
fn every_listed_diagnose_read_still_runs() {
    for command in FORTI_DIAGNOSE {
        assert_eq!(chat_takes(Family::FortiOs, command), Ok(()), "{command}");
    }
}

#[test]
fn an_assistant_over_mcp_keeps_the_lists() {
    for command in ["diagnose sys top-mem 10", "diagnose sys top 2 20 1"] {
        assert!(super::super::platform_allows(Family::FortiOs, command).is_err());
    }
    assert!(super::super::precheck("diagnose debug crashlog read").is_err());
    assert!(super::super::precheck("show debug").is_err());
}

#[test]
fn a_daemon_s_labelled_keys_are_removed() {
    let said = without_labelled_secrets(
        "ssid : FIXTURE\n  passphrase       : fixture-not-a-key one\r\n psk=fixture-not-a-key\nmem: 40\n",
    );
    assert!(!said.contains("fixture-not-a-key"), "{said}");
    assert!(
        said.contains("ssid : FIXTURE") && said.contains("mem: 40"),
        "{said}"
    );
}

async fn asked(dev: &FakeDevice, reader: Reader, command: &str) -> Result<String, String> {
    let logins = [Credentials {
        username: "reader".into(),
        password: Secret::new(PASSWORD),
        enable_password: None,
    }];
    run_as(
        reader,
        "FW1",
        "127.0.0.1",
        dev.port,
        &logins,
        command,
        Arc::new(Mutex::new(HostKeyStore::default())),
        None,
        &Secrets::default(),
        LIMITS,
    )
    .await
    .map(|r| r.text)
}

#[tokio::test]
async fn the_chat_s_diagnose_reaches_the_firewall_and_an_acting_one_does_not() {
    let dev = FakeDevice::start_as(FakeKind::FortiOs).await;
    dev.answer(
        "diagnose sys top-mem 10",
        "node (180): 98001kB\npsk : fixture-not-a-key\n",
    );
    let said = asked(&dev, Reader::Chat, "diagnose sys top-mem 10")
        .await
        .expect("a read");
    assert!(said.contains("node (180): 98001kB"), "{said}");
    assert!(!said.contains("fixture-not-a-key"), "{said}");
    assert!(asked(&dev, Reader::Listed, "diagnose sys top-mem 10")
        .await
        .is_err());
    assert!(asked(&dev, Reader::Chat, "diagnose user device del 1")
        .await
        .is_err());
    assert!(!dev.asked().iter().any(|c| c.contains("del 1")));
}
