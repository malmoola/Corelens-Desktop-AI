//! Talking to a device's command line over an interactive shell.
//!
//! Network gear does not give you a clean request/response channel. You get a
//! terminal: it echoes what you typed, it pages long output, it prints a login
//! banner, and it signals "I am ready" only by drawing its prompt again. Every
//! function here exists to turn that stream back into an answer.
//!
//! This is the part most worth testing offline, because it is where a naive
//! implementation quietly corrupts a configuration backup — a stray `--More--`
//! or an echoed command line in the middle of a saved config is not something
//! anyone notices until they try to restore it.

/// A device prompt, as it appears at the end of the output.
///
/// Cisco prompts end in `>` in user mode and `#` in enable mode. FortiOS ends
/// in `#` for a super_admin and `$` for any other admin profile, which is what
/// a read-only account made for a discovery tool gets. Detection is on the
/// last non-empty line, because a configuration can contain lines that end in
/// `#` — a comment, a banner — and only the last one is the prompt.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Prompt {
    /// The whole prompt, for example `CORE-SW-01#`.
    pub text: String,
    /// The hostname in front of it, for example `CORE-SW-01`.
    pub hostname: String,
    /// `#` means enable mode; `>` means user mode and a config backup will
    /// fail until it is escalated.
    pub enabled: bool,
}

/// Finds the prompt at the end of a buffer, if the device has drawn one.
///
/// Returns `None` while output is still arriving, which is what the read loop
/// uses to decide whether to keep waiting.
pub fn find_prompt(buffer: &str) -> Option<Prompt> {
    // Judged on what the line *says*, not on the bytes that draw it.
    // A device that repaints after drawing its prompt — `LAB-SW1#` followed
    // by `ESC [ K` — used to end the buffer with the `K` of an erase, and no
    // prompt was ever found. `visible_text` has existed and the
    // pager matcher two lines away in the read loop already used it.
    let (raw, last) = buffer
        .lines()
        .rev()
        .map(|l| (l, visible_text(l)))
        .find(|(_, l)| !l.trim().is_empty())?;
    // A bare `>` is an FTD's prompt only where the device drew it, at the
    // start of its line: Junos indents a `>` in front of each active route,
    // and output that stops just after one must not end the read. The
    // visible text is trimmed, so the indentation is judged on the raw line.
    if last == ">" && !starts_with_the_mark(raw) {
        return None;
    }
    prompt_from_line(&last)
}

/// Whether a raw line opens with `>` itself. Colour and erase sequences in
/// front of it move nothing and are passed over; a space, a tab or a
/// sequence that moves the cursor (`ESC [ 20 C`) means the mark was drawn
/// somewhere along the line, which is output and not a prompt.
fn starts_with_the_mark(raw: &str) -> bool {
    let mut rest = raw.trim_start_matches('\r');
    while let Some(after) = rest.strip_prefix("\u{1b}[") {
        let end = after.find(|c: char| ('@'..='~').contains(&c));
        match end {
            Some(i) if matches!(after.as_bytes()[i], b'm' | b'K' | b'J') => {
                rest = after[i + 1..].trim_start_matches('\r')
            }
            _ => return false,
        }
    }
    rest.starts_with('>')
}

/// The prompt a device has drawn, read off the screen and checked against
/// what it sent.
///
/// The screen is what can read a painted prompt, and for every prompt with
/// a hostname in it that is enough. A bare `>` has nothing to be judged by,
/// and a long line of output that ends in one — markup in a replacement
/// message, a certificate — wraps to a row that is exactly that. So a bare
/// `>` is the prompt only where the device also sent it as a line of its
/// own.
pub fn prompt_drawn(screen: &crate::screen::Screen, raw: &str) -> Option<Prompt> {
    match find_prompt_on_screen(screen) {
        Some(p) if is_ftd_prompt(&p) => find_prompt(raw).filter(is_ftd_prompt),
        found => found,
    }
}

/// Whether `found` is plainly the session's own prompt, drawn and left.
///
/// A prompt is recognised by its shape, and a line of output can have the
/// shape: the close of a comment in a page of markup, a word and a hash.
/// Two things tell the device's prompt from such a line. It names the host
/// the session is on (`known`: the prompt at login, and the one the last
/// command ended at), and it is the last thing sent: a prompt is drawn and
/// waited at, where a line of output ends in a newline. Anything else that
/// reads like a prompt may still be one, a command having changed it, and
/// is believed once the device has gone quiet.
pub fn prompt_is_own(found: &Prompt, known: &[&Prompt], raw: &str) -> bool {
    let tail = visible_text(raw.rsplit('\n').next().unwrap_or(""));
    let Some(last) = prompt_from_line(&tail) else {
        return false;
    };
    if last.hostname != found.hostname {
        return false;
    }
    known.iter().any(|k| {
        if k.hostname.is_empty() || found.hostname.is_empty() {
            // An FTD's bare `>`, which names nothing: the same mark.
            return !k.text.is_empty()
                && k.hostname.is_empty()
                && found.hostname.is_empty()
                && k.text.trim() == found.text.trim();
        }
        // A long name is cut short in some modes' prompts.
        k.hostname == found.hostname
            || k.hostname.starts_with(&found.hostname)
            || found.hostname.starts_with(&k.hostname)
    })
}

/// The prompt on one already-visible line, if it is one.
///
/// Split out of [`find_prompt`] so the same rules can judge a line taken from
/// a stream and a line read off a rendered screen. Nothing about the
/// rules was ever wrong; they were being handed the wrong text.
pub fn prompt_from_line(line: &str) -> Option<Prompt> {
    // The prompt is drawn without a newline after it, so anything trailing is
    // still being written. Trailing spaces are tolerated; trailing text is not.
    let line = line.trim_end();
    // Comware and Huawei draw the name between angle brackets, and that is
    // the whole line: `<HPE-5130>`. It is the view reads are run from, and
    // there is no `enable` to give there, so it counts as privileged.
    if let Some(name) = line.strip_prefix('<').and_then(|l| l.strip_suffix('>')) {
        if !name.is_empty() && name.len() <= 64 && name.chars().all(is_hostname_char) {
            return Some(Prompt {
                text: line.to_string(),
                hostname: name.to_string(),
                enabled: true,
            });
        }
    }
    let (head, enabled) = match line.chars().last()? {
        '#' => (&line[..line.len() - 1], true),
        // `$` is FortiOS for "logged in, but not as super_admin". It is a real
        // prompt: the device is ready and will answer. Marked unprivileged;
        // FortiOS has no `enable`, and a backup reads what the profile allows
        // (`is_fortios_prompt`).
        '>' | '$' => (&line[..line.len() - 1], false),
        _ => return None,
    };

    let hostname = head.trim();
    // An FTD's own command line draws `> ` and nothing in front of it. A
    // line that is that mark alone is its prompt; with no hostname to judge
    // it by, only the whole line being `>` will do.
    if hostname.is_empty() && line == ">" {
        return Some(Prompt {
            text: line.to_string(),
            hostname: String::new(),
            enabled: false,
        });
    }
    let hostname = without_cluster_role(hostname);
    if hostname.is_empty() || hostname.len() > 64 {
        return None;
    }
    // A wireless controller draws the name in round brackets, with a mode
    // in a second pair: `(WLC-7005) #`, `(WLC-7005) (config) #`,
    // `(Cisco Controller) >`. The name is what the first pair holds.
    if let Some(rest) = hostname.strip_prefix('(') {
        let (name, after) = rest.split_once(')')?;
        let (name, after) = (name.trim(), after.trim());
        let words: Vec<&str> = name.split(' ').collect();
        let a_name = !name.is_empty()
            && words.len() <= 3
            && words
                .iter()
                .all(|w| !w.is_empty() && w.chars().all(is_hostname_char));
        let a_mode = after.is_empty()
            || (after.starts_with('(')
                && after.ends_with(')')
                && !after[1..after.len() - 1].contains(['(', ')']));
        if !a_name || !a_mode {
            return None;
        }
        return Some(Prompt {
            text: line.to_string(),
            hostname: name.to_string(),
            enabled,
        });
    }
    // A prompt in a sub-mode looks like `SW1(config-if)#`, and on FortiOS
    // inside a VDOM like `FGT (root) #` — with a space before the bracket.
    // The hostname is the part in front of it, so the bracket is removed
    // before anything else is judged.
    let base = hostname.split('(').next().unwrap_or(hostname).trim();
    // `user@host>` on Junos and PAN-OS, `[admin@host] >` on
    // RouterOS, `user@host:~$` on EdgeOS and VyOS. The hostname is what
    // follows the `@`, up to a colon that starts a working directory.
    let base = match base.rsplit_once('@') {
        Some((_, host)) => host
            .trim_matches(['[', ']', ' '])
            .split(':')
            .next()
            .unwrap_or("")
            .trim(),
        // A shell's prompt that leaves the user out: `leaf01:~$`.
        None if line.ends_with('$') && !base.contains(char::is_whitespace) => {
            base.split(':').next().unwrap_or(base)
        }
        None => base,
    };
    // IOS XR shows the route processor in front of the name:
    // `RP/0/RP0/CPU0:XR-1`. The name is what follows the colon.
    let base = match base.split_once(':') {
        Some((rp, name)) if is_route_processor(rp) => name,
        _ => base,
    };
    // An ASA shows its context and its failover state after the name:
    // `fw01/admin`, `FW-EDGE/pri/act`. Each is a word; the name is the first.
    let base = match base.split_once('/') {
        Some((name, state)) => {
            let parts: Vec<&str> = state.split('/').collect();
            if parts.len() > 3
                || parts
                    .iter()
                    .any(|p| p.is_empty() || !p.chars().all(is_hostname_char))
            {
                return None;
            }
            name
        }
        None => base,
    };
    // Reject anything that cannot be a hostname. Without this, a config line
    // like `banner motd #` reads as a prompt and truncates the capture.
    if base.is_empty() || !base.chars().all(is_hostname_char) {
        return None;
    }

    Some(Prompt {
        text: line.to_string(),
        hostname: base.to_string(),
        enabled,
    })
}

/// The name in front of an Onyx switch's part in its cluster: `sw1
/// [standalone: master] >`, `sw1 [my-vip: standby] (config) #`. The
/// brackets hold the cluster and the part, `master` or `standby`, and a
/// mode in round brackets may follow. Built from NVIDIA's Onyx User
/// Manual. Any other text is given back as it is.
fn without_cluster_role(head: &str) -> &str {
    let named = || {
        let (name, rest) = head.split_once(" [")?;
        let (inside, mode) = rest.split_once(']')?;
        let (cluster, role) = inside.rsplit_once(": ")?;
        let mode = mode.trim();
        (!cluster.trim().is_empty()
            && ["master", "standby"].contains(&role.trim())
            && (mode.is_empty() || (mode.starts_with('(') && mode.ends_with(')'))))
        .then_some(name)
    };
    named().unwrap_or(head)
}

/// The device's own name as its version reply states it, for a prompt that
/// states none: the header line of an FTD's (`----[ name ]----`), or the
/// line a device gives its uptime on (`name up 87 days` on an ASA and an
/// FTD, `name uptime is 3 weeks` on IOS).
pub fn name_in_version(version: &str) -> Option<String> {
    let one_word = |name: &str| {
        let name = name.trim();
        (!name.is_empty() && !name.contains(char::is_whitespace)).then(|| name.to_string())
    };
    let header = version.lines().map(str::trim).find_map(|line| {
        let inside = line.strip_prefix('-')?.strip_suffix('-')?;
        let name = inside
            .trim_start_matches('-')
            .trim_end_matches('-')
            .strip_prefix('[')?
            .strip_suffix(']')?;
        one_word(name)
    });
    header.or_else(|| {
        version.lines().map(str::trim).find_map(|line| {
            let (name, time) = line
                .split_once(" up ")
                .or_else(|| line.split_once(" uptime is "))?;
            time.starts_with(|c: char| c.is_ascii_digit())
                .then(|| one_word(name))?
        })
    })
}

/// Whether a prompt is an FTD's command line: `>` with no hostname. It has
/// no `enable` and needs none — it reads its configuration as it is — and
/// no startup configuration: an FMC-managed FTD's is kept by the FMC.
pub fn is_ftd_prompt(prompt: &Prompt) -> bool {
    prompt.text.trim() == ">"
}

/// Whether a prompt is FortiOS's or FortiSwitchOS's: `host # `,
/// `host $ `, `host (vdom) # ` — a space before the mark. Onyx's prompt has
/// one too, after its part in a cluster in square brackets. FortiOS has no `enable` and no running-config.
pub fn is_fortios_prompt(prompt: &Prompt) -> bool {
    let t = prompt.text.trim_end();
    let head = &t[..t.len() - t.chars().next_back().map_or(0, char::len_utf8)];
    (t.ends_with(" #") || t.ends_with(" $"))
        && !t.contains('@')
        && without_cluster_role(head) == head
}

/// The prompt on a rendered screen, if the device has drawn one.
///
/// The cursor's own line is tried first, because that is where a prompt is by
/// definition: a device draws its prompt and leaves the cursor after it,
/// waiting to be typed at. Anything painted further down afterwards — a status
/// line, the remains of a banner — is not the prompt, and taking the last
/// non-empty row would pick it.
///
/// The last non-empty row is still the fallback, because not every device
/// parks the cursor where it drew.
pub fn find_prompt_on_screen(screen: &crate::screen::Screen) -> Option<Prompt> {
    if let Some(prompt) = prompt_from_line(&screen.cursor_line()) {
        return Some(prompt);
    }
    let lines = screen.lines();
    let last = lines.iter().rev().find(|l| !l.trim().is_empty())?;
    prompt_from_line(last)
}

/// IOS XR's route processor as its prompt draws it: `RP/0/RP0/CPU0`,
/// `RP/0/RSP0/CPU0`, `RP/0/0/CPU0`: `RP`, then words, the last `CPU` and a
/// number.
fn is_route_processor(text: &str) -> bool {
    let parts: Vec<&str> = text.split('/').collect();
    parts.len() >= 3
        && parts[0] == "RP"
        && parts.last().is_some_and(|p| {
            p.strip_prefix("CPU")
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric()))
}

fn is_hostname_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.'
}

/// Whether a version reply is ExtremeXOS's. Its prompt shows the switch's
/// name and then how many commands the session has typed (`name.3 #`), so
/// the name read off it is one thing at login and another a command later.
pub fn counts_commands_in_its_prompt(version: &str) -> bool {
    version.to_ascii_lowercase().contains("extremexos")
}

/// The name in front of the count of commands typed: `name.3` is `name`.
/// Only for a prompt that carries such a count; a name with no number
/// after its last dot is left as it is.
pub fn without_command_count(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((host, count))
            if !host.is_empty()
                && !count.is_empty()
                && count.chars().all(|c| c.is_ascii_digit()) =>
        {
            host
        }
        _ => name,
    }
}

/// Whether the device is waiting for a keypress before showing more output.
///
/// `terminal length 0` is sent first precisely so this does not happen, but it
/// fails on devices where the user has no privilege to set it, and on some
/// platforms it does not apply to every command.
pub fn is_paging(buffer: &str) -> bool {
    let tail = buffer.trim_end();
    let last = tail.lines().last().unwrap_or("").trim();
    last.contains("--More--") || last.contains("---- More ----") || last.ends_with("--more--")
}

/// A line with its terminal control sequences taken out.
///
/// What arrives over a shell is what a terminal would *draw*: `ESC [ 2 K` to
/// clear a line, `ESC [ …` to move the cursor, bare carriage returns to
/// overwrite. None of it is text, and matching against it compares a phrase
/// with the instructions for painting that phrase.
pub fn visible_text(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // A CSI sequence runs to its first letter; anything else escaped
            // is one character long.
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            } else {
                chars.next();
            }
            continue;
        }
        if c == '\r' || (c.is_control() && c != '\t') {
            continue;
        }
        out.push(c);
    }
    out.trim().to_string()
}

/// Whether the device is holding a banner open until somebody presses a key.
///
/// An Aruba 2930M authenticates, prints its copyright and restricted-rights
/// legend, and then waits on `Press any key to continue`. No prompt is drawn
/// until a key arrives, so a client that waits politely for a prompt waits for
/// ever — which is why PuTTY reached the switch and two stricter clients did
/// not: a person presses a key without noticing they have done anything.
///
/// **Deliberately separate from `is_paging`.** Both are answered with a
/// keystroke, but paging means "there is more of this output" and a banner
/// means "I have not started yet". `strip_paging` exists to take paging
/// markers *out* of a capture; a banner is not a marker and must survive
/// intact, so that a saved session shows what the device actually said.
pub fn wants_keypress(buffer: &str) -> bool {
    let tail = buffer.trim_end();
    // A banner is drawn, not printed. Devices pad it with escape
    // sequences, carriage returns and cursor moves, and a matcher that
    // compared the raw line saw `\u{1b}[2KPress any key…` and decided it had
    // never heard of it. Compare what a person would read.
    let last = visible_text(tail.lines().last().unwrap_or("")).to_ascii_lowercase();
    let last = last.trim();
    // Anchored to the end of the output: the same words inside a configuration
    // or a log line are text, not a question being asked right now.
    last.starts_with("press any key")
        || last.ends_with("press any key to continue")
        || last.starts_with("press enter to continue")
        || last.starts_with("-- press any key --")
}

/// The line a FortiGate holds the session on until its notice is accepted.
const ACCEPT_NOTICE: &str = "(Press 'a' to accept)";

/// Where the notice to accept stands in what has arrived, if it is there.
/// It is looked for anywhere, so whoever answers it has to remember that
/// this one was answered: by where it is, not by the line that is last.
pub fn accept_notice_at(buffer: &str) -> Option<usize> {
    buffer.rfind(ACCEPT_NOTICE)
}

/// What to send when a device is waiting mid-session, or `None` to keep
/// reading.
///
/// **One rule, one table, because the alternative was four of them.** A
/// `--More--` was answered in the read loop; an Aruba banner needed a second
/// check beside it; a FIPS-CC FortiGate's `(Press 'a' to accept)` was handled
/// in the crawl's FortiOS branch; FortiOS's own pager in a third place. Every
/// new vendor added another. They are all the same situation — the device is
/// holding the session until it is acknowledged — and they belong together.
///
/// **What may be answered, and what may not.** Everything here is a
/// *continuation*: it only advances output and changes nothing. A prompt that
/// decides something — `Are you sure? [y/n]`, `Erase startup-config?`,
/// `Overwrite?`, a password asked mid-session — is **never** answered here,
/// and nothing in this table is a general pattern that could match one by
/// accident. Each entry is an exact phrase a named platform prints.
///
/// The reply is the whole keystroke including any newline, because some
/// devices want a bare character and others a line.
pub fn continuation_reply(buffer: &str) -> Option<&'static [u8]> {
    let tail = buffer.trim_end();
    let last = visible_text(tail.lines().last().unwrap_or(""));
    let lower = last.to_ascii_lowercase();

    for (needle, reply, anchored_at_end) in CONTINUATIONS {
        let hit = if *anchored_at_end {
            lower.ends_with(needle)
        } else {
            lower.starts_with(needle)
        };
        if hit {
            return Some(reply);
        }
    }
    // The FIPS-CC FortiGate prints its banner and then the accept line, and
    // the accept line is not always last. Checked against the whole tail for
    // that reason, and by an exact phrase so nothing else can match it.
    if tail.contains(ACCEPT_NOTICE) {
        // `a` and a **line feed**, not a carriage return. The crawl has been
        // accepting this banner with `run("a")` — which sends `{command}\n` —
        // on real FortiGates, so this is the byte sequence known to work.
        // The Aruba banner needs `\r` and this one does not: that they differ
        // is precisely why each entry carries its own reply rather than the
        // table assuming one keystroke fits every device.
        return Some(b"a\n");
    }
    None
}

/// Everything known to hold a session open, and the keystroke that moves it on.
///
/// `(phrase, reply, anchored_at_end)` — matched against the **last visible
/// line** with its terminal control sequences removed, lower-cased. `true`
/// anchors at the end of that line, `false` at the start, because a pager
/// sometimes trails a percentage and a banner sometimes trails punctuation.
///
/// **Provenance, because it matters which of these have been seen.**
/// The Aruba banner was captured from a 2930M-48G-PoE+ on WC.16.10.0009.
/// The FortiGate FIPS line came from a device earlier. **The rest
/// are from vendor documentation and have not met hardware** — the same
/// standing as the stacking parsers, and said here rather than assumed.
///
/// A wrong entry here is cheap in one direction and not the other: one that
/// never matches leaves the behaviour exactly as it was, while one that
/// matches something it should not sends a keystroke into somebody's session.
/// That is why every phrase is a literal a named platform prints and none is a
/// pattern.
const CONTINUATIONS: &[(&str, &[u8], bool)] = &[
    // --- Pagers. Answered with a space: "show me the next page". ---
    // Cisco IOS, NX-OS, Arista, and most of what copies them.
    ("--more--", b" ", true),
    // Cisco ASA.
    ("<--- more --->", b" ", true),
    // HPE Comware and Huawei VRP.
    ("---- more ----", b" ", true),
    // Junos.
    ("---(more)---", b" ", true),
    // Junos with a position, e.g. `---(more 47%)---`.
    ("---(more ", b" ", false),
    // Aruba AOS-CX and Brocade/Ruckus, which name the keys in the prompt.
    ("-- more --", b" ", false),
    ("press <space> to continue", b" ", false),
    // --- Banners. Answered with a carriage return: that is what Enter sends. ---
    // Aruba 2930M — captured from hardware.
    ("press any key to continue", b"\r", false),
    ("press any key to continue", b"\r", true),
    ("press enter to continue", b"\r", false),
    ("press return to continue", b"\r", false),
    // A Cisco console that has been reloaded.
    ("press return to get started", b"\r", false),
    ("-- press any key --", b"\r", false),
    // --- A pager phrased as a question, which is not one. ---
    // FortiOS prints this between pages. Matched as the whole phrase and
    // never as a general `(y/n)`, which would answer "yes" to erasing a
    // configuration.
    // A line feed, because that is what the crawl has been answering this
    // with on real FortiGates (`run("y")` sends `{command}\n`).
    ("do you want to continue? (y/n)", b"y\n", true),
];

/// A byte stream written so a person can read it and paste it somewhere.
///
/// The point of a login transcript is that somebody sends it on, usually by
/// pasting it into a message. Raw bytes do not survive that: an `ESC` is
/// invisible, a bell rings, and a cursor-positioning sequence rearranges
/// whatever window it lands in — which is the one thing a diagnostic must
/// never do.
///
/// So every control byte is written the way it would be typed into source,
/// and nothing else is touched. Newlines stay newlines, because a file nobody
/// can skim is a file nobody reads. It is reversible: what comes back is
/// exactly what the device sent.
pub fn escape_for_reading(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        match b {
            b'\n' => out.push('\n'),
            0x1b => out.push_str("\\x1b"),
            b'\\' => out.push_str("\\\\"),
            0x20..=0x7e => out.push(b as char),
            // Everything else, including the high bytes of a UTF-8 character:
            // a transcript is a record of bytes, not of text.
            _ => out.push_str(&format!("\\x{b:02x}")),
        }
    }
    out
}

/// A command's answer as text, with the sequences that drew it taken out.
///
/// A platform that paints its screen wraps everything — the echo, each line,
/// the prompt after it — in cursor moves and line erases. `extract_output`
/// looks for the echo as a line and cannot find it in that state, so it drops
/// nothing and returns the whole painted buffer as the answer. On the
/// a real switch that answer became a device's Model field, escape
/// sequences and all.
///
/// [`crate::sessionlog::SessionLog`] already turns a terminal stream into text
/// and has, chunk-safe and tested; it was only ever pointed at
/// the terminal's log file. A captured command is text, so it is pointed here
/// too. The interactive shell keeps every byte, because that one *is* a
/// terminal.
pub fn readable(raw: &str) -> String {
    let mut shaper = crate::sessionlog::SessionLog::new();
    let mut text = shaper.feed(raw.as_bytes());
    // And the line it stops on, which is the prompt and has no ending.
    text.extend(shaper.finish());
    String::from_utf8_lossy(&text).into_owned()
}

/// Text from bytes that arrive in pieces.
///
/// A character outside ASCII is two to four bytes, and a packet can end
/// between them. Turned into text one packet at a time, such a character
/// became two broken ones, in a different place whenever the device cut its
/// packets differently, so that two captures of an unchanged configuration
/// did not match. The bytes of a character not yet whole are held for the
/// piece that completes it.
#[derive(Debug, Default)]
pub struct WholeChars {
    held: Vec<u8>,
}

impl WholeChars {
    /// The text of `data`, after whatever was held from the piece before.
    pub fn text(&mut self, data: &[u8]) -> String {
        let mut bytes = std::mem::take(&mut self.held);
        bytes.extend_from_slice(data);
        let cut = bytes.len() - unfinished_tail(&bytes);
        self.held = bytes.split_off(cut);
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// The bytes held for the next piece, given up: for a reader that goes
    /// on in bytes where this one read text.
    pub fn take_held(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.held)
    }
}

/// How many bytes at the end begin a character and do not finish it.
fn unfinished_tail(bytes: &[u8]) -> usize {
    let n = bytes.len();
    for back in 1..=n.min(3) {
        let b = bytes[n - back];
        // A continuation byte: the character began further back.
        if b & 0b1100_0000 == 0b1000_0000 {
            continue;
        }
        let needs = match b {
            0xF0..=0xF7 => 4,
            0xE0..=0xEF => 3,
            0xC0..=0xDF => 2,
            _ => 1,
        };
        return if needs > back { back } else { 0 };
    }
    0
}

/// Removes the paging markers a device left in captured output.
///
/// When paging happens anyway, the device writes `--More--`, then erases it
/// with backspaces and spaces when the next page is sent. What lands in a
/// capture is the marker plus a run of control characters, in the middle of
/// the text.
pub fn strip_paging(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let cleaned = line
            .replace("--More--", "")
            .replace("---- More ----", "")
            .replace(['\u{8}', '\r'], "");
        // A line that was nothing but a paging marker becomes empty and should
        // not leave a blank line behind in a configuration file.
        if cleaned.trim().is_empty() && line.contains("More") {
            continue;
        }
        out.push_str(&cleaned);
        out.push('\n');
    }
    out
}

/// Extracts a command's actual output from everything the terminal sent back.
///
/// Removes the echoed command line at the top and the prompt at the bottom,
/// which is everything between "what you typed" and "the device is ready
/// again". Both are present in every response and neither belongs in a saved
/// configuration.
pub fn extract_output(raw: &str, command: &str) -> String {
    let cleaned = strip_paging(raw);
    let mut lines: Vec<&str> = cleaned.lines().collect();

    // Drop everything up to and including the echo of the command. Searching
    // rather than assuming the first line handles the case where a banner or
    // the tail of the previous command is still in the buffer.
    // The echo is rarely a bare line: a device draws its prompt and echoes on
    // the same one, so the buffer holds `SW1#show version`. Matching only the
    // bare form leaves the prompt and the command at the top of every capture.
    let wanted = command.trim();
    let echo = lines.iter().position(|l| {
        let t = l.trim_end();
        if t.trim() == wanted {
            return true;
        }
        match t.strip_suffix(wanted) {
            // Only accept it as an echo if what precedes the command is a
            // prompt, so a configuration line that happens to end with the
            // same text does not truncate the capture.
            Some(head) => {
                let h = head.trim_end();
                h.is_empty() || h.ends_with('#') || h.ends_with('>')
            }
            None => false,
        }
    });
    if let Some(i) = echo {
        lines.drain(..=i);
    }

    // Drop the trailing prompt, and any blank lines above it.
    while let Some(last) = lines.last() {
        if last.trim().is_empty() || find_prompt(last).is_some() {
            lines.pop();
        } else {
            break;
        }
    }
    // And any blank lines the echo left at the top.
    while lines.first().map(|l| l.trim().is_empty()).unwrap_or(false) {
        lines.remove(0);
    }

    lines.join("\n")
}

/// Whether the device rejected the command.
///
/// Worth detecting because the failure is silent otherwise: `show running-config`
/// without enable returns an error line and nothing else, and saving that to a
/// file produces a "backup" containing an error message.
pub fn command_was_rejected(output: &str) -> Option<String> {
    for line in output.lines().take(5) {
        let t = line.trim();
        // The refusals of the other platforms, as their
        // documentation and posted sessions spell them — Junos and PAN-OS
        // "unknown command" / "Invalid syntax", Huawei "Error: Unrecognized
        // command", Gaia "CLINFR0329 Invalid command", RouterOS "bad command
        // name", AireOS "Incorrect usage".
        let lower = t.to_ascii_lowercase();
        if t.starts_with('%')
            || t.starts_with("^%")
            || t.contains("Invalid input detected")
            || t.contains("Incomplete command")
            || t.contains("Permission denied")
            || lower.contains("authorization failed")
            // FortiOS and FortiSwitchOS, met in a lab.
            || lower.starts_with("command parse error")
            || lower.contains("unknown command")
            || lower.contains("unrecognized command")
            || lower.contains("invalid syntax")
            || lower.starts_with("clinfr")
            || lower.contains("bad command name")
            || lower.contains("incorrect usage")
            || lower.starts_with("syntax error")
            // FortiOS again, as a FortiGate words it: a word that could
            // be several commands, a command it ran and failed, and a
            // `diagnose` the account may not run.
            || lower.starts_with("ambiguous command")
            || lower.starts_with("command fail. return code")
            || lower.starts_with("unknown action")
            // A Linux shell — Cumulus, SONiC — asked a
            // command it does not have.
            || lower.contains("command not found")
            || lower.contains("no such file or directory")
            // And BusyBox's shell, which leaves the word "command" out.
            || shell_has_no_such_program(t)
        {
            return Some(t.to_string());
        }
    }
    None
}

/// `-sh: show: not found`: a BusyBox or Debian shell (`sh`, `ash`,
/// `dash`, with the dash a login shell puts in front of its name) saying
/// it has no program of that name. The shell's name leads the line and
/// `not found` ends it, with the word asked for, and on some a line
/// number, between them.
fn shell_has_no_such_program(line: &str) -> bool {
    let Some((shell, rest)) = line.split_once(": ") else {
        return false;
    };
    let shell = shell.strip_prefix('-').unwrap_or(shell);
    matches!(shell, "sh" | "ash" | "dash" | "busybox")
        && rest.ends_with(": not found")
        && rest.len() > ": not found".len()
}

/// The shell that answered, where a reply is a Unix shell saying it has no
/// such program: these are computers with a network operating system's
/// tools on them, and none of them answers a network operating system's
/// own words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    /// bash, as Cumulus Linux and SONiC run it: `command not found`.
    Bash,
    /// BusyBox's `ash`, as a UniFi switch runs it: `not found`.
    BusyBox,
}

/// Which shell refused a command for want of a program of that name, if
/// the reply is that.
pub fn shell_without_the_program(output: &str) -> Option<Shell> {
    output.lines().take(5).map(str::trim).find_map(|t| {
        if shell_has_no_such_program(t) {
            Some(Shell::BusyBox)
        } else if t.to_ascii_lowercase().contains(": command not found") {
            Some(Shell::Bash)
        } else {
            None
        }
    })
}

/// Whether a captured configuration actually looks like one.
///
/// The last line of defence before something is written to a backup file. A
/// capture that is empty, or is an error message, or stopped a few lines in
/// should not be filed alongside real backups where it will be trusted later.
pub fn looks_like_config(text: &str) -> Result<(), String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("the device returned nothing".into());
    }
    if let Some(err) = command_was_rejected(trimmed) {
        return Err(format!("the device rejected the command: {err}"));
    }
    if trimmed.lines().count() < 5 {
        return Err(format!(
            "the device returned only {} line(s), which is not a configuration",
            trimmed.lines().count()
        ));
    }
    Ok(())
}

/// The line a configuration of this kind always closes with, where a
/// capture does not reach it.
///
/// Only for the platforms whose configuration says what it is at the top
/// and has one fixed last line: Cisco IOS and IOS-XE (`Building
/// configuration...`, closing `end`) and the ASA command line, on an ASA or
/// an FTD (`: Saved`, closing `: end`). NX-OS, FortiOS, Junos and the rest
/// have no such line, and `None` there means only that nothing can be said.
/// A warning to show beside the file, never a reason to refuse it: what
/// arrived is still worth keeping.
pub fn missing_last_line(config: &str) -> Option<&'static str> {
    let mut lines = config.lines().map(str::trim).filter(|l| !l.is_empty());
    let head: Vec<&str> = lines.by_ref().take(8).collect();
    let closes_with = if head
        .iter()
        .any(|l| *l == ": Saved" || l.starts_with("ASA Version") || l.starts_with("NGFW Version"))
    {
        ": end"
    } else if head
        .iter()
        .any(|l| *l == "Building configuration..." || l.starts_with("Current configuration :"))
    {
        "end"
    } else {
        return None;
    };
    let last = lines.next_back().or(head.last().copied()).unwrap_or("");
    (last != closes_with).then_some(closes_with)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_in_two_pieces_is_one_character() {
        let whole = "Büro – 3.OG 東京";
        let bytes = whole.as_bytes();
        // Cut at every place, the text put back together is the text.
        for cut in 0..=bytes.len() {
            let mut chars = WholeChars::default();
            let got = chars.text(&bytes[..cut]) + &chars.text(&bytes[cut..]);
            assert_eq!(got, whole, "cut at {cut}");
        }
        // Bytes that are no character at all are still shown as such, at once.
        let mut chars = WholeChars::default();
        assert_eq!(chars.text(&[b'a', 0xFF, b'b']), "a\u{fffd}b");
        // A piece that ends on a whole character holds nothing back.
        assert_eq!(chars.text("ü".as_bytes()), "ü");
    }

    #[test]
    fn a_configuration_that_stops_short_of_its_closing_line_is_noticed() {
        let ios = "Building configuration...\n\nCurrent configuration : 2048 bytes\n!\nversion 15.2\n!\nhostname SW1\n!\ninterface Vlan10\n ip address 192.0.2.1 255.255.255.0\n!\n";
        assert_eq!(missing_last_line(ios), Some("end"));
        assert_eq!(missing_last_line(&format!("{ios}end\n")), None);
        assert_eq!(
            missing_last_line(&format!("{ios}end\n\n  \n")),
            None,
            "blank lines after it are nothing"
        );
        let asa = ": Saved\n\n:\nASA Version 9.16(4)\n!\nhostname FW1\n!\ninterface Management1/1\n!\nCryptochecksum:00000000000000000000000000000000\n";
        assert_eq!(missing_last_line(asa), Some(": end"));
        assert_eq!(missing_last_line(&format!("{asa}: end\n")), None);
        assert_eq!(
            missing_last_line(": Saved\n:\nNGFW Version 7.4.1\n!\nhostname FTD1\n: end"),
            None
        );
        // A platform with no fixed last line: nothing is said either way.
        assert_eq!(missing_last_line("!Command: show running-config\n\nversion 10.3(1)\nhostname LEAF\nevpn\n  vni 10 l2\n"), None);
        assert_eq!(missing_last_line("#config-version=FGT60F-7.6.7\nconfig system global\n    set hostname \"FW\"\nend\n"), None);
        assert_eq!(missing_last_line(""), None);
        // A short one that is whole.
        assert_eq!(missing_last_line("Building configuration...\nend"), None);
    }

    /// The prompts of the platforms that put a user in front.
    #[test]
    fn a_user_at_host_prompt_names_the_host() {
        assert_eq!(
            prompt_from_line("admin@core-ex1>").unwrap().hostname,
            "core-ex1"
        );
        assert_eq!(
            prompt_from_line("admin@core-ex1# ").unwrap().hostname,
            "core-ex1"
        );
        assert_eq!(
            prompt_from_line("admin@PA-220(active)>").unwrap().hostname,
            "PA-220"
        );
        assert_eq!(
            prompt_from_line("[admin@MikroTik] > ").unwrap().hostname,
            "MikroTik"
        );
        assert_eq!(
            prompt_from_line("ubnt@edge-1:~$").unwrap().hostname,
            "edge-1"
        );
        assert!(
            prompt_from_line("mail@example.com sent").is_none(),
            "trailing text is still not a prompt"
        );
        // A shell that leaves the user out of its prompt.
        assert_eq!(prompt_from_line("leaf01:~$ ").unwrap().hostname, "leaf01");
        assert_eq!(
            prompt_from_line("leaf01:/var/log$").unwrap().hostname,
            "leaf01"
        );
        assert!(
            prompt_from_line("Total: 45$").is_none(),
            "a line with a space in it is output"
        );
    }

    /// Three shapes a prompt has that were never read as one, so that the
    /// login waited for a prompt it was looking at and timed out: an ASA
    /// that shows its failover state or its context after the name, Comware
    /// and Huawei, which draw the name between angle brackets, and a
    /// wireless controller, which draws it in round ones.
    #[test]
    fn a_prompt_with_a_state_after_the_name_or_the_name_in_brackets_is_a_prompt() {
        for (line, host, enabled) in [
            ("FW-EDGE/pri/act#", "FW-EDGE", true),
            ("FW-EDGE/sec/stby> ", "FW-EDGE", false),
            ("fw01/admin#", "fw01", true),
            ("fw01/ctx-a/pri/act(config)#", "fw01", true),
            ("<HPE-5130>", "HPE-5130", true),
            ("<Core.Stack_1>", "Core.Stack_1", true),
            ("(WLC-7005) #", "WLC-7005", true),
            ("(WLC-7005) >", "WLC-7005", false),
            ("(WLC-7005) (config) #", "WLC-7005", true),
            ("(Cisco Controller) >", "Cisco Controller", false),
        ] {
            let p = prompt_from_line(line).unwrap_or_else(|| panic!("{line:?} is a prompt"));
            assert_eq!(
                (p.hostname.as_str(), p.enabled),
                (host, enabled),
                "{line:?}"
            );
        }
        // What is still not a prompt: markup, a banner's frame, a path, a
        // sentence, and the shapes with nothing where the name should be.
        for line in [
            "</html>",
            "<!-- shown when a page is blocked",
            "<<< WARNING >>>",
            "<>",
            "< >",
            "<a b>",
            "<html lang=en>",
            "() #",
            "( ) >",
            "(one two three four) #",
            "(config",
            "/#",
            "FW//act#",
            "/pri/act#",
            "FW/pri/#",
            "a/b c#",
            "http://example.net/a#",
            "flash:/dir/file>",
            "interface GigabitEthernet1/0/1#",
        ] {
            assert!(
                prompt_from_line(line).is_none(),
                "{line:?} was taken for a prompt"
            );
        }
        // A session at such a prompt knows it again, mode or no mode.
        let own = prompt_from_line("FW-EDGE/pri/act#").unwrap();
        assert!(prompt_is_own(
            &prompt_from_line("FW-EDGE/pri/act(config)#").unwrap(),
            &[&own],
            "end\r\nFW-EDGE/pri/act(config)#"
        ));
        let own = prompt_from_line("<HPE-5130>").unwrap();
        assert!(prompt_is_own(&own, &[&own], "return\r\n<HPE-5130>"));
        assert!(
            !prompt_is_own(
                &prompt_from_line("<html>").unwrap(),
                &[&own],
                "set buffer \"\r\n<html>"
            ),
            "markup that has the shape is another name"
        );
    }

    /// IOS XR draws the route processor in front of the name,
    /// `RP/0/RP0/CPU0:XR-1#`, which was read as an ASA's state after a name
    /// and refused: a login to XR waited at its prompt and gave up.
    #[test]
    fn an_ios_xr_prompt_names_the_host_after_its_route_processor() {
        for (line, host) in [
            ("RP/0/RP0/CPU0:XR-1#", "XR-1"),
            ("RP/0/RSP0/CPU0:XR-1#", "XR-1"),
            ("RP/0/RP0/CPU0:XR-1(config)#", "XR-1"),
            ("RP/0/RP0/CPU0:XR-1(config-if)#", "XR-1"),
            ("RP/0/0/CPU0:ios#", "ios"),
        ] {
            let p = prompt_from_line(line).unwrap_or_else(|| panic!("{line:?} is a prompt"));
            assert_eq!((p.hostname.as_str(), p.enabled), (host, true), "{line:?}");
        }
        for line in [
            "RP/0/RP0/CPU0:#",
            "RP/0/RP0/CPU0:a b#",
            "flash:/dir/file>",
            "harddisk:/x:y#",
        ] {
            assert!(
                prompt_from_line(line).is_none(),
                "{line:?} was taken for a prompt"
            );
        }
        let own = prompt_from_line("RP/0/RP0/CPU0:XR-1#").unwrap();
        assert!(prompt_is_own(
            &prompt_from_line("RP/0/RP0/CPU0:XR-1(config)#").unwrap(),
            &[&own],
            "configure exclusive\r\nRP/0/RP0/CPU0:XR-1(config)#"
        ));
    }

    /// The session's own prompt, left at the end, is believed at once;
    /// anything else of the shape waits for the device to go quiet.
    #[test]
    fn only_the_sessions_own_prompt_left_at_the_end_is_plainly_a_prompt() {
        let own = prompt_from_line("EDGE-FW-01#").unwrap();
        let known = [&own];
        let sure = |raw: &str| find_prompt(raw).is_some_and(|p| prompt_is_own(&p, &known, raw));
        assert!(sure("end\r\nEDGE-FW-01#"));
        assert!(
            sure("end\r\nEDGE-FW-01# "),
            "a space after it is how it is drawn"
        );
        assert!(
            sure("end\r\n\u{1b}[2KEDGE-FW-01#\u{1b}[K"),
            "painted, it is still the last thing sent"
        );
        assert!(
            sure("end\r\nEDGE-FW-01(config)#"),
            "a mode in brackets is the same host"
        );
        // A line of output that reads like a prompt, with more to come.
        assert!(
            find_prompt("<!-- a comment\r\n-->\r\n").is_some(),
            "(the shape alone is taken for a prompt)"
        );
        assert!(!sure("<!-- a comment\r\n-->\r\n"));
        assert!(
            !sure("<!-- a comment\r\n-->"),
            "nor where the packet ends before its newline"
        );
        assert!(!sure("description\r\nBuilding-2#\r\n"));
        assert!(
            !sure("description\r\nBuilding-2#"),
            "another name is not this host's prompt"
        );
        // The session's own name inside the output, a line of its own.
        assert!(
            !sure("banner\r\nEDGE-FW-01#\r\nmore"),
            "something followed it"
        );
        assert!(!sure("banner\r\nEDGE-FW-01#\r\n"), "a newline followed it");
        // A name cut short in a mode's prompt.
        let long = prompt_from_line("DISTRIBUTION-SWITCH-BUILDING-A#").unwrap();
        let cut = prompt_from_line("DISTRIBUTION-SWITCH-(config)#").unwrap();
        assert!(prompt_is_own(
            &cut,
            &[&long],
            "x\r\nDISTRIBUTION-SWITCH-(config)#"
        ));
        // An FTD's bare mark names nothing, and is its own only as that mark.
        let ftd = prompt_from_line(">").unwrap();
        assert!(prompt_is_own(&ftd, &[&ftd], ": end\r\n> "));
        assert!(!prompt_is_own(&ftd, &[&own], ": end\r\n> "));
        assert!(!prompt_is_own(&own, &[&ftd], "end\r\nEDGE-FW-01#"));
        // Nothing known yet: nothing is plainly anyone's.
        assert!(!prompt_is_own(&own, &[], "end\r\nEDGE-FW-01#"));
        assert!(!prompt_is_own(
            &own,
            &[&Prompt::default()],
            "end\r\nEDGE-FW-01#"
        ));
    }

    #[test]
    fn an_enable_prompt_is_recognised() {
        let p = find_prompt("something\nCORE-SW-01#").unwrap();
        assert_eq!(p.hostname, "CORE-SW-01");
        assert_eq!(p.text, "CORE-SW-01#");
        assert!(p.enabled);
    }

    #[test]
    fn a_user_mode_prompt_is_recognised_and_flagged() {
        // Worth knowing: show running-config will fail from here.
        let p = find_prompt("EDGE-RTR>").unwrap();
        assert_eq!(p.hostname, "EDGE-RTR");
        assert!(!p.enabled, "> is user mode, not enable");
    }

    /// A line of output one column longer than the screen, ending in `>`,
    /// wraps to a row that is that mark alone.
    #[test]
    fn a_long_line_that_wraps_to_a_bare_mark_is_not_a_prompt() {
        let line = format!("{}>", "x".repeat(80));
        let raw = format!("show something\r\n{line}");
        let mut screen = crate::screen::Screen::new(24, 80);
        screen.feed(raw.as_bytes());
        assert_eq!(
            screen.cursor_line().trim(),
            ">",
            "the fixture wraps as intended"
        );
        assert!(prompt_drawn(&screen, &raw).is_none());
        // The real thing, sent as a line of its own, still is one.
        let raw = "show something\r\nsome output\r\n> ";
        let mut screen = crate::screen::Screen::new(24, 80);
        screen.feed(raw.as_bytes());
        assert!(prompt_drawn(&screen, raw).is_some_and(|p| is_ftd_prompt(&p)));
        // And a prompt with a hostname needs nothing from the raw text.
        let mut screen = crate::screen::Screen::new(24, 80);
        screen.feed(b"output\r\nCORE-SW-01#");
        assert_eq!(
            prompt_drawn(&screen, "").map(|p| p.hostname),
            Some("CORE-SW-01".to_string())
        );
    }

    #[test]
    fn a_mark_moved_along_its_line_by_an_escape_sequence_is_not_a_prompt() {
        assert!(
            find_prompt("route\r\n\u{1b}[20C>").is_none(),
            "moved right by the cursor"
        );
        assert!(
            find_prompt("route\r\n\u{1b}[K   >").is_none(),
            "erased, then indented"
        );
        assert!(
            find_prompt("banner\r\n\u{1b}[0m\u{1b}[K> ").is_some(),
            "colour and erase in front of it move nothing"
        );
    }

    /// An FTD names itself in its version reply and nowhere in its prompt.
    #[test]
    fn a_device_whose_prompt_has_no_name_is_named_by_its_version() {
        let name = |v: &str| name_in_version(v).unwrap_or_default();
        assert_eq!(
            name("-------------------[ FTD-1 ]--------------------\r\nModel : Cisco Firepower 1120 Threat Defense (77) Version 7.4.1 (Build 172)\r\n----------------------------------------------------\r\n"),
            "FTD-1"
        );
        assert_eq!(
            name("Compiled on Mon\n\nfw-edge up 87 days 4 hours\n"),
            "fw-edge"
        );
        assert_eq!(
            name("Interface Ethernet1/1 is up 3 days\nIt has been up 4 days"),
            ""
        );
        assert_eq!(
            name("----------------------------------------------------\n"),
            ""
        );
    }

    /// An FTD's command line: `> ` after its banner, with no hostname.
    #[test]
    fn an_ftd_prompt_is_the_mark_alone() {
        let p = find_prompt("Cisco Firepower 1120 Threat Defense v7.4.1 (build 172)\r\n\r\n> ")
            .unwrap();
        assert_eq!(p.hostname, "");
        assert!(!p.enabled);
        assert!(is_ftd_prompt(&p));
        assert!(
            !is_ftd_prompt(&find_prompt("EDGE-RTR>").unwrap()),
            "a router in user mode is not an FTD"
        );
        assert!(
            find_prompt("route to > ").is_none(),
            "text ending in > is still not a prompt"
        );
        assert!(find_prompt("#").is_none(), "only > stands alone");
        assert!(
            find_prompt("10.0.0.0/8  *[Static/5] 1w0d 00:00:01\n                    >").is_none(),
            "a Junos route's mark, cut off mid-line, is not a prompt"
        );
    }

    #[test]
    fn a_config_mode_prompt_reduces_to_the_hostname() {
        let p = find_prompt("SW1(config-if)#").unwrap();
        assert_eq!(p.hostname, "SW1");
        assert!(p.enabled);
    }

    #[test]
    fn output_still_arriving_is_not_a_prompt() {
        // This is what the read loop uses to decide to keep waiting.
        assert!(find_prompt("Building configuration...").is_none());
        assert!(find_prompt("interface GigabitEthernet0/1").is_none());
        assert!(find_prompt("").is_none());
    }

    #[test]
    fn a_fortios_non_admin_prompt_is_recognised() {
        // Captured from a FortiGate at 192.168.77.1 using an account with a
        // read-only profile — which is exactly the account anyone sensible
        // gives a discovery tool. Without this the crawler logs in, waits for
        // a prompt that never comes in a shape it knows, and reports the
        // device as having no CLI.
        let p = find_prompt("Lab_BranchOffice01 $ ").expect("a FortiGate prompt");
        assert_eq!(p.hostname, "Lab_BranchOffice01");
        // Not super_admin, so a backup must not claim it can escalate.
        assert!(!p.enabled);
    }

    /// Onyx draws the switch's part in its cluster between the name and the
    /// mark. The name is what stands in front, and the space before the
    /// mark does not make it FortiOS.
    #[test]
    fn an_onyx_prompt_names_the_switch_in_front_of_its_role() {
        for (drawn, name, enabled) in [
            ("ONYX-1 [standalone: master] > ", "ONYX-1", false),
            ("ONYX-1 [standalone: master] # ", "ONYX-1", true),
            ("sw-2 [my-vip: standby] (config) # ", "sw-2", true),
            (
                "a-long-switch-name-in-row-12-rack-07 [a-long-cluster-name-of-row-12: master] # ",
                "a-long-switch-name-in-row-12-rack-07",
                true,
            ),
        ] {
            let p = find_prompt(drawn).unwrap_or_else(|| panic!("{drawn} is a prompt"));
            assert_eq!((p.hostname.as_str(), p.enabled), (name, enabled), "{drawn}");
            assert!(!is_fortios_prompt(&p), "{drawn}");
        }
        // Brackets that hold no such role are output.
        for output in [
            "vlan 10 [name: STAFF] #",
            "sw1 [standalone: master] and more #",
            "sw1 [master] #",
        ] {
            assert!(find_prompt(output).is_none(), "{output}");
        }
    }

    #[test]
    fn a_fortios_prompt_is_told_from_the_others() {
        for fortios in ["Lab_BranchOffice01 $ ", "FSW-224E # ", "FGT-60F (root) # "] {
            assert!(
                is_fortios_prompt(&find_prompt(fortios).unwrap()),
                "{fortios}"
            );
        }
        for other in [
            "CORE-SW-01#",
            "EDGE-RTR>",
            "ubnt@edge-1:~$",
            "admin@core-ex1# ",
            "HP-2530# ",
        ] {
            assert!(!is_fortios_prompt(&find_prompt(other).unwrap()), "{other}");
        }
        assert!(command_was_rejected(
            "command parse error before 'running-config'\nCommand fail. Return code -61"
        )
        .is_some());
    }

    #[test]
    fn a_fortios_vdom_prompt_reduces_to_the_hostname() {
        // Inside a VDOM the prompt gains a bracket and a space before it. The
        // space is the difference from `SW1(config-if)#`.
        let p = find_prompt("FGT-60F (root) # ").expect("a VDOM prompt");
        assert_eq!(p.hostname, "FGT-60F");
        assert!(p.enabled);
    }

    #[test]
    fn a_dollar_inside_a_configuration_is_not_mistaken_for_a_prompt() {
        // A hashed secret ends in characters that are not hostname characters,
        // and a shell-looking line has whitespace in front of the marker.
        assert!(find_prompt("set passwd ENC $1$xyz$").is_none());
        assert!(find_prompt("echo hello $").is_none());
    }

    #[test]
    fn a_hash_inside_a_configuration_is_not_mistaken_for_a_prompt() {
        // The failure this prevents: a capture truncated at a banner line,
        // producing a config file that is missing everything after it.
        assert!(find_prompt("banner motd #").is_none());
        assert!(find_prompt("! some comment #").is_none());
        assert!(find_prompt("username admin secret 5 $1$xyz#").is_none());
    }

    #[test]
    fn paging_is_detected_in_its_common_forms() {
        assert!(is_paging("line one\n --More-- "));
        assert!(is_paging("line one\n---- More ----"));
        assert!(!is_paging("line one\nSW1#"));
        assert!(!is_paging(""));
    }

    /// From an Aruba 2930M on WC.16.10.0009: the switch authenticates,
    /// prints its banner, and will not draw a prompt until a key arrives.
    #[test]
    fn a_banner_waiting_on_a_keypress_is_recognised() {
        let banner = "\
Aruba JL322A 2930M-48G-PoE+ Switch
Software revision WC.16.10.0009

                        RESTRICTED RIGHTS LEGEND
 Confidential computer software.

Press any key to continue";
        assert!(wants_keypress(banner));
        assert!(wants_keypress("Press enter to continue"));
    }

    /// The banner arrives as instructions for drawing a banner. An
    /// Aruba pads it with line-clears and carriage returns, and the first
    /// matcher compared the raw bytes and saw nothing it knew.
    #[test]
    fn a_banner_dressed_in_escape_sequences_is_still_a_banner() {
        assert!(wants_keypress("legend\n\u{1b}[2KPress any key to continue"));
        assert!(wants_keypress(
            "legend\n\rPress any key to continue\u{1b}[K"
        ));
        assert!(wants_keypress(
            "legend\n\u{1b}[0;1mPress any key to continue\u{1b}[0m"
        ));
        assert_eq!(
            visible_text("\u{1b}[2KPress any key to continue"),
            "Press any key to continue"
        );
        assert_eq!(visible_text("\rSW1#"), "SW1#");
    }

    /// Stripping the dressing must not turn a settled prompt into a question.
    #[test]
    fn stripping_control_characters_does_not_invent_a_question() {
        assert!(!wants_keypress("\u{1b}[2KSW1#"));
        assert!(!wants_keypress("\u{1b}[2K"));
    }

    /// The words are only a question when the device is asking them *now*. In
    /// the middle of a capture they are text, and answering them would send a
    /// stray keystroke into somebody's configuration.
    #[test]
    fn the_same_words_earlier_in_the_output_are_not_a_question() {
        assert!(!wants_keypress("Press any key to continue\nSW1#"));
        assert!(!wants_keypress(
            "banner motd \"Press any key to continue\"\nSW1#"
        ));
        assert!(!wants_keypress(""));
        assert!(!wants_keypress("SW1#"));
    }

    /// Paging and a banner are answered with the same keystroke and are not
    /// the same condition: one says there is more output, the other that there
    /// has been none yet.
    #[test]
    fn paging_and_a_banner_are_told_apart() {
        assert!(is_paging("line one\n --More-- "));
        assert!(!wants_keypress("line one\n --More-- "));
        assert!(wants_keypress("legend\nPress any key to continue"));
        assert!(!is_paging("legend\nPress any key to continue"));
    }

    /// One table, and it answers only continuations.
    #[test]
    fn every_way_a_device_holds_the_session_is_answered_the_same_way() {
        assert_eq!(continuation_reply("output\n --More-- "), Some(&b" "[..]));
        // A carriage return: that is the byte Enter sends. A line feed is not
        // what the key does, and a device reading raw keystrokes ignores it.
        assert_eq!(
            continuation_reply("legend\nPress any key to continue"),
            Some(&b"\r"[..])
        );
        assert_eq!(
            continuation_reply("legend\nPress enter to continue"),
            Some(&b"\r"[..])
        );
        // A FIPS-CC FortiGate waits for a literal `a`, not any key.
        assert_eq!(
            continuation_reply("Welcome\n(Press 'a' to accept)"),
            Some(&b"a\n"[..])
        );
        assert_eq!(
            continuation_reply("page one\nDo you want to continue? (y/n)"),
            Some(&b"y\n"[..])
        );
    }

    /// The boundary that makes the rule safe: a question with consequences is
    /// never answered, however much it looks like the ones above. Answering
    /// these would erase a configuration or overwrite a file.
    #[test]
    fn a_question_with_consequences_is_never_answered() {
        for dangerous in [
            "Erase startup-config? [confirm]",
            "Are you sure you want to continue? [y/n]",
            "Overwrite file [startup-config]? (y/n)",
            "Reload the system? [yes/no]",
            "Destination filename [running-config]?",
            "Password:",
            "Do you want to erase the configuration? (y/n)",
        ] {
            assert_eq!(
                continuation_reply(dangerous),
                None,
                "{dangerous} must not be answered"
            );
        }
    }

    /// The vendors the table now covers. Every pager is answered with
    /// a space and every banner with a carriage return, except where a
    /// platform has been proven to want something else.
    #[test]
    fn each_vendors_pager_is_recognised() {
        let space = Some(&b" "[..]);
        // Cisco IOS / NX-OS / Arista and everything that copies them.
        assert_eq!(continuation_reply("output\n --More-- "), space);
        // Cisco ASA.
        assert_eq!(continuation_reply("output\n<--- More --->"), space);
        // HPE Comware and Huawei VRP.
        assert_eq!(continuation_reply("output\n  ---- More ----"), space);
        // Junos, plain and with a position.
        assert_eq!(continuation_reply("output\n---(more)---"), space);
        assert_eq!(continuation_reply("output\n---(more 47%)---"), space);
        // Aruba AOS-CX and Brocade, which name the keys in the prompt.
        assert_eq!(
            continuation_reply("output\n-- MORE --, next page: Space, quit: Control-C"),
            space
        );
        // Extreme EXOS.
        assert_eq!(
            continuation_reply("output\nPress <SPACE> to continue or <Q> to quit:"),
            space
        );
    }

    #[test]
    fn each_vendors_banner_is_answered_with_a_real_return() {
        let cr = Some(&b"\r"[..]);
        assert_eq!(continuation_reply("legend\nPress any key to continue"), cr);
        assert_eq!(continuation_reply("legend\nPress enter to continue"), cr);
        assert_eq!(continuation_reply("legend\nPress RETURN to continue"), cr);
        // A Cisco console that has been reloaded.
        assert_eq!(continuation_reply("\nPress RETURN to get started"), cr);
    }

    /// Two platforms proven to want a line feed rather than a carriage return.
    /// That they differ from the banners is why each entry carries its own
    /// reply instead of the table assuming one keystroke fits everything.
    #[test]
    fn a_platform_proven_to_want_a_line_feed_still_gets_one() {
        assert_eq!(
            continuation_reply("Welcome\n(Press 'a' to accept)"),
            Some(&b"a\n"[..])
        );
        assert_eq!(
            continuation_reply("page\nDo you want to continue? (y/n)"),
            Some(&b"y\n"[..])
        );
    }

    /// The widened table must not have widened what it will answer. Each of
    /// these resembles an entry above and decides something.
    #[test]
    fn nothing_in_the_wider_table_answers_a_decision() {
        for dangerous in [
            "Continue? (y/n)",
            "Do you want to continue with the erase? (y/n)",
            "Press any key to reboot",
            "System configuration has been modified. Save? [yes/no]",
            "Proceed with reload? [confirm]",
        ] {
            assert_eq!(
                continuation_reply(dangerous),
                None,
                "{dangerous} must not be answered"
            );
        }
    }

    #[test]
    fn a_settled_prompt_is_not_waiting_for_anything() {
        assert_eq!(continuation_reply("SW1#"), None);
        assert_eq!(continuation_reply(""), None);
    }

    #[test]
    fn paging_markers_are_removed_without_leaving_blank_lines() {
        // What actually lands in a capture: the marker, then the backspaces
        // the device used to erase it.
        let raw = "interface Gi0/1\n --More-- \u{8}\u{8}\u{8}\u{8}\ninterface Gi0/2\n";
        let out = strip_paging(raw);
        assert!(!out.contains("More"));
        assert!(!out.contains('\u{8}'));
        assert_eq!(out, "interface Gi0/1\ninterface Gi0/2\n");
    }

    #[test]
    fn a_commands_output_is_extracted_from_the_echo_and_the_prompt() {
        let raw = "\
show running-config
Building configuration...

Current configuration : 4096 bytes
!
version 15.2
!
hostname CORE-SW-01
!
end

CORE-SW-01#";
        let out = extract_output(raw, "show running-config");
        assert!(out.starts_with("Building configuration..."));
        assert!(
            out.ends_with("end"),
            "the prompt should be gone, got: {out:?}"
        );
        assert!(
            !out.contains("CORE-SW-01#"),
            "prompt leaked into the capture"
        );
        assert!(
            !out.starts_with("show running-config"),
            "echo leaked into the capture"
        );
        assert!(out.contains("hostname CORE-SW-01"));
    }

    #[test]
    fn extraction_survives_leftovers_in_front_of_the_echo() {
        // A banner, or the tail of the previous command, is often still in the
        // buffer when the next one is sent.
        let raw = "\
Unauthorized access prohibited.
SW1#show version
Cisco IOS Software, Version 15.2
SW1#";
        let out = extract_output(raw, "show version");
        assert_eq!(out, "Cisco IOS Software, Version 15.2");
    }

    #[test]
    fn extraction_is_harmless_when_there_is_no_echo_to_find() {
        let raw = "just some output\nSW1#";
        assert_eq!(extract_output(raw, "show version"), "just some output");
    }

    #[test]
    fn a_rejected_command_is_detected() {
        // Without this the error is silently saved as a backup.
        assert!(command_was_rejected("% Invalid input detected at '^' marker.").is_some());
        assert!(command_was_rejected("% Permission denied").is_some());
        assert!(command_was_rejected("Command authorization failed.").is_some());
        assert!(command_was_rejected("^\n% Incomplete command.").is_some());
        assert!(command_was_rejected("hostname SW1\ninterface Gi0/1").is_none());
    }

    /// What a FortiGate answers a switch's command, a `y` it was not
    /// waiting for and a `diagnose` the account may not run, and what a
    /// BusyBox shell answers any network command: each is a refusal, and
    /// was read as an answer of three lines.
    #[test]
    fn a_fortigate_s_and_a_busybox_shell_s_refusals_are_detected() {
        for refusal in [
            "ambiguous command before 'lldp'\nCommand fail. Return code -7",
            "Command fail. Return code -61",
            "Unknown action 0",
            "-sh: show: not found",
            "-sh: include: not found\n-sh: show: not found",
            "sh: 1: show: not found",
            "ash: terminal: not found",
        ] {
            assert!(command_was_rejected(refusal).is_some(), "{refusal}");
        }
        assert_eq!(
            shell_without_the_program("-sh: show: not found"),
            Some(Shell::BusyBox)
        );
        assert_eq!(
            shell_without_the_program("-bash: show: command not found"),
            Some(Shell::Bash)
        );
        assert_eq!(
            shell_without_the_program("% Invalid input detected at '^' marker."),
            None
        );
        // Lines a device prints that only resemble one.
        for answer in [
            "Model:       USW-Lite-8-PoE\nHostname:    LAB-USW",
            "ssh: connect to host 192.0.2.9 port 22: not found",
            "Neighbor 192.0.2.4: not found in table",
            "config system global\n    set hostname \"FW\"\nend",
        ] {
            assert!(command_was_rejected(answer).is_none(), "{answer}");
        }
        // A FortiOS backup that opens with one of these is still not a
        // configuration; one that merely holds the words further in is.
        assert!(looks_like_config("Unknown action 0").is_err());
        let config = "#config-version=FGT-7.6\nconfig system global\n    set alias \"unknown action\"\nend\nconfig system interface\nend";
        assert!(looks_like_config(config).is_ok());
    }

    #[test]
    fn a_percent_sign_deep_in_a_config_is_not_a_rejection() {
        // Only the first few lines are checked: a rejection comes back
        // immediately, and a config can legitimately contain a % later on.
        let config = (0..40)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n")
            + "\n% this appears deep in the file";
        assert!(command_was_rejected(&config).is_none());
    }

    #[test]
    fn a_capture_that_is_not_a_configuration_is_refused() {
        // The last check before something is written to a backup file and
        // trusted later.
        assert!(looks_like_config("").is_err());
        assert!(looks_like_config("   \n  ").is_err());
        assert!(looks_like_config("% Invalid input detected at '^' marker.").is_err());
        assert!(
            looks_like_config("one\ntwo\nthree").is_err(),
            "too short to be a config"
        );

        let real = "version 15.2\n!\nhostname SW1\n!\ninterface Gi0/1\n!\nend";
        assert!(looks_like_config(real).is_ok());
    }

    #[test]
    fn the_refusal_says_what_was_wrong() {
        // The message ends up in front of a person deciding whether the device
        // or the credentials are at fault.
        let err = looks_like_config("% Permission denied").unwrap_err();
        assert!(err.contains("rejected"), "got: {err}");
        let err = looks_like_config("").unwrap_err();
        assert!(err.contains("nothing"), "got: {err}");
    }
    /// This is the failure, reduced to one line: a device draws its
    /// prompt, then repaints. Read raw, the last character is the `K` of an
    /// erase sequence, so there is no prompt — and the crawler waits until it
    /// times out, every time, on a prompt that arrived immediately.
    #[test]
    fn a_prompt_wrapped_in_escapes_is_found() {
        for raw in [
            "\x1b[2KLAB-SW1#",
            "LAB-SW1#\x1b[K",
            "\x1b[2KLAB-SW1#\x1b[K",
            "\x1b[1;32mLAB-SW1\x1b[0m#",
            "\x1b[24;1HLAB-SW1# \x1b[?25h",
        ] {
            let found = find_prompt(raw).unwrap_or_else(|| panic!("no prompt in {raw:?}"));
            assert_eq!(found.hostname, "LAB-SW1", "{raw:?}");
            assert!(found.enabled, "{raw:?}");
        }
    }

    #[test]
    fn stripping_the_escapes_does_not_invent_a_prompt() {
        // The rules that were already right stay right. A configuration line
        // that ends in `#` is still not a prompt once the colour is gone.
        assert!(find_prompt("\x1b[0mbanner motd #").is_none());
        assert!(find_prompt("\x1b[2Kset passwd ENC $1$xyz$").is_none());
        assert!(find_prompt("\x1b[2K\x1b[K").is_none());
    }

    #[test]
    fn a_prompt_on_a_painted_screen_is_found_under_the_cursor() {
        // No newlines anywhere: the device positions the cursor. Read as a
        // stream this is one enormous line; rendered, the prompt is plainly
        // on row 3 with the cursor sitting after it.
        let mut screen = crate::screen::Screen::new(24, 80);
        screen.feed(b"\x1b[2J\x1b[1;1HSome switch banner\x1b[3;1H\x1b[2KLAB-SW1# \x1b[K");
        let found = find_prompt_on_screen(&screen).expect("prompt");
        assert_eq!(found.hostname, "LAB-SW1");
        assert!(found.enabled);
    }

    #[test]
    fn the_cursor_decides_which_line_is_the_prompt() {
        // A device leaves the cursor after the prompt it just drew. Something
        // painted further down the screen afterwards — a status line, the
        // remains of a banner — is not the prompt, and taking the last
        // non-empty row would pick it.
        let mut screen = crate::screen::Screen::new(24, 80);
        screen.feed(b"\x1b[5;1HStatus: everything is fine\x1b[3;1HLAB-SW1#");
        let found = find_prompt_on_screen(&screen).expect("prompt");
        assert_eq!(found.hostname, "LAB-SW1");

        // With nothing under the cursor, the last non-empty row is still worth
        // trying: not every device parks the cursor where it drew.
        let mut screen = crate::screen::Screen::new(24, 80);
        screen.feed(b"\x1b[1;1HLAB-SW2>\x1b[20;1H");
        let found = find_prompt_on_screen(&screen).expect("prompt");
        assert_eq!(found.hostname, "LAB-SW2");
        assert!(!found.enabled, "a `>` is an unprivileged prompt");
    }

    #[test]
    fn a_screen_still_being_painted_has_no_prompt_yet() {
        let mut screen = crate::screen::Screen::new(24, 80);
        screen.feed(b"\x1b[2J\x1b[1;1HPlease wait, gathering information");
        assert!(find_prompt_on_screen(&screen).is_none());
    }
    #[test]
    fn a_transcript_can_be_read_and_pasted() {
        // The sequence that has cost four rounds, written so it can be sent
        // to somebody without rearranging their terminal on the way.
        assert_eq!(
            escape_for_reading(b"\x1b[2J\x1b[1;1HLAB-SW1#"),
            r"\x1b[2J\x1b[1;1HLAB-SW1#",
        );
        // Newlines survive, because a file nobody can skim is not read.
        assert_eq!(escape_for_reading(b"one\r\ntwo"), "one\\x0d\ntwo");
        // A bell does not ring and a backslash is not ambiguous.
        assert_eq!(escape_for_reading(b"a\x07b\\c"), r"a\x07b\\c");
        // High bytes are bytes; a transcript records what arrived.
        assert_eq!(escape_for_reading("é".as_bytes()), r"\xc3\xa9");
    }
    /// Seen on a real diagram: the Model field of a device on
    /// it read `[200;14Hshow versi[200;14H[?25h…`.
    ///
    /// A platform that paints its screen echoes the command with the cursor
    /// moves that drew it. `extract_output` finds the echo as a *line*, does
    /// not find it wrapped in escapes, drops nothing, and hands the whole
    /// painted buffer back as the answer — which is then read as a model.
    #[test]
    fn a_painted_answer_is_read_as_text() {
        let painted = concat!(
            "\x1b[200;14Hshow version\x1b[200;14H\x1b[?25h\x1b[200;24H\r\n",
            "\x1b[2KImage stamp:    /ws/swbuildm/rel_example/code/build/bom\r\n",
            "\x1b[2K                WC.16.10.0009\r\n",
            "Boot ROM Version:    WC.17.02.0006\r\n",
            "\x1b[2KLAB-SW-1# ",
        );
        let out = extract_output(&readable(painted), "show version");
        assert!(out.starts_with("Image stamp:"), "the echo is gone: {out:?}");
        assert!(!out.contains('\x1b'), "an escape survived: {out:?}");
        assert!(!out.contains("show version"), "the echo survived: {out:?}");
        assert!(!out.contains("LAB-SW-1#"), "the prompt survived: {out:?}");
        assert!(
            out.contains("WC.16.10.0009"),
            "the answer itself is kept: {out:?}"
        );
    }

    #[test]
    fn a_plain_answer_is_unchanged_by_being_made_readable() {
        // Every device that never painted anything must read exactly as it
        // did before, or this fix costs more than it buys.
        let plain = "show version\r\nCisco IOS Software, Version 15.2(7)E\r\nSW1#";
        assert_eq!(
            extract_output(&readable(plain), "show version"),
            extract_output(plain, "show version"),
        );
        assert_eq!(readable("nothing to do here\n"), "nothing to do here\n");
    }

    #[test]
    fn a_count_of_commands_after_a_prompt_s_name_is_no_part_of_the_name() {
        assert!(counts_commands_in_its_prompt(
            "Image   : ExtremeXOS version 31.7.1.4 by release-manager"
        ));
        assert!(!counts_commands_in_its_prompt(
            "Cisco IOS XE Software, Version 17.09.04a"
        ));
        assert_eq!(without_command_count("ACCESS-SW.1"), "ACCESS-SW");
        assert_eq!(without_command_count("ACCESS-SW.27"), "ACCESS-SW");
        // A name with dots of its own keeps them.
        assert_eq!(
            without_command_count("sw1.lab.example.4"),
            "sw1.lab.example"
        );
        assert_eq!(without_command_count("sw1.lab.example"), "sw1.lab.example");
        assert_eq!(without_command_count("ACCESS-SW"), "ACCESS-SW");
        assert_eq!(without_command_count(".3"), ".3");
    }
}
