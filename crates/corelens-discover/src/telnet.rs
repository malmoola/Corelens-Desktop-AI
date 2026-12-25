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
use crate::outbox::Outbox;
use crate::ssh::{Credentials, Escalated, Secret, SshError};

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

/// How long a login hears nothing before it types a bare line end at a
/// device that may be waiting for a key.
pub const LOGIN_QUIET: Duration = Duration::from_secs(3);

/// The most bare line ends one login types.
pub const LOGIN_LINE_ENDS: usize = 3;

/// Once a line end has been typed, how long the device must have said
/// nothing before what it said is judged. A device that was only slow may
/// take the line end for an empty answer and ask again; answered at the
/// first asking, the second was read as the login refused. Where the line
/// end was typed at a device that had drawn nothing, the wait is
/// [`LOGIN_QUIET`] until the password has gone: such a line end may still
/// be on its way to a question the device has not drawn yet.
const LOGIN_SETTLE: Duration = Duration::from_secs(1);

/// Whether a login that has heard nothing for [`LOGIN_QUIET`] types a bare
/// line end, given what the device said since the last thing typed and
/// whether anything has been answered yet: a user name, a password, a
/// question answered with nothing, or a notice given its key.
///
/// Where the last line asks for a key, it does. Otherwise only before
/// anything was answered, and only at a device with no line open: a console
/// that draws nothing until a key is pressed. A line still being written is
/// a question of some kind, a user name or a password among them, and a
/// line end there is an empty answer to it. And once anything has been
/// answered, silence is the device at work: a line end typed then would be
/// taken for the next answer, or leave a second prompt behind.
///
/// This is what the device's words allow. Who may type one at a device
/// that only says nothing is the login's to say: [`TelnetDevice::log_in`].
pub fn wants_line_end(said: &str, answered: bool) -> bool {
    if login_prompt(said).is_some() {
        return false;
    }
    if crate::cli::wants_keypress(said) {
        return true;
    }
    let open = said.rsplit('\n').next().unwrap_or("");
    !answered && crate::cli::visible_text(open).trim().is_empty()
}

/// Whether a line the device has finished, in what it said since the last
/// thing typed, asked for a user name. A user-name question the device
/// went on from has had an answer; where the login gave none, a bare line
/// end was that answer, and the question after it is asked of nobody.
pub fn asked_for_a_name(said: &str) -> bool {
    let Some((finished, _open)) = said.rsplit_once('\n') else {
        return false;
    };
    finished
        .split('\n')
        .any(|line| login_prompt(line) == Some(LoginPrompt::Username))
}

/// Whether the device wrote `name` back on a line it has finished since
/// the name was typed: what a device that echoes does with a user name it
/// read at its user-name question, and never with what it read as a
/// password. The line still open is the next question and is not looked at.
pub fn echoed_before_the_question(said: &str, name: &str) -> bool {
    let Some((finished, _open)) = said.rsplit_once('\n') else {
        return false;
    };
    !name.is_empty() && crate::cli::visible_text(finished).contains(name)
}

/// Writes `bytes` to `to`, giving up after `wait` where the connection
/// takes nothing: a device that has stopped reading would hold the write
/// until the operating system gives the connection up.
async fn write_within<W: tokio::io::AsyncWrite + Unpin>(
    to: &mut W,
    bytes: &[u8],
    wait: Duration,
    host: &str,
    port: u16,
) -> Result<(), SshError> {
    match tokio::time::timeout(wait, to.write_all(bytes)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(source)) => Err(SshError::Connect {
            host: host.to_string(),
            port,
            source,
        }),
        Err(_) => Err(SshError::Unanswered {
            host: host.to_string(),
            what: "what was written to it",
            wait,
        }),
    }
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
    /// A login here types a bare line end at a device that has drawn
    /// nothing, as a console line that waits for a key wants: a session
    /// engine's login, and no other.
    wakes: bool,
    /// The device said it echoes what is typed (`WILL ECHO`).
    echoes: bool,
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
    ///
    /// The one login that types a bare line end at a device that has drawn
    /// nothing ([`LOGIN_QUIET`], [`LOGIN_LINE_ENDS`]): a session engine
    /// reaches console lines that wait for a key. [`TelnetDevice::connect`]
    /// and a person's session wait for the device to ask, as they did.
    pub async fn connect_bare(
        host: &str,
        port: u16,
        credentials: &Credentials,
        connect_timeout: Duration,
        login_timeout: Duration,
    ) -> Result<Self, SshError> {
        let mut device =
            Self::dial(host, port, "a saved login", connect_timeout, login_timeout).await?;
        device.wakes = true;
        device.log_in(credentials, false).await?;
        Ok(device)
    }

    /// Writes `bytes` as they are, a literal 0xFF doubled as the protocol
    /// wants. Nothing is logged: the bytes may be a secret.
    ///
    /// The one write here with no limit of its own: the caller that drives
    /// the conversation gives each write its limit, and says a write the
    /// connection took nothing of as that. A second limit of the same
    /// length here would end first as often as not, and say it as a
    /// connection lost.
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

    /// The next bytes the device sends, as they came, its negotiation
    /// answered and taken out, waiting at most `wait`. They are not made
    /// into text here: a description in Latin-1 or GBK is not UTF-8, and
    /// read as it lost every such character before the caller, which knows
    /// what to do with one, saw it. Nothing is logged.
    pub async fn next_bytes(&mut self, wait: Duration) -> crate::ssh::Received {
        use crate::ssh::Received;
        // What the login's last read kept back as the start of a character.
        let held = self.chars.take_held();
        if !held.is_empty() {
            return Received::Data(held);
        }
        match self.read_bytes(tokio::time::Instant::now() + wait).await {
            Ok(bytes) => Received::Data(bytes),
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
            wakes: false,
            echoes: false,
        })
    }

    /// Answers the login exchange, then waits for a prompt.
    ///
    /// A notice held open until a key is pressed is typed a bare line end
    /// after [`LOGIN_QUIET`] of silence, once for each notice. A device
    /// that has drawn nothing is typed one only by a login that wakes a
    /// silent line ([`TelnetDevice::connect_bare`]), and only before
    /// anything was answered. [`LOGIN_LINE_ENDS`] of them at most, and only
    /// where [`wants_line_end`] allows one. The user name and the password
    /// go only to the questions that ask for them.
    ///
    /// A bare line end typed at a device that was only slow to ask is, to
    /// that device, an empty answer to its first question. So once one has
    /// been typed:
    ///
    /// - A password asked for after a user-name question the login did not
    ///   answer is asked of nobody: the line end was taken for the name. It
    ///   is answered with nothing, never with the password, and the login
    ///   waits for the user-name question to come again. At most as many
    ///   such answers as line ends were typed; after that the login stops,
    ///   and not as one the device refused.
    /// - Where the device had drawn nothing when the line end was typed, a
    ///   password asked for with no user-name question in sight is answered
    ///   with nothing the first time as well: a console line may have been
    ///   waiting at a user-name question drawn before the connection. It
    ///   cannot be told from a line password until the device asks again;
    ///   one that then asks for a password with no user name between is
    ///   asking for a line password, and is given the saved one, as a
    ///   device that asks for it straight away always was.
    /// - Until the password has gone, what such a device says is judged
    ///   only after [`LOGIN_QUIET`] of silence, the line end being perhaps
    ///   still unread; a device that said it echoes is given the password
    ///   only where it wrote the user name back before asking for it, since
    ///   a name it read as the answer to another question is not echoed;
    ///   and a user-name question asked again before any password went is
    ///   answered with the name again, not read as a refusal.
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
        // Bare line ends typed so far: at a notice that asked for a key,
        // or at a device that had drawn nothing (`blind`, those alone).
        let mut line_ends = 0;
        let mut blind = 0;
        // A notice was given its key: the device is awake, and silence
        // after it is no reason for another line end.
        let mut key_given = false;
        // Password questions asked of nobody, answered with nothing.
        let mut empty_answers = 0;
        // The last thing typed was such an answer, to a password asked for
        // with no user-name question in sight.
        let mut bare_empty = false;
        // How often the user name was typed again.
        let mut names_again = 0;
        // When the device was last heard, or a line end last typed.
        let mut quiet_since = tokio::time::Instant::now();
        // Why reading stopped while what a line end brought was still being
        // read: said once what did arrive has been judged.
        let mut ended: Option<SshError> = None;

        loop {
            if let Some(e) = ended.take() {
                return Err(e);
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(SshError::NoPrompt {
                    host: self.host.clone(),
                });
            }
            let chunk = match self
                .read_chunk(deadline.min(quiet_since + LOGIN_QUIET))
                .await
            {
                Ok(chunk) => chunk,
                // Nothing for a while, with time left. The password and the
                // user name are never typed here, only a line end, and only
                // where `wants_line_end` allows one: at a notice that asks
                // for a key, whoever logs in, or, from a login that wakes a
                // silent line, at a device that has drawn nothing.
                Err(SshError::CommandTimeout { .. }) if tokio::time::Instant::now() < deadline => {
                    let for_a_key = crate::cli::wants_keypress(&buffer);
                    let answered = sent_user || sent_password || empty_answers > 0 || key_given;
                    if line_ends < LOGIN_LINE_ENDS
                        && (for_a_key || self.wakes)
                        && wants_line_end(&buffer, answered)
                    {
                        line_ends += 1;
                        if for_a_key {
                            key_given = true;
                        } else {
                            blind += 1;
                        }
                        crate::say!(
                            crate::debuglog::Area::Telnet,
                            "{}: nothing for {}s; a line end typed ({line_ends} of {LOGIN_LINE_ENDS})",
                            self.host,
                            LOGIN_QUIET.as_secs(),
                        );
                        self.write_line("").await?;
                        // What was said before it has had its answer: a
                        // notice is given one key, however long the device
                        // then takes over what comes next.
                        buffer.clear();
                    }
                    quiet_since = tokio::time::Instant::now();
                    continue;
                }
                Err(e) => return Err(e),
            };
            buffer.push_str(&chunk);
            quiet_since = tokio::time::Instant::now();
            if line_ends > 0 {
                // What a line end brought is read to its end before it is
                // judged: the question open then is the one answered.
                let settle = if blind > 0 && !sent_password {
                    LOGIN_QUIET
                } else {
                    LOGIN_SETTLE
                };
                loop {
                    let until = deadline.min(tokio::time::Instant::now() + settle);
                    match self.read_chunk(until).await {
                        Ok(more) => {
                            buffer.push_str(&more);
                            quiet_since = tokio::time::Instant::now();
                        }
                        Err(SshError::CommandTimeout { .. }) => break,
                        Err(e) => {
                            ended = Some(e);
                            break;
                        }
                    }
                }
                if tokio::time::Instant::now() >= deadline {
                    continue;
                }
            }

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

            // A bare line end was typed and the saved user name has not
            // gone: a question the device went on from was answered by the
            // line end, with nothing.
            let no_name_given =
                line_ends > 0 && !sent_user && !line_password && !credentials.username.is_empty();
            let name_asked = asked_for_a_name(&buffer);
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
                    bare_empty = false;
                    buffer.clear();
                }
                // Asked for the user name again before any password went,
                // at a device typed a line end while it drew nothing: the
                // name went to a question that was not the user name's (the
                // line end had answered that one). It is no secret, and it
                // is typed again; the device is in step from here.
                Some(LoginPrompt::Username)
                    if blind > 0
                        && sent_user
                        && !sent_password
                        && !line_password
                        && names_again < line_ends =>
                {
                    names_again += 1;
                    crate::say!(
                        crate::debuglog::Area::Telnet,
                        "{}: asked for the user name again before any password; typed again",
                        self.host,
                    );
                    self.write_line(&credentials.username).await?;
                    buffer.clear();
                }
                // A password asked of nobody: never the saved password.
                Some(LoginPrompt::Password)
                    if no_name_given
                        && !sent_password
                        && (name_asked || (blind > 0 && !bare_empty)) =>
                {
                    if empty_answers >= line_ends {
                        crate::say!(
                            crate::debuglog::Area::Telnet,
                            "{}: still asked for a password with no user name given; the login stops",
                            self.host,
                        );
                        return Err(SshError::NoPrompt {
                            host: self.host.clone(),
                        });
                    }
                    empty_answers += 1;
                    bare_empty = !name_asked;
                    crate::say!(
                        crate::debuglog::Area::Telnet,
                        "{}: asked for a password with no user name given; answered with nothing",
                        self.host,
                    );
                    self.write_line("").await?;
                    buffer.clear();
                }
                // The user name was not written back by a device that
                // echoes: it was read as the answer to another question,
                // and this one is not the password's for that name. Nothing
                // is typed; the device says what it made of it.
                Some(LoginPrompt::Password)
                    if blind > 0
                        && sent_user
                        && !sent_password
                        && self.echoes
                        && !echoed_before_the_question(&buffer, &credentials.username) =>
                {
                    crate::say!(
                        crate::debuglog::Area::Telnet,
                        "{}: asked for a password without the user name written back; the password is held",
                        self.host,
                    );
                }
                Some(LoginPrompt::Password) if !sent_password => {
                    self.write_secret_line(credentials.password.expose())
                        .await?;
                    sent_password = true;
                    bare_empty = false;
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
        Ok(self.escalate(password).await? == Escalated::Privileged)
    }

    /// See [`crate::ssh::Device::escalate`].
    pub async fn escalate(&mut self, password: Option<&Secret>) -> Result<Escalated, SshError> {
        if self.prompt.enabled {
            return Ok(Escalated::Privileged);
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
                Err(SshError::CommandTimeout { .. }) => return Ok(Escalated::UserMode),
                Err(e) => return Err(e),
            }
            if let Some(p) = find_prompt(&buffer) {
                self.prompt = p;
                return Ok(Escalated::at(self.prompt.enabled, given, password));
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

    /// Writes `bytes`, giving up after [`crate::ssh::WRITE_WAIT`] where the
    /// connection takes nothing: every write of a login, of a command a
    /// crawl runs, and of an answer to the protocol goes through here.
    async fn put(&mut self, bytes: &[u8]) -> Result<(), SshError> {
        write_within(
            &mut self.stream,
            bytes,
            crate::ssh::WRITE_WAIT,
            &self.host,
            self.port,
        )
        .await
    }

    async fn write_line(&mut self, text: &str) -> Result<(), SshError> {
        self.put(format!("{text}\r\n").as_bytes()).await
    }

    /// A line that is a password: the copy made to send it with its line
    /// end is overwritten once it has gone, where a formatted string would
    /// be left in freed memory.
    async fn write_secret_line(&mut self, secret: &str) -> Result<(), SshError> {
        let mut line = zeroize::Zeroizing::new(Vec::with_capacity(secret.len() + 2));
        line.extend_from_slice(secret.as_bytes());
        line.extend_from_slice(b"\r\n");
        self.put(&line).await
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
                // Said by what was being read when it went quiet: the
                // command by its name, or the login.
                Err(SshError::CommandTimeout {
                    host, last_seen, ..
                }) => {
                    return Err(SshError::CommandTimeout {
                        host,
                        command: command.unwrap_or(crate::ssh::LOGIN_READ).to_string(),
                        last_seen,
                    })
                }
                Err(e) => return Err(e),
            }
            doubted = None;
            if is_paging(&buffer) {
                self.put(b" ").await?;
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

    /// One read as text, with the protocol's commands answered and removed:
    /// what the login, a crawl's commands and a person's session read.
    async fn read_chunk(&mut self, deadline: tokio::time::Instant) -> Result<String, SshError> {
        let bytes = self.read_bytes(deadline).await?;
        Ok(self.chars.text(&bytes))
    }

    /// One read as the bytes that came, with the protocol's commands
    /// answered and removed and nothing else done to them.
    async fn read_bytes(&mut self, deadline: tokio::time::Instant) -> Result<Vec<u8>, SshError> {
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
        // Agreed to only where the device offered it.
        if reply.chunks(3).any(|c| c == [IAC, DO, OPT_ECHO]) {
            self.echoes = true;
        }
        self.size_if_agreed(&mut reply);
        if !reply.is_empty() {
            self.put(&reply).await?;
        }
        Ok(text)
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
    /// What is to be written: answers owed to the device, and what was
    /// typed. Written without waiting, so a read can be dropped part-way
    /// without losing any and a device that takes nothing is still read.
    owed: Outbox,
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
            owed: Outbox::default(),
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
            self.flush().ok()?;
            let wanted = if self.owed.is_empty() {
                tokio::io::Interest::READABLE
            } else {
                tokio::io::Interest::READABLE | tokio::io::Interest::WRITABLE
            };
            if !self.device.stream.ready(wanted).await.ok()?.is_readable() {
                continue;
            }
            let mut raw = [0u8; 4096];
            let read = match self.device.stream.try_read(&mut raw) {
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
                Ok(0) | Err(_) => return None,
                Ok(n) => n,
            };
            let mut input = std::mem::take(&mut self.device.pending);
            input.extend_from_slice(&raw[..read]);
            let (text, mut reply, partial) = negotiate_with(&input, true);
            self.device.pending = partial;
            self.device.size_if_agreed(&mut reply);
            self.owed.push(&reply);
            self.flush().ok()?;
            if !text.is_empty() {
                return Some(text);
            }
        }
    }

    /// Writes what is owed as far as the connection takes it now. An error
    /// where the connection has gone.
    fn flush(&mut self) -> std::io::Result<()> {
        while !self.owed.is_empty() {
            match self.device.stream.try_write(self.owed.rest()) {
                Ok(n) => self.owed.wrote(n),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(()),
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Writes these after what is owed, as far as the device takes them
    /// now; the rest goes while the session is read.
    async fn write(&mut self, bytes: &[u8]) -> Result<(), SshError> {
        self.owed.push(bytes);
        // The connection says whether it takes more only once it has been
        // asked: a socket just opened has not been.
        let _ = tokio::time::timeout(Duration::ZERO, self.device.stream.writable()).await;
        self.flush().map_err(|source| SshError::Connect {
            host: self.device.host.clone(),
            port: self.device.port,
            source,
        })
    }

    /// How much of what was typed the device has not taken yet.
    pub fn waiting(&self) -> crate::outbox::Waiting {
        self.owed.waiting()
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

    /// A bare line end goes to a device that is asking for nothing, or for
    /// a key: never to a user name or a password question, nor to any other
    /// line still being written, where it would be an empty answer.
    #[test]
    fn a_line_end_is_typed_only_where_nothing_is_being_asked() {
        // A console that has drawn nothing, or finished lines and no more.
        assert!(wants_line_end("", false));
        assert!(wants_line_end("Connected to line 7.\r\n", false));
        assert!(wants_line_end("\u{1b}[2J\u{1b}[H", false));
        // A line that asks for a key, before the login and after it.
        assert!(wants_line_end(
            "Authorised use only.\r\n\r\nPress any key to continue",
            false
        ));
        assert!(wants_line_end(
            "Welcome back.\r\nPress any key to continue",
            true
        ));
        // Never while a user name or a password is asked for.
        for question in [
            "Username: ",
            "switch login: ",
            "Password: ",
            "\r\nUser Access Verification\r\n\r\nPassword:",
        ] {
            assert!(!wants_line_end(question, false), "{question:?}");
            assert!(!wants_line_end(question, true), "{question:?}");
        }
        // Nor at a line still being written that asks in other words, or
        // is not all there yet.
        for open in [
            "User: ",
            "Do you accept? [yes/no]",
            "Enter your passcode",
            "Loading",
        ] {
            assert!(!wants_line_end(open, false), "{open:?}");
        }
        // Nor at silence once a name or a password was given: the device
        // is checking it.
        assert!(!wants_line_end("", true));
        assert!(!wants_line_end("\r\n", true));
    }

    /// A user-name question the device went on from was answered by
    /// something: where the login typed only a bare line end, by that. Only
    /// a line the device has finished counts, and only one that asked: the
    /// question still open has no answer yet, and a line that names a user
    /// is not a question.
    #[test]
    fn a_user_name_question_the_device_went_on_from_is_told_from_one_still_open() {
        for said in [
            "Username: \r\nPassword: ",
            "\r\nUser Access Verification\r\n\r\nUsername: \r\nPassword: ",
            "\r\n% Login invalid\r\n\r\nswitch login: \r\nPassword:",
            "User Name:\r\n\r\nPassword: ",
        ] {
            assert!(asked_for_a_name(said), "{said:?}");
        }
        for said in [
            "",
            "Username: ",
            "\r\nPassword: ",
            "\r\nUser Access Verification\r\n\r\nPassword: ",
            "This system logs your username.\r\nPassword: ",
            "Last login: Thu Jan  1 12:00:00 from 192.0.2.9\r\nPassword: ",
            "Password: \r\nPassword: ",
        ] {
            assert!(!asked_for_a_name(said), "{said:?}");
        }
    }

    /// A device that echoes writes a user name back when it read it at its
    /// user-name question, before it asks for the password. The name on
    /// the line still open, or nowhere, is not that.
    #[test]
    fn a_user_name_written_back_is_looked_for_before_the_question() {
        assert!(echoed_before_the_question("netops\r\nPassword: ", "netops"));
        assert!(echoed_before_the_question(
            "\u{1b}[0mnetops\r\n\r\nPassword: ",
            "netops"
        ));
        for said in [
            "\r\nPassword: ",
            "Password: ",
            "",
            "\r\nPassword for netops: ",
            "\r\n% Login invalid\r\n\r\nUsername: ",
        ] {
            assert!(!echoed_before_the_question(said, "netops"), "{said:?}");
        }
        // No name, nothing to look for.
        assert!(!echoed_before_the_question("\r\nPassword: ", ""));
    }

    /// A write the connection takes nothing of gives up and says so, where
    /// it waited for the operating system to give the connection up.
    #[tokio::test(start_paused = true)]
    async fn a_write_the_connection_takes_nothing_of_gives_up() {
        let wait = crate::ssh::WRITE_WAIT;
        // A pipe that holds eight bytes, and nobody reading its far end.
        let (mut near, _far) = tokio::io::duplex(8);
        let started = tokio::time::Instant::now();
        let err = write_within(&mut near, &[b'x'; 64], wait, "192.0.2.7", 23)
            .await
            .expect_err("nothing takes the rest of it");
        assert!(
            matches!(&err, SshError::Unanswered { host, wait: waited, .. }
                if host == "192.0.2.7" && *waited == wait),
            "{err:?}"
        );
        let waited = started.elapsed();
        assert!(
            waited >= wait && waited < wait + Duration::from_secs(1),
            "{waited:?}"
        );

        // What the connection does take is written, all of it.
        let (mut near, mut far) = tokio::io::duplex(8);
        let reader = tokio::spawn(async move {
            let mut all = Vec::new();
            far.read_to_end(&mut all).await.unwrap();
            all
        });
        write_within(&mut near, &[b'x'; 64], wait, "192.0.2.7", 23)
            .await
            .expect("it is read as it is written");
        drop(near);
        assert_eq!(reader.await.unwrap(), vec![b'x'; 64]);
    }

    #[test]
    fn reads_the_last_line_not_the_banner() {
        // A login banner can mention either word; only the line the device is
        // waiting on counts.
        let banner = "Unauthorised access prohibited.\nThis system logs your username.\nPassword: ";
        assert_eq!(login_prompt(banner), Some(LoginPrompt::Password));
    }
}
