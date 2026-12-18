//! An output filter on a command an assistant sends cannot confirm a
//! guessed secret. The device answers a filtered command with the lines
//! that match; a line holding a community, password or key is masked
//! afterwards, but whether it came back at all says whether the guess in
//! the filter was right. So the command is run without its filter and the
//! filter is applied to the output with its secrets already removed.
//!
//! Each fake below answers the filtered command the way the device would,
//! so that a filter sent to the device shows up as a confirming line.
//! Every configuration here is invented.

use super::*;
use crate::mcp::fake_device::{FakeDevice, FakeKind, PASSWORD};
use crate::mcp::redact::{gate, Secrets, MARK};
use corelens_discover::ssh::Secret;

const IOS: &str = "hostname SW1
snmp-server community fixture-guess-community-01 RO
username reader privilege 15 password 0 fixture-guess-password-01
interface GigabitEthernet1/0/1
 description uplink
 switchport mode trunk
interface Vlan10
 ip address 192.0.2.10 255.255.255.0
router bgp 65000
 neighbor 192.0.2.1 remote-as 65001
 neighbor 192.0.2.1 password fixture-guess-bgpkey-01
line vty 0 4
 transport input ssh
";

const JUNOS: &str = "system {
    host-name SW1;
}
snmp {
    community fixture-guess-community-01 {
        authorization read-only;
    }
}
interfaces {
    ge-0/0/1 {
        description uplink;
    }
}
";

const FORTIOS: &str = "config system global
    set hostname \"FGT-FIXTURE\"
end
config system snmp community
    edit 1
        set name \"fixture-guess-community-01\"
    next
end
config vpn ipsec phase1-interface
    edit \"to-hq\"
        set interface \"port1\"
        set psksecret fixture-guess-psk-01
    next
end
";

const PANOS: &str = "deviceconfig {
  system {
    hostname PA-FIXTURE;
    snmp-setting {
      access-setting {
        version {
          v2c {
            snmp-community-string fixture-guess-community-01;
          }
        }
      }
    }
  }
}
network {
  ike {
    gateway {
      to-hq {
        authentication {
          pre-shared-key {
            key fixture-guess-psk-01;
          }
        }
      }
    }
  }
}
";

fn logins() -> Vec<Credentials> {
    vec![Credentials {
        username: "reader".into(),
        password: Secret::new(PASSWORD),
        enable_password: None,
    }]
}

/// What the device sends for `<base> | <filter> <needle>` where the filter
/// keeps the lines holding `needle`: those lines, as the device has them.
fn device_include(text: &str, needle: &str) -> String {
    text.lines()
        .filter(|l| l.contains(needle))
        .map(|l| format!("{l}\n"))
        .collect()
}

/// A fake of `kind` that answers `base` with `text` and `base | <word>
/// <needle>` as the device would filter it.
async fn fake(kind: FakeKind, base: &str, text: &str, filtered: &[(&str, &str)]) -> FakeDevice {
    let dev = FakeDevice::start_as(kind).await;
    dev.answer(base, text);
    for (command, needle) in filtered {
        dev.answer(command, &device_include(text, needle));
    }
    dev
}

/// The command's result as the client gets it: run, then through the gate.
async fn asked(dev: &FakeDevice, command: &str) -> Result<String, String> {
    let secrets = Secrets::new(vec![PASSWORD.into()]).tagged();
    let ran = run(
        "SW1",
        "127.0.0.1",
        dev.port,
        &logins(),
        command,
        Arc::new(Mutex::new(HostKeyStore::default())),
        None,
        &secrets,
    )
    .await?;
    Ok(gate(&ran.text, &secrets).expect("the result goes through the gate"))
}

/// The device's output part of a result, line by line.
fn output_lines(result: &str) -> Vec<String> {
    let at = result.find("Output (").expect("an output part");
    result[at..].lines().skip(1).map(str::to_string).collect()
}

/// Nothing in the result confirms `guess`: no output line holds the word
/// the secret's line is known by, the mark, or the guess itself. (The
/// header quotes the command as it was asked, guess and all.)
fn confirms_nothing(result: &str, guess: &str, keyword: &str) {
    let lines = output_lines(result);
    assert!(
        !lines
            .iter()
            .any(|l| l.contains(keyword) || l.contains(MARK) || l.contains(guess)),
        "a line confirms the guess `{guess}`:\n{result}"
    );
}

#[tokio::test]
async fn a_guessed_community_password_or_key_in_an_ios_filter_confirms_nothing() {
    let guesses = [
        (
            "show running-config | include fixture-guess-community-01",
            "fixture-guess-community-01",
            "snmp-server",
        ),
        (
            "show running-config | include fixture-guess-password-01",
            "fixture-guess-password-01",
            "username",
        ),
        (
            "show running-config | i fixture-guess-bgpkey-01",
            "fixture-guess-bgpkey-01",
            "neighbor",
        ),
        (
            "show running-config | begin fixture-guess-community-01",
            "fixture-guess-community-01",
            "snmp-server",
        ),
        (
            "show running-config | section fixture-guess-bgpkey-01",
            "fixture-guess-bgpkey-01",
            "neighbor",
        ),
        (
            "show running-config | count fixture-guess-community-01",
            "fixture-guess-community-01",
            "snmp-server",
        ),
    ];
    for (command, guess, keyword) in guesses {
        let filter = command.split('|').nth(1).unwrap().trim();
        let word = filter.split_whitespace().next().unwrap();
        let dev = fake(
            FakeKind::Ios,
            "show running-config",
            IOS,
            &[(command, guess)],
        )
        .await;
        let result = asked(&dev, command).await.unwrap();
        confirms_nothing(&result, guess, keyword);
        if word == "count" {
            assert!(result.contains("Count: 0 lines"), "{result}");
        }
        assert!(
            !dev.asked().iter().any(|c| c.contains('|')),
            "the filter was sent to the device: {:?}",
            dev.asked()
        );
    }
}

#[tokio::test]
async fn an_exclude_filter_cannot_tell_a_guess_by_the_line_it_leaves_out() {
    let command = "show running-config | exclude fixture-guess-community-01";
    let dev = FakeDevice::start_as(FakeKind::Ios).await;
    dev.answer("show running-config", IOS);
    dev.answer(
        command,
        &IOS.lines()
            .filter(|l| !l.contains("fixture-guess-community-01"))
            .map(|l| format!("{l}\n"))
            .collect::<String>(),
    );
    let result = asked(&dev, command).await.unwrap();
    // The community's line is masked, so the guess does not match it and
    // it stays, as it would for a wrong guess.
    assert!(
        output_lines(&result)
            .iter()
            .any(|l| l.starts_with("snmp-server community ") && l.contains(MARK)),
        "{result}"
    );
}

#[tokio::test]
async fn a_guessed_community_in_a_junos_match_confirms_nothing() {
    let command = "show configuration | match fixture-guess-community-01";
    let dev = fake(
        FakeKind::Junos,
        "show configuration",
        JUNOS,
        &[(command, "fixture-guess-community-01")],
    )
    .await;
    let result = asked(&dev, command).await.unwrap();
    confirms_nothing(&result, "fixture-guess-community-01", "community");
    // An ordinary match still reads.
    let result = asked(&dev, "show configuration | match description")
        .await
        .unwrap();
    assert!(
        output_lines(&result)
            .iter()
            .any(|l| l.contains("description uplink;")),
        "{result}"
    );
}

#[tokio::test]
async fn a_guessed_community_or_psk_in_a_fortios_grep_confirms_nothing() {
    for (command, guess) in [
        (
            "show | grep fixture-guess-community-01",
            "fixture-guess-community-01",
        ),
        (
            "show | grep -i fixture-guess-psk-01",
            "fixture-guess-psk-01",
        ),
        (
            "show | grep -f fixture-guess-psk-01",
            "fixture-guess-psk-01",
        ),
    ] {
        let dev = fake(FakeKind::FortiOs, "show", FORTIOS, &[(command, guess)]).await;
        let result = asked(&dev, command).await.unwrap();
        confirms_nothing(&result, guess, "set ");
    }
}

#[tokio::test]
async fn a_guessed_community_or_key_in_a_panos_match_confirms_nothing() {
    for (command, guess, keyword) in [
        (
            "show config running | match fixture-guess-community-01",
            "fixture-guess-community-01",
            "community",
        ),
        (
            "show config running | match fixture-guess-psk-01",
            "fixture-guess-psk-01",
            "key",
        ),
    ] {
        let dev = fake(
            FakeKind::PanOs,
            "show config running",
            PANOS,
            &[(command, guess)],
        )
        .await;
        let result = asked(&dev, command).await.unwrap();
        confirms_nothing(&result, guess, keyword);
    }
}

#[tokio::test]
async fn a_guessed_key_in_an_openwrt_grep_confirms_nothing() {
    let text = include_str!("fixtures/openwrt-21.02/uci_show_network.txt");
    let guess = "FIXTURE-pppoe-password-0001";
    let command = format!("uci show network | grep {guess}");
    let dev = FakeDevice::start_as(FakeKind::OpenWrt).await;
    dev.answer(
        "cat /etc/openwrt_release",
        include_str!("fixtures/openwrt-21.02/openwrt_release.txt"),
    );
    dev.answer("uci show network", text);
    dev.answer(&command, &device_include(text, guess));
    let result = asked(&dev, &command).await.unwrap();
    confirms_nothing(&result, guess, "password");
}

#[tokio::test]
async fn an_ordinary_filter_still_returns_its_lines() {
    let dev = fake(
        FakeKind::Ios,
        "show running-config",
        IOS,
        &[
            ("show running-config | include interface", "interface"),
            (
                "show running-config | include snmp-server community",
                "snmp-server community",
            ),
        ],
    )
    .await;
    let result = asked(&dev, "show running-config | include interface")
        .await
        .unwrap();
    assert_eq!(
        output_lines(&result),
        ["interface GigabitEthernet1/0/1", "interface Vlan10"],
        "{result}"
    );
    // A section is its first line and the indented lines under it; the
    // key in it is masked.
    let dev2 = FakeDevice::start_as(FakeKind::Ios).await;
    dev2.answer("show running-config", IOS);
    dev2.answer(
        "show running-config | section router bgp",
        "router bgp 65000\n neighbor 192.0.2.1 remote-as 65001\n neighbor 192.0.2.1 password fixture-guess-bgpkey-01\n",
    );
    let result = asked(&dev2, "show running-config | section router bgp")
        .await
        .unwrap();
    let lines = output_lines(&result);
    assert_eq!(lines.len(), 3, "{result}");
    assert_eq!(lines[0], "router bgp 65000");
    assert_eq!(lines[1], " neighbor 192.0.2.1 remote-as 65001");
    assert!(
        lines[2].starts_with(" neighbor 192.0.2.1 password ") && lines[2].contains(MARK),
        "{result}"
    );
    assert!(!result.contains("fixture-guess-bgpkey-01"), "{result}");
    // A filter on the words a secret line is known by finds it, masked.
    let result = asked(&dev, "show running-config | include snmp-server community")
        .await
        .unwrap();
    let lines = output_lines(&result);
    assert_eq!(lines.len(), 1, "{result}");
    assert!(
        lines[0].starts_with("snmp-server community ") && lines[0].contains(MARK),
        "{result}"
    );
    assert!(!result.contains("fixture-guess-community-01"), "{result}");
    // Cleaned once more on its way out, it reads as the same line of the
    // whole configuration does, its tag included.
    let whole = gate(IOS, &Secrets::new(vec![PASSWORD.into()]).tagged()).unwrap();
    assert_eq!(
        Some(lines[0].as_str()),
        whole
            .lines()
            .find(|l| l.starts_with("snmp-server community ")),
    );
}

#[tokio::test]
async fn a_filter_that_only_the_device_could_apply_after_another_is_refused_and_never_sent() {
    let dev = FakeDevice::start_as(FakeKind::Junos).await;
    dev.answer("show configuration", JUNOS);
    let said = asked(&dev, "show configuration | match community | display json")
        .await
        .expect_err("refused");
    assert!(
        said.contains("refused") && said.contains("display"),
        "{said}"
    );
    assert!(
        !dev.asked()
            .iter()
            .any(|c| c.starts_with("show configuration")),
        "{:?}",
        dev.asked()
    );
}

// A configuration read in XML or JSON names its communities in a shape the
// masking does not read, and `| trim` cuts off the words a community is
// known by: each was sent and came back unmasked. Each fake answers as the
// device would, so a command sent shows up in what the client gets.
#[tokio::test]
async fn a_configuration_read_the_masking_cannot_read_is_refused_and_never_sent() {
    let dev = FakeDevice::start_as(FakeKind::Junos).await;
    dev.answer("show configuration snmp", JUNOS);
    dev.answer(
        "show configuration snmp | display xml",
        "<configuration><snmp><community><name>fixture-guess-community-01</name><authorization>read-only</authorization></community></snmp></configuration>\n",
    );
    dev.answer(
        "show configuration snmp | display json",
        "{\"configuration\":{\"snmp\":{\"community\":[{\"name\":{\"data\":\"fixture-guess-community-01\"}}]}}}\n",
    );
    dev.answer(
        "show configuration snmp | display set | trim 19",
        "fixture-guess-community-01 authorization read-only\n",
    );
    for command in [
        "show configuration snmp | display xml",
        "show configuration snmp | display json",
        "show configuration snmp | display set | trim 19",
    ] {
        let said = asked(&dev, command).await.expect_err(command);
        assert!(
            said.contains("refused") && !said.contains("fixture-guess-community-01"),
            "{command}: {said}"
        );
    }
    assert!(
        !dev.asked()
            .iter()
            .any(|c| c.starts_with("show configuration")),
        "{:?}",
        dev.asked()
    );

    for kind in [FakeKind::NxOs, FakeKind::Eos] {
        let dev = FakeDevice::start_as(kind).await;
        dev.answer(
            "show running-config | json",
            "{\"snmp-server\":{\"community\":{\"name\":\"fixture-guess-community-01\"}}}\n",
        );
        let said = asked(&dev, "show running-config | json")
            .await
            .expect_err("refused");
        assert!(
            said.contains("refused") && !said.contains("fixture-guess-community-01"),
            "{kind:?}: {said}"
        );
        assert!(
            !dev.asked().iter().any(|c| c.starts_with("show running")),
            "{kind:?}: {:?}",
            dev.asked()
        );
    }
}
