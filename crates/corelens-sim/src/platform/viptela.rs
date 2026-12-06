//! Viptela OS, the vEdge routers of Cisco SD-WAN, as a session sees it.
//!
//! Written from Cisco's documentation, not from a router: the Cisco SD-WAN
//! Command Reference (the operational mode's `name#` prompt, there being
//! no `enable`; `config` and `(config)#`; `paginate false` and `paginate
//! true`, `screen-length` and `screen-width`, all for the session only;
//! the `--More--` the pager stops at; a word the CLI does not know marked
//! with a caret and refused with `syntax error: unknown argument`). How
//! the pager's marker is taken off once a key is pressed (spaces between
//! carriage returns) is not in the reference and was chosen as the ASA's
//! is. Nothing here was compared with a router. This is not hardware
//! evidence: the session the Rust engine opens on it stays unverified.

use super::Mode;

pub(super) const MORE: &str = "--More--";

pub(super) fn prompt(host: &str, mode: &Mode) -> String {
    match mode {
        Mode::Config(_) => format!("{host}(config)# "),
        _ => format!("{host}# "),
    }
}

pub(super) fn unknown(command: &str) -> String {
    // The caret under the word the CLI could not read (the last word
    // stands in for it), counted from the start of the command.
    let at = command.rfind(' ').map(|i| i + 1).unwrap_or(0);
    format!("{}^\nsyntax error: unknown argument\n", "-".repeat(at))
}

/// `paginate`, `screen-length` and `screen-width`, answered with nothing.
/// `c` is lowercase and trimmed.
pub(super) fn is_session_command(c: &str) -> bool {
    let number = |rest: &str| rest.parse::<usize>().is_ok();
    c == "paginate false"
        || c == "paginate true"
        || c.strip_prefix("screen-length ").is_some_and(number)
        || c.strip_prefix("screen-width ").is_some_and(number)
}

pub(super) fn sets_paging(words: &[&str], length: usize) -> Option<Option<usize>> {
    match words {
        ["paginate", "false"] => Some(None),
        ["paginate", "true"] => Some(Some(length)),
        ["screen-length", n] => n.parse::<usize>().ok().map(|n| (n > 0).then_some(n)),
        _ => None,
    }
}

pub(super) fn enters_config(c: &str) -> bool {
    c == "config" || c == "config terminal" || c == "configure" || c == "configure terminal"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paginate_false_stops_the_pager_and_a_refusal_carries_a_caret() {
        assert_eq!(prompt("VE-1", &Mode::Privileged), "VE-1# ");
        assert_eq!(sets_paging(&["paginate", "false"], 24), Some(None));
        assert_eq!(sets_paging(&["screen-length", "0"], 24), Some(None));
        assert_eq!(sets_paging(&["terminal", "length", "0"], 24), None);
        assert_eq!(
            unknown("show foo"),
            "-----^\nsyntax error: unknown argument\n"
        );
    }
}
