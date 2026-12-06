//! AOS-S, the ArubaOS-Switch and ProCurve switches (2530 to 5400R), as a
//! session sees it.
//!
//! Written from HPE Aruba Networking's ArubaOS-Switch 16.x documentation,
//! not from a device: the Basic Operation Guide (the `name#` prompt of the
//! manager and `name>` of the operator, `enable`, `configure`, `no page`
//! and `terminal length` and `width`, the copyright notice that waits on
//! "Press any key to continue", `logout` asking "Do you want to log out"
//! and, with the configuration unsaved, "Do you want to save current
//! configuration" first, each answered by a single key) and the Management
//! and Configuration Guide (the pager's `-- MORE --` line). The erase-line
//! code before the any-key line is the one Corelens's discovery met on a
//! lab 2930M (`corelens-discover/src/cli.rs`); nothing else here was
//! compared with a switch. This is not hardware evidence: the session the
//! Rust engine opens on it stays unverified.

use super::Mode;

/// The pager's line after a page, as AOS-CX words it too.
pub(super) const MORE: &str = super::aoscx::MORE;

/// What takes the pager's line off once a key is pressed.
pub(super) const WIPE: &str = "\r\x1b[K";

/// The line the copyright notice ends on, held until a key arrives, with
/// the erase-line code it is drawn with.
pub(crate) const ANY_KEY: &str = "\x1b[2KPress any key to continue";

/// What `logout` asks, and what it asks first when the running
/// configuration has unsaved changes. Each takes one key, no Enter.
pub(crate) const LOG_OUT: &str = "Do you want to log out [y/n]? ";
pub(crate) const SAVE: &str = "Do you want to save current configuration [y/n/^C]? ";

pub(super) fn prompt(host: &str, mode: &Mode) -> String {
    match mode {
        Mode::Exec => format!("{host}> "),
        Mode::Privileged => format!("{host}# "),
        Mode::Config(_) => format!("{host}(config)# "),
    }
}

/// The word it could not read, named as the CLI names it.
pub(super) fn unknown(command: &str) -> String {
    format!(
        "Invalid input: {}\n",
        command.split_whitespace().last().unwrap_or(command)
    )
}

/// `no page`, `page` and the terminal's length and width, answered with
/// nothing. A length of 0 is none the switch takes: it is refused, and
/// paging stays as it was. `c` is lowercase and trimmed.
pub(super) fn is_session_command(c: &str) -> bool {
    let number = |rest: &str| rest.parse::<usize>().is_ok_and(|n| n > 0);
    c == "page"
        || c == "no page"
        || c.strip_prefix("terminal width ").is_some_and(number)
        || c.strip_prefix("terminal length ").is_some_and(number)
}

pub(super) fn sets_paging(words: &[&str], length: usize) -> Option<Option<usize>> {
    match words {
        ["no", "page"] => Some(None),
        ["page"] => Some(Some(length)),
        ["terminal", "length", n] => n.parse::<usize>().ok().filter(|n| *n > 0).map(Some),
        _ => None,
    }
}

pub(super) fn enters_config(c: &str) -> bool {
    c == "configure" || c == "configure terminal" || c == "config"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prompt_ends_in_a_space_and_paging_is_no_page() {
        assert_eq!(prompt("SW", &Mode::Privileged), "SW# ");
        assert_eq!(prompt("SW", &Mode::Exec), "SW> ");
        assert_eq!(sets_paging(&["no", "page"], 24), Some(None));
        assert_eq!(
            sets_paging(&["terminal", "length", "40"], 24),
            Some(Some(40))
        );
        assert_eq!(
            sets_paging(&["terminal", "length", "0"], 24),
            None,
            "a length of 0 is not one the switch takes"
        );
        assert!(
            !is_session_command("terminal length 0") && is_session_command("terminal width 511")
        );
    }
}
