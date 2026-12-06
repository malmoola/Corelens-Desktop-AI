//! The Vyatta shell as VyOS and Ubiquiti's EdgeOS present it, written from
//! their documentation: VyOS's "Command Line Interface" and "Operational
//! mode" pages (`set terminal length`, `set terminal width`, the pager),
//! Ubiquiti's EdgeRouter CLI primer (`terminal length`, the `:~$` prompt,
//! `show configuration commands`), and netmiko's `vyos_ssh.py` and
//! `ubiquiti/edge_ssh.py`, which name each one's paging command. Not
//! checked against a device, and not evidence about one.
//!
//! What it does:
//! - **Prompt**: `user@host:~$ ` in operational mode; `configure` enters
//!   configuration mode, `[edit]` above `user@host# `.
//! - **Pager**: operational output longer than the terminal goes through
//!   `less`, whose prompt is a bare `:` at the foot of the page; a key
//!   pressed there erases the line (`ESC [K`). VyOS turns it off with
//!   `set terminal length 0`, EdgeOS with `terminal length 0`; `stty cols`
//!   and the width commands are taken quietly.
//! - **Refusal**: `Invalid command: show [word]`, the word not known in
//!   brackets, as the shell's completion reports it.
//!
//! Left out: tab completion, `run` from configuration mode, commits.

/// Which of the two shells.
#[derive(Clone, Copy)]
pub enum Shell {
    Edgeos,
    Vyos,
}

pub fn prompt(host: &str, user: &str, configuring: bool) -> String {
    if configuring {
        format!("[edit]\r\n{user}@{host}# ")
    } else {
        format!("{user}@{host}:~$ ")
    }
}

/// The refusal of a command the shell does not know: the first word it
/// does not know in brackets, after the words before it.
pub fn unknown(command: &str) -> String {
    let words: Vec<&str> = command.split_whitespace().collect();
    // `show` and `set` are known; the word after them is the one refused.
    let at = usize::from(
        matches!(
            words.first(),
            Some(&"show" | &"set" | &"clear" | &"monitor")
        ) && words.len() > 1,
    );
    let before = words[..at].join(" ");
    let word = words.get(at).copied().unwrap_or_default();
    let shown = if before.is_empty() {
        format!("[{word}]")
    } else {
        format!("{before} [{word}]")
    };
    format!("\n  Invalid command: {shown}\n\n")
}

/// The words that set the terminal's length, for each shell.
pub fn sets_paging(shell: Shell, words: &[&str]) -> Option<Option<usize>> {
    let n = match (shell, words) {
        (Shell::Edgeos, ["terminal", "length", n])
        | (Shell::Vyos, ["set", "terminal", "length", n]) => n,
        _ => return None,
    };
    n.parse::<usize>().ok().map(|n| (n > 0).then_some(n))
}

pub fn is_session_command(shell: Shell, command: &str) -> bool {
    let c = command.trim();
    let starts = |p: &str| c.starts_with(p);
    starts("stty cols ")
        || match shell {
            Shell::Edgeos => starts("terminal length ") || starts("terminal width "),
            Shell::Vyos => starts("set terminal length ") || starts("set terminal width "),
        }
}

pub fn enters_config(command: &str) -> bool {
    matches!(command.trim(), "configure" | "conf")
}

/// `less`'s prompt.
pub const MORE: &str = ":";

/// What `less` writes when a key is pressed at its prompt.
pub const WIPE: &str = "\r\x1b[K";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_the_shell_does_not_know_names_the_word_it_refused() {
        assert_eq!(
            unknown("show nosuch thing"),
            "\n  Invalid command: show [nosuch]\n\n"
        );
        assert_eq!(
            unknown("terminal length 0"),
            "\n  Invalid command: [terminal]\n\n"
        );
    }

    #[test]
    fn each_shell_turns_its_pager_off_with_its_own_words() {
        assert_eq!(
            sets_paging(Shell::Edgeos, &["set", "terminal", "length", "0"]),
            None
        );
        assert_eq!(
            sets_paging(Shell::Vyos, &["set", "terminal", "length", "0"]),
            Some(None)
        );
        assert_eq!(sets_paging(Shell::Vyos, &["terminal", "length", "0"]), None);
        assert_eq!(
            sets_paging(Shell::Edgeos, &["terminal", "length", "0"]),
            Some(None)
        );
        assert_eq!(
            sets_paging(Shell::Edgeos, &["terminal", "length", "40"]),
            Some(Some(40))
        );
    }
}
