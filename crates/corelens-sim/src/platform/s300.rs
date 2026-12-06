//! The Cisco 300 series managed switches (SG300, SF300, SG350), as a
//! session sees it.
//!
//! Written from Cisco's documentation, not from a switch: the CLI Guide
//! for the Cisco 300 Series Managed Switches, release 1.4 (the `name#`
//! prompt of level 15 and `name>` of the user's level, `enable` asking
//! for its password, `configure` and `(config)#`, `terminal datadump` to
//! show a reply without stopping and `no terminal datadump` to stop again,
//! `terminal width`; no `terminal length`, which it does not know, nor
//! any other unknown word, the refusal being `% Unrecognized command`)
//! and the same guide's paging, whose line of keys after each page is
//! "More: <space>,  Quit: q or CTRL+Z, One line: <return> ". How the line
//! is taken off once a key is pressed (spaces between carriage returns)
//! is not in the guide and was chosen as the ASA's is. Nothing here was
//! compared with a switch. This is not hardware evidence: the session the
//! Rust engine opens on it stays unverified.

use super::Mode;

pub(super) const MORE: &str = "More: <space>,  Quit: q or CTRL+Z, One line: <return> ";

pub(super) fn prompt(host: &str, mode: &Mode) -> String {
    match mode {
        Mode::Exec => format!("{host}>"),
        Mode::Privileged => format!("{host}#"),
        Mode::Config(_) => format!("{host}(config)#"),
    }
}

pub(super) fn unknown() -> String {
    "% Unrecognized command\n".into()
}

/// `terminal datadump`, its `no` form and the terminal's width, answered
/// with nothing. `c` is lowercase and trimmed.
pub(super) fn is_session_command(c: &str) -> bool {
    c == "terminal datadump"
        || c == "no terminal datadump"
        || c.strip_prefix("terminal width ")
            .is_some_and(|n| n.parse::<usize>().is_ok())
}

pub(super) fn sets_paging(words: &[&str], length: usize) -> Option<Option<usize>> {
    match words {
        ["terminal", "datadump"] => Some(None),
        ["no", "terminal", "datadump"] => Some(Some(length)),
        _ => None,
    }
}

pub(super) fn enters_config(c: &str) -> bool {
    c == "configure" || c == "configure terminal"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datadump_stops_the_pager_and_terminal_length_is_unknown() {
        assert_eq!(prompt("SG-1", &Mode::Privileged), "SG-1#");
        assert_eq!(sets_paging(&["terminal", "datadump"], 24), Some(None));
        assert_eq!(
            sets_paging(&["no", "terminal", "datadump"], 24),
            Some(Some(24))
        );
        assert_eq!(sets_paging(&["terminal", "length", "0"], 24), None);
        assert!(
            !is_session_command("terminal length 0") && is_session_command("terminal width 511")
        );
    }
}
