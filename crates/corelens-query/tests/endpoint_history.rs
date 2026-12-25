//! Endpoint history across a project's kept collection runs: where each
//! MAC was seen in each run, what is new, what moved, what is gone, which
//! access ports learned nothing in run after run, and the known-device
//! list matched by MAC and by maker prefix.
//!
//! The runs are invented: three runs of two access switches, written the
//! way the collector stores Cisco IOS rows, with documentation addresses
//! and made-up MACs.

use std::collections::BTreeMap;

use corelens_query::history::{history, known_entry, known_match, HistoryRun, Seen, Status};
use corelens_topology::{DeviceIn, Row};

fn row(cols: &[(&str, &str)]) -> Row {
    Row {
        command: "step".into(),
        columns: cols
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        ..Row::default()
    }
}

/// A switch with Gi1/0/1..4 and the uplink Gi1/0/48 to the other switch.
/// `macs` are (mac, port, vlan) as its MAC table learned them; `up` the
/// ports that are up.
fn switch(name: &str, peer: &str, macs: &[(&str, &str, &str)], up: &[&str]) -> DeviceIn {
    let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    tables.insert("device".into(), vec![row(&[("hostname", name)])]);
    let mut ifs = Vec::new();
    for p in [
        "Gi1/0/1", "Gi1/0/2", "Gi1/0/3", "Gi1/0/4", "Gi1/0/48", "Vlan10",
    ] {
        let long = p.replace("Gi", "GigabitEthernet");
        let is_up = up.contains(&p) || p == "Gi1/0/48" || p == "Vlan10";
        ifs.push(row(&[
            ("name", &long),
            ("admin", "up"),
            ("oper", if is_up { "up" } else { "down" }),
        ]));
    }
    tables.insert("interface".into(), ifs);
    tables.insert(
        "neighbor".into(),
        vec![row(&[
            ("local_if", "GigabitEthernet1/0/48"),
            ("rem_sysname", peer),
        ])],
    );
    tables.insert(
        "mac_table".into(),
        macs.iter()
            .map(|(m, p, v)| {
                row(&[
                    ("mac", m),
                    ("interface", p),
                    ("vlan", v),
                    ("type", "DYNAMIC"),
                ])
            })
            .collect(),
    );
    DeviceIn {
        device_id: format!("dev-{}", name.to_ascii_lowercase()),
        host: "192.0.2.10".into(),
        os: Some("cisco_ios".into()),
        prompt: format!("{name}#"),
        tables,
        ..DeviceIn::default()
    }
}

const PRINTER: &str = "0000.5e00.5301";
const LAPTOP: &str = "0000.5e00.5302";
const CAMERA: &str = "0000.5e00.5303";
const NEWCOMER: &str = "0000.5e00.5304";

/// Three runs, newest first.
///
/// - The printer sits on ACC-1 Gi1/0/1 in all three.
/// - The laptop was on ACC-1 Gi1/0/2 and is on ACC-2 Gi1/0/3 in the newest:
///   the other switch learned it on its uplink, which is not a move.
/// - The camera was on ACC-2 Gi1/0/1 in the two older runs and not now.
/// - The newcomer appears in the newest run only.
/// - ACC-1 Gi1/0/4 and ACC-2 Gi1/0/4 learned nothing and were down in all
///   three; ACC-1 Gi1/0/3 was used in the oldest run only.
fn runs() -> Vec<Vec<DeviceIn>> {
    let newest = vec![
        switch(
            "ACC-1",
            "ACC-2",
            &[(PRINTER, "Gi1/0/1", "10"), (LAPTOP, "Gi1/0/48", "10")],
            &["Gi1/0/1"],
        ),
        switch(
            "ACC-2",
            "ACC-1",
            &[(LAPTOP, "Gi1/0/3", "10"), (NEWCOMER, "Gi1/0/2", "20")],
            &["Gi1/0/2", "Gi1/0/3"],
        ),
    ];
    let middle = vec![
        switch(
            "ACC-1",
            "ACC-2",
            &[(PRINTER, "Gi1/0/1", "10"), (LAPTOP, "Gi1/0/2", "10")],
            &["Gi1/0/1", "Gi1/0/2"],
        ),
        switch(
            "ACC-2",
            "ACC-1",
            &[(CAMERA, "Gi1/0/1", "30"), (LAPTOP, "Gi1/0/48", "10")],
            &["Gi1/0/1"],
        ),
    ];
    let oldest = vec![
        switch(
            "ACC-1",
            "ACC-2",
            &[
                (PRINTER, "Gi1/0/1", "10"),
                (LAPTOP, "Gi1/0/2", "10"),
                ("0000.5e00.53aa", "Gi1/0/3", "10"),
            ],
            &["Gi1/0/1", "Gi1/0/2", "Gi1/0/3"],
        ),
        switch("ACC-2", "ACC-1", &[(CAMERA, "Gi1/0/1", "30")], &["Gi1/0/1"]),
    ];
    vec![newest, middle, oldest]
}

fn as_runs(devices: &[Vec<DeviceIn>]) -> Vec<HistoryRun<'_>> {
    let ids = ["col-3", "col-2", "col-1"];
    devices
        .iter()
        .enumerate()
        .map(|(i, d)| HistoryRun {
            id: ids[i],
            source: "live",
            started_ms: 3_000_000 - i as i64 * 1_000_000,
            devices: d,
            in_part: Default::default(),
        })
        .collect()
}

fn track<'a>(
    h: &'a corelens_query::history::History,
    mac: &str,
) -> &'a corelens_query::history::Track {
    let key = corelens_topology::ifname::mac(mac).unwrap();
    h.endpoints
        .iter()
        .find(|t| t.key == key)
        .unwrap_or_else(|| {
            panic!(
                "{mac} has no track: {:?}",
                h.endpoints.iter().map(|t| &t.mac).collect::<Vec<_>>()
            )
        })
}

#[test]
fn a_mac_on_one_access_port_in_every_run_is_steady_and_lists_each_run() {
    let d = runs();
    let h = history(&as_runs(&d));
    assert_eq!(
        h.runs.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["col-3", "col-2", "col-1"]
    );
    let t = track(&h, PRINTER);
    assert_eq!(t.status, Status::Steady);
    assert_eq!(t.runs_seen, 3);
    assert_eq!(t.first_seen_ms, 1_000_000);
    assert_eq!(t.last_seen_ms, 3_000_000);
    let edge: Vec<(&str, &str, &str)> = t
        .sightings
        .iter()
        .filter(|s| s.seen == Seen::Edge)
        .map(|s| (s.run.as_str(), s.device.as_str(), s.port.as_str()))
        .collect();
    assert_eq!(
        edge,
        [
            ("col-3", "ACC-1", "Gi1/0/1"),
            ("col-2", "ACC-1", "Gi1/0/1"),
            ("col-1", "ACC-1", "Gi1/0/1")
        ]
    );
}

#[test]
fn a_mac_on_another_access_port_than_last_time_moved_and_an_uplink_is_not_a_place() {
    let d = runs();
    let h = history(&as_runs(&d));
    let t = track(&h, LAPTOP);
    assert_eq!(t.status, Status::Moved);
    let newest: Vec<(&str, &str, Seen)> = t
        .sightings
        .iter()
        .filter(|s| s.run == "col-3")
        .map(|s| (s.device.as_str(), s.port.as_str(), s.seen))
        .collect();
    assert!(
        newest.contains(&("ACC-2", "Gi1/0/3", Seen::Edge)),
        "{newest:?}"
    );
    assert!(
        newest.contains(&("ACC-1", "Gi1/0/48", Seen::Onward)),
        "{newest:?}"
    );
    assert_eq!(t.moves, 1, "one change of access port across the window");
}

#[test]
fn a_mac_only_in_the_newest_run_is_new_and_one_missing_from_it_is_gone() {
    let d = runs();
    let h = history(&as_runs(&d));
    assert_eq!(track(&h, NEWCOMER).status, Status::New);
    let cam = track(&h, CAMERA);
    assert_eq!(cam.status, Status::Gone);
    assert_eq!(cam.last_seen_ms, 2_000_000);
}

#[test]
fn a_mac_whose_switch_the_newest_run_did_not_collect_is_not_called_gone() {
    let mut d = runs();
    // The newest run did not reach ACC-2, where the camera was.
    d[0].retain(|x| x.device_id != "dev-acc-2");
    let h = history(&as_runs(&d));
    assert_eq!(track(&h, CAMERA).status, Status::NotRecollected);
}

#[test]
fn a_mac_on_a_switch_no_earlier_run_read_is_not_called_new() {
    let mut d = runs();
    // Only the newest run reached ACC-2, where the newcomer is: the earlier
    // runs never looked there, so they cannot say it was not there.
    d[1].retain(|x| x.device_id != "dev-acc-2");
    d[2].retain(|x| x.device_id != "dev-acc-2");
    let h = history(&as_runs(&d));
    assert_eq!(track(&h, NEWCOMER).status, Status::FirstRead);
    // A switch an earlier run did read still tells what is new on it.
    d[0][0].tables.get_mut("mac_table").unwrap().push(row(&[
        ("mac", "0000.5e00.5305"),
        ("interface", "Gi1/0/4"),
        ("vlan", "10"),
    ]));
    let h = history(&as_runs(&d));
    assert_eq!(track(&h, "0000.5e00.5305").status, Status::New);
}

#[test]
fn with_one_run_nothing_is_new() {
    let d = runs();
    let h = history(&as_runs(&d[..1]));
    assert_eq!(track(&h, NEWCOMER).status, Status::Steady);
}

#[test]
fn a_switch_own_and_a_virtual_router_mac_are_not_endpoints() {
    let mut d = runs();
    d[0][0].tables.get_mut("mac_table").unwrap().extend([
        row(&[
            ("mac", "0000.0c07.ac0a"),
            ("interface", "Gi1/0/48"),
            ("vlan", "10"),
        ]),
        row(&[
            ("mac", "0000.5e00.53ff"),
            ("interface", "CPU"),
            ("vlan", "10"),
        ]),
        row(&[
            ("mac", "0100.5e00.0001"),
            ("interface", "Gi1/0/1"),
            ("vlan", "10"),
        ]),
        row(&[
            ("mac", "0000.5e00.53fe"),
            ("interface", "Gi1/0/48"),
            ("vlan", "10"),
        ]),
    ]);
    // ACC-2's own VLAN interface, learned by ACC-1 on its uplink.
    d[0][1]
        .tables
        .get_mut("interface")
        .unwrap()
        .push(row(&[("name", "Vlan10"), ("mac", "0000.5e00.53fe")]));
    let h = history(&as_runs(&d));
    for m in [
        "00000c07ac0a",
        "00005e0053ff",
        "01005e000001",
        "00005e0053fe",
    ] {
        assert!(
            !h.endpoints.iter().any(|t| t.key == m),
            "{m} is not an endpoint"
        );
    }
}

#[test]
fn an_address_is_taken_from_the_arp_table_of_the_same_run() {
    let mut d = runs();
    d[0][0].tables.insert(
        "arp".into(),
        vec![row(&[
            ("ip", "192.0.2.60"),
            ("mac", PRINTER),
            ("interface", "Vlan10"),
        ])],
    );
    let h = history(&as_runs(&d));
    let t = track(&h, PRINTER);
    assert_eq!(t.ips, ["192.0.2.60"]);
    assert_eq!(t.sightings[0].ip, "192.0.2.60");
    assert!(
        t.sightings[1].ip.is_empty(),
        "the older run held no ARP entry for it"
    );
}

#[test]
fn a_client_a_controller_recorded_is_its_own_class_and_never_moves() {
    let mut d = runs();
    let ep = |ssid: &str| {
        vec![row(&[
            ("mac", "0000.5e00.5399"),
            ("ip", "198.51.100.20"),
            ("switch", "AP-LOBBY"),
            ("port", ssid),
            ("seen_via", "wireless client"),
        ])]
    };
    d[0][1].tables.insert("endpoint".into(), ep("CORP-WIFI"));
    d[1][1].tables.insert("endpoint".into(), ep("GUEST-WIFI"));
    let h = history(&as_runs(&d));
    let t = track(&h, "0000.5e00.5399");
    assert!(t
        .sightings
        .iter()
        .all(|s| s.seen == Seen::Recorded && s.wireless));
    assert_eq!(
        t.status,
        Status::Steady,
        "roaming between networks is not a move"
    );
    assert_eq!(t.moves, 0);
    assert_eq!(t.sightings[0].port, "AP-LOBBY CORP-WIFI");
}

#[test]
fn an_access_port_that_learned_nothing_and_was_down_counts_its_runs() {
    let d = runs();
    let h = history(&as_runs(&d));
    let port = |dev: &str, p: &str| {
        h.ports
            .iter()
            .find(|x| x.device == dev && x.port == p)
            .unwrap_or_else(|| {
                panic!(
                    "{dev} {p}: {:?}",
                    h.ports
                        .iter()
                        .map(|x| format!("{} {}", x.device, x.port))
                        .collect::<Vec<_>>()
                )
            })
    };
    let idle = port("ACC-1", "GigabitEthernet1/0/4");
    assert_eq!(idle.unused_runs, 3);
    assert_eq!(idle.unused_since_ms, Some(1_000_000));
    assert_eq!(idle.last_used_ms, None);
    let once = port("ACC-1", "GigabitEthernet1/0/3");
    assert_eq!(once.unused_runs, 2);
    assert_eq!(once.last_used_ms, Some(1_000_000));
    assert_eq!(port("ACC-1", "GigabitEthernet1/0/1").unused_runs, 0);
    // The uplink and the VLAN interface are not access ports.
    assert!(!h
        .ports
        .iter()
        .any(|x| x.port.contains("1/0/48") || x.port.starts_with("Vlan")));
}

#[test]
fn a_run_that_did_not_read_a_switch_mac_table_ends_the_count() {
    let mut d = runs();
    d[1][0].tables.remove("mac_table");
    let h = history(&as_runs(&d));
    let idle = h
        .ports
        .iter()
        .find(|x| x.device == "ACC-1" && x.port == "GigabitEthernet1/0/4")
        .unwrap();
    assert_eq!(
        idle.unused_runs, 1,
        "the middle run says nothing of that port"
    );
}

/// A switch learns its neighbours' own addresses, and which are a device's
/// own is read from that device. A run that did not get to the device has
/// them in the tables of the ones it did read, and still they are not
/// things plugged in: another run says whose they are.
#[test]
fn a_device_s_own_mac_is_no_endpoint_in_a_run_that_did_not_read_the_device() {
    let mut d = runs();
    let own = "0000.5e00.53fe";
    // The oldest run read ACC-1 alone, which learned ACC-2's address.
    d[2].truncate(1);
    d[2][0].tables.get_mut("mac_table").unwrap().push(row(&[
        ("mac", own),
        ("interface", "Gi1/0/48"),
        ("vlan", "10"),
    ]));
    for run in &mut d[..2] {
        run[1]
            .tables
            .get_mut("interface")
            .unwrap()
            .push(row(&[("name", "Vlan10"), ("mac", own)]));
    }
    let h = history(&as_runs(&d));
    assert!(!h.endpoints.iter().any(|t| t.key == "00005e0053fe"));
}

/// A device a run read in part says nothing of what is gone from it or
/// unused on it, and does not end a count either.
#[test]
fn a_device_read_in_part_takes_no_part_in_what_is_gone_or_unused() {
    let d = runs();
    let mut read = as_runs(&d);
    // The newest run's session with ACC-2 failed part-way.
    read[0].in_part.insert("dev-acc-2".into());
    let h = history(&read);
    assert_eq!(track(&h, CAMERA).status, Status::NotRecollected);

    // So did the middle run's with ACC-1, which lists every port down.
    let mut read = as_runs(&d);
    read[1].in_part.insert("dev-acc-1".into());
    let h = history(&read);
    let idle = h
        .ports
        .iter()
        .find(|x| x.device == "ACC-1" && x.port == "GigabitEthernet1/0/4")
        .unwrap();
    assert_eq!(idle.unused_runs, 2, "the two runs that read it whole");
    assert_eq!(idle.unused_since_ms, Some(1_000_000));
}

#[test]
fn a_known_list_entry_is_a_mac_or_a_maker_prefix_however_it_is_written() {
    assert_eq!(
        known_entry("00:00:5E:00:53:01").as_deref(),
        Some("00005e005301")
    );
    assert_eq!(
        known_entry("0000.5e00.5301").as_deref(),
        Some("00005e005301")
    );
    assert_eq!(known_entry("00-00-5e").as_deref(), Some("00005e"));
    assert_eq!(known_entry("00005E").as_deref(), Some("00005e"));
    for bad in [
        "",
        "00:00:5e:00",
        "printer",
        "00:00:5e:00:53:01:02",
        "zz:zz:zz",
    ] {
        assert_eq!(known_entry(bad), None, "{bad}");
    }
    let list = vec!["00005e005301".to_string(), "0050c2".to_string()];
    assert_eq!(
        known_match("00:00:5e:00:53:01", &list),
        Some("00005e005301")
    );
    assert_eq!(known_match("0050.c200.0001", &list), Some("0050c2"));
    assert_eq!(known_match("00-00-5E-00-53-02", &list), None);
    assert_eq!(known_match("not a mac", &list), None);
}
