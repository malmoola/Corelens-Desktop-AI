//! The bytes a device sends, made into the text the sidecar hands back for
//! them: the reading scrapli does for a command (each chunk without its
//! carriage returns and terminal codes, the echo waited for, the reply read
//! to the prompt, each line's trailing blanks and the prompt taken off),
//! and the sidecar's own reading where replies page (each pager marker
//! answered with a space as it arrives, the marker and the wipe after it
//! taken out). Pure functions over what arrived, so each rule is tested
//! without a device.

use std::sync::LazyLock;

use fancy_regex::Regex;

/// scrapli's pattern for a terminal code, taken out of every chunk read.
static SCRAPLI_ANSI: LazyLock<regex::bytes::Regex> = LazyLock::new(|| {
    regex::bytes::Regex::new(
        r"(?-u)[\x1B\x9B\x9D](\s)?(([78ME])|((\]\d).*?[\x07])|(\[.*?[@-~])|(\[.*?[0-9;]m))",
    )
    .expect("a fixed pattern")
});

/// A pager's marker where a reply stops for a key: IOS's and EOS's
/// ` --More-- `, `-- More --`, `--more--` as OS10 draws it, the ASA's
/// `<--- More --->`, Comware's and VRP's `  ---- More ----` with both its
/// spaces, FastIron's, ArubaOS's and ExtremeXOS's longer markers whole,
/// Junos's `---(more 40%)---`, less's `lines 1-24` at the start of a line,
/// AOS-CX's and AOS-S's `-- MORE --` with its line of help, and the Cisco
/// 300 series' line of keys; looked for in a reply's last 80 characters.
static MORE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r" {0,2}<?-{2,} ?[Mm]ore ?-{2,}>?(?:, next page: Space, next line: Return key, quit: Control-c| \(q\) quit \(u\) pageup \(/\) search \(n\) repeat)? ?|Press <SPACE> to continue or <Q> to quit: ?|---\(more(?: \d+%)?\)---|(?<=[\r\n])lines \d+-\d+ ?\z|(?:-- MORE --, next page: Space, )?next line: Enter, quit: Control-C|(?:More: <space>, +)?Quit: q or CTRL\+Z, One line: <return> ?").expect("a fixed pattern")
});

/// A terminal code, and one that is not the erase-line code (kept while
/// a paged reply is read: after a marker it is the marker's wipe).
static ANSI: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"\x1b\[[0-9;?]*[A-Za-z]").expect("a fixed pattern"));
static ANSI_BUT_ERASE: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"\x1b\[[0-9;?]*[A-JL-Za-z]").expect("a fixed pattern"));

/// Where a marker was taken out (its width between NULs) and what erases
/// it once the key is pressed: backspaces, spaces and backspaces; an
/// erase-line code; or spaces as wide as the marker.
static WIPE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"\x00(\d+)\x00(?:\x08+ +\x08+|\r?\x1b\[K|\r?( *)\r?)")
        .expect("a fixed pattern")
});

/// How much of the end of what arrived is searched for the prompt.
const PROMPT_SEARCH_DEPTH: usize = 1000;

/// One chunk as scrapli reads it: carriage returns dropped, and terminal
/// codes taken out when there is one.
pub fn chunk(raw: &[u8]) -> Vec<u8> {
    let out: Vec<u8> = raw.iter().copied().filter(|b| *b != b'\r').collect();
    without_codes(out)
}

fn without_codes(out: Vec<u8>) -> Vec<u8> {
    if out.contains(&0x1b) {
        return SCRAPLI_ANSI.replace_all(&out, &b""[..]).into_owned();
    }
    out
}

/// The longest start of a terminal code held back for the next chunk. A
/// code is a few bytes; a window title (`ESC ] 0 ; ... BEL`) can be longer.
const HELD_MOST: usize = 64;

/// Where an unfinished terminal code starts at the end of `bytes` (carriage
/// returns already out), or `bytes.len()` when none does: an `ESC` that
/// scrapli's pattern could still read as a code once more bytes come.
fn unfinished_code(bytes: &[u8]) -> usize {
    let from = bytes.len().saturating_sub(HELD_MOST);
    let Some(at) = bytes[from..]
        .iter()
        .rposition(|b| *b == 0x1b)
        .map(|i| from + i)
    else {
        return bytes.len();
    };
    let mut rest = &bytes[at + 1..];
    if let Some((first, after)) = rest.split_first() {
        if matches!(first, b' ' | b'\t' | b'\n' | 0x0b | 0x0c) {
            rest = after;
        }
    }
    let open = match rest.split_first() {
        None => true,
        // A control sequence: no final byte yet.
        Some((b'[', params)) => !params
            .iter()
            .any(|b| (0x40..=0x7e).contains(b) || *b == b'\n'),
        // An operating system command: a number, and no bell yet.
        Some((b']', body)) => match body.split_first() {
            None => true,
            Some((d, text)) => {
                d.is_ascii_digit() && !text.iter().any(|b| matches!(b, 0x07 | b'\n'))
            }
        },
        Some(_) => false,
    };
    if open {
        at
    } else {
        bytes.len()
    }
}

/// The chunks of one stream as scrapli reads each, but with a terminal
/// code that one chunk ends in the middle of held back and read with the
/// next: an SSH packet can end anywhere, and half a code left in the text
/// is a prompt that is never recognised. What is held back is a few bytes
/// at most, and only while they can still become a code.
#[derive(Default)]
pub struct Cleaner {
    held: Vec<u8>,
}

impl Cleaner {
    /// The next chunk, read as [`chunk`] reads one.
    pub fn feed(&mut self, raw: &[u8]) -> Vec<u8> {
        let mut all = std::mem::take(&mut self.held);
        all.extend(raw.iter().copied().filter(|b| *b != b'\r'));
        let cut = unfinished_code(&all);
        self.held = all.split_off(cut);
        without_codes(all)
    }
}

/// Whether what arrived ends at a pager's marker: one in its last 80
/// characters with nothing after it but blanks and backspaces. A marker
/// with text or a line end after it is text, not a pager waiting for its
/// key: a pager waits on the marker's own line.
pub fn at_marker(arrived: &[u8]) -> bool {
    // Eighty characters are at most four times as many bytes: a long
    // reply is not decoded whole for every chunk.
    let text = String::from_utf8_lossy(&arrived[arrived.len().saturating_sub(320)..]);
    let n = text.chars().count();
    let tail: String = text.chars().skip(n.saturating_sub(80)).collect();
    let Some(last) = MORE.find_iter(&tail).flatten().last() else {
        return false;
    };
    tail[last.end()..]
        .chars()
        .all(|c| matches!(c, ' ' | '\t' | '\x08'))
}

/// ASCII white space as Python's `bytes.split()` and `bytes.rstrip()` see it.
fn ascii_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

/// Lower case, backspaces and white space gone: how an echo is compared.
fn squashed(bytes: &[u8]) -> Vec<u8> {
    bytes
        .iter()
        .filter(|b| **b != 0x08 && !ascii_space(**b))
        .map(u8::to_ascii_lowercase)
        .collect()
}

/// Whether what has arrived holds the echo of `input`.
pub fn echo_seen(arrived: &[u8], input: &str) -> bool {
    let want = squashed(input.as_bytes());
    if want.is_empty() {
        return true;
    }
    let have = squashed(arrived);
    have.windows(want.len()).any(|w| w == want.as_slice())
}

/// Whether every character of `input` has arrived, in order, whatever came
/// between them (backspaces and white space left out): an echo that a log
/// message landed in the middle of, the device drawing the rest of the line
/// again after it. scrapli's `output_roughly_contains_input`.
pub fn echo_roughly_seen(arrived: &[u8], input: &str) -> bool {
    let want = squashed(input.as_bytes());
    let mut have = squashed(arrived).into_iter();
    want.iter().all(|w| have.any(|h| h == *w))
}

/// A prompt as it is compared: each of its lines without the blanks around
/// it (Junos draws a context line above its prompt).
pub fn prompt_line(text: &str) -> String {
    text.trim()
        .lines()
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether `lines` ends with the lines of `prompt`, each compared without
/// the blanks around it.
fn ends_with_prompt(lines: &[&str], prompt: &str) -> bool {
    let want: Vec<&str> = prompt.lines().collect();
    lines.len() >= want.len()
        && lines[lines.len() - want.len()..]
            .iter()
            .map(|l| l.trim())
            .eq(want.iter().map(|l| l.trim()))
}

/// Whether what arrived ends with exactly `prompt` (as [`prompt_line`]
/// gives it), on lines of its own, with nothing after it but blanks.
pub fn ends_on(arrived: &[u8], prompt: &str) -> bool {
    let window = search_window(arrived);
    let lines: Vec<&str> = window.trim_end().lines().collect();
    ends_with_prompt(&lines, prompt)
}

/// Whether `prompt` stands on lines of its own anywhere in the search
/// window of what arrived.
pub fn holds_prompt(arrived: &[u8], prompt: &str) -> bool {
    let window = search_window(arrived);
    let lines: Vec<&str> = window.lines().collect();
    (1..=lines.len()).any(|end| ends_with_prompt(&lines[..end], prompt))
}

/// The prompt-shaped text that what arrived ends on: the last match of
/// `pattern` in the search window where nothing but blanks follows it, as
/// [`prompt_line`] gives it.
pub fn ending_prompt(arrived: &[u8], pattern: &Regex) -> Option<String> {
    let window = search_window(arrived);
    let last = pattern.find_iter(&window).flatten().last()?;
    let line = prompt_line(last.as_str());
    (window[last.end()..].trim().is_empty() && !line.is_empty()).then_some(line)
}

/// Whether what arrived is `prompt` and nothing else but blank lines.
pub fn only_prompt(arrived: &[u8], prompt: &str) -> bool {
    let text = decoded(arrived);
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .eq(prompt.lines().map(str::trim))
}

/// A reply read to `prompt`, as [`processed`] reads one, with only the
/// prompt at its end taken out: a line inside the reply shaped like a
/// prompt is the reply's own.
pub fn processed_before(arrived: &[u8], prompt: &str) -> String {
    let text = processed(arrived, None);
    let lines: Vec<&str> = text.split('\n').collect();
    if !ends_with_prompt(&lines, prompt) {
        return text;
    }
    let kept = lines[..lines.len() - prompt.lines().count()].join("\n");
    trim_ascii_end(&kept).to_string()
}

/// Whether `kept`, a reply as the Rust session engine reads it, is
/// `dropped`, the sidecar's text of the same reply, but for lines shaped
/// like the session's `prompt`: scrapli takes every line the pattern
/// matches out of a reply, the engine only the prompt at its end.
pub fn same_but_for_prompt_lines(kept: &str, dropped: &str, prompt: &Regex) -> bool {
    kept != dropped && processed(kept.as_bytes(), Some(prompt)) == dropped
}

/// The part of what arrived that is searched for a prompt: its last
/// thousand bytes, less the first (perhaps partial) line among them.
pub fn search_window(arrived: &[u8]) -> String {
    let start = arrived.len().saturating_sub(PROMPT_SEARCH_DEPTH);
    let tail = &arrived[start..];
    let window = match tail.iter().position(|b| *b == b'\n') {
        Some(i) if i + 1 < tail.len() => &tail[i + 1..],
        Some(i) => &tail[..i],
        None => tail,
    };
    String::from_utf8_lossy(window).into_owned()
}

/// Bytes as text: UTF-8, or one character per byte when they are not.
pub fn decoded(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|b| char::from(*b)).collect(),
    }
}

fn trim_ascii_end(s: &str) -> &str {
    s.trim_end_matches(|c: char| c.is_ascii() && ascii_space(c as u8))
}

/// A reply read to its prompt, as scrapli returns it: each line without
/// its trailing blanks, every match of the prompt taken out, and the blank
/// lines before and the blanks after it gone.
pub fn processed(arrived: &[u8], prompt: Option<&Regex>) -> String {
    let text = decoded(arrived);
    // `bytes.splitlines()`: `\r\n`, `\r` and `\n` end a line, and a final
    // line end starts no line of its own.
    let mut lines: Vec<&str> = Vec::new();
    let mut rest = text.as_str();
    while !rest.is_empty() {
        match rest.find(['\r', '\n']) {
            Some(i) => {
                lines.push(&rest[..i]);
                let skip = if rest[i..].starts_with("\r\n") { 2 } else { 1 };
                rest = &rest[i + skip..];
            }
            None => {
                lines.push(rest);
                rest = "";
            }
        }
    }
    let joined = lines
        .iter()
        .map(|l| trim_ascii_end(l))
        .collect::<Vec<_>>()
        .join("\n");
    let without_prompt = match prompt {
        Some(p) => p
            .try_replacen(&joined, 0, "")
            .map(|c| c.into_owned())
            .unwrap_or_else(|_| joined.clone()),
        None => joined,
    };
    trim_ascii_end(without_prompt.trim_start_matches('\n')).to_string()
}

/// A reply from a device that echoes a command twice (RouterOS), with the
/// second echo taken off: its first line goes when there is a line after it
/// and it holds the command, as scrapli_community's RouterOS driver does.
pub fn without_second_echo(reply: &str, command: &str) -> String {
    match reply.split_once('\n') {
        Some((first, rest)) if first.contains(command) => rest.to_string(),
        _ => reply.to_string(),
    }
}

/// A reply without the line a device drew again over a scrolled echo. A
/// terminal narrower than the prompt and the command (an ASA keeps
/// `terminal width 80` in its configuration) scrolls the command sideways
/// as it is typed, and when the line end is sent the device draws the
/// line's start again, cut at the edge with `$`. That line, the start of
/// the command and a `$`, backspaces left out, goes.
pub fn without_scrolled_echo(reply: &str, command: &str) -> String {
    let (first, rest) = reply.split_once('\n').unwrap_or((reply, ""));
    let drawn: String = first.chars().filter(|c| *c != '\u{8}').collect();
    match drawn.trim_end().strip_suffix('$') {
        Some(start)
            if start.len() >= 10 && start.len() < command.len() && command.starts_with(start) =>
        {
            rest.to_string()
        }
        _ => reply.to_string(),
    }
}

/// Whether `pattern` matches anywhere in `text`. A pattern that runs past
/// its backtracking limit has not matched.
pub fn found(pattern: &Regex, text: &str) -> bool {
    pattern.is_match(text).unwrap_or(false)
}

/// What a paged read should do after a chunk.
#[derive(Debug, PartialEq, Eq)]
pub enum Paged {
    /// A pager's marker is waiting for its key.
    PressKey,
    /// The prompt is drawn: the reply is whole.
    Whole,
    /// A line shaped like the prompt ends what arrived, but not the
    /// session's own prompt: the reply is whole only if nothing more comes.
    /// The line, as [`prompt_line`] gives it.
    Settle(String),
    /// Neither yet.
    More,
}

/// A reply read page by page, as the sidecar reads one where paging cannot
/// be turned off.
pub struct PagedReply<'a> {
    prompt: &'a Regex,
    /// The last line of the session's own prompt, where it is known.
    exact: Option<String>,
    buf: String,
}

impl<'a> PagedReply<'a> {
    pub fn new(prompt: &'a Regex) -> Self {
        PagedReply {
            prompt,
            exact: None,
            buf: String::new(),
        }
    }

    /// The same, ending at once only on `exact`, the session's own prompt:
    /// another line shaped like a prompt ends the reply only if nothing
    /// more comes ([`Paged::Settle`]).
    pub fn ending_on(mut self, exact: Option<&str>) -> Self {
        self.exact = exact
            .and_then(|e| e.lines().last())
            .map(|l| l.trim().to_string());
        self
    }

    /// Take a chunk (already read as scrapli reads one).
    pub fn feed(&mut self, chunk: &[u8]) -> Paged {
        let text = String::from_utf8_lossy(chunk);
        self.buf.push_str(&ANSI_BUT_ERASE.replace_all(&text, ""));
        let tail: String = {
            let n = self.buf.chars().count();
            self.buf.chars().skip(n.saturating_sub(80)).collect()
        };
        if MORE.is_match(&tail).unwrap_or(false) {
            let mut out = String::with_capacity(self.buf.len());
            let mut last = 0;
            for m in MORE.find_iter(&self.buf).flatten() {
                out.push_str(&self.buf[last..m.start()]);
                out.push_str(&format!("\x00{}\x00", m.as_str().chars().count()));
                last = m.end();
            }
            out.push_str(&self.buf[last..]);
            self.buf = out;
            return Paged::PressKey;
        }
        let trimmed = self.buf.trim_end_matches(['\r', '\n']);
        let last = trimmed.rsplit('\n').next().unwrap_or("").replace('\r', "");
        if !found(self.prompt, &last) {
            return Paged::More;
        }
        match &self.exact {
            Some(exact) if last.trim() != exact => Paged::Settle(last.trim().to_string()),
            _ => Paged::Whole,
        }
    }

    /// How much has arrived, for the bound on a reply's size.
    pub fn arrived(&self) -> usize {
        self.buf.len()
    }

    /// The reply: markers and their wipes out, terminal codes out, the
    /// echo's line end before it and the prompt after it gone.
    pub fn finish(self) -> String {
        let unwiped = WIPE.replace_all(&self.buf, |c: &regex::Captures| {
            let spaces = c.get(2).map(|m| m.as_str()).unwrap_or("");
            let width: usize = c[1].parse().unwrap_or(0);
            if spaces.len() >= width {
                spaces[width..].to_string()
            } else {
                spaces.to_string()
            }
        });
        let text = ANSI
            .replace_all(&unwiped, "")
            .replace("\r\n", "\n")
            .replace('\r', "");
        let mut lines: Vec<&str> = text.split('\n').collect();
        if lines.first().is_some_and(|l| l.trim().is_empty()) {
            lines.remove(0);
        }
        if lines.last().is_some_and(|l| found(self.prompt, l)) {
            lines.pop();
        }
        lines.join("\n").trim_matches('\n').to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ios_prompt() -> Regex {
        Regex::new(r"(?mi)(?:^[\w.\-@/:]{1,63}>\s*$)|(?:^[\w.\-@/:]{1,63}#\s*$)").unwrap()
    }

    #[test]
    fn a_chunk_loses_its_carriage_returns_and_terminal_codes() {
        assert_eq!(chunk(b"a\r\nb"), b"a\nb");
        assert_eq!(chunk(b"\x1b[7m--More--\x1b[m"), b"--More--");
        assert_eq!(chunk(b"x\x1b[Ky"), b"xy");
    }

    /// A terminal code cut in two by the end of a packet is taken out
    /// whole once its second half arrives, wherever the cut falls; one
    /// chunk read alone leaves half of it in.
    #[test]
    fn a_terminal_code_split_across_two_chunks_is_taken_out_whole() {
        for (a, b) in [
            (&b"\x1b"[..], &b"[Krouter#"[..]),
            (b"router#\x1b[", b"K"),
            (b"router#\x1b", b"[K"),
            (b"\x1b[1;3", b"2mrouter#"),
            (b"\x1b]0;title", b"\x07router#"),
            (b"\x1b ", b"[Krouter#"),
        ] {
            let mut c = Cleaner::default();
            let mut out = c.feed(a);
            out.extend(c.feed(b));
            assert_eq!(String::from_utf8_lossy(&out), "router#", "{a:?} + {b:?}");
            // What one chunk at a time leaves.
            let mut alone = chunk(a);
            alone.extend(chunk(b));
            assert_ne!(String::from_utf8_lossy(&alone), "router#", "{a:?} + {b:?}");
        }
    }

    /// Only what can still become a code is held back: an `ESC` with a
    /// letter after it that starts no code, text after a finished code,
    /// and a carriage return are given at once.
    #[test]
    fn nothing_that_cannot_become_a_code_is_held_back() {
        let mut c = Cleaner::default();
        assert_eq!(c.feed(b"a\x1bx"), b"a\x1bx");
        assert_eq!(c.feed(b"b\x1b[Kc\r\n"), b"bc\n");
        assert_eq!(c.feed(b"SW1#"), b"SW1#");
        // A long title with no bell yet is let go past the bound.
        let long = format!("\x1b]0;{}", "t".repeat(HELD_MOST + 10));
        assert_eq!(c.feed(long.as_bytes()), long.as_bytes());
    }

    /// A pager's marker at the end of what arrived, but not a marker that
    /// text follows.
    #[test]
    fn a_marker_counts_only_at_the_end() {
        assert!(at_marker(b"one\ntwo\n --More-- "));
        assert!(at_marker(b"one\n  ---- More ----"));
        assert!(!at_marker(b"description --More-- here\nmore text"));
        assert!(!at_marker(b"one\nSW1#"));
        // A pager waits on the marker's own line: one a line end follows
        // is the end of a line of the reply.
        assert!(!at_marker(b"Gi1/0/1  spare --More--\n"));
        assert!(at_marker(b"one\n --More-- \x08\x08"));
    }

    /// Captured from a virtual ASA 9.24 in a lab, anonymised: a command
    /// longer than the ASA's 80 columns is echoed scrolled sideways, and
    /// when its line end is sent the ASA draws the line's start again,
    /// cut at the edge with `$`. That redrawn line is no part of the reply.
    #[test]
    fn the_line_an_asa_draws_again_over_a_scrolled_echo_is_not_part_of_the_reply() {
        let cmd =
            "show running-config | include ^router |^route |^nat |^crypto map|^tunnel-group|^vrf";
        let mut arrived =
            b"show running-config | include ^router |^route |^nat |^crypto map|^tunnel-$".to_vec();
        arrived.extend(b"\x08\x08\x08\x08\r\nnat (inside,outside) source static INSIDE-NET INSIDE-NET destination static REMOTE-NET REMOTE-NET no-proxy-arp route-lookup\r\nroute outside 0.0.0.0 0.0.0.0 192.0.2.254 1\r\n\rfwa# ");
        let prompt = Regex::new(r"(?im)^[\w\./-]{1,63}#\s?$").unwrap();
        let reply = without_scrolled_echo(&processed(&arrived, Some(&prompt)), cmd);
        assert_eq!(
            reply.lines().collect::<Vec<_>>(),
            [
                "nat (inside,outside) source static INSIDE-NET INSIDE-NET destination static REMOTE-NET REMOTE-NET no-proxy-arp route-lookup",
                "route outside 0.0.0.0 0.0.0.0 192.0.2.254 1",
            ]
        );
        // A first line that only starts like the command is the reply's own.
        assert_eq!(
            without_scrolled_echo("show$ is a word\nnext", cmd),
            "show$ is a word\nnext"
        );
        assert_eq!(
            without_scrolled_echo("route outside$", "show route"),
            "route outside$"
        );
    }

    #[test]
    fn the_echo_is_found_whatever_its_case_spacing_and_backspaces() {
        assert!(echo_seen(b"SW1#show  ip\x08 route", "show ip route"));
        assert!(!echo_seen(b"SW1#show ip", "show ip route"));
        assert!(echo_seen(b"", ""));
    }

    /// An echo a log message landed in: every character of the command
    /// came, in order, but never as one unbroken run.
    #[test]
    fn an_echo_with_a_log_line_inside_it_matches_loosely_and_not_strictly() {
        let arrived = b"sh\n*Mar  1 00:00:01: %LINK-3-UPDOWN: Interface Gi1/0/2, changed state to up\now ip ospf interface brief";
        let cmd = "show ip ospf interface brief";
        assert!(!echo_seen(arrived, cmd));
        assert!(echo_roughly_seen(arrived, cmd));
        // Characters missing, or out of order, are no echo.
        assert!(!echo_roughly_seen(b"show ip ospf", cmd));
        assert!(!echo_roughly_seen(b"brief interface ospf ip show", cmd));
        assert!(echo_roughly_seen(b"", ""));
    }

    /// The session's own prompt ends a reply only on lines of its own at
    /// the very end; a Junos context line above it is part of it.
    #[test]
    fn a_reply_ends_on_its_own_prompt_only_at_the_end() {
        assert!(ends_on(b"\nVersion 1.0\nedge-9# ", "edge-9#"));
        assert!(ends_on(b"edge-9#", "edge-9#"));
        assert!(!ends_on(b"\nedge-9#\nmore", "edge-9#"));
        assert!(!ends_on(b"\nlarge-edge-9#", "edge-9#"));
        assert!(!ends_on(b"\ncore-1#\n", "edge-9#"));
        assert!(ends_on(
            b"\nJunos: 21.4\n{master:0}\nsim@ACC-J1> ",
            "{master:0}\nsim@ACC-J1>"
        ));
        assert!(!ends_on(
            b"\nJunos: 21.4\nsim@ACC-J1> ",
            "{master:0}\nsim@ACC-J1>"
        ));
    }

    /// The session's own prompt on lines of its own anywhere in the window,
    /// with text after it or not; never as part of a longer line.
    #[test]
    fn the_own_prompt_is_found_with_a_message_after_it() {
        assert!(holds_prompt(
            b"\nVersion 1.0\nedge-9#\n%SYS-5: up\n",
            "edge-9#"
        ));
        assert!(holds_prompt(b"\nedge-9# ", "edge-9#"));
        assert!(!holds_prompt(b"\nlarge-edge-9#\n%SYS-5: up", "edge-9#"));
        assert!(!holds_prompt(b"\nVersion 1.0\n", "edge-9#"));
        assert!(holds_prompt(
            b"\nx\n{master:0}\nsim@J1>\nmsg",
            "{master:0}\nsim@J1>"
        ));
        assert!(!holds_prompt(b"\nx\nsim@J1>\nmsg", "{master:0}\nsim@J1>"));
    }

    /// The prompt-shaped line a reply ends on, and none where text follows it.
    #[test]
    fn the_prompt_shaped_line_at_the_end_is_found() {
        let p = ios_prompt();
        assert_eq!(
            ending_prompt(b"\nVersion 1.0\nedge-10# ", &p).as_deref(),
            Some("edge-10#")
        );
        assert_eq!(
            ending_prompt(b"\nbanner\ncore-1#\n", &p).as_deref(),
            Some("core-1#")
        );
        assert_eq!(ending_prompt(b"\ncore-1#\n^C\nend", &p), None);
    }

    /// Only the prompt at the end is taken out: a line inside the reply
    /// shaped like one stays, where the pattern takes every match out.
    #[test]
    fn only_the_prompt_at_the_end_is_taken_out() {
        let arrived = b"\nbanner motd ^C\ncore-1#\n^C\nend\nedge-9#";
        assert_eq!(
            processed_before(arrived, "edge-9#"),
            "banner motd ^C\ncore-1#\n^C\nend"
        );
        assert_eq!(
            processed(arrived, Some(&ios_prompt())),
            "banner motd ^C\n\n^C\nend"
        );
        assert_eq!(processed_before(b"\n\nedge-9# ", "edge-9#"), "");
        assert_eq!(
            processed_before(b"\nx\n{master:0}\nsim@J1> ", "{master:0}\nsim@J1>"),
            "x"
        );
    }

    /// Two texts of one reply that differ only in the prompt-shaped lines
    /// the sidecar takes out; texts that differ in any other line do not.
    #[test]
    fn texts_that_differ_only_in_prompt_shaped_lines_are_told_apart() {
        let p = ios_prompt();
        let kept = "banner motd ^C\ncore-1#\n^C\nend";
        assert!(same_but_for_prompt_lines(
            kept,
            "banner motd ^C\n\n^C\nend",
            &p
        ));
        assert!(!same_but_for_prompt_lines(kept, kept, &p));
        assert!(!same_but_for_prompt_lines(
            kept,
            "banner motd ^C\n\n^C\nexit",
            &p
        ));
        assert!(!same_but_for_prompt_lines("a\nb", "a", &p));
    }

    /// A paged reply that knows its prompt waits on any other line shaped
    /// like one, and is whole at once on its own.
    #[test]
    fn a_paged_reply_settles_on_a_prompt_that_is_not_its_own() {
        let p = ios_prompt();
        let mut r = PagedReply::new(&p).ending_on(Some("edge-9#"));
        assert_eq!(
            r.feed(b"\nbanner\ncore-1#\n"),
            Paged::Settle("core-1#".into())
        );
        assert_eq!(r.feed(b"end\nedge-9#"), Paged::Whole);
        assert_eq!(r.finish(), "banner\ncore-1#\nend");
        let mut r = PagedReply::new(&p);
        assert_eq!(r.feed(b"\nbanner\ncore-1#\n"), Paged::Whole);
    }

    #[test]
    fn the_prompt_is_searched_after_the_first_line_of_the_window() {
        assert_eq!(search_window(b"show ver\nSW1#"), "SW1#");
        assert_eq!(search_window(b"SW1#\n"), "SW1#");
        assert_eq!(search_window(b"SW1#"), "SW1#");
    }

    #[test]
    fn a_reply_is_trimmed_and_its_prompt_taken_out_as_scrapli_does() {
        let p = ios_prompt();
        assert_eq!(
            processed(b"\nline one   \n  line two\t\n\nSW1#", Some(&p)),
            "line one\n  line two"
        );
        assert_eq!(processed(b"\n\nSW1#", Some(&p)), "");
        // A byte that is not UTF-8: one character per byte, as scrapli falls back.
        assert_eq!(processed(b"caf\xe9\nSW1#", Some(&p)), "caf\u{e9}");
    }

    /// IOS's marker, backspaced over once the space is pressed: the reply
    /// reads as if it never paged.
    #[test]
    fn a_paged_reply_reads_as_one_without_its_markers() {
        let p = ios_prompt();
        let mut r = PagedReply::new(&p);
        assert_eq!(r.feed(b"\none\ntwo\n --More-- "), Paged::PressKey);
        let wipe = format!(
            "{}{}{}",
            "\x08".repeat(10),
            " ".repeat(10),
            "\x08".repeat(10)
        );
        assert_eq!(r.feed(format!("{wipe}three\n").as_bytes()), Paged::More);
        assert_eq!(r.feed(b"SW1#"), Paged::Whole);
        assert_eq!(r.finish(), "one\ntwo\nthree");
    }

    /// Comware's and VRP's `  ---- More ----`, two spaces and all, wiped
    /// by moving the cursor back over it, blanking it and moving back: the
    /// reply reads as if it never paged, with no blank of the marker left
    /// in front of the next page's first line.
    #[test]
    fn a_marker_with_two_spaces_before_it_and_a_cursor_wipe_leave_nothing() {
        let p = Regex::new(r"(?mi)^<[a-z0-9.\-_@()/:]{1,48}>\s*$").unwrap();
        let mut r = PagedReply::new(&p);
        assert_eq!(
            r.feed(&chunk(b"\nline one\nline two\n  ---- More ----")),
            Paged::PressKey
        );
        let wipe = format!("\x1b[16D{}\x1b[16D", " ".repeat(16));
        assert_eq!(
            r.feed(&chunk(
                format!("{wipe}line three\n  indented\n<SW-1>").as_bytes()
            )),
            Paged::Whole
        );
        assert_eq!(r.finish(), "line one\nline two\nline three\n  indented");
    }

    /// The longer markers of FastIron, ExtremeXOS and ArubaOS, each wiped
    /// with its width in spaces between carriage returns: the whole marker
    /// is answered and taken out, not just a `--More--` inside it.
    #[test]
    fn fastiron_exos_and_arubaos_markers_are_answered_and_wiped_whole() {
        let p = Regex::new(r"(?mi)^\S+[>#]\s?$").unwrap();
        for marker in [
            "--More--, next page: Space, next line: Return key, quit: Control-c",
            "Press <SPACE> to continue or <Q> to quit:",
            "--More-- (q) quit (u) pageup (/) search (n) repeat",
        ] {
            let mut r = PagedReply::new(&p);
            assert_eq!(
                r.feed(&chunk(format!("\nline one\nline two\n{marker}").as_bytes())),
                Paged::PressKey,
                "{marker}"
            );
            let wipe = format!("\r{}\r", " ".repeat(marker.len()));
            assert_eq!(
                r.feed(&chunk(
                    format!("{wipe}line three\n  indented\nSW-1#").as_bytes()
                )),
                Paged::Whole,
                "{marker}"
            );
            assert_eq!(
                r.finish(),
                "line one\nline two\nline three\n  indented",
                "{marker}"
            );
        }
    }

    /// less's `lines 1-24`, at the start of a line only, wiped by an
    /// erase-line code; Junos's marker wiped with spaces.
    #[test]
    fn less_and_junos_markers_are_answered_and_wiped() {
        let p = Regex::new(r"(?mi)^[\w\._-]+@[\w\.\(\)_-]+>\s?$").unwrap();
        let mut r = PagedReply::new(&p);
        assert_eq!(r.feed(b"\na\nlines 1-2 "), Paged::PressKey);
        assert_eq!(r.feed(b"\x1b[Kb\nadmin@PA>"), Paged::Whole);
        assert_eq!(r.finish(), "a\nb");
        let mut j = PagedReply::new(&p);
        assert_eq!(j.feed(b"\nx\n---(more 50%)---"), Paged::PressKey);
        assert_eq!(
            j.feed(format!("{}y\nadmin@PA> ", " ".repeat(16)).as_bytes()),
            Paged::Whole
        );
        assert_eq!(j.finish(), "x\ny");
        // "lines" inside a line is text, not a marker.
        let mut t = PagedReply::new(&p);
        assert_eq!(t.feed(b"\nall lines 1-2 "), Paged::More);
    }

    /// AOS-CX's and AOS-S's pager: `-- MORE --` and a line of help, the
    /// whole line erased once the space is pressed (the erase code already
    /// gone with the chunk's other terminal codes).
    #[test]
    fn aruba_s_more_line_is_answered_and_taken_out_whole() {
        let p = ios_prompt();
        let mut r = PagedReply::new(&p);
        assert_eq!(
            r.feed(b"\none\ntwo\n-- MORE --, next page: Space, next line: Enter, quit: Control-C"),
            Paged::PressKey
        );
        assert_eq!(r.feed(&chunk(b"\r\x1b[Kthree\nCX-1#")), Paged::Whole);
        assert_eq!(r.finish(), "one\ntwo\nthree");
    }

    /// The Cisco 300 series' line of keys after a page, spaces written
    /// over it between carriage returns once the space is pressed.
    #[test]
    fn the_300_series_line_of_keys_is_answered_and_taken_out_whole() {
        let p = ios_prompt();
        let mut r = PagedReply::new(&p);
        let marker = "More: <space>,  Quit: q or CTRL+Z, One line: <return> ";
        assert_eq!(
            r.feed(format!("\none\ntwo\n{marker}").as_bytes()),
            Paged::PressKey
        );
        assert_eq!(
            r.feed(&chunk(
                format!("\r{}\rthree\nSG-1#", " ".repeat(marker.len())).as_bytes()
            )),
            Paged::Whole
        );
        assert_eq!(r.finish(), "one\ntwo\nthree");
    }

    /// OS10's `--more--`: IOS's marker in lower case, wiped with spaces
    /// between carriage returns.
    #[test]
    fn a_lowercase_more_marker_is_answered_and_wiped() {
        let p = Regex::new(r"(?mi)^OS10-1#$").unwrap();
        let mut r = PagedReply::new(&p);
        assert_eq!(r.feed(b"\none\ntwo\n--more--"), Paged::PressKey);
        assert_eq!(
            r.feed(format!("\r{}\rthree\nOS10-1#", " ".repeat(8)).as_bytes()),
            Paged::Whole
        );
        assert_eq!(r.finish(), "one\ntwo\nthree");
    }
}
