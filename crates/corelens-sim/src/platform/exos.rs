//! Extreme Networks ExtremeXOS (31.x), as its CLI is described in the
//! ExtremeXOS User Guide ("Getting Started": the command prompt and its
//! counter, "Using the CLI": paging and the `Press <SPACE>` prompt) and the
//! ExtremeXOS Command Reference (`disable clipaging`, `disable cli
//! prompting`, `exit`, the syntax-error messages), and the session
//! netmiko's `extreme_exos` driver opens. Built from those documents, never
//! from a device: nothing here is evidence about hardware, and the way the
//! pager blanks its prompt has not been checked against one.
//!
//! - The prompt is the switch name, a dot and the number of the next
//!   command in the session, then `#` for an administrator: `SW.1 # `,
//!   `SW.2 # `, and so on. ExtremeXOS has no separate privileged mode.
//! - Output pauses every 24 lines at `Press <SPACE> to continue or <Q> to
//!   quit:`, blanked by a carriage return, spaces and a carriage return
//!   once a key is pressed. `disable clipaging` turns paging off for the
//!   session and `disable cli prompting` the questions commands ask; both
//!   answer nothing.
//! - A command the device does not have is marked with a caret and
//!   `%% Invalid input detected at '^' marker.`
//! - `exit`, `logout` and `quit` end the session.

use super::dialect::{blanked, Dialect, Said};
use super::Mode;

const MORE: &str = "Press <SPACE> to continue or <Q> to quit:";

pub struct Exos;

impl Dialect for Exos {
    fn prompt(&self, host: &str, _user: &str, _mode: &Mode, count: usize) -> String {
        format!("{host}.{} # ", count + 1)
    }

    fn unknown(&self, _command: &str) -> String {
        "                    ^\n%% Invalid input detected at '^' marker.\n".into()
    }

    fn said(&self, command: &str, _mode: &Mode) -> Option<Said> {
        match command.trim().to_ascii_lowercase().as_str() {
            "disable clipaging" => Some(Said::Setting {
                reply: String::new(),
                paging: Some(None),
            }),
            "enable clipaging" => Some(Said::Setting {
                reply: String::new(),
                paging: Some(Some(self.page_length())),
            }),
            "disable cli prompting" | "enable cli prompting" => Some(Said::Setting {
                reply: String::new(),
                paging: None,
            }),
            "exit" | "logout" | "quit" => Some(Said::Ends),
            _ => None,
        }
    }

    fn more(&self, _from: usize, _to: usize, _total: usize) -> String {
        MORE.into()
    }

    fn wipe(&self, marker: &str) -> String {
        blanked(marker.chars().count())
    }
}
