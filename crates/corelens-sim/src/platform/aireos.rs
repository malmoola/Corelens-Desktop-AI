//! AireOS, the Cisco wireless LAN controllers (3504, 5520, 8540), as a
//! session sees it.
//!
//! Written from Cisco's documentation, not from a controller: the Cisco
//! Wireless Controller Command Reference, release 8.10 (the `(name) >`
//! prompt and `(name) config>` once `config` is typed, there being no
//! `enable`; `config paging disable` and `config paging enable`, the
//! session's paging; the `--More-- or (q)uit` the pager stops at; a word it
//! does not know refused with "Incorrect Usage. Use the '?' or <TAB> key
//! to list commands."; `logout` asking "The system has unsaved changes.
//! Would you like to save them now? (y/N)" where configuration was typed)
//! and the Configuration Guide's CLI chapter (an SSH session asks for the
//! user and the password again in the shell, after `(Cisco Controller)`).
//! How the pager's marker is taken off once a key is pressed (spaces
//! between carriage returns) is not in the guides and was chosen as the
//! ASA's is. Nothing here was compared with a controller. This is not
//! hardware evidence: the session the Rust engine opens on it stays
//! unverified.

use super::Mode;

pub(super) const MORE: &str = "--More-- or (q)uit";

/// What the shell shows before it asks for the user, and its two
/// questions.
pub(crate) const BANNER: &str = "(Cisco Controller)";
pub(crate) const USER: &str = "User: ";
pub(crate) const PASSWORD: &str = "Password:";

/// What `logout` asks where configuration was typed and not saved.
pub(crate) const SAVE: &str =
    "The system has unsaved changes.\nWould you like to save them now? (y/N) ";

pub(super) fn prompt(host: &str, mode: &Mode) -> String {
    match mode {
        Mode::Config(_) => format!("({host}) config>"),
        _ => format!("({host}) >"),
    }
}

pub(super) fn unknown() -> String {
    "\nIncorrect Usage. Use the '?' or <TAB> key to list commands.\n".into()
}

/// `config paging disable` and `config paging enable`, answered with
/// nothing. `c` is lowercase and trimmed.
pub(super) fn is_session_command(c: &str) -> bool {
    c == "config paging disable" || c == "config paging enable"
}

pub(super) fn sets_paging(words: &[&str], length: usize) -> Option<Option<usize>> {
    match words {
        ["config", "paging", "disable"] => Some(None),
        ["config", "paging", "enable"] => Some(Some(length)),
        _ => None,
    }
}

/// `config` alone; `config <words>` is a one-line change made from the
/// operational prompt.
pub(super) fn enters_config(c: &str) -> bool {
    c == "config"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prompt_is_the_name_in_brackets_and_paging_is_a_config_line() {
        assert_eq!(prompt("WLC-1", &Mode::Privileged), "(WLC-1) >");
        assert_eq!(
            prompt("WLC-1", &Mode::Config(Vec::new())),
            "(WLC-1) config>"
        );
        assert_eq!(
            sets_paging(&["config", "paging", "disable"], 24),
            Some(None)
        );
        assert!(
            is_session_command("config paging enable") && !enters_config("config paging disable")
        );
    }
}
