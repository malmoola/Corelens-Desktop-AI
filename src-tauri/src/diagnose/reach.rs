//! How each device of a project is reached, for Diagnose and the
//! assistant's device tools.
//!
//! A device is read through the first of these that is set up for it:
//!
//! 1. its own saved login, or the project's (SSH, or telnet where the login
//!    says so);
//! 2. a manager that owns it: the FMC (on premises or cloud-delivered) for
//!    an FTD, the FortiGate for its FortiAPs and FortiSwitches, a Cisco
//!    wireless controller for its lightweight access points, the Meraki
//!    Dashboard for a Meraki device;
//! 3. SNMP with the project's saved SNMP credential: interface state,
//!    errors and discards, uptime, CPU and memory from the standard MIBs.
//!
//! Which manager owns a device comes from what discovery recorded on it
//! (`managedBy`, `discoveredVia`) and from what it is (vendor, model,
//! type). Nothing here opens a secret or contacts anything: it says which
//! ways exist and, when none does, what the engineer can set up.

use rusqlite::Connection;

use crate::db;
use crate::mcp::project::Device;

/// One way a device can be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Way {
    /// A command-line login: the device's own (`own`), or the project's.
    Login { own: bool },
    /// The FMC connections saved in Settings that may manage this FTD,
    /// by name. Which one does is known only once each is asked.
    Fmc { connections: Vec<String> },
    /// The FortiGate (a device of the project, with a login) whose
    /// wireless and switch controllers manage this FortiAP or FortiSwitch.
    FortiGate { name: String },
    /// The Cisco wireless controller (9800 or AireOS) of this lightweight
    /// access point, a device of the project with a login. `recorded` when
    /// discovery recorded it as this access point's controller; otherwise
    /// it is one of the project's controllers, asked whether it has it.
    WirelessController { name: String, recorded: bool },
    /// A device the Meraki Dashboard manages: it has no login. Diagnose
    /// reads it through the Dashboard API (`resolve` puts it in
    /// `Resolved.meraki`, read by `meraki::device_inputs`), never over SSH.
    Meraki,
    /// SNMP, with this saved credential of the project.
    Snmp { credential: String },
}

impl Way {
    /// The way in a few words, for a report and a tool's answer.
    pub fn words(&self) -> String {
        match self {
            Way::Login { own: true } => "its own saved login".into(),
            Way::Login { own: false } => "the project's saved login".into(),
            Way::Fmc { connections } => match connections.as_slice() {
                [one] => format!("the FMC {one}"),
                many => format!("the FMC that manages it (of {})", many.join(", ")),
            },
            Way::FortiGate { name } => format!("its FortiGate {name}"),
            Way::WirelessController {
                name,
                recorded: true,
            } => format!("its wireless controller {name}"),
            Way::WirelessController { name, .. } => {
                format!("the wireless controller {name}, if it has it")
            }
            Way::Meraki => "the Meraki Dashboard".into(),
            Way::Snmp { .. } => "SNMP with the project's SNMP credential".into(),
        }
    }
}

/// What a device is reached by, best first, and what could be set up
/// where a way is missing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reach {
    pub ways: Vec<Way>,
    /// Each way looked for and not available, in words: `an FMC (none is
    /// set up in Settings)`.
    pub missing: Vec<String>,
    /// What the engineer can do so that it can be read, as instructions.
    pub setup: Vec<String>,
}

impl Reach {
    pub fn has_login(&self) -> bool {
        self.ways.iter().any(|w| matches!(w, Way::Login { .. }))
    }

    /// The first way that is not a login: what is used when there is no
    /// login, or when the login does not get in.
    pub fn after_login(&self) -> Option<&Way> {
        self.ways.iter().find(|w| !matches!(w, Way::Login { .. }))
    }

    /// One line for a tool's answer: the ways in order, or why none.
    pub fn line(&self) -> String {
        if self.ways.is_empty() {
            format!(
                "no way is set up ({}). To read it: {}",
                self.missing.join("; "),
                self.setup.join("; ")
            )
        } else {
            let ways: Vec<String> = self.ways.iter().map(Way::words).collect();
            ways.join(", then ")
        }
    }

    /// Why a device could not be checked at all: what was tried (with why
    /// each did not get in, where one was), what is missing, and what to
    /// set up.
    pub fn not_checked(&self, label: &str, tried: &[String]) -> String {
        let mut s = format!("{label} could not be checked.");
        if !tried.is_empty() {
            let tried: Vec<&str> = tried.iter().map(|t| t.trim_end_matches('.')).collect();
            s.push_str(&format!(" Tried: {}.", tried.join("; ")));
        }
        if !self.missing.is_empty() {
            s.push_str(&format!(" Not available: {}.", self.missing.join("; ")));
        }
        if !self.setup.is_empty() {
            s.push_str(&format!(" To check it: {}.", self.setup.join("; ")));
        }
        s
    }
}

/// What a device is, as far as the ways in care.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Ftd,
    FortiAp,
    FortiSwitch,
    LightweightAp,
    Meraki,
    Other,
}

fn lower(d: &Device, keys: &[&str]) -> String {
    keys.iter()
        .map(|k| d.field(k).to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn kind_of(d: &Device) -> Kind {
    let what = lower(d, &["vendor", "model", "osVersion", "deviceType"]);
    let via = lower(d, &["discoveredVia", "managedBy"]);
    let model = d.field("model").to_ascii_lowercase();
    if crate::meraki_scope::looks_meraki(d) || via.contains("meraki") {
        return Kind::Meraki;
    }
    if what.contains("fortiap") || model.starts_with("fap") {
        return Kind::FortiAp;
    }
    if what.contains("fortiswitch") || model.starts_with("fs-") || model.starts_with("fsw") {
        return Kind::FortiSwitch;
    }
    if what.contains("firepower")
        || what.contains("threat defense")
        || what.contains("ftd")
        || model.starts_with("fpr")
        || via.contains("fmc")
    {
        return Kind::Ftd;
    }
    if d.field("deviceType") == "access-point"
        && (what.contains("cisco") || model.starts_with("air-") || model.starts_with("c91"))
    {
        return Kind::LightweightAp;
    }
    Kind::Other
}

fn is_fortigate(d: &Device) -> bool {
    let what = lower(d, &["vendor", "model", "osVersion"]);
    what.contains("fortigate")
        || d.field("model").to_ascii_lowercase().starts_with("fgt")
        || (what.contains("fortinet") && d.field("deviceType") == "firewall")
}

fn is_cisco_wlc(d: &Device) -> bool {
    let what = lower(d, &["vendor", "model", "osVersion"]);
    let vendor = d.field("vendor").to_ascii_lowercase();
    (d.field("deviceType") == "wireless-controller"
        && (vendor.is_empty() || vendor.contains("cisco")))
        || what.contains("9800")
        || what.contains("air-ct")
        || what.contains("aireos")
}

/// The device of the project that `managedBy` names, of the kind that
/// manages this one.
fn manager_of<'a>(all: &'a [Device], d: &Device, fits: fn(&Device) -> bool) -> Option<&'a Device> {
    named(all, d, d.field("managedBy"), fits).into_iter().next()
}

/// The project's devices the names in `names` (comma separated) resolve
/// to, of the kind that manages this one.
fn named<'a>(
    all: &'a [Device],
    d: &Device,
    names: &str,
    fits: fn(&Device) -> bool,
) -> Vec<&'a Device> {
    names
        .split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .filter_map(|n| crate::mcp::project::resolve(all, n).ok())
        .filter(|m| m.id != d.id && fits(m))
        .collect()
}

/// The Cisco wireless controllers that may manage this access point, the
/// likeliest first: the one discovery recorded as managing it
/// (`managedBy`, from the controller's own list of its access points),
/// then one named as how it was found (`discoveredVia`), then one whose
/// CDP, LLDP or access point table reported it (`seenBy` in its
/// evidence). When nothing names one, every Cisco wireless controller of
/// the project: which of them has it is learnt from each one's list of
/// access points when it is asked. Each with whether it was recorded.
fn controllers_of<'a>(all: &'a [Device], d: &Device) -> Vec<(&'a Device, bool)> {
    let mut out: Vec<&Device> = Vec::new();
    let seen_by: Vec<String> = d
        .data
        .get("evidence")
        .and_then(|e| e.as_object())
        .map(|e| {
            e.values()
                .filter_map(|v| v.get("seenBy").and_then(|s| s.as_str()))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let recorded = named(all, d, d.field("managedBy"), is_cisco_wlc)
        .into_iter()
        .chain(named(all, d, d.field("discoveredVia"), is_cisco_wlc))
        .chain(seen_by.iter().flat_map(|n| named(all, d, n, is_cisco_wlc)));
    for m in recorded {
        if !out.iter().any(|o| o.id == m.id) {
            out.push(m);
        }
    }
    if out.is_empty() {
        return all
            .iter()
            .filter(|m| m.id != d.id && is_cisco_wlc(m))
            .map(|m| (m, false))
            .collect();
    }
    out.into_iter().map(|m| (m, true)).collect()
}

/// What the resolver is given about the project: its logins by id and
/// kind, and the FMC connections saved in Settings.
pub struct Logins {
    /// `(id, kind)` of every login the project may use.
    pub saved: Vec<(String, String)>,
    pub fmcs: Vec<String>,
}

impl Logins {
    pub fn read(conn: &Connection, project_id: &str) -> Self {
        Logins {
            saved: db::list_credentials(conn, project_id)
                .unwrap_or_default()
                .into_iter()
                .map(|(id, _, kind, ..)| (id, kind))
                .collect(),
            fmcs: crate::managers::fmc_names(conn, project_id),
        }
    }

    fn own(&self, d: &Device) -> bool {
        let id = d.field("sshCredentialId");
        !id.is_empty() && self.saved.iter().any(|(i, k)| i == id && k == "ssh")
    }

    fn project(&self) -> bool {
        self.saved.iter().any(|(_, k)| k == "ssh")
    }

    fn login(&self, d: &Device) -> Option<Way> {
        if self.own(d) {
            Some(Way::Login { own: true })
        } else if self.project() {
            Some(Way::Login { own: false })
        } else {
            None
        }
    }

    fn snmp(&self) -> Option<String> {
        self.saved
            .iter()
            .find(|(_, k)| k == "snmp")
            .map(|(i, _)| i.clone())
    }
}

/// How `d` is reached, among the project's devices `all`.
pub fn of(logins: &Logins, all: &[Device], d: &Device) -> Reach {
    let mut r = Reach::default();
    let label = d.label();
    if kind_of(d) == Kind::Meraki {
        r.ways.push(Way::Meraki);
        return r;
    }
    match logins.login(d) {
        Some(w) => r.ways.push(w),
        None => {
            r.missing
                .push("a login (none is saved for it or for the project)".into());
            r.setup
                .push(format!("Save a login for {label}, or one for the project"));
        }
    }
    match kind_of(d) {
        Kind::Ftd => {
            if logins.fmcs.is_empty() {
                r.missing
                    .push("an FMC (none is set up in Settings > FMC and ISE)".into());
                r.setup.push(format!(
                    "Add the FMC that manages {label} under Settings > FMC and ISE"
                ));
            } else {
                r.ways.push(Way::Fmc {
                    connections: logins.fmcs.clone(),
                });
            }
        }
        Kind::FortiAp | Kind::FortiSwitch => match manager_of(all, d, is_fortigate) {
            Some(m) if logins.login(m).is_some() => r.ways.push(Way::FortiGate {
                name: m.label().to_string(),
            }),
            Some(m) => {
                r.missing.push(format!(
                    "its FortiGate {} (no login is saved for it)",
                    m.label()
                ));
                r.setup
                    .push(format!("Save a login for the FortiGate {}", m.label()));
            }
            None => {
                r.missing.push(
                    "its FortiGate (discovery has not recorded which FortiGate manages it)".into(),
                );
                r.setup.push(format!(
                    "Discover {label}'s FortiGate, or set the FortiGate it is managed by in its details"
                ));
            }
        },
        Kind::LightweightAp => {
            let controllers = controllers_of(all, d);
            if controllers.is_empty() {
                r.missing.push(
                    "its wireless controller (discovery has not recorded which one manages it, and the project has no Cisco wireless controller)"
                        .into(),
                );
                r.setup.push(format!(
                    "Discover {label}'s wireless controller, or set the controller it is managed by in its details"
                ));
            }
            for (m, recorded) in controllers {
                if logins.login(m).is_some() {
                    r.ways.push(Way::WirelessController {
                        name: m.label().to_string(),
                        recorded,
                    });
                } else {
                    r.missing.push(format!(
                        "{} {} (no login is saved for it)",
                        if recorded {
                            "its wireless controller"
                        } else {
                            "the wireless controller"
                        },
                        m.label()
                    ));
                    r.setup.push(format!(
                        "Save a login for the wireless controller {}",
                        m.label()
                    ));
                }
            }
        }
        Kind::Meraki => {}
        Kind::Other => {}
    }
    match logins.snmp() {
        Some(credential) => r.ways.push(Way::Snmp { credential }),
        None => {
            r.missing
                .push("SNMP (no SNMP credential is saved for the project)".into());
            r.setup
                .push("Save an SNMP credential for the project".into());
        }
    }
    // A way that is there needs no setup for what it covers: with a login
    // saved, the advice is only for when the login is refused.
    if !r.ways.is_empty() {
        r.setup.clear();
    }
    r
}

/// How the named device of the open project is reached.
pub fn of_named(conn: &Connection, project_id: &str, all: &[Device], d: &Device) -> Reach {
    of(&Logins::read(conn, project_id), all, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn dev(id: &str, data: serde_json::Value) -> Device {
        Device {
            id: id.into(),
            page: "p".into(),
            data,
            aliases: Vec::new(),
            drawings: Vec::new(),
        }
    }

    fn logins(saved: &[(&str, &str)], fmcs: &[&str]) -> Logins {
        Logins {
            saved: saved
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
            fmcs: fmcs.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn a_login_comes_first_and_snmp_last() {
        let sw = dev("n1", json!({ "label": "SW1", "sshCredentialId": "c1" }));
        let all = [sw.clone()];
        let r = of(&logins(&[("c1", "ssh"), ("s1", "snmp")], &[]), &all, &sw);
        assert_eq!(
            r.ways,
            [
                Way::Login { own: true },
                Way::Snmp {
                    credential: "s1".into()
                }
            ]
        );
        assert!(r.setup.is_empty());
        // A login id that is no longer saved is no login.
        let r = of(&logins(&[("s1", "snmp")], &[]), &all, &sw);
        assert_eq!(r.ways.len(), 1);
        assert!(!r.has_login());
    }

    #[test]
    fn a_managed_device_is_reached_through_its_manager() {
        let fgt = dev(
            "n1",
            json!({ "label": "FGT-1", "vendor": "Fortinet", "model": "FortiGate 60F", "deviceType": "firewall", "sshCredentialId": "c1" }),
        );
        let fap = dev(
            "n2",
            json!({ "label": "FAP-1", "vendor": "Fortinet", "model": "FortiAP 231F", "deviceType": "access-point", "managedBy": "FGT-1" }),
        );
        let ftd = dev(
            "n3",
            json!({ "label": "FTD-1", "vendor": "Cisco", "model": "Cisco Firepower 1120 Threat Defense" }),
        );
        let mr = dev("n4", json!({ "label": "AP-Lobby", "model": "MR46" }));
        let all = [fgt, fap.clone(), ftd.clone(), mr.clone()];
        let l = logins(&[("c1", "ssh")], &["Lab FMC"]);
        // The project's login is tried first; its FortiGate after it.
        assert_eq!(
            of(&l, &all, &fap).ways,
            [
                Way::Login { own: false },
                Way::FortiGate {
                    name: "FGT-1".into()
                }
            ]
        );
        assert_eq!(
            of(&l, &all, &ftd).after_login(),
            Some(&Way::Fmc {
                connections: vec!["Lab FMC".into()]
            })
        );
        assert_eq!(of(&l, &all, &mr).after_login(), Some(&Way::Meraki));
        // With no FMC saved, the FTD says what to set up.
        let none = logins(&[], &[]);
        let r = of(&none, &all, &ftd);
        assert!(r.ways.is_empty());
        let said = r.not_checked("FTD-1", &[]);
        for must in [
            "Add the FMC that manages FTD-1 under Settings > FMC and ISE",
            "Save an SNMP credential for the project",
            "Save a login for FTD-1",
        ] {
            assert!(said.contains(must), "{must}: {said}");
        }
        // A FortiAP whose FortiGate has no login says so.
        let r = of(&none, &all, &fap);
        assert!(
            r.setup
                .iter()
                .any(|s| s == "Save a login for the FortiGate FGT-1"),
            "{r:?}"
        );
    }
}
