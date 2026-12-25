//! The bytes a device sends, made into the text of a reply: the reading
//! scrapli does for a command (each chunk without its carriage returns and
//! terminal codes, the echo waited for, the reply read to the prompt, each
//! line's trailing blanks and the prompt taken off), and the reading where
//! replies page (each pager marker answered with a space as it arrives,
//! the marker and the wipe after it taken out). Pure functions over what arrived, so each rule is tested
//! without a device.

use std::ops::Range;
use std::sync::LazyLock;

use corelens_discover::cli::WholeChars;
use fancy_regex::Regex;

/// A terminal code, taken out of every chunk read: scrapli's pattern for
/// one, and the two forms it leaves in, a character set chosen (`ESC ( B`)
/// and a keypad mode (`ESC =`, `ESC >`), which a Linux shell draws around
/// its prompt: left in, a prompt that starts with one is not the prompt.
///
/// Only `ESC` starts a code. scrapli's pattern also starts one at the
/// bytes 0x9B and 0x9D, which in UTF-8 and GBK text are part of a
/// character: one taken out with the letter after it left a reply that no
/// longer read as text, and it was then read one character to the byte.
static TERMINAL_CODE: LazyLock<regex::bytes::Regex> = LazyLock::new(|| {
    regex::bytes::Regex::new(
        r"(?-u)\x1B(?:\s?(?:[78ME]|\]\d.*?\x07|\[.*?[@-~]|\[.*?[0-9;]m)|[()][0-9A-Za-z]|[=>])",
    )
    .expect("a fixed pattern")
});

/// A pager's marker where a reply stops for a key: IOS's and EOS's
/// ` --More-- `, `-- More --`, `--more--` as OS10 draws it, the ASA's
/// `<--- More --->`, Comware's and VRP's `  ---- More ----` with both its
/// spaces, FastIron's, ArubaOS's and ExtremeXOS's longer markers whole,
/// Junos's `---(more 40%)---`, AOS-CX's and AOS-S's `-- MORE --` with its
/// line of help, and the Cisco 300 series' line of keys. less's is
/// [`LESS`]; [`markers`] finds both.
///
/// A plain pattern, read in one pass however long the text: with a
/// look-behind in it, it was run by a backtracking engine that gives up
/// after a million steps, and a paged reply past a few hundred kilobytes
/// kept every marker from there on.
static MORE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r" {0,2}<?-{2,} ?[Mm]ore ?-{2,}>?(?:, next page: Space, next line: Return key, quit: Control-c| \(q\) quit \(u\) pageup \(/\) search \(n\) repeat)? ?|Press <SPACE> to continue or <Q> to quit: ?|---\(more(?: \d+%)?\)---|(?:-- MORE --, next page: Space, )?next line: Enter, quit: Control-C|(?:More: <space>, +)?Quit: q or CTRL\+Z, One line: <return> ?").expect("a fixed pattern")
});

/// less's marker, `lines 1-24`, where it ends the text. It is a marker
/// only at the start of a line, which [`markers`] checks.
static LESS: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"lines \d+-\d+ ?\z").expect("a fixed pattern"));

/// How many characters at the end of what arrived a marker is looked for in.
const MARKER_TAIL: usize = 80;

/// Every pager's marker in `text`, in order, as where it starts and ends.
fn markers(text: &str) -> Vec<Range<usize>> {
    let mut found: Vec<Range<usize>> = MORE.find_iter(text).map(|m| m.range()).collect();
    let after = found.last().map_or(0, |m| m.end);
    if let Some(m) = LESS.find_at(text, after) {
        let starts_a_line =
            m.start() > 0 && matches!(text.as_bytes()[m.start() - 1], b'\r' | b'\n');
        if starts_a_line {
            found.push(m.range());
        }
    }
    found
}

/// The last `n` characters of `text`, counted from its end: a long reply
/// is not walked from its start for every chunk.
fn last_chars(text: &str, n: usize) -> &str {
    match text.char_indices().rev().nth(n.saturating_sub(1)) {
        Some((at, _)) => &text[at..],
        None => text,
    }
}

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
        return TERMINAL_CODE.replace_all(&out, &b""[..]).into_owned();
    }
    out
}

/// The longest start of a terminal code held back for the next chunk. A
/// code is a few bytes; a window title (`ESC ] 0 ; ... BEL`) can be longer.
const HELD_MOST: usize = 64;

/// Where an unfinished terminal code starts at the end of `bytes` (carriage
/// returns already out), or `bytes.len()` when none does: an `ESC` that
/// [`TERMINAL_CODE`] could still read as a code once more bytes come.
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
    // A character set chosen, its letter not here yet.
    if matches!(rest, [b'(' | b')']) {
        return at;
    }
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
    let text = String::from_utf8_lossy(&arrived[arrived.len().saturating_sub(4 * MARKER_TAIL)..]);
    let tail = last_chars(&text, MARKER_TAIL);
    let Some(last) = markers(tail).pop() else {
        return false;
    };
    tail[last.end..]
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

/// A prompt that counts the commands typed in its session, in its parts:
/// the name, the count and the mark it ends in. ExtremeXOS draws `name.3 #`,
/// with a `* ` in front while the configuration is not saved.
fn counted(prompt: &str) -> Option<(&str, u64, &str)> {
    let prompt = prompt.trim();
    let bare = prompt.trim_start_matches(['*', ' ']);
    let mark = bare.get(bare.len().checked_sub(1)?..)?;
    let head = bare.strip_suffix(['#', '>'])?.trim_end();
    let (name, count) = head.rsplit_once('.')?;
    let count = count.parse().ok()?;
    (!name.is_empty()).then_some((name, count, mark))
}

/// Whether `line` is the session's own prompt `own` with more commands
/// counted in it.
pub fn counts_on(own: &str, line: &str) -> bool {
    match (counted(own), counted(line)) {
        (Some((a, was, x)), Some((b, now, y))) => a == b && x == y && now > was,
        _ => false,
    }
}

/// `own` as the device draws it once one more command was typed.
pub fn with_one_more_counted(own: &str) -> Option<String> {
    let (_, count, _) = counted(own)?;
    let at = own.rfind(&format!(".{count}"))? + 1;
    let after = at + count.to_string().len();
    Some(format!("{}{}{}", &own[..at], count + 1, &own[after..]))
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

/// The part of what arrived that the prompt a device draws at a line end
/// is looked for in: all of it while it is no longer than the search
/// window is deep (no line of it is cut), and the search window after.
fn prompt_window(arrived: &[u8]) -> String {
    if arrived.len() <= PROMPT_SEARCH_DEPTH {
        String::from_utf8_lossy(arrived).into_owned()
    } else {
        search_window(arrived)
    }
}

/// The prompt a device is waiting at: the last match of `pattern` at the
/// end of what arrived, with nothing after it but blanks on its own line,
/// as [`prompt_line`] gives it. A device that has drawn its prompt waits
/// on that line; a line shaped like a prompt that has ended (one of a
/// message of the day) is not it, whatever follows.
pub fn waiting_prompt(arrived: &[u8], pattern: &Regex) -> Option<String> {
    let window = prompt_window(arrived);
    let last = pattern.find_iter(&window).flatten().last()?;
    let line = prompt_line(last.as_str());
    // A pattern that ends in `\s*$` takes the line ends after it as well.
    let drawn = last.start() + last.as_str().trim_end().len();
    (nothing_drawn(&window[drawn..]) && !line.is_empty()).then_some(line)
}

/// Whether `rest`, what follows a prompt, leaves the prompt's line open
/// with nothing drawn after it: blanks, a bell or a backspace, but no line
/// end and no text.
fn nothing_drawn(rest: &str) -> bool {
    rest.chars()
        .all(|c| c != '\n' && (c.is_whitespace() || c.is_control()))
}

/// The last text shaped like a prompt in what arrived after its first
/// `searched` bytes, whatever follows it, as [`prompt_line`] gives it:
/// where [`waiting_prompt`] finds none, a prompt the device printed a
/// message or a line end after.
///
/// The search starts a search window's depth before `searched`, at the
/// start of a line, so a prompt the bytes searched before ended inside is
/// found whole. A caller that keeps what was found, and searches again
/// from where it stopped as more arrives, has searched all of it once:
/// however much the device prints after its prompt, the prompt is not
/// lost for having left the last thousand bytes.
pub fn last_prompt(arrived: &[u8], searched: usize, pattern: &Regex) -> Option<String> {
    let back = searched
        .min(arrived.len())
        .saturating_sub(PROMPT_SEARCH_DEPTH);
    let tail = &arrived[back..];
    // Cut inside a line, the part of it left would read as a line.
    let from = match tail.iter().position(|b| *b == b'\n') {
        Some(i) if back > 0 && i + 1 < tail.len() => i + 1,
        _ => 0,
    };
    let window = String::from_utf8_lossy(&tail[from..]);
    let last = pattern.find_iter(&*window).flatten().last()?;
    let line = prompt_line(last.as_str());
    (!line.is_empty()).then_some(line)
}

/// The line still open at the end of what arrived: what follows its last
/// line end, or all of it where no line has ended; its last thousand bytes
/// at most. A device that asks a question, or has drawn its prompt, waits
/// on this line; a line that has ended is text.
pub fn open_line(arrived: &[u8]) -> String {
    let open = arrived.rsplit(|b| *b == b'\n').next().unwrap_or_default();
    String::from_utf8_lossy(&open[open.len().saturating_sub(PROMPT_SEARCH_DEPTH)..]).into_owned()
}

/// Whether `line` is a prompt and no more: `pattern` matches in it, and
/// nothing but blanks follows the match.
pub fn is_prompt(line: &str, pattern: &Regex) -> bool {
    pattern
        .find_iter(line)
        .flatten()
        .last()
        .is_some_and(|m| !m.as_str().trim().is_empty() && nothing_drawn(&line[m.end()..]))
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

/// A reply read page by page, where paging cannot be turned off.
pub struct PagedReply<'a> {
    prompt: &'a Regex,
    /// The last line of the session's own prompt, where it is known.
    exact: Option<String>,
    /// The session's prompt before this command, where the device counts
    /// its commands in it: the same prompt with more counted ends the
    /// reply as well.
    counts_from: Option<String>,
    buf: String,
    /// How far into `buf` the markers have been taken out: the end of the
    /// last one. Only what came after it is searched for the next, so a
    /// long reply is not read from its start again at every page.
    searched: usize,
    /// The start of a character a chunk ended inside, held for the next.
    chars: WholeChars,
}

impl<'a> PagedReply<'a> {
    pub fn new(prompt: &'a Regex) -> Self {
        PagedReply {
            prompt,
            exact: None,
            counts_from: None,
            buf: String::new(),
            searched: 0,
            chars: WholeChars::default(),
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

    /// The same, where the device counts the commands of its session in its
    /// prompt, which was `own` before this one.
    pub fn counting_from(mut self, own: Option<&str>) -> Self {
        self.counts_from = own.map(str::to_string);
        self
    }

    /// The line the reply stands on: once it is whole, the prompt it ended
    /// on.
    pub fn ended_on(&self) -> String {
        self.last_line().trim().to_string()
    }

    fn last_line(&self) -> String {
        let trimmed = self.buf.trim_end_matches(['\r', '\n']);
        let last = trimmed.rsplit('\n').next().unwrap_or("");
        last.replace('\r', "")
    }

    /// Take a chunk (already read as scrapli reads one). A character of
    /// more than one byte that the chunk ends inside is read with the next.
    pub fn feed(&mut self, chunk: &[u8]) -> Paged {
        let text = self.chars.text(chunk);
        self.buf.push_str(&ANSI_BUT_ERASE.replace_all(&text, ""));
        if !markers(last_chars(&self.buf, MARKER_TAIL)).is_empty() {
            self.take_markers_out();
            return Paged::PressKey;
        }
        let last = self.last_line();
        if !found(self.prompt, &last) {
            return Paged::More;
        }
        let counted = |last: &str| {
            self.counts_from
                .as_deref()
                .is_some_and(|own| counts_on(own, last))
        };
        match &self.exact {
            Some(exact) if last.trim() != exact && !counted(&last) => {
                Paged::Settle(last.trim().to_string())
            }
            _ => Paged::Whole,
        }
    }

    /// Every marker since the last one taken out, replaced by its width
    /// between NULs, for [`PagedReply::finish`] to take out with its wipe.
    fn take_markers_out(&mut self) {
        let rest = self.buf.split_off(self.searched);
        let mut last = 0;
        for marker in markers(&rest) {
            self.buf.push_str(&rest[last..marker.start]);
            let width = rest[marker.clone()].chars().count();
            self.buf.push_str(&format!("\x00{width}\x00"));
            last = marker.end;
            self.searched = self.buf.len();
        }
        self.buf.push_str(&rest[last..]);
    }

    /// How much has arrived, for the bound on a reply's size.
    pub fn arrived(&self) -> usize {
        self.buf.len()
    }

    /// The reply: markers and their wipes out, terminal codes out, the
    /// echo's line end before it and the prompt after it gone.
    pub fn finish(mut self) -> String {
        // The start of a character that never came whole is kept as it is read alone.
        let held = self.chars.take_held();
        self.buf.push_str(&String::from_utf8_lossy(&held));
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

    /// A paged reply that knows its prompt waits on any other line shaped
    /// like one, and is whole at once on its own.
    #[test]
    fn a_prompt_that_counts_is_the_same_prompt_with_more_counted() {
        assert!(counts_on("ACC-1.3 #", "ACC-1.4 #"));
        assert!(counts_on("* ACC-1.3 #", "ACC-1.5 #"));
        // Another name, another level, an earlier count, no count.
        assert!(!counts_on("ACC-1.3 #", "ACC-2.4 #"));
        assert!(!counts_on("ACC-1.3 #", "ACC-1.4 >"));
        assert!(!counts_on("ACC-1.3 #", "ACC-1.3 #"));
        assert!(!counts_on("ACC-1#", "ACC-1#"));
        assert_eq!(
            with_one_more_counted("* ACC.3.9 #").as_deref(),
            Some("* ACC.3.10 #")
        );
        assert_eq!(with_one_more_counted("ACC-1#"), None);
    }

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

    /// less's marker is one only where it starts a line and ends what
    /// arrived, in a reply's last characters as in a paged reply.
    #[test]
    fn less_s_marker_counts_only_where_it_starts_a_line() {
        assert!(at_marker(b"one\nlines 1-24 "));
        assert!(at_marker(b"one\r\nlines 25-48"));
        assert!(!at_marker(b"all lines 1-24 "));
        assert!(!at_marker(b"lines 1-24 "));
        assert!(!at_marker(b"one\nlines 1-24 of 80\n"));
    }

    /// A reply of more than a megabyte read page by page (a firewall's
    /// whole configuration, where paging cannot be turned off) loses every
    /// marker and every wipe, the last as the first. Found by a
    /// backtracking pattern over the whole reply at every page, the
    /// markers were no longer found once the reply passed that engine's
    /// limit of steps, and every one from there on stayed in the text.
    #[test]
    fn a_long_paged_reply_loses_every_marker() {
        let p = ios_prompt();
        let mut r = PagedReply::new(&p);
        let wipe = format!(
            "{}{}{}",
            "\x08".repeat(10),
            " ".repeat(10),
            "\x08".repeat(10)
        );
        let pages = 1500;
        let mut want: Vec<String> = Vec::new();
        for page in 0..pages {
            let mut chunk = if page == 0 {
                String::from("\n")
            } else {
                wipe.clone()
            };
            for row in 0..20 {
                let line = format!(
                    "set comment \"page {page:04} row {row:02} {}\"",
                    "x".repeat(24)
                );
                chunk.push_str(&line);
                chunk.push('\n');
                want.push(line);
            }
            let last = page + 1 == pages;
            chunk.push_str(if last { "SW1#" } else { " --More-- " });
            let next = r.feed(chunk.as_bytes());
            let wanted = if last { Paged::Whole } else { Paged::PressKey };
            assert_eq!(next, wanted, "page {page}");
        }
        let out = r.finish();
        assert!(out.len() > 1_000_000, "{} bytes", out.len());
        assert!(!out.contains("More"), "a marker is left in the reply");
        assert!(
            !out.contains(['\x08', '\x00']),
            "a wipe is left in the reply"
        );
        assert_eq!(out.lines().count(), want.len());
        assert!(
            out == want.join("\n"),
            "the reply is not its lines, in order"
        );
    }

    /// A marker that arrives in two pieces, after text that followed the
    /// marker before it, is still found whole: the search for the next
    /// marker starts where the last one was taken out, not where the last
    /// chunk ended.
    #[test]
    fn a_marker_cut_between_two_chunks_is_found_after_an_earlier_one() {
        let p = ios_prompt();
        let mut r = PagedReply::new(&p);
        let wipe = |n: usize| format!("{}{}{}", "\x08".repeat(n), " ".repeat(n), "\x08".repeat(n));
        assert_eq!(r.feed(b"\none\n --More-- "), Paged::PressKey);
        assert_eq!(
            r.feed(format!("{}two\n -", wipe(10)).as_bytes()),
            Paged::More
        );
        assert_eq!(r.feed(b"- More -- "), Paged::PressKey);
        assert_eq!(
            r.feed(format!("{}three\nSW1#", wipe(12)).as_bytes()),
            Paged::Whole
        );
        assert_eq!(r.finish(), "one\ntwo\nthree");
    }

    /// A character of more than one byte that the end of a chunk cuts in
    /// two is read whole with the next chunk, wherever the cut falls: read
    /// a chunk at a time, each half became a broken character of its own.
    #[test]
    fn a_character_cut_between_two_chunks_of_a_paged_reply_is_read_whole() {
        let p = ios_prompt();
        let line = "description caf\u{e9} c\u{f4}t\u{e9} \u{20ac}5 \u{10348}";
        let bytes = format!("\n{line}\nSW1#").into_bytes();
        for cut in 1..bytes.len() {
            let mut r = PagedReply::new(&p);
            r.feed(&bytes[..cut]);
            assert_eq!(r.feed(&bytes[cut..]), Paged::Whole, "cut at {cut}");
            assert_eq!(r.finish(), line, "cut at {cut}");
        }
        // One that never comes whole is kept as it is read alone, not dropped.
        let mut r = PagedReply::new(&p);
        assert_eq!(r.feed(b"\nname caf\xc3"), Paged::More);
        assert_eq!(r.finish(), "name caf\u{fffd}");
    }

    /// Only `ESC` starts a terminal code. The bytes 0x9B and 0x9D are part
    /// of a character in UTF-8 text (the second byte of `\u{15b}` and of
    /// `\u{11d}`): taken for the start of a code wherever a letter that
    /// could end one followed, they left text that was no longer UTF-8.
    #[test]
    fn only_esc_starts_a_terminal_code() {
        let line = "\x1b[1mopis: wej\u{15b}Eie 7 \u{11d}Mo\u{15b}[0m\x1b[0m\n";
        assert_eq!(
            String::from_utf8(chunk(line.as_bytes())).expect("still UTF-8"),
            "opis: wej\u{15b}Eie 7 \u{11d}Mo\u{15b}[0m\n"
        );
    }

    /// A character set chosen (`ESC ( B`) and a keypad mode (`ESC =`,
    /// `ESC >`), which a Linux shell draws around its prompt, are taken
    /// out, and whole where the end of a packet cuts one in two.
    #[test]
    fn a_character_set_and_a_keypad_mode_are_taken_out() {
        assert_eq!(chunk(b"\x1b(B\x1b[msim@leaf-1:~$ \x1b="), b"sim@leaf-1:~$ ");
        assert_eq!(chunk(b"\x1b>\x1b)0core-1# "), b"core-1# ");
        // A bracket or a sign that no `ESC` comes before is text.
        assert_eq!(chunk(b"\x1b[mPort (B) => up"), b"Port (B) => up");
        for (a, b) in [
            (&b"\x1b("[..], &b"Bsim@leaf-1:~$ "[..]),
            (b"\x1b", b"(Bsim@leaf-1:~$ "),
            (b"\x1b", b"=sim@leaf-1:~$ "),
            (b"sim@leaf-1:~$ \x1b", b">"),
        ] {
            let mut c = Cleaner::default();
            let mut out = c.feed(a);
            out.extend(c.feed(b));
            assert_eq!(
                String::from_utf8_lossy(&out),
                "sim@leaf-1:~$ ",
                "{a:?} + {b:?}"
            );
        }
    }

    /// The line a device waits on is the one still open: a line that has
    /// ended is text, whatever it says.
    #[test]
    fn the_open_line_is_what_follows_the_last_line_end() {
        assert_eq!(open_line(b"notice\nUser: "), "User: ");
        assert_eq!(open_line(b"a notice to every User: read it\n"), "");
        assert_eq!(open_line(b"SW1#"), "SW1#");
        assert_eq!(open_line(b""), "");
    }

    /// A line is a prompt only where nothing follows the prompt on it, for
    /// a pattern anchored to its line and for one that is not.
    #[test]
    fn a_line_is_a_prompt_only_with_nothing_after_the_prompt() {
        let loose = Regex::new(r"(?mi)[\w_-]+ (\([\w-]+\) )?[$#]").unwrap();
        assert!(is_prompt("FGT-1 # ", &loose));
        assert!(is_prompt("FGT-1 (root) # ", &loose));
        assert!(!is_prompt("Asset tag # 12 of the lab", &loose));
        assert!(!is_prompt("", &loose));
        assert!(is_prompt("SW1#", &ios_prompt()));
        assert!(!is_prompt("SW1# %SYS-5: up", &ios_prompt()));
    }

    /// The last line shaped like a prompt is found with a message after
    /// it, where the prompt a device waits at is not; and in the first
    /// line of a short read, which the search window of a reply leaves out.
    #[test]
    fn the_last_prompt_shaped_line_is_found_with_text_after_it() {
        let p = ios_prompt();
        let arrived = b"\ncore-1#\nSW1#\n%SYS-5-CONFIG_I: Configured from console\n";
        assert_eq!(last_prompt(arrived, 0, &p).as_deref(), Some("SW1#"));
        assert_eq!(waiting_prompt(arrived, &p), None);
        assert_eq!(last_prompt(b"\nno prompt here\n", 0, &p), None);
        assert_eq!(
            last_prompt(b"SW1#\n%SYS-5-CONFIG_I: Configured\n", 0, &p).as_deref(),
            Some("SW1#")
        );
    }

    /// A prompt is found however much the device printed after it in the
    /// same read: all that arrived is searched, not its last thousand
    /// bytes. Searched again as more arrives, only what is new is, from a
    /// line's start a window's depth back, so a prompt a read ended inside
    /// is still found whole and a line cut by that start is not read as one.
    #[test]
    fn the_last_prompt_shaped_line_is_found_however_much_follows_it() {
        let p = ios_prompt();
        let log = "%LINK-3-UPDOWN: Interface GigabitEthernet1/0/1, changed state to up\n";
        let mut arrived = b"\nSW1#\n".to_vec();
        arrived.extend(log.repeat(40).as_bytes());
        assert!(arrived.len() > 2 * PROMPT_SEARCH_DEPTH);
        assert_eq!(last_prompt(&arrived, 0, &p).as_deref(), Some("SW1#"));
        // Nothing new, and the prompt more than a window back: it is for
        // the caller to have kept.
        assert_eq!(last_prompt(&arrived, arrived.len(), &p), None);

        // The prompt cut by the end of a read, far into what arrived.
        let mut arrived = log.repeat(30).into_bytes();
        arrived.extend(b"SW");
        let searched = arrived.len();
        assert_eq!(last_prompt(&arrived, 0, &p), None);
        arrived.extend(b"1#\n%SYS-5-CONFIG_I: Configured from console\n");
        assert_eq!(last_prompt(&arrived, searched, &p).as_deref(), Some("SW1#"));

        // The search does not start inside a line: the end of a line cut
        // there, shaped like a prompt, is not one.
        let mut arrived = b"interface description to core-9#\n".to_vec();
        let cut = arrived.len() - "core-9#\n".len();
        arrived.extend(log.repeat(20).as_bytes());
        let searched = cut + PROMPT_SEARCH_DEPTH;
        assert!(searched < arrived.len());
        assert_eq!(last_prompt(&arrived, searched, &p), None);
    }

    /// The prompt a device waits at is the last one, on the line still
    /// open: a line shaped like a prompt that has ended is a line of text,
    /// and so is every such line before the last.
    #[test]
    fn the_prompt_a_device_waits_at_is_on_the_open_line() {
        let p = ios_prompt();
        assert_eq!(waiting_prompt(b"\nSW1#", &p).as_deref(), Some("SW1#"));
        assert_eq!(waiting_prompt(b"SW1# ", &p).as_deref(), Some("SW1#"));
        let loose = Regex::new(r"(?mi)[\w_-]+ (\([\w-]+\) )?[$#]").unwrap();
        // A bell after the prompt is not text.
        assert_eq!(
            waiting_prompt(b"\nFGT-1 # \x07", &loose).as_deref(),
            Some("FGT-1 #")
        );
        assert_eq!(
            waiting_prompt(b"\nAsset tag # 12\nFGT-1 # ", &loose).as_deref(),
            Some("FGT-1 #")
        );
        assert_eq!(waiting_prompt(b"\nFGT-1 # get system status", &loose), None);
        assert_eq!(
            waiting_prompt(b"\nlab-core-1#\nAuthorised users only\nedge-9>", &p).as_deref(),
            Some("edge-9>")
        );
        // The same line with its line end drawn is one of the notice.
        assert_eq!(waiting_prompt(b"\nlab-core-1#\n", &p), None);
        assert_eq!(waiting_prompt(b"\nlab-core-1#\n\n", &p), None);
        assert_eq!(waiting_prompt(b"\nlab-core-1#\nAuthorised", &p), None);
        // A context line above the prompt comes with it.
        let junos = Regex::new(r"(?mi)(^\{\w+(:\d+)?\}\n)?^[\w\-@()/:.]{1,63}[>#%]\s?$").unwrap();
        assert_eq!(
            waiting_prompt(b"\n{master:0}\nsim@lab-j1> ", &junos).as_deref(),
            Some("{master:0}\nsim@lab-j1>")
        );
    }
}
