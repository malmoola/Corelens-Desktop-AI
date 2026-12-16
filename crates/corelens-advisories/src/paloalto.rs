//! Palo Alto Networks' own security advisories, by PAN-OS version.
//!
//! `GET https://security.paloaltonetworks.com/json?product=PAN-OS&version=
//! PAN-OS+<version>` lists the condensed advisories that affect that
//! version (the version carries the product's name, as the site's own
//! search sends it). Each has an `ID`, a title, a base score and severity,
//! the affected ranges and the fixed releases.

use std::time::Duration;

use serde_json::Value;

use crate::http::{encode, Endpoint};
use crate::{
    list_of, normalise_severity, number_of, severity_of, status_error, text_of, Advisory,
    Identified, Request, SourceId,
};

pub const HOST: &str = "security.paloaltonetworks.com";

const API: Endpoint = Endpoint {
    hosts: &[HOST],
    timeout: Duration::from_secs(45),
    max_bytes: 16 * 1024 * 1024,
};

pub fn request(id: &Identified) -> Option<Request> {
    if !id.platform.paloalto {
        return None;
    }
    Some(Request {
        source: SourceId::PaloAlto,
        host: HOST.into(),
        platform: "PAN-OS".into(),
        model: None,
        version: id.version.clone(),
        sent: format!(
            "/json?product=PAN-OS&version={}",
            encode(&format!("PAN-OS {}", id.version))
        ),
    })
}

pub async fn advisories(r: &Request) -> Result<Vec<Advisory>, String> {
    let res = API
        .get(&format!("https://{HOST}{}", r.sent), &[])
        .await
        .map_err(|e| format!("Palo Alto Networks' advisories could not be reached: {e}"))?;
    if res.status != 200 {
        return Err(status_error(SourceId::PaloAlto, res.status));
    }
    let v: Value = serde_json::from_slice(&res.body)
        .map_err(|_| "Palo Alto Networks answered something that is not JSON.".to_string())?;
    Ok(parse(&v))
}

pub fn parse(v: &Value) -> Vec<Advisory> {
    let list = v
        .as_array()
        .or_else(|| v.get("data").and_then(Value::as_array))
        .cloned()
        .unwrap_or_default();
    list.iter()
        .filter_map(|a| {
            let id = a.get("ID").and_then(text_of)?;
            let cvss = a.get("baseScore").and_then(number_of);
            let severity = a
                .get("baseSeverity")
                .or_else(|| a.get("severity"))
                .and_then(text_of)
                .map(|s| normalise_severity(&s))
                .filter(|s| s != "Unknown")
                .unwrap_or_else(|| severity_of(cvss).to_string());
            let affected = a.get("affected").map(list_of).unwrap_or_default();
            Some(Advisory {
                cves: if id.starts_with("CVE-") {
                    vec![id.clone()]
                } else {
                    Vec::new()
                },
                title: a
                    .get("title")
                    .and_then(text_of)
                    .unwrap_or_else(|| id.clone()),
                severity,
                cvss,
                affected: (!affected.is_empty()).then(|| affected.join(", ")),
                fixed: a.get("fixed").map(list_of).unwrap_or_default(),
                exploited: false,
                source: SourceId::PaloAlto,
                url: format!("https://{HOST}/{}", encode(&id)),
                condition: None,
                id,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A URL for any host but this source's own is refused before a
    /// connection is opened.
    #[tokio::test]
    async fn only_this_sources_own_hosts_are_reached() {
        assert_eq!(API.hosts, &[HOST]);
        for url in [
            "https://example.invalid/x".to_string(),
            format!("https://{}.example.invalid/x", HOST),
            format!("http://{}/x", HOST),
            format!("https://user@{}/x", HOST),
            format!("https://{}:8443/x", HOST),
        ] {
            let e = API.get(&url, &[]).await.expect_err(&url);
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
