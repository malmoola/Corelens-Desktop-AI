//! Known-advisory checks for network devices.
//!
//! A device is known here by three things only: its platform, its model
//! and its software version. They are read from what the project already
//! holds (the vendor, model and software a crawl wrote on the device), and
//! they are the only things about a device that ever leave the computer:
//! never a name, an address, a serial or a customer's name.
//!
//! The sources:
//! - **built-in**: the dataset Diagnose carries (`resources/diagnose/
//!   advisories.yaml`), matched offline;
//! - **Cisco PSIRT openVuln**: advisories by OS type and version;
//! - **NIST NVD**: CVEs whose CPE match criteria take in the version;
//! - **CISA KEV**: the list of exploited CVEs, downloaded whole, which marks
//!   the others' results;
//! - **Palo Alto Networks**: the vendor's own advisories by PAN-OS version.
//!
//! [`plan`] says, before anything is sent, which request each source would
//! make and the exact strings in it; [`check`] makes only the requests the
//! person approved. Each source is an [`http::Endpoint`] limited to its own
//! hosts.

pub mod builtin;
pub mod cisco;
pub mod http;
pub mod kev;
pub mod nvd;
pub mod paloalto;
pub mod platforms;
pub mod version;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

pub use platforms::Platform;

/// Where an advisory came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceId {
    Builtin,
    CiscoPsirt,
    Nvd,
    CisaKev,
    PaloAlto,
}

impl SourceId {
    pub const ONLINE: [SourceId; 4] = [
        SourceId::CiscoPsirt,
        SourceId::Nvd,
        SourceId::CisaKev,
        SourceId::PaloAlto,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SourceId::Builtin => "Built-in list",
            SourceId::CiscoPsirt => "Cisco PSIRT openVuln",
            SourceId::Nvd => "NIST NVD",
            SourceId::CisaKev => "CISA Known Exploited Vulnerabilities",
            SourceId::PaloAlto => "Palo Alto Networks security advisories",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            SourceId::Builtin => "builtin",
            SourceId::CiscoPsirt => "ciscoPsirt",
            SourceId::Nvd => "nvd",
            SourceId::CisaKev => "cisaKev",
            SourceId::PaloAlto => "paloAlto",
        }
    }
}

/// One advisory that affects a device's version, whatever its source said
/// it in.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Advisory {
    /// The source's own id: a Cisco advisory id, a CVE, a vendor's id.
    pub id: String,
    pub cves: Vec<String>,
    pub title: String,
    /// `Critical`, `High`, `Medium`, `Low`, or `Unknown`.
    pub severity: String,
    pub cvss: Option<f64>,
    /// The affected range, as the source gives it, where it does.
    pub affected: Option<String>,
    /// The releases that fix it, as the source names them.
    pub fixed: Vec<String>,
    /// Listed by CISA as exploited in the wild.
    pub exploited: bool,
    pub source: SourceId,
    /// The vendor's advisory, or the source's own page for it.
    pub url: String,
    /// What the flaw needs switched on, where the source says.
    pub condition: Option<String>,
}

/// The severity word a score gives, by CVSS v3's bands.
pub fn severity_of(score: Option<f64>) -> &'static str {
    match score {
        Some(s) if s >= 9.0 => "Critical",
        Some(s) if s >= 7.0 => "High",
        Some(s) if s >= 4.0 => "Medium",
        Some(s) if s > 0.0 => "Low",
        _ => "Unknown",
    }
}

/// A severity word as one of the five, whatever case or synonym a source
/// used.
pub fn normalise_severity(s: &str) -> String {
    match s.trim().to_ascii_lowercase().as_str() {
        "critical" => "Critical",
        "high" => "High",
        "medium" | "moderate" => "Medium",
        "low" | "informational" | "info" | "none" => "Low",
        _ => "Unknown",
    }
    .to_string()
}

fn severity_rank(s: &str) -> u8 {
    match s {
        "Critical" => 0,
        "High" => 1,
        "Medium" => 2,
        "Low" => 3,
        _ => 4,
    }
}

/// A device as the page gives it. `key` and `label` stay on this computer;
/// only the platform, model and version read from the rest may be sent.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceIn {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub vendor: String,
    #[serde(default)]
    pub model: String,
    /// What the device reported about its software, whole.
    #[serde(default)]
    pub software: String,
    /// The platform where it is known (a catalog or a Diagnose name).
    #[serde(default)]
    pub platform: Option<String>,
    /// The version where it is already known.
    #[serde(default)]
    pub version: Option<String>,
}

/// A device's platform, version and model, as they would be sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identified {
    pub platform: &'static Platform,
    pub version: String,
    pub model: String,
}

/// Why one device, or one source for it, was not checked.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Unchecked {
    /// The source, or none for the device as a whole.
    pub source: Option<SourceId>,
    /// `noVersion`, `unknownPlatform`, `notCovered`, `notApproved`,
    /// `off`, `noCredentials`, `failed`.
    pub reason: String,
    pub detail: String,
}

/// Reads a device's platform and version. An error says why it cannot be
/// checked at all.
pub fn identify(d: &DeviceIn) -> Result<Identified, Unchecked> {
    let version = d
        .version
        .as_deref()
        .and_then(version::clean)
        .or_else(|| version::from_text(&d.software));
    let platform = platforms::identify(
        d.platform.as_deref(),
        &d.vendor,
        &d.model,
        &d.software,
        version.as_deref(),
    );
    let Some(platform) = platform else {
        return Err(Unchecked {
            source: None,
            reason: "unknownPlatform".into(),
            detail: "Its platform could not be told from its vendor, model and software.".into(),
        });
    };
    let Some(version) = version else {
        return Err(Unchecked {
            source: None,
            reason: "noVersion".into(),
            detail: "Its software version is not known: crawl or collect it first.".into(),
        });
    };
    Ok(Identified {
        platform,
        version,
        model: d.model.trim().to_string(),
    })
}

/// One request an online source would make, with everything it carries
/// about devices: the platform, version and, where one is sent, model.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub source: SourceId,
    pub host: String,
    pub platform: String,
    /// The model string sent, where the source takes one.
    pub model: Option<String>,
    pub version: String,
    /// The request's path and query, as sent (no key, no token).
    pub sent: String,
}

impl Request {
    pub fn cache_key(&self) -> String {
        format!("{}|{}", self.source.key(), self.sent)
    }
}

/// What the sources may do on this check: which are on, and whether
/// Cisco's credentials are there.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Enabled {
    pub cisco: bool,
    pub cisco_credentials: bool,
    pub nvd: bool,
    pub kev: bool,
    pub paloalto: bool,
}

/// One device in a plan.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevicePlan {
    pub key: String,
    pub label: String,
    pub platform: Option<String>,
    pub platform_label: Option<String>,
    pub version: Option<String>,
    pub model: String,
    /// The requests this device needs (shared with other devices of the
    /// same platform and version).
    pub requests: Vec<Request>,
    pub unchecked: Vec<Unchecked>,
}

/// A whole download, which carries nothing about any device.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    pub source: SourceId,
    pub host: String,
    pub sent: String,
}

/// What a check would send, before anything is.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub devices: Vec<DevicePlan>,
    /// Each distinct request once.
    pub requests: Vec<Request>,
    pub downloads: Vec<Download>,
}

impl Plan {
    pub fn is_online(&self) -> bool {
        !self.requests.is_empty() || !self.downloads.is_empty()
    }
}

/// The requests the devices need, each once, and why any source cannot
/// check any device.
pub fn plan(devices: &[DeviceIn], on: Enabled) -> Plan {
    let mut out = Vec::new();
    let mut all: BTreeSet<Request> = BTreeSet::new();
    for d in devices {
        let mut dp = DevicePlan {
            key: d.key.clone(),
            label: d.label.clone(),
            platform: None,
            platform_label: None,
            version: None,
            model: d.model.trim().to_string(),
            requests: Vec::new(),
            unchecked: Vec::new(),
        };
        match identify(d) {
            Err(u) => dp.unchecked.push(u),
            Ok(id) => {
                dp.platform = Some(id.platform.id.to_string());
                dp.platform_label = Some(id.platform.label.to_string());
                dp.version = Some(id.version.clone());
                if id.platform.builtin.is_none() {
                    dp.unchecked.push(not_covered(SourceId::Builtin));
                }
                let mut wanted: Vec<(SourceId, Option<Request>)> = Vec::new();
                if id.platform.cisco.is_some() && on.cisco {
                    if on.cisco_credentials {
                        wanted.push((SourceId::CiscoPsirt, cisco::request(&id)));
                    } else {
                        dp.unchecked.push(Unchecked {
                            source: Some(SourceId::CiscoPsirt),
                            reason: "noCredentials".into(),
                            detail: "No Cisco API client is saved in Settings.".into(),
                        });
                    }
                }
                if on.nvd {
                    wanted.push((SourceId::Nvd, nvd::request(&id)));
                }
                if id.platform.paloalto && on.paloalto {
                    wanted.push((SourceId::PaloAlto, paloalto::request(&id)));
                }
                for (source, made) in wanted {
                    match made {
                        Some(r) => {
                            all.insert(r.clone());
                            dp.requests.push(r);
                        }
                        None => dp.unchecked.push(not_covered(source)),
                    }
                }
            }
        }
        out.push(dp);
    }
    let requests: Vec<Request> = all.into_iter().collect();
    // CISA's list carries nothing about any device; it is fetched only
    // where there is a device whose advisories it could mark.
    let downloads = if on.kev && out.iter().any(|d| d.version.is_some()) {
        vec![kev::download()]
    } else {
        Vec::new()
    };
    Plan {
        devices: out,
        requests,
        downloads,
    }
}

fn not_covered(source: SourceId) -> Unchecked {
    Unchecked {
        source: Some(source),
        reason: "notCovered".into(),
        detail: format!("{} has nothing for this platform.", source.label()),
    }
}

/// What each online request answered this session, so a platform and
/// version asked once is not asked again.
#[derive(Default)]
pub struct Cache {
    answers: Mutex<HashMap<String, Vec<Advisory>>>,
    exploited: Mutex<Option<BTreeSet<String>>>,
}

impl Cache {
    fn get(&self, r: &Request) -> Option<Vec<Advisory>> {
        self.answers.lock().ok()?.get(&r.cache_key()).cloned()
    }
    fn put(&self, r: &Request, v: &[Advisory]) {
        if let Ok(mut m) = self.answers.lock() {
            m.insert(r.cache_key(), v.to_vec());
        }
    }
}

/// The secrets a check may use. Never logged, never in a result.
#[derive(Clone, Default)]
pub struct Credentials {
    pub cisco: Option<(String, String)>,
    pub nvd_key: Option<String>,
}

/// One device's result.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceResult {
    pub key: String,
    pub label: String,
    pub platform: Option<String>,
    pub platform_label: Option<String>,
    pub version: Option<String>,
    pub advisories: Vec<Advisory>,
    /// The sources that answered for it.
    pub checked: Vec<SourceId>,
    pub unchecked: Vec<Unchecked>,
}

/// What one online check sent and got back, for the audit ledger: no
/// device name, no credential.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    pub requests: Vec<Request>,
    pub downloads: Vec<Download>,
    /// Advisories each request returned, by its cache key; `cached` where
    /// the session's cache answered and nothing was sent.
    pub counts: BTreeMap<String, usize>,
    pub cached: Vec<String>,
    pub failed: BTreeMap<String, String>,
}

/// Checks the devices: the built-in list always, and of the online
/// requests only those in `approved`. `progress` is told each request as
/// it is made.
pub async fn check(
    devices: &[DeviceIn],
    on: Enabled,
    approved: &[Request],
    approved_downloads: &[Download],
    creds: &Credentials,
    cache: &Cache,
    progress: &(dyn Fn(&Request) + Send + Sync),
) -> (Vec<DeviceResult>, Sent) {
    let planned = plan(devices, on);
    let approved: BTreeSet<&Request> = approved.iter().collect();
    let mut sent = Sent::default();
    let mut answers: HashMap<Request, Result<Vec<Advisory>, String>> = HashMap::new();
    let mut cisco = cisco::Client::new(creds.cisco.clone());
    let nvd = nvd::Client::new(creds.nvd_key.clone());
    let mut asked_nvd = false;
    let mut asked_cisco = false;
    for r in planned.requests.iter().filter(|r| approved.contains(r)) {
        if let Some(hit) = cache.get(r) {
            sent.cached.push(r.cache_key());
            answers.insert(r.clone(), Ok(hit));
            continue;
        }
        progress(r);
        let got = match r.source {
            SourceId::CiscoPsirt => {
                if asked_cisco {
                    tokio::time::sleep(cisco::PAUSE).await;
                }
                asked_cisco = true;
                cisco.advisories(r).await
            }
            SourceId::Nvd => {
                if asked_nvd {
                    tokio::time::sleep(nvd.pause()).await;
                }
                asked_nvd = true;
                nvd.advisories(r).await
            }
            SourceId::PaloAlto => paloalto::advisories(r).await,
            SourceId::Builtin | SourceId::CisaKev => Ok(Vec::new()),
        };
        sent.requests.push(r.clone());
        match &got {
            Ok(v) => {
                cache.put(r, v);
                sent.counts.insert(r.cache_key(), v.len());
            }
            Err(e) => {
                sent.failed.insert(r.cache_key(), e.clone());
            }
        }
        answers.insert(r.clone(), got);
    }
    // CISA's list, once per check, where it was approved.
    let mut exploited: Option<BTreeSet<String>> = None;
    for d in planned
        .downloads
        .iter()
        .filter(|d| approved_downloads.contains(d))
    {
        let kept = cache.exploited.lock().ok().and_then(|g| g.clone());
        let got = match kept {
            Some(k) => {
                sent.cached.push(d.sent.clone());
                Ok(k)
            }
            None => {
                sent.downloads.push(d.clone());
                kev::fetch().await
            }
        };
        match got {
            Ok(set) => {
                sent.counts.insert(d.sent.clone(), set.len());
                if let Ok(mut g) = cache.exploited.lock() {
                    *g = Some(set.clone());
                }
                exploited = Some(set);
            }
            Err(e) => {
                sent.failed.insert(d.sent.clone(), e);
            }
        }
    }

    let mut results = Vec::new();
    for (d, dp) in devices.iter().zip(planned.devices) {
        let mut res = DeviceResult {
            key: dp.key,
            label: dp.label,
            platform: dp.platform,
            platform_label: dp.platform_label,
            version: dp.version,
            advisories: Vec::new(),
            checked: Vec::new(),
            unchecked: dp.unchecked,
        };
        if let Ok(id) = identify(d) {
            if id.platform.builtin.is_some() {
                res.advisories.extend(builtin::affecting(&id));
                res.checked.push(SourceId::Builtin);
            }
        }
        for r in &dp.requests {
            if !approved.contains(r) {
                res.unchecked.push(Unchecked {
                    source: Some(r.source),
                    reason: "notApproved".into(),
                    detail: format!("{} was not approved for this check.", r.source.label()),
                });
                continue;
            }
            match answers.get(r) {
                Some(Ok(v)) => {
                    res.advisories.extend(v.iter().cloned());
                    if !res.checked.contains(&r.source) {
                        res.checked.push(r.source);
                    }
                }
                Some(Err(e)) => res.unchecked.push(Unchecked {
                    source: Some(r.source),
                    reason: "failed".into(),
                    detail: e.clone(),
                }),
                None => {}
            }
        }
        if let Some(set) = &exploited {
            for a in &mut res.advisories {
                if a.cves.iter().any(|c| set.contains(c)) {
                    a.exploited = true;
                }
            }
            if res.version.is_some() {
                res.checked.push(SourceId::CisaKev);
            }
        }
        res.advisories = merge(std::mem::take(&mut res.advisories));
        results.push(res);
    }
    (results, sent)
}

/// One entry per advisory: two sources naming the same CVEs are one, the
/// vendor's kept (built-in, then the vendor's own service, then NVD), with
/// the fix releases and the exploited mark of both. Sorted by severity,
/// exploited first within it.
pub fn merge(mut list: Vec<Advisory>) -> Vec<Advisory> {
    let rank = |s: SourceId| match s {
        SourceId::Builtin => 0,
        SourceId::CiscoPsirt | SourceId::PaloAlto => 1,
        SourceId::Nvd => 2,
        SourceId::CisaKev => 3,
    };
    list.sort_by_key(|a| rank(a.source));
    let mut out: Vec<Advisory> = Vec::new();
    for a in list {
        let same = out.iter_mut().find(|b| {
            b.id == a.id || (!a.cves.is_empty() && a.cves.iter().all(|c| b.cves.contains(c)))
        });
        match same {
            Some(b) => {
                b.exploited |= a.exploited;
                for f in a.fixed {
                    if !b.fixed.contains(&f) {
                        b.fixed.push(f);
                    }
                }
                if b.cvss.is_none() {
                    b.cvss = a.cvss;
                }
            }
            None => out.push(a),
        }
    }
    out.sort_by(|a, b| {
        severity_rank(&a.severity)
            .cmp(&severity_rank(&b.severity))
            .then(b.exploited.cmp(&a.exploited))
            .then(
                b.cvss
                    .unwrap_or(0.0)
                    .partial_cmp(&a.cvss.unwrap_or(0.0))
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
            .then(a.id.cmp(&b.id))
    });
    out
}

/// A JSON value as text, whether the source sent a string or a number.
pub(crate) fn text_of(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::String(s) => {
            Some(s.trim().to_string()).filter(|s| !s.is_empty() && s != "NA")
        }
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// A JSON value as a list of texts: an array, or one string (split on
/// commas where a source joins several).
pub(crate) fn list_of(v: &serde_json::Value) -> Vec<String> {
    match v {
        serde_json::Value::Array(a) => a.iter().filter_map(text_of).collect(),
        serde_json::Value::String(s) => s
            .split(',')
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty() && x != "NA")
            .collect(),
        _ => Vec::new(),
    }
}

/// A JSON value as a number, whether sent as one or as text.
pub(crate) fn number_of(v: &serde_json::Value) -> Option<f64> {
    match v {
        serde_json::Value::Number(n) => n.as_f64(),
        serde_json::Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// A short message for a failed request: the status and nothing of the
/// answer's body, which is the source's and may be long.
pub(crate) fn status_error(source: SourceId, status: u16) -> String {
    match status {
        401 | 403 => format!(
            "{} refused the request ({status}): check the credentials in Settings.",
            source.label()
        ),
        429 => format!(
            "{} asked for fewer requests ({status}); try again in a minute.",
            source.label()
        ),
        _ => format!("{} answered {status}.", source.label()),
    }
}
