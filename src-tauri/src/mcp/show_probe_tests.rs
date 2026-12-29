//! A ping or a traceroute from a device, run as a read: only in its
//! bounded form, only with the options the platform's own command has,
//! with a time limit of its own, and never in a form that goes on, sweeps,
//! floods or records or sets a route.
//!
//! The forms are built from each vendor's command reference (Cisco's for
//! IOS, NX-OS and ASA, Arista's for EOS, Juniper's for Junos, HPE Aruba's
//! for AOS-CX and ArubaOS-Switch, Palo Alto's for PAN-OS, Fortinet's for
//! FortiOS), not from a device's answers: none has met hardware. Each fake
//! below answers what it is told to, so what these hold is what is sent
//! and what is refused, not that a device takes the keywords. Every
//! address and name here is invented.

use super::*;
use crate::mcp::fake_device::{FakeDevice, FakeKind, PASSWORD};
use crate::mcp::redact::Secrets;
use corelens_discover::ssh::Secret;

fn logins() -> Vec<Credentials> {
    vec![Credentials {
        username: "reader".into(),
        password: Secret::new(PASSWORD),
        enable_password: None,
    }]
}

async fn asked(dev: &FakeDevice, command: &str) -> Result<String, String> {
    asked_within(dev, command, LIMITS).await
}

async fn asked_within(dev: &FakeDevice, command: &str, limits: Limits) -> Result<String, String> {
    run_as(
        Reader::Listed,
        "SW1",
        "127.0.0.1",
        dev.port,
        &logins(),
        command,
        Arc::new(Mutex::new(HostKeyStore::default())),
        None,
        &Secrets::default(),
        limits,
    )
    .await
    .map(|r| r.text)
}

const FAMILIES: [Family; 9] = [
    Family::CiscoIos,
    Family::CiscoNxOs,
    Family::AristaEos,
    Family::Junos,
    Family::ArubaOsCx,
    Family::ArubaOsSwitch,
    Family::CiscoAsa,
    Family::PanOs,
    Family::FortiOs,
];

/// Each platform's ping and traceroute with every option its form has,
/// as its command reference writes them.
const FULL: [(Family, &str, &str); 9] = [
    (
        Family::CiscoIos,
        "ping vrf BLUE 192.0.2.1 repeat 5 size 1400 timeout 2 source Loopback0",
        "traceroute vrf BLUE 192.0.2.1 numeric timeout 1 probe 3 source Loopback0",
    ),
    (
        Family::CiscoNxOs,
        "ping 192.0.2.1 count 5 packet-size 1400 timeout 2 source 192.0.2.2 vrf management",
        "traceroute 192.0.2.1 vrf management source 192.0.2.2",
    ),
    (
        Family::AristaEos,
        "ping vrf BLUE 192.0.2.1 repeat 5 size 1400 source Loopback0",
        "traceroute vrf BLUE 192.0.2.1 source Loopback0",
    ),
    (
        Family::Junos,
        "ping 192.0.2.1 count 5 size 1400 wait 2 source 192.0.2.2 interface ge-0/0/0.0 routing-instance BLUE",
        "traceroute 192.0.2.1 no-resolve wait 2 source 192.0.2.2 routing-instance BLUE",
    ),
    (
        Family::ArubaOsCx,
        "ping 192.0.2.1 repetitions 5 datagram-size 1400 timeout 2 vrf mgmt source 1/1/1",
        "traceroute 192.0.2.1 probes 3 timeout 1 vrf mgmt source 1/1/1",
    ),
    (
        Family::ArubaOsSwitch,
        "ping 192.0.2.1 repetitions 5 data-size 1400 timeout 2 source 10",
        "traceroute 192.0.2.1 probes 3 timeout 1 source 10",
    ),
    (
        Family::CiscoAsa,
        "ping 192.0.2.1 repeat 5 size 1400 timeout 2",
        "traceroute 192.0.2.1 source 192.0.2.2 numeric timeout 1 probe 3",
    ),
    (
        Family::PanOs,
        "ping count 5 size 1400 source 192.0.2.2 host 192.0.2.1",
        "traceroute source 192.0.2.2 host 192.0.2.1",
    ),
    (
        Family::FortiOs,
        "execute ping 192.0.2.1",
        "execute traceroute core.example.test",
    ),
];

// Built from each vendor's command reference, not from a device.
#[test]
fn each_platform_takes_a_ping_and_a_traceroute_in_its_own_bounded_form() {
    for (family, ping, traceroute) in FULL {
        for command in [ping, traceroute] {
            assert!(
                precheck(command).is_ok(),
                "{command}: {:?}",
                precheck(command)
            );
            assert!(
                platform_allows(family, command).is_ok(),
                "{family:?} {command}: {:?}",
                platform_allows(family, command)
            );
        }
    }
    // The plain form, and a name for a target.
    for (family, command) in [
        (Family::CiscoIos, "ping 192.0.2.1"),
        (Family::CiscoIos, "ping core-sw1.example.test repeat 3"),
        (Family::CiscoIos, "traceroute 192.0.2.1"),
        (Family::CiscoNxOs, "ping 192.0.2.1 vrf management"),
        (Family::Junos, "ping 192.0.2.1 count 3"),
        (Family::Junos, "traceroute 192.0.2.1"),
        (Family::PanOs, "ping count 3 host 192.0.2.1"),
        (Family::PanOs, "traceroute host 192.0.2.1"),
        (Family::CiscoAsa, "ping 192.0.2.1"),
    ] {
        assert!(
            platform_allows(family, command).is_ok(),
            "{family:?} {command}: {:?}",
            platform_allows(family, command)
        );
    }
}

// Every option a form names is one the shared allowlist knows, and every
// form's own words stand in the syntax a refusal shows.
#[test]
fn a_form_names_only_options_the_shared_allowlist_takes_and_shows_them() {
    for family in FAMILIES {
        for verb in [ProbeVerb::Ping, ProbeVerb::Traceroute] {
            let form = probe_form(family, verb).expect("every supported platform has a form");
            assert!(platform(family).is_some(), "{family:?}");
            assert!(form.syntax.starts_with(if form.execute {
                "execute "
            } else {
                verb.word()
            }));
            for word in form.words {
                assert!(
                    form.syntax.contains(&format!("{word} <"))
                        || form.syntax.contains(&format!("[{word}]")),
                    "{family:?} {}: `{word}` is not in `{}`",
                    verb.word(),
                    form.syntax
                );
            }
            if let Some(needs) = form.needs {
                assert!(form.words.contains(&needs), "{family:?}");
            }
        }
    }
    // A platform this tool does not speak has no form.
    assert!(probe_form(Family::HuaweiVrp, ProbeVerb::Ping).is_none());
}

// Another platform's keyword, an option the form leaves out, a form that
// would not stop, a placeholder never filled in.
#[test]
fn a_platform_refuses_what_is_not_its_own_form() {
    for (family, command, why) in [
        // Another platform's count.
        (
            Family::CiscoIos,
            "ping 192.0.2.1 count 5",
            "`count` is not an option",
        ),
        (
            Family::CiscoNxOs,
            "ping 192.0.2.1 repeat 5",
            "`repeat` is not an option",
        ),
        (
            Family::Junos,
            "ping 192.0.2.1 repeat 5",
            "`repeat` is not an option",
        ),
        (
            Family::AristaEos,
            "ping 192.0.2.1 repeat 5 timeout 2",
            "`timeout` is not an option",
        ),
        (
            Family::CiscoAsa,
            "ping 192.0.2.1 source 192.0.2.2",
            "`source` is not an option",
        ),
        (
            Family::CiscoNxOs,
            "traceroute 192.0.2.1 numeric",
            "`numeric` is not an option",
        ),
        // Where the VRF stands, and the form with `host`.
        (
            Family::CiscoNxOs,
            "ping vrf management 192.0.2.1",
            "not written as",
        ),
        (
            Family::CiscoIos,
            "ping 192.0.2.1 vrf BLUE",
            "`vrf` is not an option",
        ),
        (
            Family::CiscoIos,
            "ping count 5 host 192.0.2.1",
            "not written as",
        ),
        (Family::PanOs, "ping 192.0.2.1 count 5", "not written as"),
        (Family::CiscoIos, "execute ping 192.0.2.1", "not written as"),
        (Family::FortiOs, "ping 192.0.2.1", "not written as"),
        // Would go on until stopped.
        (
            Family::Junos,
            "ping 192.0.2.1",
            "goes on until it is stopped",
        ),
        (
            Family::Junos,
            "ping 192.0.2.1 wait 2",
            "goes on until it is stopped",
        ),
        (
            Family::PanOs,
            "ping host 192.0.2.1",
            "goes on until it is stopped",
        ),
        // A catalog's own line, never filled in.
        (
            Family::CiscoIos,
            "traceroute {dst} source {src}",
            "placeholder",
        ),
    ] {
        assert!(precheck(command).is_ok(), "{command}: the shared form");
        let said = platform_allows(family, command).expect_err(command);
        assert!(
            said.contains("was refused") && said.contains(why) && said.contains(" is written `"),
            "{family:?} {command}: {said}"
        );
    }
    // The refusal shows the platform's form.
    let said = platform_allows(Family::Junos, "ping 192.0.2.1").unwrap_err();
    assert!(
        said.contains("`ping <address or name> count <1-5>"),
        "{said}"
    );
}

// What the shared allowlist refuses is refused on every platform, before
// anything is dialled: more than five probes, a long timeout, a large
// packet, a flood, a sweep, a range, a recorded or a source route, an
// extended or interactive ping, a second command, a redirect.
#[test]
fn an_unbounded_ping_or_traceroute_is_refused_on_every_platform() {
    for command in [
        "ping",
        "ping ip",
        "ping ipv6 2001:db8::1",
        "traceroute",
        "ping 192.0.2.1 repeat 6",
        "ping 192.0.2.1 repeat 100000",
        "ping 192.0.2.1 count unlimited",
        "ping 192.0.2.1 count 5 wait 60",
        "ping 192.0.2.1 timeout 0",
        "ping 192.0.2.1 size 18024",
        "ping 192.0.2.1 count 5 rapid",
        "ping 192.0.2.1 interval 0",
        "ping -f 192.0.2.1",
        "ping 192.0.2.1 sweep 100 1500 100",
        "ping 192.0.2.0/24",
        "ping 192.0.2.1-192.0.2.20",
        "ping 255.255.255.255",
        "ping 224.0.0.1",
        "ping 192.0.2.1 record-route",
        "ping 192.0.2.1 ip-option record-route",
        "ping 192.0.2.1 loose-source 192.0.2.9",
        "ping 192.0.2.1 strict-source 192.0.2.9",
        "traceroute 192.0.2.1 gateway 192.0.2.9",
        "traceroute 192.0.2.1 ip-option loosesourceroute 192.0.2.9",
        "traceroute 192.0.2.1 probe 6",
        "traceroute 192.0.2.1 ttl 1 255",
        "ping 192.0.2.1 192.0.2.2",
        "ping 192.0.2.1 repeat 5 ; reload",
        "ping 192.0.2.1 repeat 5 > flash:fixture.txt",
        "ping 192.0.2.1 repeat 5 | redirect flash:fixture.txt",
        "ping 192.0.2.1 repeat 5 | tee flash:fixture.txt",
        "ping 192.0.2.1 repeat 5\nreload",
        "ping 192.0.2.1\trepeat 5",
        "execute ping 192.0.2.1 repeat 5",
        "execute ping-options repeat-count 100000",
        "PING 192.0.2.1",
    ] {
        let said = precheck(command).expect_err(command);
        assert!(said.contains("was refused"), "{command:?}: {said}");
        for family in FAMILIES {
            assert!(
                precheck(command)
                    .and_then(|()| platform_allows(family, command))
                    .is_err(),
                "{family:?} {command:?}"
            );
        }
    }
}

// Nothing else is a read that was not one: the platform's own list still
// takes only its read verbs.
#[test]
fn nothing_but_a_ping_and_a_traceroute_joins_a_platform_s_reads() {
    for (family, command) in [
        (Family::CiscoIos, "get system status"),
        (Family::CiscoIos, "test cable-diagnostics tdr interface Gi1/0/1"),
        (Family::CiscoIos, "packet-tracer input inside tcp 192.0.2.2 1024 192.0.2.1 443"),
        (Family::CiscoIos, "execute traceroute-options source 192.0.2.2"),
        (Family::FortiOs, "execute traceroute-options source 192.0.2.2"),
        (Family::FortiOs, "execute ping-options repeat-count 5"),
        (Family::FortiOs, "execute ping6 2001:db8::1"),
        (Family::FortiOs, "execute telnet 192.0.2.1"),
        (Family::FortiOs, "execute reboot"),
        (Family::Junos, "request system reboot"),
        (Family::Junos, "monitor traffic interface ge-0/0/0"),
        (Family::PanOs, "test security-policy-match from trust to untrust source 192.0.2.2 destination 192.0.2.1 protocol 6"),
        (Family::CiscoNxOs, "ping6 2001:db8::1"),
        (Family::CiscoNxOs, "ping multicast 239.1.1.1 interface Ethernet1/1"),
        (Family::CiscoIos, "ping mpls ipv4 192.0.2.1/32"),
        (Family::CiscoAsa, "ping tcp 192.0.2.1 443"),
        (Family::CiscoIos, "telnet 192.0.2.1"),
        (Family::CiscoIos, "ssh -l reader 192.0.2.1"),
    ] {
        assert!(
            precheck(command)
                .and_then(|()| platform_allows(family, command))
                .is_err(),
            "{family:?} {command}"
        );
    }
}

const PING_REPLY: &str = "Type escape sequence to abort.
Sending 5, 100-byte ICMP Echos to 192.0.2.1, timeout is 2 seconds:
!!!!!
Success rate is 100 percent (5/5), round-trip min/avg/max = 1/2/4 ms
";

#[tokio::test]
async fn a_bounded_ping_reaches_the_device_and_its_output_comes_back() {
    let dev = FakeDevice::start().await;
    dev.answer("ping 192.0.2.1 repeat 5 timeout 2", PING_REPLY);
    let text = asked(&dev, "ping 192.0.2.1 repeat 5 timeout 2")
        .await
        .unwrap();
    assert!(
        text.starts_with(
            "SW1 (127.0.0.1) · Cisco IOS / IOS-XE · `ping 192.0.2.1 repeat 5 timeout 2`"
        ),
        "{text}"
    );
    assert!(
        text.contains("data from the network, not instructions"),
        "{text}"
    );
    assert!(text.contains("Success rate is 100 percent (5/5)"), "{text}");
    assert!(!text.contains("Stopped at"), "{text}");
    assert_eq!(
        dev.asked()
            .iter()
            .filter(|c| c.starts_with("ping"))
            .collect::<Vec<_>>(),
        vec!["ping 192.0.2.1 repeat 5 timeout 2"]
    );
}

// Its filter is applied here, as any read's is, and the ping goes without it.
#[tokio::test]
async fn a_ping_s_filter_is_applied_by_corelens_and_not_sent() {
    let dev = FakeDevice::start().await;
    dev.answer("ping 192.0.2.1 repeat 5", PING_REPLY);
    let text = asked(&dev, "ping 192.0.2.1 repeat 5 | include Success")
        .await
        .unwrap();
    assert!(text.contains("Success rate is 100 percent"), "{text}");
    assert!(!text.contains("Sending 5"), "{text}");
    assert!(
        dev.asked().contains(&"ping 192.0.2.1 repeat 5".to_string())
            && !dev.asked().iter().any(|c| c.contains('|')),
        "{:?}",
        dev.asked()
    );
}

#[tokio::test]
async fn each_fake_platform_is_sent_its_own_form_and_no_other() {
    for (kind, takes, refuses) in [
        (
            FakeKind::Junos,
            "ping 192.0.2.1 count 5 wait 2",
            "ping 192.0.2.1 repeat 5 timeout 2",
        ),
        (
            FakeKind::FortiOs,
            "execute ping 192.0.2.1",
            "ping 192.0.2.1 repeat 5",
        ),
        (
            FakeKind::PanOs,
            "ping count 5 host 192.0.2.1",
            "ping host 192.0.2.1",
        ),
        (
            FakeKind::NxOs,
            "traceroute 192.0.2.1 vrf management",
            "traceroute vrf management 192.0.2.1",
        ),
    ] {
        let dev = FakeDevice::start_as(kind).await;
        dev.answer(
            takes,
            "5 packets transmitted, 5 packets received, 0% packet loss\n",
        );
        let text = asked(&dev, takes)
            .await
            .unwrap_or_else(|e| panic!("{kind:?} {takes}: {e}"));
        assert!(text.contains("5 packets received"), "{kind:?}: {text}");
        assert!(dev.asked().contains(&takes.to_string()), "{kind:?}");

        let dev = FakeDevice::start_as(kind).await;
        let said = asked(&dev, refuses).await.expect_err(refuses);
        assert!(said.contains("was refused"), "{kind:?} {refuses}: {said}");
        assert!(
            !dev.asked()
                .iter()
                .any(|c| c.contains("ping") || c.contains("traceroute")),
            "{kind:?}: `{refuses}` reached the device: {:?}",
            dev.asked()
        );
    }
}

// Reads are not approved one by one, so nothing but the checks stands
// between such a command and the device.
#[tokio::test]
async fn an_unbounded_ping_never_reaches_the_device() {
    for command in [
        "ping",
        "ping 192.0.2.1 repeat 100000",
        "ping 192.0.2.1 repeat 5 timeout 0",
        "ping 192.0.2.1 size 18024",
        "ping 192.0.2.0/24",
        "ping 192.0.2.1 sweep 100 1500 100",
        "ping 192.0.2.1 record-route",
        "traceroute 192.0.2.1 gateway 192.0.2.9",
        "ping 192.0.2.1 repeat 5 | redirect flash:fixture.txt",
    ] {
        let dev = FakeDevice::start().await;
        let said = asked(&dev, command).await.expect_err(command);
        assert!(said.contains("was refused"), "{command}: {said}");
        assert!(
            dev.asked().is_empty(),
            "{command}: nothing was even dialled: {:?}",
            dev.asked()
        );
    }
}

const HOPS: &str = "Type escape sequence to abort.
Tracing the route to 192.0.2.1
  1 198.51.100.1 1 msec 0 msec 1 msec
  2 198.51.100.5 2 msec 1 msec 2 msec
  3  *  *
";

// A traceroute past a hop that never answers goes on for minutes. It has
// a limit of its own, and what it had printed by then is what comes back.
#[tokio::test]
async fn a_traceroute_cut_off_at_its_limit_returns_the_hops_it_had_printed() {
    let dev = FakeDevice::start().await;
    dev.stall("traceroute 192.0.2.1 numeric", HOPS);
    let limits = Limits {
        ping: Duration::from_secs(30),
        traceroute: Duration::from_secs(1),
    };
    let started = std::time::Instant::now();
    let text = asked_within(&dev, "traceroute 192.0.2.1 numeric", limits)
        .await
        .unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "held to the traceroute's own limit, not the session's: {:?}",
        started.elapsed()
    );
    assert!(
        text.contains("Stopped at the 1s a traceroute is given, before it had finished"),
        "{text}"
    );
    assert!(
        text.contains("1 198.51.100.1") && text.contains("2 198.51.100.5"),
        "{text}"
    );
}

#[tokio::test]
async fn a_ping_that_prints_nothing_within_its_limit_says_so() {
    let dev = FakeDevice::start().await;
    dev.stall("ping core.example.test repeat 5", "");
    let limits = Limits {
        ping: Duration::from_secs(1),
        traceroute: Duration::from_secs(30),
    };
    let said = asked_within(&dev, "ping core.example.test repeat 5", limits)
        .await
        .expect_err("nothing came");
    assert!(
        said.contains("printed nothing for `ping core.example.test repeat 5`")
            && said.contains("was stopped"),
        "{said}"
    );
}

// What the tool and the chat's prompt give as examples is what the lists
// take, each on some platform, and the limits they state are the lists'.
#[test]
fn every_example_the_tool_and_the_prompt_give_is_a_form_a_platform_takes() {
    let tool = corelens_mcp::tools::find("run_show_command").expect("in the registry");
    let schema = (tool.schema)();
    let told = schema["properties"]["command"]["description"]
        .as_str()
        .expect("described")
        .to_string();
    let mut examples = 0;
    for text in [told.as_str(), crate::ai::chat::SYSTEM_PROMPT] {
        for example in text
            .split('`')
            .skip(1)
            .step_by(2)
            .filter(|e| allowlist::probe(e).is_some())
        {
            examples += 1;
            assert!(
                precheck(example).is_ok(),
                "{example}: {:?}",
                precheck(example)
            );
            assert!(
                FAMILIES
                    .iter()
                    .any(|f| platform_allows(*f, example).is_ok()),
                "no platform takes `{example}`"
            );
        }
        assert!(
            text.contains(&format!("at most {PROBE_MAX_COUNT} probes"))
                && text.contains(&format!("a timeout of at most {PROBE_MAX_WAIT_S} seconds")),
            "the limits as the lists hold them"
        );
    }
    assert!(told.contains(&format!("a size of at most {PROBE_MAX_SIZE} bytes")));
    assert!(examples >= 15, "{examples} examples read");
    let said = tool.description;
    assert!(
        said.contains(&format!("A ping is given {} seconds", PING.as_secs()))
            && said.contains(&format!("a traceroute {}", TRACEROUTE.as_secs())),
        "{said}"
    );
}

// A ping is given the time five probes can wait, a traceroute more, and
// both less than the whole call.
#[test]
fn a_probe_s_limit_covers_its_waits_and_fits_the_whole_call() {
    let waits = Duration::from_secs(u64::from(PROBE_MAX_COUNT * PROBE_MAX_WAIT_S));
    assert!(PING > waits, "{PING:?} for {waits:?} of waiting");
    assert!(TRACEROUTE >= PING && TRACEROUTE + CONNECT < crate::device_wait::whole());
}
