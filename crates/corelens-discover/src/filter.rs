//! Choosing which discovered devices you actually want.
//!
//! Discovery on a real network finds far more than anyone wants to draw: every
//! phone, every access point, every laptop that happened to be plugged in. The
//! workflow this supports is discover-then-filter-then-build — the crawl
//! collects everything it can see, and nothing reaches the diagram until it
//! has passed a filter the user set.
//!
//! Two separate ideas share this module and must not be confused:
//!
//! * `should_crawl` — may the crawler *connect* to this device and ask it for
//!   neighbours? Getting this wrong wastes connection attempts and can walk
//!   the crawl out of the estate you meant to survey.
//! * `matches` — should this device appear in the *results*? Getting this
//!   wrong only changes what you see, and is freely adjustable after the fact.
//!
//! A device can pass one and not the other. An access point should usually be
//! shown but not crawled into; a switch in a subnet you excluded should be
//! neither.

use corelens_probe::sweep::{within_any, Cidr};

use crate::types::{DeviceClass, Neighbor};

/// What the user wants out of a discovery run.
///
/// Every field is "unset means allow everything", so a default filter is a
/// pass-through and a UI can start permissive.
#[derive(Debug, Clone, Default)]
pub struct DiscoveryFilter {
    /// Only devices with an address inside one of these subnets. Empty means
    /// no subnet restriction.
    pub subnets: Vec<Cidr>,
    /// Only these classes. Empty means every class.
    pub classes: Vec<DeviceClass>,
    /// Substring match on name, address or platform, case-insensitive. Empty
    /// means no text restriction.
    pub search: String,
    /// Addresses or subnets to exclude outright, applied after everything
    /// else. This is the "not that one" escape hatch.
    pub exclude_subnets: Vec<Cidr>,
    /// Device names to exclude, matched case-insensitively as substrings.
    pub exclude_names: Vec<String>,
    /// Classes the crawler may connect to. Empty means the infrastructure
    /// default rather than "everything" — connecting to every discovered
    /// endpoint is never what someone meant.
    pub crawl_classes: Vec<DeviceClass>,
    /// "Discover everything": follow a neighbour of a permitted class
    /// wherever its private address is, the listed `subnets` then adding
    /// only public ranges the crawl may enter. Off, the subnets are a
    /// boundary — nothing outside them is dialled.
    pub follow_anywhere: bool,
    /// Nothing is followed: no subnet was listed and "Discover everything"
    /// was not ticked, so the person named no more than the seeds. What the
    /// seeds say of their neighbours is drawn. Set by [`Self::bounded`].
    pub seeds_only: bool,
}

/// Why a neighbour of a seed is not followed under
/// [`DiscoveryFilter::seeds_only`], in both crawlers' words.
pub const NO_BOUNDARY_GIVEN: &str =
    "no subnet is listed and Discover everything is not ticked, so only the addresses given are logged in to";

impl DiscoveryFilter {
    /// The filter as a person's own run is held to it: with no subnet
    /// listed, leaving the seeds takes the "Discover everything" tick.
    pub fn bounded(mut self) -> Self {
        self.seeds_only = self.subnets.is_empty() && !self.follow_anywhere;
        self
    }

    /// A filter that lets everything through, for "show me what is out there".
    pub fn permissive() -> Self {
        Self::default()
    }

    /// Whether a discovered device should appear in the results.
    pub fn matches(&self, n: &Neighbor) -> bool {
        if !self.classes.is_empty() && !self.classes.contains(&n.class) {
            return false;
        }
        if !self.subnets.is_empty() && !self.has_address_in(n, &self.subnets) {
            return false;
        }
        if !self.exclude_subnets.is_empty() && self.has_address_in(n, &self.exclude_subnets) {
            return false;
        }
        let name_lower = n.short_name.to_ascii_lowercase();
        let id_lower = n.device_id.to_ascii_lowercase();
        if self.exclude_names.iter().any(|e| {
            !e.is_empty()
                && (name_lower.contains(&e.to_ascii_lowercase())
                    || id_lower.contains(&e.to_ascii_lowercase()))
        }) {
            return false;
        }
        if !self.search.trim().is_empty() && !self.matches_search(n) {
            return false;
        }
        true
    }

    /// Whether this run logs in to devices of `class`: ticked under "Log
    /// in to", or an infrastructure kind where nothing was ticked.
    pub fn logs_into(&self, class: DeviceClass) -> bool {
        if self.crawl_classes.is_empty() {
            DeviceClass::INFRASTRUCTURE.contains(&class)
        } else {
            self.crawl_classes.contains(&class)
        }
    }

    /// Whether the crawler may connect to this device and ask it for its
    /// neighbours.
    ///
    /// Stricter than `matches` on purpose. Subnet limits are enforced here
    /// even when the device would be shown, because the subnet list is how a
    /// user says "stay inside my estate" — the Python original had exactly
    /// this check, and without it a crawl follows a WAN link into somebody
    /// else's network.
    pub fn should_crawl(&self, n: &Neighbor) -> bool {
        self.why_not_crawled(n).is_none()
    }

    /// Why `should_crawl` said no, or `None` when it said yes.
    ///
    /// **One set of rules, not two.** `should_crawl` is this function asking
    /// whether there was a reason, so the debug log's "not followed, because"
    /// cannot drift from the decision it is explaining — a second copy of these
    /// rules written for the log would be right until the day somebody changed
    /// the first one.
    pub fn why_not_crawled(&self, n: &Neighbor) -> Option<String> {
        let allowed = if self.crawl_classes.is_empty() {
            DeviceClass::INFRASTRUCTURE.to_vec()
        } else {
            self.crawl_classes.clone()
        };
        if !allowed.contains(&n.class) {
            return Some(format!(
                "{} is not a kind this run logs into",
                with_article(n.class)
            ));
        }
        if !self.exclude_subnets.is_empty() && self.has_address_in(n, &self.exclude_subnets) {
            return Some("its address is in an excluded subnet".into());
        }
        let name_lower = n.short_name.to_ascii_lowercase();
        if let Some(e) = self
            .exclude_names
            .iter()
            .find(|e| !e.is_empty() && name_lower.contains(&e.to_ascii_lowercase()))
        {
            return Some(format!("its name matches the exclusion {e:?}"));
        }
        // A device with no address cannot be crawled whatever the filter says.
        if n.addresses.is_empty() {
            return Some("it advertised no address to dial".into());
        }
        if self.seeds_only {
            return Some(NO_BOUNDARY_GIVEN.into());
        }
        // The subnet list is a boundary: a neighbour with no address inside
        // it is drawn from what its neighbour said and never dialled, so a
        // survey of one site stays on that site. With "Discover everything"
        // on, the "Log in to" kinds are the only gate for the estate's own
        // kit — a ticked kind on a private address is followed wherever it
        // sits, and the list then only names public ranges the crawl may
        // enter (a WAN link out of the estate is still not followed unasked).
        if self.has_address_in(n, &self.subnets) {
            return None;
        }
        if self.subnets.is_empty() {
            // No boundary was drawn, and a public address is still the
            // estate's own only where the person says so: a neighbour with
            // no other address is drawn from what was heard of it and not
            // offered a login. The same rule the catalog collector follows.
            if n.addresses.iter().all(|a| is_public_ip(&a.ip)) {
                return Some(
                    "its address is outside the private ranges; a subnet or range that names it would allow it"
                        .into(),
                );
            }
            return None;
        }
        if self.follow_anywhere && n.addresses.iter().any(|a| is_private_ip(&a.ip)) {
            return None;
        }
        Some("its address is outside the subnet limit".into())
    }

    /// Whether `ip` is a public address that no listed subnet or range
    /// holds: one a login is never offered at because a neighbour named
    /// it. An address given as a place to start is dialled as that, and
    /// is not asked about here.
    pub fn is_unlisted_public(&self, ip: &str) -> bool {
        is_public_ip(ip) && !within_any(ip, &self.subnets)
    }

    /// Whether the crawl may dial a bare address that no neighbour described
    /// — a device's default-route next hop.
    ///
    /// The same subnet rules as `should_crawl`, with no class to check: a
    /// default gateway is the way out of a network, which makes it
    /// infrastructure by definition. An excluded subnet always wins, and an
    /// address that does not parse is never dialled.
    pub fn allows_address(&self, ip: &str) -> bool {
        if ip.trim().parse::<std::net::Ipv4Addr>().is_err() {
            return false;
        }
        if !self.exclude_subnets.is_empty() && within_any(ip, &self.exclude_subnets) {
            return false;
        }
        // The same boundary a neighbour meets: inside the list, or — with
        // "Discover everything" on — a private address wherever it is.
        self.subnets.is_empty()
            || within_any(ip, &self.subnets)
            || (self.follow_anywhere && is_private_ip(ip))
    }

    fn has_address_in(&self, n: &Neighbor, subnets: &[Cidr]) -> bool {
        n.addresses.iter().any(|a| within_any(&a.ip, subnets))
    }

    fn matches_search(&self, n: &Neighbor) -> bool {
        let q = self.search.trim().to_ascii_lowercase();
        n.short_name.to_ascii_lowercase().contains(&q)
            || n.device_id.to_ascii_lowercase().contains(&q)
            || n.platform
                .as_deref()
                .unwrap_or("")
                .to_ascii_lowercase()
                .contains(&q)
            || n.addresses.iter().any(|a| a.ip.contains(&q))
    }

    /// Applies the filter to a list, keeping order.
    pub fn apply<'a>(&self, all: &'a [Neighbor]) -> Vec<&'a Neighbor> {
        all.iter().filter(|n| self.matches(n)).collect()
    }
}

/// A private address — RFC 1918, or the carrier-grade NAT range
/// (100.64/10) a real estate also uses — as opposed to a public one that a
/// crawl must not walk out to without being told. Link-local and loopback
/// are not private estate space and are handled elsewhere.
pub fn is_private_ip(ip: &str) -> bool {
    match ip.trim().parse::<std::net::Ipv4Addr>() {
        Ok(a) => a.is_private() || (a.octets()[0] == 100 && (a.octets()[1] & 0xc0) == 64),
        Err(_) => false,
    }
}

/// A public address: one that is neither private estate space nor the
/// machine's or the link's own. A default route to one leaves the estate
/// for a provider's router, which is nobody's here to log in to. An
/// address that does not parse is not called public.
pub fn is_public_ip(ip: &str) -> bool {
    match ip.trim().parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(a)) => {
            !(a.is_private()
                || a.is_loopback()
                || a.is_link_local()
                || a.is_unspecified()
                || (a.octets()[0] == 100 && (a.octets()[1] & 0xc0) == 64))
        }
        Ok(std::net::IpAddr::V6(a)) => {
            !((a.segments()[0] & 0xfe00) == 0xfc00
                || (a.segments()[0] & 0xffc0) == 0xfe80
                || a.is_loopback()
                || a.is_unspecified())
        }
        Err(_) => false,
    }
}

/// A count of what a discovery run found, by class.
///
/// The filter UI needs this to say "Switch (12)" beside each checkbox, and it
/// has to be computed on the *unfiltered* set or the numbers change as you
/// tick boxes, which is maddening.
pub fn count_by_class(all: &[Neighbor]) -> Vec<(DeviceClass, usize)> {
    DeviceClass::ALL
        .iter()
        .map(|c| (*c, all.iter().filter(|n| n.class == *c).count()))
        .filter(|(_, n)| *n > 0)
        .collect()
}

/// `AccessPoint` as "an access point", for a sentence a person reads.
pub fn with_article(class: DeviceClass) -> String {
    let mut words = String::new();
    for (i, c) in format!("{class:?}").chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            words.push(' ');
        }
        words.push(c.to_ascii_lowercase());
    }
    let article = if words.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    };
    format!("{article} {words}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{DeviceAddress, Protocol};
    use corelens_probe::sweep::parse_cidr;

    fn device(name: &str, ip: &str, class: DeviceClass) -> Neighbor {
        Neighbor {
            serial: None,
            device_id: format!("{name}.lab.example.com"),
            short_name: name.to_string(),
            addresses: if ip.is_empty() {
                vec![]
            } else {
                vec![DeviceAddress::new(ip)]
            },
            local_interface: Some("Gi0/1".into()),
            remote_interface: Some("Gi0/2".into()),
            platform: Some("WS-C2960".into()),
            capabilities: vec!["Switch".into()],
            version: None,
            class,
            discovered_by: Protocol::Cdp,
            chassis_id: None,
            peer_mac: None,
            address_source: None,
            vendor: None,
        }
    }

    fn estate() -> Vec<Neighbor> {
        vec![
            device("CORE-1", "10.1.1.1", DeviceClass::Switch),
            device("EDGE-RTR", "10.1.1.2", DeviceClass::Router),
            device("AP-FLOOR2", "10.9.9.5", DeviceClass::AccessPoint),
            device("SEP0011", "10.9.9.6", DeviceClass::Phone),
            device("PARTNER-SW", "192.168.50.1", DeviceClass::Switch),
        ]
    }

    #[test]
    fn a_default_filter_lets_everything_through() {
        let f = DiscoveryFilter::permissive();
        assert_eq!(f.apply(&estate()).len(), 5);
    }

    #[test]
    fn filtering_by_class_is_the_headline_case() {
        // "Show me switches and routers, not the four hundred phones."
        let f = DiscoveryFilter {
            classes: vec![DeviceClass::Switch, DeviceClass::Router],
            ..Default::default()
        };
        let kept: Vec<_> = f
            .apply(&estate())
            .iter()
            .map(|n| n.short_name.clone())
            .collect();
        assert_eq!(kept, vec!["CORE-1", "EDGE-RTR", "PARTNER-SW"]);
    }

    /// A neighbour on a public address is the estate's own only where the
    /// person says so, with a subnet limit or with none: a subnet or
    /// range that holds the address allows it, and nothing else does.
    #[test]
    fn a_neighbour_on_a_public_address_is_followed_only_where_a_subnet_names_it() {
        let provider = device("ISP-RTR", "203.0.113.9", DeviceClass::Router);
        let own = device("CORE-1", "10.1.1.1", DeviceClass::Switch);
        // No subnet listed: the estate's own is followed, the public one is not.
        let open = DiscoveryFilter::default();
        assert!(open.should_crawl(&own));
        let why = open.why_not_crawled(&provider).expect("not followed");
        assert!(why.contains("outside the private ranges"), "{why}");
        assert!(open.is_unlisted_public("203.0.113.9"));
        assert!(!open.is_unlisted_public("10.1.1.1"));
        // "Discover everything" without a subnet changes nothing for it.
        let anywhere = DiscoveryFilter {
            follow_anywhere: true,
            ..Default::default()
        };
        assert!(!anywhere.should_crawl(&provider));
        // A subnet that holds it says it is the estate's.
        for follow_anywhere in [false, true] {
            let named = DiscoveryFilter {
                subnets: vec![parse_cidr("203.0.113.0/24").unwrap()],
                follow_anywhere,
                ..Default::default()
            };
            assert!(named.should_crawl(&provider), "{follow_anywhere}");
            assert!(!named.is_unlisted_public("203.0.113.9"));
        }
        // A subnet that does not, does not.
        let elsewhere = DiscoveryFilter {
            subnets: vec![parse_cidr("10.1.1.0/24").unwrap()],
            ..Default::default()
        };
        assert!(!elsewhere.should_crawl(&provider));
        assert!(elsewhere.should_crawl(&own));
        // One with a private address beside its public one is followed,
        // and it is the private one a login may go to.
        let mut both = device("WAN-EDGE", "203.0.113.9", DeviceClass::Router);
        both.addresses.push(DeviceAddress::new("10.1.1.9"));
        assert!(open.should_crawl(&both));
        // An address of the machine's own or of the link is not a public one.
        assert!(open.should_crawl(&device("LOCAL", "127.0.0.5", DeviceClass::Switch)));
    }

    #[test]
    fn filtering_by_subnet_keeps_the_survey_inside_the_estate() {
        let f = DiscoveryFilter {
            subnets: vec![parse_cidr("10.1.1.0/24").unwrap()],
            ..Default::default()
        };
        let kept: Vec<_> = f
            .apply(&estate())
            .iter()
            .map(|n| n.short_name.clone())
            .collect();
        assert_eq!(kept, vec!["CORE-1", "EDGE-RTR"]);
    }

    #[test]
    fn class_and_subnet_filters_combine() {
        let f = DiscoveryFilter {
            subnets: vec![parse_cidr("10.0.0.0/8").unwrap()],
            classes: DeviceClass::INFRASTRUCTURE.to_vec(),
            ..DiscoveryFilter::default()
        };
        let kept: Vec<_> = f
            .apply(&estate())
            .iter()
            .map(|n| n.short_name.clone())
            .collect();
        // AP and phone fail on class; PARTNER-SW fails on subnet.
        assert_eq!(kept, vec!["CORE-1", "EDGE-RTR"]);
    }

    #[test]
    fn search_matches_name_address_and_platform() {
        let all = estate();
        let by_name = DiscoveryFilter {
            search: "core".into(),
            ..Default::default()
        };
        assert_eq!(by_name.apply(&all).len(), 1);

        let by_ip = DiscoveryFilter {
            search: "10.9.9.".into(),
            ..Default::default()
        };
        assert_eq!(by_ip.apply(&all).len(), 2);

        let by_platform = DiscoveryFilter {
            search: "2960".into(),
            ..Default::default()
        };
        assert_eq!(by_platform.apply(&all).len(), 5);
    }

    #[test]
    fn exclusions_win_over_inclusions() {
        let f = DiscoveryFilter {
            subnets: vec![parse_cidr("10.0.0.0/8").unwrap()],
            exclude_subnets: vec![parse_cidr("10.9.9.0/24").unwrap()],
            ..Default::default()
        };
        let kept: Vec<_> = f
            .apply(&estate())
            .iter()
            .map(|n| n.short_name.clone())
            .collect();
        assert_eq!(kept, vec!["CORE-1", "EDGE-RTR"]);
    }

    /// With no subnet listed, a run leaves its seeds only where the person
    /// ticked "Discover everything".
    #[test]
    fn with_no_subnet_listed_nothing_is_followed_unless_asked() {
        let switch = &estate()[0];
        let f = DiscoveryFilter::default().bounded();
        assert_eq!(
            f.why_not_crawled(switch).as_deref(),
            Some(NO_BOUNDARY_GIVEN)
        );
        assert!(f.matches(switch), "it is still drawn");
        let asked = DiscoveryFilter {
            follow_anywhere: true,
            ..Default::default()
        }
        .bounded();
        assert!(asked.should_crawl(switch));
        let listed = DiscoveryFilter {
            subnets: vec![parse_cidr("10.0.0.0/8").unwrap()],
            ..Default::default()
        }
        .bounded();
        assert!(listed.should_crawl(switch));
    }

    #[test]
    fn a_name_can_be_excluded() {
        let f = DiscoveryFilter {
            exclude_names: vec!["partner".into()],
            ..Default::default()
        };
        assert_eq!(f.apply(&estate()).len(), 4);
    }

    #[test]
    fn crawling_defaults_to_infrastructure_even_with_no_filter_set() {
        // Connecting to every discovered endpoint is never what someone meant.
        let f = DiscoveryFilter::permissive();
        let all = estate();
        assert!(f.should_crawl(&all[0]), "a switch should be crawled");
        assert!(f.should_crawl(&all[1]), "a router should be crawled");
        assert!(!f.should_crawl(&all[2]), "an access point should not");
        assert!(!f.should_crawl(&all[3]), "a phone should not");
    }

    /// The subnet list is a boundary. On a real estate one /24 was listed
    /// and the crawl logged into sixty-four devices outside it, three hops
    /// out, because a private address was let through: every address on a
    /// customer network is private, so the limit held nothing back.
    #[test]
    fn a_subnet_limit_stops_the_crawl_leaving_the_estate() {
        let f = DiscoveryFilter {
            subnets: vec![parse_cidr("10.0.0.0/8").unwrap()],
            ..Default::default()
        };
        let all = estate();
        assert!(f.should_crawl(&all[0]));
        // all[4] is a switch on 192.168.50.1 — private, outside 10/8 — and is
        // listed, drawn, and not dialled.
        assert_eq!(
            f.why_not_crawled(&all[4]).as_deref(),
            Some("its address is outside the subnet limit"),
            "a private switch outside the listed subnet stays outside"
        );
        // A public address outside the limit is not followed either.
        let out = device("ISP-RTR", "203.0.113.9", DeviceClass::Router);
        assert!(
            !f.should_crawl(&out),
            "a public address the limit did not name is a WAN link out"
        );
        // The default gateway meets the same boundary.
        assert!(f.allows_address("10.200.0.1"));
        assert!(
            !f.allows_address("192.168.50.254"),
            "a private gateway outside the list is not dialled"
        );
        assert!(!f.allows_address("203.0.113.1"));
    }

    /// "Discover everything": the "Log in to" chips become the only
    /// gate for the estate's own kit. A ticked kind on a private address is
    /// followed wherever it sits; a public one still needs the subnet to
    /// name it; an exclusion and an un-ticked kind still win.
    #[test]
    fn a_selected_kind_on_a_private_address_is_followed_when_asked() {
        let f = DiscoveryFilter {
            subnets: vec![parse_cidr("10.1.1.0/24").unwrap()],
            crawl_classes: vec![
                DeviceClass::Switch,
                DeviceClass::Router,
                DeviceClass::Firewall,
                DeviceClass::WirelessController,
            ],
            follow_anywhere: true,
            ..Default::default()
        };
        // A core switch on a management range the operator did not list.
        assert!(f.should_crawl(&device("CORE", "10.200.0.2", DeviceClass::Switch)));
        assert!(f.should_crawl(&device("FW", "172.20.0.1", DeviceClass::Firewall)));
        assert!(
            f.allows_address("192.168.50.254"),
            "and a private gateway wherever it is"
        );
        // A public address it did not name is still held back.
        assert_eq!(
            f.why_not_crawled(&device("ISP", "198.51.100.5", DeviceClass::Router))
                .as_deref(),
            Some("its address is outside the subnet limit")
        );
        assert!(!f.allows_address("203.0.113.1"));
        // An un-ticked kind is still only drawn, wherever it is.
        assert!(f
            .why_not_crawled(&device("CAM", "10.9.9.9", DeviceClass::Camera))
            .is_some());
        // An excluded private address still wins.
        let with_hole = DiscoveryFilter {
            exclude_subnets: vec![parse_cidr("10.200.0.0/24").unwrap()],
            ..f.clone()
        };
        assert!(!with_hole.should_crawl(&device("CORE", "10.200.0.2", DeviceClass::Switch)));
        // Off, the same filter holds the same switch back.
        let bounded = DiscoveryFilter {
            follow_anywhere: false,
            ..f
        };
        assert_eq!(
            bounded
                .why_not_crawled(&device("CORE", "10.200.0.2", DeviceClass::Switch))
                .as_deref(),
            Some("its address is outside the subnet limit")
        );
    }

    #[test]
    fn private_and_public_addresses_are_told_apart() {
        assert!(
            is_private_ip("10.200.0.2")
                && is_private_ip("172.20.0.1")
                && is_private_ip("192.168.5.1")
        );
        assert!(is_private_ip("100.64.0.1"), "carrier-grade NAT");
        assert!(
            !is_private_ip("198.51.100.5")
                && !is_private_ip("1.1.1.1")
                && !is_private_ip("not-an-ip")
        );
    }

    #[test]
    fn showing_a_device_and_crawling_into_it_are_different_questions() {
        // An access point belongs on the diagram but must not be connected to.
        let f = DiscoveryFilter::permissive();
        let ap = &estate()[2];
        assert!(f.matches(ap), "it should be drawn");
        assert!(!f.should_crawl(ap), "but not crawled into");
    }

    #[test]
    fn a_device_with_no_address_cannot_be_crawled() {
        let f = DiscoveryFilter::permissive();
        let orphan = device("NO-IP-SW", "", DeviceClass::Switch);
        assert!(f.matches(&orphan), "it is a real adjacency worth drawing");
        assert!(
            !f.should_crawl(&orphan),
            "but there is nothing to connect to"
        );
    }

    #[test]
    fn class_counts_come_from_the_unfiltered_set() {
        // Counts beside the filter checkboxes must not change as boxes are
        // ticked, or the numbers are unusable.
        let counts = count_by_class(&estate());
        assert_eq!(
            counts
                .iter()
                .find(|(c, _)| *c == DeviceClass::Switch)
                .unwrap()
                .1,
            2
        );
        assert_eq!(
            counts
                .iter()
                .find(|(c, _)| *c == DeviceClass::Phone)
                .unwrap()
                .1,
            1
        );
        // Classes with nothing in them are not offered.
        assert!(!counts.iter().any(|(c, _)| *c == DeviceClass::Camera));
    }

    /// Several subnets are "any of these", not "all of these". An
    /// estate is rarely one range, and a limit that required an address to be
    /// in every listed subnet at once would match nothing at all.
    #[test]
    fn several_subnets_are_any_of_them() {
        let estate = DiscoveryFilter {
            subnets: vec![
                parse_cidr("192.0.2.0/24").unwrap(),
                parse_cidr("198.51.100.0/24").unwrap(),
                parse_cidr("203.0.113.0/24").unwrap(),
            ],
            ..Default::default()
        };
        assert!(
            estate.allows_address("192.0.2.10"),
            "the first listed subnet"
        );
        assert!(estate.allows_address("198.51.100.10"), "the second");
        assert!(estate.allows_address("203.0.113.10"), "the third");
        assert!(
            !estate.allows_address("8.8.8.8"),
            "a public address in none of them"
        );
        assert!(
            !estate.allows_address("10.0.0.1"),
            "a private address outside every one of them is not"
        );
        let everything = DiscoveryFilter {
            follow_anywhere: true,
            ..estate.clone()
        };
        assert!(
            everything.allows_address("10.0.0.1"),
            "unless Discover everything is on"
        );
        assert!(
            !everything.allows_address("8.8.8.8"),
            "which still holds a public address back"
        );
        // And an exclusion still wins over every one of them.
        let with_hole = DiscoveryFilter {
            exclude_subnets: vec![parse_cidr("198.51.100.0/25").unwrap()],
            ..estate
        };
        assert!(with_hole.allows_address("198.51.100.200"));
        assert!(!with_hole.allows_address("198.51.100.10"), "excluded wins");
    }

    /// A default gateway is dialled by address alone, under the same
    /// subnet rules as a neighbour.
    #[test]
    fn a_bare_address_obeys_the_subnet_rules() {
        let open = DiscoveryFilter::default();
        assert!(
            open.allows_address("192.0.2.1"),
            "no subnets set means anywhere"
        );
        assert!(!open.allows_address("not-an-address"));
        assert!(!open.allows_address(""));

        let lab = DiscoveryFilter {
            subnets: vec![parse_cidr("192.0.2.0/24").unwrap()],
            exclude_subnets: vec![parse_cidr("192.0.2.128/25").unwrap()],
            ..Default::default()
        };
        assert!(lab.allows_address("192.0.2.1"));
        assert!(
            !lab.allows_address("198.51.100.1"),
            "outside the allowed subnets"
        );
        assert!(
            !lab.allows_address("192.0.2.200"),
            "an excluded subnet wins"
        );
    }
}
