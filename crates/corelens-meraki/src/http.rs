//! One HTTP GET, over TLS, with no HTTP crate.
//!
//! Q-008 asks what "no HTTP client in the Rust core" forbids, and reads the
//! rule as: no general-purpose client that could be pointed anywhere, and no
//! `reqwest`/`hyper` in the tree. This is the narrow thing that rule leaves
//! room for — a request builder that can only issue a GET, to one named host,
//! over the same rustls stack `corelens-probe` already uses for reading a
//! certificate.
//!
//! **It has no other method.** Not "does not currently send POST": there is no
//! code here that could. Reading is GET-only; a change goes only through
//! [`crate::write`], which takes an approval the change pipeline makes
//! after the engineer approved that change, and nothing else.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// Where a request goes: scheme, host, port, and everything after the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    pub tls: bool,
    pub host: String,
    pub port: u16,
    /// Path and query together, as they go on the request line.
    pub target: String,
}

impl Url {
    /// Splits a URL by hand. A whole URL crate is not worth carrying for the
    /// two shapes this ever sees: the base, and whatever `Link: rel=next`
    /// hands back.
    pub fn parse(raw: &str) -> Option<Url> {
        // The target is written into the request line as it stands, and the
        // key follows it in a header. A space would end the target early and
        // a line ending would end the request, with whatever came after it
        // read as a second one, of any method. An identifier is neither.
        if raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return None;
        }
        let (scheme, rest) = raw.split_once("://")?;
        let tls = match scheme {
            "https" => true,
            "http" => false,
            _ => return None,
        };
        let (authority, path) = match rest.find('/') {
            Some(at) => (&rest[..at], &rest[at..]),
            None => (rest, "/"),
        };
        if authority.is_empty() {
            return None;
        }
        // No user info: `https://user@host/` is not a shape this talks to, and
        // accepting it is how a host gets mistaken for a password.
        if authority.contains('@') {
            return None;
        }
        let (host, port) = match authority.rsplit_once(':') {
            Some((h, p)) => (h, p.parse().ok()?),
            None => (authority, if tls { 443 } else { 80 }),
        };
        Some(Url {
            tls,
            host: host.to_string(),
            port,
            target: path.to_string(),
        })
    }

    pub fn is_loopback(&self) -> bool {
        self.host == "localhost"
            || self
                .host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    }
}

/// Reads one answer off the connection, shared with the other clients.
pub(crate) use corelens_wire::http1::parse;
/// An answer as read: status, headers and body.
pub use corelens_wire::http1::Response;

pub(crate) fn tls_config() -> Arc<rustls::ClientConfig> {
    // Built once: setting up a root store per request is the slow part of a
    // TLS handshake done badly.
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

/// Issues one GET and reads the whole answer.
///
/// `headers` are added verbatim; the API key is one of them, and never appears
/// in the URL, where it would end up in any log that records one.
pub async fn get(url: &Url, headers: &[(&str, &str)], timeout: Duration) -> io::Result<Response> {
    // Held here as well as where a URL is read: this is the line that is sent.
    let one_line = |s: &str| !s.chars().any(|c| c.is_whitespace() || c.is_control());
    if !one_line(&url.target) || !one_line(&url.host) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a request this client sends",
        ));
    }
    let mut request = format!("GET {} HTTP/1.1\r\nHost: {}\r\n", url.target, url.host);
    for (k, v) in headers {
        request.push_str(&format!("{k}: {v}\r\n"));
    }
    // Read to the end of the stream rather than juggling a connection pool:
    // this client makes a handful of calls when somebody presses a button.
    request.push_str("Connection: close\r\n\r\n");

    let connect = TcpStream::connect((url.host.as_str(), url.port));
    let stream = tokio::time::timeout(timeout, connect)
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "timed out connecting"))??;
    stream.set_nodelay(true).ok();

    let raw = if url.tls {
        let name = rustls_pki_types::ServerName::try_from(url.host.clone())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "not a server name"))?;
        let connector = tokio_rustls::TlsConnector::from(tls_config());
        let mut tls = tokio::time::timeout(timeout, connector.connect(name, stream))
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "timed out in the handshake"))??;
        tls.write_all(request.as_bytes()).await?;
        tls.flush().await?;
        read_all(&mut tls, timeout).await?
    } else {
        // Plain HTTP exists for the tests, which stand up a server on
        // loopback. `Client` refuses a non-loopback plain URL.
        let mut plain = stream;
        plain.write_all(request.as_bytes()).await?;
        plain.flush().await?;
        read_all(&mut plain, timeout).await?
    };

    parse(&raw)
}

pub(crate) async fn read_all<S>(stream: &mut S, timeout: Duration) -> io::Result<Vec<u8>>
where
    S: tokio::io::AsyncRead + Unpin,
{
    let mut out = Vec::new();
    tokio::time::timeout(timeout, stream.read_to_end(&mut out))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "timed out reading the answer"))??;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Says this integration is read-only **by construction** — not
    /// "does not currently send a POST". That is a claim about the source, so
    /// it is checked against the source.
    ///
    /// If a write is ever genuinely wanted, this test is the conversation: it
    /// fails, and whoever wants it has to change a decision rather than add a
    /// line.
    #[test]
    fn this_module_can_issue_no_method_but_get() {
        // The real code only: not this test, and not the prose above it, both
        // of which name the verbs in order to forbid them.
        let source = include_str!("http.rs");
        let code: String = source
            .split("#[cfg(test)]")
            .next()
            .expect("the code before the tests")
            .lines()
            .map(str::trim_start)
            .filter(|l| !l.starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");

        assert_eq!(
            code.matches("GET {}").count(),
            1,
            "the request line moved or multiplied"
        );
        for verb in ["POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"] {
            assert!(
                !code.contains(verb),
                "{verb} appears in the HTTP module's code; Says this cannot write",
            );
        }
    }

    #[test]
    fn a_url_comes_apart_the_way_a_request_needs_it() {
        let u = Url::parse("https://api.meraki.com/api/v1/organizations").expect("parsed");
        assert!(u.tls && u.port == 443 && u.host == "api.meraki.com");
        assert_eq!(u.target, "/api/v1/organizations");
        // A `Link: rel=next` carries the query, which has to survive.
        let p = Url::parse("https://api.meraki.com/api/v1/x?perPage=1000&startingAfter=abc")
            .expect("parsed");
        assert_eq!(p.target, "/api/v1/x?perPage=1000&startingAfter=abc");
        let local = Url::parse("http://127.0.0.1:8080/x").expect("parsed");
        assert!(!local.tls && local.port == 8080 && local.is_loopback());
        assert!(Url::parse("https://localhost/x")
            .expect("parsed")
            .is_loopback());
        assert!(!Url::parse("https://api.meraki.com/x")
            .expect("parsed")
            .is_loopback());
        // Not shapes this talks to, and a host mistaken for a credential is
        // worse than a refusal.
        assert!(Url::parse("ftp://host/x").is_none());
        assert!(Url::parse("https://user:pass@host/x").is_none());
        assert!(Url::parse("not a url").is_none());
    }

    #[test]
    fn a_chunked_answer_is_put_back_together() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
        let r = parse(raw).expect("parsed");
        assert_eq!(r.status, 200);
        assert_eq!(r.body, b"hello world");
    }

    #[test]
    fn a_counted_answer_stops_where_it_says_it_does() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n[]trailing rubbish";
        assert_eq!(parse(raw).expect("parsed").body, b"[]");
    }

    #[test]
    fn headers_are_found_whatever_case_they_arrived_in() {
        let raw = b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 2\r\nlink: <https://x/2>; rel=next\r\n\r\n";
        let r = parse(raw).expect("parsed");
        assert_eq!(r.status, 429);
        assert_eq!(r.header("retry-after"), Some("2"));
        assert_eq!(r.header("LINK"), Some("<https://x/2>; rel=next"));
        assert_eq!(r.header("nothing"), None);
    }
}
