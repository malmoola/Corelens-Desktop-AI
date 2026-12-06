//! The devices a crawl has reached, by name.
//!
//! A device has two kinds of identity and both cause duplicate work if
//! ignored. Addresses stop the crawl dialling one endpoint twice; names
//! stop it crawling one device twice because it was advertised under two
//! addresses. But a name is not a device: two switches still called
//! `Switch`, or the `cr1` of two sites, are two devices, and a crawl that
//! knew a device by its name alone logged in to the first, discarded the
//! second as "the first again", and followed nothing behind either once
//! the name had been seen.
//!
//! Two sightings under one name are one device when they share an address,
//! or when nothing says otherwise. They are two when their serials name
//! different chassis and no address is common to both. A neighbour is of a
//! device already reached when the address it would be dialled on is one
//! that device is known by; at any other address it is dialled, and what
//! answers says whether it was the same device after all.

use std::collections::{HashMap, HashSet};

/// One device reached, as far as telling it from another goes.
#[derive(Debug, Default)]
struct Known {
    serials: Vec<String>,
    addresses: HashSet<String>,
}

/// Every device reached so far, under the name it gave.
#[derive(Debug, Default)]
pub struct Reached {
    by_name: HashMap<String, Vec<Known>>,
}

/// The serials in a serial field: one, or a stack's several.
fn serials_in(text: Option<&str>) -> Vec<String> {
    text.unwrap_or_default()
        .split([',', ';', ' ', '\t'])
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Both name a chassis and none is common to both. A side with no serial
/// says nothing either way.
fn disagree(a: &[String], b: &[String]) -> bool {
    !a.is_empty() && !b.is_empty() && !a.iter().any(|x| b.contains(x))
}

impl Reached {
    /// Records a device as reached. `false` when it is one already reached:
    /// the same name, and an address in common or nothing to tell the two
    /// apart. What this sighting adds, an address or a stack member's
    /// serial, is kept with the device it is of.
    pub fn insert<'a>(
        &mut self,
        hostname: &str,
        serial: Option<&str>,
        addresses: impl IntoIterator<Item = &'a str>,
    ) -> bool {
        let serials = serials_in(serial);
        let addresses: HashSet<String> = addresses
            .into_iter()
            .map(str::trim)
            .filter(|a| !a.is_empty())
            .map(str::to_string)
            .collect();
        let known = self.by_name.entry(hostname.to_string()).or_default();
        let same = known.iter_mut().find(|k| {
            k.addresses.iter().any(|a| addresses.contains(a)) || !disagree(&k.serials, &serials)
        });
        match same {
            Some(k) => {
                k.addresses.extend(addresses);
                for s in serials {
                    if !k.serials.contains(&s) {
                        k.serials.push(s);
                    }
                }
                false
            }
            None => {
                known.push(Known { serials, addresses });
                true
            }
        }
    }

    /// Whether a neighbour called `name`, at `addresses`, is a device
    /// already reached: one of that name is known by one of those
    /// addresses. A name alone is not enough: the neighbour may be another
    /// device of the same name, and only dialling it will say.
    pub fn already<'a>(&self, name: &str, addresses: impl IntoIterator<Item = &'a str>) -> bool {
        let Some(known) = self.by_name.get(name) else {
            return false;
        };
        let addresses: Vec<&str> = addresses
            .into_iter()
            .map(str::trim)
            .filter(|a| !a.is_empty())
            .collect();
        // With no address to go by, the name is all there is.
        addresses.is_empty()
            || known
                .iter()
                .any(|k| addresses.iter().any(|a| k.addresses.contains(*a)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One device reached at two of its addresses is one device, and its
    /// neighbours are not crawled twice.
    #[test]
    fn one_device_at_two_addresses_is_one_device() {
        let mut r = Reached::default();
        assert!(r.insert(
            "CORE-SW1",
            Some("FAKE0000001"),
            ["192.0.2.1", "192.0.2.129"]
        ));
        // Again by its other address, which it listed among its own.
        assert!(!r.insert("CORE-SW1", Some("FAKE0000001"), ["192.0.2.129"]));
        // And by an address it never listed: the serial says it is the same.
        assert!(!r.insert("CORE-SW1", Some("FAKE0000001"), ["198.51.100.1"]));
        // A stack answers with every member's serial; one member's is enough.
        assert!(!r.insert(
            "CORE-SW1",
            Some("FAKE0000002, FAKE0000001"),
            ["198.51.100.9"]
        ));
        // With no serial read either time, the name is all there is: the same.
        assert!(r.insert("ACCESS-7", None, ["192.0.2.7"]));
        assert!(!r.insert("ACCESS-7", None, ["192.0.2.77"]));
    }

    /// Two devices that share a name are two devices. The second used to
    /// be discarded as the first again, never recorded, and nothing behind
    /// it crawled.
    #[test]
    fn two_devices_of_one_name_are_two_devices() {
        let mut r = Reached::default();
        assert!(r.insert("Switch", Some("FAKE00000AA"), ["192.0.2.11"]));
        assert!(
            r.insert("Switch", Some("FAKE00000BB"), ["192.0.2.12"]),
            "a different chassis of the same name was taken for the first"
        );
        // Each again is each again.
        assert!(!r.insert("Switch", Some("FAKE00000BB"), ["192.0.2.12"]));
        assert!(!r.insert("Switch", Some("FAKE00000AA"), ["192.0.2.11"]));
        // The same address is the same device, whatever the serial read says.
        assert!(!r.insert("Switch", Some("FAKE00000CC"), ["192.0.2.11"]));
    }

    /// A neighbour is of a device already reached when it is at an address
    /// that device is known by. The name alone used to decide: once one
    /// `Switch` was reached no other was ever dialled.
    #[test]
    fn a_neighbour_is_known_by_its_address_not_its_name() {
        let mut r = Reached::default();
        assert!(!r.already("Switch", ["192.0.2.11"]));
        r.insert("Switch", Some("FAKE00000AA"), ["192.0.2.11", "192.0.2.111"]);
        assert!(r.already("Switch", ["192.0.2.11"]));
        assert!(
            r.already("Switch", ["192.0.2.111"]),
            "another address of the device reached"
        );
        assert!(
            !r.already("Switch", ["192.0.2.12"]),
            "another device of the same name was taken as reached"
        );
        assert!(!r.already("Other", ["192.0.2.11"]));
        // Nothing to dial it on: the name is all there is.
        assert!(r.already("Switch", []));
    }
}
