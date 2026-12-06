//! AireOS's session quirks, from the Cisco Wireless Controller
//! Configuration Guide and Command Reference (see `platform/aireos.rs`):
//! an SSH session is asked for its user and password again in the shell
//! (the user echoed, the password not) before the first prompt, and
//! `logout` asks whether to save first where configuration was typed,
//! answered with a line. Not checked against a controller.

use super::{Console, Quirk};
use crate::platform::aireos;

/// Which of AireOS's questions is waiting for its line, and what has been
/// typed of it so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Waiting {
    User(String),
    /// The user given, and what has been typed of the password.
    Password(String, String),
    /// "Would you like to save them now? (y/N)"
    Save(String),
}

impl Console {
    /// The shell's own login before the first prompt.
    pub(super) fn aireos_greeting(&mut self) -> Vec<u8> {
        self.quirk = Some(Quirk::Aireos(Waiting::User(String::new())));
        format!("\r\n{}\r\n{}", aireos::BANNER, aireos::USER).into_bytes()
    }

    /// One byte of a line a question waits for. A line ends at a line
    /// feed; a carriage return is passed over.
    pub(super) fn aireos_key(&mut self, waiting: Waiting, b: u8) -> Vec<u8> {
        if b == b'\r' {
            return Vec::new();
        }
        let ended = b == b'\n';
        match waiting {
            Waiting::User(mut typed) if !ended => {
                typed.push(b as char);
                self.quirk = Some(Quirk::Aireos(Waiting::User(typed)));
                vec![b]
            }
            Waiting::User(typed) => {
                self.quirk = Some(Quirk::Aireos(Waiting::Password(typed, String::new())));
                format!("\r\n{}", aireos::PASSWORD).into_bytes()
            }
            Waiting::Password(user, mut typed) if !ended => {
                typed.push(b as char);
                self.quirk = Some(Quirk::Aireos(Waiting::Password(user, typed)));
                Vec::new()
            }
            Waiting::Password(user, typed) => {
                let login = &self.device.login;
                if user == login.username && typed == login.password {
                    self.quirk = None;
                    let banner = self
                        .device
                        .spec
                        .banner
                        .as_deref()
                        .map(super::crlf)
                        .unwrap_or_default();
                    format!("\r\n{banner}{}", self.prompt()).into_bytes()
                } else {
                    self.quirk = Some(Quirk::Aireos(Waiting::User(String::new())));
                    format!("\r\n{}", aireos::USER).into_bytes()
                }
            }
            Waiting::Save(mut typed) if !ended => {
                typed.push(b as char);
                self.quirk = Some(Quirk::Aireos(Waiting::Save(typed)));
                vec![b]
            }
            // Saved or not, the session ends; the simulator keeps no saved
            // configuration either way.
            Waiting::Save(_) => {
                self.quirk = None;
                self.closed = true;
                b"\r\n".to_vec()
            }
        }
    }

    /// `logout` asks whether to save first where configuration was typed.
    pub(super) fn aireos_answer(&mut self, command: &str) -> Option<String> {
        (command.trim() == "logout" && !self.configured.is_empty()).then(|| {
            self.quirk = Some(Quirk::Aireos(Waiting::Save(String::new())));
            aireos::SAVE.to_string()
        })
    }
}
