//! AOS-S's session quirks, from the ArubaOS-Switch Basic Operation Guide
//! (see `platform/aoss.rs`): the copyright notice held on "Press any key
//! to continue" until a key arrives, and `logout` (or `exit` at the
//! operator's level) asking whether to log out, after asking whether to
//! save where the configuration has unsaved changes. Each question takes
//! one key, with no Enter. Not checked against a switch.

use super::{crlf, Console, Quirk};
use crate::platform::{aoss, Mode};

/// Which of AOS-S's questions is waiting for its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Waiting {
    /// The notice before the first prompt.
    AnyKey,
    /// "Do you want to save current configuration [y/n/^C]?"
    Save,
    /// "Do you want to log out [y/n]?"
    LogOut,
}

impl Console {
    /// The banner, then the notice held until a key is pressed.
    pub(super) fn aoss_greeting(&mut self) -> Vec<u8> {
        let banner = self
            .device
            .spec
            .banner
            .as_deref()
            .map(crlf)
            .unwrap_or_default();
        self.quirk = Some(Quirk::Aoss(Waiting::AnyKey));
        format!("\r\n{banner}{}", aoss::ANY_KEY).into_bytes()
    }

    /// One key at the question waiting for it. Any key passes the notice;
    /// at a question only its answers count, and any other key is ignored.
    pub(super) fn aoss_key(&mut self, waiting: Waiting, b: u8) -> Vec<u8> {
        match (waiting, b.to_ascii_lowercase()) {
            (Waiting::AnyKey, _) => {
                self.quirk = None;
                format!("\r\n{}", self.prompt()).into_bytes()
            }
            // Saving or not, the switch asks next whether to log out; the
            // simulator keeps no saved configuration either way.
            (Waiting::Save, k @ (b'y' | b'n')) => {
                self.quirk = Some(Quirk::Aoss(Waiting::LogOut));
                format!("{}\r\n{}", k as char, aoss::LOG_OUT).into_bytes()
            }
            // Control-C: neither saved nor logged out.
            (Waiting::Save, 0x03) => {
                self.quirk = None;
                format!("\r\n{}", self.prompt()).into_bytes()
            }
            (Waiting::LogOut, b'y') => {
                self.quirk = None;
                self.closed = true;
                b"y\r\n".to_vec()
            }
            (Waiting::LogOut, b'n') => {
                self.quirk = None;
                format!("n\r\n{}", self.prompt()).into_bytes()
            }
            _ => Vec::new(),
        }
    }

    /// `logout`, or `exit` at the operator's level, asks before it ends
    /// the session; `exit` at the manager's level goes to the operator's.
    pub(super) fn aoss_answer(&mut self, command: &str) -> Option<String> {
        let c = command.trim();
        match (&self.mode, c) {
            (Mode::Privileged, "exit") => {
                self.mode = Mode::Exec;
                Some(String::new())
            }
            (Mode::Exec | Mode::Privileged, "logout") | (Mode::Exec, "exit") => {
                let unsaved = !self.configured.is_empty();
                self.quirk = Some(Quirk::Aoss(if unsaved {
                    Waiting::Save
                } else {
                    Waiting::LogOut
                }));
                Some(if unsaved { aoss::SAVE } else { aoss::LOG_OUT }.to_string())
            }
            _ => None,
        }
    }
}
