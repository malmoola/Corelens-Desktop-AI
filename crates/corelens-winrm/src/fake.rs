//! A WinRM server for tests: the login, a shell, one script's output, over
//! HTTP or over HTTPS with a certificate made as the test starts.
//!
//! It holds this crate to its own reading of the protocols' documents, not
//! to a Windows server: it proves what is sent, in what order, and what is
//! never sent. What arrives on a command's standard input it reads the way
//! PowerShell's documentation says `-Command -` reads it ([`statements`]),
//! and a script is run, and writes anything, only if that reading runs it. It keeps what it received ([`Seen`]) for a test to look at.
//! No key of its certificates is ever written anywhere.

use std::sync::{Arc, Mutex};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::input::{CLOSES, NO_SECRET, OPENS, STARTED};
use crate::ntlm::{self, Seal};
use crate::{find, frame, unframe, SEALED_TYPE, SOAP_TYPE};

/// One request as it arrived.
#[derive(Debug, Clone, Default)]
pub struct Request {
    /// Its `Authorization` header, where it had one.
    pub authorization: Option<String>,
    pub content_type: String,
    pub body: Vec<u8>,
}

/// What the server received.
#[derive(Debug, Clone, Default)]
pub struct Seen {
    /// Connections accepted, whether or not anything followed.
    pub connections: usize,
    /// TLS handshakes that completed.
    pub handshakes: usize,
    pub requests: Vec<Request>,
    /// Logins that proved the password.
    pub logins: usize,
    /// The channel bindings' hash and the service name the last login
    /// carried, and whether its integrity code held.
    pub channel: Option<Vec<u8>>,
    pub target: Option<String>,
    pub code_holds: Option<bool>,
    /// The arguments PowerShell was started with, each time.
    pub command_lines: Vec<String>,
    /// Standard input as each command received it, whole.
    pub stdin: Vec<String>,
    /// The scripts that were run: read from standard input as PowerShell
    /// reads it, each without the block around it.
    pub scripts: Vec<String>,
    /// Every statement PowerShell ran out of each command's standard
    /// input: the text a server that logs what PowerShell runs would log.
    pub statements: Vec<Vec<String>>,
    /// The message that opened each shell, as text: where its environment
    /// is given.
    pub shells: Vec<String>,
    /// What the statements read out of their shell's environment: the
    /// variable each was read into, and the value it got.
    pub secrets: Vec<(String, String)>,
    /// What was left in a shell's environment when its command's input
    /// ended: nothing, where every statement that reads removed its own.
    pub left: Vec<String>,
    /// The messages standard input arrived in, and how many of them ended
    /// the stream.
    pub sends: usize,
    pub ends: usize,
    /// The lines a typed-into PowerShell was given, and the times it was
    /// sent Ctrl+C.
    pub typed: Vec<String>,
    pub interrupts: usize,
    /// The shells that were ended by their Delete message.
    pub deleted: usize,
    /// Commands ended by a terminate signal.
    pub terminated: usize,
    /// Envelopes that arrived readable by anyone on the way.
    pub in_clear: usize,
    /// Set by [`Fake::lose_environment`].
    loses_environment: bool,
}

/// What every script on this server writes.
#[derive(Debug, Clone)]
pub struct Says {
    pub stdout: String,
    pub stderr: String,
    pub code: i32,
}

impl Says {
    pub fn ok(stdout: &str) -> Says {
        Says {
            stdout: stdout.into(),
            stderr: String::new(),
            code: 0,
        }
    }
}

/// The certificate an HTTPS server shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shows {
    /// Valid now, for 127.0.0.1 and `localhost`.
    Valid,
    /// Valid now, for another server's name.
    AnotherName,
    /// For 127.0.0.1, and run out.
    Expired,
    /// As `Valid`, signed with SHA-384.
    ValidSha384,
}

pub struct Fake {
    pub port: u16,
    /// The authority that signed the certificate, as DER; a test trusts
    /// it or does not.
    pub authority: Option<Vec<u8>>,
    /// The server's own certificate, as DER.
    pub certificate: Option<Vec<u8>>,
    seen: Arc<Mutex<Seen>>,
}

struct Account {
    login: String,
    password: String,
    says: Says,
}

impl Fake {
    pub fn seen(&self) -> Seen {
        self.seen.lock().unwrap().clone()
    }

    /// From now on a shell is opened without the environment it was
    /// asked for, as a server that does not take one would.
    pub fn lose_environment(&self) {
        self.seen.lock().unwrap().loses_environment = true;
    }

    /// A server on HTTP: every message sealed by the login.
    pub async fn http(login: &str, password: &str, says: Says) -> Fake {
        Fake::start(login, password, says, None).await
    }

    /// A server on HTTPS, showing `shows`.
    pub async fn https(login: &str, password: &str, says: Says, shows: Shows) -> Fake {
        Fake::start(login, password, says, Some(shows)).await
    }

    async fn start(login: &str, password: &str, says: Says, shows: Option<Shows>) -> Fake {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Seen::default()));
        let account = Arc::new(Account {
            login: login.into(),
            password: password.into(),
            says,
        });
        let made = shows.map(certificates);
        let acceptor = made
            .as_ref()
            .map(|m| tokio_rustls::TlsAcceptor::from(m.config.clone()));
        let kept = seen.clone();
        tokio::spawn(async move {
            loop {
                let Ok((tcp, _)) = listener.accept().await else {
                    return;
                };
                kept.lock().unwrap().connections += 1;
                let (kept, account, acceptor) = (kept.clone(), account.clone(), acceptor.clone());
                tokio::spawn(async move {
                    match acceptor {
                        Some(acceptor) => {
                            let Ok(tls) = acceptor.accept(tcp).await else {
                                return;
                            };
                            kept.lock().unwrap().handshakes += 1;
                            serve(tls, true, &account, &kept).await;
                        }
                        None => serve(tcp, false, &account, &kept).await,
                    }
                });
            }
        });
        Fake {
            port,
            authority: made.as_ref().map(|m| m.authority.clone()),
            certificate: made.as_ref().map(|m| m.certificate.clone()),
            seen,
        }
    }
}

struct Made {
    authority: Vec<u8>,
    certificate: Vec<u8>,
    config: Arc<rustls::ServerConfig>,
}

/// The year, month and day of a count of days since 1970.
fn civil(days: i64) -> (i32, u8, u8) {
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        (yoe + era * 400 + i64::from(m <= 2)) as i32,
        m as u8,
        d as u8,
    )
}

/// A throwaway authority and a server certificate it signed. Both keys
/// are made here and live as long as the server.
fn certificates(shows: Shows) -> Made {
    use rcgen::{
        BasicConstraints, CertificateParams, CertifiedIssuer, DnType, ExtendedKeyUsagePurpose,
        IsCa, KeyPair, KeyUsagePurpose, SanType,
    };
    let today = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
        / 86_400;
    let at = |days: i64| {
        let (y, m, d) = civil(today + days);
        rcgen::date_time_ymd(y, m, d)
    };
    let mut ca = CertificateParams::new(Vec::<String>::new()).unwrap();
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    ca.distinguished_name
        .push(DnType::CommonName, "Test-only authority");
    ca.not_before = at(-40);
    ca.not_after = at(30);
    // A certificate's signature is of its authority's kind.
    let ca_key = match shows {
        Shows::ValidSha384 => KeyPair::generate_for(&rcgen::PKCS_ECDSA_P384_SHA384),
        _ => KeyPair::generate(),
    }
    .unwrap();
    let ca = CertifiedIssuer::self_signed(ca, ca_key).unwrap();

    let mut leaf = CertificateParams::new(Vec::<String>::new()).unwrap();
    leaf.subject_alt_names = match shows {
        Shows::AnotherName => vec![SanType::DnsName(
            "another-server.example.test".try_into().unwrap(),
        )],
        _ => vec![
            SanType::IpAddress(std::net::IpAddr::from([127, 0, 0, 1])),
            SanType::DnsName("localhost".try_into().unwrap()),
        ],
    };
    leaf.distinguished_name
        .push(DnType::CommonName, "Test-only server");
    leaf.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    leaf.key_usages = vec![
        KeyUsagePurpose::DigitalSignature,
        KeyUsagePurpose::KeyEncipherment,
    ];
    (leaf.not_before, leaf.not_after) = match shows {
        Shows::Expired => (at(-30), at(-2)),
        _ => (at(-1), at(30)),
    };
    let key = KeyPair::generate().unwrap();
    let cert = leaf.signed_by(&key, &ca).unwrap();
    let chain = vec![cert.der().clone(), ca.der().clone()];
    let key = rustls::pki_types::PrivateKeyDer::try_from(key.serialize_der()).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .unwrap();
    Made {
        authority: ca.der().to_vec(),
        certificate: cert.der().to_vec(),
        config: Arc::new(config),
    }
}

/// One request read whole; `None` once the client has gone.
async fn request<S: AsyncRead + Unpin>(stream: &mut S) -> Option<Request> {
    let mut buf = Vec::new();
    let head_end = loop {
        if let Some(i) = find(&buf, b"\r\n\r\n") {
            break i;
        }
        if stream.read_buf(&mut buf).await.ok()? == 0 {
            return None;
        }
        // What does not begin as HTTP (a TLS hello sent to an HTTP port)
        // is hung up on, as a web server does.
        if !buf[0].is_ascii_uppercase() {
            return None;
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let header = |name: &str| {
        head.split("\r\n")
            .filter_map(|l| l.split_once(':'))
            .find(|(k, _)| k.trim().eq_ignore_ascii_case(name))
            .map(|(_, v)| v.trim().to_string())
    };
    let len: usize = header("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = buf.split_off(head_end + 4);
    while body.len() < len {
        if stream.read_buf(&mut body).await.ok()? == 0 {
            return None;
        }
    }
    Some(Request {
        authorization: header("authorization"),
        content_type: header("content-type").unwrap_or_default(),
        body,
    })
}

async fn respond<S: AsyncWrite + Unpin>(
    stream: &mut S,
    status: u16,
    headers: &[(&str, &str)],
    body: &[u8],
) -> bool {
    let mut head = format!("HTTP/1.1 {status} -\r\nContent-Length: {}\r\n", body.len());
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await.is_ok() && stream.write_all(body).await.is_ok()
}

async fn serve<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    tls: bool,
    account: &Account,
    seen: &Mutex<Seen>,
) {
    let mut nonce = [0u8; 8];
    getrandom::getrandom(&mut nonce).unwrap();
    let mut hello: Option<(Vec<u8>, Vec<u8>)> = None;
    let mut seal: Option<Seal> = None;
    let mut stdin = Stdin::default();
    while let Some(asked) = request(&mut stream).await {
        seen.lock().unwrap().requests.push(asked.clone());
        let Some(keys) = seal.as_mut() else {
            // Not logged in yet: only the login's messages are answered.
            let token = asked
                .authorization
                .as_deref()
                .and_then(|a| a.strip_prefix("Negotiate "))
                .and_then(|t| B64.decode(t.trim()).ok());
            let sent = match (token, hello.take()) {
                (Some(first), _) if first.get(8) == Some(&1) => {
                    let second = ntlm::server::challenge(nonce);
                    let offer = format!("Negotiate {}", B64.encode(&second));
                    hello = Some((first, second));
                    respond(&mut stream, 401, &[("WWW-Authenticate", &offer)], b"").await
                }
                (Some(third), Some((first, second))) => {
                    let proved = ntlm::server::prove(
                        &first,
                        &second,
                        &third,
                        nonce,
                        &account.login,
                        &account.password,
                    );
                    match proved {
                        Some(p) => {
                            {
                                let mut s = seen.lock().unwrap();
                                s.logins += 1;
                                s.channel = p.channel;
                                s.target = p.target;
                                s.code_holds = p.code_holds;
                            }
                            seal = Some(p.seal);
                            respond(&mut stream, 200, &[], b"").await
                        }
                        None => respond(&mut stream, 401, &[], b"").await,
                    }
                }
                _ => respond(&mut stream, 401, &[("WWW-Authenticate", "Negotiate")], b"").await,
            };
            if !sent {
                return;
            }
            continue;
        };
        let envelope = if tls {
            asked.body.clone()
        } else {
            match unframe(keys, &asked.body) {
                Ok(plain) => plain,
                Err(_) => {
                    seen.lock().unwrap().in_clear += 1;
                    if !respond(&mut stream, 400, &[], b"").await {
                        return;
                    }
                    continue;
                }
            }
        };
        let answer = answer(
            &String::from_utf8_lossy(&envelope),
            account,
            seen,
            &mut stdin,
        );
        let sent = if tls {
            let kind = [("Content-Type", SOAP_TYPE)];
            respond(&mut stream, 200, &kind, answer.as_bytes()).await
        } else {
            let kind = [("Content-Type", SEALED_TYPE)];
            let body = frame(keys, answer.as_bytes());
            respond(&mut stream, 200, &kind, &body).await
        };
        if !sent {
            return;
        }
    }
}

const SHELL: &str = "http://schemas.microsoft.com/wbem/wsman/1/windows/shell";

/// Whether text is a whole statement as far as its brackets, quotes and
/// line ends say: enough to tell a block still open from one closed.
fn whole(text: &str) -> bool {
    let (mut depth, mut quote, mut comment) = (0i32, None::<char>, false);
    let mut chars = text.chars().peekable();
    let mut last = ' ';
    while let Some(c) = chars.next() {
        if comment {
            comment = c != '\n';
            continue;
        }
        match (quote, c) {
            (Some(q), _) if c == q => {
                if chars.peek() == Some(&q) {
                    chars.next();
                } else {
                    quote = None;
                }
            }
            (Some('"'), '`') => {
                chars.next();
            }
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '`') => {
                if chars.next().is_none() {
                    return false;
                }
            }
            (None, '#') => comment = true,
            (None, '{' | '(') => depth += 1,
            (None, '}' | ')') => depth -= 1,
            _ => {}
        }
        if !c.is_whitespace() {
            last = c;
        }
    }
    depth <= 0 && quote.is_none() && last != '|'
}

/// The statements PowerShell runs out of `input`, read as its
/// documentation says standard input is read under `-Command -`: a line at
/// a time, each run as it is read if it is whole; a statement that spans
/// lines is gathered until an empty line, and run then; one still being
/// gathered when the input ends is not run at all.
pub fn statements(input: &str) -> Vec<String> {
    let mut run = Vec::new();
    let mut block: Option<String> = None;
    let input = input.replace("\r\n", "\n").replace('\r', "\n");
    // What follows the last line's end is the end of the input, not a line.
    let input = input.strip_suffix('\n').unwrap_or(&input);
    for line in input.split('\n') {
        match (&mut block, line.trim().is_empty()) {
            (None, true) => {}
            (None, false) if whole(line) => run.push(line.to_string()),
            (None, false) => block = Some(line.to_string()),
            (Some(gathered), false) => {
                gathered.push('\n');
                gathered.push_str(line);
            }
            (Some(gathered), true) => {
                if whole(gathered) {
                    run.push(std::mem::take(gathered));
                    block = None;
                }
            }
        }
    }
    run
}

/// What a statement does with the shell's environment, as far as this
/// server follows it: one that reads `$env:NAME` into a variable is given
/// the value (kept as the variable's name and what it got), and one that
/// removes `Env:NAME` takes it out, so that a later statement finds none.
fn uses(statement: &str, env: &mut Vec<(String, String)>, got: &mut Vec<(String, String)>) {
    env.retain(|(name, value)| {
        if statement.contains(&format!("$env:{name}.")) {
            let into = statement
                .split(" = ")
                .next()
                .unwrap_or_default()
                .trim_start_matches('$');
            got.push((into.to_string(), value.clone()));
        }
        !statement.contains(&format!("Remove-Item Env:{name}"))
    });
}

/// The script inside the block a statement is, where it is one.
fn script_of(statement: &str) -> Option<&str> {
    statement
        .strip_prefix(OPENS)?
        .strip_suffix(CLOSES)
        .map(|s| s.trim_matches('\n'))
}

/// A command's standard input as it arrives, whether its script ran, and
/// the environment of the shell it runs in.
#[derive(Default)]
struct Stdin {
    env: Vec<(String, String)>,
    /// A statement ended PowerShell because a variable it looked at was
    /// empty.
    gave_up: bool,
    bytes: Vec<u8>,
    ended: bool,
    ran: bool,
    /// That a waiting script started has been read.
    heard: bool,
    /// PowerShell was started to be typed into; what it has written and
    /// nobody has read yet, and whether `exit` ended it.
    typed: bool,
    wrote: Vec<u8>,
    left: bool,
}

/// The prompt of the typed-into PowerShell here.
const PROMPT: &str = "PS C:\\> ";

/// The answer to one WS-Management message.
fn answer(envelope: &str, account: &Account, seen: &Mutex<Seen>, stdin: &mut Stdin) -> String {
    let within = |body: String| {
        format!("<s:Envelope xmlns:s=\"http://www.w3.org/2003/05/soap-envelope\" xmlns:rsp=\"{SHELL}\"><s:Body>{body}</s:Body></s:Envelope>")
    };
    let Ok(doc) = roxmltree::Document::parse(envelope) else {
        return within(String::new());
    };
    let named = |name: &str| {
        doc.descendants()
            .find(|n| n.is_element() && n.tag_name().name() == name)
    };
    let action = named("Action")
        .and_then(|n| n.text())
        .unwrap_or_default()
        .trim()
        .to_string();
    let does = |what: &str| action.ends_with(what);
    if does("/Create") {
        stdin.env = doc
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "Variable")
            .map(|n| {
                (
                    n.attribute("Name").unwrap_or_default().to_string(),
                    n.text().unwrap_or_default().to_string(),
                )
            })
            .collect();
        if seen.lock().unwrap().loses_environment {
            stdin.env.clear();
        }
        seen.lock().unwrap().shells.push(envelope.to_string());
        within("<rsp:Shell><rsp:ShellId>SHELL-1</rsp:ShellId></rsp:Shell>".into())
    } else if does("/Command") {
        let line = named("Arguments")
            .and_then(|n| n.text())
            .unwrap_or_default();
        seen.lock().unwrap().command_lines.push(line.to_string());
        let typed = line == crate::soap::TYPED_ARGUMENTS;
        *stdin = Stdin {
            env: std::mem::take(&mut stdin.env),
            typed,
            wrote: if typed { PROMPT.into() } else { Vec::new() },
            ..Stdin::default()
        };
        within(
            "<rsp:CommandResponse><rsp:CommandId>COMMAND-1</rsp:CommandId></rsp:CommandResponse>"
                .into(),
        )
    } else if does("/Delete") {
        seen.lock().unwrap().deleted += 1;
        within(String::new())
    } else if does("/Signal") {
        if envelope.contains("/signal/ctrl_c") {
            seen.lock().unwrap().interrupts += 1;
        } else if envelope.contains("/signal/terminate") {
            seen.lock().unwrap().terminated += 1;
        }
        within("<rsp:SignalResponse/>".into())
    } else if does("/Send") && stdin.typed {
        // A line is written back as it is read, run, and followed by the
        // prompt, as PowerShell does with its input a pipe.
        if let Some(piece) = named("Stream") {
            let bytes = B64
                .decode(piece.text().unwrap_or_default().trim())
                .unwrap_or_default();
            stdin.bytes.extend_from_slice(&bytes);
            while let Some(end) = stdin.bytes.windows(2).position(|w| w == b"\r\n") {
                let line = String::from_utf8_lossy(&stdin.bytes[..end]).into_owned();
                stdin.bytes.drain(..end + 2);
                if stdin.left {
                    continue;
                }
                stdin
                    .wrote
                    .extend_from_slice(format!("{line}\r\n").as_bytes());
                if line == "exit" {
                    stdin.left = true;
                } else {
                    if !line.is_empty() {
                        stdin
                            .wrote
                            .extend_from_slice(format!("ran: {line}\r\n").as_bytes());
                    }
                    stdin.wrote.extend_from_slice(PROMPT.as_bytes());
                }
                seen.lock().unwrap().typed.push(line);
            }
        }
        within("<rsp:SendResponse/>".into())
    } else if does("/Receive") && stdin.typed {
        let wrote = std::mem::take(&mut stdin.wrote);
        let state = if stdin.left {
            format!("<rsp:CommandState CommandId=\"COMMAND-1\" State=\"{SHELL}/CommandState/Done\"><rsp:ExitCode>0</rsp:ExitCode></rsp:CommandState>")
        } else {
            format!("<rsp:CommandState CommandId=\"COMMAND-1\" State=\"{SHELL}/CommandState/Running\"/>")
        };
        within(format!(
            "<rsp:ReceiveResponse><rsp:Stream Name=\"stdout\" CommandId=\"COMMAND-1\">{}</rsp:Stream>{state}</rsp:ReceiveResponse>",
            B64.encode(&wrote)
        ))
    } else if does("/Send") {
        if let Some(piece) = named("Stream").filter(|_| !stdin.ended) {
            // The pieces are joined as bytes: one can end inside a letter.
            let bytes = B64
                .decode(piece.text().unwrap_or_default().trim())
                .unwrap_or_default();
            stdin.bytes.extend_from_slice(&bytes);
            let mut s = seen.lock().unwrap();
            s.sends += 1;
            if piece.attribute("End") == Some("true") {
                s.ends += 1;
                stdin.ended = true;
                // Standard input whole: PowerShell has read it to its end.
                let given = String::from_utf8_lossy(&stdin.bytes).into_owned();
                let run = statements(&given);
                let s = &mut *s;
                let had = s.secrets.len();
                for statement in &run {
                    uses(statement, &mut stdin.env, &mut s.secrets);
                    // `if ($Name.Length -eq 0) { ...; exit 3 }`: nothing
                    // after it runs where nothing was read into $Name.
                    let looked_at = statement
                        .strip_prefix("if ($")
                        .and_then(|rest| rest.split_once(".Length -eq 0)"))
                        .map(|(name, _)| name);
                    if looked_at
                        .is_some_and(|name| !s.secrets[had..].iter().any(|(n, _)| n == name))
                    {
                        stdin.gave_up = true;
                        break;
                    }
                    if let Some(script) = script_of(statement) {
                        s.scripts.push(script.to_string());
                        stdin.ran = true;
                    }
                }
                s.statements.push(run);
                s.left
                    .extend(stdin.env.iter().map(|(name, _)| name.clone()));
                s.stdin.push(given);
            }
        }
        within("<rsp:SendResponse/>".into())
    } else if does("/Receive") {
        if !stdin.ended {
            // PowerShell still waits for the rest of its input.
            return within(format!(
                "<rsp:ReceiveResponse><rsp:CommandState CommandId=\"COMMAND-1\" State=\"{SHELL}/CommandState/Running\"/></rsp:ReceiveResponse>"
            ));
        }
        // One that waits is heard to have started and runs until it is ended.
        if stdin.ran
            && seen
                .lock()
                .unwrap()
                .scripts
                .last()
                .is_some_and(|s| s.starts_with("Start-Sleep"))
        {
            let first = if std::mem::replace(&mut stdin.heard, true) {
                String::new()
            } else {
                B64.encode(format!("{STARTED}\r\n"))
            };
            return within(format!(
                "<rsp:ReceiveResponse><rsp:Stream Name=\"stdout\" CommandId=\"COMMAND-1\">{first}</rsp:Stream><rsp:CommandState CommandId=\"COMMAND-1\" State=\"{SHELL}/CommandState/Running\"/></rsp:ReceiveResponse>"
            ));
        }
        // A script that was not run wrote nothing, and PowerShell ended
        // as if nothing were wrong.
        let (stdout, stderr, code) = if stdin.gave_up {
            (String::new(), format!("{NO_SECRET}\r\n"), 3)
        } else if stdin.ran {
            let says = &account.says;
            (
                format!("{STARTED}\r\n{}", says.stdout),
                says.stderr.clone(),
                says.code,
            )
        } else {
            (String::new(), String::new(), 0)
        };
        within(format!(
            "<rsp:ReceiveResponse><rsp:Stream Name=\"stdout\" CommandId=\"COMMAND-1\">{}</rsp:Stream><rsp:Stream Name=\"stderr\" CommandId=\"COMMAND-1\">{}</rsp:Stream><rsp:CommandState CommandId=\"COMMAND-1\" State=\"{SHELL}/CommandState/Done\"><rsp:ExitCode>{code}</rsp:ExitCode></rsp:CommandState></rsp:ReceiveResponse>",
            B64.encode(&stdout),
            B64.encode(&stderr),
        ))
    } else {
        within(String::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_that_is_whole_runs_as_it_is_read() {
        assert_eq!(
            statements("$a = 1\r\n$b = 'x; {'\r\nGet-Date # {\r\n"),
            ["$a = 1", "$b = 'x; {'", "Get-Date # {"]
        );
    }

    #[test]
    fn a_statement_over_several_lines_runs_at_the_empty_line_after_it() {
        let block = "& {\r\nGet-Date\r\n}";
        assert_eq!(
            statements(&format!("{block}\r\n\r\n")),
            ["& {\nGet-Date\n}"]
        );
        // Without the empty line the input ends first, and nothing runs:
        // not the block, and not what follows it either.
        assert!(statements(&format!("{block}\r\n")).is_empty());
        assert!(statements(&format!("{block}\r\nGet-Date\r\n")).is_empty());
        // An empty line half way cuts nothing loose that is still open.
        assert!(statements("& {\r\n\r\nGet-Date\r\n").is_empty());
        // What came before a block has run all the same.
        assert_eq!(statements("$a = 1\n& {\nx"), ["$a = 1"]);
    }

    #[test]
    fn a_statement_reads_the_environment_and_removes_what_it_read() {
        let mut env = vec![
            ("EXAMPLE_ONE".to_string(), "first".to_string()),
            ("EXAMPLE_TWO".to_string(), "second".to_string()),
        ];
        let mut got = Vec::new();
        uses(
            "$a = f ($env:EXAMPLE_ONE.ToCharArray()); Remove-Item Env:EXAMPLE_ONE",
            &mut env,
            &mut got,
        );
        assert_eq!(got, [("a".to_string(), "first".to_string())]);
        assert_eq!(env, [("EXAMPLE_TWO".to_string(), "second".to_string())]);
        // Gone is gone: a second read of it gets nothing.
        uses(
            "$b = f ($env:EXAMPLE_ONE.ToCharArray())",
            &mut env,
            &mut got,
        );
        assert_eq!(got.len(), 1);
    }

    #[test]
    fn a_line_that_goes_on_is_not_whole() {
        for open in ["Get-Service |", "Get-Date `", "'text", "\"te`\"xt", "f (1,"] {
            assert!(!whole(open), "{open}");
        }
        for closed in ["Get-Date", "'it''s'", "\"a `\" b\"", "f (1, 2) { }"] {
            assert!(whole(closed), "{closed}");
        }
    }
}
