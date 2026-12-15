//! FortiSwitchOS (7.x), as its CLI is described in Fortinet's FortiSwitchOS
//! Administration Guide ("Using the CLI": the prompt, configuration
//! objects, `end` and `exit`, the post-login banner to accept, the `--More--`
//! pager and `config system console` / `set output`) and the FortiSwitchOS
//! CLI Reference, and the session scrapli_community's FortiOS driver opens,
//! whose shell FortiSwitchOS shares. Built from those documents, never from
//! a device: nothing here is evidence about hardware.
//!
//! - The prompt is `SW # `, or `SW (object) # ` inside `config <path>`;
//!   `end` leaves the configuration, and `exit` ends the session from the
//!   top.
//! - Output pauses at `--More-- `, blanked by a carriage return, spaces and
//!   a carriage return once a key is pressed. Paging is the console's
//!   configuration (`set output standard`), which a read-only session does
//!   not change: it answers each marker instead.
//! - A post-login banner, where one is configured, may wait for `a`
//!   (`banner_accept` in a network), as on a FortiGate.
//! - A command the device does not have is answered
//!   `command parse error before '<word>'` and `Command fail. Return code
//!   -61`, as a FortiSwitch 224E on FortiSwitchOS 7.6.1 answered one in a
//!   real capture (it names the first word it does not know; this names the
//!   last).

use super::dialect::{blanked, Dialect, Said};
use super::Mode;

pub struct FortiSwitch;

impl Dialect for FortiSwitch {
    fn prompt(&self, host: &str, _user: &str, mode: &Mode, _count: usize) -> String {
        match mode {
            Mode::Config(path) if !path.is_empty() => format!(
                "{host} ({}) # ",
                path.last().map(String::as_str).unwrap_or_default()
            ),
            _ => format!("{host} # "),
        }
    }

    fn unknown(&self, command: &str) -> String {
        let word = command.split_whitespace().last().unwrap_or_default();
        format!("command parse error before '{word}'\nCommand fail. Return code -61\n")
    }

    fn said(&self, command: &str, mode: &Mode) -> Option<Said> {
        let c = command.trim();
        match (c, mode) {
            (_, Mode::Exec | Mode::Privileged) if c.starts_with("config ") => {
                let object = c.split_whitespace().last().unwrap_or_default().to_string();
                Some(Said::Moves(Mode::Config(vec![object])))
            }
            ("end" | "abort", Mode::Config(_)) => Some(Said::Moves(Mode::Privileged)),
            ("exit", Mode::Exec | Mode::Privileged) => Some(Said::Ends),
            _ => None,
        }
    }

    fn more(&self, _from: usize, _to: usize, _total: usize) -> String {
        "--More-- ".into()
    }

    fn wipe(&self, marker: &str) -> String {
        blanked(marker.chars().count())
    }
}
