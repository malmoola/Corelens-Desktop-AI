//! A Windows server's remote PowerShell, over WinRM.
//!
//! One [`Session`] is one login to one server: an NTLMv2 login on one
//! connection, tried once and never again by itself (a wrong password
//! repeated locks an account), after which every message is sealed with
//! that login's keys ([`ntlm`]).
//!
//! [`Session::run`] runs one script and returns what it wrote and how it
//! ended. The script and its secrets go in through standard input: neither
//! is ever part of a command line, which Windows can log. A secret reaches
//! the script as a variable holding a `SecureString`, so a log of the
//! script's text names the variable and not the value. PowerShell runs
//! without a profile and non-interactively, so a question ends in an error
//! instead of waiting, and a script that outlasts its limit is ended on
//! the server, its process with it.

pub mod ntlm;
mod soap;

use std::time::Duration;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{timeout, Instant};
use zeroize::Zeroizing;

use ntlm::{Fresh, NtlmError, Seal};

/// WinRM's port for messages sealed by the login itself.
pub const PORT: u16 = 5985;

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

pub struct Session {
    stream: TcpStream,
    seal: Seal,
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
    stream: &mut TcpStream,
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

async fn more(stream: &mut TcpStream, buf: &mut Vec<u8>) -> Result<(), WinRmError> {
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

async fn read_answer(stream: &mut TcpStream) -> Result<Answer, WinRmError> {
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
    /// Logs in, once. `login` is `DOMAIN\name`, `name@domain` or a local
    /// account's name.
    pub async fn connect(
        host: &str,
        port: u16,
        login: &str,
        password: &str,
    ) -> Result<Session, WinRmError> {
        let unreachable = || WinRmError::Unreachable(host.to_string(), port);
        let mut stream = timeout(CONNECT, TcpStream::connect((host, port)))
            .await
            .map_err(|_| unreachable())?
            .map_err(|_| unreachable())?;
        let _ = stream.set_nodelay(true);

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
        let (third, seal) = ntlm::authenticate(&first, &second, login, password, &Fresh::random())?;
        let proof = format!("Negotiate {}", B64.encode(&third));
        let a = exchange(&mut stream, host, port, &[("Authorization", &proof)], b"").await?;
        match a.status {
            401 => return Err(WinRmError::LoginRefused),
            200..=299 => {}
            s => return Err(WinRmError::Refused(format!("status {s}"))),
        }
        Ok(Session {
            stream,
            seal,
            host: host.to_string(),
            port,
        })
    }

    async fn ask(&mut self, envelope: &str) -> Result<soap::Reply, WinRmError> {
        let body = frame(&mut self.seal, envelope.as_bytes());
        let a = exchange(
            &mut self.stream,
            &self.host,
            self.port,
            &[("Content-Type", SEALED_TYPE)],
            &body,
        )
        .await?;
        if a.status == 401 {
            return Err(WinRmError::Refused(
                "this account may not use remote management".into(),
            ));
        }
        if a.body.is_empty() {
            return Err(WinRmError::Refused(format!("status {}", a.status)));
        }
        let plain = unframe(&mut self.seal, &a.body)?;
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
        format!("http://{}/wsman", host_header(&self.host, self.port))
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
