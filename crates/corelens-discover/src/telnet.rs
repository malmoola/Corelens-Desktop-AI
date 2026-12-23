//! Telnet, for equipment that offers nothing better.
//!
//! Every credential and every byte of output crosses the network in clear
//! text. That is not a flaw in this implementation, it is what the protocol
//! is, and it is why this is never chosen automatically — a run has to ask
//! for it, and the interface says plainly what it costs.
//!
//! Only the parts a command-line session needs: option negotiation, a login
//! exchange, and reading until the device draws its prompt. Prompt handling,
//! paging and output extraction are shared with the SSH path in `cli`, so a
//! device behaves the same whichever way it was reached.

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::cli::{extract_output, find_prompt, is_paging, Prompt};
use crate::ssh::{Credentials, Secret, SshError};

const IAC: u8 = 255;
const DONT: u8 = 254;
const DO: u8 = 253;
const WONT: u8 = 252;
const WILL: u8 = 251;
const SB: u8 = 250;
const SE: u8 = 240;
const NOP: u8 = 241;

const OPT_ECHO: u8 = 1;
const OPT_SUPPRESS_GO_AHEAD: u8 = 3;
const OPT_NAWS: u8 = 31;

/// Splits a raw stream into the text it carries and the reply it demands.
///
/// Pure, because option negotiation is where a telnet client goes wrong in
/// ways that are invisible until a real device hangs waiting for an answer
/// nobody sent.
///
/// Returns the text with all commands removed, the bytes to write back, and
/// any trailing partial command to carry into the next read.
///
/// A bare carriage return travels as CR NUL (RFC 854); the NUL is taken
/// out, and a carriage return that ends the input is carried into the next
/// read with the rest, so its NUL is taken out wherever the read ends.
pub fn negotiate(input: &[u8]) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    negotiate_with(input, false)
}

/// [`negotiate`], and, for a session a person types into, agreeing to tell
/// the device the window's size when it asks (NAWS), so it wraps and pages
/// to the terminal it is drawn in.
pub fn negotiate_with(input: &[u8], window: bool) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let mut text = Vec::new();
    let mut reply = Vec::new();
    let mut i = 0;
    // Whether the last byte of text was a carriage return.
    let mut after_cr = false;

    while i < input.len() {
        if input[i] != IAC {
            match input[i] {
                // Its NUL may be in the next read.
                b'\r' if i + 1 == input.len() => return (text, reply, vec![b'\r']),
                0 if after_cr => {}
                b => text.push(b),
            }
            after_cr = input[i] == b'\r';
            i += 1;
            continue;
        }
        after_cr = false;
        // A command needs at least one more byte to say what it is.
        if i + 1 >= input.len() {
            return (text, reply, input[i..].to_vec());
        }
        match input[i + 1] {
            // A doubled IAC is a literal 0xFF in the data.
            IAC => {
                text.push(IAC);
                i += 2;
            }
            WILL | WONT | DO | DONT => {
                if i + 2 >= input.len() {
                    return (text, reply, input[i..].to_vec());
                }
                let (verb, option) = (input[i + 1], input[i + 2]);
                reply.extend_from_slice(&[IAC, answer(verb, option, window), option]);
                i += 3;
            }
            SB => {
                // Subnegotiation runs until IAC SE. Nothing here needs its
                // content, but it has to be stepped over rather than treated
                // as text.
                let mut j = i + 2;
                while j + 1 < input.len() && !(input[j] == IAC && input[j + 1] == SE) {
                    j += 1;
                }
                if j + 1 >= input.len() {
                    return (text, reply, input[i..].to_vec());
                }
                i = j + 2;
            }
            // Any other two-byte command is stepped over.
            _ => i += 2,
        }
    }
    (text, reply, Vec::new())
}

/// What to answer a negotiation with.
///
/// Accepts the two options that make a session behave like a terminal, and
/// refuses everything else. Silence is not an option: a device that asked
/// will wait.
fn answer(verb: u8, option: u8, window: bool) -> u8 {
    match verb {
        // The far end offering to do something.
        WILL => {
            if option == OPT_ECHO || option == OPT_SUPPRESS_GO_AHEAD {
                DO
            } else {
                DONT
            }
        }
        WONT => DONT,
        // The far end asking us to do something.
        DO => {
            if option == OPT_SUPPRESS_GO_AHEAD || (window && option == OPT_NAWS) {
                WILL
            } else {
                WONT
            }
        }
        DONT => WONT,
        _ => WONT,
    }
}

/// Whether a device is asking for a username or a password.
///
/// Devices word this differently — "Username:", "login:", "User Name:" — and
/// the password prompt has to be told apart from the username one or the
/// password goes into the wrong field in clear text.
pub fn login_prompt(text: &str) -> Option<LoginPrompt> {
    // A question is the line still being written, ending in its colon. A
    // finished line of a banner that names a password or a username is
    // something said, and a banner arrives in pieces: answered, the
    // password went to the device before it asked for anything, and was
    // taken as the user name.
    let last = text.rsplit('\n').next().unwrap_or("");
    let last = crate::cli::visible_text(last).trim().to_ascii_lowercase();
    if !last.ends_with(':') {
        return None;
    }
    if last.contains("password") {
        return Some(LoginPrompt::Password);
    }
    if last.contains("username") || last.ends_with("login:") || last.contains("user name") {
        return Some(LoginPrompt::Username);
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginPrompt {
    Username,
    Password,
}

/// A telnet command-line session.
pub struct TelnetDevice {
    host: String,
    port: u16,
    stream: TcpStream,
    pending: Vec<u8>,
    /// The bytes of a character a read ended inside, for the next read.
    chars: crate::cli::WholeChars,
    command_timeout: Duration,
    pub prompt: Prompt,
    /// The prompt the last command ended at; the session's own as much as
    /// the one at login, after a command that changes it.
    last_prompt: Option<Prompt>,
    /// What the device said after the password, up to and with its prompt:
    /// a session a person types into shows it first.
    greeting: String,
    /// The window's size, for a session a person types into; the device
    /// is told it when it asks.
    window: Option<(u16, u16)>,
    /// The device asked to be told the window's size, and was.
    told_size: bool,
}

impl TelnetDevice {
    /// Connects, logs in, and turns paging off.
    pub async fn connect(
        host: &str,
        port: u16,
        credentials: &Credentials,
        connect_timeout: Duration,
        command_timeout: Duration,
    ) -> Result<Self, SshError> {
        let mut device = Self::dial(
            host,
            port,
            "a saved login",
            connect_timeout,
            command_timeout,
        )
        .await?;
        device.log_in(credentials, false).await?;
        // Best effort: a device that refuses it pages instead, which the read
        // loop already answers.
        let _ = device.run("terminal length 0").await;
        Ok(device)
    }

    /// Connects and answers the login exchange, then stops at the prompt
    /// the device drew: nothing else is typed, and paging, privilege and
    /// the rest are the caller's, through [`TelnetDevice::send_bytes`] and
    /// [`TelnetDevice::next_bytes`]. In clear text, as telnet is: a caller
    /// opens one only where a person asked for telnet.
    pub async fn connect_bare(
        host: &str,
        port: u16,
        credentials: &Credentials,
        connect_timeout: Duration,
        login_timeout: Duration,
    ) -> Result<Self, SshError> {
        let mut device =
            Self::dial(host, port, "a saved login", connect_timeout, login_timeout).await?;
        device.log_in(credentials, false).await?;
        Ok(device)
    }

    /// Writes `bytes` as they are, a literal 0xFF doubled as the protocol
    /// wants. Nothing is logged: the bytes may be a secret.
    pub async fn send_bytes(&mut self, bytes: &[u8]) -> Result<(), SshError> {
        let mut out = Vec::with_capacity(bytes.len());
        for &b in bytes {
            out.push(b);
            if b == IAC {
                out.push(IAC);
            }
        }
        self.stream
            .write_all(&out)
            .await
            .map_err(|source| SshError::Connect {
                host: self.host.clone(),
                port: self.port,
                source,
            })
    }

    /// The next text the device sends, its negotiation answered and taken
    /// out, waiting at most `wait`. Nothing is logged.
    pub async fn next_bytes(&mut self, wait: Duration) -> crate::ssh::Received {
        use crate::ssh::Received;
        match self.read_chunk(tokio::time::Instant::now() + wait).await {
            Ok(text) => Received::Data(text.into_bytes()),
            Err(SshError::CommandTimeout { .. }) => Received::Quiet,
            Err(_) => Received::Closed,
        }
    }

    /// The connection, with nothing sent on it yet.
    async fn dial(
        host: &str,
        port: u16,
        login: &str,
        connect_timeout: Duration,
        command_timeout: Duration,
    ) -> Result<Self, SshError> {
        // Which login is said in words. Its user name is not written down.
        crate::say!(
            crate::debuglog::Area::Telnet,
            "{host}:{port} connecting with {login} — in clear text, which is what telnet is",
        );
        let stream = tokio::time::timeout(connect_timeout, TcpStream::connect((host, port)))
            .await
            .map_err(|_| SshError::ConnectTimeout {
                host: host.to_string(),
                timeout: connect_timeout,
            })?
            .map_err(|source| SshError::Connect {
                host: host.to_string(),
                port,
                source,
            })?;

        Ok(Self {
            host: host.to_string(),
            port,
            stream,
            pending: Vec::new(),
            chars: crate::cli::WholeChars::default(),
            command_timeout,
            prompt: Prompt::default(),
            last_prompt: None,
            greeting: String::new(),
            window: None,
            told_size: false,
        })
    }

    /// Answers the login exchange, then waits for a prompt.
    ///
    /// `typed`: the login was typed for this device a moment ago, in a
    /// session a person types into, and may be a password with no user
    /// name: a line password.
    async fn log_in(&mut self, credentials: &Credentials, typed: bool) -> Result<(), SshError> {
        // A password typed alone is this device's line password.
        let line_password = typed && credentials.username.is_empty();
        let deadline = tokio::time::Instant::now() + self.command_timeout;
        let mut buffer = String::new();
        let mut sent_user = false;
        let mut sent_password = false;

        loop {
            if tokio::time::Instant::now() >= deadline {
                return Err(SshError::NoPrompt {
                    host: self.host.clone(),
                });
            }
            let chunk = self.read_chunk(deadline).await?;
            buffer.push_str(&chunk);

            // A device that rejects the login says so and asks again; taking
            // the second prompt for the first would sit there retrying.
            let lower = buffer.to_ascii_lowercase();
            if sent_password
                && (lower.contains("authentication failed")
                    || lower.contains("login invalid")
                    || lower.contains("access denied")
                    || lower.contains("% login failed"))
            {
                return Err(SshError::AuthFailed {
                    host: self.host.clone(),
                });
            }

            match login_prompt(&buffer) {
                // A password asked for with no user name first is a line
                // password, which is not the saved login's. In a session a
                // person types into, the question is theirs to answer; the
                // saved password is not sent to it in clear text.
                Some(LoginPrompt::Password)
                    if !sent_user && !line_password && self.window.is_some() =>
                {
                    crate::say!(
                        crate::debuglog::Area::Telnet,
                        "{}: asked for a password without a user name; left to the person",
                        self.host
                    );
                    self.greeting = buffer;
                    return Ok(());
                }
                // A user name asked for where only a password was typed:
                // an empty line would be a failed login on somebody's
                // account, and the password is not the answer. The question
                // is the person's, and the password stays unsent.
                Some(LoginPrompt::Username) if line_password && !sent_password => {
                    crate::say!(
                        crate::debuglog::Area::Telnet,
                        "{}: asked for a user name and none was typed; left to the person",
                        self.host
                    );
                    self.greeting = buffer;
                    return Ok(());
                }
                Some(LoginPrompt::Username) if !sent_user && !line_password => {
                    self.write_line(&credentials.username).await?;
                    sent_user = true;
                    buffer.clear();
                }
                Some(LoginPrompt::Password) if !sent_password => {
                    self.write_secret_line(credentials.password.expose())
                        .await?;
                    sent_password = true;
                    buffer.clear();
                }
                Some(LoginPrompt::Username) | Some(LoginPrompt::Password) => {
                    // Asked twice: the credentials were refused.
                    crate::say!(
                        crate::debuglog::Area::Telnet,
                        "{}: asked to log in a second time — the credentials were refused",
                        self.host,
                    );
                    return Err(SshError::AuthFailed {
                        host: self.host.clone(),
                    });
                }
                None => {
                    if let Some(p) = find_prompt(&buffer) {
                        crate::say!(
                            crate::debuglog::Area::Telnet,
                            "{}: prompt {:?}",
                            self.host,
                            p.text,
                        );
                        self.prompt = p;
                        self.greeting = buffer;
                        return Ok(());
                    }
                }
            }
        }
    }

    /// Runs one command and returns its output.
    pub async fn run(&mut self, command: &str) -> Result<String, SshError> {
        self.write_line(command).await?;
        // Named and counted, never quoted.
        let started = std::time::Instant::now();
        let raw = match self.read_until_prompt(Some(command)).await {
            Ok(raw) => {
                crate::say!(
                    crate::debuglog::Area::Telnet,
                    "{}: ran `{command}` in {}ms, {} bytes, {} lines{}",
                    self.host,
                    started.elapsed().as_millis(),
                    raw.len(),
                    raw.lines().count(),
                    if crate::cli::command_was_rejected(&extract_output(&raw, command)).is_some() {
                        " — the device rejected it"
                    } else {
                        ""
                    },
                );
                raw
            }
            Err(e) => {
                crate::say!(
                    crate::debuglog::Area::Telnet,
                    "{}: `{command}` failed after {}ms — {e}",
                    self.host,
                    started.elapsed().as_millis(),
                );
                return Err(e);
            }
        };
        Ok(extract_output(&raw, command))
    }

    /// Escalates to privileged mode.
    pub async fn enable(&mut self, password: Option<&Secret>) -> Result<bool, SshError> {
        if self.prompt.enabled {
            return Ok(true);
        }
        self.write_line("enable").await?;
        // The device answers with a password prompt, which is not a command
        // prompt: a read that waits for one waited to its timeout, and left
        // the device at `Password:` to take the next command for the
        // secret. Read to whichever comes, as the SSH session does.
        let deadline =
            tokio::time::Instant::now() + self.command_timeout.min(Duration::from_secs(15));
        let mut buffer = String::new();
        // The secret is given once, and only to a line that asks for it.
        let mut given = false;
        loop {
            match self.read_chunk(deadline).await {
                Ok(chunk) => buffer.push_str(&chunk),
                Err(SshError::CommandTimeout { .. }) => return Ok(false),
                Err(e) => return Err(e),
            }
            if let Some(p) = find_prompt(&buffer) {
                self.prompt = p;
                return Ok(self.prompt.enabled);
            }
            if crate::ssh::waits_for_password(&buffer) {
                // Asked again, the secret was refused; with none to give,
                // an empty line takes the device back to its prompt.
                let secret = if given {
                    ""
                } else {
                    password.map(|p| p.expose()).unwrap_or("")
                };
                given = true;
                self.write_line(secret).await?;
                buffer.clear();
            }
        }
    }

    pub fn hostname(&self) -> &str {
        &self.prompt.hostname
    }

    pub async fn close(mut self) {
        let _ = tokio::time::timeout(crate::ssh::CLOSE_WAIT, self.stream.shutdown()).await;
    }

    async fn write_line(&mut self, text: &str) -> Result<(), SshError> {
        self.stream
            .write_all(format!("{text}\r\n").as_bytes())
            .await
            .map_err(|source| SshError::Connect {
                host: self.host.clone(),
                port: self.port,
                source,
            })
    }

    /// A line that is a password: the copy made to send it with its line
    /// end is overwritten once it has gone, where a formatted string would
    /// be left in freed memory.
    async fn write_secret_line(&mut self, secret: &str) -> Result<(), SshError> {
        let mut line = zeroize::Zeroizing::new(Vec::with_capacity(secret.len() + 2));
        line.extend_from_slice(secret.as_bytes());
        line.extend_from_slice(b"\r\n");
        self.stream
            .write_all(&line)
            .await
            .map_err(|source| SshError::Connect {
                host: self.host.clone(),
                port: self.port,
                source,
            })
    }

    /// Reads until the device draws its prompt, answering paging as it goes.
    ///
    /// While a command answers, a prompt is believed at once only where it
    /// is plainly the session's own ([`crate::cli::prompt_is_own`]); any
    /// other line that reads like one is believed after the device has said
    /// nothing for a moment, and forgotten if more arrives. A connection
    /// the device closes part-way is an error, never the answer.
    async fn read_until_prompt(&mut self, command: Option<&str>) -> Result<String, SshError> {
        let deadline = tokio::time::Instant::now() + self.command_timeout;
        let mut buffer = String::new();
        // A line that reads like a prompt and is not plainly this
        // session's: the end of the answer if nothing follows it.
        let mut doubted: Option<Prompt> = None;
        loop {
            let until = if doubted.is_some() {
                deadline.min(tokio::time::Instant::now() + crate::ssh::PROMPT_QUIET)
            } else {
                deadline
            };
            match self.read_chunk(until).await {
                Ok(chunk) => buffer.push_str(&chunk),
                // Quiet since that line: it was the prompt.
                Err(SshError::CommandTimeout { .. }) if doubted.is_some() => {
                    self.last_prompt = doubted;
                    return Ok(buffer);
                }
                Err(SshError::NoPrompt { .. }) if command.is_some() => {
                    let command = command.unwrap_or_default();
                    return Err(SshError::ClosedMidCommand {
                        host: self.host.clone(),
                        command: command.to_string(),
                        lines: extract_output(&buffer, command).lines().count(),
                    });
                }
                Err(e) => return Err(e),
            }
            doubted = None;
            if is_paging(&buffer) {
                self.stream
                    .write_all(b" ")
                    .await
                    .map_err(|source| SshError::Connect {
                        host: self.host.clone(),
                        port: self.port,
                        source,
                    })?;
                continue;
            }
            if let Some(found) = find_prompt(&buffer) {
                // The echoed command is still in there; the caller strips it.
                let known: Vec<&Prompt> = std::iter::once(&self.prompt)
                    .chain(self.last_prompt.as_ref())
                    .collect();
                if command.is_none() || crate::cli::prompt_is_own(&found, &known, &buffer) {
                    if command.is_some() {
                        self.last_prompt = Some(found);
                    }
                    return Ok(buffer);
                }
                doubted = Some(found);
            }
        }
    }

    /// One read, with the protocol's commands answered and removed.
    async fn read_chunk(&mut self, deadline: tokio::time::Instant) -> Result<String, SshError> {
        let mut raw = [0u8; 4096];
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(SshError::CommandTimeout {
                host: self.host.clone(),
                command: String::new(),
                last_seen: String::new(),
            });
        }
        let read = tokio::time::timeout(remaining, self.stream.read(&mut raw))
            .await
            .map_err(|_| SshError::CommandTimeout {
                host: self.host.clone(),
                command: String::new(),
                last_seen: String::new(),
            })?
            .map_err(|source| SshError::Connect {
                host: self.host.clone(),
                port: self.port,
                source,
            })?;
        if read == 0 {
            return Err(SshError::NoPrompt {
                host: self.host.clone(),
            });
        }

        // Anything left over from a command split across two reads goes first.
        let mut input = std::mem::take(&mut self.pending);
        input.extend_from_slice(&raw[..read]);
        let (text, mut reply, partial) = negotiate_with(&input, self.window.is_some());
        self.pending = partial;
        self.size_if_agreed(&mut reply);
        if !reply.is_empty() {
            self.stream
                .write_all(&reply)
                .await
                .map_err(|source| SshError::Connect {
                    host: self.host.clone(),
                    port: self.port,
                    source,
                })?;
        }
        Ok(self.chars.text(&text))
    }

    /// Where the reply agrees to tell the device the window's size, the
    /// size, after it.
    fn size_if_agreed(&mut self, reply: &mut Vec<u8>) {
        let Some((cols, rows)) = self.window else {
            return;
        };
        if reply.chunks(3).any(|c| c == [IAC, WILL, OPT_NAWS]) {
            self.told_size = true;
            reply.extend_from_slice(&window_size(cols, rows));
        }
    }
}

/// The window's size as NAWS says it, a 255 in it doubled.
pub fn window_size(cols: u16, rows: u16) -> Vec<u8> {
    let mut out = vec![IAC, SB, OPT_NAWS];
    for b in cols.to_be_bytes().into_iter().chain(rows.to_be_bytes()) {
        out.push(b);
        if b == IAC {
            out.push(IAC);
        }
    }
    out.extend_from_slice(&[IAC, SE]);
    out
}

/// What a person typed, as telnet carries it: a 255 doubled, so it is not
/// taken for a command, and the Enter key's lone carriage return followed by
/// a line feed, the end of a line on the wire (what PuTTY sends).
pub fn typed(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 4);
    for (i, &b) in bytes.iter().enumerate() {
        out.push(b);
        if b == IAC {
            out.push(IAC);
        } else if b == b'\r' && bytes.get(i + 1) != Some(&b'\n') {
            out.push(b'\n');
        }
    }
    out
}

/// The login a session a person types into is opened with.
#[derive(Clone, Copy)]
pub enum ShellLogin<'a> {
    /// None: the device's own login questions are on the screen for the
    /// person to answer.
    Ask,
    /// One kept in the vault.
    Saved(&'a Credentials),
    /// One typed for this device a moment ago and kept nowhere. Its user
    /// name may be empty: the password is then a line password, given once
    /// to a device that asks for a password and no user name.
    Typed(&'a Credentials),
}

/// A telnet session a person types into: the terminal panel's.
///
/// What the device sends is passed on as it came, with the protocol's
/// commands answered and taken out; what is typed goes to the device as
/// typed. With a login, saved or typed, the session logs in as a crawl
/// does and starts at the device's prompt; with none, the device's own
/// login questions are on the screen for the person to answer.
///
/// Everything, the password among it, crosses the network unencrypted.
pub struct TelnetShell {
    device: TelnetDevice,
    /// What arrived during the login, shown before anything else.
    greeting: Option<Vec<u8>>,
    /// Answers owed to the device, written without waiting so a read can be
    /// dropped part-way without losing them.
    owed: Vec<u8>,
    /// What was typed last ended in a carriage return, already sent with
    /// its line feed: a line feed that starts what comes next is that one.
    after_cr: bool,
}

impl TelnetShell {
    /// Connects and, with a login, logs in.
    pub async fn open(
        host: &str,
        port: u16,
        login: ShellLogin<'_>,
        connect_timeout: Duration,
        login_timeout: Duration,
        cols: u32,
        rows: u32,
    ) -> Result<Self, SshError> {
        // Which kind of login is said in words; nothing of it is.
        let said = match login {
            ShellLogin::Ask => "no login, the device asks on the screen",
            ShellLogin::Saved(_) => "a saved login",
            ShellLogin::Typed(_) => "a login typed by hand",
        };
        let mut device =
            TelnetDevice::dial(host, port, said, connect_timeout, login_timeout).await?;
        device.window = Some(fitted(cols, rows));
        let greeting = match login {
            ShellLogin::Saved(c) => {
                device.log_in(c, false).await?;
                Some(std::mem::take(&mut device.greeting).into_bytes())
            }
            ShellLogin::Typed(c) => {
                device.log_in(c, true).await?;
                Some(std::mem::take(&mut device.greeting).into_bytes())
            }
            ShellLogin::Ask => None,
        };
        Ok(Self {
            device,
            greeting,
            owed: Vec::new(),
            after_cr: false,
        })
    }

    /// The next bytes the device sent, or `None` when the session has
    /// ended. Safe to drop part-way: nothing read is lost.
    pub async fn read(&mut self) -> Option<Vec<u8>> {
        if let Some(greeting) = self.greeting.take().filter(|g| !g.is_empty()) {
            return Some(greeting);
        }
        loop {
            if !self.flush() {
                return None;
            }
            let mut raw = [0u8; 4096];
            let read = match self.device.stream.read(&mut raw).await {
                Ok(0) | Err(_) => return None,
                Ok(n) => n,
            };
            let mut input = std::mem::take(&mut self.device.pending);
            input.extend_from_slice(&raw[..read]);
            let (text, mut reply, partial) = negotiate_with(&input, true);
            self.device.pending = partial;
            self.device.size_if_agreed(&mut reply);
            self.owed.extend_from_slice(&reply);
            if !self.flush() {
                return None;
            }
            if !text.is_empty() {
                return Some(text);
            }
        }
    }

    /// Writes what is owed as far as the connection takes it now. False
    /// where the connection has gone.
    fn flush(&mut self) -> bool {
        while !self.owed.is_empty() {
            match self.device.stream.try_write(&self.owed) {
                Ok(n) => {
                    self.owed.drain(..n);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return true,
                Err(_) => return false,
            }
        }
        true
    }

    async fn write(&mut self, bytes: &[u8]) -> Result<(), SshError> {
        let mut out = std::mem::take(&mut self.owed);
        out.extend_from_slice(bytes);
        self.device
            .stream
            .write_all(&out)
            .await
            .map_err(|source| SshError::Connect {
                host: self.device.host.clone(),
                port: self.device.port,
                source,
            })
    }

    /// Keystrokes, as typed.
    pub async fn send(&mut self, bytes: &[u8]) -> Result<(), SshError> {
        let bytes = if self.after_cr {
            bytes.strip_prefix(b"\n").unwrap_or(bytes)
        } else {
            bytes
        };
        if bytes.is_empty() {
            return Ok(());
        }
        self.after_cr = bytes.last() == Some(&b'\r');
        self.write(&typed(bytes)).await
    }

    /// A keepalive tick: a telnet no-operation, which reaches the device's
    /// side of the connection and types nothing, and, where `awake` says
    /// the line is a bare prompt nobody is typing at, a space and a
    /// backspace (see [`crate::awake`]). Returns whether the line was nudged.
    pub async fn stay_awake(
        &mut self,
        awake: &mut crate::awake::KeepAwake,
    ) -> Result<bool, SshError> {
        self.write(&[IAC, NOP]).await?;
        match awake.nudge() {
            Some(bytes) => {
                self.send(bytes).await?;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// The window changed size; the device is told where it asked to be.
    pub async fn resize(&mut self, cols: u32, rows: u32) -> Result<(), SshError> {
        let (cols, rows) = fitted(cols, rows);
        self.device.window = Some((cols, rows));
        if self.device.told_size {
            self.write(&window_size(cols, rows)).await?;
        }
        Ok(())
    }

    pub fn host(&self) -> &str {
        &self.device.host
    }

    pub async fn close(self) {
        self.device.close().await;
    }
}

/// A size a device can use: a terminal not laid out yet says zero.
fn fitted(cols: u32, rows: u32) -> (u16, u16) {
    let fit = |n: u32, fallback: u16| {
        if n == 0 {
            fallback
        } else {
            n.min(u16::MAX as u32) as u16
        }
    };
    (fit(cols, 80), fit(rows, 24))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_commands_and_answers_them() {
        // What a Cisco sends first: it will echo and suppress go-ahead, and
        // wants a terminal type it is not getting.
        let input = [
            IAC,
            WILL,
            OPT_ECHO,
            IAC,
            WILL,
            OPT_SUPPRESS_GO_AHEAD,
            IAC,
            DO,
            24, // terminal-type
            b'U',
            b's',
            b'e',
            b'r',
            b':',
        ];
        let (text, reply, partial) = negotiate(&input);
        assert_eq!(String::from_utf8_lossy(&text), "User:");
        assert!(partial.is_empty());
        assert_eq!(
            reply,
            vec![
                IAC,
                DO,
                OPT_ECHO,
                IAC,
                DO,
                OPT_SUPPRESS_GO_AHEAD,
                IAC,
                WONT,
                24,
            ],
            "every request must be answered — a device that asked will wait"
        );
    }

    #[test]
    fn carries_a_split_command_into_the_next_read() {
        // TCP does not respect message boundaries, so a command can arrive in
        // two pieces. Treating the tail as text puts 0xFF in the output.
        let (text, reply, partial) = negotiate(&[b'h', b'i', IAC, DO]);
        assert_eq!(String::from_utf8_lossy(&text), "hi");
        assert!(reply.is_empty());
        assert_eq!(partial, vec![IAC, DO]);

        // And the rest of it, prepended by the caller.
        let mut next = partial;
        next.push(OPT_SUPPRESS_GO_AHEAD);
        let (text, reply, partial) = negotiate(&next);
        assert!(text.is_empty());
        assert_eq!(reply, vec![IAC, WILL, OPT_SUPPRESS_GO_AHEAD]);
        assert!(partial.is_empty());
    }

    #[test]
    fn agrees_to_say_the_window_size_only_where_a_person_types() {
        let (_, reply, _) = negotiate_with(&[IAC, DO, OPT_NAWS], true);
        assert_eq!(reply, vec![IAC, WILL, OPT_NAWS]);
        // A crawl's session has no window to speak of.
        let (_, reply, _) = negotiate(&[IAC, DO, OPT_NAWS]);
        assert_eq!(reply, vec![IAC, WONT, OPT_NAWS]);
    }

    #[test]
    fn says_the_window_size_with_a_255_doubled() {
        assert_eq!(
            window_size(120, 30),
            vec![IAC, SB, OPT_NAWS, 0, 120, 0, 30, IAC, SE]
        );
        assert_eq!(
            window_size(255, 24),
            vec![IAC, SB, OPT_NAWS, 0, 255, 255, 0, 24, IAC, SE]
        );
    }

    #[test]
    fn sends_what_is_typed_as_telnet_carries_it() {
        // Enter is a lone carriage return from the terminal; on the wire
        // the end of a line is CR LF.
        assert_eq!(typed(b"show clock\r"), b"show clock\r\n".to_vec());
        assert_eq!(typed(b"a\r\nb"), b"a\r\nb".to_vec());
        assert_eq!(typed(&[b'x', IAC]), vec![b'x', IAC, IAC]);
        // Control keys go as they are.
        assert_eq!(typed(&[0x03, 0x1a, b'?']), vec![0x03, 0x1a, b'?']);
    }

    #[test]
    fn a_window_not_laid_out_yet_is_given_a_usable_size() {
        assert_eq!(fitted(0, 0), (80, 24));
        assert_eq!(fitted(132, 50), (132, 50));
    }

    #[test]
    fn a_doubled_iac_is_data() {
        let (text, _, _) = negotiate(&[b'a', IAC, IAC, b'b']);
        assert_eq!(text, vec![b'a', IAC, b'b']);
    }

    /// A bare carriage return travels as CR NUL (RFC 854). The NUL is not
    /// text: left in, a prompt redrawn after it starts with a NUL and a
    /// pattern anchored at the line's start never finds it.
    #[test]
    fn the_nul_after_a_carriage_return_is_not_text() {
        let (text, reply, partial) = negotiate(b"\r\0router#");
        assert_eq!(text, b"\rrouter#");
        assert!(reply.is_empty());
        assert!(partial.is_empty());
        // A NUL anywhere else is the device's to send.
        let (text, _, _) = negotiate(b"a\0b\r\n\0c");
        assert_eq!(text, b"a\0b\r\n\0c");
    }

    /// The carriage return at the end of one read and its NUL at the start
    /// of the next: the return is carried over, and the NUL still goes.
    #[test]
    fn a_cr_nul_split_between_two_reads_loses_its_nul() {
        let (text, _, partial) = negotiate(b"line one\r");
        assert_eq!(text, b"line one");
        assert_eq!(partial, b"\r");
        let mut next = partial;
        next.extend_from_slice(b"\0router#");
        let (text, _, partial) = negotiate(&next);
        assert_eq!(text, b"\rrouter#");
        assert!(partial.is_empty());
    }

    #[test]
    fn steps_over_subnegotiation() {
        let input = [b'a', IAC, SB, 24, 0, b'x', b'y', IAC, SE, b'b'];
        let (text, reply, partial) = negotiate(&input);
        assert_eq!(String::from_utf8_lossy(&text), "ab");
        assert!(reply.is_empty());
        assert!(partial.is_empty());
    }

    #[test]
    fn an_unterminated_subnegotiation_is_carried_over() {
        let (text, _, partial) = negotiate(&[b'a', IAC, SB, 24, 0]);
        assert_eq!(String::from_utf8_lossy(&text), "a");
        assert_eq!(partial, vec![IAC, SB, 24, 0]);
    }

    #[test]
    fn tells_a_username_prompt_from_a_password_one() {
        // Getting this wrong sends the password into the username field, in
        // clear text, on a protocol that has no other protection.
        assert_eq!(login_prompt("Username: "), Some(LoginPrompt::Username));
        assert_eq!(login_prompt("switch login: "), Some(LoginPrompt::Username));
        assert_eq!(login_prompt("User Name:"), Some(LoginPrompt::Username));
        assert_eq!(login_prompt("Password: "), Some(LoginPrompt::Password));
        assert_eq!(login_prompt("Enter password:"), Some(LoginPrompt::Password));
        assert_eq!(login_prompt("SW1#"), None);
        assert_eq!(login_prompt(""), None);
    }

    /// A banner arrives in pieces, and a piece can end on a line that
    /// names a password or a username. That line is something said: the
    /// password sent after it was taken by the device as the user name,
    /// echoed in clear and kept in its log of failed logins.
    #[test]
    fn a_finished_line_that_names_a_password_is_not_a_question() {
        for said in [
            "Authorised use only.\r\nNever share your password.\r\n",
            "Never share your password.",
            "The default username and password are printed on the label.\r\n",
            "This system logs your username.\r\n",
            "Last login: Thu Jan  1 12:00:00 from 192.0.2.9\r\n",
        ] {
            assert_eq!(login_prompt(said), None, "{said:?}");
        }
        // The line still being written, ending in its colon, is the question.
        assert_eq!(
            login_prompt("Never share your password.\r\nUsername: "),
            Some(LoginPrompt::Username)
        );
        assert_eq!(
            login_prompt("User Access Verification\r\n\r\nPassword:"),
            Some(LoginPrompt::Password)
        );
    }

    #[test]
    fn reads_the_last_line_not_the_banner() {
        // A login banner can mention either word; only the line the device is
        // waiting on counts.
        let banner = "Unauthorised access prohibited.\nThis system logs your username.\nPassword: ";
        assert_eq!(login_prompt(banner), Some(LoginPrompt::Password));
    }
}
