//! The Dashboard's live tools: ping, ARP table, MAC table and cable test.
//!
//! A live tool is started with a POST and read back with a GET by the id
//! the POST returns. None of the four changes a configuration: they run a
//! test on the device and report it. A cable test does briefly take the
//! tested ports' link down, which is why each run is approved by a person
//! one at a time before it reaches this module.
//!
//! **This is the only place in the crate that sends anything but a GET.**
//! [`LiveClient`] is a separate type from [`crate::Client`], so the
//! read-only client stays read-only by construction, and it sends a POST
//! to exactly four paths, `/devices/{serial}/liveTools/{ping|arpTable|
//! macTable|cableTest}`, and a GET only to the result of one of them. Any
//! other path is refused before a connection is made, and the host rule is
//! the read-only client's: Meraki's own hosts over TLS, or loopback for a
//! test client.
//!
//! A run needs an [`ApprovedRun`], which names the approval record it was
//! granted under and is consumed by the run: one approval, one run.

use std::io;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;

use crate::http::{self, Url};
use crate::troubleshoot::{normal_mac, segment};
use crate::{is_meraki_host, Error, Result, BASE};

const TIMEOUT: Duration = Duration::from_secs(30);
/// Between two requests of one run: under the per-organisation rate limit.
const GAP: Duration = Duration::from_millis(250);
/// How long a run is waited for, in polls of [`POLL`].
const POLLS: u32 = 30;
const POLL: Duration = Duration::from_secs(2);
const MAX_REDIRECTS: u32 = 3;
const MAX_CABLE_PORTS: usize = 8;

/// Which live tool, with what it takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveTool {
    /// Pings an address or a name from the device, `count` times (1 to 5).
    Ping {
        target: String,
        count: u32,
    },
    ArpTable,
    /// The MAC table, for one MAC or all of it.
    MacTable {
        mac: Option<String>,
    },
    /// A cable test of these switch ports. Their links drop while it runs.
    CableTest {
        ports: Vec<String>,
    },
}

impl LiveTool {
    /// The last segment of its path.
    pub fn path_name(&self) -> &'static str {
        match self {
            LiveTool::Ping { .. } => "ping",
            LiveTool::ArpTable => "arpTable",
            LiveTool::MacTable { .. } => "macTable",
            LiveTool::CableTest { .. } => "cableTest",
        }
    }

    /// The field of the POST's answer that names the run.
    fn id_field(&self) -> &'static str {
        match self {
            LiveTool::Ping { .. } => "pingId",
            LiveTool::ArpTable => "arpTableId",
            LiveTool::MacTable { .. } => "macTableId",
            LiveTool::CableTest { .. } => "cableTestId",
        }
    }

    /// Whether running it disturbs traffic.
    pub fn disruptive(&self) -> bool {
        matches!(self, LiveTool::CableTest { .. })
    }

    /// The tool, checked, from its name and arguments.
    pub fn parse(
        name: &str,
        ping_target: Option<&str>,
        count: Option<u32>,
        mac: Option<&str>,
        ports: &[String],
    ) -> Result<LiveTool> {
        match name.trim().to_ascii_lowercase().as_str() {
            "ping" => {
                let t = ping_target.unwrap_or("").trim();
                let ok = !t.is_empty()
                    && t.len() <= 253
                    && t.chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'));
                if !ok {
                    return Err(Error::Refused(
                        "a ping needs ping_target: an IP address or a host name".into(),
                    ));
                }
                Ok(LiveTool::Ping {
                    target: t.to_string(),
                    count: count.unwrap_or(5).clamp(1, 5),
                })
            }
            "arptable" | "arp_table" | "arp" => Ok(LiveTool::ArpTable),
            "mactable" | "mac_table" | "mac" => Ok(LiveTool::MacTable {
                mac: match mac.map(str::trim).filter(|m| !m.is_empty()) {
                    Some(m) => Some(
                        normal_mac(m)
                            .ok_or_else(|| Error::Refused(format!("{m:?} is not a MAC address")))?,
                    ),
                    None => None,
                },
            }),
            "cabletest" | "cable_test" | "cable" => {
                if ports.is_empty() || ports.len() > MAX_CABLE_PORTS {
                    return Err(Error::Refused(format!(
                        "a cable test needs 1 to {MAX_CABLE_PORTS} ports"
                    )));
                }
                let mut checked = Vec::new();
                for p in ports {
                    checked.push(segment("port", p)?.to_string());
                }
                Ok(LiveTool::CableTest { ports: checked })
            }
            other => Err(Error::Refused(format!(
                "{other:?} is not a live tool: ping, arpTable, macTable or cableTest"
            ))),
        }
    }

    fn body(&self) -> Value {
        match self {
            LiveTool::Ping { target, count } => json!({ "target": target, "count": count }),
            LiveTool::ArpTable => json!({}),
            LiveTool::MacTable { mac: Some(m) } => json!({ "mac": m }),
            LiveTool::MacTable { mac: None } => json!({}),
            LiveTool::CableTest { ports } => json!({ "ports": ports }),
        }
    }

    /// What it does, as the approval dialog says it.
    pub fn describe(&self) -> String {
        match self {
            LiveTool::Ping { target, count } => format!("ping {target} ({count} packets)"),
            LiveTool::ArpTable => "read the ARP table".into(),
            LiveTool::MacTable { mac: Some(m) } => format!("look up {m} in the MAC table"),
            LiveTool::MacTable { mac: None } => "read the MAC table".into(),
            LiveTool::CableTest { ports } => format!(
                "cable test of {} {} ({} while it runs)",
                if ports.len() == 1 { "port" } else { "ports" },
                ports.join(", "),
                if ports.len() == 1 {
                    "its link drops"
                } else {
                    "their links drop"
                }
            ),
        }
    }
}

/// One approved run of one live tool on one device. It carries the id of
/// the approval record it was granted under, cannot be copied, and is
/// consumed by [`LiveClient::run`].
#[derive(Debug)]
pub struct ApprovedRun {
    approval_id: String,
    serial: String,
    tool: LiveTool,
}

impl ApprovedRun {
    /// Made by the approval path once a person has approved this run; the
    /// id is that approval's record.
    pub fn granted(approval_id: &str, serial: &str, tool: LiveTool) -> Result<ApprovedRun> {
        let approval_id = approval_id.trim();
        if approval_id.is_empty() {
            return Err(Error::Refused(
                "a live tool runs only under an approval".into(),
            ));
        }
        Ok(ApprovedRun {
            approval_id: approval_id.to_string(),
            serial: segment("serial", serial)?.to_string(),
            tool,
        })
    }

    pub fn approval_id(&self) -> &str {
        &self.approval_id
    }
}

/// What a run came to.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveResult {
    pub approval_id: String,
    pub serial: String,
    pub tool: String,
    pub run_id: String,
    /// `complete`, `failed`, or the last status seen when the wait ended.
    pub status: String,
    /// The answer's results, entries and error, as the Dashboard gave them.
    pub result: Value,
    pub finished: bool,
}

/// The client that runs live tools.
pub struct LiveClient {
    key: String,
    base: String,
    loopback_only: bool,
    poll: Duration,
}

impl LiveClient {
    pub fn new(key: impl Into<String>) -> LiveClient {
        LiveClient {
            key: key.into(),
            base: BASE.to_string(),
            loopback_only: false,
            poll: POLL,
        }
    }

    /// A client pointed at a test server on loopback.
    pub fn for_testing(base: &str, key: impl Into<String>) -> Result<LiveClient> {
        let url = Url::parse(base).ok_or_else(|| Error::Refused(format!("not a URL: {base}")))?;
        if !url.is_loopback() {
            return Err(Error::Refused(
                "a test client may only talk to loopback".into(),
            ));
        }
        Ok(LiveClient {
            key: key.into(),
            base: base.trim_end_matches('/').to_string(),
            loopback_only: true,
            poll: Duration::from_millis(10),
        })
    }

    fn may_send(&self, url: &Url) -> bool {
        if self.loopback_only {
            url.is_loopback()
        } else {
            url.tls && is_meraki_host(&url.host)
        }
    }

    /// The only paths this client sends to: a live tool's start, and one
    /// run's result.
    fn path_allowed(path: &str, post: bool) -> bool {
        let rest = path.split('?').next().unwrap_or("");
        let rest = rest
            .find("/devices/")
            .map(|at| &rest[at + "/devices/".len()..])
            .unwrap_or("");
        let parts: Vec<&str> = rest.split('/').collect();
        let tool_ok = |t: &str| matches!(t, "ping" | "arpTable" | "macTable" | "cableTest");
        let id_ok = |s: &str| segment("identifier", s).is_ok();
        match parts.as_slice() {
            [serial, "liveTools", tool] if post => id_ok(serial) && tool_ok(tool),
            [serial, "liveTools", tool, id] if !post => id_ok(serial) && tool_ok(tool) && id_ok(id),
            _ => false,
        }
    }

    async fn send(&self, url: &Url, body: Option<&[u8]>) -> io::Result<http::Response> {
        let headers = [
            ("X-Cisco-Meraki-API-Key", self.key.as_str()),
            ("Accept", "application/json"),
            (
                "User-Agent",
                concat!("Corelens/", env!("CARGO_PKG_VERSION")),
            ),
        ];
        let Some(body) = body else {
            return http::get(url, &headers, TIMEOUT).await;
        };
        let one_line = |s: &str| !s.chars().any(|c| c.is_whitespace() || c.is_control());
        if !one_line(&url.target) || !one_line(&url.host) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a request this client sends",
            ));
        }
        let mut request = format!("POST {} HTTP/1.1\r\nHost: {}\r\n", url.target, url.host);
        for (k, v) in headers {
            request.push_str(&format!("{k}: {v}\r\n"));
        }
        request.push_str("Content-Type: application/json\r\n");
        request.push_str(&format!("Content-Length: {}\r\n", body.len()));
        request.push_str("Connection: close\r\n\r\n");
        let mut bytes = request.into_bytes();
        bytes.extend_from_slice(body);

        let stream =
            tokio::time::timeout(TIMEOUT, TcpStream::connect((url.host.as_str(), url.port)))
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "timed out connecting"))??;
        stream.set_nodelay(true).ok();
        let raw = if url.tls {
            let name = rustls_pki_types::ServerName::try_from(url.host.clone())
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "not a server name"))?;
            let connector = tokio_rustls::TlsConnector::from(http::tls_config());
            let mut tls = tokio::time::timeout(TIMEOUT, connector.connect(name, stream))
                .await
                .map_err(|_| {
                    io::Error::new(io::ErrorKind::TimedOut, "timed out in the handshake")
                })??;
            tls.write_all(&bytes).await?;
            tls.flush().await?;
            http::read_all(&mut tls, TIMEOUT).await?
        } else {
            let mut plain = stream;
            plain.write_all(&bytes).await?;
            plain.flush().await?;
            http::read_all(&mut plain, TIMEOUT).await?
        };
        http::parse(&raw)
    }

    /// One request to an allowed path, following a regional redirect to
    /// Meraki and nowhere else. A redirect of a POST is followed only when
    /// it keeps the method (307, 308).
    async fn call(&self, path: &str, body: Option<&Value>) -> Result<Value> {
        let post = body.is_some();
        if !Self::path_allowed(path, post) {
            return Err(Error::Refused(format!("{path} is not a live tool path")));
        }
        let raw = format!("{}{path}", self.base);
        let mut url =
            Url::parse(&raw).ok_or_else(|| Error::Refused(format!("not a URL: {raw}")))?;
        if !self.may_send(&url) {
            return Err(Error::Refused(format!(
                "{} is not Meraki; nothing was sent",
                url.host
            )));
        }
        let bytes = body.map(|b| b.to_string().into_bytes());
        let mut redirects = 0;
        loop {
            tokio::time::sleep(GAP).await;
            let response = self
                .send(&url, bytes.as_deref())
                .await
                .map_err(|e| Error::Network(e.to_string()))?;
            let keeps_method = matches!(response.status, 307 | 308);
            if keeps_method || (!post && matches!(response.status, 301 | 302)) {
                redirects += 1;
                if redirects > MAX_REDIRECTS {
                    return Err(Error::Network("redirected too many times".into()));
                }
                let location = response
                    .header("location")
                    .ok_or_else(|| Error::Decode("a redirect with nowhere to go".into()))?;
                let next = crate::resolve(&url, location)
                    .ok_or_else(|| Error::Decode(format!("bad redirect: {location}")))?;
                if !self.may_send(&next) || !Self::path_allowed(&next.target, post) {
                    return Err(Error::Refused(format!(
                        "the Meraki API redirected to {}, which this client does not send to; nothing was sent there",
                        next.host
                    )));
                }
                url = next;
                continue;
            }
            if response.status == 401 || response.status == 403 {
                return Err(Error::Unauthorised);
            }
            if response.status >= 300 {
                let said = serde_json::from_slice::<Value>(&response.body)
                    .ok()
                    .and_then(|v| {
                        v.get("errors").and_then(Value::as_array).map(|a| {
                            a.iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join("; ")
                        })
                    })
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("HTTP {}", response.status));
                return Err(Error::Api {
                    status: response.status,
                    message: said,
                });
            }
            return serde_json::from_slice(&response.body)
                .map_err(|e| Error::Decode(e.to_string()));
        }
    }

    /// Starts the approved run, then reads its result until it is complete
    /// or failed, or the wait (about a minute) ends.
    pub async fn run(&self, approved: ApprovedRun) -> Result<LiveResult> {
        let ApprovedRun {
            approval_id,
            serial,
            tool,
        } = approved;
        let name = tool.path_name();
        let started = self
            .call(
                &format!("/devices/{serial}/liveTools/{name}"),
                Some(&tool.body()),
            )
            .await?;
        let run_id = started
            .get(tool.id_field())
            .and_then(|v| match v {
                Value::String(s) => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
            .ok_or_else(|| Error::Decode(format!("the answer named no {}", tool.id_field())))?;
        let run_id = segment("run id", &run_id)?.to_string();
        let mut last = started;
        for _ in 0..POLLS {
            let status = last.get("status").and_then(Value::as_str).unwrap_or("");
            if matches!(status, "complete" | "failed") {
                break;
            }
            tokio::time::sleep(self.poll).await;
            last = self
                .call(
                    &format!("/devices/{serial}/liveTools/{name}/{run_id}"),
                    None,
                )
                .await?;
        }
        let status = last
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string();
        let mut result = serde_json::Map::new();
        for k in ["results", "entries", "error"] {
            if let Some(v) = last.get(k) {
                result.insert(k.to_string(), v.clone());
            }
        }
        Ok(LiveResult {
            approval_id,
            serial,
            tool: name.to_string(),
            run_id,
            finished: matches!(status.as_str(), "complete" | "failed"),
            status,
            result: Value::Object(result),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A POST goes only to the start of one of the four tools, and a GET
    /// only to one run's result.
    #[test]
    fn only_the_four_live_tool_paths_are_allowed() {
        for tool in ["ping", "arpTable", "macTable", "cableTest"] {
            let start = format!("/api/v1/devices/Q2XX-FAKE-0001/liveTools/{tool}");
            assert!(LiveClient::path_allowed(&start, true), "{start}");
            assert!(!LiveClient::path_allowed(&start, false), "a GET of {start}");
            let result = format!("{start}/900");
            assert!(LiveClient::path_allowed(&result, false), "{result}");
            assert!(
                !LiveClient::path_allowed(&result, true),
                "a POST to {result}"
            );
        }
        for path in [
            "/api/v1/devices/Q2XX-FAKE-0001/liveTools/reboot",
            "/api/v1/devices/Q2XX-FAKE-0001/liveTools/blinkLeds",
            "/api/v1/devices/Q2XX-FAKE-0001/reboot",
            "/api/v1/networks/N_1/liveTools/ping",
            "/api/v1/devices/../liveTools/ping",
            "/api/v1/devices/Q2XX-FAKE-0001/liveTools/ping/900/extra",
            "/api/v1/devices/Q2XX-FAKE-0001/switch/ports/3",
            "/api/v1/organizations/1/networks",
        ] {
            assert!(!LiveClient::path_allowed(path, true), "POST {path}");
            assert!(!LiveClient::path_allowed(path, false), "GET {path}");
        }
    }
}
