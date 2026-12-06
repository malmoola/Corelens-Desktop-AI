//! The JSON a verdict is shown, sent and kept as: its cites, its gaps and
//! their coverage states, byte for byte, and read back unchanged. A change
//! to the types behind them must not change a single character here.

use std::collections::BTreeMap;

use corelens_intent::{AtKind, Coverage, Evaluated, Failure, Gap, Run, RunSource, Verdict};
use corelens_topology::{DeviceIn, Row};
use serde_json::json;

fn device() -> DeviceIn {
    DeviceIn {
        device_id: "dev-a".into(),
        host: "192.0.2.1".into(),
        prompt: "sw-a#".into(),
        ..Default::default()
    }
}

fn row(hash: Option<&str>) -> Row {
    let mut columns = BTreeMap::new();
    columns.insert("_cmd".to_string(), "show vlan brief".to_string());
    columns.insert("vlan".to_string(), "10".to_string());
    let mut extra = serde_json::Map::new();
    extra.insert("_seq".into(), json!(4));
    if let Some(h) = hash {
        extra.insert("_h".into(), json!(h));
    }
    Row {
        command: "show vlan".into(),
        columns,
        extra,
        at: Some(1_767_225_600_000),
    }
}

fn run(source: RunSource) -> Run {
    Run {
        id: "col-1".into(),
        source,
        started_ms: 1_767_000_000_000,
        devices: vec![device()],
        coverage: BTreeMap::new(),
    }
}

/// Serialised, then read back and serialised again to the same text.
fn wire<T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(
    v: &T,
) -> String {
    let text = serde_json::to_string(v).unwrap();
    let back: T = serde_json::from_str(&text).unwrap();
    assert_eq!(&back, v);
    assert_eq!(serde_json::to_string(&back).unwrap(), text);
    text
}

#[test]
fn a_cite_keeps_its_json() {
    let live = run(RunSource::Live);
    let c = live.cite(&live.devices[0], "sw-a", "vlan", &row(Some("0123456789ab")));
    assert_eq!(
        wire(&c),
        r#"{"run":"col-1","runSource":"live","device":"dev-a","name":"sw-a","table":"vlan","command":"show vlan brief","seq":4,"at":1767225600000,"atKind":"reply","handle":"ev:col-1/dev-a/4/vlan/0123456789ab"}"#
    );

    let import = run(RunSource::Import);
    let c = import.cite(&import.devices[0], "sw-a", "vlan", &row(None));
    assert_eq!(
        wire(&c),
        r#"{"run":"col-1","runSource":"import","device":"dev-a","name":"sw-a","table":"vlan","command":"show vlan brief","seq":4,"at":1767000000000,"atKind":"import"}"#
    );

    // A row with no command log line and no command column of its own.
    let bare = Row {
        command: String::new(),
        columns: BTreeMap::new(),
        extra: serde_json::Map::new(),
        at: None,
    };
    let c = live.cite(&live.devices[0], "", "arp", &bare);
    assert_eq!(
        wire(&c),
        r#"{"run":"col-1","runSource":"live","device":"dev-a","name":"","table":"arp","command":null,"seq":null,"at":null,"atKind":"reply"}"#
    );
}

#[test]
fn each_coverage_state_keeps_its_json() {
    let cases = [
        (
            Coverage::Collected { rows: 3 },
            r#"{"state":"collected","rows":3}"#,
        ),
        (
            Coverage::RanEmpty {
                command: "show ip arp".into(),
                at: Some(5),
                at_kind: AtKind::Reply,
            },
            r#"{"state":"ranEmpty","command":"show ip arp","at":5,"atKind":"reply"}"#,
        ),
        (
            Coverage::RanEmpty {
                command: "show ip arp".into(),
                at: None,
                at_kind: AtKind::Import,
            },
            r#"{"state":"ranEmpty","command":"show ip arp","at":null,"atKind":"import"}"#,
        ),
        (
            Coverage::Failed {
                command: "show lldp neighbors".into(),
                status: "timeout".into(),
                error: Some("no reply".into()),
            },
            r#"{"state":"failed","command":"show lldp neighbors","status":"timeout","error":"no reply"}"#,
        ),
        (
            Coverage::Failed {
                command: "show lldp neighbors".into(),
                status: "error".into(),
                error: None,
            },
            r#"{"state":"failed","command":"show lldp neighbors","status":"error","error":null}"#,
        ),
        (
            Coverage::NotRun {
                command: Some("show vlan".into()),
                status: "refused".into(),
                reason: None,
            },
            r#"{"state":"notRun","command":"show vlan","status":"refused","reason":null}"#,
        ),
        (
            Coverage::NotRun {
                command: None,
                status: "deviceFailed".into(),
                reason: Some("auth".into()),
            },
            r#"{"state":"notRun","command":null,"status":"deviceFailed","reason":"auth"}"#,
        ),
        (Coverage::NotPlanned, r#"{"state":"notPlanned"}"#),
    ];
    for (c, want) in cases {
        assert_eq!(wire(&c), want);
    }
}

#[test]
fn a_gap_reads_its_coverage_in_words() {
    let gap = |coverage| Gap {
        device: "dev-a".into(),
        name: "sw-a".into(),
        table: "vlan".into(),
        coverage,
    };
    assert_eq!(
        gap(Coverage::Collected { rows: 2 }).words(),
        "sw-a vlan: 2 rows collected"
    );
    assert_eq!(
        gap(Coverage::RanEmpty {
            command: "show vlan".into(),
            at: Some(1),
            at_kind: AtKind::Reply
        })
        .words(),
        "sw-a vlan: none found by `show vlan`"
    );
    assert_eq!(
        gap(Coverage::Failed {
            command: "show vlan".into(),
            status: "timeout".into(),
            error: None
        })
        .words(),
        "sw-a vlan: `show vlan` failed (timeout)"
    );
    assert_eq!(
        gap(Coverage::Failed {
            command: "show vlan".into(),
            status: "error".into(),
            error: Some("parse".into())
        })
        .words(),
        "sw-a vlan: `show vlan` failed (error: parse)"
    );
    assert_eq!(
        gap(Coverage::NotRun {
            command: Some("show vlan".into()),
            status: "refused".into(),
            reason: None
        })
        .words(),
        "sw-a vlan: `show vlan` was not run (refused)"
    );
    assert_eq!(
        gap(Coverage::NotRun {
            command: None,
            status: "deviceFailed".into(),
            reason: Some("auth".into())
        })
        .words(),
        "sw-a vlan: not run (deviceFailed: auth)"
    );
    assert_eq!(
        gap(Coverage::NotPlanned).words(),
        "sw-a vlan: no command collects it on this platform"
    );
}

#[test]
fn a_verdict_keeps_its_json() {
    let live = run(RunSource::Live);
    let cite = live.cite(&live.devices[0], "sw-a", "vlan", &row(Some("0123456789ab")));
    let gap = Gap {
        device: "dev-b".into(),
        name: "sw-b".into(),
        table: "trunk".into(),
        coverage: Coverage::NotPlanned,
    };
    let cite_json = r#"{"run":"col-1","runSource":"live","device":"dev-a","name":"sw-a","table":"vlan","command":"show vlan brief","seq":4,"at":1767225600000,"atKind":"reply","handle":"ev:col-1/dev-a/4/vlan/0123456789ab"}"#;
    let gap_json =
        r#"{"device":"dev-b","name":"sw-b","table":"trunk","coverage":{"state":"notPlanned"}}"#;

    let pass = Evaluated {
        id: "a1".into(),
        name: Some("VLAN 10 everywhere".into()),
        kind: "vlan_exists".into(),
        run: "col-1".into(),
        verdict: Verdict::Pass {
            says: "Holds.".into(),
            evidence: vec![cite.clone()],
        },
        not_judged: vec![gap.clone()],
        representatives: Vec::new(),
        notes: Vec::new(),
    };
    assert_eq!(
        wire(&pass),
        format!(
            r#"{{"id":"a1","name":"VLAN 10 everywhere","kind":"vlan_exists","run":"col-1","verdict":"pass","says":"Holds.","evidence":[{cite_json}],"notJudged":[{gap_json}]}}"#
        )
    );

    let fail = Evaluated {
        id: "a2".into(),
        name: None,
        kind: "vlan_exists".into(),
        run: "col-1".into(),
        verdict: Verdict::Fail {
            failures: vec![Failure {
                device: "sw-a".into(),
                says: "Missing.".into(),
                cites: vec![cite],
            }],
        },
        not_judged: Vec::new(),
        representatives: Vec::new(),
        notes: vec!["a note".into()],
    };
    assert_eq!(
        wire(&fail),
        format!(
            r#"{{"id":"a2","kind":"vlan_exists","run":"col-1","verdict":"fail","failures":[{{"device":"sw-a","says":"Missing.","cites":[{cite_json}]}}],"notes":["a note"]}}"#
        )
    );

    let unjudged = Evaluated {
        id: "a3".into(),
        name: None,
        kind: "vlan_exists".into(),
        run: "col-1".into(),
        verdict: Verdict::Unjudged {
            reason: "No rows.".into(),
            gaps: vec![gap],
        },
        not_judged: Vec::new(),
        representatives: Vec::new(),
        notes: Vec::new(),
    };
    assert_eq!(
        wire(&unjudged),
        format!(
            r#"{{"id":"a3","kind":"vlan_exists","run":"col-1","verdict":"unjudged","reason":"No rows.","gaps":[{gap_json}]}}"#
        )
    );
}
