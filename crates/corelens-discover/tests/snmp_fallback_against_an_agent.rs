//! The SNMP fallback read end to end, over UDP, from a small
//! SNMPv2c agent written here — Get and GetNext over a table held in order,
//! answered in BER by hand. The agent's rows follow the MIBs' definitions,
//! not a capture; invented names, documentation addresses, an
//! obviously fake community.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use corelens_discover::snmp::SnmpAuth;
use corelens_discover::snmp_collect::read_for_collection;
use snmp2::{MessageType, Pdu, Value};

mod support;

#[derive(Clone)]
enum V {
    Int(i64),
    Oct(Vec<u8>),
    Ip([u8; 4]),
    Oid(Vec<u64>),
    Ticks(u32),
}

fn len(out: &mut Vec<u8>, n: usize) {
    if n < 128 {
        out.push(n as u8);
    } else {
        let bytes: Vec<u8> = n
            .to_be_bytes()
            .iter()
            .copied()
            .skip_while(|b| *b == 0)
            .collect();
        out.push(0x80 | bytes.len() as u8);
        out.extend(bytes);
    }
}

fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    len(&mut out, body.len());
    out.extend_from_slice(body);
    out
}

fn int_body(n: i64) -> Vec<u8> {
    let mut b = n.to_be_bytes().to_vec();
    while b.len() > 1 && ((b[0] == 0 && b[1] & 0x80 == 0) || (b[0] == 0xff && b[1] & 0x80 != 0)) {
        b.remove(0);
    }
    b
}

fn oid_body(o: &[u64]) -> Vec<u8> {
    let mut out = vec![(o[0] * 40 + o[1]) as u8];
    for &arc in &o[2..] {
        let mut stack = vec![(arc & 0x7f) as u8];
        let mut a = arc >> 7;
        while a > 0 {
            stack.push(0x80 | (a & 0x7f) as u8);
            a >>= 7;
        }
        stack.reverse();
        out.extend(stack);
    }
    out
}

fn value(v: Option<&V>, end: bool) -> Vec<u8> {
    match v {
        None if end => tlv(0x82, &[]), // endOfMibView
        None => tlv(0x81, &[]),        // noSuchInstance
        Some(V::Int(n)) => tlv(0x02, &int_body(*n)),
        Some(V::Oct(b)) => tlv(0x04, b),
        Some(V::Ip(a)) => tlv(0x40, a),
        Some(V::Oid(o)) => tlv(0x06, &oid_body(o)),
        Some(V::Ticks(t)) => tlv(0x43, &int_body(i64::from(*t))),
    }
}

fn parse_oid(s: &str) -> Vec<u64> {
    s.split('.')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect()
}

fn o(s: &str) -> Vec<u64> {
    parse_oid(s)
}

fn table() -> BTreeMap<Vec<u64>, V> {
    let t = |s: &str| V::Oct(s.as_bytes().to_vec());
    let mut m = BTreeMap::new();
    // System group.
    m.insert(
        o("1.3.6.1.2.1.1.1.0"),
        t("Cisco IOS Software, C2960X Software, Version 15.2(4)E7"),
    );
    m.insert(o("1.3.6.1.2.1.1.2.0"), V::Oid(o("1.3.6.1.4.1.9.1.1208")));
    m.insert(o("1.3.6.1.2.1.1.3.0"), V::Ticks(123_456));
    m.insert(o("1.3.6.1.2.1.1.5.0"), t("SNMP-SW"));
    m.insert(o("1.3.6.1.2.1.1.6.0"), t("lab rack 1"));
    m.insert(o("1.3.6.1.2.1.1.7.0"), V::Int(6));
    // ENTITY-MIB: one chassis.
    m.insert(o("1.3.6.1.2.1.47.1.1.1.1.5.1"), V::Int(3));
    m.insert(o("1.3.6.1.2.1.47.1.1.1.1.11.1"), t("FAKESNMP001"));
    m.insert(o("1.3.6.1.2.1.47.1.1.1.1.13.1"), t("WS-C2960X-24TS-L"));
    // ifName.
    m.insert(o("1.3.6.1.2.1.31.1.1.1.1.5"), t("Vlan10"));
    m.insert(o("1.3.6.1.2.1.31.1.1.1.1.10101"), t("Gi1/0/1"));
    // BRIDGE-MIB: bridge port 1 is Gi1/0/1; one MAC learned there.
    m.insert(o("1.3.6.1.2.1.17.1.4.1.2.1"), V::Int(10101));
    m.insert(o("1.3.6.1.2.1.17.4.3.1.2.0.0.0.0.0.85"), V::Int(1));
    m.insert(o("1.3.6.1.2.1.17.4.3.1.3.0.0.0.0.0.85"), V::Int(3));
    // CISCO-CDP-MIB: SW2 on Gi1/0/1.
    m.insert(
        o("1.3.6.1.4.1.9.9.23.1.2.1.1.4.10101.1"),
        V::Oct(vec![192, 0, 2, 2]),
    );
    m.insert(
        o("1.3.6.1.4.1.9.9.23.1.2.1.1.6.10101.1"),
        t("SW2.lab.example.net"),
    );
    m.insert(
        o("1.3.6.1.4.1.9.9.23.1.2.1.1.7.10101.1"),
        t("GigabitEthernet1/0/2"),
    );
    m.insert(
        o("1.3.6.1.4.1.9.9.23.1.2.1.1.8.10101.1"),
        t("cisco WS-C2960X-24TS-L"),
    );
    // IP-FORWARD-MIB ipCidrRouteTable: the connected VLAN and a default route.
    for (idx, ifx, ty, proto) in [
        ("192.0.2.0.255.255.255.0.0.0.0.0.0", 5, 3, 2),
        ("0.0.0.0.0.0.0.0.0.192.0.2.254", 5, 4, 3),
    ] {
        m.insert(o(&format!("1.3.6.1.2.1.4.24.4.1.5.{idx}")), V::Int(ifx));
        m.insert(o(&format!("1.3.6.1.2.1.4.24.4.1.6.{idx}")), V::Int(ty));
        m.insert(o(&format!("1.3.6.1.2.1.4.24.4.1.7.{idx}")), V::Int(proto));
    }
    // IP-MIB: the switch's own address, and one ARP entry.
    m.insert(o("1.3.6.1.2.1.4.20.1.2.192.0.2.10"), V::Int(5));
    m.insert(
        o("1.3.6.1.2.1.4.20.1.3.192.0.2.10"),
        V::Ip([255, 255, 255, 0]),
    );
    m.insert(
        o("1.3.6.1.2.1.4.22.1.2.5.192.0.2.77"),
        V::Oct(vec![0, 0, 0, 0, 0, 0x77]),
    );
    m
}

/// A v2c agent: Get and GetNext, the community checked.
async fn agent(community: &'static str) -> u16 {
    agent_with(
        BTreeMap::from([(community.to_string(), table())]),
        Arc::new(std::sync::Mutex::new(Vec::new())),
    )
    .await
}

/// A v2c agent answering each community from its own table, as a Cisco
/// switch answers `community@vlan` from that VLAN's BRIDGE-MIB, and
/// writing down every OID it is asked, in order.
/// Every OID asked, with the community it was asked in.
type Asked = Arc<std::sync::Mutex<Vec<(String, Vec<u64>)>>>;

async fn agent_with(tables: BTreeMap<String, BTreeMap<Vec<u64>, V>>, asked_log: Asked) -> u16 {
    agent_noting_the_unanswered(
        tables,
        asked_log,
        Arc::new(std::sync::Mutex::new(Vec::new())),
    )
    .await
}

/// [`agent_with`], also writing down every request it left unanswered, by
/// the community it was sent in.
async fn agent_noting_the_unanswered(
    tables: BTreeMap<String, BTreeMap<Vec<u64>, V>>,
    asked_log: Asked,
    unanswered: Arc<std::sync::Mutex<Vec<String>>>,
) -> u16 {
    let sock = Arc::new(tokio::net::UdpSocket::bind(("127.0.0.1", 0)).await.unwrap());
    let port = sock.local_addr().unwrap().port();
    tokio::spawn(async move {
        let mut buf = vec![0u8; 65_535];
        loop {
            let Ok((n, from)) = sock.recv_from(&mut buf).await else {
                return;
            };
            let Ok(pdu) = Pdu::from_bytes(&buf[..n]) else {
                continue;
            };
            let Some((community, data)) =
                tables.iter().find(|(c, _)| pdu.community == c.as_bytes())
            else {
                unanswered
                    .lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(pdu.community).into_owned());
                continue; // a wrong community is not answered, as agents do
            };
            let community = community.clone();
            let next = matches!(pdu.message_type, MessageType::GetNextRequest);
            let mut binds = Vec::new();
            for (oid, _v) in pdu.varbinds.clone() {
                let asked = parse_oid(&oid.to_string());
                asked_log
                    .lock()
                    .unwrap()
                    .push((community.clone(), asked.clone()));
                let (at, val) = if next {
                    match data
                        .range((
                            std::ops::Bound::Excluded(asked.clone()),
                            std::ops::Bound::Unbounded,
                        ))
                        .next()
                    {
                        Some((k, v)) => (k.clone(), Some(v)),
                        None => (asked.clone(), None),
                    }
                } else {
                    (asked.clone(), data.get(&asked))
                };
                let mut vb = tlv(0x06, &oid_body(&at));
                vb.extend(value(val, next));
                binds.extend(tlv(0x30, &vb));
            }
            let mut body = tlv(0x02, &int_body(i64::from(pdu.req_id)));
            body.extend(tlv(0x02, &[0]));
            body.extend(tlv(0x02, &[0]));
            body.extend(tlv(0x30, &binds));
            let mut msg = tlv(0x02, &[1]); // v2c
            msg.extend(tlv(0x04, community.as_bytes()));
            msg.extend(tlv(0xa2, &body));
            let _ = sock.send_to(&tlv(0x30, &msg), from).await;
            let _ = Value::Null; // the library's own value type is only read here
        }
    });
    port
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_device_ssh_could_not_open_is_read_over_snmp_into_the_collections_tables() {
    let port = agent("not-a-real-community").await;
    let auth = SnmpAuth::V2c {
        community: "not-a-real-community".into(),
    };
    let tables = read_for_collection("127.0.0.1", port, &auth, Duration::from_secs(2))
        .await
        .expect("the agent answers");
    let by = |id: &str| {
        tables
            .iter()
            .find(|t| t.id == id)
            .unwrap_or_else(|| panic!("no {id}"))
    };
    let sys = &by("snmp_system").rows[0];
    assert_eq!(sys["hostname"], "SNMP-SW");
    assert_eq!(sys["serial"][0], "FAKESNMP001");
    assert_eq!(sys["model"], "WS-C2960X-24TS-L");
    let cdp = &by("snmp_cdp").rows;
    assert_eq!(cdp.len(), 1, "{cdp:?}");
    assert_eq!(
        (
            cdp[0]["local_interface"].as_str(),
            cdp[0]["neighbor_name"].as_str(),
            cdp[0]["mgmt_address"].as_str()
        ),
        (
            Some("Gi1/0/1"),
            Some("SW2.lab.example.net"),
            Some("192.0.2.2")
        )
    );
    let routes = &by("snmp_routes").rows;
    assert_eq!(routes.len(), 2, "{routes:?}");
    assert!(routes.iter().any(|r| r["network"] == "0.0.0.0"
        && r["next_hop"] == "192.0.2.254"
        && r["protocol"] == "static"));
    assert!(routes.iter().any(|r| r["network"] == "192.0.2.0"
        && r["protocol"] == "connected"
        && r["interface"] == "Vlan10"));
    let addrs = &by("snmp_addresses").rows;
    assert_eq!(addrs[0]["netmask"], "255.255.255.0");
    let macs = &by("snmp_bridge").rows;
    assert!(
        macs.iter()
            .any(|m| m["mac_address"] == "000000000055" && m["interface"] == "Gi1/0/1"),
        "{macs:?}"
    );
    let arp = &by("snmp_arp").rows;
    assert!(
        arp.iter().any(|a| a["ip_address"] == "192.0.2.77"),
        "{arp:?}"
    );
    // The wrong community is an error, not an empty device.
    let wrong = SnmpAuth::V2c {
        community: "wrong-community-fixture".into(),
    };
    assert!(
        read_for_collection("127.0.0.1", port, &wrong, Duration::from_millis(400))
            .await
            .is_err()
    );
}

/// The switch above with more VLANs than VLAN 1, as Cisco's BRIDGE-MIB
/// keeps them: VLAN 20's forwarding table only in the `@20` community,
/// CISCO-VTP-MIB listing VLANs 1, 20 and the reserved 1002 as operational.
/// Its Q-BRIDGE table learns VLAN 30 into filtering database 5, and LLDP
/// numbers its local port 7, which is no ifIndex: the port's description
/// is the interface's. From the MIBs' definitions and Cisco's
/// documentation of community string indexing, not a capture.
fn vlan_tables() -> BTreeMap<String, BTreeMap<Vec<u64>, V>> {
    let t = |s: &str| V::Oct(s.as_bytes().to_vec());
    let mut base = table();
    base.insert(o("1.3.6.1.2.1.2.2.1.2.10101"), t("GigabitEthernet1/0/1"));
    for vlan in [1, 20, 1002] {
        base.insert(
            o(&format!("1.3.6.1.4.1.9.9.46.1.3.1.1.2.1.{vlan}")),
            V::Int(1),
        );
    }
    base.insert(o("1.3.6.1.2.1.17.7.1.2.2.1.2.5.0.0.0.0.0.102"), V::Int(1));
    base.insert(o("1.3.6.1.2.1.17.7.1.2.2.1.3.5.0.0.0.0.0.102"), V::Int(3));
    base.insert(o("1.3.6.1.2.1.17.7.1.4.2.1.3.0.30"), V::Int(5));
    base.insert(o("1.0.8802.1.1.2.1.3.7.1.2.7"), V::Int(7));
    base.insert(o("1.0.8802.1.1.2.1.3.7.1.3.7"), t("7"));
    base.insert(o("1.0.8802.1.1.2.1.3.7.1.4.7"), t("GigabitEthernet1/0/1"));
    base.insert(o("1.0.8802.1.1.2.1.4.1.1.4.0.7.1"), V::Int(4));
    base.insert(
        o("1.0.8802.1.1.2.1.4.1.1.5.0.7.1"),
        V::Oct(vec![0, 0, 0, 0, 0x33, 0x01]),
    );
    base.insert(o("1.0.8802.1.1.2.1.4.1.1.6.0.7.1"), V::Int(5));
    base.insert(o("1.0.8802.1.1.2.1.4.1.1.7.0.7.1"), t("Gi1/0/3"));
    base.insert(o("1.0.8802.1.1.2.1.4.1.1.9.0.7.1"), t("SW3"));
    let mut vlan20 = BTreeMap::new();
    vlan20.insert(o("1.3.6.1.2.1.17.1.4.1.2.1"), V::Int(10101));
    vlan20.insert(o("1.3.6.1.2.1.17.4.3.1.2.0.0.0.0.0.136"), V::Int(1));
    vlan20.insert(o("1.3.6.1.2.1.17.4.3.1.3.0.0.0.0.0.136"), V::Int(3));
    BTreeMap::from([
        ("not-a-real-community".to_string(), base),
        ("not-a-real-community@20".to_string(), vlan20),
    ])
}

fn under(oid: &[u64], prefix: &str) -> bool {
    oid.starts_with(&o(prefix))
}

/// Each VLAN's forwarding table is read in that VLAN's community and
/// carries its VLAN; a Q-BRIDGE row's filtering database is turned into its
/// VLAN; LLDP's local port is found by its description among the switch's
/// own interfaces; and the forwarding tables are read straight after the
/// ARP table, each table with the time it was read.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn forwarding_tables_are_read_per_vlan_straight_after_arp() {
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let port = agent_with(vlan_tables(), log.clone()).await;
    let auth = SnmpAuth::V2c {
        community: "not-a-real-community".into(),
    };
    let tables = read_for_collection("127.0.0.1", port, &auth, Duration::from_secs(2))
        .await
        .expect("the agent answers");
    let by = |id: &str| {
        tables
            .iter()
            .find(|t| t.id == id)
            .unwrap_or_else(|| panic!("no {id}"))
    };
    let macs = &by("snmp_bridge").rows;
    let row = |m: &str| {
        macs.iter()
            .find(|r| r["mac_address"] == m)
            .unwrap_or_else(|| panic!("{m}: {macs:?}"))
    };
    assert_eq!(
        (
            row("000000000088")["interface"].as_str(),
            row("000000000088")["vlan"].as_str()
        ),
        (Some("Gi1/0/1"), Some("20")),
        "VLAN 20's table, read in its own community"
    );
    assert_eq!(
        row("000000000066")["vlan"].as_str(),
        Some("30"),
        "filtering database 5 is VLAN 30"
    );
    let lldp = &by("snmp_lldp").rows;
    assert_eq!(lldp.len(), 1, "{lldp:?}");
    assert_eq!(
        lldp[0]["local_interface"].as_str(),
        Some("Gi1/0/1"),
        "local port 7 is the port its description names"
    );
    let asked = log.lock().unwrap().clone();
    assert!(
        !asked
            .iter()
            .any(|(c, _)| c.ends_with("@1002") || c.ends_with("@1")),
        "VLAN 1 and the reserved VLANs are not asked again"
    );
    let base: Vec<&Vec<u64>> = asked
        .iter()
        .filter(|(c, _)| c == "not-a-real-community")
        .map(|(_, o)| o)
        .collect();
    let last_arp = base
        .iter()
        .rposition(|x| under(x, "1.3.6.1.2.1.4.22"))
        .expect("the ARP table was read");
    let first_fdb = base
        .iter()
        .position(|x| under(x, "1.3.6.1.2.1.17.4.3"))
        .expect("the forwarding table was read");
    assert!(last_arp < first_fdb, "ARP before the forwarding table");
    assert!(
        base[last_arp + 1..first_fdb]
            .iter()
            .all(|x| under(x, "1.3.6.1.2.1.17") || under(x, "1.3.6.1.2.1.31.1.1.1.1")),
        "nothing else between them: {:?}",
        &base[last_arp + 1..first_fdb]
    );
    assert!(by("snmp_arp").read_ms > 0 && by("snmp_bridge").read_ms >= by("snmp_arp").read_ms);
}

/// A MAC the plain BRIDGE-MIB read lists without a VLAN, and VLAN 20's
/// context lists on the same port, is kept once, with VLAN 20.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mac_also_read_in_a_vlan_context_takes_that_vlan() {
    let mut tables = vlan_tables();
    let vlan20 = tables.get_mut("not-a-real-community@20").unwrap();
    vlan20.insert(o("1.3.6.1.2.1.17.4.3.1.2.0.0.0.0.0.85"), V::Int(1));
    vlan20.insert(o("1.3.6.1.2.1.17.4.3.1.3.0.0.0.0.0.85"), V::Int(3));
    let port = agent_with(tables, Arc::new(std::sync::Mutex::new(Vec::new()))).await;
    let auth = SnmpAuth::V2c {
        community: "not-a-real-community".into(),
    };
    let tables = read_for_collection("127.0.0.1", port, &auth, Duration::from_secs(2))
        .await
        .expect("the agent answers");
    let macs = &tables.iter().find(|t| t.id == "snmp_bridge").unwrap().rows;
    let rows: Vec<_> = macs
        .iter()
        .filter(|r| r["mac_address"] == "000000000055")
        .collect();
    assert_eq!(rows.len(), 1, "{macs:?}");
    assert_eq!(rows[0]["vlan"].as_str(), Some("20"), "{macs:?}");
}

/// An agent that lists many operational VLANs but does not answer
/// `community@vlan` at all, as one without community string indexing
/// does, is not asked VLAN after VLAN until every walk has timed out: the
/// first context that does not answer ends the per-VLAN reads.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn vlan_contexts_that_do_not_answer_are_given_up_on() {
    let mut base = table();
    for vlan in 2..=40 {
        base.insert(
            o(&format!("1.3.6.1.4.1.9.9.46.1.3.1.1.2.1.{vlan}")),
            V::Int(1),
        );
    }
    let unanswered = Arc::new(std::sync::Mutex::new(Vec::new()));
    let port = agent_noting_the_unanswered(
        BTreeMap::from([("not-a-real-community".to_string(), base)]),
        Arc::new(std::sync::Mutex::new(Vec::new())),
        Arc::clone(&unanswered),
    )
    .await;
    let auth = SnmpAuth::V2c {
        community: "not-a-real-community".into(),
    };
    // The wait is counted below, not timed, so it need not be short: it is
    // long enough that the agent's answers are never taken for silence.
    let tables = read_for_collection("127.0.0.1", port, &auth, Duration::from_secs(2))
        .await
        .expect("the agent answers");
    // Counted rather than timed: each request left unanswered costs one
    // timeout, so one is the whole of the wait, however busy the machine.
    let silent: Vec<String> = unanswered
        .lock()
        .unwrap()
        .iter()
        .filter(|c| c.contains('@'))
        .cloned()
        .collect();
    assert_eq!(
        silent.len(),
        1,
        "39 silent VLAN contexts were asked {} times: {silent:?}",
        silent.len()
    );
    let macs = &tables.iter().find(|t| t.id == "snmp_bridge").unwrap().rows;
    assert!(
        macs.iter().any(|m| m["mac_address"] == "000000000055"),
        "the plain table is still read: {macs:?}"
    );
}

/// What the device says about where it is, sysLocation, reaches the crawled
/// device as it was typed on the device: free text, not parsed into a rack
/// or a U, so the review can offer it and the person decide.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_device_read_over_snmp_keeps_its_own_location() {
    let port = agent("not-a-real-community").await;
    let auth = SnmpAuth::V2c {
        community: "not-a-real-community".into(),
    };
    let identity =
        corelens_discover::snmp::identify("127.0.0.1", port, &auth, Duration::from_secs(2))
            .await
            .expect("the agent answers");
    let device = corelens_discover::crawl::device_from_snmp(
        "127.0.0.1",
        0,
        identity,
        corelens_discover::snmp_topology::SnmpTopology::default(),
        &std::collections::HashMap::new(),
        None,
    )
    .expect("the agent names the device");
    assert_eq!(device.hostname, "SNMP-SW");
    assert_eq!(device.location.as_deref(), Some("lab rack 1"));
    // It travels to the interface under its own name.
    let json = serde_json::to_value(&device).unwrap();
    assert_eq!(json["location"], "lab rack 1");
    // Read in full, it says nothing of a reading cut short.
    assert!(json.get("incomplete").is_none(), "{json}");
}

/// A TCP port on the loopback that refuses every connection for as long as
/// the socket is held: bound, never listening.
fn refusing_port() -> (u16, tokio::net::TcpSocket) {
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    (socket.local_addr().unwrap().port(), socket)
}

/// A crawl of one address that refuses a login and answers SNMP on
/// `snmp_port`, with one device's time set to `per_host`.
async fn crawl_refused_at_login(
    ssh_port: u16,
    snmp_port: u16,
    per_host: Duration,
    cancel: tokio_util::sync::CancellationToken,
) -> corelens_discover::crawl::CrawlResult {
    use corelens_discover::crawl::{crawl, CrawlOptions};
    use corelens_discover::ssh::{Credentials, Secret, SshOptions};
    let options = CrawlOptions {
        ssh: SshOptions {
            port: ssh_port,
            connect_timeout: Duration::from_secs(2),
            ..SshOptions::default()
        },
        snmp: vec![SnmpAuth::V2c {
            community: "not-a-real-community".into(),
        }],
        snmp_port,
        snmp_timeout: Duration::from_secs(1),
        per_host_timeout: per_host,
        max_hops: 0,
        ..Default::default()
    };
    let (tx, mut rx) = tokio::sync::mpsc::channel(256);
    tokio::spawn(async move { while rx.recv().await.is_some() {} });
    crawl(
        "127.0.0.1",
        Credentials {
            username: "admin".into(),
            password: Secret::new("not-a-real-password"),
            enable_password: None,
        },
        options,
        Arc::new(std::sync::Mutex::new(
            corelens_discover::hostkeys::HostKeyStore::new(),
        )),
        tx,
        cancel,
    )
    .await
}

/// An address that only a scan found, which takes a connection and no
/// login and which nothing describes as a network device, is not sent the
/// run's SNMP login: the agent there is never asked. The address the person
/// named is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scan_answer_nothing_describes_is_not_sent_the_snmp_login() {
    use corelens_discover::crawl::{crawl, CrawlOptions};
    use corelens_discover::ssh::{Credentials, Secret, SshOptions};
    // Something on 127.0.0.1 that takes a connection on the login port and
    // says nothing an SSH client can use: a host, not a device.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ssh_port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            drop(stream);
        }
    });
    let asked: Asked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let snmp_port = agent_with(
        BTreeMap::from([("not-a-real-community".to_string(), table())]),
        Arc::clone(&asked),
    )
    .await;
    let options = CrawlOptions {
        ssh: SshOptions {
            port: ssh_port,
            connect_timeout: Duration::from_secs(2),
            ..SshOptions::default()
        },
        snmp: vec![SnmpAuth::V2c {
            community: "not-a-real-community".into(),
        }],
        snmp_port,
        snmp_timeout: Duration::from_secs(1),
        per_host_timeout: Duration::from_secs(20),
        retries: 0,
        max_hops: 0,
        scan_subnets: corelens_discover::subnetscan::parse_scan_subnets(&["127.0.0.0/30".into()])
            .unwrap(),
        ..Default::default()
    };
    let (tx, mut rx) = tokio::sync::mpsc::channel(256);
    tokio::spawn(async move { while rx.recv().await.is_some() {} });
    // The seed is another address, where nothing listens at all.
    let result = crawl(
        "127.0.0.2",
        Credentials {
            username: "admin".into(),
            password: Secret::new("not-a-real-password"),
            enable_password: None,
        },
        options,
        Arc::new(std::sync::Mutex::new(
            corelens_discover::hostkeys::HostKeyStore::new(),
        )),
        tx,
        tokio_util::sync::CancellationToken::new(),
    )
    .await;
    assert!(
        result.failures.iter().any(|f| f.address == "127.0.0.1"),
        "the scan's answer was dialled: {:?}",
        result.failures
    );
    assert!(
        asked.lock().unwrap().is_empty(),
        "the agent was asked: {:?}",
        asked.lock().unwrap()
    );
    assert!(result.devices.is_empty(), "{:?}", result.devices);
}

/// An agent that names itself and then answers every table a row at a time
/// without end holds its device no longer than one device may take: it is
/// reached over SNMP with what was read by then.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agent_that_never_finishes_its_tables_is_given_one_devices_time() {
    let (ssh_port, _held) = refusing_port();
    let snmp_port = support::endless_entity_agent(
        "not-a-real-community",
        "ENDLESS-SW",
        Duration::from_millis(20),
    )
    .await;
    let began = std::time::Instant::now();
    let result = tokio::time::timeout(
        Duration::from_secs(40),
        crawl_refused_at_login(
            ssh_port,
            snmp_port,
            Duration::from_secs(3),
            tokio_util::sync::CancellationToken::new(),
        ),
    )
    .await
    .expect("the tables were read without a limit");
    assert!(
        began.elapsed() < Duration::from_secs(20),
        "{:?}",
        began.elapsed()
    );
    assert_eq!(
        result
            .devices
            .iter()
            .map(|d| d.hostname.as_str())
            .collect::<Vec<_>>(),
        ["ENDLESS-SW"],
        "{:?}",
        result.failures
    );
    assert!(result.failures.is_empty(), "{:?}", result.failures);
    // It says its reading was cut by the time one device may take, and
    // what was not read by then: its inventory never ended, and its tables
    // were not asked for after it.
    let said = serde_json::to_value(&result.devices[0]).unwrap();
    assert_eq!(
        said["incomplete"],
        serde_json::json!({
            "reason": "time-limit",
            "notRead": ["model and serial", "MAC table", "neighbours"]
        })
    );
}

/// A run stopped while a device's tables are still being read over SNMP
/// keeps the device: it was identified, and is not in neither list.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_device_identified_over_snmp_survives_the_run_being_stopped() {
    let (ssh_port, _held) = refusing_port();
    let snmp_port = support::endless_entity_agent(
        "not-a-real-community",
        "STOPPED-SW",
        Duration::from_millis(20),
    )
    .await;
    let cancel = tokio_util::sync::CancellationToken::new();
    let stopper = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(4)).await;
        stopper.cancel();
    });
    let result = tokio::time::timeout(
        Duration::from_secs(40),
        crawl_refused_at_login(ssh_port, snmp_port, Duration::from_secs(300), cancel),
    )
    .await
    .expect("Stop ended the run");
    assert!(result.cancelled);
    let reached: Vec<&str> = result.devices.iter().map(|d| d.hostname.as_str()).collect();
    let failed: Vec<&str> = result.failures.iter().map(|f| f.address.as_str()).collect();
    assert_eq!(
        (reached, failed),
        (vec!["STOPPED-SW"], vec![]),
        "identified before the stop, so reached"
    );
    // And it says the stop cut its reading, and what was not read by then.
    let said = serde_json::to_value(&result.devices[0]).unwrap();
    assert_eq!(
        said["incomplete"],
        serde_json::json!({
            "reason": "stopped",
            "notRead": ["model and serial", "MAC table", "neighbours"]
        })
    );
}

/// An agent that names itself and then answers nothing is not asked table
/// after table, each for the whole time a request may take: after two in a
/// row met with silence the rest are left, and the device is what it said
/// it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agent_that_goes_silent_is_not_asked_for_every_table() {
    let (ssh_port, _held) = refusing_port();
    let snmp_port = support::naming_then_silent_agent("not-a-real-community", "QUIET-SW").await;
    let began = std::time::Instant::now();
    let result = tokio::time::timeout(
        Duration::from_secs(40),
        crawl_refused_at_login(
            ssh_port,
            snmp_port,
            Duration::from_secs(300),
            tokio_util::sync::CancellationToken::new(),
        ),
    )
    .await
    .expect("the run ended");
    assert_eq!(
        result
            .devices
            .iter()
            .map(|d| d.hostname.as_str())
            .collect::<Vec<_>>(),
        ["QUIET-SW"],
        "{:?}",
        result.failures
    );
    // Its time had not run out and nobody stopped the run: an agent that
    // stops answering is not a reading cut short by either.
    assert!(result.devices[0].details.incomplete.is_none());
    // One wait for each of the three inventory walks and two for its
    // tables, of a second each; every table would be twenty more.
    assert!(
        began.elapsed() < Duration::from_secs(12),
        "{:?}",
        began.elapsed()
    );
}
