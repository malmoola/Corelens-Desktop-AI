//! Which verify commands a change may send, and how heavy each one is.
//!
//! A verify command runs after the push, in the same privileged session
//! the lines were typed in. It passes only if it clears every one of these,
//! once when the change is planned and the platform is known, and again
//! right before it is sent:
//!
//! - the read-only check every command passes ([`show::precheck`]);
//! - the alias check: its first word is not an alias the running
//!   configuration read for the change defines, nor one the change's own
//!   lines create, since an alias runs whatever it stands for;
//! - a ping or traceroute only in the one form Corelens writes for the
//!   platform, to an IPv4 address, with at most [`MAX_PROBES`] probes and a
//!   timeout of at most [`MAX_WAIT_S`] seconds, and a traceroute only where
//!   its waits on every hop it may try fit the time limit it is given;
//! - anything else, the platform's own list of read verbs
//!   ([`show::platform_allows`]), which the shared read verbs are wider
//!   than: `diagnose` and `test` are reads on some platforms only, and only
//!   some of their forms;
//! - its output filters (`| include`, `| section`, `| count` …) are ones
//!   Corelens can apply itself: the device is sent the read without them,
//!   and they are applied to the reply once its secrets are masked, so a
//!   filter written to a guess at a secret cannot confirm it.
//!
//! A command that passes is rated: a probe sends packets from the device;
//! a read is heavy when the discovery catalog's step for that command says
//! so, and light otherwise. The probe forms are built from each vendor's
//! documentation, like the change procedures, and have not met hardware.

use std::net::Ipv4Addr;
use std::sync::OnceLock;
use std::time::Duration;

use corelens_catalog::{Catalog, Weight};
use corelens_discover::dialect::Family;
use serde::{Deserialize, Serialize};

use super::platform::Platform;
use crate::mcp::show;

/// The most probes a ping or traceroute may send (per hop, for a traceroute).
pub const MAX_PROBES: u32 = 5;
/// The longest a ping or traceroute may wait for each reply, in seconds.
pub const MAX_WAIT_S: u32 = 5;
/// How long a traceroute may wait at most, on every hop it tries: a form
/// that could wait longer is not taken, since one cut off part-way leaves
/// the device busy and every check after it fails.
const TRACEROUTE_LIMIT: Duration = Duration::from_secs(90);
/// Hops a traceroute tries before it gives up. None of the forms sets a
/// limit, and each platform's own is 30.
const TRACEROUTE_HOPS: u32 = 30;
/// What a traceroute's probes times its timeout may come to, per hop.
const TRACEROUTE_PER_HOP_S: u32 = (TRACEROUTE_LIMIT.as_secs() / TRACEROUTE_HOPS as u64) as u32;
/// Time on top of what the probes wait for: the login's prompt, the reply.
const PROBE_SLACK: Duration = Duration::from_secs(10);

/// How heavy a verify command is, as the change dialog shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Rating {
    /// A read the catalog calls light, or one it does not list.
    Light,
    /// A read the catalog calls heavy: a large table, or a long wait.
    Heavy,
    /// A ping or traceroute: packets sent from the device.
    Probe,
}

/// A verify command that may be sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rated {
    /// The command as it is sent.
    pub command: String,
    pub rating: Rating,
    /// Its own time limit, where it is not the session's.
    pub timeout: Option<Duration>,
}

/// Whether `command` may be sent as a verify command to a device
/// identified as `family`, changed as `platform`, whose configuration (and
/// the change's lines) define `aliases`; and how heavy it is.
pub fn vet(
    family: Family,
    platform: Platform,
    command: &str,
    aliases: &[String],
) -> Result<Rated, String> {
    let trimmed = command.trim();
    if platform.family() != family {
        return Err(format!("`{}` was refused: the device was not identified as {}, so its list of reads cannot be applied. Not sent.", show::shown(trimmed), platform.name()));
    }
    show::precheck(trimmed).map_err(|why| format!("{why} Not sent."))?;
    let lower = trimmed.to_ascii_lowercase();
    let first = lower.split_whitespace().next().unwrap_or("");
    if aliases.iter().any(|a| a == first) {
        return Err(format!(
            "`{trimmed}` was refused: `{first}` is an alias on this device, in its configuration or in the lines of this change, so what it would run cannot be told from the command. Not sent."
        ));
    }
    if let Some(probe) = probe_kind(&lower) {
        return vet_probe(platform, probe, trimmed);
    }
    show::platform_allows(family, trimmed).map_err(|why| format!("{why} Not sent."))?;
    // Its filters are applied by Corelens, not by the device: one that
    // cannot be is refused now, rather than after the push.
    crate::mcp::filter::split(trimmed, Some(family)).map_err(|why| format!("{why} Not sent."))?;
    Ok(Rated {
        command: trimmed.to_string(),
        rating: rating_of(platform, &lower),
        timeout: None,
    })
}

/// The aliases defined by `lines` (a running configuration, a change's
/// lines), lower case: IOS `alias <mode> <name> …`, NX-OS `cli alias name
/// <name> …`, AOS-CX `alias <name> …`. The other platforms a change reaches
/// have none that a read verb could be.
pub fn aliases<'a>(platform: Platform, lines: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in lines {
        let lower = line.trim().to_ascii_lowercase();
        let words: Vec<&str> = lower.split_whitespace().collect();
        let name = match (platform, words.as_slice()) {
            (Platform::CiscoIos, ["alias", _mode, name, ..]) => *name,
            (Platform::CiscoNxOs, ["cli", "alias", "name", name, ..]) => *name,
            (Platform::ArubaOsCx | Platform::AristaEos, ["alias", name, ..]) => *name,
            // IOS XR: `alias <name> <command>`.
            (Platform::CiscoIosXr, ["alias", name, ..]) => *name,
            (Platform::CiscoAsa, ["command-alias", _mode, name, ..]) => *name,
            _ => continue,
        };
        if !out.iter().any(|a| a == name) {
            out.push(name.to_string());
        }
    }
    out
}

/// [`aliases`] that a line typed in configuration mode runs: IOS and ASA
/// expand an alias only in the mode it was made for, and an `exec` one is
/// for the privileged prompt.
pub fn configuration_aliases<'a>(
    platform: Platform,
    lines: impl IntoIterator<Item = &'a str>,
) -> Vec<String> {
    aliases(
        platform,
        lines.into_iter().filter(|l| {
            let mode = l.split_whitespace().nth(1).unwrap_or("");
            !(matches!(platform, Platform::CiscoIos | Platform::CiscoAsa)
                && mode.eq_ignore_ascii_case("exec"))
        }),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Probe {
    Ping,
    Traceroute,
}

impl Probe {
    fn word(self) -> &'static str {
        match self {
            Probe::Ping => "ping",
            Probe::Traceroute => "traceroute",
        }
    }
}

/// A ping or traceroute, however it is spelled on the platform.
fn probe_kind(lower: &str) -> Option<Probe> {
    let mut words = lower.split_whitespace();
    let first = words.next()?;
    let verb = if first == "execute" {
        words.next()?
    } else {
        first
    };
    match verb {
        "ping" | "ping6" => Some(Probe::Ping),
        "traceroute" | "traceroute6" | "tracert" => Some(Probe::Traceroute),
        _ => None,
    }
}

/// The one form Corelens writes a probe in on each platform, or `None`
/// where no single command carries both a probe count and a timeout
/// (FortiOS sets them with a command of its own; NX-OS's traceroute takes
/// neither; Junos's traceroute and PAN-OS's commands are not written here).
fn render(
    platform: Platform,
    probe: Probe,
    address: Ipv4Addr,
    count: u32,
    wait_s: u32,
) -> Option<String> {
    Some(match (platform, probe) {
        (Platform::CiscoIos, Probe::Ping) => {
            format!("ping {address} repeat {count} timeout {wait_s}")
        }
        (Platform::CiscoIos, Probe::Traceroute) => {
            format!("traceroute {address} numeric timeout {wait_s} probe {count}")
        }
        (Platform::CiscoNxOs, Probe::Ping) => {
            format!("ping {address} count {count} timeout {wait_s}")
        }
        (Platform::ArubaOsCx, Probe::Ping) => {
            format!("ping {address} repetitions {count} timeout {wait_s}")
        }
        (Platform::ArubaOsCx, Probe::Traceroute) => {
            format!("traceroute {address} probes {count} timeout {wait_s}")
        }
        (Platform::Junos, Probe::Ping) => format!("ping {address} count {count} wait {wait_s}"),
        (Platform::CiscoIosXr, Probe::Ping) => {
            format!("ping {address} count {count} timeout {wait_s}")
        }
        (Platform::CiscoAsa, Probe::Ping) => {
            format!("ping {address} repeat {count} timeout {wait_s}")
        }
        _ => return None,
    })
}

/// The form Corelens writes, as an example for a refusal: for a
/// traceroute, the most probes whose waits fit its limit.
fn example(platform: Platform, probe: Probe) -> Option<String> {
    let (count, wait_s) = match probe {
        Probe::Ping => (MAX_PROBES, 2),
        Probe::Traceroute => {
            let count = MAX_PROBES.min(TRACEROUTE_PER_HOP_S);
            (count, TRACEROUTE_PER_HOP_S / count)
        }
    };
    render(platform, probe, Ipv4Addr::new(192, 0, 2, 1), count, wait_s)
}

fn vet_probe(platform: Platform, probe: Probe, trimmed: &str) -> Result<Rated, String> {
    let word = probe.word();
    let Some(form) = example(platform, probe) else {
        return Err(format!("`{trimmed}` was refused: on {} Corelens runs no {word} as a check, since no single command there sets both how many probes are sent and how long each waits. Not sent.", platform.name()));
    };
    let limits = match probe {
        Probe::Ping => format!("at most {MAX_PROBES} probes and a timeout of at most {MAX_WAIT_S} seconds"),
        Probe::Traceroute => format!("its probes times its timeout at most {TRACEROUTE_PER_HOP_S} seconds, since it waits on each of up to {TRACEROUTE_HOPS} hops in turn"),
    };
    let refused = || {
        format!("`{trimmed}` was refused: on {} a {word} is run as a check only as Corelens writes it, to an IPv4 address, with {limits}: `{form}`. Not sent.", platform.name())
    };
    let typed = trimmed
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    let address = typed
        .split_whitespace()
        .nth(1)
        .and_then(|w| w.parse::<Ipv4Addr>().ok())
        .ok_or_else(refused)?;
    if address.is_unspecified() || address.is_broadcast() || address.is_multicast() {
        return Err(format!("`{trimmed}` was refused: a {word} is sent to one device's address, not to {address}. Not sent."));
    }
    for count in 1..=MAX_PROBES {
        for wait_s in 1..=MAX_WAIT_S {
            let Some(rendered) = render(platform, probe, address, count, wait_s) else {
                continue;
            };
            if rendered == typed {
                let waits = Duration::from_secs(u64::from(count * wait_s));
                // The longest it can wait, so its own limit never cuts it off.
                let worst = match probe {
                    Probe::Ping => waits,
                    Probe::Traceroute if count * wait_s > TRACEROUTE_PER_HOP_S => {
                        return Err(refused())
                    }
                    Probe::Traceroute => waits * TRACEROUTE_HOPS,
                };
                return Ok(Rated {
                    command: rendered,
                    rating: Rating::Probe,
                    timeout: Some(worst + PROBE_SLACK),
                });
            }
        }
    }
    Err(refused())
}

/// The discovery catalog of each platform a change reaches, as shipped.
fn catalog(platform: Platform) -> Option<&'static Catalog> {
    static CATALOGS: OnceLock<Vec<(Platform, Catalog)>> = OnceLock::new();
    CATALOGS
        .get_or_init(|| {
            [
                (
                    Platform::CiscoIos,
                    include_str!("../../../../resources/catalog/cisco_ios.yaml"),
                ),
                (
                    Platform::CiscoNxOs,
                    include_str!("../../../../resources/catalog/cisco_nxos.yaml"),
                ),
                (
                    Platform::ArubaOsCx,
                    include_str!("../../../../resources/catalog/aoscx.yaml"),
                ),
                (
                    Platform::Junos,
                    include_str!("../../../../resources/catalog/juniper_junos.yaml"),
                ),
                (
                    Platform::FortiOs,
                    include_str!("../../../../resources/catalog/fortios.yaml"),
                ),
                (
                    Platform::PanOs,
                    include_str!("../../../../resources/catalog/panos.yaml"),
                ),
                (
                    Platform::AristaEos,
                    include_str!("../../../../resources/catalog/arista_eos.yaml"),
                ),
                (
                    Platform::CiscoIosXr,
                    include_str!("../../../../resources/catalog/cisco_iosxr.yaml"),
                ),
                (
                    Platform::CiscoAsa,
                    include_str!("../../../../resources/catalog/cisco_asa.yaml"),
                ),
            ]
            .into_iter()
            .filter_map(|(p, text)| corelens_catalog::load_str(text).ok().map(|c| (p, c)))
            .collect()
        })
        .iter()
        .find(|(p, _)| *p == platform)
        .map(|(_, c)| c)
}

/// The discovery catalog of `platform`, as shipped.
pub(crate) fn catalog_of(platform: Platform) -> Option<&'static Catalog> {
    catalog(platform)
}

/// The shipped catalog a collection run names a device's platform by
/// (`cisco_ios`, `juniper_junos`), where it is one a change reaches.
pub(crate) fn catalog_of_os(os: Option<&str>) -> Option<&'static Catalog> {
    let os = os?;
    Platform::ALL
        .iter()
        .filter_map(|p| catalog(*p))
        .find(|c| c.os == os)
}

/// Heavy when a catalog step for the same command (its `{…}` parts any one
/// word, a pipe's filter left aside) says so; light otherwise.
fn rating_of(platform: Platform, lower: &str) -> Rating {
    let asked: Vec<&str> = lower
        .split('|')
        .next()
        .unwrap_or("")
        .split_whitespace()
        .collect();
    let same = |cmd: &str| {
        let step: Vec<String> = cmd
            .split_whitespace()
            .map(str::to_ascii_lowercase)
            .collect();
        step.len() == asked.len()
            && step
                .iter()
                .zip(&asked)
                .all(|(s, a)| (s.starts_with('{') && s.ends_with('}')) || s == a)
    };
    let heavy = catalog(platform).is_some_and(|c| {
        c.commands
            .iter()
            .chain(&c.live_path)
            .any(|step| step.weight() == Weight::Heavy && same(&step.cmd))
    });
    if heavy {
        Rating::Heavy
    } else {
        Rating::Light
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every platform, with the family its version text is read as.
    fn all() -> Vec<(Family, Platform)> {
        Platform::ALL.iter().map(|p| (p.family(), *p)).collect()
    }

    // Each passes the read verbs every platform shares, and none is a read.
    #[test]
    fn what_writes_or_crashes_is_refused_on_every_platform() {
        for command in ["diagnose sys kill 11 1", "test crash", "diagnose sniffer packet any", "diagnose debug enable", "test security-policy-match from trust to untrust source 192.0.2.1 destination 198.51.100.1 protocol 6 destination-port 443", "execute ping 192.0.2.1"] {
            for (family, platform) in all() {
                let said = vet(family, platform, command, &[]).expect_err(&format!("{command} on {platform:?}"));
                assert!(said.contains("refused") && said.contains("Not sent"), "{command} on {platform:?}: {said}");
            }
        }
    }

    #[test]
    fn fortios_refuses_a_diagnose_off_its_read_list_and_takes_one_on_it() {
        // A read the collector's allowlist passes, but not on this list.
        let said = vet(
            Family::FortiOs,
            Platform::FortiOs,
            "diagnose sys vd list",
            &[],
        )
        .unwrap_err();
        assert!(said.contains("read-only diagnose commands"), "{said}");
        // One that acts on the device never reaches the list at all.
        let said = vet(
            Family::FortiOs,
            Platform::FortiOs,
            "diagnose sys kill 11 1",
            &[],
        )
        .unwrap_err();
        assert!(
            said.contains("\"kill\" in a diagnose command acts on the device"),
            "{said}"
        );
        let ok = vet(
            Family::FortiOs,
            Platform::FortiOs,
            "diagnose sys ha status",
            &[],
        )
        .unwrap();
        assert_eq!(ok.command, "diagnose sys ha status");
        assert!(vet(Family::FortiOs, Platform::FortiOs, "get system status", &[]).is_ok());
    }

    // A verify read's reply is masked as text before anything is kept. A
    // configuration read in XML or JSON, or cut by `| trim`, came back in
    // a shape the masking does not know and was kept unmasked; a path or a
    // `where` naming a secret by value confirmed a guess by whether it
    // printed anything.
    #[test]
    fn a_verify_read_the_masking_cannot_read_or_that_names_a_secret_is_refused() {
        for (family, platform, command) in [
            (Family::Junos, Platform::Junos, "show configuration snmp | display xml"),
            (Family::Junos, Platform::Junos, "show configuration | display json"),
            (Family::Junos, Platform::Junos, "show configuration snmp | display set | trim 19"),
            (Family::Junos, Platform::Junos, "show configuration snmp community fixture-comm-77"),
            (Family::Junos, Platform::Junos, "show conf snmp comm fixture-comm-77"),
            (Family::Junos, Platform::Junos, "show configuration system login user reader authentication encrypted-password fixture-hash"),
            (Family::Junos, Platform::Junos, "show configuration security ike policy P1 pre-shared-key ascii-text fixture-psk"),
            (Family::CiscoNxOs, Platform::CiscoNxOs, "show running-config | json"),
            (Family::CiscoNxOs, Platform::CiscoNxOs, "show snmp community | json"),
            (Family::AristaEos, Platform::AristaEos, "show running-config | json"),
            (Family::AristaEos, Platform::AristaEos, "show snmp community | json"),
        ] {
            let said = vet(family, platform, command, &[]).expect_err(command);
            assert!(said.contains("refused") && said.contains("Not sent"), "{command}: {said}");
        }
        // The hierarchies themselves still read.
        for (family, platform, command) in [
            (Family::Junos, Platform::Junos, "show configuration snmp"),
            (
                Family::Junos,
                Platform::Junos,
                "show configuration snmp community",
            ),
            (
                Family::Junos,
                Platform::Junos,
                "show configuration system login user reader authentication",
            ),
            (
                Family::Junos,
                Platform::Junos,
                "show configuration security ike policy P1 pre-shared-key",
            ),
            (
                Family::Junos,
                Platform::Junos,
                "show configuration policy-options community BLUE",
            ),
            (
                Family::Junos,
                Platform::Junos,
                "show configuration snmp | display set",
            ),
        ] {
            assert!(
                vet(family, platform, command, &[]).is_ok(),
                "{command}: {:?}",
                vet(family, platform, command, &[])
            );
        }
    }

    #[test]
    fn panos_refuses_a_test_command_as_a_check() {
        let said = vet(Family::PanOs, Platform::PanOs, "test security-policy-match from trust to untrust source 192.0.2.1 destination 198.51.100.1 protocol 6 destination-port 443", &[]).unwrap_err();
        assert!(said.contains("only `show …` commands"), "{said}");
        assert!(vet(Family::PanOs, Platform::PanOs, "show session all", &[]).is_ok());
    }

    #[test]
    fn the_show_commands_a_check_reads_with_still_pass() {
        for (family, platform, command) in [
            (
                Family::CiscoIos,
                Platform::CiscoIos,
                "show interfaces status",
            ),
            (
                Family::CiscoIos,
                Platform::CiscoIos,
                "show interfaces Gi1/0/24 switchport",
            ),
            (
                Family::CiscoIos,
                Platform::CiscoIos,
                "show running-config | section interface",
            ),
            (
                Family::CiscoNxOs,
                Platform::CiscoNxOs,
                "show interface Eth1/1 status",
            ),
            (
                Family::ArubaOsCx,
                Platform::ArubaOsCx,
                "show interface 1/1/1",
            ),
            (
                Family::Junos,
                Platform::Junos,
                "show interfaces ge-0/0/5 terse",
            ),
            (Family::FortiOs, Platform::FortiOs, "show system interface"),
            (Family::PanOs, Platform::PanOs, "show interface all"),
            (
                Family::AristaEos,
                Platform::AristaEos,
                "show interfaces Ethernet5 status",
            ),
            (
                Family::AristaEos,
                Platform::AristaEos,
                "show lldp neighbors detail",
            ),
        ] {
            let rated =
                vet(family, platform, command, &[]).unwrap_or_else(|e| panic!("{command}: {e}"));
            assert_eq!(rated.command, command);
            assert!(rated.timeout.is_none(), "{command}");
            assert_ne!(rated.rating, Rating::Probe, "{command}");
        }
    }

    // Its filters are applied by Corelens to the masked reply; a form the
    // device would have to apply after a filter cannot be, and is refused
    // when the change is planned.
    #[test]
    fn a_verify_read_whose_filters_corelens_cannot_apply_is_refused() {
        let said = vet(
            Family::CiscoNxOs,
            Platform::CiscoNxOs,
            "show running-config | include snmp | json",
            &[],
        )
        .unwrap_err();
        assert!(
            said.contains("Not sent") && said.contains("filters"),
            "{said}"
        );
        assert!(vet(
            Family::CiscoNxOs,
            Platform::CiscoNxOs,
            "show running-config | include snmp",
            &[],
        )
        .is_ok());
    }

    #[test]
    fn what_was_already_refused_stays_refused() {
        for command in [
            "show run | redirect flash:x",
            "show running-config | append flash:x",
            "show tech-support",
            "configure terminal",
            "show version; reload",
            "debug ip packet",
        ] {
            assert!(
                vet(Family::CiscoIos, Platform::CiscoIos, command, &[]).is_err(),
                "{command}"
            );
        }
    }

    #[test]
    fn a_read_is_rated_from_its_catalog_step() {
        assert_eq!(
            vet(Family::CiscoIos, Platform::CiscoIos, "show interfaces", &[])
                .unwrap()
                .rating,
            Rating::Heavy
        );
        assert_eq!(
            vet(
                Family::CiscoIos,
                Platform::CiscoIos,
                "show ip arp | include Vlan10",
                &[]
            )
            .unwrap()
            .rating,
            Rating::Heavy
        );
        // A `{vrf}` in the step is any one word.
        assert_eq!(
            vet(
                Family::CiscoIos,
                Platform::CiscoIos,
                "show ip arp vrf BLUE",
                &[]
            )
            .unwrap()
            .rating,
            Rating::Heavy
        );
        assert_eq!(
            vet(
                Family::CiscoIos,
                Platform::CiscoIos,
                "show interfaces status",
                &[]
            )
            .unwrap()
            .rating,
            Rating::Light
        );
        // Not in the catalog at all.
        assert_eq!(
            vet(Family::CiscoIos, Platform::CiscoIos, "show clock", &[])
                .unwrap()
                .rating,
            Rating::Light
        );
    }

    #[test]
    fn every_platforms_catalog_is_read() {
        for (_, platform) in all() {
            assert!(
                catalog(platform).is_some_and(|c| !c.commands.is_empty()),
                "{platform:?}"
            );
        }
    }

    #[test]
    fn an_alias_in_the_configuration_or_the_change_is_refused() {
        let running = "hostname SW1\nalias exec show reload\nalias exec sib show ip interface brief\ninterface Vlan10\n";
        let found = aliases(Platform::CiscoIos, running.lines());
        assert_eq!(found, ["show", "sib"]);
        let said = vet(
            Family::CiscoIos,
            Platform::CiscoIos,
            "show interfaces status",
            &found,
        )
        .unwrap_err();
        assert!(said.contains("`show` is an alias"), "{said}");
        // What the change itself creates counts as well.
        let created = aliases(
            Platform::CiscoIos,
            [
                "interface Gi1/0/24",
                " description X",
                "alias exec ping reload",
            ],
        );
        assert!(vet(
            Family::CiscoIos,
            Platform::CiscoIos,
            "ping 192.0.2.1 repeat 5 timeout 2",
            &created
        )
        .unwrap_err()
        .contains("alias"));
        // Each platform's own spelling.
        assert_eq!(
            aliases(Platform::CiscoNxOs, ["cli alias name show reload"]),
            ["show"]
        );
        assert_eq!(
            aliases(Platform::ArubaOsCx, ["alias SHOW reload"]),
            ["show"]
        );
        assert!(aliases(Platform::Junos, ["set system host-name SW1"]).is_empty());
        // An alias that is not the first word is no matter.
        assert!(vet(
            Family::CiscoIos,
            Platform::CiscoIos,
            "show ip interface brief",
            &["sib".into()]
        )
        .is_ok());
    }

    #[test]
    fn a_ping_is_taken_only_as_corelens_writes_it() {
        let ok = vet(
            Family::CiscoIos,
            Platform::CiscoIos,
            "ping 192.0.2.1 repeat 5 timeout 2",
            &[],
        )
        .unwrap();
        assert_eq!(
            (ok.rating, ok.command.as_str()),
            (Rating::Probe, "ping 192.0.2.1 repeat 5 timeout 2")
        );
        assert_eq!(ok.timeout, Some(Duration::from_secs(5 * 2 + 10)));
        // Spaces between the words are not the form; what is sent is the form.
        assert_eq!(
            vet(
                Family::CiscoIos,
                Platform::CiscoIos,
                "  ping 192.0.2.1  repeat 3 timeout 1",
                &[]
            )
            .unwrap()
            .command,
            "ping 192.0.2.1 repeat 3 timeout 1"
        );
        for (family, platform, command) in [
            (
                Family::CiscoNxOs,
                Platform::CiscoNxOs,
                "ping 192.0.2.1 count 5 timeout 2",
            ),
            (
                Family::ArubaOsCx,
                Platform::ArubaOsCx,
                "ping 192.0.2.1 repetitions 5 timeout 2",
            ),
            (
                Family::Junos,
                Platform::Junos,
                "ping 192.0.2.1 count 5 wait 2",
            ),
            (
                Family::CiscoIos,
                Platform::CiscoIos,
                "traceroute 192.0.2.1 numeric timeout 1 probe 3",
            ),
            (
                Family::ArubaOsCx,
                Platform::ArubaOsCx,
                "traceroute 192.0.2.1 probes 3 timeout 1",
            ),
        ] {
            let rated =
                vet(family, platform, command, &[]).unwrap_or_else(|e| panic!("{command}: {e}"));
            assert_eq!(rated.rating, Rating::Probe, "{command}");
            assert!(
                rated
                    .timeout
                    .is_some_and(|t| t <= TRACEROUTE_LIMIT + PROBE_SLACK),
                "{command}"
            );
        }
    }

    #[test]
    fn a_ping_in_any_other_form_is_refused() {
        for command in [
            "ping 192.0.2.1",
            "ping 192.0.2.1 repeat 6 timeout 2",
            "ping 192.0.2.1 repeat 100000 timeout 2",
            "ping 192.0.2.1 repeat 5 timeout 0",
            "ping 192.0.2.1 repeat 5 timeout 6",
            "ping 192.0.2.1 repeat 5",
            "ping 192.0.2.1 timeout 2 repeat 5",
            "ping 192.0.2.1 repeat 5 timeout 2 size 18024",
            "ping core.example.test repeat 5 timeout 2",
            "ping 2001:db8::1 repeat 5 timeout 2",
            "ping 192.0.2.01 repeat 5 timeout 2",
            "ping vrf BLUE 192.0.2.1 repeat 5 timeout 2",
            "ping 255.255.255.255 repeat 5 timeout 2",
            "ping 224.0.0.1 repeat 5 timeout 2",
            "traceroute 192.0.2.1",
        ] {
            let said = vet(Family::CiscoIos, Platform::CiscoIos, command, &[]).expect_err(command);
            assert!(
                said.contains("refused") && said.contains("Not sent"),
                "{command}: {said}"
            );
        }
        // Another platform's form is not this one's.
        assert!(vet(
            Family::CiscoNxOs,
            Platform::CiscoNxOs,
            "ping 192.0.2.1 repeat 5 timeout 2",
            &[]
        )
        .is_err());
        let said = vet(Family::CiscoIos, Platform::CiscoIos, "ping 192.0.2.1", &[]).unwrap_err();
        assert!(
            said.contains("`ping 192.0.2.1 repeat 5 timeout 2`"),
            "the refusal names the form: {said}"
        );
    }

    #[test]
    fn where_no_command_sets_both_count_and_timeout_no_probe_is_run() {
        for (family, platform, command) in [
            (Family::FortiOs, Platform::FortiOs, "execute ping 192.0.2.1"),
            (
                Family::FortiOs,
                Platform::FortiOs,
                "execute traceroute 192.0.2.1",
            ),
            (Family::PanOs, Platform::PanOs, "ping host 192.0.2.1"),
            (
                Family::CiscoNxOs,
                Platform::CiscoNxOs,
                "traceroute 192.0.2.1",
            ),
            (
                Family::Junos,
                Platform::Junos,
                "traceroute 192.0.2.1 wait 2",
            ),
        ] {
            let said = vet(family, platform, command, &[]).expect_err(command);
            assert!(said.contains("runs no"), "{command}: {said}");
        }
    }

    // A device types a check through its line editor, which acts on what
    // is not text: Ctrl-U clears the line, a backspace or delete takes back
    // a letter, an escape starts a cursor move, a tab completes a word. The
    // lists judged the text, and the device ran what was left after editing.
    #[test]
    fn a_check_the_line_editor_would_turn_into_another_command_is_refused() {
        let back = |n: usize| "\u{8}".repeat(n);
        let cases: Vec<(Family, Platform, String)> = vec![
            (
                Family::CiscoIos,
                Platform::CiscoIos,
                "show \u{15}write memory".into(),
            ),
            (
                Family::CiscoIos,
                Platform::CiscoIos,
                format!("show {}clear ip bgp *", back(5)),
            ),
            (
                Family::CiscoIos,
                Platform::CiscoIos,
                format!("show clock{}reload", "\u{7f}".repeat(10)),
            ),
            (
                Family::CiscoIos,
                Platform::CiscoIos,
                "show clock \u{1b}[D".into(),
            ),
            (Family::CiscoIos, Platform::CiscoIos, "show\tclock".into()),
            // A letter past ASCII is sent as two bytes, and a line that keeps
            // seven bits of each reads `Õ` as `C` and then Ctrl-U.
            (
                Family::CiscoIos,
                Platform::CiscoIos,
                "show clock \u{d5}write memory".into(),
            ),
            (
                Family::CiscoNxOs,
                Platform::CiscoNxOs,
                "show \u{15}copy running-config startup-config".into(),
            ),
            (
                Family::FortiOs,
                Platform::FortiOs,
                format!(
                    "diagnose sys ha status {}diagnose sys kill 11 1",
                    back("diagnose sys ha status ".len())
                ),
            ),
        ];
        for (family, platform, command) in cases {
            let said = vet(family, platform, &command, &[])
                .expect_err(&format!("{command:?} on {platform:?}"));
            assert!(
                said.contains("refused") && said.contains("Not sent"),
                "{command:?}: {said}"
            );
            assert!(
                said.chars().all(|c| (' '..='~').contains(&c)),
                "the refusal names the character rather than carrying it: {said:?}"
            );
        }
    }

    // What follows a `;` was held to no list of its own: not the platform's
    // reads, not the probe forms, not the aliases. NX-OS runs it after the
    // first command.
    #[test]
    fn a_check_that_chains_a_second_command_is_refused() {
        for (family, platform, command, aliases) in [
            (
                Family::CiscoNxOs,
                Platform::CiscoNxOs,
                "show clock ; ping 192.0.2.1 count unlimited",
                Vec::new(),
            ),
            (
                Family::CiscoNxOs,
                Platform::CiscoNxOs,
                "show clock ; test crash",
                Vec::new(),
            ),
            (
                Family::CiscoIos,
                Platform::CiscoIos,
                "show clock;test crash",
                Vec::new(),
            ),
            (
                Family::CiscoNxOs,
                Platform::CiscoNxOs,
                "show clock ; getsave",
                vec!["getsave".to_string()],
            ),
            (
                Family::FortiOs,
                Platform::FortiOs,
                "get system status ; diagnose sys kill 11 1",
                Vec::new(),
            ),
            (
                Family::FortiOs,
                Platform::FortiOs,
                "show system status ; diagnose sys kill 11 1",
                Vec::new(),
            ),
        ] {
            let said = vet(family, platform, command, &aliases).expect_err(command);
            assert!(
                said.contains("refused") && said.contains("Not sent"),
                "{command}: {said}"
            );
        }
    }

    // A traceroute waits on each hop in turn, its probes times its timeout
    // for each of up to 30 hops. A form that can wait longer than the limit
    // Corelens gives it is cut off part-way with the device still busy, and
    // every check after it fails.
    #[test]
    fn a_traceroute_is_taken_only_where_it_finishes_within_its_limit() {
        for (family, platform) in [
            (Family::CiscoIos, Platform::CiscoIos),
            (Family::ArubaOsCx, Platform::ArubaOsCx),
        ] {
            for count in 1..=MAX_PROBES {
                for wait_s in 1..=MAX_WAIT_S {
                    let command = render(
                        platform,
                        Probe::Traceroute,
                        Ipv4Addr::new(192, 0, 2, 1),
                        count,
                        wait_s,
                    )
                    .unwrap();
                    let worst = Duration::from_secs(u64::from(count * wait_s * TRACEROUTE_HOPS));
                    if let Ok(rated) = vet(family, platform, &command, &[]) {
                        assert!(
                            rated.timeout.is_some_and(|t| t > worst),
                            "`{command}` can wait {worst:?} and is given {:?}",
                            rated.timeout
                        );
                    }
                }
            }
        }
        let said = vet(
            Family::CiscoIos,
            Platform::CiscoIos,
            "traceroute 192.0.2.1 numeric timeout 5 probe 5",
            &[],
        )
        .unwrap_err();
        assert!(
            said.contains("`traceroute 192.0.2.1 numeric timeout 1 probe 3`"),
            "the refusal names a form that is taken: {said}"
        );
        let ok = vet(
            Family::CiscoIos,
            Platform::CiscoIos,
            "traceroute 192.0.2.1 numeric timeout 1 probe 3",
            &[],
        )
        .unwrap();
        assert_eq!(
            (ok.rating, ok.timeout),
            (
                Rating::Probe,
                Some(Duration::from_secs(3 * 30) + PROBE_SLACK)
            )
        );
    }

    #[test]
    fn a_platform_the_device_was_not_identified_as_is_refused() {
        for family in [Family::AristaEos, Family::Generic, Family::CiscoNxOs] {
            let said = vet(family, Platform::CiscoIos, "show interfaces status", &[]).unwrap_err();
            assert!(
                said.contains("not identified as Cisco IOS"),
                "{family:?}: {said}"
            );
        }
    }
}
