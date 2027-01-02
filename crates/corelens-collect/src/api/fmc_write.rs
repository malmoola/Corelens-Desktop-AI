//! Changes through an FMC's REST API, on-premises or cloud-delivered: PUT,
//! POST and DELETE under the domain, then a deployment to the devices the
//! change reaches, followed to its end. **Built from Cisco's FMC REST API
//! documentation**; unverified until an FMC answers it.
//!
//! Reading stays in [`super::fmc`], GET after the token. Every call here
//! that changes something takes an [`Approved`], which the change pipeline
//! makes once the engineer approved that one change with its name typed.
//! The certificate is the one pinned for the host, as for a read.
//!
//! **Nothing is sent twice.** A request that may have reached the FMC is
//! never repeated: an error is reported as it is and the caller reads the
//! state back. A deployment is requested once and then only its task is
//! read, at intervals, up to a bounded wait.
//!
//! An on-premises FMC signs in with the token request [`super::fmc::login`]
//! makes; a cloud-delivered FMC takes an API token as a bearer, and names
//! its domain at `/api/fmc_platform/v1/info/domain`.

use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::fmc::Session;
use super::{ApiClient, ApiError};

/// A write's three verbs. There is no other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Put,
    Post,
    Delete,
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

/// How the FMC is signed in to.
#[derive(Debug, Clone)]
pub enum Auth {
    /// An on-premises FMC's token and domain.
    Token(Session),
    /// A cloud-delivered FMC's API token, and the domain it named.
    Bearer { token: String, domain: String },
}

impl Auth {
    pub fn domain(&self) -> &str {
        match self {
            Auth::Token(s) => &s.domain,
            Auth::Bearer { domain, .. } => domain,
        }
    }

    fn sign(&self, rb: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match self {
            Auth::Token(s) => rb.header("X-auth-access-token", &s.token),
            Auth::Bearer { token, .. } => rb.bearer_auth(token),
        }
    }
}

/// A client for the cloud-delivered FMC at `host`, one of
/// [`super::fmc_troubleshoot::CDFMC_HOSTS`]. Cisco's published definition of
/// its API (1.17.0) serves every path there, those that change something
/// among them, under [`super::fmc_troubleshoot::CDFMC_BASE`].
pub fn cloud_client(host: &str, timeout_s: u64) -> Result<ApiClient, ApiError> {
    let host = super::cdfmc_host(host).ok_or_else(|| {
        ApiError::Transport(format!(
            "{host} is not one of Cisco's hosts for the cloud-delivered FMC"
        ))
    })?;
    Ok(ApiClient::new(host, super::PinPolicy::PublicCa, timeout_s)?
        .under(super::fmc_troubleshoot::CDFMC_BASE))
}

/// A cloud-delivered FMC's sign-in: its API token, and its global domain,
/// or the first it names where none is called that, as for a read.
pub async fn cloud_auth(client: &ApiClient, token: &str) -> Result<Auth, ApiError> {
    let probe = Auth::Bearer {
        token: token.to_string(),
        domain: String::new(),
    };
    let body = fetch(
        client,
        &probe,
        &client.url("/api/fmc_platform/v1/info/domain"),
    )
    .await?;
    let items = body
        .get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let name = |d: &Value| d.get("name").and_then(Value::as_str).map(str::to_string);
    let domain = items
        .iter()
        .find(|d| name(d).is_some_and(|n| n.eq_ignore_ascii_case("Global")))
        .or_else(|| items.first())
        .and_then(|d| d.get("uuid"))
        .and_then(Value::as_str)
        .filter(|d| plain_id(d))
        .ok_or_else(|| ApiError::Auth("the cloud-delivered FMC named no domain".into()))?
        .to_string();
    Ok(Auth::Bearer {
        token: token.to_string(),
        domain,
    })
}

/// A path under the domain: relative (`/object/networks/{id}`), or the
/// whole `/api/fmc_config/v1/domain/{domainUUID}/...` with the placeholder.
/// Nothing that could name another host or climb out of the API, plainly
/// or percent-encoded.
pub fn url_for(client: &ApiClient, auth: &Auth, path: &str) -> Result<String, ApiError> {
    let ok = path.starts_with('/')
        && !path.contains("://")
        && !path.contains("..")
        && !path.contains('%')
        && !path.contains('\\')
        && !path.chars().any(|c| c.is_whitespace() || c.is_control());
    if !ok {
        return Err(ApiError::Transport(format!(
            "not an FMC API path this sends a change to: {path}"
        )));
    }
    let base = "/api/fmc_config/v1/domain/";
    let full = match path.strip_prefix(base) {
        Some(rest) => {
            let rest = rest
                .strip_prefix("{domainUUID}")
                .or_else(|| rest.strip_prefix("{domain}"))
                .or_else(|| rest.strip_prefix(auth.domain()))
                .ok_or_else(|| {
                    ApiError::Transport(format!("{path} names another domain than the FMC's"))
                })?;
            format!("{base}{}{rest}", auth.domain())
        }
        None => format!("{base}{}{path}", auth.domain()),
    };
    Ok(client.url(&full))
}

async fn fetch(client: &ApiClient, auth: &Auth, url: &str) -> Result<Value, ApiError> {
    let resp = auth
        .sign(client.client.get(url))
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| super::transport(e, &client.pin))?;
    answer(resp).await
}

async fn answer(resp: reqwest::Response) -> Result<Value, ApiError> {
    let status = resp.status().as_u16();
    let text = resp
        .text()
        .await
        .map_err(|e| ApiError::Body(e.without_url().to_string()))?;
    if status == 401 || status == 403 {
        return Err(ApiError::Auth(format!("HTTP {status}")));
    }
    if status >= 400 {
        return Err(ApiError::Status(status, said(&text)));
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).map_err(|e| ApiError::Body(e.to_string()))
}

/// What an FMC error says, rather than its whole body.
fn said(text: &str) -> String {
    serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|v| {
            v.pointer("/error/messages")
                .and_then(Value::as_array)
                .map(|m| {
                    m.iter()
                        .filter_map(|x| x.get("description").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join("; ")
                })
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| text.chars().take(300).collect())
}

/// One read under the domain: the state before or after a change.
pub async fn read(client: &ApiClient, auth: &Auth, path: &str) -> Result<Value, ApiError> {
    fetch(client, auth, &url_for(client, auth, path)?).await
}

/// Sends one change and returns what the FMC answered.
pub async fn send(
    client: &ApiClient,
    auth: &Auth,
    approved: &Approved,
    method: Method,
    path: &str,
    body: Option<&Value>,
) -> Result<Value, ApiError> {
    let _ = approved.change();
    let url = url_for(client, auth, path)?;
    let rb = match method {
        Method::Put => client.client.put(&url),
        Method::Post => client.client.post(&url),
        Method::Delete => client.client.delete(&url),
    };
    let mut rb = auth.sign(rb).header("Accept", "application/json");
    if let (Some(b), false) = (body, method == Method::Delete) {
        rb = rb.json(b);
    }
    let resp = rb.send().await.map_err(|e| {
        let e = super::transport(e, &client.pin);
        ApiError::Transport(format!(
            "{e}; the change may or may not have reached the FMC, and was not sent again"
        ))
    })?;
    answer(resp).await
}

/// How a deployment ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deployed {
    /// The FMC's task, where one was started.
    pub task: Option<String>,
    /// The task's last status, as the FMC wrote it.
    pub status: String,
    pub ok: bool,
    /// In words, for the record.
    pub said: String,
    /// The FMC listed nothing waiting on the devices named, so nothing was
    /// requested and nothing reached a device.
    pub nothing_pending: bool,
}

/// A device a change is to be deployed to, as the FMC knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCheck {
    pub id: String,
    /// The FMC's name for the device; none where it has no such device.
    pub named: Option<String>,
    /// Whether the FMC lists the device as having something to deploy.
    pub listed: bool,
    /// What waits on the device, policy by policy (`name (type)`): a
    /// deployment sends all of it.
    pub pending: Vec<String>,
}

/// An FMC id as it goes into a path: letters, digits and dashes.
fn plain_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Reads, for each device a change would be deployed to, its name at
/// `/devices/devicerecords/{id}` and what already waits on it in
/// `/deployment/deployabledevices?expanded=true`. Sends nothing.
pub async fn deploy_check(
    client: &ApiClient,
    auth: &Auth,
    devices: &[String],
) -> Result<Vec<DeviceCheck>, ApiError> {
    let mut out = Vec::new();
    for id in devices {
        if !plain_id(id) {
            return Err(ApiError::Transport(format!("{id} is not an FMC device id")));
        }
        let named = match read(client, auth, &format!("/devices/devicerecords/{id}")).await {
            Ok(v) => v.get("name").and_then(Value::as_str).map(str::to_string),
            Err(ApiError::Status(404, _)) => None,
            Err(e) => return Err(e),
        };
        out.push(DeviceCheck {
            id: id.clone(),
            named,
            listed: false,
            pending: Vec::new(),
        });
    }
    if out.is_empty() {
        return Ok(out);
    }
    let listed = read(client, auth, "/deployment/deployabledevices?expanded=true").await?;
    for it in listed
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let id = it
            .pointer("/device/id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let Some(d) = out.iter_mut().find(|d| d.id == id) else {
            continue;
        };
        d.listed = true;
        d.pending = super::fmc::pending_policies(it);
    }
    Ok(out)
}

/// Deploys what is waiting to `devices` (their FMC ids) and follows the
/// task until it ends or `wait` runs out. Asks the FMC which of them have
/// something to deploy and at which version first; where none has, nothing
/// is requested.
pub async fn deploy(
    client: &ApiClient,
    auth: &Auth,
    approved: &Approved,
    devices: &[String],
    wait: Duration,
) -> Result<Deployed, ApiError> {
    deploy_polling(client, auth, approved, devices, wait, POLL).await
}

/// How often a deployment's task is read.
const POLL: Duration = Duration::from_secs(10);

/// [`deploy`], reading the task every `every` (a test's server answers at
/// once, so it need not wait ten seconds a read).
pub async fn deploy_polling(
    client: &ApiClient,
    auth: &Auth,
    approved: &Approved,
    devices: &[String],
    wait: Duration,
    every: Duration,
) -> Result<Deployed, ApiError> {
    let listed = read(client, auth, "/deployment/deployabledevices?expanded=true").await?;
    let items = listed
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut version: Option<String> = None;
    let mut ids: Vec<String> = Vec::new();
    for it in &items {
        let id = it
            .pointer("/device/id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !devices.iter().any(|d| d == id) {
            continue;
        }
        ids.push(id.to_string());
        let v = match it.get("version") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => continue,
        };
        let newer = match &version {
            None => true,
            Some(was) => v.parse::<u128>().ok() > was.parse::<u128>().ok(),
        };
        if newer {
            version = Some(v);
        }
    }
    if ids.is_empty() {
        let said = if devices.is_empty() {
            "No devices were named to deploy to, so no deployment was requested.".to_string()
        } else {
            format!(
                "The FMC listed no pending change for {}, so no deployment was requested; check that these are the devices this change reaches.",
                devices.join(", ")
            )
        };
        return Ok(Deployed {
            task: None,
            status: "nothing to deploy".into(),
            ok: true,
            said,
            nothing_pending: true,
        });
    }
    // Warnings are not ignored: where the FMC has any, it refuses the
    // request and says why, and that answer is what is reported.
    let mut body = json!({
        "type": "DeploymentRequest",
        "forceDeploy": false,
        "ignoreWarning": false,
        "deviceList": ids,
    });
    if let Some(v) = &version {
        body["version"] = json!(v);
    }
    let started = send(
        client,
        auth,
        approved,
        Method::Post,
        "/deployment/deploymentrequests",
        Some(&body),
    )
    .await?;
    let Some(task) = started
        .pointer("/metadata/task/id")
        .and_then(Value::as_str)
        .map(str::to_string)
    else {
        return Ok(Deployed {
            task: None,
            status: "requested".into(),
            ok: false,
            said: "The FMC took the deployment request but named no task to follow; see Deploy > Deployment History in the FMC.".into(),
            nothing_pending: false,
        });
    };
    let until = Instant::now() + wait;
    let mut last = String::from("requested");
    loop {
        tokio::time::sleep(every).await;
        // A read that fails is tried again at the next interval: it changes
        // nothing.
        if let Ok(v) = read(client, auth, &format!("/job/taskstatuses/{task}")).await {
            last = v
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_string();
            match last.to_ascii_lowercase().as_str() {
                "deployed" | "success" | "succeeded" | "completed" => {
                    return Ok(Deployed {
                        task: Some(task),
                        status: last.clone(),
                        ok: true,
                        said: format!("The deployment ended {last}."),
                        nothing_pending: false,
                    })
                }
                "failed" | "failure" | "error" | "cancelled" | "aborted" => {
                    let message = v.get("message").and_then(Value::as_str).unwrap_or_default();
                    return Ok(Deployed {
                        task: Some(task),
                        status: last.clone(),
                        ok: false,
                        said: format!("The deployment ended {last}. {message}")
                            .trim()
                            .to_string(),
                        nothing_pending: false,
                    });
                }
                _ => {}
            }
        }
        if Instant::now() >= until {
            return Ok(Deployed {
                task: Some(task),
                status: last.clone(),
                ok: false,
                said: format!(
                    "The deployment was still {last} after {} minutes. The FMC carries on with it; see Deploy > Deployment History in the FMC.",
                    wait.as_secs() / 60
                ),
                nothing_pending: false,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOMAIN: &str = "e276abec-e0f2-11e3-8169-6d9ed49b625f";

    fn cloud() -> Auth {
        Auth::Bearer {
            token: "not-a-token".into(),
            domain: DOMAIN.into(),
        }
    }

    #[test]
    fn a_change_to_the_cloud_delivered_fmc_goes_where_cisco_serves_it() {
        let want = format!("https://api.us.security.cisco.com/firewall/v1/cdfmc/api/fmc_config/v1/domain/{DOMAIN}/object/networks");
        for host in ["us", "api.us.security.cisco.com"] {
            let client = cloud_client(host, 5).unwrap();
            for path in [
                "/object/networks",
                "/api/fmc_config/v1/domain/{domainUUID}/object/networks",
            ] {
                assert_eq!(url_for(&client, &cloud(), path).unwrap(), want);
            }
            assert_eq!(
                client.url("/api/fmc_platform/v1/info/domain"),
                "https://api.us.security.cisco.com/firewall/v1/cdfmc/api/fmc_platform/v1/info/domain"
            );
        }
        // No other host is sent the token.
        for other in [
            "fmc.example.test",
            "tenant.app.us.example.test",
            "api.us.security.cisco.com.example.test",
            "",
        ] {
            assert!(cloud_client(other, 5).is_err(), "{other}");
        }
        // An FMC of one's own is served at its root.
        let own = ApiClient::new("192.0.2.9", super::super::PinPolicy::PublicCa, 5).unwrap();
        assert!(url_for(&own, &cloud(), "/object/networks")
            .unwrap()
            .starts_with("https://192.0.2.9/api/fmc_config/v1/domain/"));
    }
}
