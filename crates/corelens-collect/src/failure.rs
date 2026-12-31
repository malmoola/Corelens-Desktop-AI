//! Why a device's run ended before its plan, as the word
//! [`crate::run::DeviceRun::failure`] holds.
//!
//! A session that did not open is said by what stopped it, so that a
//! screen can tell a person what happened: a port nobody answered on is
//! not a login that ran out of time, and neither is a command that timed
//! out on a session that was open. An engine says which of them it was
//! beside its open reply's status ([`NOT_OPENED`]); the status alone
//! (`timeout`, `error`) still decides what a run does next.

use serde_json::Value;

use crate::session::Reply;

/// Nothing answered on the login port: no connection was ever made, and no
/// login was sent.
pub const NO_ANSWER: &str = "no_answer";
/// The host was given by a name no address was found for: there was nothing
/// to connect to, and no login was sent.
pub const NAME_UNKNOWN: &str = "name_unknown";
/// The login port refused the connection: something is at the address and
/// nothing listens there.
pub const CONNECTION_REFUSED: &str = "connection_refused";
/// The device answered and the login was not completed in the time given:
/// its SSH banner, its key exchange, the login itself (a push factor not
/// approved) or the session it grants after it.
pub const LOGIN_TIMEOUT: &str = "login_timeout";
/// The device took the login and was not at a prompt in the time given.
pub const NO_PROMPT: &str = "no_prompt";
/// A command timed out and the session closed with it: on an open
/// session, or while one was being prepared, once the device had drawn its
/// prompt (the step into a privilege level, a paging step, the question
/// that finds its contexts).
pub const COMMAND_TIMEOUT: &str = "timeout";

/// The device refused the login.
pub const LOGIN_REFUSED: &str = "auth";
/// The device took the login and refused the secret its privileged level
/// asks for: the enable password. The open reply's status is that of a
/// refused login, which a run does the same about.
pub const SECRET_REFUSED: &str = "enable_refused";
/// The device took the login and asks for an enable password, and the run was
/// given none: the login's own password, tried in its place, was not it. Said
/// apart from [`SECRET_REFUSED`], which is a password somebody typed.
pub const SECRET_MISSING: &str = "enable_missing";

/// A Windows computer, which a discovery sends no login to: found by what
/// its SSH server says of itself or by the ports it listens on.
pub const WINDOWS_HOST: &str = "windows_host";

/// A server, which a discovery sends no login to unless Servers is ticked
/// under "Log in to": found by what its SSH server says of itself.
pub const SERVER_HOST: &str = "server_host";

/// The key, beside an open reply's status, under which an engine says
/// which of the words above stopped the session.
pub const NOT_OPENED: &str = "not_opened";

/// The failure a session that did not open ends its device with: what the
/// engine says stopped it, where it says; otherwise the reply's status,
/// but for `timeout`. An open that ran out of time is a login that did,
/// unless the engine says a command of its own preparation did, sent
/// after the device had drawn its prompt.
pub fn of_open(opened: &Reply) -> String {
    let said = opened
        .extra
        .get(NOT_OPENED)
        .and_then(Value::as_str)
        .filter(|w| {
            is_not_opened(w)
                || matches!(
                    *w,
                    COMMAND_TIMEOUT | SECRET_REFUSED | SECRET_MISSING | WINDOWS_HOST | SERVER_HOST
                )
        });
    match (said, opened.status.as_str()) {
        (Some(word), _) => word.to_string(),
        (None, "timeout") => LOGIN_TIMEOUT.to_string(),
        (None, status) => status.to_string(),
    }
}

fn is_not_opened(word: &str) -> bool {
    matches!(
        word,
        NO_ANSWER | NAME_UNKNOWN | CONNECTION_REFUSED | LOGIN_TIMEOUT | NO_PROMPT
    )
}

/// Whether connecting to `host` failed at finding its address: a name, and
/// the system's own answer that it has none. The system says so in no kind
/// of its own: Unix's resolver by its words, Windows' by its code (host not
/// found, try again, no recovery, no address of that name).
pub fn name_not_found(host: &str, e: &std::io::Error) -> bool {
    host.parse::<std::net::IpAddr>().is_err()
        && (e
            .to_string()
            .contains("failed to lookup address information")
            || (cfg!(windows) && matches!(e.raw_os_error(), Some(11001..=11004))))
}

/// Whether a failure is of a session that never opened for want of an
/// answer, a completed login or a prompt, or that the device's login
/// refused: what a second way of reading the device (SNMP) may be tried
/// after. `timeout` is among them for a run kept by a version that said
/// every one of these with that word. A name with no address is not: there
/// is nothing to ask any other way either.
pub fn session_did_not_open(failure: &str) -> bool {
    (is_not_opened(failure) && failure != NAME_UNKNOWN)
        || login_refused(failure)
        || matches!(failure, "error" | COMMAND_TIMEOUT)
}

/// Whether a failure is of a device that refused what it was given to log
/// in with, the login itself or the secret its privileged level asks for:
/// another login may be tried, and nothing of the device was read.
pub fn login_refused(failure: &str) -> bool {
    matches!(failure, LOGIN_REFUSED | SECRET_REFUSED | SECRET_MISSING)
}

/// Whether a failure is of a port that stayed silent: nothing was there to
/// answer, or nothing between let it.
pub fn port_stayed_silent(failure: &str) -> bool {
    failure == NO_ANSWER
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn opened(status: &str, said: Option<&str>) -> Reply {
        let mut reply = Reply {
            status: status.into(),
            ..Default::default()
        };
        if let Some(word) = said {
            reply.extra.insert(NOT_OPENED.into(), json!(word));
        }
        reply
    }

    #[test]
    fn a_session_that_did_not_open_is_said_by_what_stopped_it() {
        assert_eq!(of_open(&opened("timeout", Some(NO_ANSWER))), NO_ANSWER);
        assert_eq!(
            of_open(&opened("error", Some(CONNECTION_REFUSED))),
            CONNECTION_REFUSED
        );
        assert_eq!(of_open(&opened("timeout", Some(NO_PROMPT))), NO_PROMPT);
        assert_eq!(of_open(&opened("error", Some(NAME_UNKNOWN))), NAME_UNKNOWN);
        // An open that ran out of time is not a command that did, unless
        // the engine says a command of the session's own preparation did.
        assert_eq!(of_open(&opened("timeout", None)), LOGIN_TIMEOUT);
        assert_ne!(of_open(&opened("timeout", None)), COMMAND_TIMEOUT);
        assert_eq!(
            of_open(&opened("timeout", Some(COMMAND_TIMEOUT))),
            COMMAND_TIMEOUT
        );
        // A refused secret is told from a refused login.
        let refused = of_open(&opened("auth", Some(SECRET_REFUSED)));
        assert_eq!(refused, SECRET_REFUSED);
        let missing = of_open(&opened("auth", Some(SECRET_MISSING)));
        assert_eq!(missing, SECRET_MISSING);
        assert!(login_refused(&missing));
        assert!(login_refused(&refused) && login_refused("auth") && !login_refused(NO_PROMPT));
        // Every other status is its own word, and a word that is none of
        // these is not taken from an engine.
        for status in ["auth", "host_key", "error", "unsupported", "refused"] {
            assert_eq!(of_open(&opened(status, None)), status);
            assert_eq!(of_open(&opened(status, Some("anything"))), status);
        }
    }

    #[test]
    fn what_may_be_read_another_way_is_every_session_that_did_not_open() {
        for failure in [
            NO_ANSWER,
            CONNECTION_REFUSED,
            LOGIN_TIMEOUT,
            NO_PROMPT,
            "auth",
            SECRET_REFUSED,
            "error",
            "timeout",
        ] {
            assert!(session_did_not_open(failure), "{failure}");
        }
        for failure in [
            NAME_UNKNOWN,
            "host_key",
            "unrecognised",
            "budget",
            "engine",
            "connection",
        ] {
            assert!(!session_did_not_open(failure), "{failure}");
        }
        assert!(port_stayed_silent(NO_ANSWER));
        assert!(!port_stayed_silent(NAME_UNKNOWN));
        assert!(!port_stayed_silent(CONNECTION_REFUSED));
        assert!(!port_stayed_silent(COMMAND_TIMEOUT));
    }
}
