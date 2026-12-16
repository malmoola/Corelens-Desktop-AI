//! A project's Meraki scope: the one organisation, and optionally some of
//! its networks, that the assistant and Diagnose may reach for this
//! project.
//!
//! The Meraki key is the application's and sees every organisation its
//! owner administers, so without a scope a question asked in one customer's
//! project could read, or propose a change to, another customer's estate.
//! The scope is kept with the project (a project setting, written only by
//! [`meraki_scope_set`], which reads the organisation and its networks from
//! the Dashboard first) and enforced here, in the backend: every Meraki
//! path the assistant and Diagnose reach goes through a [`Gate`], which
//! answers for organisations, networks, device serials and API paths, and
//! refuses anything outside with a sentence naming the organisation the
//! project is limited to.
//!
//! With no scope set the assistant and Diagnose are refused Meraki
//! altogether ([`required`]). The person's own buttons on the project's
//! Meraki section still work without one; with one, they keep to it too.

use std::collections::BTreeMap;
use std::future::Future;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::State;

use corelens_meraki::api::Network;
use corelens_meraki::Client;

use crate::vault_commands::db_err;
use crate::AppState;

/// The project setting the scope is kept under, as JSON.
pub const KEY: &str = "merakiScope";

/// The most networks a scope names one by one.
const MAX_NETWORKS: usize = 500;

/// One network a scope names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopedNetwork {
    pub id: String,
    pub name: String,
}

/// The organisation a project is limited to and, when any are named, the
/// networks in it; none named means every network of the organisation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MerakiScope {
    pub organization_id: String,
    pub organization_name: String,
    #[serde(default)]
    pub networks: Vec<ScopedNetwork>,
}

/// What the assistant and Diagnose are told when a project has no scope.
pub const NO_SCOPE: &str = "This project has no Meraki scope, so the assistant and Diagnose may not use Meraki for it. Choose the organisation under \"Limit this project to\" in the project's Settings, Meraki section, first.";

impl MerakiScope {
    /// Whether every network of the organisation is in scope.
    pub fn all_networks(&self) -> bool {
        self.networks.is_empty()
    }

    /// "Contoso", or "Contoso (2 of its networks)".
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

    /// A refusal of `what`, saying what the project is limited to.
    pub fn refuse(&self, what: &str) -> String {
        format!(
            "{what} is outside this project's Meraki scope: the project is limited to {}.",
            self.describe()
        )
    }

    /// Whether an organisation id, or its name, is the scope's.
    pub fn is_organization(&self, asked: &str) -> bool {
        let asked = asked.trim();
        asked == self.organization_id || asked.eq_ignore_ascii_case(&self.organization_name)
    }

    pub fn check_organization(&self, id: &str) -> Result<(), String> {
        if self.is_organization(id) {
            Ok(())
        } else {
            Err(self.refuse(&format!("Organisation {id}")))
        }
    }

    /// The networks in scope out of the organisation's list.
    pub fn networks_of(&self, all: Vec<Network>) -> Vec<Network> {
        all.into_iter()
            .filter(|n| {
                n.organization_id
                    .as_deref()
                    .is_none_or(|o| o == self.organization_id)
            })
            .filter(|n| self.all_networks() || self.networks.iter().any(|s| s.id == n.id))
            .collect()
    }

    /// Whether a network id the scope already names, without asking the
    /// Dashboard; `None` when every network of the organisation is in
    /// scope and only the Dashboard can say.
    pub fn names_network(&self, id: &str) -> Option<bool> {
        if self.all_networks() {
            None
        } else {
            Some(self.networks.iter().any(|n| n.id == id))
        }
    }
}

/// A project's scope as kept; `None` when none is set (or what is kept no
/// longer reads, which is treated the same).
pub fn load(conn: &rusqlite::Connection, project: &str) -> rusqlite::Result<Option<MerakiScope>> {
    Ok(crate::db::project_settings(conn, project)?
        .get(KEY)
        .and_then(|v| serde_json::from_str::<MerakiScope>(v).ok())
        .filter(|s| !s.organization_id.trim().is_empty()))
}

/// Keeps a project's scope, or clears it with `None`.
pub fn save(
    conn: &rusqlite::Connection,
    project: &str,
    scope: Option<&MerakiScope>,
) -> rusqlite::Result<()> {
    let value = scope.map(|s| serde_json::to_string(s).unwrap_or_default());
    crate::db::set_project_setting(conn, project, KEY, value.as_deref())
}

/// The project's scope, if it has one.
pub fn of_project(state: &AppState, project: &str) -> Result<Option<MerakiScope>, String> {
    let conn = state.db.lock().map_err(db_err)?;
    load(&conn, project).map_err(db_err)
}

/// The scope the assistant and Diagnose must keep to; refused when the
/// project has none.
pub fn required(state: &AppState, project: &str) -> Result<MerakiScope, String> {
    of_project(state, project)?.ok_or_else(|| NO_SCOPE.to_string())
}

// ---- The Dashboard, as the gate asks it ----

/// The three questions a gate asks the Dashboard. The client answers them
/// over the API; a test answers them from a table.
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
        match self.get::<Value>(&format!("/devices/{s}"), &[]).await {
            Ok(v) => Ok(v
                .get("networkId")
                .and_then(Value::as_str)
                .map(str::to_string)),
            Err(corelens_meraki::Error::Api { status: 404, .. }) => Ok(None),
            Err(e) => Err(e.to_string()),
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
}

impl<'a, D: Dashboard> Gate<'a, D> {
    pub fn new(scope: MerakiScope, api: &'a D) -> Self {
        Gate {
            scope,
            api,
            networks: None,
            devices: BTreeMap::new(),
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
        let all = self.api.org_networks(&self.scope.organization_id).await?;
        let mine = self.scope.networks_of(all);
        self.networks = Some(mine.clone());
        Ok(mine)
    }

    /// A network in scope, by id or by exact name; refused otherwise, with
    /// the names of the networks that are in scope.
    pub async fn network(&mut self, asked: &str) -> Result<Network, String> {
        let asked = asked.trim();
        if asked.is_empty() {
            return Err("network is missing: the Meraki network's id or name.".into());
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

    /// A Dashboard API path that is read: under the scope's organisation,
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
                self.scope.check_organization(id)?;
                if rest.iter().any(|s| s.eq_ignore_ascii_case("actionBatches")) {
                    return Err(format!(
                        "Action batches are not sent through Corelens ({path}): propose each change on its own network or device path instead."
                    ));
                }
                if self.scope.all_networks() || (!write && open_to_any_scope(rest)) {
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
                let into = match k.as_str() {
                    "networkId" | "networkIds" => Some(&mut *networks),
                    "organizationId" | "organizationIds" => Some(&mut *organizations),
                    _ => None,
                };
                match (into, x) {
                    (Some(into), Value::String(s)) => into.push(s.clone()),
                    (Some(into), Value::Array(a)) => {
                        into.extend(a.iter().filter_map(Value::as_str).map(str::to_string))
                    }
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
) -> Result<(), String> {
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
    if let Some(net) = p
        .touches
        .network
        .as_deref()
        .filter(|n| !n.trim().is_empty())
    {
        gate.network(net).await?;
    }
    for s in &p.steps {
        gate.write_path(&s.path).await?;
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
    Ok(())
}

/// [`check_api_change`] for a project, with the key the change names.
pub(crate) async fn check_api_change_for(
    state: &AppState,
    project: Option<&str>,
    p: &crate::mcp::changes::api::model::Proposal,
) -> Result<(), String> {
    let project = project
        .filter(|p| !p.trim().is_empty())
        .ok_or("A Meraki change belongs to a project, and this one names none.")?;
    let scope = required(state, project)?;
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

/// Limits the project to one organisation and, optionally, some of its
/// networks (none: all of them). The organisation and the networks are read
/// from the Dashboard with the application's key, so what is kept is what
/// the key can see, with the names the Dashboard gives them.
#[tauri::command]
pub async fn meraki_scope_set(
    state: State<'_, AppState>,
    project_id: String,
    organization_id: String,
    network_ids: Vec<String>,
) -> Result<MerakiScope, String> {
    crate::commands::not_another_project(&state, &project_id)?;
    if project_id.trim().is_empty() {
        return Err("Open a project first.".into());
    }
    if network_ids.len() > MAX_NETWORKS {
        return Err(format!("A scope names at most {MAX_NETWORKS} networks; leave them all unticked to mean every network."));
    }
    let client = crate::meraki::client_for(&state, crate::meraki::APP_KEY_ID, "meraki scope")?;
    let organization = client
        .organizations()
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|o| o.id == organization_id)
        .ok_or("That organisation is not one this key can see.")?;
    let mut networks = Vec::new();
    if !network_ids.is_empty() {
        let all = client
            .networks(&organization.id)
            .await
            .map_err(|e| e.to_string())?;
        for id in &network_ids {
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
    let scope = MerakiScope {
        organization_id: organization.id,
        organization_name: organization.name,
        networks,
    };
    let conn = state.db.lock().map_err(db_err)?;
    save(&conn, &project_id, Some(&scope)).map_err(db_err)?;
    Ok(scope)
}

/// Takes the project's scope away: the assistant and Diagnose are refused
/// Meraki for it until one is chosen again.
#[tauri::command(async)]
pub fn meraki_scope_clear(state: State<'_, AppState>, project_id: String) -> Result<(), String> {
    crate::commands::not_another_project(&state, &project_id)?;
    let conn = state.db.lock().map_err(db_err)?;
    save(&conn, &project_id, None).map_err(db_err)
}

/// The networks in the open project's scope, as the Dashboard lists them
/// now: what Diagnose network offers to tick.
#[tauri::command]
pub async fn meraki_scope_networks(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<Vec<Network>, String> {
    crate::commands::not_another_project(&state, &project_id)?;
    let scope = required(&state, &project_id)?;
    let client =
        crate::meraki::client_for(&state, crate::meraki::APP_KEY_ID, "meraki scope networks")?;
    Gate::new(scope, &client).networks().await
}

#[cfg(test)]
mod tests {
    use super::*;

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
            organization_id: "O1".into(),
            organization_name: "Alpha".into(),
            networks: networks
                .iter()
                .map(|(id, name)| ScopedNetwork {
                    id: (*id).into(),
                    name: (*name).into(),
                })
                .collect(),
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
        let nets = s.networks_of(vec![
            net("L_1", "Alpha HQ", "O1"),
            net("L_9", "Beta Office", "O2"),
        ]);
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
        assert!(NO_SCOPE.contains("Limit this project to"));
    }
}
