//! Known-advisory checks, from the window.
//!
//! The built-in list is matched on this computer and needs nothing from
//! anyone. The online sources (Cisco PSIRT openVuln, NIST NVD, CISA's
//! exploited list, Palo Alto Networks' advisories) are asked only after the
//! person approved a plan that lists every device, every source and the
//! exact platform, model and version strings each host would be sent:
//! [`advisories_plan`] makes that plan and holds it under a one-time id;
//! [`advisories_check`] and a diagnosis spend the id, and send nothing that
//! was not in it. Every online check is written to the audit ledger (the
//! hosts, the strings sent, the counts), never a credential.
//!
//! The Cisco API client and the NVD key are this computer's, kept in the
//! system keychain the way the AI providers' keys are: read from the
//! clipboard into the keychain, never returned to the page, never logged.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use corelens_advisories::{self as adv, DeviceIn, Download, Enabled, Request, SourceId};
use serde::Serialize;
use serde_json::json;
use tauri::State;
use zeroize::Zeroizing;

use crate::commands::AppState;
use crate::keychain::SERVICE;
use crate::vault_commands::db_err;

type CmdResult<T> = Result<T, String>;

pub const ONLINE_CHECK: &str = "advisories.online_check";
pub const ONLINE_CHECK_ENDED: &str = "advisories.online_check_ended";

/// How long an approval waits to be used.
const APPROVAL_LIFE: Duration = Duration::from_secs(30 * 60);

// ------------------------------------------------------------- the keys

fn account(which: &str) -> CmdResult<&'static str> {
    match which {
        "ciscoClientId" => Ok("advisories-cisco-client-id"),
        "ciscoClientSecret" => Ok("advisories-cisco-client-secret"),
        "nvdKey" => Ok("advisories-nvd-api-key"),
        _ => Err(format!("{which} is not an advisory source's key.")),
    }
}

fn entry(which: &str) -> CmdResult<keyring::Entry> {
    keyring::Entry::new(SERVICE, account(which)?)
        .map_err(|e| format!("The system keychain is not available: {e}"))
}

fn read_key(which: &str) -> CmdResult<Option<Zeroizing<String>>> {
    match entry(which)?.get_password() {
        Ok(k) => {
            crate::applog::remember_secret(&k);
            Ok(Some(Zeroizing::new(k)))
        }
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("The system keychain could not be read: {e}")),
    }
}

/// Whether one is kept; `None` where the keychain could not be read. "Not
/// known" is not "not kept": the page said a saved key was missing.
fn present(read: CmdResult<Option<Zeroizing<String>>>) -> Option<bool> {
    read.ok().map(|k| k.is_some())
}

/// Whether text looks like the key it is offered as: one line, no spaces,
/// a sane length.
fn check_shape(which: &str, text: &str) -> CmdResult<Zeroizing<String>> {
    let key = text.trim();
    if key.is_empty() {
        return Err("The clipboard is empty: copy the value first, then press Paste.".into());
    }
    crate::licence::not_our_request_code(key)?;
    if which == "nvdKey" {
        // NIST issues an NVD API key as a UUID: 36 characters, groups of
        // 8, 4, 4, 4 and 12 hexadecimal digits joined by hyphens. Any other
        // text on the clipboard is something else copied by mistake.
        let groups: Vec<&str> = key.split('-').collect();
        let shaped = groups.len() == 5
            && groups
                .iter()
                .zip([8, 4, 4, 4, 12])
                .all(|(g, n)| g.len() == n && g.chars().all(|c| c.is_ascii_hexdigit()));
        if !shaped {
            return Err("What is on the clipboard is not an NVD API key: NIST sends one as 36 characters, five groups of letters and digits joined by hyphens (8-4-4-4-12). Copy the key itself, then press Paste.".into());
        }
        return Ok(Zeroizing::new(key.to_string()));
    }
    let shortest = 8;
    if key.chars().any(|c| c.is_whitespace() || c.is_control())
        || key.len() < shortest
        || key.len() > 400
    {
        return Err("What is on the clipboard does not look like that value (one line, no spaces). Copy the value itself.".into());
    }
    Ok(Zeroizing::new(key.to_string()))
}

fn credentials() -> adv::Credentials {
    let get = |w: &str| read_key(w).ok().flatten().map(|k| k.to_string());
    adv::Credentials {
        cisco: get("ciscoClientId").zip(get("ciscoClientSecret")),
        nvd_key: get("nvdKey"),
    }
}

// ------------------------------------------------------------- settings

const SETTING: [(&str, &str); 4] = [
    ("cisco", "advisoriesCisco"),
    ("nvd", "advisoriesNvd"),
    ("kev", "advisoriesKev"),
    ("paloAlto", "advisoriesPaloAlto"),
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdvisorySettings {
    pub cisco: bool,
    pub nvd: bool,
    pub kev: bool,
    pub palo_alto: bool,
    /// Of these three: whether one is kept, or none where the keychain
    /// could not say.
    pub cisco_client_id: Option<bool>,
    pub cisco_client_secret: Option<bool>,
    pub nvd_key: Option<bool>,
    /// Local only is on: nothing is sent off this computer.
    pub local_only: bool,
}

fn settings(state: &AppState) -> AdvisorySettings {
    let all = state
        .db
        .lock()
        .ok()
        .and_then(|c| crate::db::all_settings(&c).ok())
        .unwrap_or_default();
    // Each source is on until it is turned off; none is asked without an
    // approval either way.
    let on = |k: &str| all.get(k).map(String::as_str) != Some("0");
    AdvisorySettings {
        cisco: on("advisoriesCisco"),
        nvd: on("advisoriesNvd"),
        kev: on("advisoriesKev"),
        palo_alto: on("advisoriesPaloAlto"),
        cisco_client_id: present(read_key("ciscoClientId")),
        cisco_client_secret: present(read_key("ciscoClientSecret")),
        nvd_key: present(read_key("nvdKey")),
        local_only: crate::ai::local_only_now(state).on(),
    }
}

fn enabled(s: &AdvisorySettings) -> Enabled {
    if s.local_only {
        return Enabled::default();
    }
    Enabled {
        cisco: s.cisco,
        cisco_credentials: s.cisco_client_id == Some(true) && s.cisco_client_secret == Some(true),
        nvd: s.nvd,
        kev: s.kev,
        paloalto: s.palo_alto,
    }
}

#[tauri::command(async)]
pub fn advisories_settings(state: State<'_, AppState>) -> AdvisorySettings {
    settings(state.inner())
}

#[tauri::command(async)]
pub fn advisories_setting_set(
    state: State<'_, AppState>,
    source: String,
    on: bool,
) -> CmdResult<AdvisorySettings> {
    let key = SETTING
        .iter()
        .find(|(s, _)| *s == source)
        .map(|(_, k)| *k)
        .ok_or_else(|| format!("{source} is not an advisory source."))?;
    {
        let conn = state.db.lock().map_err(db_err)?;
        crate::db::set_setting(&conn, key, Some(if on { "1" } else { "0" })).map_err(db_err)?;
    }
    crate::applog::info(
        "advisories",
        &format!("source {source} turned {}", if on { "on" } else { "off" }),
    );
    Ok(settings(state.inner()))
}

/// Reads a key from the clipboard into the keychain and empties the
/// clipboard.
#[tauri::command(async)]
pub fn advisories_key_import(
    state: State<'_, AppState>,
    which: String,
) -> CmdResult<AdvisorySettings> {
    account(&which)?;
    let mut clip =
        arboard::Clipboard::new().map_err(|e| format!("The clipboard could not be read: {e}"))?;
    let text = Zeroizing::new(
        clip.get_text()
            .map_err(|_| "The clipboard holds no text: copy the value first.".to_string())?,
    );
    let key = check_shape(&which, &text)?;
    crate::applog::remember_secret(&key);
    entry(&which)?
        .set_password(&key)
        .map_err(|e| format!("The value could not be kept in the system keychain: {e}"))?;
    let _ = clip.clear();
    crate::applog::info(
        "advisories",
        &format!("{which} stored in the system keychain"),
    );
    Ok(settings(state.inner()))
}

#[tauri::command(async)]
pub fn advisories_key_forget(
    state: State<'_, AppState>,
    which: String,
) -> CmdResult<AdvisorySettings> {
    match entry(&which)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => {}
        Err(e) => {
            return Err(format!(
                "The value could not be removed from the system keychain: {e}"
            ))
        }
    }
    crate::applog::info(
        "advisories",
        &format!("{which} removed from the system keychain"),
    );
    Ok(settings(state.inner()))
}

// ------------------------------------------------------------- approvals

struct Pending {
    devices: Vec<DeviceIn>,
    requests: Vec<Request>,
    downloads: Vec<Download>,
    made: Instant,
}

fn pending() -> &'static Mutex<HashMap<String, Pending>> {
    static P: OnceLock<Mutex<HashMap<String, Pending>>> = OnceLock::new();
    P.get_or_init(Default::default)
}

/// The session's cache of what each request answered.
fn cache() -> &'static adv::Cache {
    static C: OnceLock<adv::Cache> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Takes an approval out, once. None where it is unknown or too old.
fn spend(id: &str) -> Option<Pending> {
    let mut map = pending().lock().ok()?;
    map.retain(|_, p| p.made.elapsed() < APPROVAL_LIFE);
    map.remove(id)
}

/// What a plan is shown as: the plan, the hosts each source reaches, and
/// the id to approve it by where it would send anything.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanOut {
    pub plan: adv::Plan,
    pub approval: Option<String>,
    pub local_only: bool,
    /// The sources this check may use, by key.
    pub sources: Vec<String>,
}

/// The plan for these devices. Nothing is sent. Where any request would
/// be, the plan is kept under an id the window passes back once the person
/// approved it.
#[tauri::command(async)]
pub fn advisories_plan(state: State<'_, AppState>, devices: Vec<DeviceIn>) -> CmdResult<PlanOut> {
    if devices.len() > 5_000 {
        return Err("Too many devices for one check.".into());
    }
    let s = settings(state.inner());
    let on = enabled(&s);
    let plan = adv::plan(&devices, on);
    let approval = plan.is_online().then(|| {
        let id = format!("a{}", uuid::Uuid::new_v4().simple());
        if let Ok(mut map) = pending().lock() {
            map.retain(|_, p| p.made.elapsed() < APPROVAL_LIFE);
            map.insert(
                id.clone(),
                Pending {
                    devices: devices.clone(),
                    requests: plan.requests.clone(),
                    downloads: plan.downloads.clone(),
                    made: Instant::now(),
                },
            );
        }
        id
    });
    let mut sources = vec![SourceId::Builtin.key().to_string()];
    for (id, flag) in [
        (SourceId::CiscoPsirt, on.cisco && on.cisco_credentials),
        (SourceId::Nvd, on.nvd),
        (SourceId::CisaKev, on.kev),
        (SourceId::PaloAlto, on.paloalto),
    ] {
        if flag {
            sources.push(id.key().to_string());
        }
    }
    Ok(PlanOut {
        plan,
        approval,
        local_only: s.local_only,
        sources,
    })
}

/// Forgets a plan the person declined.
#[tauri::command(async)]
pub fn advisories_decline(approval: String) {
    let _ = spend(&approval);
}

/// Runs the online part of an approved plan for `devices` (all of the
/// plan's where none are named), with its ledger records. An error means
/// nothing was sent.
async fn online(
    state: &AppState,
    approval: &str,
    only: Option<&[String]>,
    purpose: &str,
) -> CmdResult<(Vec<adv::DeviceResult>, adv::Sent)> {
    let p = spend(approval).ok_or(
        "That approval has expired or was already used: check again to approve a new one.",
    )?;
    let s = settings(state);
    if s.local_only {
        return Err("Local only is on, so nothing is sent off this computer.".into());
    }
    let devices: Vec<DeviceIn> = match only {
        Some(names) => p
            .devices
            .into_iter()
            .filter(|d| names.contains(&d.label))
            .collect(),
        None => p.devices,
    };
    let project = crate::commands::open_project(state);
    let creds = credentials();
    let typed: Vec<String> = [
        creds.cisco.as_ref().map(|c| c.0.clone()),
        creds.cisco.as_ref().map(|c| c.1.clone()),
        creds.nvd_key.clone(),
    ]
    .into_iter()
    .flatten()
    .collect();
    // Written before anything is sent; a record that cannot be written
    // stops the check.
    crate::device_ledger::started(
        state,
        project.as_deref(),
        ONLINE_CHECK,
        json!({
            "purpose": purpose,
            "devices": devices.len(),
            "requests": p.requests.iter().map(|r| json!({ "source": r.source.key(), "host": r.host, "platform": r.platform, "model": r.model, "version": r.version, "sent": r.sent })).collect::<Vec<_>>(),
            "signIn": p.requests.iter().any(|r| r.source == SourceId::CiscoPsirt).then_some(adv::cisco::TOKEN_HOST),
            "downloads": p.downloads.iter().map(|d| json!({ "source": d.source.key(), "host": d.host, "sent": d.sent })).collect::<Vec<_>>(),
        }),
        &typed,
    )?;
    let on = enabled(&s);
    let (results, sent) = adv::check(
        &devices,
        on,
        &p.requests,
        &p.downloads,
        &creds,
        cache(),
        &|_| {},
    )
    .await;
    crate::device_ledger::ended(
        state,
        project.as_deref(),
        ONLINE_CHECK_ENDED,
        json!({
            "purpose": purpose,
            "sent": sent.requests.len() + sent.downloads.len(),
            "fromCache": sent.cached.len(),
            "counts": sent.counts,
            "failed": sent.failed,
        }),
        &typed,
    );
    crate::applog::info(
        "advisories",
        &format!(
            "online check: {} request(s) sent, {} from the session's cache, {} failed",
            sent.requests.len() + sent.downloads.len(),
            sent.cached.len(),
            sent.failed.len()
        ),
    );
    Ok((results, sent))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckOut {
    pub results: Vec<adv::DeviceResult>,
    /// Whether any online source was asked.
    pub online: bool,
}

/// Checks the devices: the built-in list always; the online sources only
/// with an approval from [`advisories_plan`], spent here.
#[tauri::command]
pub async fn advisories_check(
    state: State<'_, AppState>,
    devices: Vec<DeviceIn>,
    approval: Option<String>,
) -> CmdResult<CheckOut> {
    if devices.len() > 5_000 {
        return Err("Too many devices for one check.".into());
    }
    match approval {
        None => {
            // The built-in list alone: nothing leaves this computer.
            let (results, _) = adv::check(
                &devices,
                Enabled::default(),
                &[],
                &[],
                &adv::Credentials::default(),
                cache(),
                &|_| {},
            )
            .await;
            Ok(CheckOut {
                results,
                online: false,
            })
        }
        Some(id) => {
            crate::licence::permit(&state, crate::licence::Action::Check)?;
            let (results, _) = online(state.inner(), &id, None, "Check known advisories").await?;
            Ok(CheckOut {
                results,
                online: true,
            })
        }
    }
}

/// For a diagnosis: the online sources' results for the run's devices, by
/// device name, from an approval the window passed with the run.
pub async fn for_diagnosis(
    state: &AppState,
    approval: &str,
    names: &[String],
) -> CmdResult<BTreeMap<String, corelens_diagnose::advisories::Online>> {
    let (results, _) = online(
        state,
        approval,
        Some(names),
        "Diagnose network: known advisories",
    )
    .await?;
    Ok(results
        .into_iter()
        .filter_map(|r| {
            let version = r.version?;
            let hits = r
                .advisories
                .into_iter()
                .filter(|a| a.source != SourceId::Builtin)
                .map(|a| corelens_diagnose::advisories::OnlineHit {
                    id: a.id,
                    cves: a.cves,
                    title: a.title,
                    severity: a.severity,
                    fixed: a.fixed,
                    url: a.url,
                    source: a.source.label().to_string(),
                    exploited: a.exploited,
                    condition: a.condition,
                })
                .collect();
            let unchecked = r
                .unchecked
                .into_iter()
                .filter(|u| {
                    u.source.is_some_and(|s| s != SourceId::Builtin) && u.reason != "notCovered"
                })
                .map(|u| {
                    format!(
                        "{}: {}",
                        u.source.map(|s| s.label()).unwrap_or(""),
                        u.detail
                    )
                })
                .collect();
            Some((
                r.label,
                corelens_diagnose::advisories::Online {
                    version,
                    hits,
                    unchecked,
                },
            ))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keychain_that_cannot_be_read_is_not_a_key_that_is_not_kept() {
        assert_eq!(present(Err("the keychain is locked".into())), None);
        assert_eq!(present(Ok(None)), Some(false));
        assert_eq!(
            present(Ok(Some(Zeroizing::new("FIXTURE-not-a-key".into())))),
            Some(true)
        );
    }

    #[test]
    fn an_nvd_key_is_taken_only_in_the_shape_nist_issues() {
        let key = "0f1e2d3c-4b5a-6978-8a9b-0c1d2e3f4a5b";
        assert_eq!(
            check_shape("nvdKey", &format!("  {key}\n"))
                .unwrap()
                .as_str(),
            key
        );
        assert_eq!(
            check_shape("nvdKey", &key.to_uppercase()).unwrap().as_str(),
            key.to_uppercase()
        );
        // Any other line of text from the clipboard is refused in words:
        // this application's own licence request code, a word, a hash.
        for other in [
            "0ABCD-EFGHJ-KMNPQ-RSTVW-XYZ01-23",
            "not-a-key-but-long-enough",
            "0f1e2d3c4b5a69788a9b0c1d2e3f4a5b",
            "0f1e2d3c-4b5a-6978-8a9b-0c1d2e3f4a5g",
        ] {
            let said = check_shape("nvdKey", other).unwrap_err();
            assert!(said.contains("not an NVD API key"), "{other}: {said}");
        }
        // The Cisco values keep their own, looser rule.
        assert!(check_shape("ciscoClientId", "exampleclientid01").is_ok());
        // But this program's own request code is no service's value.
        let ours =
            corelens_licence::MachineCode::from_os_id("00000000-fixture-machine").to_string();
        for which in ["ciscoClientId", "ciscoClientSecret", "nvdKey"] {
            let said = check_shape(which, &ours).unwrap_err();
            assert!(said.contains("licence request code"), "{which}: {said}");
        }
    }
}
