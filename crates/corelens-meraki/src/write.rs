//! Changes to the Dashboard: PUT, POST and DELETE, each only with an
//! [`Approved`].
//!
//! Reading stays GET-only in [`crate::http`]. This module is the one place a
//! change is sent from, and every call in it takes an [`Approved`], which the
//! change pipeline makes once the engineer approved that one change with its
//! name typed. It goes to the same named hosts as a read (Meraki's own, or
//! loopback for a test client), with the key in a header, never in the URL.
//!
//! **Nothing is sent twice.** A request that may have reached the Dashboard
//! is never repeated: a network error or a 5xx is reported as it is, and the
//! caller reads the state back to tell what happened. The two answers that
//! say the request was not taken are followed: a redirect to the
//! organisation's shard (the same request, sent where the Dashboard says it
//! belongs) and a 429 (the rate limit, which processes nothing), waited out
//! a bounded number of times.

use std::io;
use std::time::Duration;

use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;

use crate::http::{self, Response, Url};
use crate::{resolve, Client, Error, Result};

/// A write's three verbs. There is no other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Put,
    Post,
    Delete,
}

impl Method {
    fn verb(self) -> &'static str {
        match self {
            Method::Put => "PUT",
            Method::Post => "POST",
            Method::Delete => "DELETE",
        }
    }
}

/// The engineer's approval of one change, as the change pipeline makes it.
///
/// Its field is private, so it is made only through [`Approved::after_approval`],
/// which wants the name the engineer typed and the name the dialog asked
/// for. The change pipeline calls it once that decision is recorded in the
/// ledger; nothing else in Corelens does.
#[derive(Debug)]
pub struct Approved {
    change: String,
}

impl Approved {
    /// The approval of change `change_id`, where `typed` is exactly the
    /// `expected` name the dialog showed; none otherwise.
    pub fn after_approval(change_id: &str, typed: &str, expected: &str) -> Option<Approved> {
        let expected = expected.trim();
        (!change_id.trim().is_empty() && !expected.is_empty() && typed.trim() == expected).then(
            || Approved {
                change: change_id.to_string(),
            },
        )
    }

    /// The change this approval is for.
    pub fn change(&self) -> &str {
        &self.change
    }
}

/// How long one write may take.
const TIMEOUT: Duration = Duration::from_secs(60);
/// A 429 waited out at most this many times; it processes nothing.
const RATE_LIMITED: u32 = 3;
const MAX_REDIRECTS: u32 = 5;

/// A path under the API's base: `/networks/{id}/...`, nothing that could
/// name another host or climb out of the API, plainly or percent-encoded.
fn checked_path(path: &str) -> Result<&str> {
    let ok = path.starts_with('/')
        && !path.contains("://")
        && !path.contains("..")
        && !path.contains('%')
        && !path.contains('\\')
        && !path.chars().any(|c| c.is_whitespace() || c.is_control());
    if ok {
        Ok(path)
    } else {
        Err(Error::Refused(format!(
            "not a Dashboard API path this sends a change to: {path}"
        )))
    }
}

/// Sends one change and returns what the Dashboard answered: the decoded
/// body, or `null` where there is none (a DELETE's 204).
pub async fn send(
    client: &Client,
    approved: &Approved,
    method: Method,
    path: &str,
    body: Option<&Value>,
) -> Result<Value> {
    let _ = approved.change();
    let mut url = client.url(checked_path(path)?, &[])?;
    if !client.may_follow(&url) {
        return Err(Error::Refused(format!(
            "{} is not a Meraki host; nothing was sent there",
            url.host
        )));
    }
    let payload = match (method, body) {
        (Method::Delete, _) | (_, None) => None,
        (_, Some(v)) => Some(serde_json::to_vec(v).map_err(|e| Error::Decode(e.to_string()))?),
    };
    let mut redirects = 0;
    let mut limited = 0;
    loop {
        client.gate().await;
        let response = exchange(&url, method, &client.key, payload.as_deref())
            .await
            .map_err(|e| {
                Error::Network(format!(
                    "{e}; the change may or may not have reached the Dashboard, and was not sent again"
                ))
            })?;
        if matches!(response.status, 301 | 302 | 307 | 308) {
            let Some(location) = response.header("location") else {
                return Err(Error::Decode(format!(
                    "HTTP {} with nowhere to go",
                    response.status
                )));
            };
            redirects += 1;
            if redirects > MAX_REDIRECTS {
                return Err(Error::Network("redirected too many times".into()));
            }
            let next = resolve(&url, location)
                .ok_or_else(|| Error::Decode(format!("bad redirect: {location}")))?;
            url = client.follow(next, "redirected to")?;
            continue;
        }
        if response.status == 429 && limited < RATE_LIMITED {
            limited += 1;
            let after = response
                .header("retry-after")
                .and_then(|v| v.trim().parse::<u64>().ok())
                .map(Duration::from_secs)
                .unwrap_or(Duration::from_secs(2))
                .min(Duration::from_secs(30));
            tokio::time::sleep(after).await;
            continue;
        }
        Client::check(&response)?;
        if response.body.iter().all(u8::is_ascii_whitespace) {
            return Ok(Value::Null);
        }
        return serde_json::from_slice(&response.body).map_err(|e| Error::Decode(e.to_string()));
    }
}

/// One request with a body, over the same TLS stack as a read.
async fn exchange(
    url: &Url,
    method: Method,
    key: &str,
    body: Option<&[u8]>,
) -> io::Result<Response> {
    let one_line = |s: &str| !s.chars().any(|c| c.is_whitespace() || c.is_control());
    if !one_line(&url.target) || !one_line(&url.host) || !one_line(key) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a request this client sends",
        ));
    }
    let mut head = format!(
        "{} {} HTTP/1.1\r\nHost: {}\r\nX-Cisco-Meraki-API-Key: {key}\r\nAccept: application/json\r\nUser-Agent: Corelens/{}\r\n",
        method.verb(),
        url.target,
        url.host,
        env!("CARGO_PKG_VERSION")
    );
    match body {
        Some(b) => head.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            b.len()
        )),
        None => head.push_str("Content-Length: 0\r\n"),
    }
    head.push_str("Connection: close\r\n\r\n");
    let mut request = head.into_bytes();
    if let Some(b) = body {
        request.extend_from_slice(b);
    }

    let connect = TcpStream::connect((url.host.as_str(), url.port));
    let stream = tokio::time::timeout(TIMEOUT, connect)
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "timed out connecting"))??;
    stream.set_nodelay(true).ok();
    let raw = if url.tls {
        let name = rustls_pki_types::ServerName::try_from(url.host.clone())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "not a server name"))?;
        let connector = tokio_rustls::TlsConnector::from(http::tls_config());
        let mut tls = tokio::time::timeout(TIMEOUT, connector.connect(name, stream))
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "timed out in the handshake"))??;
        tls.write_all(&request).await?;
        tls.flush().await?;
        http::read_all(&mut tls, TIMEOUT).await?
    } else {
        // Plain HTTP for a test client on loopback only; `send` refuses any
        // other plain URL through `may_follow`.
        let mut plain = stream;
        plain.write_all(&request).await?;
        plain.flush().await?;
        http::read_all(&mut plain, TIMEOUT).await?
    };
    http::parse(&raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_percent_encoded_path_is_refused() {
        for bad in [
            "/networks/N_1/%2e%2e/organizations",
            "/networks/%2E%2E/x",
            "/networks/N_1%2fadmin",
        ] {
            assert!(checked_path(bad).is_err(), "{bad}");
        }
        assert!(checked_path("/networks/N_1/wireless/ssids/0").is_ok());
    }
}
