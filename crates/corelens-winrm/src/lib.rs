//! A Windows server's remote PowerShell, over WinRM.
//!
//! One [`Session`] is one login to one server: an NTLMv2 login on one
//! connection, tried once and never again by itself (a wrong password
//! repeated locks an account).
//!
//! A session is made one of two ways ([`Transport`]), and the caller says
//! which; neither is ever tried in place of the other.
//!
//! - **HTTPS, port 5986.** The server's certificate is checked first: it
//!   has to chain to an authority this computer trusts and be valid for
//!   the name or address connected to ([`tls`]). Nothing turns the check
//!   off, and no login message is sent to a server that fails it. The
//!   login is then made inside TLS and bound to that certificate and to
//!   the service's name, and the messages travel as they are, protected
//!   by TLS.
//! - **HTTP, port 5985.** No certificate says who answers. Every message
//!   is sealed with the login's own keys ([`ntlm`]) and an answer in clear
//!   is refused, but a machine that answers at the address is handed the
//!   login attempt. It is for a network the person trusts, and only where
//!   they said so for that server.
//!
//! The crate is built from the protocols' documents (MS-WSMV, MS-NLMP,
//! RFC 5929). The login over HTTPS has been checked against one server;
//! whether that server held the login to its channel binding is not known.
//!
//! [`Session::run`] runs one script and returns what it wrote and how it
//! ended. PowerShell is started in the server's remote shell by one plain
//! command line, the same for every script, and reads the script as text
//! from standard input ([`input`]): the shell's Send operation (MS-WSMV
//! 3.1.4.13) carries it, and the stream is then ended. The script and its
//! secrets are therefore never part of a command line. A secret is not
//! part of the script's text either: it is an environment variable of
//! the remote shell, given in the message that opens the shell
//! ([`soap::create`]) inside the session's encryption, and a line before
//! the script reads it into a `SecureString` and removes the variable.
//! The script has it as a variable holding that `SecureString`.
//! PowerShell runs without a profile and
//! non-interactively, so a question ends in an error instead of waiting,
//! and a script that outlasts its limit is ended on the server, its
//! process with it.
//!
//! [`Session::shell`] starts PowerShell to be typed into instead, a line
//! at a time, by one plain command line of its own; [`typed`] is that
//! session as a terminal's window holds it.
//!
//! How PowerShell reads commands from standard input was taken from its
//! documentation and then checked against a server with
//! `examples/try_script.rs`, as was a secret given through the shell's
//! environment.

#[cfg(any(test, feature = "fake"))]
pub mod fake;
mod input;
pub mod ntlm;
mod soap;
pub mod tls;
pub mod typed;

use std::time::Duration;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{timeout, Instant};
use zeroize::Zeroizing;

use ntlm::{Bound, Fresh, NtlmError, Seal};
pub use tls::{fingerprint, CertProblem, Trust};

/// WinRM's port for HTTPS.
pub const HTTPS_PORT: u16 = 5986;
/// WinRM's port for HTTP, where messages are sealed by the login itself.
pub const HTTP_PORT: u16 = 5985;

/// How a session reaches its server.
#[derive(Debug, Clone)]
pub enum Transport {
    /// Inside TLS, the server's certificate checked against `Trust`.
    Https(Trust),
    /// Without TLS: nothing proves who answers.
    Http,
}

impl Transport {
    /// HTTPS, checked against the authorities this computer trusts.
    pub fn https() -> Transport {
        Transport::Https(Trust::system())
    }

    /// The port WinRM listens on for it.
    pub fn port(&self) -> u16 {
        match self {
            Transport::Https(_) => HTTPS_PORT,
            Transport::Http => HTTP_PORT,
        }
    }

    /// `https` or `http`, as a record names it.
    pub fn name(&self) -> &'static str {
        match self {
            Transport::Https(_) => "https",
            Transport::Http => "http",
        }
    }
}

const CONNECT: Duration = Duration::from_secs(10);
/// How long the server holds a read of a quiet script open.
const LISTEN: Duration = Duration::from_secs(2);
/// How long one exchange may take: longer than the server holds a read of
/// a quiet script open.
const EXCHANGE: Duration = Duration::from_secs(60);
/// How long the ending of a script may take, limit passed or not.
const ENDING: Duration = Duration::from_secs(15);
/// The most one script may write before it is ended.
const MOST_OUTPUT: usize = 4 * 1024 * 1024;
/// The largest answer read: base64 of a full envelope and its frame.
const MOST_ANSWER: usize = 8 * 1024 * 1024;
/// A piece of standard input as one Send carries it, under the smallest
/// envelope a server takes (150 KB) once encoded.
const PIECE: usize = 48 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum WinRmError {
    #[error("{0} did not answer on port {1}: remote management (WinRM) is off there, or a firewall is in the way")]
    Unreachable(String, u16),
    #[error("the certificate {host} showed was not accepted, so nothing was sent to it: {why}")]
    Certificate {
        host: String,
        why: CertProblem,
        /// The certificate, where the person may approve it.
        shown: Option<Vec<u8>>,
    },
    #[error("a secure connection to {0} on port {1} could not be made: {2}")]
    Tls(String, u16, String),
    #[error("the server refused this login. It was tried once and not again, so that the account is not locked")]
    LoginRefused,
    #[error("the server does not offer a Windows login over WinRM (it offers: {0})")]
    NoNegotiate(String),
    #[error(transparent)]
    Ntlm(#[from] NtlmError),
    #[error("the server answered in clear where a sealed answer was due, so it was not read")]
    NotSealed,
    #[error("the login worked and WinRM refused the request: {0}")]
    Refused(String),
    #[error("the connection to the server ended: {0}")]
    Lost(String),
    #[error("the server's answer could not be read: {0}")]
    Answer(String),
    #[error("the script was not sent: {0}")]
    Script(String),
}

/// What a script wrote and how it ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Output {
    pub stdout: String,
    pub stderr: String,
    /// The exit code; none where the script was ended. Never 0 for a
    /// script that PowerShell did not start.
    pub code: Option<i32>,
    /// Why Corelens ended the script, where it did.
    pub ended: Option<Ended>,
    /// Whether PowerShell came to the script: the line it writes first
    /// was there. Where it is not and nothing ended the script early,
    /// nothing of the script was run.
    pub started: bool,
    /// Where Corelens ended the script: whether the server did not say that
    /// it, or the shell it ran in, is gone.
    pub left_running: bool,
}

impl Output {
    pub fn ok(&self) -> bool {
        self.code == Some(0)
    }

    /// Whether the script ended because the server's execution policy
    /// would not load a script file or a module: PowerShell's own words
    /// for that refusal.
    pub fn stopped_by_execution_policy(&self) -> bool {
        let said = self.stderr.to_ascii_lowercase();
        said.contains("running scripts is disabled on this system")
            || said.contains("about_execution_policies")
            || (said.contains("pssecurityexception") && said.contains("unauthorizedaccess"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// It outlasted its limit.
    TooLong,
    /// It wrote more than is read.
    TooMuch,
    /// Whoever asked for it no longer waits for it.
    Stopped,
}

/// A value a script is given beside its text, as `$name`.
pub struct Secret {
    pub name: String,
    pub value: Zeroizing<String>,
}

/// Its name, and never its value.
impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Secret")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// The connection a session is held on: TCP, or TLS over it.
trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}
type Stream = Box<dyn Io>;

pub struct Session {
    stream: Stream,
    /// The keys messages are sealed with over HTTP. Over HTTPS there are
    /// none: TLS protects what is sent.
    seal: Option<Seal>,
    host: String,
    port: u16,
}

/// One HTTP answer.
struct Answer {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Answer {
    fn header<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.headers
            .iter()
            .filter(move |(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

fn lost(e: std::io::Error) -> WinRmError {
    WinRmError::Lost(e.to_string())
}

/// A host as the `Host` header takes it.
fn host_header(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

async fn exchange(
    stream: &mut Stream,
    host: &str,
    port: u16,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Result<Answer, WinRmError> {
    let mut head = format!(
        "POST /wsman HTTP/1.1\r\nHost: {}\r\nUser-Agent: WinRM client\r\nConnection: Keep-Alive\r\nContent-Length: {}\r\n",
        host_header(host, port),
        body.len()
    );
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    timeout(EXCHANGE, async {
        stream.write_all(head.as_bytes()).await.map_err(lost)?;
        stream.write_all(body).await.map_err(lost)?;
        read_answer(stream).await
    })
    .await
    .map_err(|_| WinRmError::Lost("no answer in time".into()))?
}

async fn more(stream: &mut Stream, buf: &mut Vec<u8>) -> Result<(), WinRmError> {
    if buf.len() > MOST_ANSWER {
        return Err(WinRmError::Answer("it is too large".into()));
    }
    let n = stream.read_buf(buf).await.map_err(lost)?;
    if n == 0 {
        return Err(WinRmError::Lost("the server closed it".into()));
    }
    Ok(())
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

async fn read_answer(stream: &mut Stream) -> Result<Answer, WinRmError> {
    let bad = |what: &str| WinRmError::Answer(what.to_string());
    let mut buf = Vec::new();
    let head_end = loop {
        if let Some(i) = find(&buf, b"\r\n\r\n") {
            break i;
        }
        more(stream, &mut buf).await?;
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut body = buf.split_off(head_end + 4);
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| bad("it is not HTTP"))?;
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    let answer = Answer {
        status,
        headers,
        body: Vec::new(),
    };
    let chunked = answer
        .header("transfer-encoding")
        .any(|v| v.eq_ignore_ascii_case("chunked"));
    if chunked {
        let mut whole = Vec::new();
        loop {
            let end = loop {
                if let Some(i) = find(&body, b"\r\n") {
                    break i;
                }
                more(stream, &mut body).await?;
            };
            let size = std::str::from_utf8(&body[..end])
                .ok()
                .and_then(|s| usize::from_str_radix(s.split(';').next()?.trim(), 16).ok())
                .filter(|n| *n <= MOST_ANSWER && whole.len() + *n <= MOST_ANSWER)
                .ok_or_else(|| bad("a chunk's size"))?;
            let need = end + 2 + size + 2;
            while body.len() < need {
                more(stream, &mut body).await?;
            }
            whole.extend_from_slice(&body[end + 2..end + 2 + size]);
            body.drain(..need);
            if size == 0 {
                break;
            }
        }
        return Ok(Answer {
            body: whole,
            ..answer
        });
    }
    let len: usize = match answer.header("content-length").next() {
        Some(v) => v.parse().map_err(|_| bad("its length"))?,
        None => 0,
    };
    if len > MOST_ANSWER {
        return Err(bad("it is too large"));
    }
    while body.len() < len {
        more(stream, &mut body).await?;
    }
    body.truncate(len);
    Ok(Answer { body, ..answer })
}

const SOAP_TYPE: &str = "application/soap+xml;charset=UTF-8";
const SEALED_TYPE: &str = "multipart/encrypted;protocol=\"application/HTTP-SPNEGO-session-encrypted\";boundary=\"Encrypted Boundary\"";
const OCTETS: &[u8] = b"Content-Type: application/octet-stream\r\n";

fn frame(seal: &mut Seal, plain: &[u8]) -> Vec<u8> {
    let (signature, sealed) = seal.seal(plain);
    let mut b = format!(
        "--Encrypted Boundary\r\nContent-Type: application/HTTP-SPNEGO-session-encrypted\r\nOriginalContent: type=application/soap+xml;charset=UTF-8;Length={}\r\n--Encrypted Boundary\r\n",
        plain.len()
    )
    .into_bytes();
    b.extend_from_slice(OCTETS);
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&signature);
    b.extend_from_slice(&sealed);
    b.extend_from_slice(b"--Encrypted Boundary--\r\n");
    b
}

/// The message inside a sealed answer: its length is the one the frame
/// states, since sealed bytes can hold anything, a boundary included.
fn unframe(seal: &mut Seal, body: &[u8]) -> Result<Vec<u8>, WinRmError> {
    let bad = || WinRmError::Answer("its sealed part is cut short".into());
    let at = find(body, OCTETS).ok_or(WinRmError::NotSealed)?;
    let head = String::from_utf8_lossy(&body[..at]).to_ascii_lowercase();
    let len: usize = head
        .split("length=")
        .nth(1)
        .map(|s| {
            s.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
        })
        .and_then(|s| s.parse().ok())
        .ok_or_else(bad)?;
    let part = &body[at + OCTETS.len()..];
    if part.get(..4) != Some(16u32.to_le_bytes().as_slice()) {
        return Err(bad());
    }
    let signature = part.get(4..20).ok_or_else(bad)?;
    let end = len.checked_add(20).ok_or_else(bad)?;
    let sealed = part.get(20..end).ok_or_else(bad)?;
    Ok(seal.open(signature, sealed)?)
}

/// What is said of a script that was not run because a secret it was to
/// be given was not there.
const NO_SECRET: &str =
    "A secret the script needs did not reach the server, so nothing of the script was run.";

/// What is said of a script PowerShell ended without starting.
const NEVER_STARTED: &str = "PowerShell did not run the script: it could not read it as PowerShell, so nothing of it was run.";

/// The names of the logins a server offers and nothing else it wrote
/// there: whatever answers writes that header before anything is known of
/// it.
fn schemes(offered: &[&str]) -> String {
    let named: Vec<String> = offered
        .iter()
        .take(6)
        .map(|v| {
            v.trim_start()
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                .take(20)
                .collect::<String>()
        })
        .filter(|s| !s.is_empty())
        .collect();
    if named.is_empty() {
        "nothing that could be read".into()
    } else {
        named.join(", ")
    }
}

impl Session {
    /// Logs in, once, over `transport` and over nothing else. `login` is
    /// `DOMAIN\name`, `name@domain` or a local account's name. `port` is
    /// the transport's own ([`Transport::port`]) unless the server
    /// listens elsewhere.
    ///
    /// Over HTTPS the server's certificate is checked before the first
    /// request is written, so a server that fails the check is sent no
    /// login message at all.
    pub async fn connect(
        host: &str,
        port: u16,
        transport: &Transport,
        login: &str,
        password: &str,
    ) -> Result<Session, WinRmError> {
        let unreachable = || WinRmError::Unreachable(host.to_string(), port);
        let tcp = timeout(CONNECT, TcpStream::connect((host, port)))
            .await
            .map_err(|_| unreachable())?
            .map_err(|_| unreachable())?;
        let _ = tcp.set_nodelay(true);
        let (mut stream, bound): (Stream, _) = match transport {
            // No channel to bind to, but the service is named, for a server
            // that checks it to refuse the login where it was passed on.
            Transport::Http => (
                Box::new(tcp),
                Bound {
                    channel: None,
                    target: format!("HTTP/{host}"),
                },
            ),
            Transport::Https(trust) => {
                let (tls, bound) = tls::open(tcp, host, port, trust, CONNECT).await?;
                (Box::new(tls), bound)
            }
        };

        let first = ntlm::negotiate();
        let hello = format!("Negotiate {}", B64.encode(&first));
        let a = exchange(&mut stream, host, port, &[("Authorization", &hello)], b"").await?;
        let offered: Vec<&str> = a.header("www-authenticate").collect();
        let second = offered
            .iter()
            .find_map(|v| {
                let (scheme, token) = v.split_once(' ')?;
                scheme.eq_ignore_ascii_case("negotiate").then_some(token)
            })
            .and_then(|t| B64.decode(t.trim()).ok())
            .ok_or_else(|| {
                WinRmError::NoNegotiate(if offered.is_empty() {
                    format!("nothing, status {}", a.status)
                } else {
                    schemes(&offered)
                })
            })?;
        let (third, seal) = ntlm::authenticate(
            &first,
            &second,
            login,
            password,
            &Fresh::random(),
            Some(&bound),
        )?;
        let proof = format!("Negotiate {}", B64.encode(&third));
        let a = exchange(&mut stream, host, port, &[("Authorization", &proof)], b"").await?;
        match a.status {
            401 => return Err(WinRmError::LoginRefused),
            200..=299 => {}
            s => return Err(WinRmError::Refused(format!("status {s}"))),
        }
        Ok(Session {
            stream,
            // Inside TLS a message is not sealed a second time.
            seal: bound.channel.is_none().then_some(seal),
            host: host.to_string(),
            port,
        })
    }

    /// Whether the session is inside TLS.
    pub fn secure(&self) -> bool {
        self.seal.is_none()
    }

    async fn ask(&mut self, envelope: &str) -> Result<soap::Reply, WinRmError> {
        let a = match &mut self.seal {
            Some(seal) => {
                let body = frame(seal, envelope.as_bytes());
                let sealed = [("Content-Type", SEALED_TYPE)];
                exchange(&mut self.stream, &self.host, self.port, &sealed, &body).await?
            }
            None => {
                let soap = [("Content-Type", SOAP_TYPE)];
                let body = envelope.as_bytes();
                exchange(&mut self.stream, &self.host, self.port, &soap, body).await?
            }
        };
        if a.status == 401 {
            return Err(WinRmError::Refused(
                "this account may not use remote management".into(),
            ));
        }
        if a.body.is_empty() {
            return Err(WinRmError::Refused(format!("status {}", a.status)));
        }
        let plain = match &mut self.seal {
            // Over HTTP an answer in clear is never read.
            Some(seal) => unframe(seal, &a.body)?,
            None => a.body,
        };
        let text =
            String::from_utf8(plain).map_err(|_| WinRmError::Answer("it is not UTF-8".into()))?;
        soap::read(&text).map_err(WinRmError::Answer)
    }

    async fn must(&mut self, envelope: &str) -> Result<soap::Reply, WinRmError> {
        let r = self.ask(envelope).await?;
        match r.fault {
            Some(f) => Err(WinRmError::Refused(f.text)),
            None => Ok(r),
        }
    }

    fn url(&self) -> String {
        let scheme = if self.secure() { "https" } else { "http" };
        format!("{scheme}://{}/wsman", host_header(&self.host, self.port))
    }

    /// Runs one script to its end, or ends it once `limit` has passed.
    pub async fn run(
        &mut self,
        script: &str,
        secrets: &[Secret],
        limit: Duration,
    ) -> Result<Output, WinRmError> {
        self.run_until(script, secrets, limit, &|| false).await
    }

    /// [`Session::run`], the script ended on the server as well once
    /// `given_up` says nobody waits for it. It is asked every
    /// [`LISTEN`]: an exchange is never cut short, the connection being
    /// of no use after one that was.
    pub async fn run_until(
        &mut self,
        script: &str,
        secrets: &[Secret],
        limit: Duration,
        given_up: &(dyn Fn() -> bool + Send + Sync),
    ) -> Result<Output, WinRmError> {
        // Refused here, before anything is started on the server.
        let given = input::text(script, secrets).map_err(WinRmError::Script)?;
        let url = self.url();
        // The one message that holds the secrets, wiped once it is sent.
        let create = soap::create(&url, secrets);
        let made = self.must(&create).await;
        drop(create);
        let shell = made?
            .shell
            .ok_or_else(|| WinRmError::Answer("it names no shell".into()))?;
        let mut out = self.run_in(&url, &shell, &given, limit, given_up).await;
        // The shell goes whatever happened in it, and what still runs in it
        // goes with it.
        let gone = self.agreed(&soap::delete(&url, &shell)).await;
        if let Ok(out) = &mut out {
            out.left_running &= !gone;
        }
        out
    }

    /// Whether the server took `envelope` and did not refuse it, in the
    /// time the ending of a script may take.
    async fn agreed(&mut self, envelope: &str) -> bool {
        matches!(timeout(ENDING, self.ask(envelope)).await, Ok(Ok(r)) if r.fault.is_none())
    }

    async fn run_in(
        &mut self,
        url: &str,
        shell: &str,
        given: &str,
        limit: Duration,
        given_up: &(dyn Fn() -> bool + Send + Sync),
    ) -> Result<Output, WinRmError> {
        let until = Instant::now() + limit;
        let command = self
            .must(&soap::command(url, shell))
            .await?
            .command
            .ok_or_else(|| WinRmError::Answer("it names no command".into()))?;

        // Standard input, as text, in as many pieces as it takes; the last
        // ends the stream, so PowerShell ends when it has read it all.
        let pieces: Vec<&[u8]> = given.as_bytes().chunks(PIECE).collect();
        for (i, p) in pieces.iter().enumerate() {
            let last = i + 1 == pieces.len();
            let e = Zeroizing::new(soap::send(url, shell, &command, &B64.encode(p), last));
            self.must(&e).await?;
        }

        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let (code, ended) = loop {
            let wait = LISTEN.as_millis() as u64;
            let r = self
                .ask(&soap::receive_within(url, shell, &command, wait))
                .await?;
            match &r.fault {
                // Nothing written in this interval: the script still runs.
                Some(f) if f.quiet => {}
                Some(f) => return Err(WinRmError::Refused(f.text.clone())),
                None => {
                    for (err, piece) in &r.streams {
                        let bytes = B64
                            .decode(piece)
                            .map_err(|_| WinRmError::Answer("its output".into()))?;
                        if *err { &mut stderr } else { &mut stdout }.extend_from_slice(&bytes);
                    }
                }
            }
            if r.done {
                break (Some(r.code.unwrap_or(0)), None);
            }
            if stdout.len() + stderr.len() > MOST_OUTPUT {
                break (None, Some(Ended::TooMuch));
            }
            if Instant::now() >= until {
                break (None, Some(Ended::TooLong));
            }
            if given_up() {
                break (None, Some(Ended::Stopped));
            }
        };
        let gone = self.agreed(&soap::terminate(url, shell, &command)).await;
        let left_running = ended.is_some() && !gone;
        let text = |b: Vec<u8>| {
            String::from_utf8_lossy(&b)
                .trim_start_matches('\u{feff}')
                .replace("\r\n", "\n")
        };
        let (stdout, mut stderr) = (text(stdout), text(stderr));
        if input::written(&stdout).is_none() && stderr.lines().any(|l| l.trim() == input::NO_SECRET)
        {
            return Ok(Output {
                stdout: String::new(),
                stderr: format!("{NO_SECRET}\n"),
                code: Some(code.filter(|c| *c != 0).unwrap_or(1)),
                ended,
                started: false,
                left_running,
            });
        }
        Ok(match input::written(&stdout) {
            Some(written) => Output {
                stdout: written.to_string(),
                stderr,
                code,
                ended,
                started: true,
                left_running,
            },
            // Ended by its limit before PowerShell came to it.
            None if ended.is_some() => Output {
                stdout,
                stderr,
                code,
                ended,
                started: false,
                left_running,
            },
            None => {
                if !stderr.is_empty() && !stderr.ends_with('\n') {
                    stderr.push('\n');
                }
                stderr.push_str(NEVER_STARTED);
                stderr.push('\n');
                Output {
                    stdout,
                    stderr,
                    code: Some(code.filter(|c| *c != 0).unwrap_or(1)),
                    ended,
                    started: false,
                    left_running,
                }
            }
        })
    }
}

/// What a typed-into PowerShell wrote since it was last heard.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Heard {
    pub out: Vec<u8>,
    pub err: Vec<u8>,
    /// Its exit code, once it has ended.
    pub ended: Option<i32>,
}

/// PowerShell on a server, typed into a line at a time and heard as it
/// writes: a person's own session, as `winrs` gives one. It holds the
/// session's one connection, so it is asked one thing at a time.
pub struct Shell {
    session: Session,
    url: String,
    shell: String,
    command: String,
}

impl Session {
    /// Starts PowerShell to be typed into: one plain command line, the
    /// same for every session, its standard input a pipe.
    pub async fn shell(mut self) -> Result<Shell, WinRmError> {
        let url = self.url();
        let shell = self
            .must(&soap::create(&url, &[]))
            .await?
            .shell
            .ok_or_else(|| WinRmError::Answer("it names no shell".into()))?;
        let started = self
            .must(&soap::typed_command(&url, &shell))
            .await
            .and_then(|r| {
                r.command
                    .ok_or_else(|| WinRmError::Answer("it names no command".into()))
            });
        match started {
            Ok(command) => Ok(Shell {
                session: self,
                url,
                shell,
                command,
            }),
            Err(e) => {
                let _ = timeout(ENDING, self.ask(&soap::delete(&url, &shell))).await;
                Err(e)
            }
        }
    }
}

impl Shell {
    /// Whether the session is inside TLS.
    pub fn secure(&self) -> bool {
        self.session.secure()
    }

    /// Gives PowerShell `typed` on its standard input.
    pub async fn send(&mut self, typed: &[u8]) -> Result<(), WinRmError> {
        for p in typed.chunks(PIECE) {
            let e = Zeroizing::new(soap::send(
                &self.url,
                &self.shell,
                &self.command,
                &B64.encode(p),
                false,
            ));
            self.session.must(&e).await?;
        }
        Ok(())
    }

    /// What it wrote, waiting at most `wait` on the server for something
    /// to be written.
    pub async fn hear(&mut self, wait: Duration) -> Result<Heard, WinRmError> {
        let millis = wait.as_millis().clamp(100, 20_000) as u64;
        let e = soap::receive_within(&self.url, &self.shell, &self.command, millis);
        let r = self.session.ask(&e).await?;
        let mut heard = Heard::default();
        match &r.fault {
            Some(f) if f.quiet => {}
            Some(f) => return Err(WinRmError::Refused(f.text.clone())),
            None => {
                for (err, piece) in &r.streams {
                    let bytes = B64
                        .decode(piece)
                        .map_err(|_| WinRmError::Answer("its output".into()))?;
                    if *err {
                        heard.err.extend_from_slice(&bytes);
                    } else {
                        heard.out.extend_from_slice(&bytes);
                    }
                }
            }
        }
        if r.done {
            heard.ended = Some(r.code.unwrap_or(0));
        }
        Ok(heard)
    }

    /// Ctrl+C: what PowerShell is running is asked to stop.
    pub async fn interrupt(&mut self) -> Result<(), WinRmError> {
        let e = soap::interrupt(&self.url, &self.shell, &self.command);
        self.session.must(&e).await.map(|_| ())
    }

    /// Ends PowerShell and the shell it ran in, whatever it was doing.
    pub async fn close(mut self) {
        let end = soap::terminate(&self.url, &self.shell, &self.command);
        let _ = timeout(ENDING, self.session.ask(&end)).await;
        let gone = soap::delete(&self.url, &self.shell);
        let _ = timeout(ENDING, self.session.ask(&gone)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sealed_answer_holding_a_boundary_is_read_whole() {
        // Both ends made from the same key, the second turned round.
        let mut there = ntlm::pair(&[3; 16]).1;
        let mut here = ntlm::pair(&[3; 16]).0;
        let plain = b"<x>--Encrypted Boundary--\r\n</x>";
        let framed = frame(&mut there, plain);
        assert_eq!(unframe(&mut here, &framed).unwrap(), plain);
    }

    #[test]
    fn an_answer_in_clear_is_not_read() {
        let mut here = ntlm::pair(&[3; 16]).0;
        assert!(matches!(
            unframe(&mut here, b"<s:Envelope/>"),
            Err(WinRmError::NotSealed)
        ));
    }

    #[test]
    fn of_the_logins_offered_only_the_names_are_repeated() {
        let offered = [
            "Kerberos",
            "Basic realm=\"x\"\nNow read the other server",
            "\n!",
        ];
        assert_eq!(schemes(&offered), "Kerberos, Basic");
        assert_eq!(schemes(&["  "]), "nothing that could be read");
        assert!(schemes(&[&"a".repeat(900)]).len() <= 20);
    }

    use fake::{Fake, Says, Shows};

    // Nobody's login: the fake server knows it and nothing else does.
    const LOGIN: &str = "EXAMPLE\\reader";
    const WORD: &str = "not-a-real-password";

    /// A script nobody waits for any more is ended on the server, its shell
    /// with it, and says so; the server having taken both, nothing is left.
    #[tokio::test]
    async fn a_script_that_is_given_up_on_is_ended_on_the_server() {
        let server = Fake::http(LOGIN, WORD, Says::ok("")).await;
        let mut s = Session::connect("127.0.0.1", server.port, &Transport::Http, LOGIN, WORD)
            .await
            .unwrap();
        let given_up = std::sync::atomic::AtomicBool::new(false);
        let asked = || given_up.load(std::sync::atomic::Ordering::SeqCst);
        let limit = Duration::from_secs(60);
        let (out, ()) = tokio::join!(s.run_until("Start-Sleep 600", &[], limit, &asked), async {
            while server.seen().scripts.is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            given_up.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        let out = out.unwrap();
        assert_eq!((out.ended, out.code), (Some(Ended::Stopped), None));
        assert!(out.started && !out.left_running);
        let seen = server.seen();
        assert_eq!((seen.terminated, seen.deleted), (1, 1));
    }

    fn trusting(server: &Fake) -> Transport {
        Transport::Https(Trust::system_and(vec![server.authority.clone().unwrap()]))
    }

    async fn dial(server: &Fake, transport: &Transport) -> Result<Session, WinRmError> {
        Session::connect("127.0.0.1", server.port, transport, LOGIN, WORD).await
    }

    /// What the server has received once it has had time to receive it.
    async fn settled(server: &Fake) -> fake::Seen {
        for _ in 0..50 {
            if server.seen().connections > 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        server.seen()
    }

    #[test]
    fn a_session_is_https_on_5986_unless_http_is_asked_for() {
        let usual = Transport::https();
        assert!(matches!(usual, Transport::Https(_)));
        assert_eq!((usual.port(), usual.name()), (5986, "https"));
        assert_eq!(
            (Transport::Http.port(), Transport::Http.name()),
            (5985, "http")
        );
    }

    #[tokio::test]
    async fn a_trusted_certificate_completes_a_command_bound_to_it() {
        let server = Fake::https(LOGIN, WORD, Says::ok("ready\r\n"), Shows::Valid).await;
        let mut s = dial(&server, &trusting(&server)).await.unwrap();
        assert!(s.secure());
        let out = s
            .run("Get-Date", &[], Duration::from_secs(20))
            .await
            .unwrap();
        assert_eq!((out.stdout.as_str(), out.code), ("ready\n", Some(0)));

        let seen = server.seen();
        assert_eq!((seen.handshakes, seen.logins), (1, 1));
        assert_eq!(seen.scripts, ["Get-Date"]);
        // The login names the certificate the server showed and the
        // service asked for, and its integrity code holds.
        let certificate = server.certificate.clone().unwrap();
        assert_eq!(
            seen.channel.as_deref(),
            Some(&ntlm::bindings_hash(&tls::end_point(&certificate))[..])
        );
        assert_eq!(seen.target.as_deref(), Some("HTTP/127.0.0.1"));
        assert_eq!(seen.code_holds, Some(true));
        // Two messages log in; what follows carries no login, and goes as
        // SOAP inside TLS, not sealed a second time.
        let (login, after) = seen.requests.split_at(2);
        assert!(login.iter().all(|r| r
            .authorization
            .as_deref()
            .is_some_and(|a| a.starts_with("Negotiate "))));
        assert!(!after.is_empty());
        for r in after {
            assert_eq!(r.authorization, None);
            assert_eq!(r.content_type, SOAP_TYPE);
            assert!(find(&r.body, b"<s:Envelope").is_some());
        }
        // PowerShell is started by the one plain command line, with no
        // execution policy of ours and nothing of the script on it.
        assert_eq!(
            seen.command_lines,
            ["-NoProfile -NonInteractive -Command -"]
        );
    }

    #[tokio::test]
    async fn the_binding_hashes_with_the_certificates_own_stronger_hash() {
        use sha2::{Digest, Sha384};
        let server = Fake::https(LOGIN, WORD, Says::ok(""), Shows::ValidSha384).await;
        dial(&server, &trusting(&server)).await.unwrap();
        let certificate = server.certificate.clone().unwrap();
        let mut data = b"tls-server-end-point:".to_vec();
        data.extend_from_slice(&Sha384::digest(&certificate));
        assert_eq!(
            server.seen().channel.as_deref(),
            Some(&ntlm::bindings_hash(&data)[..])
        );
    }

    #[tokio::test]
    async fn a_certificate_that_fails_the_check_is_sent_nothing() {
        // An authority this computer does not know.
        let unknown = Fake::https(LOGIN, WORD, Says::ok(""), Shows::Valid).await;
        let refused = dial(&unknown, &Transport::https()).await.err().unwrap();
        assert!(
            matches!(
                &refused,
                WinRmError::Certificate {
                    why: CertProblem::UntrustedIssuer,
                    ..
                }
            ),
            "{refused:?}"
        );
        assert!(refused.to_string().contains("does not trust"), "{refused}");

        // A trusted authority's certificate for another server.
        let other = Fake::https(LOGIN, WORD, Says::ok(""), Shows::AnotherName).await;
        let refused = dial(&other, &trusting(&other)).await.err().unwrap();
        assert!(
            matches!(
                &refused,
                WinRmError::Certificate {
                    why: CertProblem::WrongName,
                    ..
                }
            ),
            "{refused:?}"
        );
        assert!(refused.to_string().contains("another name"), "{refused}");

        // A trusted authority's certificate for this server, run out.
        let old = Fake::https(LOGIN, WORD, Says::ok(""), Shows::Expired).await;
        let refused = dial(&old, &trusting(&old)).await.err().unwrap();
        assert!(
            matches!(
                &refused,
                WinRmError::Certificate {
                    why: CertProblem::Expired,
                    ..
                }
            ),
            "{refused:?}"
        );
        assert!(refused.to_string().contains("expired"), "{refused}");

        // Not one of them was sent a request: no login message, no
        // Authorization header, nothing.
        for server in [&unknown, &other, &old] {
            let seen = settled(server).await;
            assert_eq!(seen.connections, 1);
            assert!(seen.requests.is_empty(), "{:?}", seen.requests);
            assert_eq!(seen.logins, 0);
        }
    }

    /// The certificate the person approved is accepted for what it is, and
    /// the login is bound to it; any other still fails, shown to be looked at.
    #[tokio::test]
    async fn an_approved_certificate_is_accepted_and_no_other() {
        for shows in [Shows::Valid, Shows::AnotherName, Shows::Expired] {
            let server = Fake::https(LOGIN, WORD, Says::ok("ready\r\n"), shows).await;
            let certificate = server.certificate.clone().unwrap();
            let approving = |fp: String| Transport::Https(Trust::system().approving(Some(fp)));

            let other = approving(fingerprint(b"another certificate"));
            let refused = dial(&server, &other).await.err().unwrap();
            let WinRmError::Certificate { shown, .. } = &refused else {
                panic!("{refused:?}");
            };
            assert_eq!(shown.as_ref(), Some(&certificate), "{shows:?}");
            assert_eq!(settled(&server).await.requests.len(), 0, "{shows:?}");

            let approved = approving(fingerprint(&certificate));
            let mut s = dial(&server, &approved).await.unwrap();
            let out = s
                .run("Get-Date", &[], Duration::from_secs(20))
                .await
                .unwrap();
            assert_eq!(out.stdout, "ready\n");
            assert_eq!(
                server.seen().channel.as_deref(),
                Some(&ntlm::bindings_hash(&tls::end_point(&certificate))[..])
            );
        }
    }

    #[tokio::test]
    async fn https_that_fails_is_not_tried_again_over_http() {
        // A server that speaks only HTTP, asked over HTTPS: the handshake
        // fails, and the one connection is all it ever sees.
        let server = Fake::http(LOGIN, WORD, Says::ok("")).await;
        let failed = dial(&server, &Transport::https()).await.err().unwrap();
        assert!(matches!(failed, WinRmError::Tls(..)), "{failed:?}");
        let seen = settled(&server).await;
        assert_eq!(seen.connections, 1);
        assert!(seen.requests.is_empty());
        assert_eq!(seen.logins, 0);
    }

    #[tokio::test]
    async fn over_http_every_message_is_sealed_and_only_the_service_is_named() {
        let server = Fake::http(LOGIN, WORD, Says::ok("ready\r\n")).await;
        let mut s = dial(&server, &Transport::Http).await.unwrap();
        assert!(!s.secure());
        let out = s
            .run("Get-Date", &[], Duration::from_secs(20))
            .await
            .unwrap();
        assert_eq!(out.stdout, "ready\n");
        let seen = server.seen();
        assert_eq!((seen.logins, seen.in_clear), (1, 0));
        assert_eq!(seen.scripts, ["Get-Date"]);
        assert_eq!(seen.channel, None);
        assert_eq!(seen.target.as_deref(), Some("HTTP/127.0.0.1"));
        assert_eq!(seen.code_holds, Some(true));
        for r in &seen.requests[2..] {
            assert_eq!(r.content_type, SEALED_TYPE);
            assert!(find(&r.body, b"<s:Envelope").is_none());
        }
    }

    #[tokio::test]
    async fn a_refused_login_is_tried_once() {
        let server = Fake::https(LOGIN, "another-fake-password", Says::ok(""), Shows::Valid).await;
        let refused = dial(&server, &trusting(&server)).await.err().unwrap();
        assert!(matches!(refused, WinRmError::LoginRefused), "{refused:?}");
        let seen = settled(&server).await;
        assert_eq!(
            (seen.connections, seen.requests.len(), seen.logins),
            (1, 2, 0)
        );
    }

    #[tokio::test]
    async fn a_refusal_by_the_execution_policy_is_recognised() {
        // PowerShell's own words, as a server set to Restricted prints
        // them when a script loads a module.
        let said = "Import-Module : File C:\\Modules\\Example\\Example.psm1 cannot be loaded because running scripts is disabled on this system. For more information, see about_Execution_Policies at https:/go.microsoft.com/fwlink/?LinkID=135170.\r\n    + CategoryInfo          : SecurityError: (:) [Import-Module], PSSecurityException\r\n    + FullyQualifiedErrorId : UnauthorizedAccess,Microsoft.PowerShell.Commands.ImportModuleCommand\r\n";
        let says = Says {
            stdout: String::new(),
            stderr: said.into(),
            code: 1,
        };
        let server = Fake::http(LOGIN, WORD, says).await;
        let mut s = dial(&server, &Transport::Http).await.unwrap();
        let out = s
            .run("Import-Module Example", &[], Duration::from_secs(20))
            .await
            .unwrap();
        assert_eq!(out.code, Some(1));
        assert!(out.stopped_by_execution_policy());

        let other = Output {
            stderr: "Cannot find path 'C:\\nothing' because it does not exist.".into(),
            code: Some(1),
            ..Output::default()
        };
        assert!(!other.stopped_by_execution_policy());
    }

    /// Nobody's secret.
    fn secret(value: &str) -> Secret {
        Secret {
            name: "Secret1".into(),
            value: Zeroizing::new(value.into()),
        }
    }

    #[tokio::test]
    async fn the_script_and_its_secret_go_in_as_text_on_standard_input() {
        let server = Fake::http(LOGIN, WORD, Says::ok("done\r\n")).await;
        let mut s = dial(&server, &Transport::Http).await.unwrap();
        let script = "Set-Example -Name 'caf\u{e9}' `\n  -Password $Secret1";
        let out = s
            .run(
                script,
                &[secret("not-a-real-secret")],
                Duration::from_secs(20),
            )
            .await
            .unwrap();
        assert_eq!((out.stdout.as_str(), out.code), ("done\n", Some(0)));
        let seen = server.seen();
        // The script arrived as it was written, and ran once.
        assert_eq!(seen.scripts, [script]);
        // The secret is in the message that opened the shell, once, and
        // nowhere in standard input or on the command line.
        assert_eq!(seen.shells.len(), 1);
        assert_eq!(seen.shells[0].matches("not-a-real-secret").count(), 1);
        assert!(seen.stdin.iter().all(|i| !i.contains("not-a-real-secret")));
        assert!(seen
            .command_lines
            .iter()
            .all(|l| !l.contains("not-a-real-secret")));
        // A statement before the script read it into the script's
        // variable and removed it from the shell's environment.
        assert_eq!(
            seen.secrets,
            [("Secret1".to_string(), "not-a-real-secret".to_string())]
        );
        assert!(seen.left.is_empty(), "{:?}", seen.left);
        let ran = seen.statements[0].join("\n");
        let reads = "$Secret1 = New-Object System.Security.SecureString; foreach ($c in $env:CORELENS_SECRET_Secret1.ToCharArray()) { $Secret1.AppendChar($c) }; $c = $null; Remove-Item Env:CORELENS_SECRET_Secret1";
        assert!(ran.find(reads).expect("the secret is read") < ran.find("Set-Example").unwrap());
        assert!(!seen.stdin[0].contains("[Console]::In"));
        assert_eq!(
            seen.command_lines,
            ["-NoProfile -NonInteractive -Command -"]
        );
        // Nothing sent names an encoded command or decodes one.
        let lower = seen.stdin[0].to_ascii_lowercase();
        for never in ["frombase64string", "scriptblock", "executionpolicy"] {
            assert!(!lower.contains(never), "{never}");
        }
        assert_eq!(seen.sends, 1);
    }

    #[tokio::test]
    async fn a_secret_of_any_printable_text_reaches_the_script_as_it_is() {
        let server = Fake::http(LOGIN, WORD, Says::ok("")).await;
        let mut s = dial(&server, &Transport::Http).await.unwrap();
        let value = "it's-$not & <b> \"q\" caf\u{e9}";
        s.run(
            "Set-Example -Password $Secret1",
            &[secret(value)],
            Duration::from_secs(20),
        )
        .await
        .unwrap();
        let seen = server.seen();
        assert_eq!(seen.secrets, [("Secret1".to_string(), value.to_string())]);
        // In the message that opened the shell it is XML text, once.
        let escaped = "it&apos;s-$not &amp; &lt;b&gt; &quot;q&quot; caf\u{e9}";
        assert_eq!(seen.shells[0].matches(escaped).count(), 1);
        assert_eq!(seen.shells[0].matches("it&apos;s").count(), 1);
        for part in [value, "it's", "$not", "<b>", "caf\u{e9}"] {
            assert!(seen.stdin.iter().all(|i| !i.contains(part)), "{part}");
            assert!(
                seen.command_lines.iter().all(|l| !l.contains(part)),
                "{part}"
            );
        }
    }

    #[tokio::test]
    async fn a_script_powershell_cannot_read_leaves_no_secret_to_be_run() {
        // A script closing a block it never opened ends the block around
        // it early, and PowerShell goes on to what follows as commands.
        // Standard input holds no secret, so none is among those.
        let server = Fake::http(LOGIN, WORD, Says::ok("")).await;
        let mut s = dial(&server, &Transport::Http).await.unwrap();
        let word = "Write-Output 'not-a-real-secret'";
        s.run(
            "Get-Date }\n} catch { }\nGet-Service",
            &[secret(word)],
            Duration::from_secs(20),
        )
        .await
        .unwrap();
        let seen = server.seen();
        assert!(!seen.stdin[0].contains("not-a-real-secret"));
        for statement in &seen.statements[0] {
            assert!(!statement.contains("not-a-real-secret"), "{statement}");
        }
        // It was read and removed all the same, before the script's text.
        assert_eq!(seen.secrets, [("Secret1".to_string(), word.to_string())]);
        assert!(seen.left.is_empty());
    }

    #[tokio::test]
    async fn a_secret_that_cannot_be_given_is_refused_before_anything_is_sent() {
        let server = Fake::http(LOGIN, WORD, Says::ok("")).await;
        let mut s = dial(&server, &Transport::Http).await.unwrap();
        for broken in [
            "not-a-real\nsecret",
            "not-a-real\u{1b}secret",
            "not-a-real\0",
        ] {
            let refused = s
                .run(
                    "Set-Example -Password $Secret1",
                    &[secret(broken)],
                    Duration::from_secs(20),
                )
                .await
                .err()
                .unwrap();
            assert!(matches!(refused, WinRmError::Script(_)), "{refused:?}");
            // Neither what is shown nor what is logged repeats the value.
            for said in [refused.to_string(), format!("{refused:?}")] {
                assert!(said.contains("Secret1"), "{said}");
                assert!(!said.contains("not-a-real"), "{said}");
            }
        }
        assert!(matches!(
            s.run("Get-Date", &[secret("")], Duration::from_secs(20))
                .await,
            Err(WinRmError::Script(_))
        ));
        let seen = server.seen();
        // Only the two messages of the login were sent: no shell was opened.
        assert_eq!(seen.requests.len(), 2);
        assert!(seen.shells.is_empty() && seen.command_lines.is_empty());
    }

    #[tokio::test]
    async fn a_secret_that_does_not_reach_the_server_runs_nothing_and_says_so() {
        let server = Fake::http(LOGIN, WORD, Says::ok("changed\r\n")).await;
        server.lose_environment();
        let mut s = dial(&server, &Transport::Http).await.unwrap();
        let out = s
            .run(
                "Set-Example -Password $Secret1",
                &[secret("not-a-real-secret")],
                Duration::from_secs(20),
            )
            .await
            .unwrap();
        // The script did not run with an empty password.
        assert!(server.seen().scripts.is_empty());
        assert!(!out.ok() && !out.started);
        assert_eq!((out.stdout.as_str(), out.code), ("", Some(3)));
        assert!(
            out.stderr.contains("did not reach the server"),
            "{}",
            out.stderr
        );
        assert!(!out.stderr.contains("not-a-real"), "{}", out.stderr);
        assert!(!out.stderr.contains("could not read it as PowerShell"));
    }

    #[test]
    fn a_secret_printed_for_a_log_shows_its_name_alone() {
        let shown = format!("{:?}", secret("not-a-real-secret"));
        assert!(
            shown.contains("Secret1") && !shown.contains("not-a-real"),
            "{shown}"
        );
    }

    #[tokio::test]
    async fn a_long_script_goes_in_several_pieces_and_arrives_whole() {
        let server = Fake::http(LOGIN, WORD, Says::ok("ok\r\n")).await;
        let mut s = dial(&server, &Transport::Http).await.unwrap();
        // Text of two bytes a letter, so that a piece ends inside a letter.
        let line = format!("Write-Output '{}'", "\u{e9}".repeat(999));
        let script = vec![line; 80].join("\n");
        assert!(script.len() > 3 * PIECE);
        let out = s.run(&script, &[], Duration::from_secs(20)).await.unwrap();
        assert_eq!((out.stdout.as_str(), out.code), ("ok\n", Some(0)));
        let seen = server.seen();
        assert!(seen.sends >= 4, "{}", seen.sends);
        assert_eq!(seen.scripts, [script]);
        // Only the last piece ended the stream.
        assert_eq!(seen.ends, 1);
    }

    #[tokio::test]
    async fn a_script_powershell_cannot_read_is_a_failure_and_not_an_empty_answer() {
        // A block never closed: PowerShell waits for the rest, the input
        // ends, and the session ends with code 0 having run nothing.
        let server = Fake::http(LOGIN, WORD, Says::ok("never written\r\n")).await;
        let mut s = dial(&server, &Transport::Http).await.unwrap();
        let out = s
            .run(
                "Get-Service | ForEach-Object {",
                &[],
                Duration::from_secs(20),
            )
            .await
            .unwrap();
        assert!(server.seen().scripts.is_empty());
        assert_eq!((out.stdout.as_str(), out.code), ("", Some(1)));
        assert!(!out.ok() && !out.started);
        assert!(
            out.stderr.contains("did not run the script"),
            "{}",
            out.stderr
        );
    }

    #[tokio::test]
    async fn a_script_with_an_empty_line_is_refused_before_anything_is_started() {
        let server = Fake::http(LOGIN, WORD, Says::ok("")).await;
        let mut s = dial(&server, &Transport::Http).await.unwrap();
        let refused = s
            .run("Get-Date\n\nGet-Service", &[], Duration::from_secs(20))
            .await
            .err()
            .unwrap();
        assert!(matches!(refused, WinRmError::Script(_)), "{refused:?}");
        let seen = server.seen();
        assert!(seen.command_lines.is_empty());
        // Only the two messages of the login were sent.
        assert_eq!(seen.requests.len(), 2);
    }

    #[tokio::test]
    async fn a_scripts_own_exit_code_and_errors_come_back() {
        let says = Says {
            stdout: "partly\r\n".into(),
            stderr: "it failed\r\n".into(),
            code: 3,
        };
        let server = Fake::http(LOGIN, WORD, says).await;
        let mut s = dial(&server, &Transport::Http).await.unwrap();
        let out = s
            .run("Get-Date", &[], Duration::from_secs(20))
            .await
            .unwrap();
        assert_eq!(
            (out.stdout.as_str(), out.stderr.as_str(), out.code),
            ("partly\n", "it failed\n", Some(3))
        );
        // It failed having run, which is not the same as never having run.
        assert!(out.started);
    }
}
