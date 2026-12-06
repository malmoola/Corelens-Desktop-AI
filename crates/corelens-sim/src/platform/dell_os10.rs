//! Dell SmartFabric OS10 as a session sees it.
//!
//! Written from Dell's public SmartFabric OS10 User Guide (releases 10.5.x:
//! the "CLI basics" and "System management" chapters, and the `terminal`,
//! `configure` and `show version` command pages):
//! - a user logs straight in at EXEC mode, `OS10#` with the host name in
//!   place of `OS10`; there is no lower mode and no `enable`;
//! - `configure terminal` enters `OS10(config)#`;
//! - `terminal length <0-512>` sets the lines a page holds for the session,
//!   0 turning paging off;
//! - an unknown command is `% Error: Unrecognized command.`
//!
//! The pager's marker is taken as `--more--`, wiped with spaces between
//! carriage returns; the guides do not show it, so this is an assumption
//! that has not been checked. Nothing here is hardware evidence: no reply
//! was taken from a device.

use super::Mode;

pub(super) fn prompt(host: &str, mode: &Mode) -> String {
    match mode {
        Mode::Config(_) => format!("{host}(config)#"),
        _ => format!("{host}#"),
    }
}

pub(super) fn unknown() -> String {
    "% Error: Unrecognized command.\n".into()
}

pub(super) fn is_session_command(starts: &dyn Fn(&str) -> bool) -> bool {
    starts("terminal width") || starts("terminal monitor") || starts("terminal no monitor")
}

/// `terminal length <0-512>`.
pub(super) fn sets_paging(words: &[&str]) -> Option<Option<usize>> {
    match words {
        ["terminal", "length", n] => n
            .parse::<usize>()
            .ok()
            .filter(|n| *n <= 512)
            .map(|n| (n > 0).then_some(n)),
        _ => None,
    }
}

pub(super) const MORE: &str = "--more--";

pub(super) fn enters_config(command: &str) -> bool {
    matches!(command, "configure terminal" | "configure" | "conf t")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use crate::network::{Device, DeviceSpec, Login};
    use crate::Console;

    fn console(page_lines: Option<usize>) -> Console {
        let mut spec: DeviceSpec =
            serde_yaml_ng::from_str("{name: OS10-1, address: 127.31.0.10, platform: dell_os10}")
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
            enable: None,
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

    /// EXEC's `#` at login, its refusal of an unknown command, the
    /// `--more--` marker and `terminal length 0` turning paging off.
    #[test]
    fn exec_at_login_its_refusal_and_its_pager() {
        let mut c = console(Some(4));
        assert!(String::from_utf8(c.greeting())
            .unwrap()
            .ends_with("OS10-1#"));
        assert!(said(&mut c, "show foo\r").contains("% Error: Unrecognized command.\r\nOS10-1#"));
        assert!(said(&mut c, "show version\r").ends_with("--more--"));
        assert!(said(&mut c, "q").ends_with("OS10-1#"));
        said(&mut c, "terminal length 0\r");
        assert!(said(&mut c, "show version\r").ends_with("line 6\r\nOS10-1#"));
        said(&mut c, "configure terminal\r");
        assert!(said(&mut c, "\r").ends_with("OS10-1(config)#"));
    }
}
