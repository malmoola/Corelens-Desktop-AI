//! MikroTik RouterOS's console as a session sees it, written from
//! MikroTik's own documentation: the RouterOS manual's "Command Line
//! Interface" and "Console login process" pages (the prompt, the
//! `+cet511w4098h` login options carried on the user name, `print
//! without-paging`, `/quit`) and scrapli_community's RouterOS driver, whose
//! notes say the console draws the prompt and the command twice after a
//! command. Not checked against a device, and not evidence about one.
//!
//! What it does:
//! - **Prompt**: `[user@identity] > `, the user without its login options.
//! - **Echo**: once as the line is typed, then once more after the line
//!   end, the prompt in front of it; a reply ends with the prompt drawn,
//!   a carriage return, and the prompt drawn again.
//! - **Login options**: `+` after the user name and letters and digits:
//!   `c` no colours, `e` a dumb terminal, `t` no terminal detection,
//!   `<n>w` columns, `<n>h` rows. The rows are where the console's pager
//!   stops, so `h4098` means a session pages nothing a catalog asks.
//! - **Pager**: past the rows, `-- [Q quit|D dump|down]`, unless the
//!   command ends with `without-paging`.
//! - **Refusal**: `bad command name <word> (line 1 column <n>)`.
//!
//! Left out: colours and the cursor drawing of a full terminal (the
//! console draws neither, whatever the options), the licence question of a
//! first login, menus entered by name (every catalog command is a whole
//! path from `/`).

/// The prompt at the root menu.
pub fn prompt(host: &str, user: &str) -> String {
    format!("[{user}@{host}] > ")
}

/// A reply's end: the prompt, a carriage return, the prompt again.
pub fn closing_prompt(prompt: &str) -> String {
    format!("{prompt}\r{prompt}")
}

/// What follows the line end of a typed command: the prompt and the
/// command again.
pub fn second_echo(prompt: &str, line: &str) -> String {
    format!("{prompt}{line}\r\n")
}

/// The user name the login was for, and the rows its options set:
/// `sim+cet511w4098h` is `sim`, 4098 rows. A name with no `+`, or with
/// anything but letters and digits after it, is the name itself.
pub fn login(user: &str) -> (&str, Option<usize>) {
    let Some((name, options)) = user.split_once('+') else {
        return (user, None);
    };
    if name.is_empty() || options.is_empty() || !options.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return (user, None);
    }
    // A number is followed by the letter it is for: `511w`, `4098h`.
    let mut rows = None;
    let mut digits = String::new();
    for c in options.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
        } else {
            if c == 'h' {
                rows = digits.parse().ok();
            }
            digits.clear();
        }
    }
    (name, rows)
}

/// The refusal of a command the console does not know: the first word of
/// its path, and the column that word starts at.
pub fn unknown(command: &str) -> String {
    let trimmed = command.trim_start();
    let column = command.len() - trimmed.len() + 1;
    let word = trimmed
        .trim_start_matches('/')
        .split(|c: char| c == '/' || c.is_whitespace())
        .next()
        .unwrap_or_default();
    let column = if trimmed.starts_with('/') {
        column + 1
    } else {
        column
    };
    format!("bad command name {word} (line 1 column {column})\n")
}

pub fn is_logout(command: &str) -> bool {
    matches!(command.trim(), "/quit" | "quit")
}

/// A `print` asked to page nothing: the command without the argument.
pub fn without_paging(command: &str) -> Option<&str> {
    command
        .trim_end()
        .strip_suffix(" without-paging")
        .map(str::trim_end)
}

pub const MORE: &str = "-- [Q quit|D dump|down]";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_login_options_ride_on_the_user_name() {
        assert_eq!(login("sim+cet511w4098h"), ("sim", Some(4098)));
        assert_eq!(login("sim+ct"), ("sim", None));
        assert_eq!(login("sim"), ("sim", None));
        assert_eq!(login("sim+c t"), ("sim+c t", None));
        assert_eq!(login("+cet"), ("+cet", None));
    }

    #[test]
    fn an_unknown_command_is_refused_with_its_first_word_and_column() {
        assert_eq!(
            unknown("show version"),
            "bad command name show (line 1 column 1)\n"
        );
        assert_eq!(
            unknown("/nosuch print"),
            "bad command name nosuch (line 1 column 2)\n"
        );
    }

    #[test]
    fn without_paging_is_taken_off_the_command() {
        assert_eq!(
            without_paging("/ip route print without-paging"),
            Some("/ip route print")
        );
        assert_eq!(without_paging("/ip route print"), None);
    }
}
