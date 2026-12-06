//! ArubaOS 8 on a mobility controller, as its CLI is described in the
//! ArubaOS 8 User Guide ("Command-Line Interface": the modes and their
//! prompts, the pager and its keys) and the ArubaOS 8 CLI Reference Guide
//! (`enable`, `disable`, `configure terminal`, `no paging`, `exit`, the
//! parse-error messages), and the session netmiko's `aruba_os` driver
//! opens. Built from those documents, never from a device: nothing here is
//! evidence about hardware, and the way the pager blanks its marker has not
//! been checked against one.
//!
//! - The prompt is the host name in parentheses: `(MC) >` in user mode,
//!   `(MC) #` once `enable` takes the enable password, `(MC) (config) #`
//!   after `configure terminal`.
//! - `disable` goes back to user mode; `exit` leaves configuration mode, or
//!   the session from either of the others; `end` leaves configuration.
//! - Output pauses every 24 lines at `--More-- (q) quit (u) pageup (/)
//!   search (n) repeat`, blanked by a carriage return, spaces and a
//!   carriage return once a key is pressed. `no paging`, in enable mode
//!   only, turns paging off for the session.
//! - A command the device does not have is marked with a caret and
//!   `% Invalid input detected at '^' marker.`

use super::dialect::{blanked, Dialect, Said};
use super::Mode;

const MORE: &str = "--More-- (q) quit (u) pageup (/) search (n) repeat";

pub struct ArubaOs;

impl Dialect for ArubaOs {
    fn prompt(&self, host: &str, _user: &str, mode: &Mode, _count: usize) -> String {
        match mode {
            Mode::Exec => format!("({host}) >"),
            Mode::Privileged => format!("({host}) #"),
            Mode::Config(_) => format!("({host}) (config) #"),
        }
    }

    fn unknown(&self, _command: &str) -> String {
        "                     ^\n% Invalid input detected at '^' marker.\n".into()
    }

    fn said(&self, command: &str, mode: &Mode) -> Option<Said> {
        let c = command.trim().to_ascii_lowercase();
        match (c.as_str(), mode) {
            ("no paging", Mode::Privileged) => Some(Said::Setting {
                reply: String::new(),
                paging: Some(None),
            }),
            ("configure terminal" | "configure t" | "conf t", Mode::Privileged) => {
                Some(Said::Moves(Mode::Config(Vec::new())))
            }
            ("exit" | "end", Mode::Config(_)) => Some(Said::Moves(Mode::Privileged)),
            ("disable", Mode::Privileged) => Some(Said::Moves(Mode::Exec)),
            ("exit" | "logout", Mode::Exec | Mode::Privileged) => Some(Said::Ends),
            _ => None,
        }
    }

    fn escalates(&self, command: &str) -> bool {
        command.trim() == "enable"
    }

    fn more(&self, _from: usize, _to: usize, _total: usize) -> String {
        MORE.into()
    }

    fn wipe(&self, marker: &str) -> String {
        blanked(marker.chars().count())
    }
}
