//! The optional SNMP step after a ping sweep, end to end over UDP: several
//! hosts on one SNMP port, each on a loopback address of its own, asked
//! with one credential. One answers, one answers with an empty system
//! group, one is configured with another community and keeps quiet, and
//! one has nothing listening. Invented names, an obviously fake community.

mod support;

use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use corelens_discover::snmp::{identify_hosts, SnmpAuth};

use support::{snmp_agent_at, Agent, Copying};

const COMMUNITY: &str = "not-a-real-ro-community";
const OTHER: &str = "not-the-same-community";

/// Three agents on one port: the named one, the empty one, and one that
/// expects another community.
async fn three_agents() -> (Agent, Agent, Agent) {
    for _ in 0..1_000 {
        let named = snmp_agent_at(("127.0.8.1", 0), COMMUNITY, "SWEEP-SW-01", Copying::NoTable)
            .await
            .unwrap();
        let Ok(empty) =
            snmp_agent_at(("127.0.8.2", named.port), COMMUNITY, "", Copying::NoTable).await
        else {
            continue;
        };
        if let Ok(other) = snmp_agent_at(
            ("127.0.8.3", named.port),
            OTHER,
            "SWEEP-SW-03",
            Copying::NoTable,
        )
        .await
        {
            return (named, empty, other);
        }
    }
    panic!("no SNMP port was free on all three addresses");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_host_is_identified_refused_or_silent_and_they_are_asked_at_a_pace() {
    let (named, _empty, _other) = three_agents().await;
    let hosts: Vec<Ipv4Addr> = ["127.0.8.4", "127.0.8.3", "127.0.8.2", "127.0.8.1"]
        .iter()
        .map(|h| h.parse().unwrap())
        .collect();
    let auth = SnmpAuth::V2c {
        community: COMMUNITY.into(),
    };
    let pace = Duration::from_millis(50);
    let started = Instant::now();
    let found = identify_hosts(&hosts, named.port, &auth, Duration::from_secs(1), 2, pace).await;
    let took = started.elapsed();

    assert_eq!(found.identified.len(), 1, "{found:?}");
    let host = &found.identified[0];
    assert_eq!(host.ip, "127.0.8.1");
    assert_eq!(host.name.as_deref(), Some("SWEEP-SW-01"));
    // The agent gives a name and nothing else: no maker, no model, no
    // class is claimed for it.
    assert_eq!(host.vendor, None);
    assert_eq!(host.model, None);
    assert_eq!(host.serial, None);
    // Answered, but with nothing in its system group.
    assert_eq!(found.refused, 1, "{found:?}");
    // The one with another community and the one with nothing listening.
    assert_eq!(found.silent, 2, "{found:?}");
    // Four hosts, so three waits between starts.
    assert!(took >= pace * 3, "{took:?}");
}

#[tokio::test]
async fn no_hosts_is_no_request() {
    let auth = SnmpAuth::V2c {
        community: COMMUNITY.into(),
    };
    let started = Instant::now();
    let found = identify_hosts(
        &[],
        161,
        &auth,
        Duration::from_secs(5),
        8,
        Duration::from_millis(500),
    )
    .await;
    assert!(found.identified.is_empty());
    assert_eq!((found.refused, found.silent), (0, 0));
    assert!(started.elapsed() < Duration::from_millis(500));
}
