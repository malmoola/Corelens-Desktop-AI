//! Cisco PSIRT openVuln API, version 2.
//!
//! An OAuth2 client-credentials token from `id.cisco.com`, then
//! `GET https://apix.cisco.com/security/advisories/v2/OSType/{type}?version=…`
//! for ios, iosxe, nxos, asa, ftd and fmc, with `platformAlias` for the
//! types that take one where the device's model names a known family.
//! The API allows 5 calls a second and 30 a minute per application, so
//! calls are spaced two seconds apart.

use std::time::{Duration, Instant};

use serde_json::Value;

use crate::http::{encode, Endpoint};
use crate::{
    list_of, normalise_severity, number_of, status_error, text_of, Advisory, Identified, Request,
    SourceId,
};

pub const TOKEN_HOST: &str = "id.cisco.com";
pub const API_HOST: &str = "apix.cisco.com";
const TOKEN_URL: &str = "https://id.cisco.com/oauth2/default/v1/token";
const BASE: &str = "/security/advisories/v2";

pub const PAUSE: Duration = Duration::from_millis(2_100);

const TOKEN: Endpoint = Endpoint {
    hosts: &[TOKEN_HOST],
    timeout: Duration::from_secs(20),
    max_bytes: 64 * 1024,
};
const API: Endpoint = Endpoint {
    hosts: &[API_HOST],
    timeout: Duration::from_secs(45),
    max_bytes: 16 * 1024 * 1024,
};

/// The openVuln platform alias a model belongs to, for the OS types that
/// take one; none where the model does not say.
pub fn platform_alias(os_type: &str, model: &str) -> Option<&'static str> {
    let m = model.trim().to_ascii_uppercase().replace(['-', ' '], "");
    let starts = |p: &str| m.starts_with(p);
    match os_type {
        "nxos" => Some(if starts("N9K") || starts("NEXUS9") {
            "NEXUS9000"
        } else if starts("N7K") || starts("NEXUS7") || starts("N77") {
            "NEXUS7000"
        } else if starts("N6K") || starts("NEXUS6") {
            "NEXUS6000"
        } else if starts("N5K") || starts("NEXUS5") {
            "NEXUS5000"
        } else if starts("N3K") || starts("NEXUS3") {
            "NEXUS3000"
        } else if starts("N1000V") || starts("NEXUS1000V") {
            "NEXUS1000V"
        } else if starts("MDS9") || starts("DSC9") {
            "MDS9000"
        } else {
            return None;
        }),
        "asa" | "ftd" => Some(if starts("ASAV") {
            "ASAV"
        } else if starts("ASA55") && m.contains('X') {
            "ASA5500X"
        } else if starts("ASA55") {
            "ASA5500"
        } else if starts("ISA3000") {
            "ISA3000"
        } else if starts("FPR1") {
            "FPR1000"
        } else if starts("FPR21") {
            "FPR2100"
        } else if starts("FPR31") {
            "FWL3100"
        } else if starts("FPR41") {
            "FPR4100"
        } else if starts("FPR9") {
            "FPR9000"
        } else {
            return None;
        }),
        _ => None,
    }
}

/// The request for one platform and version.
pub fn request(id: &Identified) -> Option<Request> {
    let os = id.platform.cisco?;
    let alias = platform_alias(os, &id.model);
    let mut sent = format!("{BASE}/OSType/{os}?version={}", encode(&id.version));
    if let Some(a) = alias {
        sent.push_str(&format!("&platformAlias={a}"));
    }
    Some(Request {
        source: SourceId::CiscoPsirt,
        host: API_HOST.into(),
        platform: os.into(),
        model: alias.map(str::to_string),
        version: id.version.clone(),
        sent,
    })
}

pub struct Client {
    creds: Option<(String, String)>,
    token: Option<(String, Instant)>,
}

impl Client {
    pub fn new(creds: Option<(String, String)>) -> Client {
        Client { creds, token: None }
    }

    async fn token(&mut self) -> Result<String, String> {
        if let Some((t, until)) = &self.token {
            if Instant::now() < *until {
                return Ok(t.clone());
            }
        }
        let (id, secret) = self
            .creds
            .as_ref()
            .ok_or("No Cisco API client is saved in Settings.")?;
        let r = TOKEN
            .post_form(
                TOKEN_URL,
                &[],
                &[
                    ("client_id", id.as_str()),
                    ("client_secret", secret.as_str()),
                    ("grant_type", "client_credentials"),
                ],
            )
            .await
            .map_err(|e| format!("Cisco's sign-in could not be reached: {e}"))?;
        if r.status != 200 {
            return Err(format!(
                "Cisco's sign-in refused the API client ({}): check the client ID and secret in Settings.",
                r.status
            ));
        }
        let v: Value = serde_json::from_slice(&r.body)
            .map_err(|_| "Cisco's sign-in answered something that is not JSON.")?;
        let token = v
            .get("access_token")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty() && !t.chars().any(|c| c.is_whitespace() || c.is_control()))
            .ok_or("Cisco's sign-in gave no token.")?
            .to_string();
        let life = v.get("expires_in").and_then(number_of).unwrap_or(3600.0);
        // Renewed a minute early, so a token never runs out mid-check.
        let until = Instant::now() + Duration::from_secs((life as u64).saturating_sub(60).max(60));
        self.token = Some((token.clone(), until));
        Ok(token)
    }

    pub async fn advisories(&mut self, r: &Request) -> Result<Vec<Advisory>, String> {
        let token = self.token().await?;
        let auth = format!("Bearer {token}");
        let url = format!("https://{API_HOST}{}", r.sent);
        let res = API
            .get(&url, &[("Authorization", &auth)])
            .await
            .map_err(|e| format!("Cisco PSIRT openVuln could not be reached: {e}"))?;
        match res.status {
            200 => {}
            // "No data found": nothing affects this version.
            404 => return Ok(Vec::new()),
            406 => {
                return Err(format!(
                    "Cisco PSIRT openVuln does not know version {} of {}.",
                    r.version, r.platform
                ))
            }
            s if s == 403
                && res
                    .header("X-Mashery-Error-Code")
                    .is_some_and(|c| c.contains("OVER_RATE")) =>
            {
                return Err(status_error(SourceId::CiscoPsirt, 429));
            }
            s => return Err(status_error(SourceId::CiscoPsirt, s)),
        }
        let v: Value = serde_json::from_slice(&res.body)
            .map_err(|_| "Cisco PSIRT openVuln answered something that is not JSON.")?;
        Ok(parse(&v))
    }
}

/// The advisories of one answer. The API sends some lists as arrays and
/// some as one string, and the score as a number or as text; both are read.
pub fn parse(v: &Value) -> Vec<Advisory> {
    let Some(list) = v.get("advisories").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|a| {
            let id = a.get("advisoryId").and_then(text_of)?;
            let cvss = a.get("cvssBaseScore").and_then(number_of);
            let sir = a.get("sir").and_then(text_of).unwrap_or_default();
            let severity = match normalise_severity(&sir).as_str() {
                "Unknown" => crate::severity_of(cvss).to_string(),
                s => s.to_string(),
            };
            let url = a
                .get("publicationUrl")
                .and_then(text_of)
                .filter(|u| u.starts_with("https://"))
                .unwrap_or_else(|| format!("https://sec.cloudapps.cisco.com/security/center/content/CiscoSecurityAdvisory/{id}"));
            Some(Advisory {
                cves: a.get("cves").map(list_of).unwrap_or_default().into_iter().filter(|c| c.starts_with("CVE-")).collect(),
                title: a.get("advisoryTitle").and_then(text_of).unwrap_or_else(|| id.clone()),
                severity,
                cvss,
                affected: None,
                fixed: a.get("firstFixed").map(list_of).unwrap_or_default(),
                exploited: false,
                source: SourceId::CiscoPsirt,
                url,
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
        assert_eq!(API.hosts, &[API_HOST]);
        for url in [
            "https://example.invalid/x".to_string(),
            format!("https://{}.example.invalid/x", API_HOST),
            format!("http://{}/x", API_HOST),
            format!("https://user@{}/x", API_HOST),
            format!("https://{}:8443/x", API_HOST),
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
        assert_eq!(TOKEN.hosts, &[TOKEN_HOST]);
        for url in [
            "https://example.invalid/x".to_string(),
            format!("https://{}.example.invalid/x", TOKEN_HOST),
            format!("http://{}/x", TOKEN_HOST),
            format!("https://user@{}/x", TOKEN_HOST),
            format!("https://{}:8443/x", TOKEN_HOST),
        ] {
            let e = TOKEN.get(&url, &[]).await.expect_err(&url);
            assert!(
                matches!(
                    e.kind(),
                    std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::InvalidInput
                ),
                "{url}: {e}"
            );
        }
        // A form is posted to the token host only.
        let e = TOKEN
            .post_form(&format!("https://{API_HOST}/x"), &[], &[("a", "b")])
            .await
            .expect_err("the API host is not the token host");
        assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied);
    }
}
