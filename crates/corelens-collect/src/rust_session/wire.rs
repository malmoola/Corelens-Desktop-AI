//! Everything the Rust session writes to a device, and the only ways to
//! write it. A collection command reaches the wire only as an
//! [`Allowed`], which only the read-only allowlist makes; a session step
//! (paging, privilege, a context, closing) only as a [`SessionStep`], which
//! only the session-step vocabulary makes; the login's secret only as
//! [`Hidden`], which never prints; a user name typed into the shell (a
//! login the device asks for after the SSH one) only as a [`LoginName`],
//! which is one line and no more. The rest is a line end and the pager's
//! space.

use std::sync::LazyLock;

use regex::Regex;

use crate::session::Allowed;

/// The only shapes a session step may take: the sidecar's vocabulary
/// (`sidecar/corelens_sidecar/session.py`), word for word. A catalog is
/// data, but a step outside this is refused and never sent. Python's `$`
/// also matches before a final line end, which `\n?\z` says here.
static VOCABULARY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^(?:terminal |term |set cli |no page\n?\z|no paging\n?\z|config paging (?:disable|enable)\n?\z|screen-length|screen-width|skip-page-display\n?\z|stty cols ",
        r"|disable clipaging\n?\z|disable cli prompting\n?\z|set terminal (?:length|width) \d+\n?\z|paginate false\n?\z",
        r"|end\n?\z|abort\n?\z|config global\n?\z|config vdom\n?\z|edit \S+\n?\z|changeto (?:context \S+|system)\n?\z",
        r"|set system setting target-vsys \S+\n?\z|enable\n?\z|exit\n?\z|logout\n?\z|quit\n?\z|a\n?\z|y\n?\z|n\n?\z|\r?\n?\z)"
    ))
    .expect("a fixed pattern")
});

/// A step from the catalog's `session:` block that the vocabulary passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionStep(String);

impl SessionStep {
    /// The step, or why it is refused.
    pub fn new(step: &str) -> Result<SessionStep, String> {
        if VOCABULARY.is_match(step) {
            Ok(SessionStep(step.to_string()))
        } else {
            Err(format!(
                "session step {step:?} is outside the session vocabulary"
            ))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A secret to be typed (the enable secret). No `Debug`, no `Display`.
#[derive(Clone)]
pub struct Hidden(String);

impl Hidden {
    pub fn new(secret: &str) -> Hidden {
        Hidden(secret.to_string())
    }

    /// `text` with every appearance of the secret masked, for keeping
    /// what a device sent; the secret itself still never leaves.
    pub fn masked(&self, text: &str) -> String {
        if self.0.is_empty() {
            return text.to_string();
        }
        text.replace(self.0.as_str(), "[redacted]")
    }
}

/// A user name to type at a login the device draws in its shell: one
/// line of printable characters, so it can never end a line and start a
/// command.
#[derive(Clone)]
pub struct LoginName(String);

impl LoginName {
    pub fn new(name: &str) -> Result<LoginName, String> {
        if name.is_empty() || name.chars().any(char::is_control) {
            return Err("the user name is not one line of printable characters".into());
        }
        Ok(LoginName(name.to_string()))
    }
}

/// One thing written to the device.
pub enum Out<'a> {
    /// A collection command, without its line end.
    Command(&'a Allowed),
    /// A session step, without its line end.
    Step(&'a SessionStep),
    /// The secret a privilege level or a shell login asks for, without
    /// its line end.
    Secret(&'a Hidden),
    /// The user name a shell login asks for, without its line end.
    User(&'a LoginName),
    /// The line end.
    Return,
    /// The key that shows a pager's next page.
    PagerKey,
}

impl Out<'_> {
    pub fn bytes(&self) -> Vec<u8> {
        match self {
            Out::Command(c) => c.as_str().as_bytes().to_vec(),
            Out::Step(s) => s.0.as_bytes().to_vec(),
            Out::Secret(h) => h.0.as_bytes().to_vec(),
            Out::User(n) => n.0.as_bytes().to_vec(),
            Out::Return => b"\n".to_vec(),
            Out::PagerKey => b" ".to_vec(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every literal the catalogs give a session to type is in the
    /// vocabulary, but the steps no reading session needs.
    #[test]
    fn the_vocabulary_passes_session_steps_and_nothing_else() {
        for ok in [
            "terminal length 0",
            "terminal width 511",
            "set cli screen-length 0",
            "set cli pager off",
            "no page",
            "screen-length 0 temporary",
            "screen-width 256\ny\n\n",
            "config paging disable",
            "skip-page-display",
            "disable clipaging",
            "set terminal length 0",
            "paginate false",
            "config vdom",
            "edit root",
            "end",
            "config global",
            "changeto context CUST-A",
            "changeto system",
            "set system setting target-vsys vsys2",
            "enable",
            "exit",
            "logout",
            "y",
            "n",
            "a",
            "",
        ] {
            assert!(SessionStep::new(ok).is_ok(), "{ok:?}");
        }
        for refused in [
            "configure terminal",
            "reload",
            "write memory",
            "edit root\nset x",
            "changeto context a b",
            "enable secret 0 x",
            "/quit",
            "copy run start",
            "no page please",
        ] {
            assert!(SessionStep::new(refused).is_err(), "{refused:?}");
        }
    }

    /// A user name with a line end in it would type a second line; it is
    /// refused before anything is written.
    #[test]
    fn a_login_name_is_one_line() {
        assert_eq!(Out::User(&LoginName::new("sim").unwrap()).bytes(), b"sim");
        for bad in ["", "sim\nreload", "sim\r", "a\u{1b}[2J"] {
            assert!(LoginName::new(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_secret_cannot_be_printed() {
        let h = Hidden::new("FIXTURE-enable-secret");
        // `Hidden` has no Debug or Display; only its bytes leave it, onto the wire.
        assert_eq!(Out::Secret(&h).bytes(), b"FIXTURE-enable-secret");
    }
}
