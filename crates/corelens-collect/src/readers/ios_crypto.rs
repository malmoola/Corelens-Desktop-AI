//! IOS and IOS-XE IPsec: the IKE security associations (`show crypto
//! isakmp sa detail`, `show crypto ikev2 sa`) and the IPsec ones (`show
//! crypto ipsec sa`), each a row of the tunnel table with its two ends,
//! its state and its counters — the table a FortiGate's and an ASA's
//! tunnels fill.
//!
//! **Built from Cisco's IOS XE security command reference and the
//! examples in its IPsec and IKEv2 configuration guides, not from a
//! capture**: no ntc template reads `show crypto isakmp sa detail` or
//! `show crypto ikev2 sa`, and the one for `show crypto ipsec sa detail`
//! keeps none of the state. Each reader reports
//! [`verified_against_hardware`] `false` until a support capture replaces
//! the fixtures in its tests.
//!
//! A row is named the way the rest of the tunnel table is: an IPsec SA on
//! a tunnel interface (a VTI) by that interface, so a route out of it is a
//! route into the tunnel; one under a crypto map on a physical interface
//! by its peer's address, never by the interface, which carries other
//! traffic too; an IKE SA by its peer's address. An IKE SA and a crypto
//! map's IPsec SAs to one peer are then one fact.

use serde_json::{json, Map, Value};

pub fn verified_against_hardware() -> bool {
    false
}

fn ip_of(token: &str) -> Option<&str> {
    let t = token.trim();
    if t.parse::<std::net::IpAddr>().is_ok() {
        return Some(t);
    }
    // `198.51.100.2/500`: the address and its IKE port.
    let (a, p) = t.rsplit_once('/')?;
    (p.chars().all(|c| c.is_ascii_digit()) && a.parse::<std::net::IpAddr>().is_ok()).then_some(a)
}

/// `show crypto isakmp sa detail`: each IKEv1 SA with this router's
/// address (Local) and the peer's (Remote), its connection ID, status and
/// algorithms (`aes/sha256/psk/14`) and the lifetime left. Both layouts
/// are read: IOS XE's (`C-id Local Remote I-VRF Status Encr Hash Auth DH
/// Lifetime Cap.`) and the older VRF-aware one (`f_vrf/i_vrf Conn-id Local
/// Remote Encr Hash Auth DH Lifetime Capabilities`), which prints no
/// status.
///
/// The detail form prints no IKE state. Its status is `ACTIVE` for every
/// SA the router holds, one stuck in `MM_KEY_EXCH` as much as one in
/// `QM_IDLE`, so `ACTIVE` is kept as the status and the row claims no
/// state; a status that is not `ACTIVE` (deleted, inactive) is down. Whether
/// the peer is protecting traffic is what `show crypto ipsec sa` says.
///
/// The summary form, `show crypto isakmp sa`, names the two ends as `dst`
/// and `src`, which are the initiator's view, so either may be this
/// router: its rows keep them as `ike_dst` and `ike_src`, which the tunnel
/// table reads as neither end, and its state (`QM_IDLE` is the
/// established one). A line before either form's header is no SA.
pub fn isakmp_sa(raw: &str) -> Vec<Value> {
    let mut out = Vec::new();
    #[derive(Clone, Copy, PartialEq)]
    enum Layout {
        None,
        Detail,
        Summary,
    }
    let mut layout = Layout::None;
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim();
        let words: Vec<&str> = t.split_whitespace().collect();
        let lower = t.to_ascii_lowercase();
        if lower.contains("local")
            && lower.contains("remote")
            && (lower.contains("conn-id") || lower.starts_with("c-id"))
        {
            layout = Layout::Detail;
            continue;
        }
        if words.first() == Some(&"dst") && words.contains(&"src") && words.contains(&"state") {
            layout = Layout::Summary;
            continue;
        }
        let ips: Vec<usize> = words
            .iter()
            .enumerate()
            .filter(|(_, w)| w.parse::<std::net::IpAddr>().is_ok())
            .map(|(i, _)| i)
            .collect();
        if ips.len() < 2 {
            continue;
        }
        let (a, b) = (ips[0], ips[1]);
        let mut m = Map::new();
        m.insert("kind".into(), json!("ike"));
        m.insert("ike_version".into(), json!("v1"));
        match layout {
            Layout::Detail => {
                let (local, remote) = (words[a], words[b]);
                m.insert("name".into(), json!(remote));
                m.insert("local_ip".into(), json!(local));
                m.insert("remote_ip".into(), json!(remote));
                if a > 0 && words[a - 1].chars().all(|c| c.is_ascii_digit()) {
                    m.insert("conn_id".into(), json!(words[a - 1]));
                }
                let rest = &words[b + 1..];
                // IOS XE prints a status, an I-VRF before it when there is one.
                let status_at = rest.iter().position(|w| {
                    w.starts_with("ACTIVE") || matches!(*w, "DELETED" | "INACTIVE" | "STALE")
                });
                let life_at = rest.iter().position(|w| {
                    w.split(':').count() == 3
                        && w.split(':')
                            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
                });
                let mut from = 0;
                if let Some(s) = status_at {
                    if s > 0 {
                        m.insert("ivrf".into(), json!(rest[..s].join(" ")));
                    }
                    m.insert("status".into(), json!(rest[s]));
                    from = s + 1;
                }
                let to = life_at.unwrap_or(rest.len()).max(from);
                if to > from {
                    m.insert("algorithm".into(), json!(rest[from..to].join("/")));
                }
                if let Some(l) = life_at {
                    m.insert("lifetime".into(), json!(rest[l]));
                    if rest.len() > l + 1 {
                        m.insert("capabilities".into(), json!(rest[l + 1..].join(" ")));
                    }
                }
                if m.get("status")
                    .and_then(Value::as_str)
                    .is_some_and(|s| s != "ACTIVE")
                {
                    m.insert("state".into(), json!("down"));
                }
            }
            Layout::None => continue,
            Layout::Summary => {
                let (dst, src) = (words[a], words[b]);
                m.insert("name".into(), json!(format!("{dst} {src}")));
                m.insert("ike_dst".into(), json!(dst));
                m.insert("ike_src".into(), json!(src));
                let rest = &words[b + 1..];
                if let Some(state) = rest.first() {
                    m.insert("ike_state".into(), json!(state));
                }
                if let Some(id) = rest.get(1) {
                    m.insert("conn_id".into(), json!(id));
                }
                if let Some(status) = rest.iter().skip(2).find(|w| w.starts_with("ACTIVE")) {
                    m.insert("status".into(), json!(status));
                }
                let up = rest.first() == Some(&"QM_IDLE");
                m.insert("state".into(), json!(if up { "up" } else { "down" }));
            }
        }
        out.push(Value::Object(m));
    }
    out
}

/// `show crypto ikev2 sa`: each IKEv2 SA with its tunnel ID, this
/// router's address and the peer's (each printed with its port), the
/// front-door and inside VRFs and its status; `READY` is established, any
/// other status (`IN-NEG`, `DELETE`) is down. The lines under an SA give
/// its algorithms and its lifetime and age.
pub fn ikev2_sa(raw: &str) -> Vec<Value> {
    let mut out: Vec<Map<String, Value>> = Vec::new();
    let mut in_table = false;
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim();
        let lower = t.to_ascii_lowercase();
        if lower.starts_with("tunnel-id") && lower.contains("local") && lower.contains("remote") {
            in_table = true;
            continue;
        }
        if !in_table || t.is_empty() {
            continue;
        }
        let words: Vec<&str> = t.split_whitespace().collect();
        if words.len() >= 3 && words[0].chars().all(|c| c.is_ascii_digit()) {
            if let (Some(local), Some(remote)) = (ip_of(words[1]), ip_of(words[2])) {
                let mut m = Map::new();
                m.insert("name".into(), json!(remote));
                m.insert("kind".into(), json!("ike"));
                m.insert("ike_version".into(), json!("v2"));
                m.insert("tunnel_id".into(), json!(words[0]));
                m.insert("local_ip".into(), json!(local));
                m.insert("remote_ip".into(), json!(remote));
                let status = words.iter().skip(3).find(|w| !w.contains('/')).copied();
                if let Some(vrfs) = words.iter().skip(3).find(|w| w.contains('/')) {
                    let (f, i) = vrfs.split_once('/').unwrap_or((vrfs, ""));
                    m.insert("fvrf".into(), json!(f));
                    m.insert("ivrf".into(), json!(i));
                }
                if let Some(s) = status {
                    m.insert("ike_state".into(), json!(s));
                }
                m.insert(
                    "state".into(),
                    json!(if status == Some("READY") {
                        "up"
                    } else {
                        "down"
                    }),
                );
                out.push(m);
                continue;
            }
        }
        let Some(last) = out.last_mut() else { continue };
        if let Some(rest) = t.strip_prefix("Life/Active Time:") {
            let (life, active) = rest
                .trim()
                .trim_end_matches("sec")
                .trim()
                .split_once('/')
                .unwrap_or(("", ""));
            if !life.is_empty() {
                last.insert("lifetime_secs".into(), json!(life.trim()));
                last.insert("active_secs".into(), json!(active.trim()));
            }
            continue;
        }
        if t.starts_with("Encr:") {
            for part in t.split(',') {
                let Some((k, v)) = part.split_once(':') else {
                    continue;
                };
                let key = match k.trim() {
                    "Encr" => "encryption",
                    "keysize" => "keysize",
                    "PRF" => "prf",
                    "Hash" => "hash",
                    "DH Grp" => "dh_group",
                    "Auth sign" => "auth_sign",
                    "Auth verify" => "auth_verify",
                    _ => continue,
                };
                last.insert(key.into(), json!(v.trim()));
            }
        }
    }
    out.into_iter().map(Value::Object).collect()
}

/// A counter's name as a key: `#pkts compr. failed` is `pkts_compr_failed`.
fn counter_key(name: &str) -> String {
    let mut k = String::new();
    for c in name.trim().trim_start_matches('#').chars() {
        if c.is_ascii_alphanumeric() {
            k.push(c.to_ascii_lowercase());
        } else if !k.ends_with('_') {
            k.push('_');
        }
    }
    k.trim_matches('_').to_string()
}

/// `show crypto ipsec sa`: one row for each pair of traffic selectors
/// (`local ident` / `remote ident`) on each interface, with the peer,
/// both crypto endpoints, the crypto map, every packet and error counter
/// (`#pkts encaps`, `#pkts decaps`, `#send errors` …), the outbound SPI,
/// the transform and the SAs' status. A selector pair with an outbound
/// SPI and no SA that is not `ACTIVE` is up; one whose SPI is `0x0` has
/// no SA and is down. `show crypto ipsec sa detail` adds counters, which
/// are kept the same way.
pub fn ipsec_sa(raw: &str) -> Vec<Value> {
    let mut out: Vec<Map<String, Value>> = Vec::new();
    let mut interface: Option<String> = None;
    let mut map_tag: Option<String> = None;
    let mut map_local: Option<String> = None;
    let mut cur: Option<Map<String, Value>> = None;
    let mut statuses: Vec<String> = Vec::new();
    let finish = |cur: &mut Option<Map<String, Value>>,
                  statuses: &mut Vec<String>,
                  out: &mut Vec<Map<String, Value>>| {
        let Some(mut m) = cur.take() else { return };
        let spi = m
            .get("outbound_spi")
            .and_then(Value::as_str)
            .unwrap_or("0x0")
            .to_string();
        let has_sa = !spi
            .trim_start_matches("0x")
            .trim_start_matches('0')
            .is_empty();
        let all_active = statuses.iter().all(|s| s.starts_with("ACTIVE"));
        if let Some(s) = statuses.first() {
            m.insert("sa_status".into(), json!(s));
        }
        m.insert(
            "state".into(),
            json!(if has_sa && all_active { "up" } else { "down" }),
        );
        statuses.clear();
        // A tunnel interface names its tunnel; a crypto map's SAs are known by their peer.
        let iface = m
            .get("interface")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let lower = iface.to_ascii_lowercase();
        let tunnel_if = lower.starts_with("tunnel")
            || lower.starts_with("virtual-access")
            || (lower.starts_with("tu") && lower[2..].starts_with(|c: char| c.is_ascii_digit()));
        let peer = m
            .get("remote_ip")
            .or_else(|| m.get("current_peer"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let name = if tunnel_if {
            Some(iface)
        } else {
            peer.or_else(|| {
                m.get("crypto_map")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
        };
        if let Some(n) = name.filter(|n| !n.is_empty()) {
            m.insert("name".into(), json!(n));
            out.push(m);
        }
    };
    for line in raw.replace("\r\n", "\n").lines() {
        let t = line.trim();
        if let Some(i) = t.strip_prefix("interface:") {
            finish(&mut cur, &mut statuses, &mut out);
            interface = Some(i.trim().to_string());
            map_tag = None;
            map_local = None;
            continue;
        }
        if let Some(rest) = t.strip_prefix("Crypto map tag:") {
            // `Crypto map tag: CMAP, local addr 198.51.100.2`
            let (tag, local) = rest.split_once(',').unwrap_or((rest, ""));
            map_tag = Some(tag.trim().to_string());
            map_local = local
                .trim()
                .strip_prefix("local addr")
                .map(|a| a.trim().to_string())
                .filter(|a| !a.is_empty());
            continue;
        }
        let opens = t.starts_with("protected vrf:")
            || ((t.starts_with("local  ident") || t.starts_with("local ident"))
                && cur.as_ref().is_none_or(|c| c.contains_key("local_ident")));
        if opens {
            finish(&mut cur, &mut statuses, &mut out);
            let mut m = Map::new();
            m.insert("kind".into(), json!("ipsec"));
            if let Some(i) = &interface {
                m.insert("interface".into(), json!(i));
            }
            if let Some(tag) = &map_tag {
                m.insert("crypto_map".into(), json!(tag));
            }
            if let Some(a) = &map_local {
                m.insert("local_ip".into(), json!(a));
            }
            cur = Some(m);
        }
        let Some(m) = cur.as_mut() else { continue };
        if let Some(v) = t.strip_prefix("protected vrf:") {
            let v = v.trim();
            if v != "(none)" && !v.is_empty() {
                m.insert("vrf".into(), json!(v));
            }
        } else if t.starts_with("local  ident")
            || t.starts_with("local ident")
            || t.starts_with("remote ident")
        {
            let key = if t.starts_with("remote") {
                "remote_ident"
            } else {
                "local_ident"
            };
            if let Some((_, v)) = t.split_once("):") {
                m.insert(key.into(), json!(v.trim().trim_matches(['(', ')'])));
            }
        } else if let Some(rest) = t.strip_prefix("current_peer") {
            if let Some(p) = rest.split_whitespace().next() {
                m.insert("current_peer".into(), json!(p));
            }
        } else if t.starts_with('#') {
            // `#pkts encaps: 12045, #pkts encrypt: 12045` and `#send errors 0, #recv errors 0`.
            for part in t.split(',') {
                let part = part.trim();
                let Some(n) = part
                    .split_whitespace()
                    .last()
                    .filter(|n| n.chars().all(|c| c.is_ascii_digit()))
                else {
                    continue;
                };
                let name = part[..part.len() - n.len()].trim().trim_end_matches(':');
                let k = counter_key(name);
                if !k.is_empty() {
                    m.insert(k, json!(n));
                }
            }
        } else if t.starts_with("local crypto endpt.:") {
            // `local crypto endpt.: 198.51.100.2, remote crypto endpt.: 192.0.2.10`
            for part in t.split(',') {
                let Some((k, v)) = part.split_once(':') else {
                    continue;
                };
                let v = v.trim();
                if v.parse::<std::net::IpAddr>().is_err() {
                    continue;
                }
                if k.trim().starts_with("local") {
                    m.insert("local_ip".into(), json!(v));
                } else if k.trim().starts_with("remote") {
                    m.insert("remote_ip".into(), json!(v));
                }
            }
        } else if let Some(rest) = t.strip_prefix("plaintext mtu") {
            // `plaintext mtu 1438, path mtu 1500, ip mtu 1500, ip mtu idb GigabitEthernet0/0/0`
            if let Some(mtu) = rest.split(',').next() {
                m.insert("plaintext_mtu".into(), json!(mtu.trim()));
            }
            if let Some(idb) = t.split("ip mtu idb").nth(1) {
                m.insert("underlay_interface".into(), json!(idb.trim()));
            }
        } else if let Some(spi) = t.strip_prefix("current outbound spi:") {
            m.insert(
                "outbound_spi".into(),
                json!(spi.trim().split('(').next().unwrap_or("").trim()),
            );
        } else if let Some(tr) = t.strip_prefix("transform:") {
            m.entry("transform")
                .or_insert_with(|| json!(tr.trim().trim_end_matches(',').trim()));
        } else if let Some(st) = t.strip_prefix("Status:") {
            statuses.push(st.trim().to_string());
        } else if let Some(pfs) = t.strip_prefix("PFS (Y/N):") {
            let (yn, dh) = pfs.split_once(',').unwrap_or((pfs, ""));
            m.insert("pfs".into(), json!(yn.trim()));
            if let Some(g) = dh.trim().strip_prefix("DH group:") {
                m.insert("pfs_group".into(), json!(g.trim()));
            }
        }
    }
    finish(&mut cur, &mut statuses, &mut out);
    out.into_iter().map(Value::Object).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tables::normalise;

    fn col(v: &Value, table: &str, c: &str) -> String {
        normalise(table, v)
            .columns
            .get(c)
            .cloned()
            .unwrap_or_default()
    }

    /// Reconstructed from the IOS XE security command reference's
    /// `show crypto isakmp sa detail` examples, not from a captured router:
    /// one SA up, one being deleted, under IOS XE's layout, and one under
    /// the older VRF-aware layout, which prints no status.
    #[test]
    fn an_ikev1_sa_names_this_router_s_end_and_the_peer_s_and_its_status() {
        let raw = "Codes: C - IKE configuration mode, D - Dead Peer Detection
       K - Keepalives, N - NAT-traversal
       T - cTCP encapsulation, X - IKE Extended Authentication
       psk - Preshared key, rsig - RSA signature
       renc - RSA encryption
IPv4 Crypto ISAKMP SA

C-id  Local           Remote          I-VRF  Status Encr Hash   Auth DH Lifetime Cap.

1001  198.51.100.2    192.0.2.10             ACTIVE aes  sha256 psk  14 23:59:01 D
       Engine-id:Conn-id =  SW:1

1002  198.51.100.2    192.0.2.20      BRANCH ACTIVE(deleted) aes  sha256 psk  14 00:00:12
       Engine-id:Conn-id =  SW:2

IPv6 Crypto ISAKMP SA

";
        let rows = isakmp_sa(raw);
        assert_eq!(rows.len(), 2, "{rows:#?}");
        // ACTIVE says the SA is held, not that main mode finished: an SA
        // stuck in MM_KEY_EXCH is ACTIVE too, so the row claims no state.
        assert_eq!(
            (
                col(&rows[0], "tunnel", "name"),
                col(&rows[0], "tunnel", "kind"),
                col(&rows[0], "tunnel", "local_ip"),
                col(&rows[0], "tunnel", "remote_ip"),
                col(&rows[0], "tunnel", "state")
            ),
            (
                "192.0.2.10".into(),
                "ike".into(),
                "198.51.100.2".into(),
                "192.0.2.10".into(),
                "ACTIVE".into()
            )
        );
        assert_eq!(rows[0].get("state"), None, "{rows:#?}");
        assert_eq!(rows[0]["algorithm"], "aes/sha256/psk/14");
        assert_eq!(rows[0]["lifetime"], "23:59:01");
        assert_eq!(rows[0]["conn_id"], "1001");
        assert_eq!(
            (
                rows[1]["ivrf"].as_str(),
                rows[1]["status"].as_str(),
                rows[1]["state"].as_str()
            ),
            (Some("BRANCH"), Some("ACTIVE(deleted)"), Some("down"))
        );

        let old = "f_vrf/i_vrf Conn-id Local           Remote          Encr Hash Auth DH Lifetime Capabilities
/           1       10.1.1.1        10.2.2.2        des  md5  psk  1  23:58:59
";
        let rows = isakmp_sa(old);
        assert_eq!(rows.len(), 1, "{rows:#?}");
        assert_eq!(
            (
                rows[0]["local_ip"].as_str(),
                rows[0]["remote_ip"].as_str(),
                rows[0].get("state"),
                rows[0]["algorithm"].as_str()
            ),
            (
                Some("10.1.1.1"),
                Some("10.2.2.2"),
                None,
                Some("des/md5/psk/1")
            )
        );
        assert_eq!(col(&rows[0], "tunnel", "state"), "");

        // An SA still in main mode, in IOS XE's layout: ACTIVE, and not up.
        let negotiating =
            "C-id  Local           Remote          I-VRF  Status Encr Hash   Auth DH Lifetime Cap.
1003  198.51.100.2    192.0.2.30             ACTIVE aes  sha256 psk  14 00:00:00
";
        let rows = isakmp_sa(negotiating);
        assert_eq!(rows.len(), 1, "{rows:#?}");
        assert_ne!(col(&rows[0], "tunnel", "state"), "up", "{rows:#?}");
    }

    /// The summary form names its ends from the initiator's side, so
    /// neither is called local or remote. Reconstructed from the command
    /// reference, not from a captured router.
    #[test]
    fn the_isakmp_summary_keeps_dst_and_src_and_its_state() {
        let raw = "IPv4 Crypto ISAKMP SA
dst             src             state          conn-id status
192.0.2.10      198.51.100.2    QM_IDLE           1001 ACTIVE
192.0.2.20      198.51.100.2    MM_NO_STATE       1002 ACTIVE (deleted)

IPv6 Crypto ISAKMP SA

";
        let rows = isakmp_sa(raw);
        assert_eq!(rows.len(), 2, "{rows:#?}");
        assert_eq!(
            (
                rows[0]["ike_dst"].as_str(),
                rows[0]["ike_src"].as_str(),
                rows[0]["ike_state"].as_str(),
                rows[0]["state"].as_str()
            ),
            (
                Some("192.0.2.10"),
                Some("198.51.100.2"),
                Some("QM_IDLE"),
                Some("up")
            )
        );
        // Neither end is this router's or the peer's once the row is in
        // the tunnel table either.
        for r in &rows {
            assert_eq!(
                (col(r, "tunnel", "local_ip"), col(r, "tunnel", "remote_ip")),
                (String::new(), String::new()),
                "{r:#?}"
            );
        }
        assert_eq!(
            (rows[1]["ike_state"].as_str(), rows[1]["state"].as_str()),
            (Some("MM_NO_STATE"), Some("down"))
        );
        // Two addresses on a line before either table's header are no SA.
        assert!(isakmp_sa("% peer 192.0.2.10 via 198.51.100.2 is not known\n").is_empty());
    }

    /// Reconstructed from the IOS XE IKEv2 configuration guide's
    /// `show crypto ikev2 sa` example, not from a captured router.
    #[test]
    fn an_ikev2_sa_has_its_ends_without_their_ports_and_ready_is_up() {
        let raw = " IPv4 Crypto IKEv2  SA

Tunnel-id Local                 Remote                fvrf/ivrf            Status
1         198.51.100.2/500      192.0.2.10/500        none/none            READY
      Encr: AES-CBC, keysize: 256, PRF: SHA256, Hash: SHA256, DH Grp:14, Auth sign: PSK, Auth verify: PSK
      Life/Active Time: 86400/4127 sec

2         198.51.100.2/4500     203.0.113.77/4500     none/none            IN-NEG
      Encr: AES-CBC, keysize: 256, PRF: SHA256, Hash: SHA256, DH Grp:14, Auth sign: PSK, Auth verify: PSK
      Life/Active Time: 86400/0 sec

 IPv6 Crypto IKEv2  SA

";
        let rows = ikev2_sa(raw);
        assert_eq!(rows.len(), 2, "{rows:#?}");
        assert_eq!(
            (
                col(&rows[0], "tunnel", "name"),
                col(&rows[0], "tunnel", "local_ip"),
                col(&rows[0], "tunnel", "remote_ip"),
                col(&rows[0], "tunnel", "state")
            ),
            (
                "192.0.2.10".into(),
                "198.51.100.2".into(),
                "192.0.2.10".into(),
                "up".into()
            )
        );
        assert_eq!(
            (
                rows[0]["encryption"].as_str(),
                rows[0]["keysize"].as_str(),
                rows[0]["dh_group"].as_str(),
                rows[0]["active_secs"].as_str(),
                rows[0]["fvrf"].as_str()
            ),
            (
                Some("AES-CBC"),
                Some("256"),
                Some("14"),
                Some("4127"),
                Some("none")
            )
        );
        assert_eq!(
            (
                rows[1]["ike_state"].as_str(),
                rows[1]["state"].as_str(),
                rows[1]["remote_ip"].as_str()
            ),
            (Some("IN-NEG"), Some("down"), Some("203.0.113.77"))
        );
    }

    /// Reconstructed from the IOS XE security command reference's
    /// `show crypto ipsec sa` examples, not from a captured router: a VTI
    /// with its SAs up, and a crypto map on a physical interface with one
    /// selector pair up and one with no SA.
    #[test]
    fn an_ipsec_sa_has_its_peer_counters_and_state_and_a_crypto_map_is_named_by_its_peer() {
        let raw = "interface: Tunnel10
    Crypto map tag: Tunnel10-head-0, local addr 198.51.100.2

   protected vrf: (none)
   local  ident (addr/mask/prot/port): (0.0.0.0/0.0.0.0/0/0)
   remote ident (addr/mask/prot/port): (0.0.0.0/0.0.0.0/0/0)
   current_peer 192.0.2.10 port 500
     PERMIT, flags={origin_is_acl,}
    #pkts encaps: 12045, #pkts encrypt: 12045, #pkts digest: 12045
    #pkts decaps: 11873, #pkts decrypt: 11873, #pkts verify: 11873
    #pkts compressed: 0, #pkts decompressed: 0
    #pkts not compressed: 0, #pkts compr. failed: 0
    #pkts not decompressed: 0, #pkts decompress failed: 0
    #send errors 0, #recv errors 2

     local crypto endpt.: 198.51.100.2, remote crypto endpt.: 192.0.2.10
     plaintext mtu 1438, path mtu 1500, ip mtu 1500, ip mtu idb GigabitEthernet0/0/0
     current outbound spi: 0x9A1B2C3D(2585471037)
     PFS (Y/N): N, DH group: none

     inbound esp sas:
      spi: 0x4E5F6A7B(1314876027)
        transform: esp-256-aes esp-sha256-hmac ,
        in use settings ={Tunnel, }
        conn id: 2001, flow_id: ESG:1, sibling_flags FFFFFFFF80000048, crypto map: Tunnel10-head-0
        sa timing: remaining key lifetime (k/sec): (4607999/2811)
        IV size: 16 bytes
        replay detection support: Y
        Status: ACTIVE(ACTIVE)

     inbound ah sas:

     inbound pcp sas:

     outbound esp sas:
      spi: 0x9A1B2C3D(2585471037)
        transform: esp-256-aes esp-sha256-hmac ,
        in use settings ={Tunnel, }
        conn id: 2002, flow_id: ESG:2, sibling_flags FFFFFFFF80000048, crypto map: Tunnel10-head-0
        sa timing: remaining key lifetime (k/sec): (4607999/2811)
        IV size: 16 bytes
        replay detection support: Y
        Status: ACTIVE(ACTIVE)

     outbound ah sas:

     outbound pcp sas:

interface: GigabitEthernet0/0/1
    Crypto map tag: CMAP, local addr 203.0.113.2

   protected vrf: (none)
   local  ident (addr/mask/prot/port): (10.40.0.0/255.255.0.0/0/0)
   remote ident (addr/mask/prot/port): (10.100.0.0/255.255.0.0/0/0)
   current_peer 198.51.100.77 port 500
     PERMIT, flags={origin_is_acl,}
    #pkts encaps: 50, #pkts encrypt: 50, #pkts digest: 50
    #pkts decaps: 48, #pkts decrypt: 48, #pkts verify: 48
    #send errors 0, #recv errors 0

     local crypto endpt.: 203.0.113.2, remote crypto endpt.: 198.51.100.77
     current outbound spi: 0x1A2B3C4D(439041101)

     inbound esp sas:
      spi: 0x5E6F7A8B(1584364171)
        transform: esp-aes esp-sha-hmac ,
        Status: ACTIVE

     outbound esp sas:
      spi: 0x1A2B3C4D(439041101)
        transform: esp-aes esp-sha-hmac ,
        Status: ACTIVE

   protected vrf: (none)
   local  ident (addr/mask/prot/port): (10.41.0.0/255.255.0.0/0/0)
   remote ident (addr/mask/prot/port): (10.100.0.0/255.255.0.0/0/0)
   current_peer 198.51.100.77 port 500
     PERMIT, flags={origin_is_acl,}
    #pkts encaps: 0, #pkts encrypt: 0, #pkts digest: 0
    #pkts decaps: 0, #pkts decrypt: 0, #pkts verify: 0
    #send errors 3, #recv errors 0

     local crypto endpt.: 203.0.113.2, remote crypto endpt.: 198.51.100.77
     current outbound spi: 0x0(0)

     inbound esp sas:

     outbound esp sas:
";
        let rows = ipsec_sa(raw);
        assert_eq!(rows.len(), 3, "{rows:#?}");
        let vti = &rows[0];
        assert_eq!(
            (
                col(vti, "tunnel", "name"),
                col(vti, "tunnel", "kind"),
                col(vti, "tunnel", "local_ip"),
                col(vti, "tunnel", "remote_ip"),
                col(vti, "tunnel", "state")
            ),
            (
                "Tunnel10".into(),
                "ipsec".into(),
                "198.51.100.2".into(),
                "192.0.2.10".into(),
                "up".into()
            )
        );
        for (k, v) in [
            ("pkts_encaps", "12045"),
            ("pkts_decaps", "11873"),
            ("pkts_compr_failed", "0"),
            ("send_errors", "0"),
            ("recv_errors", "2"),
            ("outbound_spi", "0x9A1B2C3D"),
            ("transform", "esp-256-aes esp-sha256-hmac"),
            ("sa_status", "ACTIVE(ACTIVE)"),
            ("underlay_interface", "GigabitEthernet0/0/0"),
            ("current_peer", "192.0.2.10"),
        ] {
            assert_eq!(vti[k].as_str(), Some(v), "{k}: {vti:#?}");
        }
        // A crypto map on a physical port is its peer, never the port.
        let up = &rows[1];
        assert_eq!(
            (
                col(up, "tunnel", "name"),
                col(up, "tunnel", "remote_ip"),
                col(up, "tunnel", "state")
            ),
            ("198.51.100.77".into(), "198.51.100.77".into(), "up".into())
        );
        assert_eq!(
            (
                up["crypto_map"].as_str(),
                up["interface"].as_str(),
                up["local_ident"].as_str(),
                up["remote_ident"].as_str()
            ),
            (
                Some("CMAP"),
                Some("GigabitEthernet0/0/1"),
                Some("10.40.0.0/255.255.0.0/0/0"),
                Some("10.100.0.0/255.255.0.0/0/0")
            )
        );
        let none = &rows[2];
        assert_eq!(
            (
                none["name"].as_str(),
                none["state"].as_str(),
                none["send_errors"].as_str()
            ),
            (Some("198.51.100.77"), Some("down"), Some("3"))
        );
        assert!(!verified_against_hardware());
    }

    #[test]
    fn nothing_configured_is_no_rows() {
        assert!(ipsec_sa("").is_empty() && isakmp_sa("IPv4 Crypto ISAKMP SA\ndst             src             state          conn-id status\n\nIPv6 Crypto ISAKMP SA\n").is_empty() && ikev2_sa("").is_empty());
        assert!(ipsec_sa("% No IPSec SA found\n").is_empty());
    }
}
