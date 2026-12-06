//! HPE Comware 7 (the FlexNetwork and FlexFabric switches), as its CLI is
//! described in HPE's Comware 7 Fundamentals Configuration Guide ("Using
//! the CLI": the views and their prompts, "Controlling the CLI output",
//! the error messages) and the Fundamentals Command Reference
//! (`screen-length disable`, `system-view`, `quit`, `return`). Built from
//! those documents and the session scrapli_community's `hp_comware`
//! driver drives, never from a device: nothing here is evidence about
//! hardware.
//!
//! - User view is `<Sysname>`, system view `[Sysname]`, entered with
//!   `system-view` and left with `quit` (one view up) or `return`; `quit`
//!   in user view ends the session.
//! - Output pauses every 24 lines at `  ---- More ----`; `screen-length
//!   disable` turns that off for the session, as a session setting that
//!   prints nothing. Once a key is pressed the cursor goes back over the
//!   marker, blanks it and goes back again.
//! - A command the device does not have is marked with a caret and
//!   `% Unrecognized command found at '^' position.`

use super::dialect::{Dialect, Said};
use super::Mode;

/// The marker a paused reply waits at.
const MORE: &str = "  ---- More ----";

pub struct Comware;

impl Dialect for Comware {
    fn prompt(&self, host: &str, _user: &str, mode: &Mode, _count: usize) -> String {
        match mode {
            Mode::Config(_) => format!("[{host}]"),
            _ => format!("<{host}>"),
        }
    }

    fn unknown(&self, _command: &str) -> String {
        "              ^\n % Unrecognized command found at '^' position.\n".into()
    }

    fn said(&self, command: &str, mode: &Mode) -> Option<Said> {
        let words: Vec<String> = command
            .split_whitespace()
            .map(str::to_ascii_lowercase)
            .collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let config = matches!(mode, Mode::Config(_));
        match words.as_slice() {
            ["screen-length", "disable"] if !config => Some(Said::Setting {
                reply: String::new(),
                paging: Some(None),
            }),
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
