//! Ruckus ICX FastIron (08.0.9x), as its CLI is described in the Ruckus
//! FastIron Command Reference (`enable`, `exit`, `configure terminal`,
//! `skip-page-display`, the "Invalid input" message) and the FastIron
//! Management Configuration Guide ("CLI command modes", "Pausing and
//! scrolling output"), and the session scrapli_community's
//! `ruckus_fastiron` driver drives. Built from those documents, never from
//! a device: nothing here is evidence about hardware, and the way the pager
//! blanks its marker has not been checked against one.
//!
//! - Over SSH the prompt names the transport: `SSH@ICX>` in user EXEC,
//!   `SSH@ICX#` once `enable` takes the enable password, and
//!   `SSH@ICX(config)#` after `configure terminal`; none ends in a space.
//! - `exit` goes one mode back, and out of the session from user EXEC.
//! - Output pauses every 24 lines at `--More--, next page: Space, next
//!   line: Return key, quit: Control-c`, blanked by a carriage return,
//!   spaces and a carriage return once a key is pressed.
//!   `skip-page-display` turns paging off for the session, silently.
//! - A command the device does not have is answered
//!   `Invalid input -> <command>` and `Type ? for a list`.

use super::dialect::{blanked, Dialect, Said};
use super::Mode;

const MORE: &str = "--More--, next page: Space, next line: Return key, quit: Control-c";

pub struct Icx;

impl Dialect for Icx {
    fn prompt(&self, host: &str, _user: &str, mode: &Mode, _count: usize) -> String {
        match mode {
            Mode::Exec => format!("SSH@{host}>"),
            Mode::Privileged => format!("SSH@{host}#"),
            Mode::Config(_) => format!("SSH@{host}(config)#"),
        }
    }

    fn unknown(&self, command: &str) -> String {
        format!("Invalid input -> {command}\nType ? for a list\n")
    }

    fn said(&self, command: &str, mode: &Mode) -> Option<Said> {
        let c = command.trim().to_ascii_lowercase();
        match (c.as_str(), mode) {
            ("skip-page-display", Mode::Exec | Mode::Privileged) => Some(Said::Setting {
                reply: String::new(),
                paging: Some(None),
            }),
            ("configure terminal" | "conf t", Mode::Privileged) => {
                Some(Said::Moves(Mode::Config(Vec::new())))
            }
            ("exit" | "end", Mode::Config(_)) => Some(Said::Moves(Mode::Privileged)),
            ("exit", Mode::Privileged) => Some(Said::Moves(Mode::Exec)),
            ("exit" | "logout", Mode::Exec) => Some(Said::Ends),
            ("logout", Mode::Privileged) => Some(Said::Ends),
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
