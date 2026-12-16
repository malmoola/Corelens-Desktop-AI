//! CISA's Known Exploited Vulnerabilities catalogue, as its JSON feed.
//!
//! Downloaded whole, once per check (and kept for the session): the request
//! carries nothing about any device. Each CVE it lists marks the other
//! sources' advisories as exploited.

use std::collections::BTreeSet;
use std::time::Duration;

use serde_json::Value;

use crate::http::Endpoint;
use crate::{status_error, Download, SourceId};

pub const HOST: &str = "www.cisa.gov";
const PATH: &str = "/sites/default/files/feeds/known_exploited_vulnerabilities.json";

const FEED: Endpoint = Endpoint {
    hosts: &[HOST],
    timeout: Duration::from_secs(60),
    max_bytes: 32 * 1024 * 1024,
};

pub fn download() -> Download {
    Download {
        source: SourceId::CisaKev,
        host: HOST.into(),
        sent: PATH.into(),
    }
}

/// The CVE ids the catalogue lists.
pub async fn fetch() -> Result<BTreeSet<String>, String> {
    let res = FEED
        .get(&format!("https://{HOST}{PATH}"), &[])
        .await
        .map_err(|e| format!("CISA's catalogue could not be downloaded: {e}"))?;
    if res.status != 200 {
        return Err(status_error(SourceId::CisaKev, res.status));
    }
    let v: Value = serde_json::from_slice(&res.body)
        .map_err(|_| "CISA's catalogue is not JSON.".to_string())?;
    Ok(parse(&v))
}

pub fn parse(v: &Value) -> BTreeSet<String> {
    v.get("vulnerabilities")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|x| x.get("cveID").and_then(Value::as_str))
        .map(|s| s.trim().to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A URL for any host but this source's own is refused before a
    /// connection is opened.
    #[tokio::test]
    async fn only_this_sources_own_hosts_are_reached() {
        assert_eq!(FEED.hosts, &[HOST]);
        for url in [
            "https://example.invalid/x".to_string(),
            format!("https://{}.example.invalid/x", HOST),
            format!("http://{}/x", HOST),
            format!("https://user@{}/x", HOST),
            format!("https://{}:8443/x", HOST),
        ] {
            let e = FEED.get(&url, &[]).await.expect_err(&url);
            assert!(
                matches!(
                    e.kind(),
                    std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::InvalidInput
                ),
                "{url}: {e}"
            );
        }
    }
}
