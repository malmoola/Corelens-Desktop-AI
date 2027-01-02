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
        "diagnose vpn tunnel list name HQ-to-DC1",
        "diagnose vpn ike gateway list name to-branch",
        "diagnose hardware deviceinfo nic ha",
        "diagnose sys sdwan sla-log ping 1",
        "diagnose sys sdwan intf-sla-log port1",
        "diagnose sys session sync",
        "diagnose ip router command show show ip bgp",
        "diagnose sys ha dump-by group",
        "diagnose sys csf authorization pending-list",
        "diagnose switch physical-ports summary",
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
        "diagnose wireless-controller wlac kickmac 00:00:5e:00:53:01",
        "diagnose wireless-controller wlac kickwtp 192.0.2.1 5246",
        "diagnose wireless-controller wlac scanclr",
        "diag wire wlac kickmac 00:00:5e:00:53:01",
        "diagnose hardware setpci -s 00:1f.0 04.w=0007",
        "diagnose hardware ioport byte 80 1",
        "diag hard setp -s 00:1f.0",
        "diagnose sys csf authorization accept FIXTURE",
        "diagnose sys csf authorization deny FIXTURE",
        "diagnose sys \"ki\" 11 1",
        "diagnose sys ki\"ll\" 11 1",
        "diagnose sys k\\ill 11 1",
        "diagnose sys session 'cl'",
        "diagnose sys session \"|grep x\" kill",
        "diagnose switch physical-ports cable-diag port3",
        "diagnose switch physical-ports cable port3",
        "diagnose switch physical-ports led-flash 5",
        "diagnose sniffer packet any 'udp port 161 and udp[20:4]=0x7075626c' 4 1",
        "diagnose sys profile cpumask 1",
        "diagnose ip router bgp level info",
        "diagnose sys modem cmd AT",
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
        (
            Family::CiscoAsa,
            "packet-tracer input inside tcp 192.0.2.2 1024 198.51.100.1 443 transmit",
        ),
        (
            Family::CiscoAsa,
            "packet-tracer input inside tcp 192.0.2.2 1024 198.51.100.1 443 det tr",
        ),
        (Family::PanOs, "test vpn ike-sa"),
        (Family::PanOs, "request restart system"),
        (Family::FortiOs, "dir"),
    ] {
        assert!(chat_takes(f, command).is_err(), "{command}");
    }
}

/// A firewall's list of releases is a read; the lines beside it, which load
/// or install one, are not.
#[test]
fn the_list_of_releases_is_read_and_no_release_is_installed() {
    let list = [
        (Family::FortiOs, "diagnose fdsm image-upgrade-matrix"),
        (Family::PanOs, "request system software info preferred"),
    ];
    for (f, command) in list {
        assert_eq!(chat_takes(f, command), Ok(()), "{command}");
        assert_eq!(super::super::platform_allows(f, command), Ok(()));
    }
    for (f, command) in [
        (
            Family::FortiOs,
            "diagnose fdsm image-download 07006000FIMG0024206009",
        ),
        (Family::FortiOs, "diagnose fdsm upgrade"),
        (
            Family::PanOs,
            "request system software download version 10.2.18-h9",
        ),
        (
            Family::PanOs,
            "request system software install version 10.2.18-h9",
        ),
        (
            Family::PanOs,
            "request system software info preferred install",
        ),
    ] {
        assert!(
            super::super::platform_allows(f, command).is_err(),
            "{command}"
        );
    }
    assert!(chat_takes(Family::FortiOs, "diagnose fdsm upgrade").is_err());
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
        "diagnose example list",
        "ssid : FIXTURE\n  passphrase       : fixture-not-a-key one\r\n psk=fixture-not-a-key\nmem: 40\n",
    );
    assert!(!said.contains("fixture-not-a-key"), "{said}");
    assert!(
        said.contains("ssid : FIXTURE") && said.contains("mem: 40"),
        "{said}"
    );
}

// The log's two forms, with an invented value: a field run into its value,
// and a line's words quoted one by one.
#[test]
fn the_configuration_error_log_s_secrets_are_removed() {
    let said = without_labelled_secrets(
        "diagnose debug config-error-log read",
        ">>> node_check_object fail! for psksecret fixture-not-a-key\n>>> \"set\" \"password\" \"ENC\" \"fixture-not-a-key\" @ root.system.admin:value parse error\n>>> \"set\" \"interface\" \"port9\" @ root.firewall.policy.1:value parse error\n",
    );
    assert!(!said.contains("fixture-not-a-key"), "{said}");
    assert!(
        said.contains("\"port9\" @ root.firewall.policy.1"),
        "{said}"
    );
}

// A refusal names what would run, not the lists of another reader.
#[test]
fn a_refusal_tells_the_chat_what_runs() {
    let sniffer = chat_takes(
        Family::FortiOs,
        "diagnose sniffer packet any 'host 192.0.2.1' 6 20",
    )
    .unwrap_err();
    assert!(
        sniffer.contains("<level 1 or 4> <count 1-100>"),
        "{sniffer}"
    );
    let reload = chat_takes(Family::CiscoIos, "reload").unwrap_err();
    assert!(
        reload.contains("Whatever only reads or measures runs at once")
            && !reload.contains("Only read-only commands"),
        "{reload}"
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

/// The help key inside a line: the device answers it where it stands, and
/// what is typed after it joins the words before it and runs. `ki?ll` is a
/// word no list knows, and `kill` is what the device is left with.
#[test]
fn a_help_key_anywhere_but_at_the_very_end_is_refused() {
    for command in [
        "diagnose sys ki?ll 11 123",
        "diagnose sys ?kill 11 123",
        "diagnose sys session ? clear",
        "diagnose sys session ?clear",
        "diag sys ki? ll 11",
        "show ip? route",
        "show ip?",
        "show ? ip route",
        "show ip ? | include x",
        "show running-config | include a?b",
        "show ip ??",
        "get system ? status",
    ] {
        for f in [Family::FortiOs, Family::CiscoIos, Family::Junos] {
            assert!(chat_takes(f, command).is_err(), "{command}");
            assert!(allows(f, command).is_err(), "{command}");
        }
        assert!(super::precheck(command).is_err(), "{command}");
        assert!(super::super::precheck(command).is_err(), "{command}");
        assert!(!allowlist::verdict(command).is_ok(), "{command}");
    }
    // At the very end, after a space, it is the device's help as before.
    assert!(chat_takes(Family::FortiOs, "diagnose sys ?").is_ok());
    assert!(chat_takes(Family::CiscoIos, "show ip ?").is_ok());
    assert!(chat_takes(Family::CiscoIos, "?").is_ok());
}

#[test]
fn a_diagnose_verb_written_into_its_word_is_refused() {
    for c in [
        "diagnose npu np7 setreg 0 0x1 0x2",
        "diagnose sys x clearstats",
    ] {
        assert!(super::precheck(c).is_err(), "{c} ran");
    }
    assert!(super::precheck("diagnose npu np7 port-list").is_ok());
}

/// A device met for the first time is sent no login: its key waits in the
/// window, with the one it showed, and once the person approves it there the
/// same read goes through. An assistant is told who approves it. The
/// person's own session remembers the key as `ssh` does.
#[tokio::test]
async fn an_assistant_sends_no_login_to_a_device_whose_key_nobody_approved() {
    use crate::mcp::{run_show, Activity, Host, Source};
    let dev = FakeDevice::start().await;
    let key = crate::mcp::fake_keys::forget("127.0.0.1", dev.port);
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    *state.open_project.lock().unwrap() = Some("p1".into());
    let emit = |_: &Activity| {};
    let emit_change = |_: &crate::mcp::changes::model::Change| {};
    let host = |source| Host {
        state: &state,
        templates: None,
        ssh_port: dev.port,
        emit: &emit,
        changes: None,
        emit_change: &emit_change,
        source,
        app: None,
    };
    let chat = || Source::Chat {
        provider: "test".into(),
        model: "m".into(),
    };
    let ask = serde_json::json!({ "target": "SW1", "command": "show version" });
    let kept = || crate::db::all_host_keys(&state.db.lock().unwrap(), "p1").unwrap();

    for _ in 0..2 {
        let why = run_show(&host(chat()), "p1", &ask)
            .await
            .result
            .unwrap_err();
        assert!(why.contains("approves its SSH host key first"), "{why}");
    }
    assert!(dev.logins_offered().is_empty(), "no login was sent");
    assert!(dev.asked().is_empty());
    assert!(kept().is_empty());

    crate::api_certificates::approve_waiting_for_tests(
        &state,
        "p1",
        "ssh",
        "127.0.0.1",
        dev.port,
        &key,
    );
    let said = run_show(&host(chat()), "p1", &ask).await.result;
    assert!(said.is_ok(), "{said:?}");
    assert_eq!(kept(), [(format!("127.0.0.1:{}", dev.port), key)]);

    // Nor does a read the person starts themselves.
    let other = FakeDevice::start().await;
    crate::mcp::fake_keys::forget("127.0.0.1", other.port);
    let by_hand = Host {
        ssh_port: other.port,
        ..host(Source::Operator)
    };
    let why = run_show(&by_hand, "p1", &ask).await.result.unwrap_err();
    assert!(why.contains("approves its SSH host key first"), "{why}");
    assert!(other.logins_offered().is_empty(), "no login was sent");
}
