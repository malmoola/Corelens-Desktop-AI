//! NVIDIA Onyx (MLNX-OS Ethernet) as a session sees it.
//!
//! Written from NVIDIA's public Onyx User Manual (Rev 5.7, with the 3.6.8008
//! examples, the 3.8.2004 manual and the 3.10 pages), its "Command Line
//! Interface (CLI)" and "User Interface" chapters, and netmiko's
//! `mellanox_mlnxos_ssh.py`, which drive the same CLI:
//! - the prompt is the host name, the high-availability state in brackets
//!   (`[standalone: master]` on a switch in no cluster), then ` > ` in
//!   Standard mode, ` # ` in Enable mode and ` (config) # ` in Config mode;
//! - `enable` reaches Enable mode with no password asked;
//! - `terminal length <5-999>` and `terminal width <34-999>` are per
//!   session and need no configuration mode; a length outside the range
//!   is refused like an unknown command;
//! - an unknown command is `% Unrecognized command "<word>".` followed by
//!   the help hint.
//!
//! The manual does not show the pager's marker. It is taken here as the
//! `lines N-M` of a less-style pager, an assumption that has not been
//! checked. Nothing here is hardware evidence: no reply was taken from a
//! device.

use super::Mode;

/// The high-availability part of the prompt of a switch in no cluster.
const HA: &str = "[standalone: master]";

pub(super) fn prompt(host: &str, mode: &Mode) -> String {
    match mode {
        Mode::Exec => format!("{host} {HA} > "),
        Mode::Privileged => format!("{host} {HA} # "),
        Mode::Config(_) => format!("{host} {HA} (config) # "),
    }
}

pub(super) fn unknown(command: &str) -> String {
    let word = command.split_whitespace().next().unwrap_or(command);
    format!("% Unrecognized command \"{word}\".\nType \"?\" for help.\n")
}

pub(super) fn is_session_command(starts: &dyn Fn(&str) -> bool) -> bool {
    starts("terminal width")
}

/// `terminal length <5-999>`: `Some(Some(n))` in range, `None` (refused,
/// answered as unknown) outside it.
pub(super) fn sets_paging(words: &[&str]) -> Option<Option<usize>> {
    match words {
        ["terminal", "length", n] => n
            .parse::<usize>()
            .ok()
            .filter(|n| (5..=999).contains(n))
            .map(Some),
        _ => None,
    }
}

pub(super) fn more(from: usize, to: usize) -> String {
    format!("lines {from}-{to} ")
}

pub(super) fn enters_config(command: &str) -> bool {
    matches!(command, "configure terminal" | "conf t" | "config terminal")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use crate::network::{Device, DeviceSpec, Login};
    use crate::Console;

    fn console(page_lines: Option<usize>) -> Console {
        let mut spec: DeviceSpec = serde_yaml_ng::from_str(
            "{name: ONYX-1, address: 127.31.0.9, platform: onyx, privileged: false}",
        )
        .unwrap();
        spec.page_lines = page_lines;
        let mut replies = BTreeMap::new();
        replies.insert(
            "show-version".to_string(),
            (1..=6)
                .map(|i| format!("line {i}"))
                .collect::<Vec<_>>()
                .join("\n"),
        );
        let login = Login {
            username: "u".into(),
            password: "p".into(),
            enable: Some("not-a-real-enable".into()),
            enable_asks_user: false,
        };
        Console::new(
            Arc::new(Device {
                spec,
                login,
                replies,
            }),
            "u",
            Arc::new(Mutex::new(Vec::new())),
        )
    }

    fn said(c: &mut Console, typed: &str) -> String {
        String::from_utf8(c.input(typed.as_bytes())).unwrap()
    }

    /// Standard mode's `>`, `enable` to `#` with no password asked even
    /// where the login has an enable secret, and the HA state in brackets.
    #[test]
    fn enable_needs_no_password_and_the_prompt_carries_the_ha_state() {
        let mut c = console(None);
        assert!(String::from_utf8(c.greeting())
            .unwrap()
            .ends_with("ONYX-1 [standalone: master] > "));
        let out = said(&mut c, "enable\r");
        assert!(!out.contains("Password"), "{out:?}");
        assert!(out.ends_with("ONYX-1 [standalone: master] # "), "{out:?}");
    }

    /// `terminal length` takes 5 to 999 and turns the pager off for a reply
    /// shorter than that; 0 is out of range and refused as Onyx refuses an
    /// unknown command.
    #[test]
    fn terminal_length_takes_its_documented_range_and_the_pager_shows_lines() {
        let mut c = console(Some(4));
        let out = said(&mut c, "show version\r");
        assert!(out.ends_with("lines 1-4 "), "{out:?}");
        let rest = said(&mut c, " ");
        assert!(
            rest.starts_with("\r\x1b[K"),
            "the marker is wiped: {rest:?}"
        );
        let mut c = console(Some(4));
        let refused = said(&mut c, "terminal length 0\r");
        assert!(
            refused.contains("% Unrecognized command \"terminal\"."),
            "{refused:?}"
        );
        said(&mut c, "terminal length 999\r");
        assert!(
            said(&mut c, "show version\r").ends_with("line 6\r\nONYX-1 [standalone: master] > ")
        );
        assert!(said(&mut c, "foo bar\r")
            .contains("% Unrecognized command \"foo\".\r\nType \"?\" for help."));
    }
}
