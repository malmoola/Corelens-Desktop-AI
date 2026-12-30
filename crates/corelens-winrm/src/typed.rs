//! A PowerShell session a person types into, for a terminal's window.
//!
//! The remote shell has no console: it takes whole lines on standard
//! input and writes what PowerShell writes. What was checked against a
//! server with `examples/try_shell.rs`: PowerShell writes its prompt,
//! writes each line back once it has read it, asks for more of a
//! statement that is not finished with `>> ` and runs it at an empty
//! line; Ctrl+C sent as the shell's signal stops what runs and does
//! nothing at an idle prompt; a read is held about half a second by the
//! server however short a wait is asked for.
//!
//! So the line is edited here ([`Keys`]): what is typed is shown at once
//! and goes to the server when Enter is pressed. The server then writes
//! the same line back, which is taken out of what is shown
//! ([`Echoes`]), since the window already holds it.

use std::collections::VecDeque;
use std::time::Duration;

use tokio::sync::mpsc;

use crate::{Shell, WinRmError};

/// How long the server may hold one read. It holds none for less.
const HEAR: Duration = Duration::from_millis(500);
/// A read answered sooner than this with nothing is not repeated at once.
const QUICK: Duration = Duration::from_millis(100);
/// The lines kept for the up and down arrows.
const HISTORY: usize = 200;
/// The longest line taken; more of it is not shown and not sent.
const LINE_MAX: usize = 16 * 1024;
/// The lines sent whose writing back is still looked for.
const ECHOES: usize = 64;

/// What the keys amount to once a line is complete.
#[derive(Debug, PartialEq, Eq)]
pub enum Asked {
    /// A line, without its end.
    Line(String),
    /// Ctrl+C.
    Interrupt,
}

#[derive(Default)]
enum Esc {
    #[default]
    None,
    /// After ESC.
    Began,
    /// Inside `ESC [` or `ESC O`, until its last byte.
    Sequence(Vec<u8>),
}

/// The line being typed, edited as a terminal's keys ask.
#[derive(Default)]
pub struct Keys {
    line: Vec<char>,
    history: Vec<String>,
    /// Which line of the history is shown; its length for the new one.
    at: usize,
    /// Bytes of a letter that has not arrived whole.
    partial: Vec<u8>,
    esc: Esc,
    /// A carriage return ended the last line, so a line feed straight
    /// after it is the same key.
    after_return: bool,
}

impl Keys {
    /// Takes what was typed. `show` is given what the window is to show
    /// for it; the answer is what the server is to be asked.
    pub fn typed(&mut self, bytes: &[u8], show: &mut Vec<u8>) -> Vec<Asked> {
        let mut asked = Vec::new();
        self.partial.extend_from_slice(bytes);
        let all = std::mem::take(&mut self.partial);
        let mut rest: &[u8] = &all;
        while !rest.is_empty() {
            match std::str::from_utf8(rest) {
                Ok(text) => {
                    for c in text.chars() {
                        self.key(c, show, &mut asked);
                    }
                    rest = &[];
                }
                Err(e) => {
                    let (good, bad) = rest.split_at(e.valid_up_to());
                    // Valid as far as it was checked.
                    for c in String::from_utf8_lossy(good).chars() {
                        self.key(c, show, &mut asked);
                    }
                    match e.error_len() {
                        // Bytes that are no letter are left out.
                        Some(n) => rest = &bad[n..],
                        // The rest of this letter is still to come.
                        None => {
                            self.partial = bad.to_vec();
                            rest = &[];
                        }
                    }
                }
            }
        }
        asked
    }

    fn erase(&mut self, show: &mut Vec<u8>) {
        for _ in 0..self.line.len() {
            show.extend_from_slice(b"\x08 \x08");
        }
        self.line.clear();
    }

    fn put(&mut self, text: &str, show: &mut Vec<u8>) {
        self.erase(show);
        self.line = text.chars().collect();
        show.extend_from_slice(text.as_bytes());
    }

    fn key(&mut self, c: char, show: &mut Vec<u8>, asked: &mut Vec<Asked>) {
        match std::mem::take(&mut self.esc) {
            Esc::Began => {
                if c == '[' || c == 'O' {
                    self.esc = Esc::Sequence(Vec::new());
                }
                return;
            }
            Esc::Sequence(mut held) => {
                if ('\u{40}'..='\u{7e}').contains(&c) {
                    if held.is_empty() {
                        self.arrow(c, show);
                    }
                } else if held.len() < 16 {
                    held.push(c as u8);
                    self.esc = Esc::Sequence(held);
                }
                return;
            }
            Esc::None => {}
        }
        let after_return = std::mem::take(&mut self.after_return);
        match c {
            '\u{1b}' => self.esc = Esc::Began,
            '\n' if after_return => {}
            '\r' | '\n' => {
                self.after_return = c == '\r';
                let line: String = self.line.drain(..).collect();
                show.extend_from_slice(b"\r\n");
                if !line.trim().is_empty() && self.history.last() != Some(&line) {
                    if self.history.len() == HISTORY {
                        self.history.remove(0);
                    }
                    self.history.push(line.clone());
                }
                self.at = self.history.len();
                asked.push(Asked::Line(line));
            }
            // Ctrl+C: the line being typed is given up, and what runs on
            // the server is asked to stop.
            '\u{3}' => {
                self.line.clear();
                self.at = self.history.len();
                show.extend_from_slice(b"^C\r\n");
                asked.push(Asked::Interrupt);
            }
            // Backspace, as either of the two bytes a terminal sends.
            '\u{7f}' | '\u{8}' => {
                if self.line.pop().is_some() {
                    show.extend_from_slice(b"\x08 \x08");
                }
            }
            // Ctrl+U: the whole line.
            '\u{15}' => self.erase(show),
            c if c.is_control() => {}
            c => {
                if self.line.len() < LINE_MAX {
                    self.line.push(c);
                    let mut b = [0; 4];
                    show.extend_from_slice(c.encode_utf8(&mut b).as_bytes());
                }
            }
        }
    }

    /// Up and down walk the lines sent before; the others do nothing,
    /// since the line is edited at its end only.
    fn arrow(&mut self, c: char, show: &mut Vec<u8>) {
        match c {
            'A' if self.at > 0 => {
                self.at -= 1;
                let line = self.history[self.at].clone();
                self.put(&line, show);
            }
            'B' if self.at < self.history.len() => {
                self.at += 1;
                let line = self.history.get(self.at).cloned().unwrap_or_default();
                self.put(&line, show);
            }
            _ => {}
        }
    }
}

/// The lines sent, each of which PowerShell writes back once it has read
/// it: after a prompt, or first in what it writes.
#[derive(Default)]
pub struct Echoes(VecDeque<Vec<u8>>);

impl Echoes {
    pub fn sent(&mut self, line: &str) {
        if self.0.len() == ECHOES {
            self.0.pop_front();
        }
        self.0.push_back(format!("{line}\r\n").into_bytes());
    }

    /// `out` without the lines written back that are found in it, in the
    /// order they were sent. One that is not found is shown twice, which
    /// harms nothing.
    pub fn without(&mut self, out: &[u8]) -> Vec<u8> {
        let mut shown = Vec::with_capacity(out.len());
        let mut from = 0;
        while let Some(next) = self.0.front() {
            let found = (from..=out.len().saturating_sub(next.len()))
                .find(|&i| out[i..].starts_with(next) && (i == 0 || out[..i].ends_with(b"> ")));
            let Some(i) = found.filter(|_| out.len() >= next.len()) else {
                break;
            };
            shown.extend_from_slice(&out[from..i]);
            from = i + next.len();
            self.0.pop_front();
        }
        shown.extend_from_slice(&out[from..]);
        shown
    }
}

/// A PowerShell session held open for a window: [`Typed::send`] takes the
/// keys, [`Typed::read`] gives what the window shows.
pub struct Typed {
    keys: Keys,
    ask: mpsc::UnboundedSender<Asked>,
    /// What the window shows, and `None` once the session has ended.
    show: mpsc::UnboundedSender<Option<Vec<u8>>>,
    shown: mpsc::UnboundedReceiver<Option<Vec<u8>>>,
    ended: bool,
    task: tokio::task::JoinHandle<Shell>,
    stop: mpsc::Sender<()>,
    secure: bool,
}

/// What is shown in the session's own voice, apart from PowerShell's.
fn note(text: &str) -> Vec<u8> {
    format!("\r\n\x1b[2m{text}\x1b[0m\r\n").into_bytes()
}

/// PowerShell's error text, in red as its own console shows it.
fn red(err: &[u8]) -> Vec<u8> {
    let mut out = b"\x1b[31m".to_vec();
    out.extend_from_slice(err);
    out.extend_from_slice(b"\x1b[0m");
    out
}

impl Typed {
    /// Takes the shell over and starts hearing it.
    pub fn start(mut shell: Shell) -> Typed {
        let (ask, mut asked) = mpsc::unbounded_channel::<Asked>();
        let (show, shown) = mpsc::unbounded_channel::<Option<Vec<u8>>>();
        let (stop, mut stopped) = mpsc::channel::<()>(1);
        let secure = shell.secure();
        let say = show.clone();
        let task = tokio::spawn(async move {
            let mut echoes = Echoes::default();
            let why = 'run: loop {
                // One thing at a time on the session's one connection:
                // what was asked first, then what PowerShell wrote.
                loop {
                    let did = match asked.try_recv() {
                        Ok(Asked::Line(line)) => {
                            echoes.sent(&line);
                            shell.send(format!("{line}\r\n").as_bytes()).await
                        }
                        Ok(Asked::Interrupt) => shell.interrupt().await,
                        Err(mpsc::error::TryRecvError::Empty) => break,
                        Err(mpsc::error::TryRecvError::Disconnected) => break 'run None,
                    };
                    if let Err(e) = did {
                        break 'run Some(e);
                    }
                }
                if stopped.try_recv().is_ok() {
                    break None;
                }
                let asked_at = tokio::time::Instant::now();
                match shell.hear(HEAR).await {
                    Ok(heard) => {
                        let quiet = heard.err.is_empty() && heard.out.is_empty();
                        if !heard.err.is_empty() {
                            let _ = say.send(Some(red(&heard.err)));
                        }
                        let out = echoes.without(&heard.out);
                        if !out.is_empty() {
                            let _ = say.send(Some(out));
                        }
                        if let Some(code) = heard.ended {
                            let _ = say
                                .send(Some(note(&format!("PowerShell ended (exit code {code})."))));
                            break None;
                        }
                        // A server that holds no read open is not asked
                        // again at once.
                        if quiet && asked_at.elapsed() < QUICK {
                            tokio::time::sleep(QUICK).await;
                        }
                    }
                    Err(e) => break Some(e),
                }
            };
            if let Some(e) = why {
                let _ = say.send(Some(note(&ended_by(&e))));
            }
            let _ = say.send(None);
            shell
        });
        Typed {
            keys: Keys::default(),
            ask,
            show,
            shown,
            ended: false,
            task,
            stop,
            secure,
        }
    }

    /// Whether the session is inside TLS.
    pub fn secure(&self) -> bool {
        self.secure
    }

    /// Shows `text` in the window in the session's own voice.
    pub fn say(&self, text: &str) {
        let _ = self.show.send(Some(note(text)));
    }

    /// What the window shows next; nothing more once the session ended.
    pub async fn read(&mut self) -> Option<Vec<u8>> {
        if self.ended {
            return None;
        }
        match self.shown.recv().await {
            Some(Some(bytes)) => Some(bytes),
            _ => {
                self.ended = true;
                None
            }
        }
    }

    /// Keys from the window. They are shown at once; a line goes to the
    /// server when it is complete.
    pub fn send(&mut self, bytes: &[u8]) {
        let mut show = Vec::new();
        for asked in self.keys.typed(bytes, &mut show) {
            let _ = self.ask.send(asked);
        }
        if !show.is_empty() {
            let _ = self.show.send(Some(show));
        }
    }

    /// Ends PowerShell on the server and the shell it ran in.
    pub async fn close(self) {
        let _ = self.stop.try_send(());
        // At most one read is under way, which the server ends by itself.
        // Where it does not end in time, its connection goes with it and
        // the server ends a shell nobody reads.
        if let Ok(Ok(shell)) = tokio::time::timeout(HEAR * 6, self.task).await {
            shell.close().await;
        }
    }
}

/// Why the session ended, where the connection did it.
fn ended_by(e: &WinRmError) -> String {
    format!("The session ended: {e}.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(keys: &mut Keys, bytes: &[u8]) -> (String, Vec<Asked>) {
        let mut show = Vec::new();
        let asked = keys.typed(bytes, &mut show);
        (String::from_utf8(show).unwrap(), asked)
    }

    #[test]
    fn a_line_is_shown_as_it_is_typed_and_sent_at_enter() {
        let mut k = Keys::default();
        assert_eq!(typed(&mut k, b"Get-Da"), ("Get-Da".into(), vec![]));
        assert_eq!(
            typed(&mut k, b"te\r"),
            ("te\r\n".into(), vec![Asked::Line("Get-Date".into())])
        );
        // An empty line is a line: it is what runs a statement that
        // spans several.
        assert_eq!(
            typed(&mut k, b"\r"),
            ("\r\n".into(), vec![Asked::Line(String::new())])
        );
    }

    #[test]
    fn backspace_and_ctrl_u_take_back_what_was_typed() {
        let mut k = Keys::default();
        assert_eq!(typed(&mut k, b"ab\x7f").0, "ab\x08 \x08");
        // Nothing left to take: nothing is shown.
        assert_eq!(typed(&mut k, b"\x7f\x7f").0, "\x08 \x08");
        assert_eq!(
            typed(&mut k, b"xyz\x15").0,
            "xyz\x08 \x08\x08 \x08\x08 \x08"
        );
        assert_eq!(typed(&mut k, b"ok\r").1, vec![Asked::Line("ok".into())]);
    }

    #[test]
    fn what_is_pasted_goes_a_line_at_a_time_whatever_ends_its_lines() {
        let mut k = Keys::default();
        let (_, asked) = typed(&mut k, b"one\r\ntwo\nthree\rfour");
        assert_eq!(
            asked,
            vec![
                Asked::Line("one".into()),
                Asked::Line("two".into()),
                Asked::Line("three".into())
            ]
        );
        assert_eq!(typed(&mut k, b"\r").1, vec![Asked::Line("four".into())]);
    }

    #[test]
    fn ctrl_c_gives_the_line_up_and_asks_the_server_to_stop() {
        let mut k = Keys::default();
        let (shown, asked) = typed(&mut k, b"half\x03");
        assert_eq!(shown, "half^C\r\n");
        assert_eq!(asked, vec![Asked::Interrupt]);
        assert_eq!(typed(&mut k, b"\r").1, vec![Asked::Line(String::new())]);
    }

    #[test]
    fn the_arrows_walk_the_lines_sent_before() {
        let mut k = Keys::default();
        typed(&mut k, b"first\rsecond\r");
        assert_eq!(typed(&mut k, b"\x1b[A").0, "second");
        let (shown, _) = typed(&mut k, b"\x1b[A");
        assert!(shown.ends_with("first"), "{shown:?}");
        // Down past the last one is the empty new line again.
        typed(&mut k, b"\x1b[B");
        let (shown, _) = typed(&mut k, b"\x1bOB");
        assert_eq!(shown, "\x08 \x08".repeat(6));
        // Left, right, and a longer sequence change nothing and show
        // nothing.
        assert_eq!(typed(&mut k, b"ab\x1b[D\x1b[C\x1b[200~").0, "ab");
        assert_eq!(typed(&mut k, b"\r").1, vec![Asked::Line("ab".into())]);
    }

    #[test]
    fn a_letter_that_arrives_in_two_pieces_is_one_letter() {
        let mut k = Keys::default();
        let e = "\u{e9}".as_bytes();
        assert_eq!(typed(&mut k, &e[..1]), (String::new(), vec![]));
        assert_eq!(typed(&mut k, &e[1..]).0, "\u{e9}");
        // Bytes that are no letter are left out.
        assert_eq!(
            typed(&mut k, b"a\xffb\r").1,
            vec![Asked::Line("\u{e9}ab".into())]
        );
    }

    #[test]
    fn a_line_written_back_is_taken_out_once() {
        let mut e = Echoes::default();
        e.sent("hostname");
        assert_eq!(
            e.without(b"hostname\r\nSRV1\r\nPS C:\\> "),
            b"SRV1\r\nPS C:\\> "
        );
        // Nothing is looked for any more: the same text is output now.
        assert_eq!(e.without(b"hostname\r\n"), b"hostname\r\n");
    }

    #[test]
    fn lines_typed_ahead_are_found_after_the_prompts_they_follow() {
        let mut e = Echoes::default();
        e.sent("first");
        e.sent("second");
        assert_eq!(
            e.without(b"first\r\none\r\nPS C:\\> second\r\ntwo\r\nPS C:\\> "),
            b"one\r\nPS C:\\> two\r\nPS C:\\> "
        );
    }

    #[test]
    fn output_that_only_holds_the_same_words_is_left_alone() {
        let mut e = Echoes::default();
        e.sent("dir");
        // Not after a prompt and not first: it is output.
        assert_eq!(e.without(b"x\r\ndir\r\n"), b"x\r\ndir\r\n");
        // The line itself, when it comes.
        assert_eq!(e.without(b"dir\r\nPS C:\\> "), b"PS C:\\> ");
        // A statement over several lines: each after `>> `.
        e.sent("}");
        e.sent("");
        assert_eq!(e.without(b"}\r\n>> "), b">> ");
        assert_eq!(
            e.without(b"\r\ninside\r\nPS C:\\> "),
            b"inside\r\nPS C:\\> "
        );
    }

    use crate::fake::{Fake, Says};
    use crate::{Session, Transport};

    const LOGIN: &str = "EXAMPLE\\reader";
    const WORD: &str = "not-a-real-password";

    async fn open(server: &Fake) -> Typed {
        let s = Session::connect("127.0.0.1", server.port, &Transport::Http, LOGIN, WORD)
            .await
            .unwrap();
        Typed::start(s.shell().await.unwrap())
    }

    /// What the window was shown until `until` was in it.
    async fn shown_until(t: &mut Typed, until: &str) -> String {
        let mut all = String::new();
        let within = tokio::time::timeout(Duration::from_secs(10), async {
            while !all.contains(until) {
                match t.read().await {
                    Some(b) => all.push_str(&String::from_utf8_lossy(&b)),
                    None => break,
                }
            }
        });
        within.await.expect("the window was shown it in time");
        all
    }

    #[tokio::test]
    async fn a_line_typed_is_run_and_shown_once() {
        let server = Fake::http(LOGIN, WORD, Says::ok("")).await;
        let mut t = open(&server).await;
        assert_eq!(shown_until(&mut t, "> ").await, "PS C:\\> ");
        t.send(b"hostname\r");
        let shown = shown_until(&mut t, "ran: hostname\r\nPS C:\\> ").await;
        // Typed once, shown once: the server's writing back is taken out.
        assert_eq!(shown, "hostname\r\nran: hostname\r\nPS C:\\> ");
        assert_eq!(server.seen().typed, ["hostname"]);
        // PowerShell was started by its fixed words, with no script.
        assert_eq!(server.seen().command_lines, ["-NoLogo -NoProfile"]);
        // Closing it ends the shell on the server.
        assert_eq!(server.seen().deleted, 0);
        t.close().await;
        assert_eq!(server.seen().deleted, 1);
    }

    #[tokio::test]
    async fn ctrl_c_reaches_the_server_and_exit_ends_the_session() {
        let server = Fake::http(LOGIN, WORD, Says::ok("")).await;
        let mut t = open(&server).await;
        shown_until(&mut t, "> ").await;
        t.send(b"\x03");
        t.send(b"exit\r");
        let shown = shown_until(&mut t, "PowerShell ended (exit code 0).").await;
        assert!(shown.starts_with("^C\r\nexit\r\n"), "{shown:?}");
        assert_eq!(server.seen().interrupts, 1);
        // Nothing more is shown, and reading again does not wait.
        while t.read().await.is_some() {}
        assert_eq!(t.read().await, None);
        t.close().await;
    }
}
