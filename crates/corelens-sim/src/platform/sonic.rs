//! SONiC's shell as a session sees it, written from the SONiC command
//! reference (sonic-utilities' `doc/Command-Reference.md`): the `show`
//! commands run from bash at `admin@sonic:~$`, built with Python's click,
//! whose usage error is click's own; FRR's tables read through `show ip
//! ...`. Not checked against a device, and not evidence about one.
//!
//! What it does:
//! - **Prompt**: `user@host:~$ `.
//! - **No pager**: the command reference documents none for the commands
//!   a catalog sends; a device's `page_lines` is ignored.
//! - **Refusals**: click's `Error: No such command "<word>".` under its
//!   usage line for a `show` word it does not know, and bash's `-bash:
//!   <word>: command not found` for a program the switch does not have.
//!
//! Left out: `sudo config ...` (never sent), `vtysh` and the Docker
//! containers' own shells.

pub fn prompt(host: &str, user: &str) -> String {
    format!("{user}@{host}:~$ ")
}

pub fn unknown(command: &str) -> String {
    let words: Vec<&str> = command.split_whitespace().collect();
    match words.as_slice() {
        ["show", word, ..] => format!("Usage: show [OPTIONS] COMMAND [ARGS]...\nTry \"show -h\" for help.\n\nError: No such command \"{word}\".\n"),
        [first, ..] => format!("-bash: {first}: command not found\n"),
        [] => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_refuses_an_unknown_show_word_and_bash_an_unknown_program() {
        assert_eq!(unknown("show nosuch"), "Usage: show [OPTIONS] COMMAND [ARGS]...\nTry \"show -h\" for help.\n\nError: No such command \"nosuch\".\n");
        assert_eq!(
            unknown("net show system"),
            "-bash: net: command not found\n"
        );
    }
}
