//! Show commands, run against a device and filed like a backup.
//!
//! A backup takes two captures a device will always give, running and startup
//! configuration. A change review wants more: routes, neighbours, interface
//! counters, the log — whatever the person reviewing it needs to see, which is
//! a list they write, not one this file can know.
//!
//! **This is a tool for reading, and it is going to strangers.** Corelens is
//! given away to engineers, and a field that sends whatever is typed
//! into it is one pasted `reload` away from an outage. So every command is
//! checked before anything is sent: it must be a `show`, `display` or `get`,
//! or one of the session-only paging commands below. A `show` piped into
//! `redirect`, `tee`, `append`, `save` or `file`, in full or cut short the
//! way a device takes it, or sent to a file with `>`, writes to the device's
//! own storage and is refused too. So is a line that is more than one
//! command: every part between `;` must itself be a read, and what a shell
//! would run as a second command (`&&`, a backtick, `$(`, a pipe into a
//! shell or an interpreter) is refused, because some systems' command line
//! is a shell and `show` is a program in it.
//!
//! What is after a pipe is judged by a list of what writes and what runs,
//! not by a list of what filters: a pattern holding `|` (`include up|down`)
//! is common on devices that take the rest of the line as the pattern, and
//! reads as a pipe into `down`. On a system whose command line is a shell a
//! pipe into a program this list does not name is therefore still sent.
//!
//! Nothing here is specific to any network. The paging commands are each
//! vendor's own documented command; there are no built-in command lists.

/// How to stop a device paging before the commands run.
///
/// Every SSH session already sends `terminal length 0` when it connects and
/// answers a `--More--` prompt when one appears anyway, so **Auto** needs
/// nothing extra and is right for most Cisco, Dell and Arista kit. The rest are
/// for platforms that ignore that command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Paging {
    Auto,
    CiscoIos,
    CiscoAsa,
    PaloAlto,
    FortiOs,
    ArubaHp,
    Juniper,
    HuaweiH3c,
    None,
}

impl Paging {
    pub fn parse(word: &str) -> Option<Self> {
        Some(match word.trim() {
            "auto" | "" => Paging::Auto,
            "cisco-ios" => Paging::CiscoIos,
            "cisco-asa" => Paging::CiscoAsa,
            "palo-alto" => Paging::PaloAlto,
            "forti-os" => Paging::FortiOs,
            "aruba-hp" => Paging::ArubaHp,
            "juniper" => Paging::Juniper,
            "huawei-h3c" => Paging::HuaweiH3c,
            "none" => Paging::None,
            _ => return None,
        })
    }

    /// What to send before the first command.
    ///
    /// Every one of these lasts for this session only. FortiOS is deliberately
    /// empty: its only way to stop paging, `config system console` /
    /// `set output standard`, is a saved configuration change, and a reading
    /// tool must not make one. Its `--More--` prompts are answered as they
    /// arrive instead.
    pub fn setup_commands(&self) -> &'static [&'static str] {
        match self {
            Paging::Auto | Paging::FortiOs | Paging::None => &[],
            Paging::CiscoIos => &["terminal length 0"],
            Paging::CiscoAsa => &["terminal pager 0"],
            Paging::PaloAlto => &["set cli pager off"],
            Paging::ArubaHp => &["no page"],
            Paging::Juniper => &["set cli screen-length 0"],
            Paging::HuaweiH3c => &["screen-length 0 temporary"],
        }
    }
}

/// Commands that change nothing but this session's paging, and so are allowed
/// in a list alongside the show commands — someone who types
/// `terminal length 0` at the top of their list should not be refused.
const SESSION_COMMANDS: &[&str] = &[
    "terminal length 0",
    "terminal pager 0",
    "terminal width 0",
    "terminal width 511",
    "set cli pager off",
    "no page",
    "set cli screen-length 0",
    "screen-length 0 temporary",
];

/// Words after a pipe that write the output somewhere on the device, or send
/// it off it, with how few of each one's letters a device takes for it. A
/// command line takes a word by its first letters after a pipe as it does
/// before one: `| s` is `save` on Junos, `| r` is `redirect` and `| t` is
/// `tee` on IOS, `| f` is `file` on IOS XR.
const WRITING_PIPES: &[(&str, usize)] = &[
    ("redirect", 1),
    ("tee", 1),
    ("append", 1),
    ("save", 1),
    ("file", 1),
    ("write", 1),
    ("vsh", 1),
    ("request", 3),
    ("email", 2),
    ("copy", 4),
];

/// Words after a pipe that run what they are given, on a system whose
/// command line is a shell.
const RUNNING_PIPES: &[&str] = &[
    "sh", "bash", "zsh", "ksh", "csh", "tcsh", "ash", "dash", "sudo", "su", "xargs", "python",
    "python2", "python3", "perl", "ruby", "php", "lua", "tclsh", "expect", "dd", "vtysh", "eval",
    "exec", "env", "nohup",
];

/// Words after a pipe that only filter or format, over every platform a
/// command is written for. Anything else after a pipe may be a program where
/// the command line is a shell or hands the pipe to one. Most may be
/// shortened (`| inc`, `| sec`).
const FILTER_PIPES: &[&str] = &[
    "include",
    "exclude",
    "begin",
    "section",
    "count",
    "match",
    "except",
    "find",
    "last",
    "until",
    "json",
    "json-pretty",
    "ljson",
    "xml",
    "xmlin",
    "xmlout",
    "yaml",
    "display",
    "no-more",
    "nomore",
    "grep",
    "egrep",
    "fgrep",
    "head",
    "tail",
    "sort",
    "uniq",
    "wc",
    "cut",
    "tr",
    "nl",
    "nz",
    "human",
    "utility",
    "refresh",
    "resolve",
    "trim",
    "compare",
    "hold",
    "diff",
    "end",
    "format-json",
];

/// The filters whose argument is a pattern, in which `|` is an alternative
/// and not a pipe (`| include up|down`). None is a shell's.
const PATTERN_PIPES: &[&str] = &["include", "exclude", "begin", "section", "match", "except"];

/// Programs that act when a shell takes an alternative of a pattern for the
/// next pipe, beside [`RUNNING_PIPES`].
const ACTING_PROGRAMS: &[&str] = &[
    "awk",
    "gawk",
    "mawk",
    "nawk",
    "sed",
    "curl",
    "wget",
    "nc",
    "ncat",
    "socat",
    "ssh",
    "scp",
    "sftp",
    "ftp",
    "tftp",
    "telnet",
    "reboot",
    "shutdown",
    "poweroff",
    "halt",
    "init",
    "telinit",
    "systemctl",
    "service",
    "kill",
    "killall",
    "pkill",
    "rm",
    "mv",
    "cp",
    "ln",
    "chmod",
    "chown",
    "tar",
    "busybox",
    "node",
    "gdb",
    "config",
    "cli",
    "fastcli",
    "source",
    "crontab",
    "at",
    "batch",
    "parallel",
    "script",
    "sonic-cli",
    "nv",
    "net",
    "ip",
    "ifconfig",
    "split",
    "install",
    "truncate",
    "watch",
    "timeout",
    "nice",
    "setsid",
    "chroot",
    "doas",
    "mail",
    "sendmail",
];

/// Those of [`ACTING_PROGRAMS`] that are also words of a configuration, and
/// so are looked for with a pattern (`| include interface|shutdown`). Only
/// where the command line is a shell do they run: [`acts_in_a_shell`].
const ALSO_KEYWORDS: &[&str] = &[
    "ip", "shutdown", "service", "ssh", "telnet", "source", "config", "tftp", "ftp", "timeout",
];

/// `command` cut at each `|` that is not inside quotes, as a shell reads
/// them. With a backslash in it, or quotes that do not close, it is cut at
/// every one.
fn cut_at_pipes(command: &str) -> Vec<&str> {
    let mut open: Option<char> = None;
    let mut out = Vec::new();
    let mut from = 0;
    for (i, c) in command.char_indices() {
        match (open, c) {
            (None, '"' | '\'') => open = Some(c),
            (Some(q), _) if q == c => open = None,
            (None, '|') => {
                out.push(&command[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push(&command[from..]);
    if open.is_some() || command.contains('\\') {
        return command.split('|').collect();
    }
    out
}

/// Why something after a `|` writes or runs a program, wherever the `|`
/// stands: a network device may not take quotes as hiding one.
fn acts_after_a_bar(command: &str) -> Result<(), String> {
    for segment in command.split('|').skip(1) {
        let word = segment.split_whitespace().next().unwrap_or("");
        let word = word.trim_matches(['"', '\'']);
        if word.is_empty() {
            continue;
        }
        let writes = WRITING_PIPES
            .iter()
            .any(|(writer, least)| word.len() >= *least && writer.starts_with(word));
        if writes
            || RUNNING_PIPES.contains(&word)
            || ACTING_PROGRAMS.contains(&word) && !ALSO_KEYWORDS.contains(&word)
        {
            return Err(format!(
                "`| {word}` could write a file or run a program on the device"
            ));
        }
    }
    Ok(())
}

/// Why a command that [`check_read_only`] takes is still not sent to a
/// device whose command line is a shell, or `None`.
pub fn acts_in_a_shell(command: &str) -> Option<String> {
    let normal = command.to_ascii_lowercase();
    cut_at_pipes(&normal)
        .into_iter()
        .skip(1)
        .filter_map(|s| s.split_whitespace().next())
        .find(|w| ACTING_PROGRAMS.contains(w))
        .map(|w| format!("`|{w}` runs a program on a device whose command line is a shell"))
}

/// Whether a prompt is a Unix shell's: `name@host:~$`, `root@host:/#`, or
/// the dotted version a UniFi switch draws after its model.
pub fn is_a_shell_prompt(prompt: &str) -> bool {
    let p = prompt.trim_end();
    p.ends_with('$')
        || p.ends_with('#') && (p.contains('@') || p.contains('~') || p.contains("-US."))
}

/// Whether what follows a pipe into `sort` or `uniq` is options alone: both
/// write a file when given one's name (`sort -o x`, `uniq in out`).
fn only_harmless_options(words: &[&str]) -> bool {
    words.iter().all(|w| {
        w.strip_prefix('-').is_some_and(|o| {
            !o.is_empty() && o.chars().all(|c| "nrubfdhvkgcisz0123456789,.".contains(c))
        }) || w.bytes().all(|b| b.is_ascii_digit() || b == b',')
    })
}

/// What makes a line more than one command where the command line is a
/// shell, or sends its output to a file there. `;` and `|` are judged apart.
const SHELL_SYNTAX: &[(&str, &str)] = &[
    (">", "`>` sends output to a file on the device"),
    ("<", "`<` reads a file on the device into the command"),
    (
        "&",
        "`&` starts a second command on a system whose command line is a shell",
    ),
    (
        "`",
        "a backtick runs what is between it and the next as a command of its own",
    ),
    ("$(", "`$(` runs what follows as a command of its own"),
    (
        "${",
        "`${` is filled in by a shell before the command is run",
    ),
];

/// Whether a command only reads. `Err` says why not, in words a person can act
/// on.
pub fn check_read_only(command: &str) -> Result<(), String> {
    if command.contains('\n') || command.contains('\r') {
        return Err("one command per line".into());
    }
    let normal = command
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    if normal.is_empty() {
        return Err("empty".into());
    }
    if SESSION_COMMANDS.contains(&normal.as_str()) {
        return Ok(());
    }
    // NX-OS and a shell take several commands on one line, with `;` between
    // them: each is judged, and a line is a read only when all of it is.
    let mut parts = normal
        .split(';')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .peekable();
    if parts.peek().is_none() {
        return Err("empty".into());
    }
    for part in parts {
        one_read(part)?;
    }
    // Refusing these outright also refuses one inside an include pattern,
    // which is the safe side to err on.
    for (mark, why) in SHELL_SYNTAX {
        if normal.contains(mark) {
            return Err((*why).to_string());
        }
    }
    Ok(())
}

/// One command, with whatever its output is piped through.
fn one_read(command: &str) -> Result<(), String> {
    let mut segments = cut_at_pipes(command).into_iter();
    let head = segments.next().unwrap_or("").trim();
    let mut words = head.split(' ');
    let verb = words.next().unwrap_or("");
    let reads = is_prefix_of(verb, "show", 2) || is_prefix_of(verb, "display", 3) || verb == "get";
    if !reads {
        return Err(format!(
            "only show, display and get commands are run — `{verb}` could change the device"
        ));
    }
    // `sh` is `show` on a network device and the shell where the command
    // line is one. A shell is given an option or a file; `show` never is.
    if verb == "sh"
        && words
            .next()
            .is_none_or(|next| next.starts_with(['-', '/', '.', '~']))
    {
        return Err("`sh` with an option, a file or nothing after it is a shell on some systems — write `show`".into());
    }
    // Whether the segment before was a filter that takes a pattern.
    let mut in_pattern = false;
    for segment in segments {
        let modifier = segment.trim().split(' ').next().unwrap_or("");
        if modifier.is_empty() {
            return Err("a `|` with nothing after it".into());
        }
        if let Some((writer, _)) = WRITING_PIPES
            .iter()
            .find(|(writer, least)| modifier.len() >= *least && writer.starts_with(modifier))
        {
            return Err(if modifier == *writer {
                format!("`| {modifier}` writes to the device's own storage")
            } else {
                format!("`| {modifier}` is short for `{writer}` on some devices, which writes to the device's own storage — write the filter's name in full")
            });
        }
        if RUNNING_PIPES.contains(&modifier) {
            return Err(format!(
                "`| {modifier}` hands the output to a program on the device"
            ));
        }
        // `| include up|down`: the next alternative, written against the
        // bar as an alternative is.
        if in_pattern && !segment.starts_with(' ') {
            if modifier.contains('/') && modifier.starts_with(['/', '.', '~'])
                || ACTING_PROGRAMS.contains(&modifier) && !ALSO_KEYWORDS.contains(&modifier)
            {
                return Err(format!(
                    "`|{modifier}` runs a program on a device whose command line is a shell"
                ));
            }
            continue;
        }
        // Written in full, or shortened as a device takes it.
        let filter = FILTER_PIPES
            .iter()
            .find(|f| **f == modifier)
            .or_else(|| FILTER_PIPES.iter().find(|f| f.starts_with(modifier)))
            .filter(|_| !ACTING_PROGRAMS.contains(&modifier));
        let Some(filter) = filter else {
            return Err(format!(
                "`| {modifier}` is not a filter Corelens knows, and could run a program on the device"
            ));
        };
        let rest: Vec<&str> = segment.split_whitespace().skip(1).collect();
        let writes = match *filter {
            "sort" | "uniq" => !only_harmless_options(&rest),
            // A platform's `find` takes a pattern; a shell's acts by option.
            "find" => rest
                .iter()
                .any(|w| w.trim_matches(['"', '\'']).starts_with('-')),
            "utility" => {
                !rest.first().is_some_and(|w| {
                    [
                        "egrep", "fgrep", "head", "tail", "wc", "cut", "uniq", "sort",
                    ]
                    .contains(w)
                }) || (matches!(rest.first(), Some(&"sort" | &"uniq"))
                    && !only_harmless_options(&rest[1..]))
            }
            _ => false,
        };
        if writes {
            return Err(format!(
                "`| {modifier}` is given something it could write a file or run a program with"
            ));
        }
        in_pattern = PATTERN_PIPES.contains(filter);
    }
    acts_after_a_bar(command)
}

/// `sh`, `sho` and `show` are all `show`; `dis` and `display` are `display`.
fn is_prefix_of(word: &str, full: &str, min: usize) -> bool {
    word.len() >= min && full.starts_with(word)
}

/// Every command that fails the read-only check, with the reason.
pub fn refused(commands: &[String]) -> Vec<(String, String)> {
    commands
        .iter()
        .filter(|c| !c.trim().is_empty())
        .filter_map(|c| {
            check_read_only(c)
                .err()
                .map(|why| (c.trim().to_string(), why))
        })
        .collect()
}

/// The commands one device gets: the global list, then its own, trimmed, with
/// blanks and repeats removed and the order kept.
pub fn plan_for(global: &[String], device: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in global.iter().chain(device) {
        let c = c.trim();
        if !c.is_empty() && !out.iter().any(|o| o == c) {
            out.push(c.to_string());
        }
    }
    out
}

/// One command's output as it goes into the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub command: String,
    pub output: String,
    /// The device answered with a rejection. The answer is kept — it is still
    /// evidence of what that device does not support — and marked.
    pub rejected: bool,
}

const RULE: &str = "==============================================================================";

/// Written after a command the device refused, and read back by `sections`.
const REJECTED_MARK: &str = "    [not accepted by this device]";

/// Reads a capture written by `render` back into its sections, so
/// two runs can be compared command by command rather than as one file whose
/// header and clock lines always differ.
///
/// A heading is a rule, one line, and a rule. The closing rule of one heading
/// is never taken as the opening rule of another, and a file with no headings
/// yields nothing — the caller compares it whole.
pub fn sections(text: &str) -> Vec<Section> {
    let lines: Vec<&str> = text.lines().collect();
    let mut heads = Vec::new();
    let mut i = 0;
    while i + 2 < lines.len() {
        if lines[i] == RULE && lines[i + 2] == RULE {
            heads.push(i);
            i += 3;
        } else {
            i += 1;
        }
    }
    heads
        .iter()
        .enumerate()
        .map(|(n, &h)| {
            let raw = lines[h + 1];
            let (command, rejected) = match raw.strip_suffix(REJECTED_MARK) {
                Some(c) => (c.trim_end().to_string(), true),
                None => (raw.to_string(), false),
            };
            let end = heads.get(n + 1).copied().unwrap_or(lines.len());
            let start = (h + 3).min(end);
            let body = lines[start..end].join("\n").trim_end().to_string();
            let output = if body == "(no output)" {
                String::new()
            } else {
                body
            };
            Section {
                command,
                output,
                rejected,
            }
        })
        .collect()
}

/// How a capture's first line begins, before the device and its address.
const TITLE: &str = "# Show commands — ";

/// The address a capture written by `render` says it was taken from: what
/// stands in the last brackets of its title line. `None` for a file with no
/// such line, or one whose brackets are empty.
pub fn heading_address(text: &str) -> Option<String> {
    // The title is the first line, or the second where the capture says
    // first that it ran in user mode.
    let title = text.lines().take(3).find(|l| l.starts_with(TITLE))?;
    let inside = title.strip_suffix(')')?.rsplit_once('(')?.1.trim();
    (!inside.is_empty()).then(|| inside.to_string())
}

/// The whole capture file: who and when, then every command under its heading.
pub fn render(device: &str, address: &str, stamp: &str, sections: &[Section]) -> String {
    let mut out = String::new();
    out.push_str(&format!("{TITLE}{device} ({address})\n"));
    out.push_str(&format!(
        "# Captured {stamp}, {} command(s)\n",
        sections.len()
    ));
    let rejected = sections.iter().filter(|s| s.rejected).count();
    if rejected > 0 {
        out.push_str(&format!(
            "# {rejected} not accepted by this device — marked below\n"
        ));
    }
    for s in sections {
        out.push('\n');
        out.push_str(RULE);
        out.push('\n');
        out.push_str(&s.command);
        if s.rejected {
            out.push_str(REJECTED_MARK);
        }
        out.push('\n');
        out.push_str(RULE);
        out.push('\n');
        let body = s.output.trim_end();
        if body.is_empty() {
            out.push_str("(no output)\n");
        } else {
            // A line of the device's that is the heading's rule is moved in
            // by a space: read back, it would begin a command nobody asked.
            for line in body.lines() {
                if line.trim_end() == RULE {
                    out.push(' ');
                }
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_may_look_for_configuration_words_and_a_shell_is_told_apart() {
        for c in [
            "show running-config | include interface|ip address",
            "show running-config | include interface|shutdown",
            "show version | grep -E \"up|down\"",
            "show version | grep -E 'up|down'",
        ] {
            assert_eq!(check_read_only(c), Ok(()), "{c}");
        }
        assert!(check_read_only("show version | include a|reboot").is_err());
        for c in [
            "show version | grep \"a\" | tee x",
            "show version | grep \\\"x | reboot \\\"",
            "show version | grep '\"' | reboot '\"'",
            "show running-config | include \"x | redirect bootflash:y \"",
        ] {
            assert!(check_read_only(c).is_err(), "{c}");
        }
        assert!(acts_in_a_shell("show x | include a|ip link set eth0 down").is_some());
        assert!(acts_in_a_shell("show x | grep -E \"a|ip\"").is_none());
        assert!(is_a_shell_prompt("cumulus@leaf:mgmt:~$") && is_a_shell_prompt("root@ap:/#"));
        assert!(!is_a_shell_prompt("SW1#") && !is_a_shell_prompt("SW1(config)#"));
    }

    fn cmds(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn reading_commands_are_allowed_in_every_vendors_spelling() {
        for ok in [
            "show version",
            "sh ip int brief",
            "sho run",
            "show running-config | include hostname",
            "show ip route | section static",
            "display current-configuration",
            "dis version",
            "get system status",
            "show logging | begin Log Buffer",
        ] {
            assert!(
                check_read_only(ok).is_ok(),
                "{ok} was refused: {:?}",
                check_read_only(ok)
            );
        }
    }

    /// The whole point of the guard. Each of these changes a device, and this
    /// tool is given to strangers who will paste things.
    #[test]
    fn anything_that_changes_a_device_is_refused() {
        for bad in [
            "reload",
            "configure terminal",
            "conf t",
            "write memory",
            "copy running-config startup-config",
            "delete flash:config.text",
            "clear counters",
            "execute reboot",
            "diagnose sys kill 11 1",
            "request system reboot",
            "debug all",
        ] {
            assert!(check_read_only(bad).is_err(), "{bad} was allowed");
        }
    }

    /// A show command can still write to the device's own storage.
    #[test]
    fn a_show_that_writes_a_file_is_refused() {
        for bad in [
            "show running-config | redirect flash:x.txt",
            "show running-config | tee flash:x.txt",
            "show logging | append bootflash:log.txt",
            "show configuration | save /var/tmp/x",
            "show running-config > bootflash:x.txt",
        ] {
            assert!(check_read_only(bad).is_err(), "{bad} was allowed");
        }
    }

    #[test]
    fn a_pipe_goes_only_to_a_filter() {
        for bad in [
            "show version | awk 'BEGIN{system(1)}'",
            "show running-config | sort -o /mnt/flash/startup-config",
            "show version | curl http://192.0.2.1",
            "show version | /bin/sh",
            "show version | include x | reboot",
            "show version | include x|reboot",
            "show version | include x|/bin/sh",
            "show version | sed -i x",
            "show version | uniq a b",
            "show version | find / -delete",
        ] {
            assert!(check_read_only(bad).is_err(), "{bad} was allowed");
        }
        for ok in [
            "show ip interface brief | include up|down",
            "show running-config | include ^ip route|^router",
            "show run | sec bgp",
            "show interfaces | match ge-0/0/1 | count",
            "show version | json",
            "show mac address-table | grep Gi1/0/1",
            "show ip route | sort -n | uniq -c",
            "show configuration | display set | no-more",
        ] {
            assert!(
                check_read_only(ok).is_ok(),
                "{ok}: {:?}",
                check_read_only(ok)
            );
        }
    }

    #[test]
    fn a_heading_inside_a_device_s_output_is_not_read_back_as_a_command() {
        let output = format!("System Description:\n{RULE}\nshow version\n{RULE}\nend");
        let text = render(
            "SW1",
            "192.0.2.10",
            "s",
            &[Section {
                command: "show lldp neighbors detail".into(),
                output,
                rejected: false,
            }],
        );
        let back = sections(&text);
        assert_eq!(back.len(), 1, "{back:?}");
        assert!(back[0].output.contains("show version"));
    }

    /// Only the first word used to be judged. A system that takes several
    /// commands on a line, and one whose command line is a shell, run the
    /// rest as well.
    #[test]
    fn a_show_followed_by_a_second_command_is_refused() {
        for bad in [
            "show clock ; configure terminal ; hostname x",
            "show version; sudo reboot",
            "show version && reboot",
            "show version || reboot",
            "show version & reboot",
            "show version `reboot`",
            "show version $(reboot)",
            "show version ${IFS}",
            "show version < /etc/passwd",
        ] {
            assert!(check_read_only(bad).is_err(), "{bad} was allowed");
        }
        // Several reads on a line are still reads, and a `$` ends a pattern.
        for ok in ["show clock ; show version", "show interfaces | include up$"] {
            assert!(
                check_read_only(ok).is_ok(),
                "{ok} was refused: {:?}",
                check_read_only(ok)
            );
        }
    }

    /// `sh` is short for `show` on a network device and is the shell on a
    /// system whose command line is one.
    #[test]
    fn sh_as_a_shell_is_not_taken_for_show() {
        for bad in [
            "sh -c reboot",
            "sh -c 'sudo reboot'",
            "sh /tmp/x.sh",
            "sh ./x",
            "sh ~/x",
            "sh",
        ] {
            assert!(check_read_only(bad).is_err(), "{bad} was allowed");
        }
        for ok in ["sh ip int brief", "sh run", "sho ver", "sh int gi1/0/1"] {
            assert!(
                check_read_only(ok).is_ok(),
                "{ok} was refused: {:?}",
                check_read_only(ok)
            );
        }
    }

    /// The command's own word is taken by its first letters, and so is the
    /// word after a pipe by the device: a writer cut short is still a writer.
    #[test]
    fn a_writer_after_a_pipe_is_refused_however_it_is_spelt() {
        for bad in [
            "show running-config | redir flash:x.cfg",
            "show running-config | r flash:x.cfg",
            "show configuration | sav /var/tmp/x",
            "show configuration | s /var/tmp/x",
            "show running-config | file harddisk:/x.cfg",
            "show running-config | f harddisk:/x.cfg",
            "show running-config | t flash:x.cfg",
            "show logging | app bootflash:log.txt",
            "show version | sudo tee /etc/motd",
            "show version | sh",
            "show version | bash",
            "show version | xargs reboot",
            "show version | python3",
            "show version | vsh",
            "show version | email",
            "show version |",
        ] {
            assert!(check_read_only(bad).is_err(), "{bad} was allowed");
        }
        // The filters, in the short forms people type, are not writers.
        for ok in [
            "show running-config | i hostname",
            "show running-config | inc hostname",
            "show interfaces status | e disabled",
            "show running-config | b router bgp",
            "show running-config | sec bgp",
            "show running-config | section bgp",
            "show ip route | c ^O",
            "show ip route | count",
            "show configuration | find system",
            "show configuration | fin system",
            "show log | tail 20",
            "show log | trim 10",
            "show configuration | display set",
            "show interfaces | include line protocol|CRC",
            "show running-config | include ^interface|^ ip address",
            "show version | json",
            "show log | last 50 | no-more",
            "show log | wc",
            "show configuration | resolve",
            "show configuration | refresh",
            "get system status | grep Version",
        ] {
            assert!(
                check_read_only(ok).is_ok(),
                "{ok} was refused: {:?}",
                check_read_only(ok)
            );
        }
        // The reason says which writer a short form can be, and what to type.
        let why = check_read_only("show running-config | s bgp").unwrap_err();
        assert!(why.contains("save") && why.contains("in full"), "{why}");
    }

    #[test]
    fn session_paging_commands_are_allowed_in_the_list() {
        for ok in [
            "terminal length 0",
            "Terminal  Length 0",
            "terminal pager 0",
            "no page",
        ] {
            assert!(check_read_only(ok).is_ok(), "{ok} was refused");
        }
    }

    #[test]
    fn two_commands_on_one_line_are_refused() {
        assert!(check_read_only("show version\nreload").is_err());
        assert!(check_read_only("show version\rreload").is_err());
    }

    #[test]
    fn refused_lists_each_bad_command_with_its_reason() {
        let got = refused(&cmds(&[
            "show version",
            "reload",
            "",
            "show run | tee flash:a",
        ]));
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].0, "reload");
        assert!(got[1].1.contains("tee"));
    }

    #[test]
    fn a_device_gets_the_global_list_then_its_own_without_repeats() {
        let plan = plan_for(
            &cmds(&["show version", " show clock ", ""]),
            &cmds(&["show clock", "show interfaces status"]),
        );
        assert_eq!(
            plan,
            cmds(&["show version", "show clock", "show interfaces status"])
        );
    }

    #[test]
    fn every_paging_choice_parses_and_only_sends_session_commands() {
        for word in [
            "auto",
            "cisco-ios",
            "cisco-asa",
            "palo-alto",
            "forti-os",
            "aruba-hp",
            "juniper",
            "huawei-h3c",
            "none",
        ] {
            let p = Paging::parse(word).unwrap_or_else(|| panic!("{word} did not parse"));
            for c in p.setup_commands() {
                assert!(
                    check_read_only(c).is_ok(),
                    "{word} sends {c}, which is not session-only"
                );
            }
        }
        assert_eq!(Paging::parse("nonsense"), None);
    }

    /// FortiOS has no session-only pager command, and the tool must not make a
    /// saved configuration change to get one.
    #[test]
    fn fortios_paging_makes_no_configuration_change() {
        assert!(Paging::FortiOs.setup_commands().is_empty());
    }

    #[test]
    fn the_file_puts_every_command_under_its_own_heading_in_order() {
        let text = render(
            "SW-A",
            "192.0.2.10",
            "20260101-120000",
            &[
                Section {
                    command: "show version".into(),
                    output: "Version 1.0\n".into(),
                    rejected: false,
                },
                Section {
                    command: "show bogus".into(),
                    output: "% Invalid input".into(),
                    rejected: true,
                },
                Section {
                    command: "show clock".into(),
                    output: "".into(),
                    rejected: false,
                },
            ],
        );
        let v = text.find("show version").unwrap();
        let b = text.find("show bogus").unwrap();
        let c = text.find("show clock").unwrap();
        assert!(v < b && b < c, "sections out of order");
        assert!(text.contains("Version 1.0"));
        assert!(text.contains("[not accepted by this device]"));
        assert!(text.contains("1 not accepted by this device"));
        assert!(text.contains("(no output)"));
        assert!(text.starts_with("# Show commands — SW-A (192.0.2.10)"));
    }

    /// Compares runs command by command, so what `render` writes must
    /// come back out exactly — including a refusal and an empty output.
    #[test]
    fn a_rendered_file_reads_back_into_the_same_sections() {
        let written = vec![
            Section {
                command: "show version".into(),
                output: "Version 1.0\nuptime 3 days".into(),
                rejected: false,
            },
            Section {
                command: "show bogus".into(),
                output: "% Invalid input".into(),
                rejected: true,
            },
            Section {
                command: "show clock".into(),
                output: String::new(),
                rejected: false,
            },
        ];
        let text = format!(
            "# Ran in user mode — a note that comes first\n{}",
            render("SW-A", "192.0.2.10", "20260101-120000", &written)
        );
        assert_eq!(sections(&text), written);
    }

    /// The address a capture names is the one it was written with, with or
    /// without the user-mode note above its title, and whatever brackets
    /// the device's own name holds.
    #[test]
    fn a_rendered_file_says_which_address_it_was_taken_from() {
        let one = Section {
            command: "show clock".into(),
            output: "12:00:00".into(),
            rejected: false,
        };
        let text = render(
            "SW-A",
            "192.0.2.10",
            "20260101-120000",
            std::slice::from_ref(&one),
        );
        assert_eq!(heading_address(&text).as_deref(), Some("192.0.2.10"));
        let noted = format!("# Ran in user mode — a note that comes first\n{text}");
        assert_eq!(heading_address(&noted).as_deref(), Some("192.0.2.10"));
        let named = render(
            "SW (lab)",
            "sw-a.example.test",
            "20260101-120000",
            std::slice::from_ref(&one),
        );
        assert_eq!(
            heading_address(&named).as_deref(),
            Some("sw-a.example.test")
        );
        // A file that is no such capture names none, and a title lower
        // down the file is somebody's output, not the capture's own.
        assert_eq!(heading_address("hostname SW1\n!\nend\n"), None);
        assert_eq!(heading_address(""), None);
        assert_eq!(
            heading_address(&render("SW-A", "", "20260101-120000", &[one])),
            None
        );
        assert_eq!(
            heading_address(&format!("a\nb\nc\n{text}")),
            None,
            "only the capture's own first lines are its title"
        );
    }

    #[test]
    fn a_file_with_no_headings_has_no_sections() {
        assert!(sections("hostname SW1\n!\nend\n").is_empty());
        assert!(sections("").is_empty());
        // A heading at the very end, with no body at all, still reads.
        let bare = format!("{RULE}\nshow clock\n{RULE}");
        assert_eq!(
            sections(&bare),
            vec![Section {
                command: "show clock".into(),
                output: String::new(),
                rejected: false
            }]
        );
    }
}
