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
//! RFC 5929). The login over HTTPS and its channel binding have not been
//! checked against a server.
//!
//! [`Session::run`] runs one script and returns what it wrote and how it
//! ended. The script and its secrets go in through standard input: neither
//! is ever part of a command line, which Windows can log. A secret reaches
//! the script as a variable holding a `SecureString`, so a log of the
//! script's text names the variable and not the value. PowerShell runs
//! without a profile and non-interactively, so a question ends in an error
//! instead of waiting, and a script that outlasts its limit is ended on
//! the server, its process with it.

#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod ntlm;
mod soap;
pub mod tls;

use std::time::Duration;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde_json::json;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{timeout, Instant};
use zeroize::Zeroizing;

use ntlm::{Fresh, NtlmError, Seal};
pub use tls::{CertProblem, Trust};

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
/// How long one exchange may take: longer than the server holds a read of
/// a quiet script open.
const EXCHANGE: Duration = Duration::from_secs(60);
/// How long the ending of a script may take, limit passed or not.
const ENDING: Duration = Duration::from_secs(15);
/// The most one script may write before it is ended.
const MOST_OUTPUT: usize = 4 * 1024 * 1024;
/// The largest answer read: base64 of a full envelope and its frame.
const MOST_ANSWER: usize = 8 * 1024 * 1024;
/// A piece of the script as it is sent, under the smallest envelope a
/// server takes (150 KB) once encoded.
const PIECE: usize = 48 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum WinRmError {
    #[error("{0} did not answer on port {1}: remote management (WinRM) is off there, or a firewall is in the way")]
    Unreachable(String, u16),
    #[error("the certificate {host} showed was not accepted, so nothing was sent to it: {why}")]
    Certificate { host: String, why: CertProblem },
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
}

/// What a script wrote and how it ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Output {
    pub stdout: String,
    pub stderr: String,
    /// The exit code; none where the script was ended.
    pub code: Option<i32>,
    /// Why Corelens ended the script, where it did.
    pub ended: Option<Ended>,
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
}

/// A value a script is given beside its text, as `$name`.
pub struct Secret {
    pub name: String,
    pub value: Zeroizing<String>,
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

/// What runs on the server: it reads the script and its secrets from
/// standard input, and turns the script's ending into an exit code.
const LOADER: &str = r#"$ProgressPreference='SilentlyContinue';$ErrorActionPreference='Stop'
[Console]::OutputEncoding=New-Object Text.UTF8Encoding $false
$j=[Text.Encoding]::UTF8.GetString([Convert]::FromBase64String([Console]::In.ReadToEnd().Trim()))|ConvertFrom-Json
foreach($s in $j.secrets){Set-Variable -Name $s.name -Value (ConvertTo-SecureString $s.value -AsPlainText -Force)}
$t=$j.script;Remove-Variable j,s -ErrorAction SilentlyContinue;$global:LASTEXITCODE=0
try{& ([scriptblock]::Create($t))|Out-String -Stream -Width 400|%{[Console]::Out.WriteLine($_.TrimEnd())};exit $global:LASTEXITCODE}
catch{[Console]::Error.WriteLine("$_");[Console]::Error.WriteLine($_.InvocationInfo.PositionMessage);exit 1}"#;

/// Whether a secret's name is one PowerShell takes as a variable's.
fn plain_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 40
        && n.chars().all(|c| c.is_ascii_alphanumeric())
        && n.starts_with(|c: char| c.is_ascii_alphabetic())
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
            Transport::Http => (Box::new(tcp), None),
            Transport::Https(trust) => {
                let (tls, bound) = tls::open(tcp, host, port, trust, CONNECT).await?;
                (Box::new(tls), Some(bound))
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
                    offered.join(", ")
                })
            })?;
        let (third, seal) = ntlm::authenticate(
            &first,
            &second,
            login,
            password,
            &Fresh::random(),
            bound.as_ref(),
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
            seal: bound.is_none().then_some(seal),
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
        if let Some(s) = secrets.iter().find(|s| !plain_name(&s.name)) {
            return Err(WinRmError::Answer(format!(
                "`{}` is not a name a secret can have",
                s.name
            )));
        }
        let url = self.url();
        let shell = self
            .must(&soap::create(&url))
            .await?
            .shell
            .ok_or_else(|| WinRmError::Answer("it names no shell".into()))?;
        let out = self.run_in(&url, &shell, script, secrets, limit).await;
        // The shell goes whatever happened in it, and what still runs in it
        // goes with it.
        let _ = timeout(ENDING, self.ask(&soap::delete(&url, &shell))).await;
        out
    }

    async fn run_in(
        &mut self,
        url: &str,
        shell: &str,
        script: &str,
        secrets: &[Secret],
        limit: Duration,
    ) -> Result<Output, WinRmError> {
        let until = Instant::now() + limit;
        let loader: Vec<u8> = LOADER.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let command = self
            .must(&soap::command(url, shell, &B64.encode(loader)))
            .await?
            .command
            .ok_or_else(|| WinRmError::Answer("it names no command".into()))?;

        let given = Zeroizing::new(
            json!({
                "script": script,
                "secrets": secrets
                    .iter()
                    .map(|s| json!({ "name": s.name, "value": s.value.as_str() }))
                    .collect::<Vec<_>>(),
            })
            .to_string(),
        );
        let given = Zeroizing::new(B64.encode(given.as_bytes()) + "\r\n");
        let pieces: Vec<&[u8]> = given.as_bytes().chunks(PIECE).collect();
        for (i, p) in pieces.iter().enumerate() {
            let last = i + 1 == pieces.len();
            let e = Zeroizing::new(soap::send(url, shell, &command, &B64.encode(p), last));
            self.must(&e).await?;
        }

        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let (code, ended) = loop {
            let r = self.ask(&soap::receive(url, shell, &command)).await?;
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
        };
        let _ = timeout(ENDING, self.ask(&soap::terminate(url, shell, &command))).await;
        let text = |b: Vec<u8>| {
            String::from_utf8_lossy(&b)
                .trim_start_matches('\u{feff}')
                .replace("\r\n", "\n")
        };
        Ok(Output {
            stdout: text(stdout),
            stderr: text(stderr),
            code,
            ended,
        })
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
    fn a_secrets_name_cannot_carry_script() {
        assert!(plain_name("Secret1"));
        for n in ["", "1a", "a b", "a;b", "a$b", "env:x"] {
            assert!(!plain_name(n), "{n}");
        }
    }

    use fake::{Fake, Says, Shows};

    // Nobody's login: the fake server knows it and nothing else does.
    const LOGIN: &str = "EXAMPLE\\reader";
    const WORD: &str = "not-a-real-password";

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
        // PowerShell is started with no execution policy of ours.
        let line = &seen.command_lines[0];
        assert!(
            line.starts_with("-NoProfile -NonInteractive -EncodedCommand "),
            "{line}"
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
    async fn over_http_every_message_is_sealed_and_nothing_is_bound() {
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
        assert_eq!((seen.channel, seen.target), (None, None));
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

    #[test]
    fn the_loader_fits_a_command_line() {
        // cmd.exe takes 8,191 characters.
        let n = B64
            .encode(
                LOADER
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect::<Vec<_>>(),
            )
            .len();
        assert!(n < 7_500, "{n}");
    }
}
