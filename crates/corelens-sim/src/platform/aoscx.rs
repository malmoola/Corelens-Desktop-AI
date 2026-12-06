//! AOS-CX, the Aruba CX switches (6000 to 10000 series), as a session
//! sees it.
//!
//! Written from HPE Aruba Networking's AOS-CX 10.x documentation, not from
//! a device: the Command-Line Interface Guide (the `name#` prompt of a
//! manager and `name>` of an operator, `enable`, `configure terminal`,
//! `page` and `no page`, the pager's `-- MORE --` line, `Invalid input:`
//! for a word the CLI does not know) and the Fundamentals Guide (the
//! banners before and after the login). The banner text a network gives a
//! device of this platform may be the one in
//! `crates/corelens-discover/fixtures/aoscx/ssh_login.txt`; nothing else
//! here was compared with a switch. This is not hardware evidence: the
//! session the Rust engine opens on it stays unverified.

use super::Mode;

/// The pager's line after a page: the CLI guide's wording.
pub(super) const MORE: &str = "-- MORE --, next page: Space, next line: Enter, quit: Control-C";

/// What takes the pager's line off once a key is pressed: a carriage
/// return and an erase-line code, as the CLI drives a VT100 terminal.
pub(super) const WIPE: &str = "\r\x1b[K";

pub(super) fn prompt(host: &str, mode: &Mode) -> String {
    match mode {
        Mode::Exec => format!("{host}>"),
        Mode::Privileged => format!("{host}#"),
        Mode::Config(_) => format!("{host}(config)#"),
    }
}

/// The CLI names the word it could not read; the last one is as good a
/// stand-in as any for a command the simulator has no reply to.
pub(super) fn unknown(command: &str) -> String {
    format!(
        "Invalid input: {}\n",
        command.split_whitespace().last().unwrap_or(command)
    )
}

/// `page` and `no page` (the session's paging), answered with nothing.
/// `c` is lowercase and trimmed.
pub(super) fn is_session_command(c: &str) -> bool {
    c == "page" || c == "no page"
}

pub(super) fn sets_paging(words: &[&str], length: usize) -> Option<Option<usize>> {
    match words {
        ["no", "page"] => Some(None),
        ["page"] => Some(Some(length)),
        _ => None,
    }
}

pub(super) fn enters_config(c: &str) -> bool {
    c == "configure terminal" || c == "configure" || c == "config"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manager_s_prompt_ends_in_a_hash_and_an_operator_s_in_a_bracket() {
        assert_eq!(prompt("CX-1", &Mode::Privileged), "CX-1#");
        assert_eq!(prompt("CX-1", &Mode::Exec), "CX-1>");
        assert_eq!(prompt("CX-1", &Mode::Config(Vec::new())), "CX-1(config)#");
    }

    #[test]
    fn paging_is_page_and_no_page() {
        assert_eq!(sets_paging(&["no", "page"], 24), Some(None));
        assert_eq!(sets_paging(&["page"], 24), Some(Some(24)));
        assert_eq!(sets_paging(&["terminal", "length", "0"], 24), None);
        assert!(unknown("show nothing here").starts_with("Invalid input: here"));
    }
}
