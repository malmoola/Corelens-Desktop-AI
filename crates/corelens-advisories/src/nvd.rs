//! NIST's National Vulnerability Database, CVE API 2.0.
//!
//! `GET https://services.nvd.nist.gov/rest/json/cves/2.0?virtualMatchString=
//! cpe:2.3:o:vendor:product:version` lists the CVEs whose CPE match
//! criteria take in that version. An API key, where one is saved, goes in
//! the `apiKey` header. NVD allows 5 requests in a rolling 30 seconds
//! without a key and 50 with one; NVD's own advice is six seconds between
//! requests, which is kept without a key, and one second with one.

use std::time::Duration;

use serde_json::Value;

use crate::http::{encode, Endpoint};
use crate::version::compare;
use crate::{
    normalise_severity, severity_of, status_error, Advisory, Identified, Request, SourceId,
};

pub const HOST: &str = "services.nvd.nist.gov";
const PATH: &str = "/rest/json/cves/2.0";
/// The most pages one request follows (2,000 CVEs each).
const PAGES: usize = 3;
const PAGE: usize = 2_000;

const API: Endpoint = Endpoint {
    hosts: &[HOST],
    timeout: Duration::from_secs(60),
    max_bytes: 64 * 1024 * 1024,
};

/// A version as a CPE writes it. Parentheses are escaped (`15.2\(4\)m7`);
/// Junos's release letter and what follows go to the CPE's update field
/// (`21.4R3-S5` → `21.4:r3-s5`).
pub fn cpe_version(platform: &str, version: &str) -> String {
    let v = version.to_ascii_lowercase();
    if platform == "junos" {
        if let Some(at) = v.find(|c: char| c.is_ascii_alphabetic()) {
            let (base, update) = v.split_at(at);
            return format!("{}:{update}", base.trim_end_matches('.'));
        }
        return v;
    }
    v.replace('(', "\\(").replace(')', "\\)")
}

pub fn request(id: &Identified) -> Option<Request> {
    let prefix = id.platform.nvd?;
    let criteria = format!("{prefix}:{}", cpe_version(id.platform.id, &id.version));
    Some(Request {
        source: SourceId::Nvd,
        host: HOST.into(),
        platform: prefix.into(),
        model: None,
        version: id.version.clone(),
        sent: format!("{PATH}?virtualMatchString={}", encode(&criteria)),
    })
}

pub struct Client {
    key: Option<String>,
}

impl Client {
    pub fn new(key: Option<String>) -> Client {
        Client {
            key: key.filter(|k| !k.trim().is_empty()),
        }
    }

    pub fn pause(&self) -> Duration {
        if self.key.is_some() {
            Duration::from_secs(1)
        } else {
            Duration::from_secs(6)
        }
    }

    pub async fn advisories(&self, r: &Request) -> Result<Vec<Advisory>, String> {
        let mut out = Vec::new();
        let mut start = 0usize;
        for page in 0..PAGES {
            if page > 0 {
                tokio::time::sleep(self.pause()).await;
            }
            let url = format!(
                "https://{HOST}{}&resultsPerPage={PAGE}&startIndex={start}",
                r.sent
            );
            let headers: Vec<(&str, &str)> = self
                .key
                .as_deref()
                .map(|k| ("apiKey", k))
                .into_iter()
                .collect();
            let res = API
                .get(&url, &headers)
                .await
                .map_err(|e| format!("NIST NVD could not be reached: {e}"))?;
            if res.status != 200 {
                return Err(status_error(SourceId::Nvd, res.status));
            }
            let v: Value = serde_json::from_slice(&res.body)
                .map_err(|_| "NIST NVD answered something that is not JSON.")?;
            out.extend(parse(&v, &r.platform, &r.version));
            let total = v.get("totalResults").and_then(Value::as_u64).unwrap_or(0) as usize;
            start += PAGE;
            if start >= total {
                break;
            }
        }
        Ok(out)
    }
}

/// The CVEs of one page, each with the releases that end its ranges for
/// this product where NVD's configurations say.
pub fn parse(v: &Value, cpe_prefix: &str, version: &str) -> Vec<Advisory> {
    let Some(list) = v.get("vulnerabilities").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|item| {
            let c = item.get("cve")?;
            let id = c.get("id").and_then(Value::as_str)?.to_string();
            let title = c
                .get("descriptions")
                .and_then(Value::as_array)
                .and_then(|d| {
                    d.iter()
                        .find(|x| x.get("lang").and_then(Value::as_str) == Some("en"))
                })
                .and_then(|x| x.get("value").and_then(Value::as_str))
                .map(short)
                .unwrap_or_else(|| id.clone());
            let (cvss, sev) = metric(c.get("metrics"));
            let severity = sev
                .map(|s| normalise_severity(&s))
                .filter(|s| s != "Unknown")
                .unwrap_or_else(|| severity_of(cvss).to_string());
            let url = c
                .get("references")
                .and_then(Value::as_array)
                .and_then(|refs| {
                    refs.iter().find(|r| {
                        r.get("tags").and_then(Value::as_array).is_some_and(|t| {
                            t.iter().any(|x| x.as_str() == Some("Vendor Advisory"))
                        })
                    })
                })
                .and_then(|r| r.get("url").and_then(Value::as_str))
                .filter(|u| u.starts_with("https://"))
                .map(str::to_string)
                .unwrap_or_else(|| format!("https://nvd.nist.gov/vuln/detail/{id}"));
            Some(Advisory {
                cves: vec![id.clone()],
                title,
                severity,
                cvss,
                affected: None,
                fixed: fixes(c.get("configurations"), cpe_prefix, version),
                exploited: c.get("cisaExploitAdd").is_some(),
                source: SourceId::Nvd,
                url,
                condition: None,
                id,
            })
        })
        .collect()
}

fn short(s: &str) -> String {
    let s = s.trim();
    if s.chars().count() <= 200 {
        return s.to_string();
    }
    let cut: String = s.chars().take(197).collect();
    format!("{cut}...")
}

/// The base score and severity, CVSS v4 then v3.1, v3.0 and v2: the
/// primary source's where there is one.
fn metric(m: Option<&Value>) -> (Option<f64>, Option<String>) {
    let Some(m) = m else { return (None, None) };
    for k in [
        "cvssMetricV40",
        "cvssMetricV31",
        "cvssMetricV30",
        "cvssMetricV2",
    ] {
        let Some(list) = m.get(k).and_then(Value::as_array) else {
            continue;
        };
        let pick = list
            .iter()
            .find(|x| x.get("type").and_then(Value::as_str) == Some("Primary"))
            .or_else(|| list.first());
        if let Some(x) = pick {
            let data = x.get("cvssData");
            let score = data
                .and_then(|d| d.get("baseScore"))
                .and_then(Value::as_f64);
            let sev = data
                .and_then(|d| d.get("baseSeverity"))
                .or_else(|| x.get("baseSeverity"))
                .and_then(Value::as_str)
                .map(str::to_string);
            return (score, sev);
        }
    }
    (None, None)
}

/// The `versionEndExcluding` of each vulnerable range of this product that
/// takes in the version: the release that ends it.
fn fixes(configs: Option<&Value>, cpe_prefix: &str, version: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let want = format!("{cpe_prefix}:");
    let mut walk = |m: &Value| {
        if m.get("vulnerable").and_then(Value::as_bool) != Some(true) {
            return;
        }
        if !m
            .get("criteria")
            .and_then(Value::as_str)
            .is_some_and(|c| c.starts_with(&want))
        {
            return;
        }
        let Some(end) = m.get("versionEndExcluding").and_then(Value::as_str) else {
            return;
        };
        let from_ok = m
            .get("versionStartIncluding")
            .and_then(Value::as_str)
            .is_none_or(|s| compare(version, s) != std::cmp::Ordering::Less);
        if from_ok
            && compare(version, end) == std::cmp::Ordering::Less
            && !out.iter().any(|x| x == end)
        {
            out.push(end.to_string());
        }
    };
    for cfg in configs.and_then(Value::as_array).into_iter().flatten() {
        for node in cfg
            .get("nodes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            for m in node
                .get("cpeMatch")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                walk(m);
            }
        }
    }
    out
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
