//! Reading a device that is not asked over its own command line: through
//! the FortiGate that manages it, or over SNMP. Each answer is shaped into
//! the lines its playbook (`fortinet_fortiap`, `fortinet_fortiswitch`,
//! `snmp`) reads, and only what concerns the device being diagnosed is
//! kept: a FortiGate's list of every access point becomes this access
//! point's one line.
//!
//! Every read is one its playbook names. On the FortiGate that is a
//! command the read-only allowlist passes, checked again here before it is
//! sent; over SNMP it is a GET or a walk of a standard MIB, never a SET.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use corelens_diagnose::model::Output;
use corelens_diagnose::playbook::{Depth, Playbook};
use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::snmp::{SnmpAuth, Walked};
use corelens_discover::ssh::{connect_first_accepted, SshOptions};

use super::reach::Kind;
use super::session::{self, Collected, Planned};
use crate::commands::AppState;
use crate::mcp::show;

/// How long one SNMP request may take.
const SNMP_TIMEOUT: Duration = Duration::from_secs(5);
/// The most rows of one SNMP column read.
const SNMP_ROWS: usize = 2048;

/// What one device is asked in this stage, as `session::collect` takes it.
pub(crate) struct Asked<'a> {
    pub depth: Depth,
    pub asked_before: &'a BTreeSet<String>,
    pub budget: Option<usize>,
    pub only: Option<&'a BTreeSet<String>>,
    pub specialists: Option<&'a [String]>,
}

/// The playbook's commands for this stage, and those over the budget.
pub(super) fn planned(pb: &Playbook, a: &Asked<'_>) -> (Planned, Planned) {
    let lib = corelens_diagnose::Library::embedded();
    let narrowed = a
        .specialists
        .map(|ids| lib.commands_for_specialists(pb, ids));
    let plan = session::narrow(
        session::plan(pb, a.depth, None),
        a.asked_before,
        a.only,
        narrowed.as_ref(),
    );
    session::within_budget(plan, a.asked_before.len(), a.budget)
}

pub(super) fn over_budget(over: Planned, budget: Option<usize>) -> impl Iterator<Item = Output> {
    over.into_iter().map(move |(id, line)| Output {
        command_id: id,
        command: line,
        text: None,
        error: Some(format!(
            "not asked: over this run's budget of {} commands per device",
            budget.unwrap_or_default()
        )),
        at_ms: 0,
    })
}

pub(super) fn clean(v: &str) -> String {
    v.replace(['\t', '\n', '\r'], " ").trim().to_string()
}

/// Whether a name another device uses is one of this device's.
pub(super) fn same(names: &[String], v: &str) -> bool {
    let v = v.trim();
    !v.is_empty() && names.iter().any(|n| n.eq_ignore_ascii_case(v))
}

/// This access point's line, out of the controller's list of them; `None`
/// when the list holds no access point at all (the command was refused or
/// answered nothing a list is made of).
pub(crate) fn ap_line(names: &[String], out: &str) -> Option<String> {
    let aps = corelens_discover::fortigate_wifi::parse_wlac_wtp(out);
    if aps.is_empty() {
        return None;
    }
    let found = aps.iter().find(|ap| {
        same(names, &ap.name)
            || ap.serial.as_deref().is_some_and(|s| same(names, s))
            || ap.address.as_deref().is_some_and(|a| same(names, a))
    });
    Some(match found {
        Some(ap) => {
            let uplink = ap
                .uplink
                .as_ref()
                .map(|u| {
                    format!(
                        "{} {}",
                        u.short_name,
                        ap.uplink_port_id
                            .as_deref()
                            .or(ap.uplink_port_description.as_deref())
                            .unwrap_or_default()
                    )
                })
                .unwrap_or_default();
            let serving = ap.radios.iter().filter(|r| r.mode.contains("AP")).count();
            format!(
                "ap\tname={}\tserial={}\taddress={}\tstate={}\tversion={}\tuplink={}\tradios={serving}",
                clean(&ap.name),
                clean(ap.serial.as_deref().unwrap_or_default()),
                clean(ap.address.as_deref().unwrap_or_default()),
                if ap.connected { "connected" } else { "disconnected" },
                clean(ap.software_version.as_deref().unwrap_or_default()),
                clean(&uplink),
            )
        }
        None => format!(
            "ap\tname={}\tserial=\taddress=\tstate=not listed\tversion=\tuplink=\tradios=0",
            clean(names.first().map(String::as_str).unwrap_or_default())
        ),
    })
}

/// This switch's line, out of `execute switch-controller get-conn-status`:
/// the FortiLink interface, then `SWITCH-ID VERSION STATUS FLAG ADDRESS
/// JOIN-TIME`, the join time in words, the serial last where it is given.
/// `None` when the answer holds no such table.
pub(crate) fn switch_line(names: &[String], out: &str) -> Option<String> {
    let mut table = false;
    let mut rows: Vec<Vec<&str>> = Vec::new();
    for line in out.lines() {
        let t = line.trim();
        if t.starts_with("SWITCH-ID") {
            table = true;
            continue;
        }
        if !table {
            continue;
        }
        if t.is_empty() || t.starts_with("Flags:") {
            table = false;
            continue;
        }
        let w: Vec<&str> = t.split_whitespace().collect();
        if w.len() >= 3 {
            rows.push(w);
        }
    }
    if rows.is_empty() && !out.contains("SWITCH-ID") {
        return None;
    }
    let address = |w: &[&str]| {
        w.iter()
            .skip(3)
            .find(|x| x.parse::<std::net::Ipv4Addr>().is_ok())
            .map(|x| x.to_string())
            .unwrap_or_default()
    };
    let found = rows.iter().find(|w| {
        same(names, w[0]) || same(names, &address(w)) || w.len() > 4 && same(names, w[w.len() - 1])
    });
    Some(match found {
        Some(w) => {
            let serial = if w.len() > 4 && w[w.len() - 1].len() >= 10 {
                w[w.len() - 1]
            } else if w[0].len() >= 10 {
                w[0]
            } else {
                ""
            };
            format!(
                "switch\tname={}\tserial={}\taddress={}\tstatus={}\tstate={}\tversion={}",
                clean(w[0]),
                clean(serial),
                clean(&address(w)),
                clean(w[2]),
                if w[2].ends_with("/Up") { "up" } else { "down" },
                clean(w[1]),
            )
        }
        None => format!(
            "switch\tname={}\tserial=\taddress=\tstatus=\tstate=not listed\tversion=",
            clean(names.first().map(String::as_str).unwrap_or_default())
        ),
    })
}

/// Reads a FortiAP or a FortiSwitch through the FortiGate that manages it:
/// a session to the FortiGate with the FortiGate's login, the playbook's
/// commands typed there, each answer cut down to this device. `Err` says
/// why the FortiGate could not be asked.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn fortigate(
    state: &AppState,
    project_id: &str,
    // The port of a device nothing says another of.
    usual: u16,
    store: Arc<Mutex<HostKeyStore>>,
    names: &[String],
    kind: Kind,
    fortigate: &str,
    asked: &Asked<'_>,
    progress: &(dyn Fn(usize, usize, &str) + Send + Sync),
) -> Result<Collected, String> {
    let platform = match kind {
        Kind::FortiAp => "fortinet_fortiap",
        Kind::FortiSwitch => "fortinet_fortiswitch",
        _ => return Err("it is not a device a FortiGate manages".into()),
    };
    let lib = corelens_diagnose::Library::embedded();
    let pb = lib
        .playbook(platform)
        .ok_or_else(|| format!("Corelens has no diagnose playbook for {platform}"))?;
    let crate::mcp::Prepared {
        address,
        port,
        chain,
        ..
    } = crate::mcp::login_for(state, project_id, fortigate, usual)?;
    let label = names.first().cloned().unwrap_or_default();
    for (id, _) in chain.iter().take(1) {
        crate::vault_commands::note_use(
            state,
            Some(project_id),
            id,
            &format!("Diagnose: {label} read through its FortiGate"),
            &crate::device_port::place(&address, port),
        );
    }
    let logins: Vec<_> = chain.iter().map(|(_, c)| c.clone()).collect();
    let (plan, over) = planned(pb, asked);
    let options = SshOptions {
        port,
        connect_timeout: session::CONNECT,
        command_timeout: session::COMMAND,
        ..SshOptions::default()
    };
    progress(0, 0, &format!("logging in to {fortigate}"));
    let (mut s, _) = connect_first_accepted(&address, &logins, options, store, None)
        .await
        .map_err(|e| {
            format!(
                "its FortiGate {fortigate}: {}",
                show::explain(&address, port, &e)
            )
        })?;
    let total = plan.len();
    let mut outputs = Vec::new();
    for (i, (id, line)) in plan.into_iter().enumerate() {
        progress(i, total, &line);
        let answer = match show::precheck(&line) {
            Err(why) => Err(why),
            Ok(()) => s
                .run(&line)
                .await
                .map_err(|e| show::explain(&address, port, &e)),
        };
        let at_ms = super::now_ms();
        let shaped = answer.and_then(|raw| {
            let raw = raw.replace("\r\n", "\n");
            let one = match kind {
                Kind::FortiAp => ap_line(names, &raw),
                _ => switch_line(names, &raw),
            };
            one.ok_or_else(|| format!("{fortigate} answered `{line}` with no list of the devices it manages; a FortiGate gives the list to a super_admin profile only"))
        });
        let (text, error) = match shaped {
            Ok(t) => (Some(t), None),
            Err(e) => (None, Some(e)),
        };
        let answered = text.is_some();
        outputs.push(Output {
            command_id: id,
            command: line,
            text,
            error,
            at_ms: if answered { at_ms } else { 0 },
        });
    }
    outputs.extend(over_budget(over, asked.budget));
    progress(total, total, "done");
    s.close().await;
    Ok(Collected {
        platform: platform.into(),
        outputs,
        unreachable: None,
        class: String::new(),
        via: Some(format!("its FortiGate {fortigate}")),
    })
}

/// The port SNMP is asked on: 161, or in a test the agent's own.
fn snmp_port(address: &str) -> u16 {
    #[cfg(test)]
    if let Some(p) = SNMP_PORTS.lock().ok().and_then(|m| m.get(address).copied()) {
        return p;
    }
    let _ = address;
    161
}

/// Where a test's SNMP agent listens, by address.
#[cfg(test)]
pub(crate) static SNMP_PORTS: Mutex<std::collections::BTreeMap<String, u16>> =
    Mutex::new(std::collections::BTreeMap::new());

fn uptime_words(ticks: u64) -> (String, u64) {
    let secs = ticks / 100;
    let (d, h, m, s) = (secs / 86_400, secs / 3_600 % 24, secs / 60 % 60, secs % 60);
    (format!("{d} days, {h}:{m:02}:{s:02}"), secs / 60)
}

fn text_of(v: &Walked) -> String {
    match v {
        Walked::Octets(b) => String::from_utf8_lossy(b).trim().to_string(),
        Walked::Int(n) => n.to_string(),
        Walked::Ip(a) => std::net::Ipv4Addr::from(*a).to_string(),
        Walked::Other => String::new(),
    }
}

fn int_of(v: &Walked) -> Option<i64> {
    match v {
        Walked::Int(n) => Some(*n),
        _ => None,
    }
}

/// IF-MIB's status values in words.
fn status(n: Option<i64>) -> &'static str {
    match n {
        Some(1) => "up",
        Some(2) => "down",
        Some(3) => "testing",
        Some(5) => "dormant",
        Some(6) => "notPresent",
        Some(7) => "lowerLayerDown",
        _ => "unknown",
    }
}

async fn column(
    address: &str,
    port: u16,
    auth: &SnmpAuth,
    oid: &[u64],
) -> Result<std::collections::BTreeMap<String, Walked>, String> {
    corelens_discover::snmp::walk_table(address, port, auth, SNMP_TIMEOUT, oid, SNMP_ROWS)
        .await
        .map(|rows| rows.into_iter().collect())
        .map_err(|e| e.for_a_log())
}

/// One SNMP read of the playbook, as its lines.
async fn snmp_read(id: &str, address: &str, port: u16, auth: &SnmpAuth) -> Result<String, String> {
    const IF: [u64; 9] = [1, 3, 6, 1, 2, 1, 2, 2, 1];
    const IFX: [u64; 10] = [1, 3, 6, 1, 2, 1, 31, 1, 1, 1];
    const HR_CPU: [u64; 11] = [1, 3, 6, 1, 2, 1, 25, 3, 3, 1, 2];
    const HR_STORAGE: [u64; 10] = [1, 3, 6, 1, 2, 1, 25, 2, 3, 1];
    let col = |base: &[u64], n: u64| {
        let mut o = base.to_vec();
        o.push(n);
        o
    };
    match id {
        "system" => {
            let who = corelens_discover::snmp::identify(address, port, auth, SNMP_TIMEOUT)
                .await
                .map_err(|e| e.for_a_log())?;
            let (uptime, minutes) = match who.uptime_ticks {
                Some(t) => uptime_words(t),
                None => return Err("the agent did not give sysUpTime".into()),
            };
            Ok(format!(
                "system\tname={}\tdescr={}\tuptime={uptime}\tuptime_minutes={minutes}",
                clean(who.name.as_deref().unwrap_or_default()),
                clean(who.description.as_deref().unwrap_or_default()),
            ))
        }
        "interfaces" => {
            let descr = column(address, port, auth, &col(&IF, 2)).await?;
            let admin = column(address, port, auth, &col(&IF, 7)).await?;
            let oper = column(address, port, auth, &col(&IF, 8)).await?;
            let in_disc = column(address, port, auth, &col(&IF, 13))
                .await
                .unwrap_or_default();
            let in_err = column(address, port, auth, &col(&IF, 14))
                .await
                .unwrap_or_default();
            let out_disc = column(address, port, auth, &col(&IF, 19))
                .await
                .unwrap_or_default();
            let out_err = column(address, port, auth, &col(&IF, 20))
                .await
                .unwrap_or_default();
            let names = column(address, port, auth, &col(&IFX, 1))
                .await
                .unwrap_or_default();
            let alias = column(address, port, auth, &col(&IFX, 18))
                .await
                .unwrap_or_default();
            let mut indexes: Vec<&String> = descr.keys().collect();
            indexes.sort_by_key(|i| i.parse::<u64>().unwrap_or(u64::MAX));
            let n = |m: &std::collections::BTreeMap<String, Walked>, i: &String| {
                m.get(i)
                    .and_then(int_of)
                    .map(|v| v.to_string())
                    .unwrap_or_default()
            };
            Ok(indexes
                .into_iter()
                .map(|i| {
                    let port = names
                        .get(i)
                        .map(text_of)
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| descr.get(i).map(text_of).unwrap_or_default());
                    format!(
                        "interface\tport={}\tdescription={}\tadmin={}\toper={}\tin_errors={}\tout_errors={}\tin_discards={}\tout_discards={}",
                        clean(&port),
                        clean(&alias.get(i).map(text_of).unwrap_or_default()),
                        status(admin.get(i).and_then(int_of)),
                        status(oper.get(i).and_then(int_of)),
                        n(&in_err, i),
                        n(&out_err, i),
                        n(&in_disc, i),
                        n(&out_disc, i),
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "cpu" => {
            let load = column(address, port, auth, &HR_CPU).await?;
            Ok(load
                .iter()
                .filter_map(|(i, v)| {
                    int_of(v).map(|l| format!("cpu\tprocessor={}\tload={l}", clean(i)))
                })
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "memory" => {
            let descr = column(address, port, auth, &col(&HR_STORAGE, 3)).await?;
            let size = column(address, port, auth, &col(&HR_STORAGE, 5)).await?;
            let used = column(address, port, auth, &col(&HR_STORAGE, 6)).await?;
            Ok(descr
                .iter()
                .filter(|(_, d)| {
                    let d = text_of(d).to_ascii_lowercase();
                    d.contains("physical memory") || d == "ram" || d.contains("real memory")
                })
                .filter_map(|(i, d)| {
                    let (u, s) = (used.get(i).and_then(int_of)?, size.get(i).and_then(int_of)?);
                    Some(format!(
                        "memory\tname={}\tused={u}\tsize={s}",
                        clean(&text_of(d))
                    ))
                })
                .collect::<Vec<_>>()
                .join("\n"))
        }
        other => Err(format!("{other} is not an SNMP read this build makes")),
    }
}

/// Reads a device over SNMP with the project's SNMP credential. `Err` says
/// why the agent could not be asked at all.
pub(crate) async fn snmp(
    state: &AppState,
    project_id: &str,
    address: &str,
    credential: &str,
    asked: &Asked<'_>,
    progress: &(dyn Fn(usize, usize, &str) + Send + Sync),
) -> Result<Collected, String> {
    let lib = corelens_diagnose::Library::embedded();
    let pb = lib
        .playbook("snmp")
        .ok_or("Corelens has no diagnose playbook for SNMP")?;
    let auth = crate::vault_commands::snmp_credentials(state, credential)
        .map_err(|e| format!("SNMP: the project's SNMP credential could not be opened ({e})"))?;
    crate::vault_commands::note_use(
        state,
        Some(project_id),
        credential,
        "Diagnose: SNMP reads",
        address,
    );
    let port = snmp_port(address);
    let (plan, over) = planned(pb, asked);
    let total = plan.len();
    let mut outputs = Vec::new();
    for (i, (id, line)) in plan.into_iter().enumerate() {
        progress(i, total, &line);
        let got = snmp_read(&id, address, port, &auth).await;
        // Nothing at all from the system group: the agent is not there
        // for this credential, and nothing else would come either.
        if id == "system" {
            if let Err(e) = &got {
                return Err(format!("SNMP: {e}"));
            }
        }
        let at_ms = if got.is_ok() { super::now_ms() } else { 0 };
        let (text, error) = match got {
            Ok(t) => (Some(t), None),
            Err(e) => (None, Some(e)),
        };
        outputs.push(Output {
            command_id: id,
            command: line,
            text,
            error,
            at_ms,
        });
    }
    outputs.extend(over_budget(over, asked.budget));
    progress(total, total, "done");
    Ok(Collected {
        platform: "snmp".into(),
        outputs,
        unreachable: None,
        class: String::new(),
        via: Some("SNMP".into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const WTP: &str = include_str!(
        "../../../crates/corelens-discover/fixtures/fortigate_site/diagnose_wireless_controller_wlac_c_wtp.txt"
    );

    #[test]
    fn an_access_point_s_line_is_its_own_out_of_the_controller_s_list() {
        let names = vec!["LAB-AP-LOBBY".to_string()];
        let line = ap_line(&names, WTP).unwrap();
        assert!(line.starts_with("ap\tname=LAB-AP-LOBBY\tserial=FP231FFAKE00001\taddress=192.0.2.41\tstate=connected"), "{line}");
        // By its address too, and an AP the list lacks is said to be missing.
        assert!(ap_line(&["192.0.2.41".to_string()], WTP)
            .unwrap()
            .contains("name=LAB-AP-LOBBY"));
        let gone = ap_line(&["FAP-NOT-HERE".to_string()], WTP).unwrap();
        assert!(gone.contains("state=not listed"), "{gone}");
        // A refusal lists nothing: no line, rather than "not listed".
        assert_eq!(ap_line(&names, "Command fail. Return code -37\n"), None);
    }

    #[test]
    fn a_switch_s_line_is_its_own_out_of_the_managed_switch_list() {
        let out = "FortiLink interface : fortilink\nSWITCH-ID         VERSION           STATUS         FLAG   ADDRESS              JOIN-TIME            SERIAL\nS124FFAKE000001   v7.4.3            Authorized/Up   -     192.0.2.51          Mon Nov 23 21:06:18 2026    S124FFAKE000001\nS124FFAKE000002   v7.4.3            Authorized/Down -     192.0.2.52          N/A    S124FFAKE000002\n\nFlags: C=config sync\n";
        let up = switch_line(&["S124FFAKE000001".into()], out).unwrap();
        assert!(
            up.contains("state=up") && up.contains("address=192.0.2.51"),
            "{up}"
        );
        let down = switch_line(&["FSW-2".into(), "192.0.2.52".into()], out).unwrap();
        assert!(
            down.contains("state=down") && down.contains("status=Authorized/Down"),
            "{down}"
        );
        assert!(switch_line(&["FSW-9".into()], out)
            .unwrap()
            .contains("state=not listed"));
        assert_eq!(switch_line(&["FSW-1".into()], "Command fail.\n"), None);
    }
}
