//! A project's Meraki scope: the organisations, and optionally some of
//! their networks, that the assistant and Diagnose may reach for this
//! project.
//!
//! The Meraki key is the application's and sees every organisation its
//! owner administers, so a question asked in one customer's project could
//! otherwise read, or propose a change to, another customer's estate. A
//! project reaches only the organisations the person chose for it: on the
//! project's Meraki page (picking a customer for Add to diagram, a backup or
//! a health check chooses it) or with "Allow ... for this project" in the
//! window. An organisation chosen with no networks ticked means all of its
//! networks; ticking narrows it.
//!
//! The scope is kept with the project (a project setting) and enforced here,
//! in the backend: every Meraki path the assistant and Diagnose reach goes
//! through a [`Gate`], which answers for organisations, networks, device
//! serials and API paths, and refuses anything outside with a sentence
//! naming what the project is limited to.
//!
//! One call is allowed outside the scope, and only for a device of the
//! project: finding which network and organisation its serial belongs to
//! ([`Gate::place`]). When that organisation has not been chosen, nothing
//! more is read; the organisation is remembered as asked for, and the
//! window offers to allow it. No assistant tool can allow one.

use std::collections::BTreeMap;
use std::future::Future;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::State;

use corelens_meraki::api::{Network, Organization};
use corelens_meraki::Client;

use crate::mcp::project;
use crate::vault_commands::db_err;
use crate::AppState;

/// The project setting the scope is kept under, as JSON.
pub const KEY: &str = "merakiScope";
/// The project setting holding the organisations a device of the project
/// was found in that the project has not been allowed to use.
pub const ASKED_KEY: &str = "merakiScopeAsked";

/// The most networks a scope names one by one.
const MAX_NETWORKS: usize = 500;
/// The most organisations one project is allowed.
const MAX_ORGANIZATIONS: usize = 50;

/// One network a scope names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopedNetwork {
    pub id: String,
    pub name: String,
}

/// One organisation a project may reach and, when any are named, the
/// networks in it; none named means every network of the organisation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopedOrganization {
    pub organization_id: String,
    pub organization_name: String,
    #[serde(default)]
    pub networks: Vec<ScopedNetwork>,
}

impl ScopedOrganization {
    /// Whether every network of the organisation is in scope.
    pub fn all_networks(&self) -> bool {
        self.networks.is_empty()
    }

    /// "Contoso", or "Contoso (networks: HQ, Branch)".
    pub fn describe(&self) -> String {
        if self.all_networks() {
            self.organization_name.clone()
        } else {
            let names: Vec<&str> = self.networks.iter().map(|n| n.name.as_str()).collect();
            format!(
                "{} (networks: {})",
                self.organization_name,
                names.join(", ")
            )
        }
    }

    fn is(&self, asked: &str) -> bool {
        let asked = asked.trim();
        !asked.is_empty()
            && (asked == self.organization_id
                || asked.eq_ignore_ascii_case(&self.organization_name))
    }
}

/// The organisations a project may reach. Kept as
/// `{"organizations": [...]}`; a scope kept before a project could have
/// more than one organisation (one organisation's fields at the top) still
/// reads, as that one organisation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", from = "StoredScope")]
pub struct MerakiScope {
    pub organizations: Vec<ScopedOrganization>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StoredScope {
    Many {
        organizations: Vec<ScopedOrganization>,
    },
    One(ScopedOrganization),
}

impl From<StoredScope> for MerakiScope {
    fn from(s: StoredScope) -> Self {
        let organizations = match s {
            StoredScope::Many { organizations } => organizations,
            StoredScope::One(o) => vec![o],
        };
        MerakiScope {
            organizations: organizations
                .into_iter()
                .filter(|o| !o.organization_id.trim().is_empty())
                .collect(),
        }
    }
}

/// What the assistant and Diagnose are told when a project has no
/// organisation chosen and nothing names a device of it.
pub const NO_SCOPE: &str = "No Meraki organisation has been chosen for this project, so the assistant and Diagnose may not read Meraki for it yet. Name a device of the project (its name or serial): Corelens finds its organisation, and the person allows it in the Corelens window. Or the person picks the customer on the project's Meraki page.";

impl MerakiScope {
    pub fn is_empty(&self) -> bool {
        self.organizations.is_empty()
    }

    /// The organisation named by id or name, when it is in scope.
    pub fn organization(&self, asked: &str) -> Option<&ScopedOrganization> {
        self.organizations.iter().find(|o| o.is(asked))
    }

    /// "Contoso; Fabrikam (networks: HQ)".
    pub fn describe(&self) -> String {
        self.organizations
            .iter()
            .map(ScopedOrganization::describe)
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// A refusal of `what`, saying what the project is limited to.
    pub fn refuse(&self, what: &str) -> String {
        if self.is_empty() {
            format!("{what} is refused. {NO_SCOPE}")
        } else {
            format!(
                "{what} is outside this project's Meraki scope: the project is limited to {}.",
                self.describe()
            )
        }
    }

    /// Whether an organisation id, or its name, is in scope.
    pub fn is_organization(&self, asked: &str) -> bool {
        self.organization(asked).is_some()
    }

    pub fn check_organization(&self, id: &str) -> Result<(), String> {
        if self.is_organization(id) {
            Ok(())
        } else {
            Err(self.refuse(&format!("Organisation {id}")))
        }
    }

    /// The networks in scope out of one organisation's list.
    pub fn networks_of(&self, organization_id: &str, all: Vec<Network>) -> Vec<Network> {
        let Some(org) = self
            .organizations
            .iter()
            .find(|o| o.organization_id == organization_id)
        else {
            return Vec::new();
        };
        all.into_iter()
            .filter(|n| {
                n.organization_id
                    .as_deref()
                    .is_none_or(|o| o == org.organization_id)
            })
            .filter(|n| org.all_networks() || org.networks.iter().any(|s| s.id == n.id))
            .collect()
    }

    /// Whether a network id the scope already names, without asking the
    /// Dashboard; `None` when an organisation in scope has every network
    /// in scope and only the Dashboard can say.
    pub fn names_network(&self, id: &str) -> Option<bool> {
        if self
            .organizations
            .iter()
            .any(ScopedOrganization::all_networks)
        {
            None
        } else {
            Some(
                self.organizations
                    .iter()
                    .any(|o| o.networks.iter().any(|n| n.id == id)),
            )
        }
    }

    /// Adds an organisation, every network of it, unless it is in already
    /// (its ticked networks are then kept).
    pub fn add(&mut self, organization_id: &str, organization_name: &str) -> bool {
        if self
            .organizations
            .iter()
            .any(|o| o.organization_id == organization_id)
        {
            return false;
        }
        self.organizations.push(ScopedOrganization {
            organization_id: organization_id.into(),
            organization_name: organization_name.into(),
            networks: Vec::new(),
        });
        true
    }
}

/// A project's scope as kept; `None` when none is set (or what is kept no
/// longer reads, which is treated the same).
pub fn load(conn: &rusqlite::Connection, project: &str) -> rusqlite::Result<Option<MerakiScope>> {
    Ok(crate::db::project_settings(conn, project)?
        .get(KEY)
        .and_then(|v| serde_json::from_str::<MerakiScope>(v).ok())
        .filter(|s| !s.is_empty()))
}

/// Keeps a project's scope, or clears it with `None` (or an empty one).
pub fn save(
    conn: &rusqlite::Connection,
    project: &str,
    scope: Option<&MerakiScope>,
) -> rusqlite::Result<()> {
    let value = scope
        .filter(|s| !s.is_empty())
        .map(|s| serde_json::to_string(s).unwrap_or_default());
    crate::db::set_project_setting(conn, project, KEY, value.as_deref())
}

/// The project's scope, if it has one.
pub fn of_project(state: &AppState, project: &str) -> Result<Option<MerakiScope>, String> {
    let conn = state.db.lock().map_err(db_err)?;
    load(&conn, project).map_err(db_err)
}

/// The scope the assistant and Diagnose keep to: the organisations chosen
/// for the project, none when nothing is (every path then refused).
pub fn current(state: &AppState, project: &str) -> Result<MerakiScope, String> {
    Ok(of_project(state, project)?.unwrap_or_default())
}

/// An organisation a device of the project was found in, not yet allowed
/// for the project, and the devices found there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskedOrganization {
    pub organization_id: String,
    pub organization_name: String,
    #[serde(default)]
    pub devices: Vec<String>,
}

pub fn asked(
    conn: &rusqlite::Connection,
    project: &str,
) -> rusqlite::Result<Vec<AskedOrganization>> {
    Ok(crate::db::project_settings(conn, project)?
        .get(ASKED_KEY)
        .and_then(|v| serde_json::from_str::<Vec<AskedOrganization>>(v).ok())
        .unwrap_or_default())
}

fn save_asked(
    conn: &rusqlite::Connection,
    project: &str,
    list: &[AskedOrganization],
) -> rusqlite::Result<()> {
    let value = (!list.is_empty()).then(|| serde_json::to_string(list).unwrap_or_default());
    crate::db::set_project_setting(conn, project, ASKED_KEY, value.as_deref())
}

/// Remembers that a device of the project is in an organisation the
/// project has not been allowed to use, for the window to offer.
fn note_asked(state: &AppState, project: &str, org_id: &str, org_name: &str, device: &str) {
    let Ok(conn) = state.db.lock() else {
        return;
    };
    let mut list = asked(&conn, project).unwrap_or_default();
    match list.iter_mut().find(|a| a.organization_id == org_id) {
        Some(a) => {
            if !a.devices.iter().any(|d| d == device) && a.devices.len() < 50 {
                a.devices.push(device.to_string());
            }
            a.organization_name = org_name.to_string();
        }
        None => list.push(AskedOrganization {
            organization_id: org_id.into(),
            organization_name: org_name.into(),
            devices: vec![device.to_string()],
        }),
    }
    list.truncate(MAX_ORGANIZATIONS);
    let _ = save_asked(&conn, project, &list);
}

/// Adds an organisation to a project's scope (every network of it) and
/// takes it off the asked list. Only the window and the person's own
/// buttons on the project's Meraki page come here.
pub(crate) fn choose(
    state: &AppState,
    project: &str,
    organization_id: &str,
    organization_name: &str,
) -> Result<MerakiScope, String> {
    let conn = state.db.lock().map_err(db_err)?;
    let mut scope = load(&conn, project).map_err(db_err)?.unwrap_or_default();
    if scope.add(organization_id, organization_name) {
        if scope.organizations.len() > MAX_ORGANIZATIONS {
            return Err(format!(
                "A project reaches at most {MAX_ORGANIZATIONS} organisations."
            ));
        }
        save(&conn, project, Some(&scope)).map_err(db_err)?;
    }
    let mut list = asked(&conn, project).map_err(db_err)?;
    list.retain(|a| a.organization_id != organization_id);
    save_asked(&conn, project, &list).map_err(db_err)?;
    Ok(scope)
}

// ---- Which devices of a project are Meraki ----

/// A Meraki serial: `Q` and three, then two groups of four, letters and
/// digits (`Q2XX-0000-0001`).
pub fn is_meraki_serial(s: &str) -> bool {
    let s = s.trim().to_ascii_uppercase();
    let parts: Vec<&str> = s.split('-').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| p.len() == 4 && p.chars().all(|c| c.is_ascii_alphanumeric()))
        && parts[0].starts_with('Q')
}

/// Whether a model number is one the Dashboard manages: MR, MS, MX, MV,
/// MT, MG, Z, a Catalyst Wireless CW9 access point, or a Catalyst switch
/// sold for the Dashboard (C9xxx-M).
pub fn is_meraki_model(model: &str) -> bool {
    let m = model.trim().to_ascii_uppercase();
    let digit_after = |p: &str| {
        m.strip_prefix(p)
            .and_then(|r| r.chars().next())
            .is_some_and(|c| c.is_ascii_digit())
    };
    ["MR", "MS", "MX", "MV", "MT", "MG", "Z"]
        .iter()
        .any(|p| digit_after(p))
        || m.starts_with("CW9")
        || (m.starts_with("C9") && m.ends_with("-M"))
}

/// Firmware as the Dashboard names it: `wireless-32-2-5`, `switch-17-1`.
fn is_meraki_firmware(v: &str) -> bool {
    let v = v.trim().to_ascii_lowercase();
    [
        "wireless-",
        "switch-",
        "appliance-",
        "camera-",
        "cellular-gateway-",
        "sensor-",
    ]
    .iter()
    .any(|p| {
        v.strip_prefix(p)
            .and_then(|r| r.chars().next())
            .is_some_and(|c| c.is_ascii_digit())
    })
}

/// Whether a device of the project is managed by the Meraki Dashboard: by
/// its serial, vendor, model or firmware, or because the Dashboard itself
/// is where it came from (Add to diagram records that).
pub fn looks_meraki(d: &project::Device) -> bool {
    let dashboard = d
        .data
        .get("evidence")
        .and_then(Value::as_object)
        .is_some_and(|e| {
            e.values()
                .any(|x| x.get("source").and_then(Value::as_str) == Some("meraki:dashboard"))
        });
    dashboard
        || is_meraki_serial(d.field("serial"))
        || d.field("vendor").to_ascii_lowercase().contains("meraki")
        || is_meraki_model(d.field("model"))
        || is_meraki_firmware(d.field("osVersion"))
}

/// A Meraki device's serial as the project holds it, upper-case.
pub fn serial_of(d: &project::Device) -> Option<String> {
    Some(d.field("serial").trim().to_ascii_uppercase()).filter(|s| !s.is_empty())
}

/// A device of the open project named by its name, hostname, address, id
/// or serial: its label and serial, for a Meraki device; refused for any
/// other.
pub(crate) fn project_device(
    state: &AppState,
    project_id: &str,
    asked: &str,
) -> Result<(String, String), String> {
    let package = {
        let conn = state.db.lock().map_err(db_err)?;
        crate::db::load_project(&conn, project_id)
            .map_err(db_err)?
            .ok_or("The project open in Corelens could not be read.")?
    };
    let all = project::devices(&package.document);
    let wanted = asked.trim();
    let d = match all
        .iter()
        .find(|d| serial_of(d).is_some_and(|s| s.eq_ignore_ascii_case(wanted)))
    {
        Some(d) => d,
        None => project::resolve(&all, wanted)?,
    };
    if !looks_meraki(d) {
        return Err(format!(
            "{} is not a Meraki device as the project records it (no Meraki serial, model or vendor).",
            d.label()
        ));
    }
    let serial = serial_of(d).ok_or_else(|| {
        format!(
            "{} has no serial in the project, so Corelens cannot find it in the Meraki Dashboard. Add to diagram on the project's Meraki page records it.",
            d.label()
        )
    })?;
    Ok((d.label().to_string(), serial))
}

// ---- The Dashboard, as the gate asks it ----

/// The questions a gate asks the Dashboard. The client answers them over
/// the API; a test answers them from a table.
pub(crate) trait Dashboard: Sync {
    /// Every network of an organisation.
    fn org_networks(&self, org: &str) -> impl Future<Output = Result<Vec<Network>, String>> + Send;
    /// The serials of a network's devices.
    fn device_serials(
        &self,
        network: &str,
    ) -> impl Future<Output = Result<Vec<String>, String>> + Send;
    /// The network a device is in, by serial; `None` when the key cannot
    /// see a device of that serial.
    fn device_network(
        &self,
        serial: &str,
    ) -> impl Future<Output = Result<Option<String>, String>> + Send;
    /// One network's own record (its organisation among it); `None` when
    /// the key cannot see it.
    fn network(&self, id: &str) -> impl Future<Output = Result<Option<Network>, String>> + Send;
    /// One organisation's name; `None` when the key cannot see it.
    fn organization_name(
        &self,
        id: &str,
    ) -> impl Future<Output = Result<Option<String>, String>> + Send;
}

fn absent<T>(r: corelens_meraki::Result<T>) -> Result<Option<T>, String> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(corelens_meraki::Error::Api { status: 404, .. }) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

impl Dashboard for Client {
    async fn org_networks(&self, org: &str) -> Result<Vec<Network>, String> {
        self.networks(org).await.map_err(|e| e.to_string())
    }

    async fn device_serials(&self, network: &str) -> Result<Vec<String>, String> {
        let net = corelens_meraki::troubleshoot::segment("network id", network)
            .map_err(|e| e.to_string())?;
        Ok(self
            .devices(net)
            .await
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|d| d.serial)
            .collect())
    }

    async fn device_network(&self, serial: &str) -> Result<Option<String>, String> {
        let s =
            corelens_meraki::troubleshoot::segment("serial", serial).map_err(|e| e.to_string())?;
        Ok(
            absent(self.get::<Value>(&format!("/devices/{s}"), &[]).await)?.and_then(|v| {
                v.get("networkId")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            }),
        )
    }

    async fn network(&self, id: &str) -> Result<Option<Network>, String> {
        let n =
            corelens_meraki::troubleshoot::segment("network id", id).map_err(|e| e.to_string())?;
        absent(self.get::<Network>(&format!("/networks/{n}"), &[]).await)
    }

    async fn organization_name(&self, id: &str) -> Result<Option<String>, String> {
        let o = corelens_meraki::troubleshoot::segment("organisation id", id)
            .map_err(|e| e.to_string())?;
        Ok(absent(
            self.get::<Organization>(&format!("/organizations/{o}"), &[])
                .await,
        )?
        .map(|o| o.name))
    }
}

/// Where a device is, as the Dashboard says: its network and organisation.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Placed {
    pub network: Network,
    pub organization_id: String,
}

/// Why a device of the project was not placed in scope.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum NotPlaced {
    /// In an organisation the project has not been allowed to use.
    NotAllowed {
        organization_id: String,
        organization_name: String,
        message: String,
    },
    /// Anything else, said in a sentence.
    Refused(String),
}

impl NotPlaced {
    pub fn message(&self) -> &str {
        match self {
            NotPlaced::NotAllowed { message, .. } | NotPlaced::Refused(message) => message,
        }
    }
}

/// One call's view of the scope: the networks in scope and each network's
/// devices, read once and kept for the length of the call.
pub(crate) struct Gate<'a, D: Dashboard> {
    scope: MerakiScope,
    api: &'a D,
    networks: Option<Vec<Network>>,
    devices: BTreeMap<String, Vec<String>>,
    placed: BTreeMap<String, Result<Placed, NotPlaced>>,
}

impl<'a, D: Dashboard> Gate<'a, D> {
    pub fn new(scope: MerakiScope, api: &'a D) -> Self {
        Gate {
            scope,
            api,
            networks: None,
            devices: BTreeMap::new(),
            placed: BTreeMap::new(),
        }
    }

    pub fn scope(&self) -> &MerakiScope {
        &self.scope
    }

    /// The networks in scope, as the Dashboard lists them now.
    pub async fn networks(&mut self) -> Result<Vec<Network>, String> {
        if let Some(n) = &self.networks {
            return Ok(n.clone());
        }
        let mut mine = Vec::new();
        for org in &self.scope.organizations {
            let all = self.api.org_networks(&org.organization_id).await?;
            mine.extend(self.scope.networks_of(&org.organization_id, all));
        }
        self.networks = Some(mine.clone());
        Ok(mine)
    }

    /// A network in scope, by id or by exact name; refused otherwise, with
    /// the names of the networks that are in scope.
    pub async fn network(&mut self, asked: &str) -> Result<Network, String> {
        let asked = asked.trim();
        if asked.is_empty() {
            return Err("network is missing: the Meraki network's id or name, or name a device of the project in device.".into());
        }
        if self.scope.is_empty() {
            return Err(self.scope.refuse(&format!("Network {asked:?}")));
        }
        let nets = self.networks().await?;
        if let Some(n) = nets
            .iter()
            .find(|n| n.id == asked || n.name.eq_ignore_ascii_case(asked))
        {
            return Ok(n.clone());
        }
        let mut names: Vec<String> = nets.into_iter().map(|n| n.name).collect();
        names.sort();
        names.truncate(30);
        Err(format!(
            "{} Networks in scope: {}.",
            self.scope.refuse(&format!("Network {asked:?}")),
            if names.is_empty() {
                "none".into()
            } else {
                names.join(", ")
            }
        ))
    }

    /// Every id a person or a tool chose, each in scope; refused at the
    /// first that is not.
    pub async fn chosen(&mut self, ids: &[String]) -> Result<Vec<Network>, String> {
        let nets = self.networks().await?;
        let mut out = Vec::new();
        for id in ids {
            match nets.iter().find(|n| &n.id == id) {
                Some(n) => out.push(n.clone()),
                None => return Err(self.scope.refuse(&format!("Network {id}"))),
            }
        }
        Ok(out)
    }

    async fn serials_of(&mut self, network: &str) -> Result<Vec<String>, String> {
        if let Some(s) = self.devices.get(network) {
            return Ok(s.clone());
        }
        let s = self.api.device_serials(network).await?;
        self.devices.insert(network.to_string(), s.clone());
        Ok(s)
    }

    /// A device, by serial, in a network in scope: in `within` when it is
    /// named, else wherever the Dashboard says it is. Checked against that
    /// network's own device list.
    pub async fn serial(&mut self, serial: &str, within: Option<&str>) -> Result<(), String> {
        let serial = serial.trim();
        if self.scope.is_empty() {
            return Err(self.scope.refuse(&format!("Device {serial}")));
        }
        let network = match within {
            Some(n) => n.to_string(),
            None => self
                .api
                .device_network(serial)
                .await?
                .ok_or_else(|| self.scope.refuse(&format!("Device {serial}")))?,
        };
        let nets = self.networks().await?;
        if !nets.iter().any(|n| n.id == network) {
            return Err(self.scope.refuse(&format!("Device {serial}")));
        }
        let serials = self.serials_of(&network).await?;
        if serials.iter().any(|s| s.eq_ignore_ascii_case(serial)) {
            Ok(())
        } else {
            Err(self
                .scope
                .refuse(&format!("Device {serial} (not in network {network})")))
        }
    }

    /// Where a device of the project is, when that is in scope. The one
    /// reading allowed before an organisation is chosen: the device's own
    /// record (its network), that network's record (its organisation) and,
    /// only when that organisation is not in scope, the organisation's
    /// name to say so. Nothing else of it is read.
    pub async fn place(&mut self, label: &str, serial: &str) -> Result<Placed, NotPlaced> {
        let serial = serial.trim().to_ascii_uppercase();
        if let Some(p) = self.placed.get(&serial) {
            return p.clone();
        }
        let placed = self.place_once(label, &serial).await;
        self.placed.insert(serial, placed.clone());
        placed
    }

    async fn place_once(&mut self, label: &str, serial: &str) -> Result<Placed, NotPlaced> {
        let refused = NotPlaced::Refused;
        let network_id = self
            .api
            .device_network(serial)
            .await
            .map_err(refused)?
            .ok_or_else(|| {
                NotPlaced::Refused(format!(
                    "{label} ({serial}) is not a device the Meraki API key can see."
                ))
            })?;
        let network = self
            .api
            .network(&network_id)
            .await
            .map_err(refused)?
            .ok_or_else(|| {
                NotPlaced::Refused(format!(
                    "{label} ({serial}) is in network {network_id}, which the Meraki API key cannot read."
                ))
            })?;
        let organization_id = network.organization_id.clone().unwrap_or_default();
        if organization_id.is_empty() {
            return Err(NotPlaced::Refused(format!(
                "The Dashboard did not say which organisation network {} is in.",
                network.name
            )));
        }
        if self.scope.organization(&organization_id).is_none() {
            let organization_name = self
                .api
                .organization_name(&organization_id)
                .await
                .ok()
                .flatten()
                .unwrap_or_else(|| format!("organisation {organization_id}"));
            let message = format!(
                "{label} is in {organization_name}, which this project has not been allowed to use. Nothing more was read from it. The person allows it in the Corelens window (Allow {organization_name} for this project); an assistant cannot."
            );
            return Err(NotPlaced::NotAllowed {
                organization_id,
                organization_name,
                message,
            });
        }
        let network = self
            .network_id(&network.id)
            .await
            .map_err(NotPlaced::Refused)?;
        Ok(Placed {
            network,
            organization_id,
        })
    }

    /// A Dashboard API path that is read: under an organisation in scope,
    /// a network in scope, or a device in one. Anything else is refused.
    pub async fn path(&mut self, path: &str) -> Result<(), String> {
        self.checked_path(path, false).await
    }

    /// A Dashboard API path a change writes to. As [`Gate::path`], and an
    /// organisation's own paths only when every one of its networks is in
    /// scope: a write there (combining networks, releasing inventory) can
    /// reach networks the scope leaves out. Action batches are refused
    /// whatever the scope: each names its own resources, which this gate
    /// does not read.
    pub async fn write_path(&mut self, path: &str) -> Result<(), String> {
        self.checked_path(path, true).await
    }

    async fn checked_path(&mut self, path: &str, write: bool) -> Result<(), String> {
        let Some(parts) = segments(path) else {
            return Err(format!(
                "The call {path} is refused: a Meraki path is sent as written, without percent-encoding, backslashes or \".\" and \"..\" segments."
            ));
        };
        match parts.as_slice() {
            ["organizations", id, rest @ ..] => {
                let Some(org) = self.scope.organization(id) else {
                    return Err(self.scope.refuse(&format!("Organisation {id}")));
                };
                let all = org.all_networks();
                if rest.iter().any(|s| s.eq_ignore_ascii_case("actionBatches")) {
                    return Err(format!(
                        "Action batches are not sent through Corelens ({path}): propose each change on its own network or device path instead."
                    ));
                }
                if all || (!write && open_to_any_scope(rest)) {
                    Ok(())
                } else {
                    Err(self.scope.refuse(&format!(
                        "The organisation-wide call {path}, which can reach networks other than those named,"
                    )))
                }
            }
            ["networks", id, ..] => self.network_id(id).await.map(|_| ()),
            ["devices", serial, ..] => self.serial(serial, None).await,
            _ => Err(self.scope.refuse(&format!("The call {path}"))),
        }
    }

    /// The network a path in scope is of, by its own id or its device's;
    /// none for an organisation's path.
    pub async fn network_of(&mut self, path: &str) -> Result<Option<Network>, String> {
        let parts = segments(path).unwrap_or_default();
        match parts.as_slice() {
            ["networks", id, ..] => self.network_id(id).await.map(Some),
            ["devices", serial, ..] => match self.api.device_network(serial).await? {
                Some(id) => self.network_id(&id).await.map(Some),
                None => Ok(None),
            },
            _ => Ok(None),
        }
    }

    /// The networks and organisations a change's body names, each in
    /// scope: an organisation's path takes them in its body (`networkId`,
    /// `networkIds`, `organizationId`), so its path alone does not say
    /// what it reaches.
    pub async fn body(&mut self, body: &Value) -> Result<(), String> {
        let mut networks = Vec::new();
        let mut organizations = Vec::new();
        named_ids(body, &mut networks, &mut organizations);
        for o in organizations {
            self.scope.check_organization(&o)?;
        }
        for n in networks {
            self.network_id(&n).await?;
        }
        Ok(())
    }

    /// A network in scope by id alone (not by name).
    pub async fn network_id(&mut self, id: &str) -> Result<Network, String> {
        if self.scope.names_network(id) == Some(false) {
            return Err(self.scope.refuse(&format!("Network {id}")));
        }
        self.networks()
            .await?
            .into_iter()
            .find(|n| n.id == id)
            .ok_or_else(|| self.scope.refuse(&format!("Network {id}")))
    }
}

/// [`Gate::place`] for a device of the project, remembering an
/// organisation it is in that the project has not been allowed to use so
/// the window can offer it.
pub(crate) async fn place_device<D: Dashboard>(
    state: &AppState,
    project: &str,
    gate: &mut Gate<'_, D>,
    label: &str,
    serial: &str,
) -> Result<Placed, String> {
    match gate.place(label, serial).await {
        Ok(p) => Ok(p),
        Err(e) => {
            if let NotPlaced::NotAllowed {
                organization_id,
                organization_name,
                ..
            } = &e
            {
                note_asked(state, project, organization_id, organization_name, label);
            }
            Err(e.message().to_string())
        }
    }
}

/// A path's segments, before any query; `None` for a path that could be
/// read as another one: percent-encoded, with a backslash, or with a `.`
/// or `..` segment anywhere in it.
fn segments(path: &str) -> Option<Vec<&str>> {
    let path = path.split('?').next().unwrap_or_default();
    if path.contains('%') || path.contains('\\') {
        return None;
    }
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    if parts.iter().any(|s| *s == "." || *s == "..") {
        return None;
    }
    Some(parts)
}

/// The organisation-wide reads open when only some networks are in scope:
/// the organisation's own record, which says nothing of any network.
fn open_to_any_scope(rest: &[&str]) -> bool {
    rest.is_empty()
}

/// Every network and organisation id a body names, at any depth.
fn named_ids(v: &Value, networks: &mut Vec<String>, organizations: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                let name = k.to_ascii_lowercase();
                let ends = |w: &str| name.ends_with(w) || name.ends_with(&format!("{w}s"));
                let into = if ends("networkid") || name == "hubid" {
                    Some(&mut *networks)
                } else if ends("organizationid") {
                    Some(&mut *organizations)
                } else {
                    None
                };
                let id = |v: &Value| match v {
                    Value::String(s) => Some(s.clone()),
                    Value::Number(n) => Some(n.to_string()),
                    _ => None,
                };
                match (into, x) {
                    (Some(into), Value::String(_) | Value::Number(_)) => into.extend(id(x)),
                    (Some(into), Value::Array(a)) => into.extend(a.iter().filter_map(id)),
                    _ => named_ids(x, networks, organizations),
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| named_ids(x, networks, organizations)),
        _ => {}
    }
}

/// A Meraki API change kept to the scope: every path it sends, reads
/// before and reads back, and the organisation and network it says it
/// touches.
pub(crate) async fn check_api_change<D: Dashboard>(
    gate: &mut Gate<'_, D>,
    p: &crate::mcp::changes::api::model::Proposal,
) -> Result<Vec<String>, String> {
    if let Some(org) = p
        .touches
        .organization
        .as_deref()
        .filter(|o| !o.trim().is_empty())
    {
        if !gate.scope().is_organization(org) {
            return Err(gate.scope().refuse(&format!("Organisation {org}")));
        }
    }
    let said = match p
        .touches
        .network
        .as_deref()
        .filter(|n| !n.trim().is_empty())
    {
        Some(net) => Some(gate.network(net).await?),
        None => None,
    };
    let mut reached: Vec<Network> = Vec::new();
    for s in &p.steps {
        gate.write_path(&s.path).await?;
        if let Some(n) = gate.network_of(&s.path).await? {
            if !reached.iter().any(|r| r.id == n.id) {
                reached.push(n);
            }
        }
        if let Some(b) = &s.body {
            gate.body(b).await?;
        }
        if let Some(r) = s.read.as_deref().filter(|r| !r.trim().is_empty()) {
            gate.path(r).await?;
        }
    }
    for e in &p.expect {
        gate.path(&e.path).await?;
    }
    // What the change says it touches, and has the engineer type, is what
    // its calls reach.
    if let (Some(said), false) = (&said, reached.is_empty()) {
        if let Some(other) = reached.iter().find(|n| n.id != said.id) {
            return Err(format!("The change says it touches network {}, and one of its calls is to {}. Name the network the calls reach.", said.name, other.name));
        }
    }
    let name = p.touches.name.trim();
    if !reached.is_empty() && !reached.iter().any(|n| n.name.eq_ignore_ascii_case(name)) {
        if let Ok(other) = gate.network(name).await {
            return Err(format!("The change is named for network {}, and its calls are to {}. Name the network the calls reach.", other.name, reached.iter().map(|n| n.name.as_str()).collect::<Vec<_>>().join(", ")));
        }
    }
    Ok(reached.into_iter().map(|n| n.name).collect())
}

/// [`check_api_change`] for a project, with the key the change names.
pub(crate) async fn check_api_change_for(
    state: &AppState,
    project: Option<&str>,
    p: &crate::mcp::changes::api::model::Proposal,
) -> Result<Vec<String>, String> {
    let project = project
        .filter(|p| !p.trim().is_empty())
        .ok_or("A Meraki change belongs to a project, and this one names none.")?;
    let scope = current(state, project)?;
    if scope.is_empty() {
        return Err(NO_SCOPE.to_string());
    }
    let client = crate::meraki::client_for(state, &p.credential_id, "API change scope")?;
    check_api_change(&mut Gate::new(scope, &client), p).await
}

// ---- Commands ----

/// The open project's Meraki scope, or none.
#[tauri::command(async)]
pub fn meraki_scope(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<Option<MerakiScope>, String> {
    crate::commands::not_another_project(&state, &project_id)?;
    of_project(&state, &project_id)
}

/// One organisation of a scope as the page sends it: its id and the
/// networks ticked (none: all of them).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeChoice {
    pub organization_id: String,
    #[serde(default)]
    pub network_ids: Vec<String>,
}

/// Sets the organisations the project may reach and, for each, optionally
/// some of its networks (none: all of them). Each organisation and network
/// is read from the Dashboard with the application's key, so what is kept
/// is what the key can see, with the names the Dashboard gives them. An
/// empty list takes the scope away.
#[tauri::command]
pub async fn meraki_scope_set(
    state: State<'_, AppState>,
    project_id: String,
    organizations: Vec<ScopeChoice>,
) -> Result<Option<MerakiScope>, String> {
    crate::commands::not_another_project(&state, &project_id)?;
    if project_id.trim().is_empty() {
        return Err("Open a project first.".into());
    }
    if organizations.len() > MAX_ORGANIZATIONS {
        return Err(format!(
            "A project reaches at most {MAX_ORGANIZATIONS} organisations."
        ));
    }
    if organizations
        .iter()
        .map(|o| o.network_ids.len())
        .sum::<usize>()
        > MAX_NETWORKS
    {
        return Err(format!("A scope names at most {MAX_NETWORKS} networks; leave an organisation's networks unticked to mean all of them."));
    }
    let mut scope = MerakiScope::default();
    if !organizations.is_empty() {
        let client = crate::meraki::client_for(&state, crate::meraki::APP_KEY_ID, "meraki scope")?;
        let visible = client.organizations().await.map_err(|e| e.to_string())?;
        for choice in &organizations {
            if scope
                .organizations
                .iter()
                .any(|o| o.organization_id == choice.organization_id)
            {
                continue;
            }
            let organization = visible
                .iter()
                .find(|o| o.id == choice.organization_id)
                .ok_or("That organisation is not one this key can see.")?;
            let mut networks = Vec::new();
            if !choice.network_ids.is_empty() {
                let all = client
                    .networks(&organization.id)
                    .await
                    .map_err(|e| e.to_string())?;
                for id in &choice.network_ids {
                    let n = all
                        .iter()
                        .find(|n| &n.id == id)
                        .ok_or_else(|| format!("Network {id} is not in {}.", organization.name))?;
                    if !networks.iter().any(|s: &ScopedNetwork| s.id == n.id) {
                        networks.push(ScopedNetwork {
                            id: n.id.clone(),
                            name: n.name.clone(),
                        });
                    }
                }
            }
            scope.organizations.push(ScopedOrganization {
                organization_id: organization.id.clone(),
                organization_name: organization.name.clone(),
                networks,
            });
        }
    }
    let conn = state.db.lock().map_err(db_err)?;
    save(&conn, &project_id, Some(&scope)).map_err(db_err)?;
    let mut list = asked(&conn, &project_id).map_err(db_err)?;
    list.retain(|a| !scope.is_organization(&a.organization_id));
    save_asked(&conn, &project_id, &list).map_err(db_err)?;
    Ok(Some(scope).filter(|s| !s.is_empty()))
}

/// The organisations devices of the open project were found in that the
/// project has not been allowed to use: what the window offers to allow.
#[tauri::command(async)]
pub fn meraki_scope_asked(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<Vec<AskedOrganization>, String> {
    crate::commands::not_another_project(&state, &project_id)?;
    let conn = state.db.lock().map_err(db_err)?;
    asked(&conn, &project_id).map_err(db_err)
}

/// Allows one more organisation for the open project, every network of
/// it: the person's answer to "Allow ... for this project". A window
/// command only; no assistant tool reaches it. The organisation is read
/// from the Dashboard first, and the decision is kept in the ledger.
#[tauri::command]
pub async fn meraki_scope_allow(
    state: State<'_, AppState>,
    project_id: String,
    organization_id: String,
) -> Result<MerakiScope, String> {
    crate::commands::not_another_project(&state, &project_id)?;
    if project_id.trim().is_empty() {
        return Err("Open a project first.".into());
    }
    let client =
        crate::meraki::client_for(&state, crate::meraki::APP_KEY_ID, "meraki scope allow")?;
    allow(&state, &project_id, &client, &organization_id).await
}

/// [`meraki_scope_allow`]'s work, with the client given.
pub(crate) async fn allow<D: Dashboard>(
    state: &AppState,
    project_id: &str,
    api: &D,
    organization_id: &str,
) -> Result<MerakiScope, String> {
    let id = organization_id.trim();
    let name = api
        .organization_name(id)
        .await?
        .ok_or("That organisation is not one this key can see.")?;
    let scope = choose(state, project_id, id, &name)?;
    let secrets = crate::mcp::vault_secrets(state);
    crate::mcp::ledger::note_logged(
        state,
        &secrets,
        Some(project_id),
        "meraki.scope_allowed",
        "operator",
        json!({ "organizationId": id, "organizationName": name }),
    );
    Ok(scope)
}

/// The networks in the open project's scope, as the Dashboard lists them
/// now: what Diagnose network offers to tick.
#[tauri::command]
pub async fn meraki_scope_networks(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<Vec<Network>, String> {
    crate::licence::permit(&state, crate::licence::Action::Connect)?;
    crate::commands::not_another_project(&state, &project_id)?;
    let scope = current(&state, &project_id)?;
    if scope.is_empty() {
        return Err(NO_SCOPE.to_string());
    }
    let client =
        crate::meraki::client_for(&state, crate::meraki::APP_KEY_ID, "meraki scope networks")?;
    Gate::new(scope, &client).networks().await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A network or an organization is found under every name a request
    /// gives it, a number as well as text.
    #[test]
    fn a_network_named_under_another_key_is_still_found() {
        let (mut n, mut o) = (Vec::new(), Vec::new());
        named_ids(
            &serde_json::json!({
                "sourceNetworkId": "N_1",
                "targetNetworkIds": ["N_2"],
                "hubs": [{ "hubId": "N_3" }],
                "targetOrganizationId": 42,
                "name": "N_9"
            }),
            &mut n,
            &mut o,
        );
        n.sort();
        assert_eq!(n, ["N_1", "N_2", "N_3"]);
        assert_eq!(o, ["42"]);
    }

    /// A Dashboard answered from tables, counting what it was asked.
    #[derive(Default)]
    struct Fake {
        networks: BTreeMap<String, Vec<Network>>,
        devices: BTreeMap<String, Vec<String>>,
        asked: std::sync::Mutex<Vec<String>>,
    }

    impl Fake {
        fn ask(&self, what: String) {
            self.asked.lock().unwrap().push(what);
        }
        fn count(&self, prefix: &str) -> usize {
            self.asked
                .lock()
                .unwrap()
                .iter()
                .filter(|a| a.starts_with(prefix))
                .count()
        }
    }

    impl Dashboard for Fake {
        async fn org_networks(&self, org: &str) -> Result<Vec<Network>, String> {
            self.ask(format!("networks {org}"));
            Ok(self.networks.get(org).cloned().unwrap_or_default())
        }
        async fn device_serials(&self, network: &str) -> Result<Vec<String>, String> {
            self.ask(format!("devices {network}"));
            Ok(self.devices.get(network).cloned().unwrap_or_default())
        }
        async fn device_network(&self, serial: &str) -> Result<Option<String>, String> {
            self.ask(format!("device {serial}"));
            Ok(self
                .devices
                .iter()
                .find(|(_, s)| s.iter().any(|x| x == serial))
                .map(|(n, _)| n.clone()))
        }
        async fn network(&self, id: &str) -> Result<Option<Network>, String> {
            self.ask(format!("network {id}"));
            Ok(self
                .networks
                .values()
                .flatten()
                .find(|n| n.id == id)
                .cloned())
        }
        async fn organization_name(&self, id: &str) -> Result<Option<String>, String> {
            self.ask(format!("organisation {id}"));
            Ok(match id {
                "O1" => Some("Alpha".into()),
                "O2" => Some("Beta".into()),
                _ => None,
            })
        }
    }

    fn net(id: &str, name: &str, org: &str) -> Network {
        Network {
            id: id.into(),
            name: name.into(),
            product_types: vec!["wireless".into()],
            organization_id: Some(org.into()),
            time_zone: None,
            tags: Vec::new(),
        }
    }

    /// Two customers: Alpha with two networks, Beta with one.
    fn dashboard() -> Fake {
        let mut f = Fake::default();
        f.networks.insert(
            "O1".into(),
            vec![
                net("L_1", "Alpha HQ", "O1"),
                net("L_2", "Alpha Branch", "O1"),
            ],
        );
        f.networks
            .insert("O2".into(), vec![net("L_9", "Beta Office", "O2")]);
        f.devices.insert("L_1".into(), vec!["Q2AA-0001".into()]);
        f.devices.insert("L_2".into(), vec!["Q2AA-0002".into()]);
        f.devices.insert("L_9".into(), vec!["Q2BB-0009".into()]);
        f
    }

    fn alpha(networks: &[(&str, &str)]) -> MerakiScope {
        MerakiScope {
            organizations: vec![ScopedOrganization {
                organization_id: "O1".into(),
                organization_name: "Alpha".into(),
                networks: networks
                    .iter()
                    .map(|(id, name)| ScopedNetwork {
                        id: (*id).into(),
                        name: (*name).into(),
                    })
                    .collect(),
            }],
        }
    }

    fn block<T>(f: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(f)
    }

    #[test]
    fn a_network_in_scope_is_accepted_by_id_or_name() {
        let d = dashboard();
        let mut g = Gate::new(alpha(&[]), &d);
        block(async {
            assert_eq!(g.network("L_2").await.unwrap().name, "Alpha Branch");
            assert_eq!(g.network("alpha hq").await.unwrap().id, "L_1");
            g.path("/networks/L_1/wireless/ssids/3").await.unwrap();
            g.path("/organizations/O1/devices").await.unwrap();
        });
        assert_eq!(
            d.count("networks"),
            1,
            "the network list is read once per call"
        );
    }

    #[test]
    fn another_organisation_is_refused_naming_the_one_in_scope() {
        let d = dashboard();
        let mut g = Gate::new(alpha(&[]), &d);
        block(async {
            let e = g.network("L_9").await.unwrap_err();
            assert!(e.contains("limited to Alpha"), "{e}");
            assert!(
                !e.contains("Beta"),
                "names outside the scope are not listed: {e}"
            );
            let e = g.network("Beta Office").await.unwrap_err();
            assert!(e.contains("limited to Alpha"), "{e}");
            let e = g.path("/organizations/O2/networks").await.unwrap_err();
            assert!(e.contains("limited to Alpha"), "{e}");
            let e = g
                .path("/networks/L_9/appliance/vlans/10")
                .await
                .unwrap_err();
            assert!(e.contains("limited to Alpha"), "{e}");
            assert!(g.scope().check_organization("O2").is_err());
            assert!(g.scope().check_organization("O1").is_ok());
        });
    }

    #[test]
    fn a_network_of_the_organisation_outside_the_ticked_ones_is_refused() {
        let d = dashboard();
        let mut g = Gate::new(alpha(&[("L_1", "Alpha HQ")]), &d);
        block(async {
            assert!(g.network("L_1").await.is_ok());
            let e = g.network("L_2").await.unwrap_err();
            assert!(e.contains("limited to Alpha (networks: Alpha HQ)"), "{e}");
            assert!(g.path("/networks/L_2/switch/stp").await.is_err());
            assert!(g
                .chosen(&["L_1".to_string(), "L_2".to_string()])
                .await
                .is_err());
            assert_eq!(g.chosen(&["L_1".to_string()]).await.unwrap().len(), 1);
            assert_eq!(g.networks().await.unwrap().len(), 1);
        });
    }

    #[test]
    fn a_serial_of_another_network_is_refused() {
        let d = dashboard();
        let mut g = Gate::new(alpha(&[("L_1", "Alpha HQ")]), &d);
        block(async {
            g.serial("Q2AA-0001", None).await.unwrap();
            g.serial("Q2AA-0001", Some("L_1")).await.unwrap();
            // The organisation's, but a network not ticked.
            let e = g.serial("Q2AA-0002", None).await.unwrap_err();
            assert!(e.contains("limited to Alpha"), "{e}");
            // Another customer's.
            assert!(g.serial("Q2BB-0009", None).await.is_err());
            // Named as in a network in scope, but not one of its devices.
            assert!(g.serial("Q2BB-0009", Some("L_1")).await.is_err());
            // A serial the key cannot see at all.
            assert!(g.serial("Q2ZZ-9999", None).await.is_err());
            assert!(g.path("/devices/Q2AA-0001/switch/ports/4").await.is_ok());
            assert!(g.path("/devices/Q2BB-0009/switch/ports/4").await.is_err());
        });
        assert_eq!(
            d.count("devices L_1"),
            1,
            "a network's device list is read once per call"
        );
    }

    #[test]
    fn an_api_change_is_kept_to_the_scope() {
        use crate::mcp::changes::api::model::Proposal;
        let proposal = |path: &str, network: Option<&str>| -> Proposal {
            serde_json::from_value(serde_json::json!({
                "target": "meraki",
                "credentialId": "meraki-application-key",
                "touches": { "name": "Alpha HQ", "network": network, "organization": "O1" },
                "title": "Shorter lease",
                "why": "The pool is full.",
                "steps": [{ "method": "PUT", "path": path, "body": { "dhcpLeaseTime": "4 hours" } }],
                "expect": [{ "path": path, "pointer": "/dhcpLeaseTime", "value": "4 hours" }]
            }))
            .unwrap()
        };
        let d = dashboard();
        let mut g = Gate::new(alpha(&[("L_1", "Alpha HQ")]), &d);
        block(async {
            check_api_change(
                &mut g,
                &proposal("/networks/L_1/appliance/vlans/10", Some("L_1")),
            )
            .await
            .unwrap();
            let e = check_api_change(&mut g, &proposal("/networks/L_2/appliance/vlans/10", None))
                .await
                .unwrap_err();
            assert!(e.contains("limited to Alpha"), "{e}");
            assert!(
                check_api_change(&mut g, &proposal("/networks/L_9/appliance/vlans/10", None))
                    .await
                    .is_err()
            );
            assert!(
                check_api_change(&mut g, &proposal("/devices/Q2BB-0009/switch/ports/3", None))
                    .await
                    .is_err()
            );
            // A path in scope, but saying it touches another network.
            assert!(check_api_change(
                &mut g,
                &proposal("/networks/L_1/appliance/vlans/10", Some("Beta Office"))
            )
            .await
            .is_err());
        });
    }

    fn change(steps: serde_json::Value) -> crate::mcp::changes::api::model::Proposal {
        serde_json::from_value(serde_json::json!({
            "target": "meraki",
            "credentialId": "meraki-application-key",
            "touches": { "name": "Alpha", "organization": "O1" },
            "title": "Organisation-wide change",
            "why": "A test.",
            "steps": steps,
            "expect": []
        }))
        .unwrap()
    }

    #[test]
    fn an_organisation_wide_write_is_refused_when_only_some_networks_are_in_scope() {
        let d = dashboard();
        let mut some = Gate::new(alpha(&[("L_1", "Alpha HQ")]), &d);
        block(async {
            for (method, path, body) in [
                (
                    "POST",
                    "/organizations/O1/actionBatches",
                    serde_json::json!({ "actions": [{ "resource": "/networks/L_2/appliance/vlans/10", "operation": "destroy" }] }),
                ),
                (
                    "POST",
                    "/organizations/O1/networks/combine",
                    serde_json::json!({ "name": "One", "networkIds": ["L_1", "L_2"] }),
                ),
                (
                    "POST",
                    "/organizations/O1/inventory/release",
                    serde_json::json!({ "serials": ["Q2AA-0002"] }),
                ),
            ] {
                let p =
                    change(serde_json::json!([{ "method": method, "path": path, "body": body }]));
                let e = check_api_change(&mut some, &p).await.unwrap_err();
                assert!(e.contains(path), "{path}: {e}");
            }
            // An organisation-wide read that lists other networks' things
            // is refused too; the organisation's own record is not.
            assert!(some.path("/organizations/O1/devices").await.is_err());
            some.path("/organizations/O1").await.unwrap();
        });
    }

    #[test]
    fn action_batches_are_refused_whatever_the_scope() {
        let d = dashboard();
        let mut all = Gate::new(alpha(&[]), &d);
        block(async {
            let p = change(serde_json::json!([{
                "method": "POST",
                "path": "/organizations/O1/actionBatches",
                "body": { "actions": [{ "resource": "/networks/L_1/appliance/vlans/10", "operation": "destroy" }] }
            }]));
            let e = check_api_change(&mut all, &p).await.unwrap_err();
            assert!(e.contains("Action batches"), "{e}");
        });
    }

    #[test]
    fn an_organisation_wide_write_naming_another_network_in_its_body_is_refused() {
        let d = dashboard();
        let mut all = Gate::new(alpha(&[]), &d);
        block(async {
            let p = |ids: serde_json::Value| {
                change(serde_json::json!([{
                    "method": "POST",
                    "path": "/organizations/O1/networks/combine",
                    "body": { "name": "One", "networkIds": ids }
                }]))
            };
            check_api_change(&mut all, &p(serde_json::json!(["L_1", "L_2"])))
                .await
                .unwrap();
            let e = check_api_change(&mut all, &p(serde_json::json!(["L_1", "L_9"])))
                .await
                .unwrap_err();
            assert!(e.contains("limited to Alpha"), "{e}");
            let other_org = change(serde_json::json!([{
                "method": "POST",
                "path": "/organizations/O1/inventory/claim",
                "body": { "organizationId": "O2", "serials": ["Q2ZZ-0001"] }
            }]));
            assert!(check_api_change(&mut all, &other_org).await.is_err());
            let nested = change(serde_json::json!([{
                "method": "PUT",
                "path": "/organizations/O1/policyObjects/1",
                "body": { "scope": { "networkId": "L_9" } }
            }]));
            assert!(check_api_change(&mut all, &nested).await.is_err());
        });
    }

    #[test]
    fn a_path_with_dot_segments_or_percent_encoding_is_refused() {
        let d = dashboard();
        let mut g = Gate::new(alpha(&[("L_1", "Alpha HQ")]), &d);
        block(async {
            for path in [
                "/networks/L_1/%2e%2e/L_9/appliance/vlans/10",
                "/networks/L_1/%2E%2E/%2E%2E/networks/L_9",
                "/networks/L_1/../L_9/appliance/vlans/10",
                "/networks/L_1/appliance/./../../L_9",
                "/devices/Q2AA-0001/../../networks/L_9",
                "/networks/L_1%2F..%2FL_9/appliance",
                "/networks/L_1/..\\L_9",
            ] {
                assert!(g.path(path).await.is_err(), "{path}");
                assert!(g.write_path(path).await.is_err(), "{path}");
            }
            g.path("/networks/L_1/appliance/vlans/10").await.unwrap();
        });
    }

    #[test]
    fn a_path_under_nothing_in_scope_is_refused() {
        let d = dashboard();
        let mut g = Gate::new(alpha(&[]), &d);
        block(async {
            assert!(g.path("/administered/identities/me").await.is_err());
            assert!(g.path("/").await.is_err());
        });
    }

    #[test]
    fn a_network_list_keeps_only_the_scopes_organisation() {
        let s = alpha(&[]);
        assert!(s.is_organization("O1") && s.is_organization("alpha"));
        assert!(!s.is_organization("O2") && !s.is_organization("Beta"));
        let nets = s.networks_of(
            "O1",
            vec![
                net("L_1", "Alpha HQ", "O1"),
                net("L_9", "Beta Office", "O2"),
            ],
        );
        assert_eq!(nets.len(), 1);
        assert_eq!(nets[0].id, "L_1");
    }

    #[test]
    fn no_scope_is_refused_and_a_scope_is_kept_with_its_project() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE project_settings (project_id TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY (project_id, key));",
        )
        .unwrap();
        assert_eq!(load(&conn, "p1").unwrap(), None);
        let s = alpha(&[("L_1", "Alpha HQ")]);
        save(&conn, "p1", Some(&s)).unwrap();
        assert_eq!(load(&conn, "p1").unwrap(), Some(s));
        assert_eq!(load(&conn, "p2").unwrap(), None, "another project has none");
        save(&conn, "p1", None).unwrap();
        assert_eq!(load(&conn, "p1").unwrap(), None);
        assert!(NO_SCOPE.contains("Meraki page"));
        assert!(NO_SCOPE.contains("Name a device of the project"));
    }

    fn beta() -> ScopedOrganization {
        ScopedOrganization {
            organization_id: "O2".into(),
            organization_name: "Beta".into(),
            networks: Vec::new(),
        }
    }

    #[test]
    fn a_scope_kept_as_one_organisation_still_reads() {
        let old = r#"{"organizationId":"O1","organizationName":"Alpha","networks":[{"id":"L_1","name":"Alpha HQ"}]}"#;
        let s: MerakiScope = serde_json::from_str(old).unwrap();
        assert_eq!(s, alpha(&[("L_1", "Alpha HQ")]));
        let new = serde_json::to_string(&s).unwrap();
        assert!(new.starts_with(r#"{"organizations":["#), "{new}");
        assert_eq!(serde_json::from_str::<MerakiScope>(&new).unwrap(), s);
    }

    #[test]
    fn two_organisations_chosen_are_both_reached() {
        let d = dashboard();
        let mut scope = alpha(&[]);
        scope.organizations.push(beta());
        let mut g = Gate::new(scope, &d);
        block(async {
            assert_eq!(g.network("Beta Office").await.unwrap().id, "L_9");
            assert_eq!(g.network("Alpha HQ").await.unwrap().id, "L_1");
            g.serial("Q2BB-0009", None).await.unwrap();
            g.path("/organizations/O2/devices").await.unwrap();
            assert_eq!(g.networks().await.unwrap().len(), 3);
            assert_eq!(
                g.place("Lobby AP", "Q2BB-0009")
                    .await
                    .unwrap()
                    .organization_id,
                "O2"
            );
        });
    }

    #[test]
    fn a_device_in_an_organisation_not_chosen_is_found_and_nothing_more_is_read() {
        let d = dashboard();
        let mut g = Gate::new(alpha(&[]), &d);
        block(async {
            match g.place("Lobby AP", "Q2BB-0009").await {
                Err(NotPlaced::NotAllowed {
                    organization_id,
                    organization_name,
                    message,
                }) => {
                    assert_eq!(organization_id, "O2");
                    assert_eq!(organization_name, "Beta");
                    assert!(
                        message.starts_with(
                            "Lobby AP is in Beta, which this project has not been allowed to use."
                        ),
                        "{message}"
                    );
                    assert!(message.contains("Allow Beta for this project"), "{message}");
                }
                other => panic!("{other:?}"),
            }
            // Asked again in the same call: not read again.
            assert!(g.place("Lobby AP", "q2bb-0009").await.is_err());
        });
        let asked = d.asked.lock().unwrap().clone();
        assert_eq!(
            asked,
            ["device Q2BB-0009", "network L_9", "organisation O2"],
            "only where the device is"
        );
    }

    #[test]
    fn with_no_organisation_chosen_everything_but_the_lookup_is_refused() {
        let d = dashboard();
        let mut g = Gate::new(MerakiScope::default(), &d);
        block(async {
            let e = g.network("Alpha HQ").await.unwrap_err();
            assert!(e.contains(NO_SCOPE), "{e}");
            assert!(g.serial("Q2AA-0001", None).await.is_err());
            assert!(g.path("/organizations/O1").await.is_err());
            assert!(matches!(
                g.place("Core AP", "Q2AA-0001").await,
                Err(NotPlaced::NotAllowed { .. })
            ));
        });
        assert_eq!(d.count("networks"), 0, "no organisation's networks listed");
        assert_eq!(d.count("devices"), 0, "no network's devices listed");
    }

    #[test]
    fn ticked_networks_narrow_a_chosen_organisation() {
        let d = dashboard();
        let mut g = Gate::new(alpha(&[("L_1", "Alpha HQ")]), &d);
        block(async {
            assert!(g.place("HQ AP", "Q2AA-0001").await.is_ok());
            match g.place("Branch AP", "Q2AA-0002").await {
                Err(NotPlaced::Refused(e)) => {
                    assert!(e.contains("limited to Alpha (networks: Alpha HQ)"), "{e}")
                }
                other => panic!("{other:?}"),
            }
        });
    }

    #[test]
    fn an_organisation_added_keeps_the_networks_of_those_already_there() {
        let mut s = alpha(&[("L_1", "Alpha HQ")]);
        assert!(!s.add("O1", "Alpha"), "already in");
        assert!(s.add("O2", "Beta"));
        assert_eq!(s.organizations[0].networks.len(), 1);
        assert!(s.organizations[1].all_networks());
        assert_eq!(s.describe(), "Alpha (networks: Alpha HQ); Beta");
    }

    #[test]
    fn meraki_devices_are_told_by_serial_model_vendor_firmware_or_their_source() {
        let dev = |data: Value| project::Device {
            id: "n".into(),
            page: "p".into(),
            data,
            aliases: Vec::new(),
            drawings: Vec::new(),
        };
        for data in [
            json!({ "label": "a", "serial": "Q2XX-0000-0001" }),
            json!({ "label": "a", "model": "CW9176I" }),
            json!({ "label": "a", "model": "MR46" }),
            json!({ "label": "a", "model": "MS250-48FP" }),
            json!({ "label": "a", "model": "Z4" }),
            json!({ "label": "a", "model": "C9300-48UXM-M" }),
            json!({ "label": "a", "vendor": "Cisco Meraki" }),
            json!({ "label": "a", "osVersion": "wireless-32-2-5" }),
            json!({ "label": "a", "evidence": { "class": { "source": "meraki:dashboard" } } }),
        ] {
            assert!(looks_meraki(&dev(data.clone())), "{data}");
        }
        for data in [
            json!({ "label": "a", "serial": "FOC1234X0AB", "model": "WS-C2960X-24TS-L", "vendor": "Cisco", "osVersion": "15.2(4)E7" }),
            json!({ "label": "a", "model": "C9300-48P" }),
            json!({ "label": "a", "model": "MSA2040" }),
        ] {
            assert!(!looks_meraki(&dev(data.clone())), "{data}");
        }
    }

    #[test]
    fn a_change_is_named_for_the_network_its_calls_reach() {
        let d = dashboard();
        let mut g = Gate::new(alpha(&[]), &d);
        block(async {
            let steps = serde_json::json!([{ "method": "PUT", "path": "/networks/L_2/appliance/vlans/10", "body": { "name": "x" } }]);
            let mut p = change(steps);
            p.touches.network = None;
            p.touches.name = "Alpha HQ".into();
            let e = check_api_change(&mut g, &p).await.unwrap_err();
            assert!(e.contains("Alpha Branch"), "{e}");
            p.touches.network = Some("Alpha HQ".into());
            assert!(check_api_change(&mut g, &p).await.is_err());
            p.touches.network = Some("Alpha Branch".into());
            p.touches.name = "VLAN 10".into();
            assert_eq!(
                check_api_change(&mut g, &p).await.unwrap(),
                vec!["Alpha Branch".to_string()]
            );
        });
    }
}
