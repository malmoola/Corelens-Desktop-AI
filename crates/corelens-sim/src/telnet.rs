//! Telnet to a simulated device: the same console as over SSH, after a
//! login asked for in the shell (`Username:`, `Password:`) the way a Cisco
//! vty asks for it. For a device whose `transport` is `telnet` or `both`.
//!
//! What every connection did is written down ([`TelnetLogin`]), so a test
//! can say whether a client sent a login to a device over telnet at all.

use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::console::Console;
use crate::effects::Effects;
use crate::network::Device;
use crate::Journal;

const IAC: u8 = 255;
const SB: u8 = 250;
const SE: u8 = 240;
const WILL: u8 = 251;
const DONT: u8 = 254;
const OPT_ECHO: u8 = 1;
const OPT_SUPPRESS_GO_AHEAD: u8 = 3;

/// How many times a wrong login is asked again before the connection ends.
const LOGIN_TRIES: usize = 3;

/// One telnet connection to a device, and how far its login went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelnetLogin {
    /// The device's name.
    pub device: String,
    /// The user name typed, once one was.
    pub user: Option<String>,
    /// A password was typed (never what it was).
    pub password_given: bool,
    /// The login was accepted and the console opened.
    pub accepted: bool,
}

/// Every telnet connection, in order.
pub type TelnetLogins = Arc<Mutex<Vec<TelnetLogin>>>;

/// What a telnet session shares with the rest of the simulator.
#[derive(Clone)]
pub(crate) struct Shared {
    pub journal: Journal,
    pub paged: Journal,
    pub effects: Arc<Effects>,
    pub neighbours: Arc<Vec<Arc<Device>>>,
    pub logins: TelnetLogins,
    pub configured: crate::Configured,
}

/// The client's bytes with the protocol's commands taken out: a doubled
/// IAC is a 0xFF, a negotiation or a subnegotiation is stepped over, and
/// the NUL a client may send after a carriage return is dropped. A command
/// cut off at the end of a read waits for the next.
#[derive(Default)]
struct Incoming {
    partial: Vec<u8>,
    after_cr: bool,
}

impl Incoming {
    fn text(&mut self, raw: &[u8]) -> Vec<u8> {
        let mut input = std::mem::take(&mut self.partial);
        input.extend_from_slice(raw);
        let mut out = Vec::new();
        let mut i = 0;
        while i < input.len() {
            let b = input[i];
            if b != IAC {
                if !(b == 0 && self.after_cr) {
                    out.push(b);
                }
                self.after_cr = b == b'\r';
                i += 1;
                continue;
            }
            let Some(&verb) = input.get(i + 1) else {
                self.partial = input[i..].to_vec();
                break;
            };
            match verb {
                IAC => {
                    out.push(IAC);
                    i += 2;
                }
                WILL..=DONT => {
                    if i + 2 >= input.len() {
                        self.partial = input[i..].to_vec();
                        break;
                    }
                    i += 3;
                }
                SB => match input[i + 2..].windows(2).position(|w| w == [IAC, SE]) {
                    Some(end) => i += 2 + end + 2,
                    None => {
                        self.partial = input[i..].to_vec();
                        break;
                    }
                },
                _ => i += 2,
            }
        }
        out
    }
}

/// Lines typed at the login, one at a time.
struct Lines {
    stream: TcpStream,
    incoming: Incoming,
    text: Vec<u8>,
    /// A line ended at a carriage return, and a line feed straight after
    /// it is the same line end.
    skip_lf: bool,
}

impl Lines {
    /// The next line, echoed as it is typed when `echo`; `None` when the
    /// client went away.
    async fn line(&mut self, echo: bool) -> Option<String> {
        loop {
            if self.skip_lf && self.text.first() == Some(&b'\n') {
                self.text.remove(0);
            }
            if !self.text.is_empty() {
                self.skip_lf = false;
            }
            if let Some(end) = self.text.iter().position(|b| *b == b'\r' || *b == b'\n') {
                let line: Vec<u8> = self.text.drain(..end).collect();
                self.skip_lf = self.text.remove(0) == b'\r';
                if echo {
                    let mut shown = line.clone();
                    shown.extend_from_slice(b"\r\n");
                    self.stream.write_all(&shown).await.ok()?;
                } else {
                    self.stream.write_all(b"\r\n").await.ok()?;
                }
                return Some(String::from_utf8_lossy(&line).into_owned());
            }
            let mut raw = [0u8; 4096];
            let n = self.stream.read(&mut raw).await.ok()?;
            if n == 0 {
                return None;
            }
            let text = self.incoming.text(&raw[..n]);
            self.text.extend(text);
        }
    }
}

/// One telnet connection to `device`: the login, then the console until
/// the session ends or the client goes away. A device a scenario says
/// refuses logins refuses every one.
pub(crate) async fn serve(
    mut stream: TcpStream,
    device: Arc<Device>,
    shared: Shared,
    refuse: bool,
) {
    let index = {
        let Ok(mut l) = shared.logins.lock() else {
            return;
        };
        l.push(TelnetLogin {
            device: device.spec.name.clone(),
            user: None,
            password_given: false,
            accepted: false,
        });
        l.len() - 1
    };
    let note = |f: &dyn Fn(&mut TelnetLogin)| {
        if let Ok(mut l) = shared.logins.lock() {
            if let Some(entry) = l.get_mut(index) {
                f(entry);
            }
        }
    };
    // The server echoes and needs no go-ahead, as a vty says.
    if stream
        .write_all(&[IAC, WILL, OPT_ECHO, IAC, WILL, OPT_SUPPRESS_GO_AHEAD])
        .await
        .is_err()
    {
        return;
    }
    if stream
        .write_all(b"\r\nUser Access Verification\r\n\r\n")
        .await
        .is_err()
    {
        return;
    }
    let mut lines = Lines {
        stream,
        incoming: Incoming::default(),
        text: Vec::new(),
        skip_lf: false,
    };
    let mut user = None;
    for _ in 0..LOGIN_TRIES {
        if lines.stream.write_all(b"Username: ").await.is_err() {
            return;
        }
        let Some(name) = lines.line(true).await else {
            return;
        };
        note(&|e| e.user = Some(name.clone()));
        if lines.stream.write_all(b"Password: ").await.is_err() {
            return;
        }
        let Some(password) = lines.line(false).await else {
            return;
        };
        note(&|e| e.password_given = true);
        if !refuse && name == device.login.username && password == device.login.password {
            user = Some(name);
            break;
        }
        if lines
            .stream
            .write_all(b"% Login invalid\r\n\r\n")
            .await
            .is_err()
        {
            return;
        }
    }
    let Some(user) = user else {
        let _ = lines.stream.shutdown().await;
        return;
    };
    note(&|e| e.accepted = true);
    let mut console = Console::new(Arc::clone(&device), &user, Arc::clone(&shared.journal))
        .with_effects(Arc::clone(&shared.effects))
        .with_paged(Arc::clone(&shared.paged))
        .with_neighbours(Arc::clone(&shared.neighbours));
    let Lines {
        mut stream,
        mut incoming,
        mut text,
        skip_lf,
    } = lines;
    if skip_lf && text.first() == Some(&b'\n') {
        text.remove(0);
    }
    let mut out = console.greeting();
    out.extend(console.input(&text));
    loop {
        if stream.write_all(&out).await.is_err() || console.is_closed() {
            break;
        }
        let mut raw = [0u8; 4096];
        let n = match stream.read(&mut raw).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        out = console.input(&incoming.text(&raw[..n]));
    }
    if !console.configured.is_empty() {
        if let Ok(mut c) = shared.configured.lock() {
            c.push((device.spec.name.clone(), console.configured.clone()));
        }
    }
    let _ = stream.shutdown().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Negotiation is stepped over wherever a read cuts it, a doubled IAC
    /// is the byte, and the NUL after a carriage return is not text.
    #[test]
    fn the_protocol_s_commands_are_not_text() {
        let mut i = Incoming::default();
        assert_eq!(i.text(&[b'a', IAC, 253, 1, b'b']), b"ab");
        assert_eq!(i.text(&[b'c', IAC]), b"c");
        assert_eq!(i.text(&[253]), b"");
        assert_eq!(i.text(&[3, b'd', IAC, IAC]), [b'd', IAC]);
        assert_eq!(i.text(&[IAC, SB, 31, 0, 80, IAC, SE, b'e']), b"e");
        assert_eq!(i.text(b"x\r\0y"), b"x\ry");
    }
}
