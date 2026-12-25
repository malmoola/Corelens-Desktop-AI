//! Cisco AireOS: `show client summary`, for which ntc-templates has no
//! template.
//!
//! **Built from Cisco's AireOS command reference**, not met on a
//! controller here: `verified: docs` until a capture.

use serde_json::{json, Value};

use super::text::{cells_by_spans, is_rule, rule_spans};

/// `show client summary`: under a heading of three lines and a rule, a line
/// for each wireless client with its MAC address, the access point it is on,
/// the radio's slot, its status and its WLAN, each cell as wide as the rule
/// over it.
pub fn client_summary(raw: &str) -> Vec<Value> {
    let lines: Vec<&str> = raw.lines().collect();
    let Some(h) = lines
        .iter()
        .position(|l| l.trim_start().starts_with("MAC Address") && l.contains("AP Name"))
    else {
        return Vec::new();
    };
    let Some(rule) = lines.get(h + 1).filter(|l| is_rule(l)) else {
        return Vec::new();
    };
    let spans = rule_spans(rule);
    if spans.len() < 5 {
        return Vec::new();
    }
    lines[h + 2..]
        .iter()
        .filter_map(|line| {
            let c = cells_by_spans(line, &spans);
            corelens_discover::arp::normalise_mac(&c[0])?;
            Some(json!({
                "mac": c[0], "ap_name": c[1], "slot": c[2], "status": c[3], "wlan": c[4],
                "seen_via": "wireless",
            }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_client_is_on_its_access_point() {
        let rows = client_summary("\nNumber of Clients................................ 2\n\n                                                                        GLAN/\n                                                                        RLAN/\nMAC Address       AP Name                        Slot Status        WLAN  Auth Protocol         Port Wired Tunnel  Role\n----------------- ------------------------------ ---- ------------- ----- ---- ---------------- ---- ----- ------- ----------------\n02:00:5e:00:00:01 AP floor one                   1    Associated     1    Yes   802.11ac(5 GHz)  1    No    No      Local\n02:00:5e:00:00:02 AP-TWO                         0    Associated     2    Yes   802.11n(2.4 GHz) 1    No    No      Local\n");
        assert_eq!(rows.len(), 2, "{rows:#?}");
        assert_eq!(
            rows[0],
            json!({"mac": "02:00:5e:00:00:01", "ap_name": "AP floor one", "slot": "1", "status": "Associated", "wlan": "1", "seen_via": "wireless"})
        );
    }
}
