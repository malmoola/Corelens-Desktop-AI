//! The canary: one configuration per vendor family, seeded with fake
//! secrets in every form the gate is meant to know, sent through every way
//! a text leaves the app (the gate, each provider's request, the app's log,
//! a kept reply, the diagnostic bundle, an export). Any value that comes
//! out the other side fails the test, and so does ordinary configuration
//! that the redaction takes for a secret.

use super::*;
use crate::ai::provider::{self, Message, ToolResult, Turn};

const FIXTURES: &[(&str, &str)] = &[
    (
        "cisco_ios",
        include_str!("fixtures/redaction/cisco_ios.txt"),
    ),
    (
        "cisco_nxos_xr",
        include_str!("fixtures/redaction/cisco_nxos_xr.txt"),
    ),
    ("junos", include_str!("fixtures/redaction/junos.txt")),
    ("fortios", include_str!("fixtures/redaction/fortios.txt")),
    ("panos", include_str!("fixtures/redaction/panos.txt")),
    (
        "arista_aruba",
        include_str!("fixtures/redaction/arista_aruba.txt"),
    ),
    (
        "huawei_comware_mikrotik",
        include_str!("fixtures/redaction/huawei_comware_mikrotik.txt"),
    ),
    (
        "asa_and_tokens",
        include_str!("fixtures/redaction/asa_and_tokens.txt"),
    ),
];

/// A fixture's text, the values that must not survive, and the text that
/// must.
pub(crate) struct Fixture {
    pub text: String,
    pub secrets: Vec<String>,
    pub kept: Vec<String>,
    pub persons: Vec<String>,
}

pub(crate) fn parse(raw: &str) -> Fixture {
    let mut f = Fixture {
        text: String::new(),
        secrets: Vec::new(),
        kept: Vec::new(),
        persons: Vec::new(),
    };
    for line in raw.lines() {
        if let Some(v) = line.strip_prefix("#!secret ") {
            f.secrets.push(v.to_string());
        } else if let Some(v) = line.strip_prefix("#!kept ") {
            f.kept.push(v.to_string());
        } else if let Some(v) = line.strip_prefix("#!person ") {
            f.persons.push(v.to_string());
        } else if !line.starts_with("#!") {
            f.text.push_str(line);
            f.text.push('\n');
        }
    }
    f
}

pub(crate) fn fixtures() -> Vec<(&'static str, Fixture)> {
    FIXTURES.iter().map(|(n, raw)| (*n, parse(raw))).collect()
}

/// A conversation that carries `text` in every place a message can: what
/// was typed, what a tool returned, what the model wrote and a call's
/// arguments.
fn turn_carrying(text: &str) -> Turn {
    Turn {
        system: "canary".into(),
        messages: vec![
            Message::User { text: text.into() },
            Message::Assistant {
                text: text.into(),
                calls: vec![provider::ToolCall {
                    id: "c1".into(),
                    name: "show".into(),
                    arguments: serde_json::json!({ "lines": text }),
                }],
                native: None,
                provider: "x".into(),
            },
            Message::Tools {
                results: vec![ToolResult {
                    id: "c1".into(),
                    name: "show".into(),
                    content: text.into(),
                    is_error: false,
                }],
            },
        ],
        tools: Vec::new(),
        max_tokens: 1_000,
    }
}

/// What stands for a result the gate withheld: it is counted as a
/// failure, since a configuration should come out usable, not held back.
const WITHHELD_HERE: &str = "(withheld)";

/// Every way `text` leaves the app, each with what came out.
fn every_way_out(name: &str, text: &str) -> Vec<(String, String)> {
    let none = Secrets::default();
    let mut out = vec![
        (
            "gate".to_string(),
            gate(text, &none).unwrap_or_else(|_| WITHHELD_HERE.to_string()),
        ),
        ("as_config".to_string(), as_config(text)),
        ("app log".to_string(), crate::applog::scrub(text)),
        (
            "diagnostic bundle".to_string(),
            crate::diagbundle::clean_secrets(text, &none).text,
        ),
        (
            "export".to_string(),
            crate::ai::export::answer("canary", text, &none, 0),
        ),
    ];
    let turn = turn_carrying(text);
    for p in crate::ai::tests::every_provider() {
        let req = provider::outbound_request(p.as_ref(), &turn, &none);
        out.push((format!("{} request", p.id()), req.body.to_string()));
    }
    let url = format!("https://canary.example.invalid/{name}");
    provider::record("canary", "POST", &url, &[], None, Some(200), text);
    let kept = provider::last_exchange_to(&url).expect("recorded");
    out.push((
        "kept reply".to_string(),
        kept["response"].as_str().unwrap_or_default().to_string(),
    ));
    out
}

#[test]
fn no_vendor_secret_survives_any_way_out() {
    let mut survived = Vec::new();
    for (name, f) in fixtures() {
        assert!(!f.secrets.is_empty(), "{name}: no secrets listed");
        for (way, text) in every_way_out(name, &f.text) {
            if text == WITHHELD_HERE {
                survived.push(format!("{name} / {way}: withheld whole"));
            }
            for s in &f.secrets {
                if text.contains(s.as_str()) {
                    survived.push(format!("{name} / {way}: {s}"));
                }
            }
        }
    }
    assert!(
        survived.is_empty(),
        "{} of the values survived:\n{}",
        survived.len(),
        survived.join("\n")
    );
}

#[test]
fn what_is_not_a_secret_is_kept() {
    let mut lost = Vec::new();
    for (name, f) in fixtures() {
        let Ok(shown) = gate(&f.text, &Secrets::default()) else {
            lost.push(format!("{name}: withheld whole"));
            continue;
        };
        for k in &f.kept {
            if !shown.contains(k.as_str()) {
                lost.push(format!("{name}: {k}"));
            }
        }
    }
    assert!(lost.is_empty(), "lost:\n{}", lost.join("\n"));
}

/// Ordinary configuration, none of it a secret: every line passes the gate
/// as it was written.
#[test]
fn ordinary_lines_are_not_taken_for_secrets() {
    let plain = include_str!("fixtures/redaction/ordinary.txt");
    let shown = gate(plain, &Secrets::default()).expect("not withheld");
    let changed: Vec<String> = plain
        .lines()
        .zip(shown.lines())
        .filter(|(a, b)| a != b)
        .map(|(a, b)| format!("{a:?} became {b:?}"))
        .collect();
    assert!(changed.is_empty(), "{}", changed.join("\n"));
    assert_eq!(as_config(plain), plain);
    assert_eq!(crate::applog::scrub(plain), plain);
}

fn tags(text: &str) -> Vec<String> {
    Regex::new(r"<removed-by-corelens>#([0-9a-f]{6})")
        .unwrap()
        .captures_iter(text)
        .map(|c| c[1].to_string())
        .collect()
}

/// Both ends of a link hold the same key, each written in its own salt:
/// the tags say they are the same, the values are gone, and another key
/// gets another tag.
#[test]
fn the_same_key_on_both_ends_has_the_same_tag() {
    let s = Secrets::default().tagged();
    let one = gate(
        "router bgp 65000\n neighbor 192.0.2.2 password 7 08224D40080B1C5A100C1C49212E3D\n",
        &s,
    )
    .unwrap();
    let other = gate(
        "router bgp 65001\n neighbor 192.0.2.1 password 7 110A180B16001241062D3B6923362C\n",
        &s,
    )
    .unwrap();
    let third = gate(
        "router bgp 65002\n neighbor 192.0.2.9 password 7 08224D40080B1C5A060A0F022B2021\n",
        &s,
    )
    .unwrap();
    for t in [&one, &other, &third] {
        assert!(
            !t.contains("08224D") && !t.contains("110A18") && !t.contains("canary-"),
            "{t}"
        );
    }
    assert_eq!(tags(&one).len(), 1, "{one}");
    assert_eq!(tags(&one), tags(&other), "{one}\n{other}");
    assert_ne!(tags(&one), tags(&third), "{one}\n{third}");

    let junos = |v: &str| {
        gate(
            &format!("set security ike policy P pre-shared-key ascii-text \"{v}\"\n"),
            &s,
        )
        .unwrap()
    };
    let a = junos("$9$Qabcn6Apu1ylM5QEylvN-GDjkmT69pRhr9AMX7VsYDikPT3AtO");
    let b = junos("$9$i.mTzF/0BEDiA0BReKwY2oZjmfzCtOfTEylMLXYgoGjqTQn");
    assert!(!a.contains("$9$") && !b.contains("$9$"), "{a}\n{b}");
    assert_eq!(tags(&a), tags(&b), "{a}\n{b}");
    assert_eq!(tags(&a).len(), 1, "{a}");

    // A community in clear, the same on two switches and on a third that
    // differs; and the same value found by the vault and by its keyword.
    let c1 = gate("snmp-server community canary-comm-same RO\n", &s).unwrap();
    let c2 = gate("SNMP-SERVER COMMUNITY canary-comm-same RO\n", &s).unwrap();
    let c3 = gate("snmp-s comm canary-comm-same RO\n", &s).unwrap();
    let c4 = gate("snmp-server community canary-comm-other RO\n", &s).unwrap();
    for c in [&c1, &c2, &c3, &c4] {
        assert!(!c.contains("canary-comm"), "{c}");
    }
    assert_eq!(tags(&c1), tags(&c2), "{c1}\n{c2}");
    assert_eq!(tags(&c1), tags(&c3), "{c1}\n{c3}");
    assert_ne!(tags(&c1), tags(&c4));
    let vault = Secrets::new(vec!["canary-comm-same".into()]).tagged();
    let banner = gate("banner motd ^ canary-comm-same ^\n", &vault).unwrap();
    assert_eq!(tags(&banner), tags(&c1), "{banner}");

    // Without the tag, the mark is as it always was.
    let plain = gate(
        "snmp-server community canary-comm-same RO\n",
        &Secrets::default(),
    )
    .unwrap();
    assert_eq!(plain, format!("snmp-server community {MARK} RO\n"));
}

/// The two reversible forms read back to the value they encode.
#[test]
fn reversible_forms_are_read_back_to_their_value() {
    assert_eq!(
        cisco_type7("08224D40080B1C5A100C1C49212E3D").as_deref(),
        Some("canary-bgp-key")
    );
    assert_eq!(
        cisco_type7("110A180B16001241062D3B6923362C").as_deref(),
        Some("canary-bgp-key")
    );
    assert_eq!(cisco_type7("ZZ0102"), None);
    assert_eq!(cisco_type7("99AABB"), None);
    assert_eq!(
        junos_9("$9$Qabcn6Apu1ylM5QEylvN-GDjkmT69pRhr9AMX7VsYDikPT3AtO").as_deref(),
        Some("canary-junos-ike")
    );
    assert_eq!(
        junos_9("$9$i.mTzF/0BEDiA0BReKwY2oZjmfzCtOfTEylMLXYgoGjqTQn").as_deref(),
        Some("canary-junos-ike")
    );
    assert_eq!(junos_9("$9$###"), None);
}

/// Personal identifiers go only when asked, each replaced by a placeholder
/// that is the same for the same person; a device's own name, its
/// interfaces and a client's MAC stay.
#[test]
fn personal_identifiers_are_held_back_only_when_asked() {
    let f = parse(include_str!("fixtures/redaction/personal.txt"));
    assert!(!f.persons.is_empty());
    let off = gate(&f.text, &Secrets::default()).unwrap();
    for p in &f.persons {
        assert!(
            off.contains(p.as_str()),
            "{p} is held back while the setting is off:\n{off}"
        );
    }
    let on = Secrets::default().holding_personal(true);
    let held = gate(&f.text, &on).unwrap();
    let left: Vec<&str> = f
        .persons
        .iter()
        .map(String::as_str)
        .filter(|p| held.contains(p))
        .collect();
    assert!(left.is_empty(), "left: {left:?}\n{held}");
    for k in &f.kept {
        assert!(held.contains(k.as_str()), "{k} was lost:\n{held}");
    }
    // The same person, wherever named, has one placeholder.
    let twice = gate(
        "User-Name: canary-user-jdoe\nuser=canary-user-jdoe\nUser-Name: canary-user-other\n",
        &on,
    )
    .unwrap();
    let places: Vec<&str> = twice
        .lines()
        .map(|l| &l[l.find(PERSON).expect("a placeholder")..])
        .collect();
    assert_eq!(places[0], places[1], "{twice}");
    assert_ne!(places[0], places[2], "{twice}");
    // And through every provider's request.
    let turn = turn_carrying(&f.text);
    for p in crate::ai::tests::every_provider() {
        let body = provider::outbound_request(p.as_ref(), &turn, &on)
            .body
            .to_string();
        for person in &f.persons {
            assert!(!body.contains(person.as_str()), "{}: {person}", p.id());
        }
    }
}
