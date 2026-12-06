//! Huawei VRP (the S-series campus switches on V200), as its CLI is
//! described in Huawei's S-series Configuration Guide, Basic Configuration
//! ("CLI Overview": the views and their prompts, "Displaying Information"
//! and the split screen, the error messages) and the Command Reference
//! (`system-view`, `quit`, `return`, `screen-length temporary`,
//! `screen-width`), and the session scrapli_community's `huawei_vrp` driver
//! drives. Built from those documents, never from a device: nothing here is
//! evidence about hardware, and the words of `screen-width`'s question have
//! not been checked against one.
//!
//! - User view is `<Sysname>`, system view `[Sysname]`, entered with
//!   `system-view` and left with `quit` (one view up) or `return`; `quit`
//!   in user view ends the session.
//! - Output pauses every 24 lines at `  ---- More ----`; once a key is
//!   pressed the cursor goes back over the marker, blanks it and goes back
//!   again. `screen-length 0 temporary` turns paging off for the session
//!   and says that it applies to this terminal only.
//! - `screen-width 256` asks whether to go ahead and changes nothing a
//!   reply shows.
//! - A command the device does not have is marked with a caret and
//!   `Error: Unrecognized command found at '^' position.`

use super::dialect::{Dialect, Said};
use super::Mode;

const MORE: &str = "  ---- More ----";

pub struct Vrp;

impl Dialect for Vrp {
    fn prompt(&self, host: &str, _user: &str, mode: &Mode, _count: usize) -> String {
        match mode {
            Mode::Config(_) => format!("[{host}]"),
            _ => format!("<{host}>"),
        }
    }

    fn unknown(&self, _command: &str) -> String {
        "              ^\nError: Unrecognized command found at '^' position.\n".into()
    }

    fn said(&self, command: &str, mode: &Mode) -> Option<Said> {
        let words: Vec<String> = command
            .split_whitespace()
            .map(str::to_ascii_lowercase)
            .collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let config = matches!(mode, Mode::Config(_));
        match words.as_slice() {
            ["screen-length", "0", "temporary"] if !config => Some(Said::Setting { reply: "Info: The configuration takes effect on the current user terminal interface only.".into(), paging: Some(None) }),
            ["screen-length", n, "temporary"] if !config => {
                let n: usize = n.parse().ok()?;
                Some(Said::Setting { reply: "Info: The configuration takes effect on the current user terminal interface only.".into(), paging: Some(Some(n)) })
            }
            ["screen-width", n] if !config && n.parse::<usize>().is_ok() => Some(Said::Asks { question: "Warning: This operation will change the screen width of the current terminal. Continue? [Y/N]:".into(), yes: String::new(), no: String::new() }),
            ["system-view"] if !config => Some(Said::Moves(Mode::Config(Vec::new()))),
            ["quit"] | ["return"] if config => Some(Said::Moves(Mode::Privileged)),
            ["quit"] => Some(Said::Ends),
            _ => None,
        }
    }

    fn more(&self, _from: usize, _to: usize, _total: usize) -> String {
        MORE.into()
    }

    /// The cursor back over the marker, the marker blanked, the cursor back.
    fn wipe(&self, marker: &str) -> String {
        let n = marker.chars().count();
        format!("\x1b[{n}D{}\x1b[{n}D", " ".repeat(n))
    }
}
