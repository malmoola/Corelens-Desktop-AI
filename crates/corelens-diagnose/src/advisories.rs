//! Known issues: published vulnerabilities, by platform and software
//! version, kept in `resources/diagnose/advisories.yaml` and taken from the
//! public CVE records (with NVD's entry where a record names no fix). A
//! device's version is matched against the release trains each entry
//! names; nothing outside the dataset is ever reported, and every match
//! carries the entry's id and a link to the vendor's advisory.

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Affected {
    /// The release train, as the advisory names it (`7.4`, `17.9`, `10.2`).
    pub train: String,
    /// The first and last affected versions of the train, as printed;
    /// none where the advisory gives no boundary (the train up to the fix).
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
    /// The first version of the train with the fix, when there is one.
    #[serde(default)]
    pub fixed: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Advisory {
    pub id: String,
    #[serde(default)]
    pub cves: Vec<String>,
    pub platform: String,
    pub title: String,
    pub severity: String,
    #[serde(default)]
    pub cvss: Option<f64>,
    pub published: String,
    /// The feature the flaw needs, when the advisory says (an SSL VPN, the
    /// web interface): affected only where it is on.
    #[serde(default)]
    pub condition: Option<String>,
    pub affected: Vec<Affected>,
    /// The vendor's advisory, as a link for the reader. It is not where the
    /// entry's facts or words come from; `sources` is.
    pub url: String,
    /// The public records the entry's facts are taken from: the CVE record
    /// of each CVE, and NVD's entry where it supplies a fix.
    #[serde(default)]
    pub sources: Vec<String>,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dataset {
    pub format: u32,
    /// When the dataset was last checked against the CVE records.
    pub checked: String,
    pub advisories: Vec<Advisory>,
}

/// One advisory an online source named for a device's version, as a run
/// is given it (the sources themselves are outside this crate).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct OnlineHit {
    pub id: String,
    pub cves: Vec<String>,
    pub title: String,
    pub severity: String,
    pub fixed: Vec<String>,
    pub url: String,
    /// The source, as a reader names it.
    pub source: String,
    pub exploited: bool,
    pub condition: Option<String>,
}

/// A newer release of the train a device runs, as its own list named it
/// when it was last asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewerRelease {
    /// The release it ran then.
    pub running: String,
    /// With its maturity, where the vendor states one.
    pub newest: String,
    /// What the list is: the releases offered, or those preferred.
    pub means: String,
    /// The day it was asked.
    pub asked: String,
}

/// What the online sources said about one device: the version they were
/// asked about, what they named, and why any of them could not answer.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Online {
    pub version: String,
    pub hits: Vec<OnlineHit>,
    pub unchecked: Vec<String>,
}

/// A version as comparable parts: numbers as numbers, letters as letters.
/// `17.9.4a` → 17 9 4 a; `10.2.9-h1` → 10 2 9 h 1; `21.4R3-S5.4` → 21 4 R 3 S 5 4.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    N(u64),
    A(String),
}

fn parts(v: &str) -> Vec<Part> {
    let mut out = Vec::new();
    let mut num = String::new();
    let mut word = String::new();
    let flush = |num: &mut String, word: &mut String, out: &mut Vec<Part>| {
        if !num.is_empty() {
            out.push(Part::N(num.parse().unwrap_or(0)));
            num.clear();
        }
        if !word.is_empty() {
            out.push(Part::A(word.to_ascii_lowercase()));
            word.clear();
        }
    };
    for c in v.trim().chars() {
        if c.is_ascii_digit() {
            if !word.is_empty() {
                flush(&mut num, &mut word, &mut out);
            }
            num.push(c);
        } else if c.is_ascii_alphabetic() {
            if !num.is_empty() {
                flush(&mut num, &mut word, &mut out);
            }
            word.push(c);
        } else {
            flush(&mut num, &mut word, &mut out);
        }
    }
    flush(&mut num, &mut word, &mut out);
    out
}

/// Compares two versions of one vendor's numbering. A version with more
/// parts after an equal prefix is the later one (`17.9.4a` after `17.9.4`,
/// `10.2.9-h1` after `10.2.9`), which is how each of these vendors numbers
/// its rebuilds and hot fixes.
pub fn compare(a: &str, b: &str) -> Ordering {
    let (pa, pb) = (parts(a), parts(b));
    for (x, y) in pa.iter().zip(pb.iter()) {
        let o = match (x, y) {
            (Part::N(x), Part::N(y)) => x.cmp(y),
            (Part::A(x), Part::A(y)) => x.cmp(y),
            // A number where the other has a letter: the number is taken as
            // later. No range in the dataset compares the two.
            (Part::N(_), Part::A(_)) => Ordering::Greater,
            (Part::A(_), Part::N(_)) => Ordering::Less,
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    pa.len().cmp(&pb.len())
}

/// Whether `version` is of `train`: its leading parts are the train's.
pub fn in_train(version: &str, train: &str) -> bool {
    let (v, t) = (parts(version), parts(train));
    !t.is_empty() && v.len() >= t.len() && v[..t.len()] == t[..]
}

/// The software version a device's own reply gives, by platform: the first
/// word that starts with two numbers and a dot (`v7.4.2,build2571` → 7.4.2).
pub fn version_in(text: &str) -> Option<String> {
    text.split(|c: char| c.is_whitespace() || c == ',' || c == '(' || c == ')')
        .map(|w| w.trim_start_matches(['v', 'V']))
        .find(|w| {
            let mut it = w.split('.');
            matches!((it.next(), it.next()), (Some(a), Some(b)) if !a.is_empty() && a.chars().all(|c| c.is_ascii_digit()) && b.chars().next().is_some_and(|c| c.is_ascii_digit()))
        })
        .map(str::to_string)
}

/// Which command and field each platform's version is read from.
pub fn version_source(platform: &str) -> Option<(&'static str, &'static str)> {
    Some(match platform {
        "cisco_ios" => ("version", "version"),
        "cisco_nxos" => ("version", "os"),
        "cisco_asa" => ("version", "version"),
        "fortinet" => ("status", "version"),
        "paloalto_panos" => ("system", "os"),
        _ => return None,
    })
}

/// The advisories that affect this platform at this version, with the
/// train entry that matched. A version is judged by the most specific train
/// it is of (PAN-OS's row for 10.2.7 before its row for 10.2), and only by
/// that one: a release past its own row's fix is not caught by the train's.
pub fn affecting<'a>(
    data: &'a Dataset,
    platform: &str,
    version: &str,
) -> Vec<(&'a Advisory, &'a Affected)> {
    data.advisories
        .iter()
        .filter(|a| a.platform == platform)
        .filter_map(|a| {
            let r = a
                .affected
                .iter()
                .filter(|r| in_train(version, &r.train))
                .max_by_key(|r| parts(&r.train).len())?;
            let from_ok = r
                .from
                .as_deref()
                .is_none_or(|f| compare(version, f) != Ordering::Less);
            let to_ok =
                r.to.as_deref()
                    .is_none_or(|t| compare(version, t) != Ordering::Greater);
            let unfixed = r
                .fixed
                .as_deref()
                .is_none_or(|x| compare(version, x) == Ordering::Less);
            (from_ok && to_ok && unfixed).then_some((a, r))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_the_way_each_vendor_numbers_them() {
        assert_eq!(compare("17.9.4a", "17.9.4"), Ordering::Greater);
        assert_eq!(compare("17.9.3", "17.9.4"), Ordering::Less);
        assert_eq!(
            compare("17.12.1", "17.9.4"),
            Ordering::Greater,
            "12 is after 9, not before it"
        );
        assert_eq!(compare("10.2.9-h1", "10.2.9"), Ordering::Greater);
        assert_eq!(compare("10.2.10", "10.2.9-h1"), Ordering::Greater);
        assert_eq!(compare("7.4.2", "7.4.2"), Ordering::Equal);
        assert_eq!(compare("21.4R3-S5", "21.4R3-S4"), Ordering::Greater);
        assert_eq!(compare("9.18(4)22", "9.18(4)5"), Ordering::Greater);
        assert!(
            in_train("7.4.2", "7.4") && !in_train("7.40.1", "7.4") && !in_train("7.2.6", "7.4")
        );
    }

    #[test]
    fn a_device_s_version_is_read_from_its_own_words() {
        assert_eq!(
            version_in("FortiGate-100F v7.4.2,build2571,231219 (GA.F)").as_deref(),
            Some("7.4.2")
        );
        assert_eq!(version_in("17.9.4a").as_deref(), Some("17.9.4a"));
        assert_eq!(version_in("10.2.9-h1").as_deref(), Some("10.2.9-h1"));
        assert_eq!(version_in("FortiOS").as_deref(), None);
    }

    /// The dataset this build carries: each range in its train and in
    /// order, the fix after it, one entry per advisory, every fact taken
    /// from a public CVE or NVD record (each CVE's own record among them),
    /// and the vendor's page kept only as the entry's link.
    #[test]
    fn the_shipped_dataset_is_consistent() {
        let lib = crate::Library::load().unwrap();
        let mut ids = std::collections::BTreeSet::new();
        const RECORDS: &[&str] = &[
            "https://www.cve.org/CVERecord?id=CVE-",
            "https://nvd.nist.gov/vuln/detail/CVE-",
        ];
        const SITES: &[&str] = &[
            "https://sec.cloudapps.cisco.com/",
            "https://www.cisco.com/",
            "https://www.fortiguard.com/",
            "https://fortiguard.fortinet.com/",
            "https://security.paloaltonetworks.com/",
            "https://supportportal.juniper.net/",
            "https://kb.juniper.net/",
        ];
        for a in &lib.advisories.advisories {
            assert!(ids.insert(a.id.clone()), "{} twice", a.id);
            assert!(
                SITES.iter().any(|s| a.url.starts_with(s)),
                "{}: {} is not a vendor advisory site",
                a.id,
                a.url
            );
            assert!(!a.sources.is_empty(), "{}: no source records", a.id);
            for s in &a.sources {
                assert!(
                    RECORDS.iter().any(|r| s.starts_with(r)),
                    "{}: source {s} is not a CVE or NVD record",
                    a.id
                );
            }
            assert!(!a.cves.is_empty(), "{}: no CVE", a.id);
            for c in &a.cves {
                assert!(
                    a.sources
                        .contains(&format!("https://www.cve.org/CVERecord?id={c}")),
                    "{}: {c} has no CVE record among its sources",
                    a.id
                );
            }
            assert!(
                [
                    "cisco_ios",
                    "cisco_asa",
                    "cisco_nxos",
                    "fortinet",
                    "paloalto_panos",
                    "juniper_junos"
                ]
                .contains(&a.platform.as_str()),
                "{}: platform {}",
                a.id,
                a.platform
            );
            for r in &a.affected {
                for v in [&r.from, &r.to, &r.fixed].into_iter().flatten() {
                    assert!(
                        in_train(v, &r.train) || parts(&r.train).len() > 2,
                        "{}: {v} is not in train {}",
                        a.id,
                        r.train
                    );
                }
                if let (Some(f), Some(t)) = (&r.from, &r.to) {
                    assert_ne!(compare(f, t), Ordering::Greater, "{}: {f} after {t}", a.id);
                }
                if let (Some(x), Some(t)) = (&r.fixed, r.to.as_ref().or(r.from.as_ref())) {
                    assert_eq!(
                        compare(x, t),
                        Ordering::Greater,
                        "{}: fixed {x} is not after {t}",
                        a.id
                    );
                }
            }
        }
    }

    #[test]
    fn only_the_trains_and_ranges_an_advisory_names_match() {
        let data: Dataset = serde_yaml_ng::from_str(
            "format: 1\nchecked: 2026-12-03\nadvisories:\n  - { id: TEST-1, cves: [CVE-0000-0001], platform: fortinet, title: t, severity: Critical, published: 2024-01-01, affected: [{ train: '7.4', from: 7.4.0, to: 7.4.2, fixed: 7.4.3 }, { train: '7.2', from: 7.2.0, to: 7.2.6, fixed: 7.2.7 }], url: 'https://example.invalid/a' }\n  - { id: TEST-2, platform: paloalto_panos, title: t, severity: High, published: 2024-01-01, affected: [{ train: '10.2.7', from: 10.2.7, to: null, fixed: 10.2.7-h8 }, { train: '10.2', from: 10.2.0, to: null, fixed: 10.2.9 }], url: 'https://example.invalid/b' }\n",
        )
        .unwrap();
        assert_eq!(affecting(&data, "fortinet", "7.4.1").len(), 1);
        assert_eq!(
            affecting(&data, "fortinet", "7.4.3").len(),
            0,
            "the fixed version is not affected"
        );
        assert_eq!(
            affecting(&data, "fortinet", "7.0.12").len(),
            0,
            "a train it does not name"
        );
        assert_eq!(
            affecting(&data, "paloalto_panos", "7.4.1").len(),
            0,
            "another platform"
        );
        assert_eq!(
            affecting(&data, "fortinet", "7.2.6")[0].1.fixed.as_deref(),
            Some("7.2.7")
        );
        // Judged by the most specific train only.
        assert_eq!(affecting(&data, "paloalto_panos", "10.2.7-h3").len(), 1);
        assert_eq!(
            affecting(&data, "paloalto_panos", "10.2.7-h30").len(),
            0,
            "past its own row's fix, whatever the train's row says"
        );
        assert_eq!(
            affecting(&data, "paloalto_panos", "10.2.8").len(),
            1,
            "no row of its own: the train's"
        );
        assert_eq!(affecting(&data, "paloalto_panos", "10.2.9").len(), 0);
    }
}
