//! NVIDIA Cumulus Linux's shell as a session sees it, NCLU (3.x and 4.x)
//! and NVUE (5.x) alike, written from NVIDIA's Cumulus Linux user guide:
//! the "Management VRF" page (the prompt `user@host:mgmt:~$` once the
//! management VRF is on, as it is from 4.0), the NCLU and NVUE command
//! references (`net show ...`, `nv show ... -o json`), and Debian's bash
//! and iproute2 for the Linux commands both catalogs send. Not checked
//! against a device, and not evidence about one.
//!
//! What it does:
//! - **Prompt**: `user@host:mgmt:~$ `.
//! - **No pager**: bash pages nothing, NCLU's `net show` pages nothing,
//!   and NVUE's `nv show` pages only when asked (`--paginate on`), which
//!   no catalog asks; a device's `page_lines` is ignored.
//! - **Refusals**: bash's `-bash: <word>: command not found` for a program
//!   the switch does not have (`net` on NVUE, `nv` on NCLU), NCLU's
//!   `ERROR: Command not found.` and NVUE's `Error: The requested item does
//!   not exist.` for words their own CLI does not know.
//!
//! Left out: `sudo` (never sent), NCLU's and NVUE's configuration
//! commands, the per-user history and completion.

/// Which configuration interface the switch runs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Cli {
    Nclu,
    Nvue,
}

pub fn prompt(host: &str, user: &str) -> String {
    format!("{user}@{host}:mgmt:~$ ")
}

/// The refusal of a command the switch does not answer.
pub fn unknown(cli: Cli, command: &str) -> String {
    let first = command.split_whitespace().next().unwrap_or_default();
    match (cli, first) {
        (Cli::Nclu, "net") => "ERROR: Command not found.\n".into(),
        (Cli::Nvue, "nv") => "Error: The requested item does not exist.\n".into(),
        _ => format!("-bash: {first}: command not found\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_cli_refuses_in_its_own_words_and_bash_refuses_the_other_s() {
        assert_eq!(
            unknown(Cli::Nclu, "net show nosuch"),
            "ERROR: Command not found.\n"
        );
        assert_eq!(
            unknown(Cli::Nclu, "nv show system"),
            "-bash: nv: command not found\n"
        );
        assert_eq!(
            unknown(Cli::Nvue, "net show system"),
            "-bash: net: command not found\n"
        );
        assert_eq!(
            unknown(Cli::Nvue, "nv show nosuch -o json"),
            "Error: The requested item does not exist.\n"
        );
        assert_eq!(
            unknown(Cli::Nvue, "show version"),
            "-bash: show: command not found\n"
        );
    }
}
