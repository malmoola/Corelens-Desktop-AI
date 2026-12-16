//! The domain specialists Diagnose calls on: switching and spanning tree,
//! routing, gateways and addressing, VXLAN EVPN, firewall policy and NAT,
//! VPN, wireless, AAA and services, platform health. Each owns the checks
//! of its domain by id pattern (`resources/diagnose/specialists.yaml`), and
//! through them the commands every vendor playbook asks for those checks,
//! so a run can be focused on some of them, and a report says what each
//! one looked at and found.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Specialist {
    pub id: String,
    pub title: String,
    pub about: String,
    /// Check ids it owns; a trailing `*` matches any rest.
    pub checks: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Specialists {
    pub format: u32,
    pub version: u32,
    pub specialists: Vec<Specialist>,
}

/// Whether a check id matches a pattern.
pub fn matches(pattern: &str, check: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => check.starts_with(prefix),
        None => check == pattern,
    }
}

impl Specialists {
    /// The specialist that owns a check: the first whose pattern matches.
    pub fn owner(&self, check: &str) -> Option<&Specialist> {
        self.specialists
            .iter()
            .find(|s| s.checks.iter().any(|p| matches(p, check)))
    }

    pub fn get(&self, id: &str) -> Option<&Specialist> {
        self.specialists.iter().find(|s| s.id == id)
    }

    /// Every id once, every specialist with at least one pattern.
    pub fn validate(&self) -> Result<(), String> {
        let mut seen = std::collections::BTreeSet::new();
        for s in &self.specialists {
            if !seen.insert(s.id.as_str()) {
                return Err(format!("specialists.yaml: {} twice", s.id));
            }
            if s.checks.is_empty() || s.title.trim().is_empty() {
                return Err(format!(
                    "specialists.yaml: {} needs a title and at least one check pattern",
                    s.id
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_matches_its_prefix_or_the_whole_id() {
        assert!(matches("fw.*", "fw.vpn_down") && matches("x.mtu_mismatch", "x.mtu_mismatch"));
        assert!(
            !matches("x.mtu_mismatch", "x.mtu_mismatch_more")
                && !matches("l3.ospf_*", "l3.bgp_down")
        );
    }

    /// Every check of every playbook and every analysis has a specialist,
    /// VPN checks go to VPN before the firewall's catch-all, and the
    /// shipped file is valid.
    #[test]
    fn every_check_has_a_specialist() {
        let lib = crate::Library::load().unwrap();
        let mut ids: Vec<String> = lib
            .playbooks
            .iter()
            .flat_map(|p| p.checks.iter().map(|c| c.id.clone()))
            .collect();
        ids.extend(lib.analyses.analyses.iter().map(|a| a.id.clone()));
        for id in &ids {
            assert!(
                lib.specialists.owner(id).is_some(),
                "{id} has no specialist"
            );
        }
        assert_eq!(
            lib.specialists.owner("fw.vpn_down").map(|s| s.id.as_str()),
            Some("vpn")
        );
        assert_eq!(
            lib.specialists
                .owner("fw.ha_unhealthy")
                .map(|s| s.id.as_str()),
            Some("firewall")
        );
        assert_eq!(
            lib.specialists
                .owner("x.mtu_mismatch")
                .map(|s| s.id.as_str()),
            Some("switching")
        );
        assert_eq!(
            lib.specialists
                .owner("l3.ospf_not_full")
                .map(|s| s.id.as_str()),
            Some("routing")
        );
        // The API playbooks' checks go where their command-line peers do.
        for (id, owner) in [
            ("fw.fmc_vpn_down", "vpn"),
            ("fw.fmc_ha_split", "firewall"),
            ("l3.fmc_no_route", "routing"),
            ("aaa.ise_auth_failed", "aaa"),
            ("meraki.radius_rejects", "aaa"),
            ("meraki.wireless_auth_failures", "wireless"),
            ("meraki.wan_down", "routing"),
            ("meraki.vpn_peer_down", "vpn"),
        ] {
            assert_eq!(
                lib.specialists.owner(id).map(|s| s.id.as_str()),
                Some(owner),
                "{id}"
            );
        }
    }
}
