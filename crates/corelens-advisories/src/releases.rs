//! What a firewall itself says about newer releases of its software.
//!
//! Two vendors' devices answer this over the login already kept for them,
//! with no account at the vendor and nothing sent by this application:
//!
//! - **FortiOS**, `diagnose fdsm image-upgrade-matrix`: for each release,
//!   the releases it may be upgraded to, each marked Mature or Feature. It
//!   is what the device is *offered*, not a recommendation;
//! - **PAN-OS**, `request system software info preferred`: the releases the
//!   vendor prefers for that model, across trains.
//!
//! Both are compared within the train the device runs (7.6, 10.2): a move
//! to another train is a project of its own and is never called an update.
//! Where the device gave no answer for its train, that is what is said.

use serde::{Deserialize, Serialize};

/// A release, ordered as its vendor orders it: `7.6.9`, `10.2.18-h9`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Release {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    /// A PAN-OS hotfix; 0 for none.
    pub hotfix: u32,
}

impl Release {
    /// Reads `7.6.9`, `v7.6.9` or `10.2.18-h9`, and nothing else.
    pub fn parse(text: &str) -> Option<Release> {
        let text = text.trim();
        let text = text.strip_prefix('v').unwrap_or(text);
        let (base, hotfix) = match text.split_once("-h") {
            Some((base, h)) => (base, number(h)?),
            None => (text, 0),
        };
        let mut parts = base.split('.');
        let release = Release {
            major: number(parts.next()?)?,
            minor: number(parts.next()?)?,
            patch: number(parts.next()?)?,
            hotfix,
        };
        parts.next().is_none().then_some(release)
    }

    /// The train it belongs to.
    pub fn train(&self) -> (u32, u32) {
        (self.major, self.minor)
    }
}

impl std::fmt::Display for Release {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if self.hotfix > 0 {
            write!(f, "-h{}", self.hotfix)?;
        }
        Ok(())
    }
}

/// Digits alone: `parse` by itself takes a leading `+`.
fn number(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// How far along Fortinet says a release is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Maturity {
    Mature,
    Feature,
}

/// One release a device lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub release: Release,
    /// Where the vendor states one.
    pub maturity: Option<Maturity>,
}

/// What the device's list says about the release it runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Standing {
    /// It runs the newest its list has in this train.
    Current { listed: Listed },
    /// The list has a newer one in this train.
    Behind { listed: Listed },
    /// It runs something newer than all the list has in this train.
    Ahead { listed: Listed },
    /// The list has nothing in this train, or there was no list.
    NoAnswer,
}

/// The newest of `list` in the train of `running`, against it.
pub fn standing(running: Release, list: &[Listed]) -> Standing {
    let newest = list
        .iter()
        .filter(|l| l.release.train() == running.train())
        .max_by_key(|l| l.release);
    match newest {
        None => Standing::NoAnswer,
        Some(&listed) => match listed.release.cmp(&running) {
            std::cmp::Ordering::Greater => Standing::Behind { listed },
            std::cmp::Ordering::Equal => Standing::Current { listed },
            std::cmp::Ordering::Less => Standing::Ahead { listed },
        },
    }
}

/// FortiOS's list of upgrades.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FortiMatrix {
    /// How old the list was when the device printed it, in seconds.
    pub age_s: Option<u64>,
    /// Every upgrade with an image behind it: from, to.
    pub steps: Vec<(Listed, Listed)>,
}

impl FortiMatrix {
    /// Reads `diagnose fdsm image-upgrade-matrix`. A line of any other
    /// shape is passed over, and so is a step with no image to install.
    pub fn parse(output: &str) -> FortiMatrix {
        let mut matrix = FortiMatrix::default();
        for line in output.lines().map(str::trim) {
            if let Some(rest) = line.strip_prefix("Last update:") {
                let mut words = rest.split_whitespace();
                let age = words.next().and_then(|n| n.parse().ok());
                if words.next() == Some("secs") {
                    matrix.age_s = age;
                }
                continue;
            }
            let Some((from, rest)) = line.split_once("->") else {
                continue;
            };
            let Some((to, id)) = rest.split_once("(id:") else {
                continue;
            };
            if id.trim_end_matches(')').trim().is_empty() {
                continue;
            }
            if let (Some(from), Some(to)) = (forti_release(from), forti_release(to)) {
                matrix.steps.push((from, to));
            }
        }
        matrix
    }

    /// The releases it offers to upgrade to.
    pub fn offered(&self) -> Vec<Listed> {
        self.steps.iter().map(|(_, to)| *to).collect()
    }

    /// The furthest one upgrade takes `running` within its train: a device
    /// several releases behind may have to stop on the way.
    pub fn next_step(&self, running: Release) -> Option<Listed> {
        self.steps
            .iter()
            .filter(|(from, to)| from.release == running && to.release.train() == running.train())
            .map(|(_, to)| *to)
            .filter(|to| to.release > running)
            .max_by_key(|to| to.release)
    }
}

/// `v7.6.9.M(b3752)`, or `v7.6.8.(b3744)` where no maturity is stated.
fn forti_release(text: &str) -> Option<Listed> {
    let (release, build) = text.trim().split_once("(b")?;
    number(build.strip_suffix(')')?)?;
    let (release, maturity) = release.rsplit_once('.')?;
    Some(Listed {
        release: Release::parse(release)?,
        maturity: match maturity {
            "M" => Some(Maturity::Mature),
            "F" => Some(Maturity::Feature),
            "" => None,
            _ => return None,
        },
    })
}

/// Reads `request system software info preferred`: the releases under the
/// heading that begins with `Version`. An error the device prints in place
/// of the table gives none.
pub fn panos_preferred(output: &str) -> Vec<Listed> {
    output
        .lines()
        .skip_while(|l| !l.trim_start().starts_with("Version"))
        .skip(1)
        .filter_map(|l| Release::parse(l.split_whitespace().next()?))
        .map(|release| Listed {
            release,
            maturity: None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(text: &str) -> Release {
        Release::parse(text).unwrap()
    }

    /// Lines as a FortiGate on 7.6.8 printed them.
    const MATRIX: &str = "Last update: 50223 secs ago. Total: 294\n\
v8.0.2.F(b251) -> v8.0.3.F(b253)        (id:08000000FIMG0024200003)\n\
v7.6.9.M(b3752) -> v8.0.3.F(b253)       (id:08000000FIMG0024200003)\n\
v7.6.8.(b3744) -> v8.0.3.F(b253)        (id:08000000FIMG0024200003)\n\
v7.6.8.(b3744) -> v7.6.9.M(b3752)       (id:07006000FIMG0024206009)\n\
v7.6.7.M(b3704) -> v7.6.9.M(b3752)      (id:07006000FIMG0024206009)\n\
v7.6.7.M(b3704) -> v7.6.8.(b3744)       (id:)\n\
v7.6.1.F(b3457) -> v7.6.3.F(b3510)      (id:07006000FIMG0024206003)\n\
v7.6.0.F(b3401) -> v7.6.2.F(b3462)      (id:07006000FIMG0024206002)\n\
v7.0.6.(b366) -> v7.0.8.F(b418) (id:07000000FIMG0024200008)\n";

    /// As a PA-220 printed it.
    const PREFERRED: &str = "\n\
Version               Size          Released on Downloaded\n\
-------------------------------------------------------------------------\n\
10.2.18-h9           475MB  2026/07/21 11:38:17         no\n\
10.1.14-h13          418MB  2025/04/04 09:34:36         no\n\
9.1.18               295MB  2024/02/27 05:29:41         no\n\
9.1.17               295MB  2023/12/11 04:34:34         no\n";

    #[test]
    fn a_release_is_read_whole_and_ordered_by_number() {
        assert!(r("7.6.10") > r("v7.6.9"));
        assert!(r("10.2.18-h10") > r("10.2.18-h9"));
        assert!(r("10.2.18-h1") > r("10.2.18"));
        assert_eq!(r("10.2.18-h9").to_string(), "10.2.18-h9");
        for not in [
            "7.6",
            "7.6.9.1",
            "7.6.+9",
            "7.6.9-h",
            "7.6.9-beta1",
            "",
            "no",
        ] {
            assert_eq!(Release::parse(not), None, "{not:?}");
        }
    }

    #[test]
    fn a_fortigate_is_told_of_the_newest_in_its_own_train() {
        let m = FortiMatrix::parse(MATRIX);
        assert_eq!(m.age_s, Some(50_223));
        assert_eq!(m.steps.len(), 8, "the step with no image is not one");
        let newest = Listed {
            release: r("7.6.9"),
            maturity: Some(Maturity::Mature),
        };
        let offered = m.offered();
        assert_eq!(
            standing(r("7.6.8"), &offered),
            Standing::Behind { listed: newest }
        );
        assert_eq!(
            standing(r("7.6.9"), &offered),
            Standing::Current { listed: newest },
            "8.0 is another train"
        );
        assert_eq!(
            standing(r("7.6.11"), &offered),
            Standing::Ahead { listed: newest }
        );
        assert_eq!(standing(r("7.4.9"), &offered), Standing::NoAnswer);
    }

    #[test]
    fn an_upgrade_that_has_to_stop_on_the_way_says_where() {
        let m = FortiMatrix::parse(MATRIX);
        let next = |v| m.next_step(r(v)).map(|l| l.release.to_string());
        assert_eq!(next("7.6.0").as_deref(), Some("7.6.2"));
        assert_eq!(next("7.6.8").as_deref(), Some("7.6.9"));
        assert_eq!(next("7.6.9"), None);
    }

    #[test]
    fn a_palo_alto_firewall_is_held_against_its_preferred_release() {
        let list = panos_preferred(PREFERRED);
        assert_eq!(list.len(), 4);
        let is = |v| standing(r(v), &list);
        assert!(
            matches!(is("10.2.10-h5"), Standing::Behind { listed } if listed.release == r("10.2.18-h9"))
        );
        assert!(matches!(is("10.2.18-h9"), Standing::Current { .. }));
        assert!(matches!(is("10.2.18"), Standing::Behind { .. }));
        assert!(
            matches!(is("9.1.17"), Standing::Behind { listed } if listed.release == r("9.1.18")),
            "the newer of two in one train"
        );
        assert_eq!(is("11.1.4"), Standing::NoAnswer);
    }

    #[test]
    fn no_list_is_no_answer() {
        for text in [
            "",
            "Unknown action 0\nCommand fail. Return code -1\n",
            "Last update: never. Total: 0\n",
        ] {
            let m = FortiMatrix::parse(text);
            assert_eq!(m, FortiMatrix::default(), "{text:?}");
            assert_eq!(standing(r("7.6.8"), &m.offered()), Standing::NoAnswer);
        }
        for text in ["", "Server error : unable to reach the update server\n"] {
            assert!(panos_preferred(text).is_empty(), "{text:?}");
        }
    }
}
