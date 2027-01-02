//! The API collectors, in Rust from day one: FortiOS REST, PAN-OS
//! XML API (op show commands), AOS-CX REST. GET only — or the vendor's read-only equivalent —
//! to the host the operator named, over TLS. A device's certificate is
//! shown on first contact and nothing is sent until the person approves
//! it; every later one must match, and a change is refused before a token
//! is sent again. Cisco's cloud hosts are checked as public sites are.
//! Meraki stays in `corelens-meraki`. The one exception to reading is
//! [`fmc_write`]: an FMC change the engineer approved, sent only with the
//! approval the change pipeline makes for it.

pub mod aoscx;
pub mod conntest;
pub mod fmc;
pub mod fmc_troubleshoot;
pub mod fmc_write;
pub mod fortios;
pub mod panos;
pub mod panos_cert;
mod pin;

pub use fmc_troubleshoot::cdfmc_host;
pub use pin::{CertPin, PinPolicy};

use serde_json::Value;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ApiError {
    #[error("{0}")]
    Tls(String),
    #[error("the certificate changed: it was {was}, it is now {now}; refusing to send the token")]
    PinMismatch { was: String, now: String },
    #[error("this certificate has not been approved yet (SHA-256 {now}), so nothing was sent")]
    NotApproved { now: String },
    #[error("HTTP {0}: {1}")]
    Status(u16, String),
    #[error("{0}")]
    Transport(String),
    #[error("{0}")]
    Body(String),
    #[error("not signed in: {0}")]
    Auth(String),
}

/// One API answer: the rows, the raw body kept for the diagnostic folder.
#[derive(Debug, Clone, Default)]
pub struct ApiOutcome {
    pub status: String,
    pub rows: Vec<Value>,
    pub raw: String,
    pub duration_ms: u64,
    pub error: Option<String>,
}

/// The shared client: a reqwest client over rustls with the pin verifier.
pub struct ApiClient {
    pub host: String,
    /// What comes before every path on this host; empty for most.
    base: &'static str,
    pub client: reqwest::Client,
    pub pin: std::sync::Arc<CertPin>,
}

impl ApiClient {
    /// A client for `host`, its certificate judged by `policy`. A Cisco
    /// cloud host is a public site whatever the caller asked for: no kept
    /// fingerprint stands in for the check of its name and its authority.
    pub fn new(host: &str, policy: PinPolicy, timeout_s: u64) -> Result<ApiClient, ApiError> {
        if !authority_ok(host) {
            return Err(ApiError::Transport(
                "that is not an address or a host name (with an optional :port)".into(),
            ));
        }
        let policy = if is_cisco_cloud(host) {
            PinPolicy::PublicCa
        } else {
            policy
        };
        let pin = std::sync::Arc::new(CertPin::new(policy));
        let config = pin::client_config(pin.clone());
        let client = reqwest::Client::builder()
            .use_preconfigured_tls(config)
            .timeout(std::time::Duration::from_secs(timeout_s))
            .redirect(reqwest::redirect::Policy::none())
            .cookie_store(true)
            .user_agent("Corelens")
            .build()
            .map_err(|e| ApiError::Transport(e.to_string()))?;
        Ok(ApiClient {
            host: host.to_string(),
            base: "",
            client,
            pin,
        })
    }

    /// The same client for an API served under `base` on its host, as the
    /// cloud-delivered FMC's is.
    pub fn under(mut self, base: &'static str) -> ApiClient {
        self.base = base;
        self
    }

    pub fn url(&self, path: &str) -> String {
        format!("https://{}{}{}", self.host, self.base, path)
    }

    /// The certificate fingerprint seen on this connection, once anything was sent.
    pub fn seen(&self) -> Option<String> {
        self.pin.seen()
    }
}

/// Whether `authority` is a host and perhaps a port and nothing else, so
/// that the host a certificate is checked for is the one connected to: a
/// name or an IPv4 address, or an IPv6 address, in brackets or bare.
pub fn authority_ok(authority: &str) -> bool {
    let port_ok = |p: &str| p.parse::<u16>().is_ok_and(|p| p > 0);
    if let Some(rest) = authority.strip_prefix('[') {
        return rest.split_once(']').is_some_and(|(h, tail)| {
            h.parse::<std::net::Ipv6Addr>().is_ok()
                && (tail.is_empty() || tail.strip_prefix(':').is_some_and(port_ok))
        });
    }
    if authority.parse::<std::net::Ipv6Addr>().is_ok() {
        return true;
    }
    let (host, port) = match authority.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    !host.is_empty()
        && host.len() <= 255
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        && port.is_none_or(port_ok)
}

/// The domains Cisco serves its cloud security managers from.
const CISCO_CLOUD: [&str; 4] = [
    "security.cisco.com",
    "cdo.cisco.com",
    "defenseorchestrator.com",
    "defenseorchestrator.eu",
];

/// Whether `authority` (a host, with or without a port) is one of Cisco's
/// cloud hosts.
pub fn is_cisco_cloud(authority: &str) -> bool {
    let (host, _) = conntest::split_authority(authority);
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    CISCO_CLOUD.iter().any(|d| {
        host.strip_suffix(d)
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    })
}

/// `rows` out of a JSON body: the `results` list when there is one (FortiOS),
/// or whatever `tables::rows_from_json` makes of it.
pub fn rows_from_api_json(body: &Value) -> Vec<Value> {
    if let Some(results) = body.get("results") {
        return crate::tables::rows_from_json(results);
    }
    crate::tables::rows_from_json(body)
}

// ------------------------------------------------------------ one device

/// The login an API collector uses: a username and password, or a token
/// alone (FortiOS) with the username blank.
#[derive(Clone)]
pub struct ApiLogin {
    pub username: String,
    pub secret: String,
    /// The HTTPS port, where it is not 443 — a FortiGate's
    /// `admin-sport` is often moved when SSL-VPN holds 443.
    pub port: Option<u16>,
    /// Whose API the login is for. A collection sends it to those devices
    /// only, so one vendor's token or password never reaches another's.
    pub kind: ApiKind,
}

/// Which API a saved login is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ApiKind {
    /// A FortiGate's or an AOS-CX switch's REST API, or an FMC.
    #[default]
    Rest,
    /// A Palo Alto firewall's XML API: the secret is its API key.
    PanosKey,
}

/// Where a device's own REST API is, as the client and the pin want it.
pub fn api_host_for(host: &str, port: Option<u16>) -> String {
    match port {
        Some(p) if p != 443 && !host.contains(':') => format!("{host}:{p}"),
        _ => host.to_string(),
    }
}

impl std::fmt::Debug for ApiLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApiLogin")
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

/// One catalog command answered over the API.
#[derive(Debug, Clone)]
pub struct ApiResult {
    pub id: String,
    pub cmd: String,
    pub feeds: Vec<String>,
    pub outcome: ApiOutcome,
}

/// What an API collection of one device came to.
#[derive(Debug, Default)]
pub struct ApiRun {
    pub host: String,
    /// The certificate's SHA-256, as presented.
    pub fingerprint: Option<String>,
    pub results: Vec<ApiResult>,
    /// The certificate the person has not approved yet, where that stopped it.
    pub unapproved: Option<conntest::CertInfo>,
    /// Why it stopped: `tls_pin` (the certificate changed), `tls_unapproved`, `auth`, `transport`, `not_found`, `unsupported`.
    pub failure: Option<String>,
    pub log: Vec<String>,
}

/// An error with everything it wraps, so a certificate refusal deep inside
/// the TLS stack is visible in the sentence.
fn chain(e: &(dyn std::error::Error + 'static)) -> String {
    let mut out = e.to_string();
    let mut cur = e.source();
    while let Some(s) = cur {
        let t = s.to_string();
        if !out.contains(&t) {
            out.push_str(": ");
            out.push_str(&t);
        }
        cur = s.source();
    }
    out
}

impl ApiRun {
    /// Takes the certificate off the connection: its fingerprint, and the
    /// whole of it where it waits for the person's approval.
    fn saw(&mut self, client: &ApiClient) {
        self.fingerprint = client.seen();
        if self.failure.as_deref() == Some("tls_unapproved") {
            self.unapproved = client.pin.seen_der().map(|der| conntest::cert_info(&der));
        }
    }

    fn fail(&mut self, e: ApiError) {
        let text = e.to_string();
        self.failure = Some(
            match e {
                ApiError::Auth(_) => "auth",
                ApiError::PinMismatch { .. } => "tls_pin",
                ApiError::NotApproved { .. } => "tls_unapproved",
                _ if text.contains("certificate changed") => "tls_pin",
                _ => "transport",
            }
            .to_string(),
        );
        self.log.push(text);
    }
}

/// Send a request, turning a refused certificate into the error that says so.
///
/// The request's address is taken off the error first. An error's text
/// otherwise ends "for url (…)", and the AOS-CX login carries its password
/// in its query, so a timeout would have written that secret into the
/// device's log, the database and the screen.
pub(crate) fn transport(e: reqwest::Error, pin: &CertPin) -> ApiError {
    let e = e.without_url();
    let text = chain(&e);
    let presented = |after: &str| {
        text.find(after).map(|pos| {
            text[pos + after.len()..]
                .split([' ', ':', ')'])
                .next()
                .unwrap_or("")
                .to_string()
        })
    };
    match pin.policy_ref() {
        PinPolicy::Unapproved => {
            if let Some(now) = presented(pin::NOT_APPROVED) {
                return ApiError::NotApproved { now };
            }
        }
        PinPolicy::PublicCa if text.contains("invalid peer certificate") => {
            return ApiError::Tls(format!(
                "the certificate presented is not one a public authority signed for this host, so nothing was sent ({text})"
            ));
        }
        _ => {}
    }
    if let (Some(now), PinPolicy::Pinned(was)) = (presented("presented "), pin.policy_ref()) {
        return ApiError::PinMismatch {
            was: was.clone(),
            now,
        };
    }
    ApiError::Transport(text)
}

/// The catalog's `parser: api` commands whose path needs nothing the
/// collection does not know.
fn api_commands(catalog: &corelens_catalog::Catalog) -> Vec<&corelens_catalog::Command> {
    // One request per endpoint — a `show` command's REST alternate
    // and the API-only entry for the same path are the same request.
    let mut seen = std::collections::BTreeSet::new();
    catalog
        .commands
        .iter()
        .filter(|c| {
            c.parser == "api" && c.api.as_deref().map(|p| !p.contains('{')).unwrap_or(false)
        })
        .filter(|c| seen.insert(c.api.clone().unwrap_or_default()))
        .collect()
}

/// FortiOS REST, the PAN-OS XML API or AOS-CX REST on the device itself.
/// The certificate is checked before the token or password is sent: a
/// pinned fingerprint that does not match stops here.
pub async fn run_device(
    catalog: &corelens_catalog::Catalog,
    host: &str,
    login: &ApiLogin,
    pin: PinPolicy,
) -> ApiRun {
    run_device_for(catalog, host, login, pin, None).await
}

/// As [`run_device`], asking a PAN-OS firewall only the commands in
/// `wanted` when it is given.
pub async fn run_device_for(
    catalog: &corelens_catalog::Catalog,
    host: &str,
    login: &ApiLogin,
    pin: PinPolicy,
    wanted: Option<&std::collections::BTreeSet<String>>,
) -> ApiRun {
    let mut run = ApiRun {
        host: host.to_string(),
        ..Default::default()
    };
    let client = match ApiClient::new(host, pin, 30) {
        Ok(c) => c,
        Err(e) => {
            run.fail(e);
            return run;
        }
    };
    if catalog.os == "panos" {
        run_panos(&client, catalog, login, wanted, &mut run).await;
        run.saw(&client);
        return run;
    }
    let commands = api_commands(catalog);
    if commands.is_empty() {
        run.failure = Some("unsupported".into());
        run.log
            .push(format!("the {} catalog names no API command", catalog.os));
        return run;
    }
    match catalog.os.as_str() {
        "fortios" => {
            for c in commands {
                let path = c.api.clone().unwrap_or_default();
                // The FQDN list names the objects; each is asked by name for its addresses.
                let got = if path.ends_with("/monitor/firewall/address-fqdns") {
                    fqdn_addresses(&client, &login.secret, &path).await
                } else {
                    fortios::get(&client, &login.secret, &path, None).await
                };
                match got {
                    Ok(o) => run.results.push(ApiResult {
                        id: c.id.clone(),
                        cmd: path,
                        feeds: c.feeds.clone(),
                        outcome: o,
                    }),
                    // A refused token or a changed certificate stops the phase;
                    // Anything else is that endpoint's own error, and
                    // the endpoints after it are still asked.
                    Err(
                        e @ (ApiError::Auth(_)
                        | ApiError::PinMismatch { .. }
                        | ApiError::NotApproved { .. }
                        | ApiError::Tls(_)),
                    ) => {
                        run.fail(e);
                        break;
                    }
                    Err(e) => {
                        run.log.push(format!("{path}: {e}"));
                        run.results.push(ApiResult {
                            id: c.id.clone(),
                            cmd: path,
                            feeds: c.feeds.clone(),
                            outcome: ApiOutcome {
                                status: "error".into(),
                                error: Some(e.to_string()),
                                ..Default::default()
                            },
                        });
                    }
                }
            }
        }
        "aoscx" => match aoscx::login(&client, &login.username, &login.secret).await {
            Ok(version) => {
                for c in commands {
                    let path = c.api.clone().unwrap_or_default();
                    match aoscx::get(&client, &version, &path).await {
                        Ok(o) => run.results.push(ApiResult {
                            id: c.id.clone(),
                            cmd: path.replace("v10.xx", &version),
                            feeds: c.feeds.clone(),
                            outcome: o,
                        }),
                        // As for FortiOS: a refused session or a changed
                        // certificate stops the phase; another error is
                        // that resource's own, and the ones after it are
                        // still asked.
                        Err(
                            e @ (ApiError::Auth(_)
                            | ApiError::PinMismatch { .. }
                            | ApiError::NotApproved { .. }
                            | ApiError::Tls(_)),
                        ) => {
                            run.fail(e);
                            break;
                        }
                        Err(e) => {
                            let cmd = path.replace("v10.xx", &version);
                            run.log.push(format!("{cmd}: {e}"));
                            run.results.push(ApiResult {
                                id: c.id.clone(),
                                cmd,
                                feeds: c.feeds.clone(),
                                outcome: ApiOutcome {
                                    status: "error".into(),
                                    error: Some(e.to_string()),
                                    ..Default::default()
                                },
                            });
                        }
                    }
                }
                aoscx::logout(&client, &version).await;
            }
            Err(e) => run.fail(e),
        },
        other => {
            run.failure = Some("unsupported".into());
            run.log.push(format!("no API collector for {other} yet"));
        }
    }
    run.saw(&client);
    run
}

/// A PAN-OS firewall's op show commands over its XML API, each answer read
/// by the command's own reader so it fills the tables the CLI's text does.
/// A PAN-OS key login, or one with no username, is the key itself; a
/// username and password are made into a key for this run (`keygen`, a
/// POST). The key is never written down.
async fn run_panos(
    client: &ApiClient,
    catalog: &corelens_catalog::Catalog,
    login: &ApiLogin,
    wanted: Option<&std::collections::BTreeSet<String>>,
    run: &mut ApiRun,
) {
    let commands: Vec<&corelens_catalog::Command> = panos::api_commands(catalog)
        .into_iter()
        .filter(|c| wanted.is_none_or(|w| w.contains(&c.id)))
        .collect();
    if commands.is_empty() {
        run.log
            .push("nothing to ask over the XML API: what it answers was read over SSH".into());
        return;
    }
    let key = if login.kind == ApiKind::PanosKey || login.username.trim().is_empty() {
        login.secret.clone()
    } else {
        match panos::keygen(client, &login.username, &login.secret).await {
            Ok(k) => k,
            Err(e) => {
                run.fail(e);
                return;
            }
        }
    };
    for c in commands {
        let reader = c.parser.strip_prefix("reader:").unwrap_or_default();
        match panos::op_xml(client, &key, &panos::op_xml_of(c), None).await {
            Ok(mut o) => {
                if o.status == "ok" {
                    match crate::readers::read(reader, &o.raw) {
                        Ok(rows) => o.rows = rows,
                        Err(e) => {
                            o.rows.clear();
                            o.status = "parse_error".into();
                            o.error = Some(e);
                        }
                    }
                }
                run.results.push(ApiResult {
                    id: c.id.clone(),
                    cmd: c.cmd.clone(),
                    feeds: c.feeds.clone(),
                    outcome: o,
                });
            }
            // A refused key or a changed certificate stops the phase; any
            // other error is that command's, and the ones after it are asked.
            Err(
                e @ (ApiError::Auth(_)
                | ApiError::PinMismatch { .. }
                | ApiError::NotApproved { .. }
                | ApiError::Tls(_)),
            ) => {
                run.fail(e);
                break;
            }
            Err(e) => {
                run.log.push(format!("{}: {e}", c.cmd));
                run.results.push(ApiResult {
                    id: c.id.clone(),
                    cmd: c.cmd.clone(),
                    feeds: c.feeds.clone(),
                    outcome: ApiOutcome {
                        status: "error".into(),
                        error: Some(e.to_string()),
                        ..Default::default()
                    },
                });
            }
        }
    }
}

/// An FTD's access policy from the FMC that manages it, matched by
/// any of `names` (the address the collection reached it on, its hostname).
pub async fn run_fmc(fmc_host: &str, login: &ApiLogin, pin: PinPolicy, names: &[String]) -> ApiRun {
    let mut run = ApiRun {
        host: fmc_host.to_string(),
        ..Default::default()
    };
    let client = match ApiClient::new(fmc_host, pin, 60) {
        Ok(c) => c,
        Err(e) => {
            run.fail(e);
            return run;
        }
    };
    match fmc::login(&client, &login.username, &login.secret).await {
        Ok(session) => match fmc::device_policy(&client, &session, names).await {
            Ok(Some(p)) => {
                run.log.push(format!(
                    "FMC {fmc_host}: {} matched, access policy {}",
                    p.device,
                    p.policy.clone().unwrap_or_else(|| "none".into())
                ));
                run.results.push(ApiResult {
                    id: "fmc_access_rules".into(),
                    cmd: "FMC access policy rules".into(),
                    feeds: vec!["fw_policy".into()],
                    outcome: p.rules,
                });
                run.results.push(ApiResult {
                    id: "fmc_interfaces".into(),
                    cmd: "FMC device interfaces".into(),
                    feeds: vec!["fw_zone".into()],
                    outcome: p.zones,
                });
                run.results.push(ApiResult {
                    id: "fmc_objects".into(),
                    cmd: "FMC network and port objects".into(),
                    feeds: vec!["fw_object".into()],
                    outcome: p.objects,
                });
            }
            Ok(None) => {
                run.failure = Some("not_found".into());
                run.log.push(format!(
                    "FMC {fmc_host} manages no device named {}",
                    names.join(" or ")
                ));
            }
            Err(e) => run.fail(e),
        },
        Err(e) => run.fail(e),
    }
    run.saw(&client);
    run
}

// ---------------------------------------------------------- in a collection

/// A certificate met for the first time in the API phase of one device, for
/// the person to approve: the identity it would be kept under (`tls:<host>`,
/// port) and what it says of itself. Nothing was sent to it.
#[derive(Debug, Clone, PartialEq)]
pub struct AwaitsApproval {
    pub host: String,
    pub port: u16,
    pub certificate: conntest::CertInfo,
}

/// The identity a REST certificate is pinned against, kept apart from SSH
/// host keys by the prefix.
pub fn pin_id(host: &str) -> (String, u16) {
    match host
        .rsplit_once(':')
        .and_then(|(h, p)| p.parse::<u16>().ok().map(|p| (h.to_string(), p)))
    {
        Some((h, p)) if !h.contains(':') => (format!("tls:{h}"), p),
        _ => (format!("tls:{host}"), 443),
    }
}

/// Every FQDN address's addresses, one GET per object.
async fn fqdn_addresses(
    client: &ApiClient,
    token: &str,
    path: &str,
) -> Result<ApiOutcome, ApiError> {
    let list = fortios::get(client, token, path, None).await?;
    if list.status != "ok" {
        return Ok(list);
    }
    let body: serde_json::Value = serde_json::from_str(&list.raw).unwrap_or_default();
    let mut out = ApiOutcome {
        status: "ok".into(),
        raw: list.raw.clone(),
        duration_ms: list.duration_ms,
        ..Default::default()
    };
    for name in fortios::fqdn_names(&body) {
        // One object's error is noted; the others are still asked.
        let one = match fortios::get(
            client,
            token,
            &format!("{path}?mkey={}", fortios::query_value(&name)),
            None,
        )
        .await
        {
            Ok(one) => one,
            Err(
                e @ (ApiError::Auth(_)
                | ApiError::PinMismatch { .. }
                | ApiError::NotApproved { .. }
                | ApiError::Tls(_)),
            ) => return Err(e),
            Err(e) => {
                out.error = Some(format!(
                    "{}{name}: {e}",
                    out.error
                        .as_deref()
                        .map(|x| format!("{x}; "))
                        .unwrap_or_default()
                ));
                continue;
            }
        };
        out.duration_ms += one.duration_ms;
        out.rows.extend(one.rows);
        out.raw.push('\n');
        out.raw.push_str(&one.raw);
    }
    Ok(out)
}

/// Whether the API [`collect_for`] would call for this device is the
/// device's own (a FortiGate's, an AOS-CX's, a PAN-OS firewall's) rather
/// than the FMC that manages an FTD: a call to the device itself goes
/// straight from this machine, which a device reached only through a jump
/// server is not.
pub fn calls_the_device(
    run: &crate::run::DeviceRun,
    catalogs: &[corelens_catalog::Catalog],
) -> bool {
    let Some(os) = run.os.as_deref() else {
        return false;
    };
    let Some(catalog) = catalogs.iter().find(|c| c.os == os) else {
        return false;
    };
    catalog.session_for(&run.version_text).0 != "cisco_ftd"
        && matches!(os, "fortios" | "aoscx" | "panos")
}

/// After a device's SSH collection, its REST side — the
/// device's own API (FortiOS, AOS-CX, PAN-OS), or for an FTD the FMC that
/// manages it — appended to the run as steps, so its rows are stored like
/// any other. A PAN-OS firewall is asked over its XML API only what its
/// plan holds and SSH gave no rows for, so nothing is stored twice. `known` is what the caller's store remembers for the host's pin
/// identity (`pin_id`); a different certificate stops the call before the
/// login is sent, and so does one never approved, which is returned for the
/// caller to show the person.
pub async fn collect_for(
    run: &mut crate::run::DeviceRun,
    catalogs: &[corelens_catalog::Catalog],
    login: &ApiLogin,
    fmc_host: Option<&str>,
    known: impl Fn(&str, u16) -> Option<String>,
    sink: &dyn crate::run::RunSink,
) -> Option<AwaitsApproval> {
    let os = run.os.clone()?;
    let catalog = catalogs.iter().find(|c| c.os == os)?;
    // An FTD is the form of the ASA catalog the device's version text names,
    // as its SSH session was opened (`Cisco Firepower 1120 Threat Defense` on
    // hardware, `Cisco Firepower Threat Defense for VMware` virtual).
    let is_ftd = catalog.session_for(&run.version_text).0 == "cisco_ftd";
    // Whose API the device answers, and whether the login is for it.
    let wants: Option<ApiKind> = if is_ftd || matches!(os.as_str(), "fortios" | "aoscx") {
        Some(ApiKind::Rest)
    } else if os == "panos" {
        Some(ApiKind::PanosKey)
    } else {
        None
    };
    if wants.is_some_and(|k| k != login.kind) {
        run.log.push(match login.kind {
            ApiKind::Rest => "the API login is a REST login, not for this device's API, which takes a Palo Alto API key; nothing was sent".into(),
            ApiKind::PanosKey => "the API login is a Palo Alto API key, not for this device's API; nothing was sent".into(),
        });
        return None;
    }
    let target: Option<String> = if is_ftd {
        fmc_host.map(str::to_string)
    } else if wants.is_some() {
        Some(api_host_for(&run.host, login.port))
    } else {
        None
    };
    let Some(api_host) = target else {
        if is_ftd {
            run.log
                .push("an FTD: its policy is read from its FMC, and no FMC was named".into());
        }
        return None;
    };
    let (pin_host, pin_port) = pin_id(&api_host);
    let remembered = known(&pin_host, pin_port);
    let policy = remembered
        .clone()
        .map(PinPolicy::Pinned)
        .unwrap_or(PinPolicy::Unapproved);
    let api = if is_ftd {
        let name = run
            .prompt
            .trim()
            .trim_end_matches(['#', '>', ' '])
            .to_string();
        let names: Vec<String> = [run.host.clone(), name]
            .into_iter()
            .filter(|n| !n.is_empty())
            .collect();
        run_fmc(&api_host, login, policy, &names).await
    } else if os == "panos" {
        let answered: std::collections::BTreeSet<&str> = run
            .results
            .iter()
            .filter(|r| !r.outcome.rows.is_empty())
            .map(|r| r.step.id.as_str())
            .collect();
        let planned: Vec<String> = match &run.plan {
            Some(p) => p.steps.iter().map(|s| s.id.clone()).collect(),
            None => panos::api_commands(catalog)
                .iter()
                .map(|c| c.id.clone())
                .collect(),
        };
        let wanted: std::collections::BTreeSet<String> = planned
            .into_iter()
            .filter(|id| !answered.contains(id.as_str()))
            .collect();
        run_device_for(catalog, &api_host, login, policy, Some(&wanted)).await
    } else {
        run_device(catalog, &api_host, login, policy).await
    };
    run.log
        .extend(api.log.iter().map(|l| format!("API {api_host}: {l}")));
    let mut waiting = None;
    match (&api.failure, &api.fingerprint, &remembered) {
        (Some(f), _, _) if f == "tls_pin" => run.log.push(format!("API {api_host}: the certificate changed; nothing was sent. If the device was replaced, forget its key in Settings and collect again.")),
        (Some(f), _, _) if f == "tls_unapproved" => {
            run.log.push(format!("API {api_host}: first contact. The login was not sent: approve this certificate in the project's Settings, Host keys, then collect again."));
            waiting = api.unapproved.clone().map(|certificate| AwaitsApproval {
                host: pin_host,
                port: pin_port,
                certificate,
            });
        }
        (_, Some(fp), Some(_)) => run.log.push(format!("API {api_host}: certificate SHA-256 {fp}, as remembered")),
        _ => {}
    }
    for r in api.results {
        let step = corelens_catalog::Step {
            id: r.id,
            cmd: r.cmd,
            gate: "api".into(),
            because: vec![],
            parser: "api".into(),
            feeds: r.feeds,
            weight: corelens_catalog::Weight::Light,
            timeout: 60,
            verified: corelens_catalog::Verified::Docs,
            context: None,
            scope: None,
        };
        let outcome = crate::run::CommandOutcome {
            status: r.outcome.status,
            rows: r.outcome.rows,
            raw: r.outcome.raw,
            duration_ms: r.outcome.duration_ms,
            error: r.outcome.error,
            engine: Some("api".into()),
            finished_ms: crate::run::now_ms(),
            stall: None,
        };
        let sr = crate::run::StepResult { step, outcome };
        sink.event(crate::run::RunEvent::Step(&sr));
        run.results.push(sr);
    }
    waiting
}

#[cfg(test)]
mod no_secret_in_an_error {
    use super::*;

    /// A request that carries its secret in the query — as the AOS-CX
    /// login and every PAN-OS call do — and fails before an answer: the error
    /// that is logged, stored and shown names neither the secret nor the
    /// address it was in.
    #[tokio::test]
    async fn a_failed_request_does_not_quote_its_query() {
        let client = reqwest::Client::new();
        // A loopback port bound here and never listening: refused at once,
        // nothing leaves the machine, and no other program can be listening
        // there, as one could on a fixed port.
        let held = tokio::net::TcpSocket::new_v4().unwrap();
        held.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let port = held.local_addr().unwrap().port();
        let sent = client
            .get(format!("http://127.0.0.1:{port}/api/"))
            .query(&[
                ("type", "keygen"),
                ("user", "reader"),
                ("password", "not-a-real-secret-0001"),
                ("key", "not-a-real-key-0002"),
            ])
            .send()
            .await;
        let failed = sent.expect_err("nothing listens there");
        assert!(
            failed.to_string().contains("not-a-real-secret-0001"),
            "the error as the library words it does quote the query — which is what this guards"
        );
        let pin = CertPin::new(PinPolicy::Unapproved);
        let text = match transport(failed, &pin) {
            ApiError::Transport(t) => t,
            other => panic!("not a transport error: {other:?}"),
        };
        assert!(
            !text.contains("not-a-real-secret-0001")
                && !text.contains("not-a-real-key-0002")
                && !text.contains("password="),
            "{text}"
        );
    }
}
