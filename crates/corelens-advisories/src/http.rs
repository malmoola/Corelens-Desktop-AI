//! The one HTTPS client every online source goes through.
//!
//! It is not a general-purpose client. Each source owns an [`Endpoint`]
//! that names the only hosts it may reach; a URL for any other host, a
//! plain-HTTP URL, or a URL carrying user information is refused before a
//! connection is opened. A source may issue a GET, and the one source that
//! signs in with OAuth (Cisco's) may also POST a form to its token host:
//! nothing else can be sent. Every step has a time limit, and an answer
//! larger than the source's cap is refused rather than read into memory.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// Where a request goes: host and everything after it. Always HTTPS on 443.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    pub host: String,
    /// Path and query together, as they go on the request line.
    pub target: String,
}

impl Url {
    /// An `https://host/path?query` URL; anything else is refused.
    pub fn parse(raw: &str) -> Option<Url> {
        if raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return None;
        }
        let rest = raw.strip_prefix("https://")?;
        let (authority, path) = match rest.find('/') {
            Some(at) => (&rest[..at], &rest[at..]),
            None => (rest, "/"),
        };
        if authority.is_empty() || authority.contains('@') || authority.contains(':') {
            return None;
        }
        Some(Url {
            host: authority.to_ascii_lowercase(),
            target: path.to_string(),
        })
    }
}

#[derive(Debug)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// The hosts one source may reach, its time limit and the largest answer
/// it reads.
#[derive(Debug, Clone)]
pub struct Endpoint {
    pub hosts: &'static [&'static str],
    pub timeout: Duration,
    pub max_bytes: usize,
}

/// Percent-encodes a value for a query string or a form body: everything
/// but unreserved characters.
pub fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

impl Endpoint {
    fn check(&self, raw: &str) -> io::Result<Url> {
        let url = Url::parse(raw).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "not an address this source may use",
            )
        })?;
        if !self.hosts.contains(&url.host.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{} is not a host this source may reach", url.host),
            ));
        }
        Ok(url)
    }

    /// One GET. `headers` are added as given (an API key travels in one,
    /// never in the URL).
    pub async fn get(&self, raw: &str, headers: &[(&str, &str)]) -> io::Result<Response> {
        let url = self.check(raw)?;
        let head = head("GET", &url, headers)?;
        send(&url, head, None, self).await
    }

    /// One POST of a form, for an OAuth token and nothing else.
    pub async fn post_form(
        &self,
        raw: &str,
        headers: &[(&str, &str)],
        form: &[(&str, &str)],
    ) -> io::Result<Response> {
        let url = self.check(raw)?;
        let body: String = form
            .iter()
            .map(|(k, v)| format!("{}={}", encode(k), encode(v)))
            .collect::<Vec<_>>()
            .join("&");
        let mut head = head("POST", &url, headers)?;
        head.push_str("Content-Type: application/x-www-form-urlencoded\r\n");
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
        send(&url, head, Some(body.into_bytes()), self).await
    }
}

fn head(method: &str, url: &Url, headers: &[(&str, &str)]) -> io::Result<String> {
    let one_line = |s: &str| !s.chars().any(|c| c == '\r' || c == '\n' || c.is_control());
    if !one_line(&url.target)
        || url.target.contains(' ')
        || !headers.iter().all(|(k, v)| one_line(k) && one_line(v))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a request this client sends",
        ));
    }
    let mut out = format!(
        "{method} {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: Corelens-Desktop\r\nAccept: application/json\r\nAccept-Encoding: identity\r\n",
        url.target, url.host
    );
    for (k, v) in headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    Ok(out)
}

fn tls_config() -> Arc<rustls::ClientConfig> {
    static CONFIG: std::sync::OnceLock<Arc<rustls::ClientConfig>> = std::sync::OnceLock::new();
    Arc::clone(CONFIG.get_or_init(|| {
        let roots = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        Arc::new(
            rustls::ClientConfig::builder()
                .with_root_certificates(roots)
                .with_no_client_auth(),
        )
    }))
}

async fn send(
    url: &Url,
    mut head: String,
    body: Option<Vec<u8>>,
    ep: &Endpoint,
) -> io::Result<Response> {
    head.push_str("Connection: close\r\n\r\n");
    let timeout = ep.timeout;
    let stream = tokio::time::timeout(timeout, TcpStream::connect((url.host.as_str(), 443)))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "timed out connecting"))??;
    stream.set_nodelay(true).ok();
    let name = rustls_pki_types::ServerName::try_from(url.host.clone())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "not a server name"))?;
    let connector = tokio_rustls::TlsConnector::from(tls_config());
    let mut tls = tokio::time::timeout(timeout, connector.connect(name, stream))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "timed out in the handshake"))??;
    tls.write_all(head.as_bytes()).await?;
    if let Some(b) = body {
        tls.write_all(&b).await?;
    }
    tls.flush().await?;
    let raw = read_capped(&mut tls, timeout, ep.max_bytes).await?;
    parse(&raw)
}

async fn read_capped<S>(stream: &mut S, timeout: Duration, max: usize) -> io::Result<Vec<u8>>
where
    S: tokio::io::AsyncRead + Unpin,
{
    let mut out = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    let read = async {
        loop {
            let n = match stream.read(&mut buf).await {
                Ok(n) => n,
                // A server that closes without TLS's own goodbye has still
                // sent its whole answer when it said how long it was.
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => 0,
                Err(e) => return Err(e),
            };
            if n == 0 {
                return Ok(());
            }
            out.extend_from_slice(&buf[..n]);
            if out.len() > max {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "the answer is larger than this source is allowed to send",
                ));
            }
        }
    };
    tokio::time::timeout(timeout, read)
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "timed out reading the answer"))??;
    Ok(out)
}

fn parse(raw: &[u8]) -> io::Result<Response> {
    let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidData, m.to_string());
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| bad("no end of headers"))?;
    let head = String::from_utf8_lossy(&raw[..split]);
    let mut lines = head.lines();
    let status: u16 = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse().ok())
        .ok_or_else(|| bad("no status code"))?;
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    let find = |name: &str| {
        headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    };
    let rest = &raw[split + 4..];
    let body = if find("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"))
    {
        dechunk(rest)?
    } else if let Some(len) = find("content-length").and_then(|v| v.trim().parse::<usize>().ok()) {
        rest[..len.min(rest.len())].to_vec()
    } else {
        rest.to_vec()
    };
    Ok(Response {
        status,
        headers,
        body,
    })
}

fn dechunk(mut rest: &[u8]) -> io::Result<Vec<u8>> {
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "malformed chunked body");
    let mut out = Vec::new();
    loop {
        let eol = rest.windows(2).position(|w| w == b"\r\n").ok_or_else(bad)?;
        let line = String::from_utf8_lossy(&rest[..eol]);
        let size = usize::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16)
            .map_err(|_| bad())?;
        rest = &rest[eol + 2..];
        if size == 0 {
            return Ok(out);
        }
        if rest.len() < size {
            return Err(bad());
        }
        out.extend_from_slice(&rest[..size]);
        rest = rest.get(size + 2..).unwrap_or(&[]);
    }
}
