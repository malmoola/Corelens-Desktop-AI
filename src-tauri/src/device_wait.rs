//! How long a slow device is waited for: one number of seconds, kept with
//! this computer's preferences and used by everything that signs in over
//! SSH.
//!
//! Half a minute suits nearly every device. A small firewall in FIPS mode,
//! or one whose management side is overloaded, needs more, and then the
//! engineer says so. An address where nothing takes the connection is given
//! up on after eight to ten seconds whatever is chosen.
//!
//! The limits that hold a whole job, a command and a commit among them,
//! grow with it, so that a longer wait is never cut short by one of them.

use std::time::Duration;

use corelens_discover::ssh::{set_sign_in_wait, sign_in_wait, SIGN_IN_WAIT};

/// The preference, in seconds; the default where there is none.
pub const KEY: &str = "deviceWaitSecs";
const LEAST: u64 = 15;
const MOST: u64 = 180;

/// What a stored value stands for.
fn read(value: Option<&str>) -> Duration {
    value
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(SIGN_IN_WAIT, |s| Duration::from_secs(s.clamp(LEAST, MOST)))
}

/// Takes the preference as every session from now on uses it.
pub fn apply(value: Option<&str>) {
    set_sign_in_wait(read(value));
}

/// The stored preference, at start.
pub fn load(conn: &rusqlite::Connection) {
    if let Ok(all) = crate::db::all_settings(conn) {
        apply(all.get(KEY).map(String::as_str));
    }
}

const fn secs(least: u64, times: u64, wait: Duration, most: u64) -> Duration {
    let s = wait.as_secs() * times;
    let s = if s < least { least } else { s };
    Duration::from_secs(if s > most { most } else { s })
}

/// A read-only command's whole answer.
fn answer_for(wait: Duration) -> Duration {
    secs(30, 2, wait, 300)
}

/// A login and one read-only command, start to end.
fn whole_for(wait: Duration) -> Duration {
    secs(90, 6, wait, 600)
}

/// One of a change's commands, the whole configuration among them.
fn command_for(wait: Duration) -> Duration {
    secs(180, 5, wait, 900)
}

/// A login before a change, and the device identified.
fn login_for(wait: Duration) -> Duration {
    secs(90, 4, wait, 600)
}

/// A device that is away after a plan's own commit.
fn away_for(wait: Duration) -> Duration {
    secs(120, 4, wait, 600)
}

/// A PAN-OS commit: 16 minutes on a PA-220. Given up on, it goes on all the
/// same and what became of it is not known, so this errs on the long side.
fn commit_for(wait: Duration) -> Duration {
    secs(30 * 60, 15, wait, 45 * 60)
}

pub fn answer() -> Duration {
    answer_for(sign_in_wait())
}
pub fn whole() -> Duration {
    whole_for(sign_in_wait())
}
pub fn command() -> Duration {
    command_for(sign_in_wait())
}
pub fn login() -> Duration {
    login_for(sign_in_wait())
}
pub fn away() -> Duration {
    away_for(sign_in_wait())
}
pub fn commit() -> Duration {
    commit_for(sign_in_wait())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_wait_is_held_to_its_range_and_anything_else_is_the_default() {
        for (stored, want) in [
            (None, 30),
            (Some(""), 30),
            (Some("soon"), 30),
            (Some("60"), 60),
            (Some("1"), LEAST),
            (Some("9999"), MOST),
        ] {
            assert_eq!(read(stored).as_secs(), want, "{stored:?}");
        }
    }

    #[test]
    fn no_limit_cuts_a_longer_wait_short() {
        for wait in [15, 30, 60, 120, 180].map(Duration::from_secs) {
            // The banner, the key exchange and the first prompt.
            assert!(login_for(wait) >= wait * 3, "{wait:?}");
            assert!(whole_for(wait) >= wait * 3, "{wait:?}");
            assert!(away_for(wait) >= wait * 3, "{wait:?}");
            assert!(answer_for(wait) >= wait, "{wait:?}");
            assert!(commit_for(wait) >= Duration::from_secs(1800));
            // What an assistant waits for is longer than all of it.
            assert!(whole_for(wait) < corelens_mcp::bridge::CALL_LIMIT);
        }
        let usual = SIGN_IN_WAIT;
        assert_eq!(answer_for(usual).as_secs(), 60);
        assert_eq!(whole_for(usual).as_secs(), 180);
        assert_eq!(command_for(usual).as_secs(), 180);
        assert_eq!(login_for(usual).as_secs(), 120);
    }
}
