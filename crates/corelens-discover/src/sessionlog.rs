//! Turning a terminal stream into a file worth reading.
//!
//! A session log is asked for so that what happened on a device can be read
//! back, diffed against a backup, or attached to a change record. What comes
//! off the wire is not that: it is a terminal stream, full of escape sequences
//! the device uses to colour, move the cursor and redraw a line while it is
//! being typed. Written to a file verbatim it is unreadable in an editor and
//! useless to `diff`.
//!
//! So the log is the text with the control sequences taken out. The terminal
//! on screen still gets every byte — this only shapes what is written down.
//!
//! **It is stateful on purpose.** A chunk off the network can end anywhere,
//! including halfway through an escape sequence, so what is in hand at the end
//! of one chunk has to be remembered for the next. Written as a struct with a
//! tiny state machine rather than a regular expression over a whole buffer,
//! which is what makes it correct at chunk boundaries and testable at them.
//!
//! **A line is written when it is finished.** What is typed arrives a
//! keystroke at a time and a page arrives a page at a time, so a backspace, a
//! pager erasing its own prompt and a line drawn again nearly always arrive in
//! a later chunk than what they change. The line still being written is
//! therefore kept here, where they can reach it, and handed over at its line
//! ending; [`SessionLog::finish`] hands over what is left when the log stops.

/// Where the machine is between bytes of a sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Ordinary text.
    Text,
    /// An `ESC` was seen; the next byte says what kind of sequence it is.
    Escape,
    /// Inside `ESC [ … final`, a control sequence — colour, cursor moves.
    Csi,
    /// Inside `ESC ] … BEL` or `ESC ] … ESC \`, usually the window title.
    Osc,
    /// Inside an OSC and an `ESC` has been seen: a `\` ends it.
    OscEscape,
    /// Inside a two-byte sequence whose second byte is a character set, e.g.
    /// `ESC ( B`.
    Charset,
}

/// Strips terminal control sequences from a byte stream, chunk by chunk.
#[derive(Debug, Default)]
pub struct SessionLog {
    state: Option<State>,
    /// A `\r` is held back until the next byte is known: `\r\n` is a line
    /// ending and becomes one `\n`, while a bare `\r` is a device redrawing
    /// the line it is on and there is nothing worth keeping before it.
    pending_cr: bool,
    /// The line still being written: nothing of it has been handed over, so
    /// a backspace or a redraw in a later chunk can still change it.
    line: Vec<u8>,
}

/// A line with no ending is handed over once it is this long, so output that
/// never ends a line is not kept in memory for as long as the session lasts.
const LONGEST_HELD: usize = 64 * 1024;

impl SessionLog {
    pub fn new() -> Self {
        Self {
            state: Some(State::Text),
            pending_cr: false,
            line: Vec::new(),
        }
    }

    /// The lines one chunk finished, as text. What is left mid-sequence or
    /// mid-line is kept for the next call.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(bytes.len());
        let mut state = self.state.unwrap_or(State::Text);
        for &b in bytes {
            state = match state {
                State::Text => match b {
                    0x1b => State::Escape,
                    b'\r' => {
                        // Held: the next byte decides whether it was a line
                        // ending or a redraw.
                        self.pending_cr = true;
                        State::Text
                    }
                    _ => {
                        if self.pending_cr {
                            self.pending_cr = false;
                            // A bare `\r` means the device is rewriting the
                            // line; keep the newer text and drop the older.
                            if b != b'\n' {
                                self.line.clear();
                            }
                        }
                        // Backspace is the device erasing what it just echoed.
                        if b == 0x08 {
                            self.line.pop();
                        } else if b == b'\n' {
                            out.append(&mut self.line);
                            out.push(b'\n');
                        } else if b == b'\t' || b >= 0x20 {
                            self.line.push(b);
                            if self.line.len() >= LONGEST_HELD {
                                out.append(&mut self.line);
                            }
                        }
                        State::Text
                    }
                },
                State::Escape => match b {
                    b'[' => State::Csi,
                    b']' => State::Osc,
                    b'(' | b')' | b'*' | b'+' => State::Charset,
                    // Anything else is a complete two-byte escape.
                    _ => State::Text,
                },
                // A CSI runs until a byte in the range `@`..`~`.
                State::Csi => {
                    if (0x40..=0x7e).contains(&b) {
                        State::Text
                    } else {
                        State::Csi
                    }
                }
                State::Osc => match b {
                    0x07 => State::Text,
                    0x1b => State::OscEscape,
                    _ => State::Osc,
                },
                State::OscEscape => {
                    if b == b'\\' {
                        State::Text
                    } else {
                        State::Osc
                    }
                }
                State::Charset => State::Text,
            };
        }
        self.state = Some(state);
        out
    }

    /// What is still being written: the prompt a session stops at has no
    /// line ending after it. For when the log stops, is replaced, or the
    /// session ends; nothing is held afterwards.
    pub fn finish(&mut self) -> Vec<u8> {
        self.pending_cr = false;
        std::mem::take(&mut self.line)
    }
}

#[cfg(test)]
mod tests {
    use super::SessionLog;

    fn text(log: &mut SessionLog, s: &str) -> String {
        String::from_utf8(log.feed(s.as_bytes())).unwrap()
    }

    #[test]
    fn plain_output_comes_through_untouched() {
        let mut log = SessionLog::new();
        assert_eq!(
            text(&mut log, "SW-A#show version\nCisco IOS\n"),
            "SW-A#show version\nCisco IOS\n"
        );
    }

    #[test]
    fn colour_is_taken_out_and_the_words_kept() {
        let mut log = SessionLog::new();
        assert_eq!(text(&mut log, "\x1b[31mdown\x1b[0m\n"), "down\n");
    }

    #[test]
    fn a_sequence_split_across_two_chunks_is_still_removed() {
        // The whole reason this is a state machine: a chunk off the network
        // ends where TCP says it does, not where a sequence does.
        // The line is handed over when it is finished, so the first chunk
        // hands over nothing yet.
        let mut log = SessionLog::new();
        assert_eq!(text(&mut log, "up \x1b["), "");
        assert_eq!(text(&mut log, "32mgood\x1b[0m\n"), "up good\n");
    }

    #[test]
    fn a_window_title_is_not_part_of_the_transcript() {
        let mut log = SessionLog::new();
        assert_eq!(text(&mut log, "\x1b]0;SW-A\x07ready\n"), "ready\n");
        let mut log = SessionLog::new();
        assert_eq!(text(&mut log, "\x1b]0;SW-A\x1b\\ready\n"), "ready\n");
    }

    #[test]
    fn crlf_becomes_one_line_ending() {
        let mut log = SessionLog::new();
        assert_eq!(text(&mut log, "one\r\ntwo\r\n"), "one\ntwo\n");
    }

    #[test]
    fn a_line_the_device_redrew_is_kept_once_in_its_final_form() {
        // A pager or a progress line writes, returns to column one and writes
        // again. Keeping both leaves a log full of half-drawn lines.
        let mut log = SessionLog::new();
        assert_eq!(text(&mut log, "loading...\rdone\n"), "done\n");
    }

    #[test]
    fn a_backspace_rubs_out_what_it_was_meant_to() {
        let mut log = SessionLog::new();
        assert_eq!(
            text(&mut log, "show verison\x08\x08\x08\x08sion\n"),
            "show version\n"
        );
    }

    /// Everything a log says of what it was fed, piece by piece, and what it
    /// was still holding at the end.
    fn whole(pieces: &[&str]) -> String {
        let mut log = SessionLog::new();
        let mut out = Vec::new();
        for piece in pieces {
            out.extend(log.feed(piece.as_bytes()));
        }
        out.extend(log.finish());
        String::from_utf8(out).unwrap()
    }

    // What is typed arrives a keystroke at a time and a page arrives a page
    // at a time, so the rubbing out is nearly always in a later piece than
    // what it rubs out. Each piece's text used to be written to the file as
    // it came, where no later piece could reach it.
    #[test]
    fn a_backspace_in_a_later_piece_rubs_out_what_an_earlier_one_wrote() {
        assert_eq!(
            whole(&["SW-A#show verx", "\x08 \x08", "sion\n"]),
            "SW-A#show version\n"
        );
    }

    #[test]
    fn a_pagers_prompt_erased_in_the_next_piece_is_not_in_the_transcript() {
        let erase = format!(
            "{}{}{}interface Gi0/2\r\n",
            "\x08".repeat(9),
            " ".repeat(8),
            "\x08".repeat(9)
        );
        assert_eq!(
            whole(&["interface Gi0/1\r\n", " --More-- ", &erase]),
            "interface Gi0/1\ninterface Gi0/2\n"
        );
    }

    #[test]
    fn a_line_redrawn_in_the_next_piece_is_kept_once() {
        assert_eq!(whole(&["loading...\r", "done\n"]), "done\n");
        // And a line ending whose two bytes arrive apart is one line ending.
        assert_eq!(whole(&["one\r", "\ntwo\r\n"]), "one\ntwo\n");
    }

    #[test]
    fn what_is_still_being_written_is_handed_over_at_the_end() {
        // The prompt the session stops at has no line ending after it.
        let mut log = SessionLog::new();
        assert_eq!(log.feed(b"Cisco IOS\r\nSW-A#"), b"Cisco IOS\n");
        assert_eq!(log.finish(), b"SW-A#");
        assert_eq!(log.finish(), b"");
    }

    #[test]
    fn a_line_with_no_end_is_not_held_for_ever() {
        // A megabyte with no line ending is not a megabyte kept in memory.
        let mut log = SessionLog::new();
        let fed = log.feed(&vec![b'x'; 200_000]);
        assert!(fed.len() >= 100_000, "{} bytes handed over", fed.len());
        assert_eq!(fed.len() + log.finish().len(), 200_000);
    }

    #[test]
    fn other_control_bytes_are_dropped_but_tabs_are_not() {
        let mut log = SessionLog::new();
        assert_eq!(text(&mut log, "a\x00b\tc\x07\n"), "ab\tc\n");
    }

    #[test]
    fn utf8_survives_because_only_control_bytes_are_looked_at() {
        let mut log = SessionLog::new();
        assert_eq!(text(&mut log, "café — ½\n"), "café — ½\n");
    }
}
