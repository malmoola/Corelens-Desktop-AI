//! Where a trace says its source is plugged in, held to every simulated
//! network's answer key: a host the devices' ARP tables have an address for
//! is on the switch and port its plan plugs it into, never on a port on the
//! way there.

mod common;

use corelens_path::model::Net;
use corelens_path::walk::Request;
use corelens_topology::ifname::mac;
use corelens_topology::links::PortNames;

/// The `endpoints:` lines of a network's `truth.yaml`: MAC, switch, port.
fn endpoints(network: &str) -> Vec<[String; 3]> {
    let file = common::repo()
        .join("crates/corelens-sim/networks")
        .join(network)
        .join("truth.yaml");
    let text = std::fs::read_to_string(file).unwrap();
    text.lines()
        .skip_while(|l| !l.starts_with("endpoints:"))
        .skip(1)
        .take_while(|l| l.starts_with([' ', '#']))
        .filter_map(|l| {
            let l = l.trim().strip_prefix("- [")?.strip_suffix(']')?;
            let mut w = l.split(',').map(|x| x.trim().trim_matches('"').to_string());
            Some([w.next()?, w.next()?, w.next()?])
        })
        .collect()
}

#[test]
fn every_simulated_source_is_on_the_port_its_plan_plugs_it_into() {
    let mut wrong = Vec::new();
    let mut asked = 0;
    let root = common::repo().join("crates/corelens-sim/networks");
    let mut networks: Vec<String> = std::fs::read_dir(root)
        .unwrap()
        .flatten()
        .filter(|e| e.path().join("truth.yaml").is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    networks.sort();
    for n in networks {
        let hosts = endpoints(&n);
        if hosts.is_empty() {
            continue;
        }
        let d = common::collected(&common::network(&n));
        let net = Net::build(&d, &corelens_topology::build(&d));
        for [m, switch, port] in hosts.iter().filter(|h| !h[2].starts_with("WLAN")) {
            let hex = mac(m);
            let Some(ip) = d
                .iter()
                .flat_map(|x| x.rows("arp"))
                .find(|r| r.get("mac").and_then(mac) == hex)
                .and_then(|r| r.get("ip"))
            else {
                continue;
            };
            let o = corelens_path::trace(
                &net,
                &Request {
                    from: ip.to_string(),
                    to: "203.0.113.200".into(),
                    ..Default::default()
                },
            );
            let Some(at) = o.source.as_ref().and_then(|s| s.endpoint.as_ref()) else {
                continue;
            };
            asked += 1;
            let names = d.iter().find(|x| &x.device_id == switch).map(PortNames::of);
            let one = |p: &str| {
                let long = names.as_ref().and_then(|n| n.named(p));
                long.unwrap_or_else(|| p.to_string())
            };
            if &at.switch != switch || one(&at.port) != one(port) {
                wrong.push(format!(
                    "{n}: {ip} is on {switch} {port}, said to be on {} {}",
                    at.switch, at.port
                ));
            }
        }
    }
    println!("{asked} sources placed");
    assert!(wrong.is_empty(), "{} of {asked}: {wrong:#?}", wrong.len());
    assert!(asked >= 40, "only {asked} sources were placed");
}
