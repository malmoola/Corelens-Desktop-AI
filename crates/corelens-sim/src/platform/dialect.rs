//! What a platform added after the first eight says, in one place per
//! platform: each is a module of its own beside this one, built from its
//! vendor's public documentation (named in its doc comment) and never from
//! a device, so nothing it does is evidence about hardware.
//!
//! [`Platform`](super::Platform)'s methods answer for these platforms
//! through their [`Dialect`]; the console asks [`Dialect::said`] first for
//! what a command does to the session beyond its reply.

use super::Mode;

/// What a command does to a session beyond a recorded reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    /// A setting of the session itself, answered in place: what the
    /// device prints for it (often nothing) and, where it sets paging,
    /// what it sets (`Some(None)` off, `Some(Some(n))` every `n` lines).
    Setting {
        reply: String,
        paging: Option<Option<usize>>,
    },
    /// The command asks before it acts and the next line answers: `yes`
    /// is printed after a `y`, `no` after anything else.
    Asks {
        question: String,
        yes: String,
        no: String,
    },
    /// The session moves to another mode and prints nothing.
    Moves(Mode),
    /// The session ends.
    Ends,
}

/// One platform's CLI as a session meets it.
pub trait Dialect: Sync {
    /// The prompt in `mode`, after `count` commands typed in the session
    /// (a platform whose prompt counts its commands shows the next one's
    /// number).
    fn prompt(&self, host: &str, user: &str, mode: &Mode, count: usize) -> String;

    /// The reply to a command the device does not have.
    fn unknown(&self, command: &str) -> String;

    /// What `command`, typed in `mode`, does to the session, where it is
    /// one of the platform's session commands; `None` for a command
    /// answered from the device's replies.
    fn said(&self, command: &str, mode: &Mode) -> Option<Said>;

    /// Whether `command` asks to be privileged (and the enable secret is
    /// asked for next where the login has one).
    fn escalates(&self, _command: &str) -> bool {
        false
    }

    /// The pager's marker after a page, given the lines on screen (`from`
    /// to `to`, counted from 1) and the reply's whole length.
    fn more(&self, from: usize, to: usize, total: usize) -> String;

    /// What takes `marker` off the line once a key is pressed.
    fn wipe(&self, marker: &str) -> String;

    /// The page length a session starts with when its device pages.
    fn page_length(&self) -> usize {
        24
    }
}

/// `width` spaces between carriage returns: how a marker is blanked where
/// the terminal is not driven by escape codes.
pub fn blanked(width: usize) -> String {
    format!("\r{}\r", " ".repeat(width))
}
