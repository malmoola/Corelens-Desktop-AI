//! IOS XR, Cisco's service-provider routers (ASR 9000, NCS 5500, 8000),
//! as a session sees it.
//!
//! Written from Cisco's documentation, not from a router: the IOS XR
//! System Management Command Reference (`terminal length` and `terminal
//! width`, each 0 to 512, a length of 0 for no paging) and the Getting
//! Started Guide (the prompt naming the route processor it runs on,
//! `RP/0/RSP0/CPU0:name#`, with no `enable`: a user's task groups, not a
//! privilege level, say what it may run; `configure` and `(config)#`; the
//! `--More--` pager IOS has; the `% Invalid input detected at '^' marker`
//! refusal; the time each show command's reply opens with, which the
//! simulated router's reply files carry). Nothing here was compared with a
//! router. This is not hardware evidence: the session the Rust engine
//! opens on it stays unverified.

use super::Mode;

/// The route processor a prompt names.
const NODE: &str = "RP/0/RSP0/CPU0";

pub(super) const MORE: &str = " --More-- ";

pub(super) fn prompt(host: &str, mode: &Mode) -> String {
    match mode {
        Mode::Config(_) => format!("{NODE}:{host}(config)#"),
        _ => format!("{NODE}:{host}#"),
    }
}

pub(super) fn unknown() -> String {
    "                ^\n% Invalid input detected at '^' marker.\n".into()
}

/// The terminal's length and width, 0 to 512, answered with nothing. `c`
/// is lowercase and trimmed.
pub(super) fn is_session_command(c: &str) -> bool {
    let size = |rest: &str| rest.parse::<usize>().is_ok_and(|n| n <= 512);
    c.strip_prefix("terminal length ").is_some_and(size)
        || c.strip_prefix("terminal width ").is_some_and(size)
}

pub(super) fn sets_paging(words: &[&str]) -> Option<Option<usize>> {
    match words {
        ["terminal", "length", n] => n
            .parse::<usize>()
            .ok()
            .filter(|n| *n <= 512)
            .map(|n| (n > 0).then_some(n)),
        _ => None,
    }
}

pub(super) fn enters_config(c: &str) -> bool {
    c == "configure" || c == "configure terminal" || c == "configure exclusive"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prompt_names_the_route_processor_and_there_is_no_enable() {
        assert_eq!(prompt("PE-1", &Mode::Privileged), "RP/0/RSP0/CPU0:PE-1#");
        assert_eq!(prompt("PE-1", &Mode::Exec), "RP/0/RSP0/CPU0:PE-1#");
        assert_eq!(
            prompt("PE-1", &Mode::Config(Vec::new())),
            "RP/0/RSP0/CPU0:PE-1(config)#"
        );
        assert_eq!(sets_paging(&["terminal", "length", "0"]), Some(None));
        assert_eq!(sets_paging(&["terminal", "length", "513"]), None);
        assert!(
            is_session_command("terminal width 512") && !is_session_command("terminal width 513")
        );
    }
}
