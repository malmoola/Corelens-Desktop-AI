//! What a device says when it does not take a command, recognised in one
//! place for every path that reads a device.
//!
//! A device that does not know a command, cannot finish it, finds it could
//! mean several, or does not let this login run it, answers at once and in
//! a few lines. [`of`] reads such an answer: which kind of refusal it is,
//! and the device's own words, whole and bounded, with the line that
//! carries its `^` marker kept as it was printed. A long answer is never
//! read as a refusal: a log or a configuration can hold the same words
//! about something else.
//!
//! The wordings are each vendor's, from its documentation and from
//! sessions met in a lab: Cisco IOS, IOS-XE, NX-OS and ASA, Arista EOS,
//! Aruba AOS-CX and ArubaOS-Switch, Junos, PAN-OS, FortiOS, Comware and
//! VRP, RouterOS, Gaia, AireOS, and the shells of Cumulus, SONiC, OpenWrt
//! and UniFi.

/// What kind of refusal a device's answer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The device does not know the command or a word of it, here, in this
    /// mode, on this version.
    NotKnown,
    /// The command is known and something is missing after it.
    Incomplete,
    /// A shortened word could be several commands.
    Ambiguous,
    /// The login may not run it.
    NotPermitted,
    /// The command ran and the device says it failed.
    Failed,
}

impl Kind {
    /// The kind in a few plain words, as a result says it.
    pub fn words(self) -> &'static str {
        match self {
            Kind::NotKnown => "it does not know the command, or a word of it, in this form",
            Kind::Incomplete => "the command is not complete",
            Kind::Ambiguous => "a shortened word could be several commands",
            Kind::NotPermitted => "this login is not allowed to run it",
            Kind::Failed => "the command ran and failed",
        }
    }
}

/// A device's refusal of a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub kind: Kind,
    /// The one line that says so, without the space around it.
    pub line: String,
    /// The device's own lines, as printed, at most [`MAX_LINES`] of them
    /// and [`MAX_CHARS`] characters.
    pub words: String,
    /// The column of the device's `^` marker, counted from the start of the
    /// line the command was typed on (its prompt included), where the
    /// answer has one.
    pub marker: Option<usize>,
}

/// The most lines of an answer that can be a refusal: past that it is
/// output that happens to hold the words.
pub const MAX_ANSWER_LINES: usize = 12;
/// How far into an answer a refusal's own line stands.
const WITHIN: usize = 6;
/// The most of the device's words handed on.
pub const MAX_LINES: usize = 8;
pub const MAX_CHARS: usize = 600;

/// Each wording, in lower case, and where on the line it must stand. A
/// device's refusal is a line of its own that begins with the wording,
/// after what the device puts in front of a message (`%`, `ERROR:`, a
/// message number). The same words further into a line are data: a log's
/// line about somebody else's command, a description, a file's name.
#[derive(Clone, Copy)]
enum At {
    /// The message begins with it.
    Start,
    /// After the word it is about, in quotes: Junos's `'i' is ambiguous.`
    AfterQuoted,
    /// What a shell says of a program or a file, after their names:
    /// `-bash: show: command not found`.
    Shell,
}

const WORDINGS: &[(Kind, At, &str)] = &[
    // Incomplete and ambiguous before the general wordings: Comware's
    // "% Incomplete command found at '^' position." is not an unknown one.
    (Kind::Incomplete, At::Start, "incomplete command"),
    (Kind::Incomplete, At::Start, "type \""),
    (Kind::Incomplete, At::Start, "command incomplete"),
    (Kind::Incomplete, At::Start, "incomplete input"),
    (Kind::Incomplete, At::Start, "missing argument"),
    (Kind::Incomplete, At::Start, "missing mandatory argument"),
    (Kind::Ambiguous, At::Start, "ambiguous command"),
    (Kind::Ambiguous, At::AfterQuoted, "is ambiguous"),
    (Kind::Ambiguous, At::Start, "ambiguous input"),
    (Kind::NotPermitted, At::Start, "authorization failed"),
    (
        Kind::NotPermitted,
        At::Start,
        "command authorization failed",
    ),
    (Kind::NotPermitted, At::Start, "permission denied"),
    (Kind::NotPermitted, At::Start, "not authorized"),
    (Kind::NotPermitted, At::Start, "command not allowed"),
    (
        Kind::NotPermitted,
        At::Start,
        "cannot execute command. command not allowed",
    ),
    (Kind::NotPermitted, At::Start, "insufficient privilege"),
    (Kind::NotKnown, At::Start, "invalid input"),
    (Kind::NotKnown, At::Start, "invalid command"),
    (Kind::NotKnown, At::Start, "unknown command"),
    (Kind::NotKnown, At::Start, "unrecognized command"),
    (Kind::NotKnown, At::Start, "unrecognised command"),
    (Kind::NotKnown, At::Start, "invalid syntax"),
    (Kind::NotKnown, At::Start, "syntax error"),
    (Kind::NotKnown, At::Start, "command parse error"),
    (Kind::NotKnown, At::Start, "unknown action"),
    (Kind::NotKnown, At::Start, "wrong parameter found"),
    (Kind::NotKnown, At::Start, "too many parameters"),
    (Kind::NotKnown, At::Start, "bad command name"),
    (Kind::NotKnown, At::Start, "expected end of command"),
    (Kind::NotKnown, At::Start, "incorrect usage"),
    (Kind::NotKnown, At::Shell, "command not found"),
    (Kind::NotKnown, At::Shell, "no such file or directory"),
    (Kind::Failed, At::Start, "command fail. return code"),
];

/// The shells whose own words are read.
const SHELLS: &[&str] = &["sh", "ash", "dash", "bash", "busybox"];

/// `-sh: show: not found`, `ash: terminal: not found`, `sh: 1: show: not
/// found`: a BusyBox or Debian shell that has no program of that name.
fn shell_has_no_such_program(line: &str) -> bool {
    let Some((shell, rest)) = line.split_once(": ") else {
        return false;
    };
    let shell = shell.strip_prefix('-').unwrap_or(shell);
    matches!(shell, "sh" | "ash" | "dash" | "busybox")
        && rest.ends_with(": not found")
        && rest.len() > ": not found".len()
}

/// Whether a line is a shell speaking of one thing: its own name, the
/// thing's, and `words` to the line's end.
fn shell_says(lower: &str, words: &str) -> bool {
    let Some((shell, rest)) = lower.split_once(": ") else {
        return false;
    };
    SHELLS.contains(&shell.strip_prefix('-').unwrap_or(shell))
        && rest
            .trim_end_matches('.')
            .strip_suffix(words)
            .and_then(|thing| thing.strip_suffix(": "))
            .is_some_and(|thing| !thing.is_empty() && !thing.contains(' '))
}

/// Whether a line is a log's: it begins with a syslog priority, a
/// sequence number, a date or a time, a facility's tag, or a field of a
/// log written as `name=value`. What such a line says was said of
/// something else, at another time.
fn is_a_log_line(line: &str) -> bool {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let lower = line.trim_start().to_ascii_lowercase();
    // `*Mar  1 ...` and `.Mar  1 ...`: a clock that is not set or not synchronised.
    let t = lower.trim_start_matches(['*', '.']);
    let digits = |s: &str| s.chars().take_while(char::is_ascii_digit).count();
    // `<134>...`
    let priority = t
        .strip_prefix('<')
        .is_some_and(|r| digits(r) > 0 && r[digits(r)..].starts_with('>'));
    // `000042: ...`, `12:00:01 ...`, `2026-01-01...`, `01/01/2026 ...`
    let n = digits(t);
    let numbered = n > 0 && t[n..].starts_with([':', '-', '/']);
    // `Jan  1 ...`
    let dated = MONTHS.iter().any(|m| {
        t.strip_prefix(m)
            .is_some_and(|r| r.starts_with(' ') && digits(r.trim_start()) > 0)
    });
    // `%SYS-5-CONFIG_I: ...`
    let tagged = t.strip_prefix('%').is_some_and(|r| {
        let tag = r.split([' ', ':']).next().unwrap_or("");
        tag.matches('-').count() >= 2 && tag.chars().any(|c| c.is_ascii_digit())
    });
    // `date=2026-01-01 time=...`, `logid="0100032002" ...`
    let field = t.split([' ', '=']).next().is_some_and(|name| {
        !name.is_empty()
            && t[name.len()..].starts_with('=')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    });
    priority || numbered || dated || tagged || field
}

fn kind_of(line: &str) -> Option<Kind> {
    let t = line.trim();
    if shell_has_no_such_program(t) {
        return Some(Kind::NotKnown);
    }
    if is_a_log_line(t) {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    // What a device puts in front of its message: `%`, `^%`, `ERROR:`,
    // `Error:`, `error:`, and Gaia's message number.
    let mut bare = lower.as_str();
    loop {
        let less = bare.trim_start_matches(['%', '^', ' ']);
        let less = less.strip_prefix("error:").unwrap_or(less);
        if less.len() == bare.len() {
            break;
        }
        bare = less;
    }
    let numbered = bare.strip_prefix("clinfr").map(|rest| {
        rest.trim_start_matches(|c: char| c.is_ascii_digit())
            .trim_start()
    });
    let found = WORDINGS.iter().find(|(_, at, words)| match at {
        At::Start => bare.starts_with(words) || numbered.is_some_and(|n| n.starts_with(words)),
        At::AfterQuoted => bare
            .strip_prefix('\'')
            .and_then(|rest| rest.split_once("' "))
            .is_some_and(|(word, rest)| !word.contains(' ') && rest.starts_with(words)),
        At::Shell => shell_says(&lower, words),
    });
    match found {
        Some((kind, _, _)) => Some(*kind),
        // Any other message of Gaia's with a number is one it did not take.
        None => numbered.map(|_| Kind::NotKnown),
    }
}

/// Whether a line is nothing but a device's `^` marker, and its column.
fn marker(line: &str) -> Option<usize> {
    (line.trim() == "^").then(|| line.chars().take_while(|c| *c != '^').count())
}

/// The refusal in `output`, a command's answer with its echo and the
/// prompt after it taken off; `None` when the device answered the command.
pub fn of(output: &str) -> Option<Refusal> {
    let lines: Vec<&str> = output.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() || lines.len() > MAX_ANSWER_LINES {
        return None;
    }
    let (found, line) = lines
        .iter()
        .take(WITHIN)
        .find_map(|l| kind_of(l).map(|k| (k, l.trim())))?;
    // The words that deny a login are also what a log says of somebody
    // else's: only where little else was said.
    if found == Kind::NotPermitted && lines.len() > 3 {
        return None;
    }
    let mut words = String::new();
    for line in lines.iter().take(MAX_LINES) {
        let line = line.trim_end();
        if words.chars().count() + line.chars().count() + 1 > MAX_CHARS {
            break;
        }
        if !words.is_empty() {
            words.push('\n');
        }
        words.push_str(line);
    }
    if words.is_empty() {
        words = lines[0].trim_end().chars().take(MAX_CHARS).collect();
    }
    Some(Refusal {
        kind: found,
        line: line.chars().take(MAX_CHARS).collect(),
        words,
        marker: lines.iter().find_map(|l| marker(l)),
    })
}

/// The word of `command` a device's `^` marker stands under, where the
/// command was typed after a prompt `prompt_chars` long. A marker on the
/// space before a word means that word. `None` where the marker is not
/// under the command at all.
pub fn marked_word(command: &str, prompt_chars: usize, marker: usize) -> Option<&str> {
    let at = marker.checked_sub(prompt_chars)?;
    if at > command.chars().count() {
        return None;
    }
    let mut start = 0;
    let mut last = None;
    for word in command.split(' ') {
        let end = start + word.chars().count();
        if !word.is_empty() {
            // In this word, or on a space before it.
            if at < end {
                return Some(word);
            }
            last = Some(word);
        }
        start = end + 1;
    }
    // At the end of the line: the last word, which wants more after it.
    last
}

/// Whether a command asks the device for its own help: it ends in `?`,
/// which a network device answers with the words that may follow.
pub fn asks_for_help(command: &str) -> bool {
    command
        .split('|')
        .next()
        .unwrap_or("")
        .trim_end()
        .ends_with('?')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each vendor's refusal, as it prints it, and the kind it is.
    #[test]
    fn each_vendor_s_refusal_is_known_by_its_kind() {
        use Kind::*;
        let table: &[(&str, Kind, &str)] = &[
            ("Cisco IOS", NotKnown, "                 ^\n% Invalid input detected at '^' marker.\n"),
            ("Cisco IOS", Incomplete, "% Incomplete command.\n"),
            ("Cisco IOS", Incomplete, "% Type \"show ?\" for a list of subcommands\n"),
            ("Cisco IOS", Ambiguous, "% Ambiguous command:  \"show i\"\n"),
            ("Cisco IOS", NotKnown, "Translating \"shwo\"\n% Unknown command or computer name, or unable to find computer address\n"),
            ("Cisco IOS", NotPermitted, "Command authorization failed.\n"),
            ("Cisco IOS", NotPermitted, "% Authorization failed.\n"),
            ("Cisco NX-OS", NotKnown, "                    ^\n% Invalid command at '^' marker.\n"),
            ("Cisco NX-OS", Incomplete, "            ^\n% Incomplete command at '^' marker.\n"),
            ("Cisco NX-OS", NotPermitted, "% Permission denied for the role\n"),
            ("Cisco ASA", NotKnown, "           ^\nERROR: % Invalid input detected at '^' marker.\n"),
            ("Cisco ASA", Incomplete, "ERROR: % Incomplete command\n"),
            ("Cisco ASA", Ambiguous, "ERROR: % Ambiguous command:  \"show a\"\n"),
            ("Arista EOS", NotKnown, "% Invalid input\n"),
            ("Arista EOS", NotKnown, "% Invalid input (at token 2: 'neighbours')\n"),
            ("Arista EOS", Incomplete, "% Incomplete command\n"),
            ("Arista EOS", Ambiguous, "% Ambiguous command\n"),
            ("Aruba AOS-CX", NotKnown, "Invalid input: neighbours\n"),
            ("Aruba AOS-CX", Incomplete, "% Command incomplete.\n"),
            ("Aruba AOS-CX", Ambiguous, "% Ambiguous command.\n"),
            ("Aruba AOS-CX", NotPermitted, "Cannot execute command. Command not allowed.\n"),
            ("ArubaOS-Switch", NotKnown, "Invalid input: neighbours\n"),
            ("ArubaOS-Switch", Incomplete, "Incomplete input: lldp\n"),
            ("ArubaOS-Switch", Ambiguous, "Ambiguous input: sh\n"),
            ("Junos", NotKnown, "                 ^\nsyntax error, expecting <command>.\n"),
            ("Junos", NotKnown, "         ^\nunknown command.\n"),
            ("Junos", NotKnown, "                      ^\nsyntax error.\n"),
            ("Junos", Ambiguous, "       ^\n'i' is ambiguous.\nPossible completions:\n  iccp                 Show Inter Chassis Control Protocol information\n  igmp                 Show Internet Group Management Protocol information\n"),
            ("Junos", NotPermitted, "error: permission denied\n"),
            ("PAN-OS", NotKnown, "Unknown command: shwo\n"),
            ("PAN-OS", NotKnown, "Invalid syntax.\n"),
            ("FortiOS", NotKnown, "command parse error before 'neighbours'\nCommand fail. Return code -61\n"),
            ("FortiOS", NotKnown, "Unknown action 0\n"),
            ("FortiOS", Ambiguous, "ambiguous command before 'lldp'\nCommand fail. Return code -7\n"),
            ("FortiOS", Failed, "Command fail. Return code -61\n"),
            ("Comware", NotKnown, "                  ^\n % Unrecognized command found at '^' position.\n"),
            ("Comware", Incomplete, "                ^\n % Incomplete command found at '^' position.\n"),
            ("Comware", NotKnown, "            ^\n % Wrong parameter found at '^' position.\n"),
            ("Comware", NotKnown, "            ^\n % Too many parameters found at '^' position.\n"),
            ("VRP", NotKnown, "              ^\nError: Unrecognized command found at '^' position.\n"),
            ("VRP", Incomplete, "Error:Incomplete command found at '^' position.\n"),
            ("VRP", Ambiguous, "Error: Ambiguous command found at '^' position.\n"),
            ("RouterOS", NotKnown, "bad command name shwo (line 1 column 1)\n"),
            ("RouterOS", NotKnown, "syntax error (line 1 column 9)\n"),
            ("RouterOS", NotKnown, "expected end of command (line 1 column 18)\n"),
            ("Gaia", NotKnown, "CLINFR0329  Invalid command:'show foo'.\n"),
            ("Gaia", Incomplete, "CLINFR0349  Incomplete command.\n"),
            ("AireOS", NotKnown, "Incorrect usage.  Use the '?' or <TAB> key to list commands.\n"),
            ("Cumulus", NotKnown, "-bash: show: command not found\n"),
            ("SONiC", NotKnown, "bash: /system: No such file or directory\n"),
            ("OpenWrt", NotKnown, "-ash: show: not found\n"),
            ("UniFi", NotKnown, "-sh: show: not found\n"),
            ("Debian", NotKnown, "sh: 1: show: not found\n"),
        ];
        for (vendor, kind, said) in table {
            let r = of(said).unwrap_or_else(|| panic!("{vendor}: {said:?} is a refusal"));
            assert_eq!(r.kind, *kind, "{vendor}: {said:?}");
            assert!(said.contains(&r.line) && !r.line.is_empty(), "{vendor}");
            // The device's words come back whole, the marker's line as printed.
            for line in said.lines() {
                assert!(
                    r.words.contains(line.trim_end()),
                    "{vendor}: {line:?} in {:?}",
                    r.words
                );
            }
            assert_eq!(
                r.marker.is_some(),
                said.lines().any(|l| l.trim() == "^"),
                "{vendor}"
            );
        }
    }

    /// What a device prints in answer to a command, which only resembles a
    /// refusal or holds its words further in.
    #[test]
    fn an_answer_is_not_a_refusal() {
        let log: String = (0..30)
            .map(|i| {
                format!("Jan  1 00:00:{i:02}: %SYS-5-CONFIG_I: Configured from console by admin\n")
            })
            .collect::<String>()
            + "% Invalid input detected at '^' marker.\n";
        let long_with_refusal_on_top = format!("% Invalid input detected at '^' marker.\n{log}");
        for answer in [
            "",
            "\n\n",
            "hostname SW1\ninterface Gi0/1\n",
            "% BGP not active\n",
            "% No matching routes found\n",
            "% OSPF: No router process is configured\n",
            "Model:       USW-Lite-8-PoE\nHostname:    LAB-USW\n",
            "ssh: connect to host 192.0.2.9 port 22: not found\n",
            "Neighbor 192.0.2.4: not found in table\n",
            "config system global\n    set hostname \"FW\"\nend\n",
            "Total number of prefixes 0\n",
            // A log that says somebody was denied, among other lines.
            "Jan 1 00:00:01 sshd: Permission denied for user guest\nJan 1 00:00:02 a\nJan 1 00:00:03 b\nJan 1 00:00:04 c\n",
            log.as_str(),
            long_with_refusal_on_top.as_str(),
        ] {
            assert_eq!(of(answer), None, "{answer:?}");
        }
    }

    /// A short answer that holds a refusal's words as data: a log's line
    /// about another command, a filter's own match, a line of
    /// configuration. The device answered the command.
    #[test]
    fn a_refusal_s_words_inside_a_line_of_data_are_not_a_refusal() {
        for answer in [
            "Jan  1 00:00:01: %AAA-3-EXAMPLE: Authorization failed for user guest\n",
            "*Mar  1 00:00:01.000: %PARSER-4-BADCFG: syntax error in line 3\n",
            ".Mar  1 00:00:01.000: %PARSER-5-CFGLOG_LOGGEDCMD: invalid input detected\n",
            "000042: Jan  1 00:00:01: %SYS-5-EXAMPLE: Command authorization failed\n",
            "<134>Jan 1 00:00:01 fw1 cli: invalid input from 192.0.2.1\n",
            "2026-01-01T00:00:01Z sshd[1]: Permission denied (publickey)\n",
            "00:00:01 example: unknown command received\n",
            "date=2026-01-01 time=00:00:01 logdesc=\"Admin login failed\" msg=\"permission denied\"\n",
            "%SEC-6-EXAMPLE: list 10 denied; command not allowed\n",
            "%SEC-6-EXAMPLE: permission denied\n",
            " description uplink - invalid input seen here\n",
            "Last failure: Authorization failed\n",
            "sshd: user guest: permission denied\n",
            "ntpd: time.example.test: no such file or directory\n",
            "Reason for last reload: syntax error in startup-config\n",
            "The word 'i' is ambiguous here\n",
            // Two matches of `show logging | include Authorization failed`.
            "Jan  1 00:00:01: %AAA-3-EXAMPLE: Authorization failed\nJan  1 00:00:02: %AAA-3-EXAMPLE: Authorization failed\n",
        ] {
            assert_eq!(of(answer), None, "{answer:?}");
        }
        // The device's own words for the same things still are.
        for refusal in [
            "% Authorization failed.\n",
            "Command authorization failed.\n",
            "error: permission denied\n",
            "syntax error (line 1 column 9)\n",
        ] {
            assert!(of(refusal).is_some(), "{refusal:?}");
        }
    }

    #[test]
    fn the_device_s_words_are_bounded() {
        let said = format!(
            "% Invalid input detected at '^' marker.\n{}\n",
            "x".repeat(5_000)
        );
        let r = of(&said).unwrap();
        assert!(r.words.chars().count() <= MAX_CHARS, "{}", r.words.len());
        assert!(r.words.starts_with("% Invalid input"));
        let one = of(&format!("% Invalid input {}\n", "y".repeat(5_000))).unwrap();
        assert_eq!(one.words.chars().count(), MAX_CHARS);
    }

    #[test]
    fn the_marker_names_the_word_it_stands_under() {
        // `SW1#show ip interfce brief`, the marker under the `c`.
        let said = "                  ^\n% Invalid input detected at '^' marker.\n";
        let r = of(said).unwrap();
        assert_eq!(r.marker, Some(18));
        assert_eq!(
            marked_word("show ip interfce brief", 4, 18),
            Some("interfce")
        );
        // On the first letter of a word, and on the space before it.
        assert_eq!(
            marked_word("show ip interfce brief", 4, 12),
            Some("interfce")
        );
        assert_eq!(
            marked_word("show ip interfce brief", 4, 11),
            Some("interfce")
        );
        assert_eq!(marked_word("show ip interfce brief", 4, 4), Some("show"));
        // At the end of the line: the last word, which wants more after it.
        assert_eq!(marked_word("show ip", 4, 11), Some("ip"));
        // Not under the command at all.
        assert_eq!(marked_word("show ip", 4, 2), None);
        assert_eq!(marked_word("show ip", 4, 40), None);
    }

    #[test]
    fn a_command_that_ends_in_a_question_mark_asks_for_help() {
        for help in [
            "?",
            "show ?",
            "show ip ?",
            "show ip bgp ? | include summary",
            "get system ?  ",
        ] {
            assert!(asks_for_help(help), "{help}");
        }
        for not in [
            "show version",
            "show run | include a?",
            "show ? version",
            "",
        ] {
            assert!(!asks_for_help(not), "{not}");
        }
    }
}
