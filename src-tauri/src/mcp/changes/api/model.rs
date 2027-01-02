//! An API change: what a proposer gives, and what the record keeps.
//!
//! A proposer (the assistant, or Diagnose network's fix plan) fills in a
//! [`Proposal`]: the target and what it touches, the API steps that would
//! make the change, the reads that keep the state before, the state
//! expected after, and the human side: title, why, the evidence, each
//! setting before and after, the steps in the vendor's own interface, how
//! to undo. Corelens keeps it as an [`ApiChange`], which is what the dialog
//! shows, the download is written from, and the apply path follows.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Which API the change goes through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApiTarget {
    /// The Meraki Dashboard API.
    Meraki,
    /// An on-premises Cisco Secure Firewall Management Center.
    Fmc,
    /// A cloud-delivered FMC.
    Cdfmc,
}

impl ApiTarget {
    pub fn label(self) -> &'static str {
        match self {
            ApiTarget::Meraki => "Meraki Dashboard",
            ApiTarget::Fmc => "Firewall Management Center",
            ApiTarget::Cdfmc => "cloud-delivered Firewall Management Center",
        }
    }

    /// Whether a change is deployed to its devices after it is made.
    pub fn deploys(self) -> bool {
        matches!(self, ApiTarget::Fmc | ApiTarget::Cdfmc)
    }
}

/// A step's verb. Reads are not steps: they are [`ApiStep::read`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Method {
    Put,
    Post,
    Delete,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Put => "PUT",
            Method::Post => "POST",
            Method::Delete => "DELETE",
        }
    }
}

/// One API call that makes part of the change.
///
/// `path` is under the API's base: Meraki's `/api/v1`
/// (`/networks/{networkId}/wireless/ssids/3`), or an FMC's domain
/// (`/object/networks/{id}`, or the whole
/// `/api/fmc_config/v1/domain/{domainUUID}/...`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiStep {
    pub method: Method,
    /// `api_path` in the assistant's tool, whose arguments avoid names a
    /// client may keep for itself.
    #[serde(alias = "api_path")]
    pub path: String,
    #[serde(default)]
    pub body: Option<Value>,
    /// The GET that reads this step's object before it is changed; its
    /// answer is kept and is what a rollback puts back. None means `path`
    /// itself for a PUT or a DELETE, and nothing for a POST, which creates
    /// what a rollback then deletes.
    #[serde(default)]
    pub read: Option<String>,
    /// What this step does, in plain words.
    #[serde(default)]
    pub what: String,
}

/// A path without its query string.
pub fn without_query(path: &str) -> &str {
    path.split('?').next().unwrap_or(path)
}

impl ApiStep {
    /// Whether this step deletes a rule from a list whose order is what it
    /// means (an FMC's access, prefilter and manual NAT rules). A POST to
    /// the list adds a rule at its end, so a rollback cannot put such a
    /// rule back where it was.
    pub fn deletes_from_ordered_list(&self, target: ApiTarget) -> bool {
        if self.method != Method::Delete || !target.deploys() {
            return false;
        }
        let p = without_query(&self.path).trim_end_matches('/');
        let Some((list, _)) = p.rsplit_once('/') else {
            return false;
        };
        ["/accessrules", "/prefilterrules", "/manualnatrules"]
            .iter()
            .any(|l| list.ends_with(l) || p.ends_with(l))
    }

    /// The read kept before this step, if any.
    pub fn read_path(&self) -> Option<&str> {
        match (&self.read, self.method) {
            (Some(r), _) if !r.trim().is_empty() => Some(r.as_str()),
            (_, Method::Put | Method::Delete) => Some(self.path.as_str()),
            _ => None,
        }
    }
}

/// One setting, as a person reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Setting {
    pub name: String,
    pub before: String,
    pub after: String,
}

/// A value the state after must hold: the GET of `path`, at the JSON
/// pointer `pointer` (empty: the whole answer), equal to `value`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Expect {
    #[serde(alias = "api_path")]
    pub path: String,
    #[serde(default)]
    pub pointer: String,
    pub value: Value,
}

/// A device an FMC change is deployed to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeployDevice {
    /// The FMC's id for the device (`device_id` in the assistant's tool).
    #[serde(alias = "device_id")]
    pub id: String,
    pub name: String,
}

/// What the change touches, by name and by the API's ids. Every part is
/// optional; the first named is what the engineer types to approve.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Touches {
    #[serde(default)]
    pub organization: Option<String>,
    #[serde(default)]
    pub network: Option<String>,
    #[serde(default, alias = "device_name")]
    pub device: Option<String>,
    #[serde(default)]
    pub object: Option<String>,
    /// The name shown and typed: a network's, a device's, an object's.
    pub name: String,
}

/// What a proposer gives.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    /// `api` in the assistant's tool: its `target` names a device.
    #[serde(alias = "api")]
    pub target: ApiTarget,
    /// The FMC's host (and port, where not 443); none for Meraki.
    /// `manager_host` in the assistant's tool.
    #[serde(default, alias = "manager_host")]
    pub host: Option<String>,
    /// The saved login the change is made with: a Meraki API key, an FMC's
    /// API login, a cloud-delivered FMC's API token (blank username).
    #[serde(alias = "credential_id")]
    pub credential_id: String,
    pub touches: Touches,
    pub title: String,
    /// Why, in a sentence or two.
    pub why: String,
    /// What was read that shows it, each a line.
    #[serde(default)]
    pub evidence: Vec<String>,
    #[serde(default)]
    pub settings: Vec<Setting>,
    pub steps: Vec<ApiStep>,
    #[serde(default)]
    pub expect: Vec<Expect>,
    /// The risk, in plain words.
    #[serde(default)]
    pub risk: String,
    /// What else the change reaches, in plain words.
    #[serde(default)]
    #[serde(alias = "blast_radius")]
    pub blast_radius: String,
    /// For an FMC: the devices the change is deployed to after it is made.
    #[serde(default)]
    #[serde(alias = "deploy_to")]
    pub deploy_to: Vec<DeployDevice>,
    /// The steps in the vendor's own interface, as an administrator would
    /// follow them (Dashboard menu path, FMC menu path).
    #[serde(default)]
    #[serde(alias = "manual_steps")]
    pub manual_steps: Vec<String>,
    /// How to undo it by hand.
    #[serde(default)]
    #[serde(alias = "undo_steps")]
    pub undo_steps: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ApiStatus {
    /// Waiting for the engineer: approve, download or deny.
    Pending,
    Denied,
    Running,
    /// Made, deployed where it deploys, and read back as expected.
    Verified,
    /// Something failed and nothing remains of it: the state before was
    /// put back, or nothing had been sent.
    Failed,
    /// Something failed after part of it was made, and the state before
    /// could not be put back whole.
    RollbackFailed,
    /// Put back on the engineer's Roll back.
    RolledBack,
    /// Corelens closed while it ran.
    Interrupted,
    /// Made, and deployed where it deploys, but the read-back could not be
    /// read: nobody knows yet whether it holds.
    Unverified,
    /// Made on an FMC and read back, but not deployed: the FMC listed no
    /// change waiting on the devices named, or none were named.
    NotDeployed,
}

impl ApiStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ApiStatus::Pending => "pending",
            ApiStatus::Denied => "denied",
            ApiStatus::Running => "running",
            ApiStatus::Verified => "verified",
            ApiStatus::Failed => "failed",
            ApiStatus::RollbackFailed => "rollbackFailed",
            ApiStatus::RolledBack => "rolledBack",
            ApiStatus::Interrupted => "interrupted",
            ApiStatus::Unverified => "unverified",
            ApiStatus::NotDeployed => "notDeployed",
        }
    }
}

/// One call made, as the record keeps it: no key, no token, and the body
/// through the gate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Exchange {
    pub at_ms: i64,
    /// `before`, `apply`, `deploy`, `verify`, `rollback`.
    pub phase: String,
    pub method: String,
    pub path: String,
    pub ok: bool,
    pub said: String,
}

/// A state read, kept through the gate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// The step it belongs to, from 0.
    pub step: usize,
    pub path: String,
    pub body: Value,
}

/// One value checked after the change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Verified {
    pub path: String,
    pub pointer: String,
    pub expected: Value,
    pub found: Value,
    pub ok: bool,
    /// The object could not be read: neither a match nor a mismatch.
    #[serde(default)]
    pub unread: bool,
}

/// How an FMC deployment went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Deployment {
    pub task: Option<String>,
    pub status: String,
    pub ok: bool,
    pub said: String,
    /// The FMC listed nothing waiting on the devices named, so nothing was
    /// requested.
    #[serde(default)]
    pub nothing_pending: bool,
}

/// A device an FMC change deploys to, as the FMC names it, before approval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeployCheck {
    pub id: String,
    /// The name the proposal shows.
    pub shown: String,
    /// The FMC's name for that id; none where the FMC has no such device.
    pub named: Option<String>,
    /// Whether the FMC lists the device as having changes waiting.
    pub listed: bool,
    /// What else waits on the device, policy by policy: a deployment
    /// sends it too.
    pub pending: Vec<String>,
    /// For an object a step changes rather than a device: that step, from
    /// 0. `id` is then its path and `named` the FMC's name for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<usize>,
}

impl DeployCheck {
    pub fn matches(&self) -> bool {
        self.named.as_deref().map(str::trim) == Some(self.shown.trim())
    }
}

/// A download of the proposal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    pub at_ms: i64,
    pub format: String,
}

/// An API change as the record keeps it and the page shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiChange {
    pub id: String,
    pub project_id: Option<String>,
    /// `mcp`, `chat`, `diagnose`, `operator`.
    pub source: String,
    pub proposer: String,
    pub created_ms: i64,
    pub proposal: Proposal,
    /// Whether the gate took something out of the proposal's bodies: the
    /// bodies as given are then kept in memory only, for the apply.
    #[serde(default)]
    pub touches_secret: bool,
    pub status: ApiStatus,
    #[serde(default)]
    pub decided_ms: Option<i64>,
    #[serde(default)]
    pub decided_by: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub downloads: Vec<Download>,
    #[serde(default)]
    pub before: Vec<Snapshot>,
    /// Whether the gate took something out of the state before: a rollback
    /// after Corelens restarted cannot then put it back.
    #[serde(default)]
    pub before_touches_secret: bool,
    #[serde(default)]
    pub after: Vec<Snapshot>,
    /// What each POST created, by step, for a rollback to delete.
    #[serde(default)]
    pub created: Vec<(usize, String)>,
    /// How many steps, from the first, a rollback must undo: those sent
    /// and answered, and a PUT or a DELETE sent without a clear answer. A
    /// rollback lowers it as it undoes them, last first.
    #[serde(default)]
    pub applied: usize,
    /// Steps sent without a clear answer: they may or may not have been
    /// made.
    #[serde(default)]
    pub uncertain: Vec<usize>,
    /// What a rollback cannot put back, each in plain words, known when the
    /// change is proposed.
    #[serde(default)]
    pub rollback_limits: Vec<String>,
    /// A rollback put the steps back but its deployment did not end well:
    /// Roll back again deploys.
    #[serde(default)]
    pub redeploy_pending: bool,
    #[serde(default)]
    pub exchanges: Vec<Exchange>,
    #[serde(default)]
    pub deployment: Option<Deployment>,
    #[serde(default)]
    pub verification: Vec<Verified>,
    #[serde(default)]
    pub rollback_deployment: Option<Deployment>,
    /// The fields whose secret the engineer types in the approval dialog,
    /// where the proposal put the slot in place of a value.
    #[serde(default)]
    pub secret_slots: Vec<SecretSlot>,
    pub updated_ms: i64,
}

/// A field of one step's body that waits for a secret the engineer types.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretSlot {
    /// The step, from 0.
    pub step: usize,
    /// Where the field is in the body, as a JSON pointer.
    pub pointer: String,
    /// The field as a person reads it: `radiusServers[0].secret`.
    pub field: String,
}

/// A secret typed for a [`SecretSlot`], as the approval dialog sends it:
/// moved into a zeroing string as it arrives, never serialised or printed.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SecretSlotValue {
    pub step: usize,
    pub pointer: String,
    pub value: String,
}

impl std::fmt::Debug for SecretSlotValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "SecretSlotValue {{ step: {}, pointer: {} }}",
            self.step, self.pointer
        )
    }
}

impl ApiChange {
    /// The name the engineer types to approve or roll back.
    pub fn confirm_name(&self) -> String {
        let t = &self.proposal.touches;
        if !t.name.trim().is_empty() {
            return t.name.trim().to_string();
        }
        [&t.object, &t.device, &t.network, &t.organization]
            .into_iter()
            .flatten()
            .find(|s| !s.trim().is_empty())
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| self.id.clone())
    }

    /// Whether the engineer may roll it back now.
    pub fn may_roll_back(&self) -> bool {
        matches!(
            self.status,
            ApiStatus::Verified
                | ApiStatus::RollbackFailed
                | ApiStatus::Interrupted
                | ApiStatus::Unverified
                | ApiStatus::NotDeployed
        ) && (self.applied > 0 || self.redeploy_pending)
    }
}
