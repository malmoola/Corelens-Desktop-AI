//! Reading a Cisco lightweight access point through the wireless
//! controller that manages it: a Catalyst 9800 (IOS-XE) or an AireOS
//! controller. The access point has no command line of its own to log in
//! to; the controller answers for it.
//!
//! A session to the controller with the controller's own login (AireOS
//! asks for it again in its shell, which the session answers), then the
//! playbook's commands (`cisco_9800_ap` or `cisco_aireos_ap`): first the
//! controller's list of its access points, which says whether this one has
//! joined and what the controller calls it, then the reads about that one
//! access point with its name filled in. Each answer is cut down to this
//! access point and shaped into the lines its playbook reads.
//!
//! Every command is one its playbook names, a read the allowlist passes,
//! checked again here before it is sent. The name filled in is the one the
//! controller printed, and only when it is made of the characters an
//! access point's name may have: anything a command line could act on
//! (a space, a pipe, a quote, a `;`) keeps the command from being sent.
//!
//! The readers are built from Cisco's command references, not from a
//! controller (see each one's comment): the Catalyst 9800 Series Wireless
//! Controller Command Reference (Cisco IOS XE 17.x) and the Cisco Wireless
//! Controller Command Reference (AireOS 8.x).

use std::sync::{Arc, Mutex};

use corelens_diagnose::model::Output;
use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::{connect_first_accepted_answering_shell_login, SshOptions};

use super::session::{self, Collected};
use super::through::{clean, over_budget, planned, same, Asked};
use crate::commands::AppState;
use crate::mcp::show;

/// The playbook of an access point read through a Catalyst 9800.
pub(crate) const CONTROLLER_9800: &str = "cisco_9800_ap";
/// The playbook of an access point read through an AireOS controller.
pub(crate) const CONTROLLER_AIREOS: &str = "cisco_aireos_ap";

/// The longest access point name either controller takes.
const AP_NAME_MAX: usize = 32;

/// Whether `name`, an access point's name as its controller printed it,
/// may be typed into a command: one to 32 letters, digits, `-`, `_` and
/// `.`, starting with a letter or a digit. Anything else (a space, a
/// quote, `|`, `;`, `{`, a control character) could end the argument and
/// start something else, so it is refused rather than quoted.
pub(crate) fn ap_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= AP_NAME_MAX
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// A MAC address as its twelve hex digits, lower case, however it is
/// written (`00a7.42e8.4011`, `00:a7:42:e8:40:11`); `None` when it is not one.
fn mac_digits(v: &str) -> Option<String> {
    let d: String = v
        .chars()
        .filter(|c| !matches!(c, '.' | ':' | '-'))
        .collect::<String>()
        .to_ascii_lowercase();
    (d.len() == 12 && d.chars().all(|c| c.is_ascii_hexdigit())).then_some(d)
}

/// Whether one of the names a device is known by is this MAC address.
fn same_mac(names: &[String], v: &str) -> bool {
    mac_digits(v).is_some_and(|m| names.iter().any(|n| mac_digits(n).as_deref() == Some(&m)))
}

/// The command that lists a controller's access points, on both kinds.
const LIST: &str = "show ap summary";

/// One access point's row of the controller's list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    pub name: String,
    pub model: String,
    pub mac: String,
    pub address: String,
    /// The 9800's `State` column (`Registered`); AireOS lists only access
    /// points that have joined and has no such column, so `Registered`.
    pub state: String,
    /// AireOS's `Clients` column, where the release prints it.
    pub clients: String,
}

fn is_address(v: &str) -> bool {
    v.parse::<std::net::IpAddr>().is_ok()
}

/// The controller's list of access points, `show ap summary`, and the row
/// of the one known by one of `names` (its name, address or MAC). `None`
/// when the answer holds no list at all (refused, or not this command's
/// answer); `Some(None)` when the list does not hold it.
///
/// The list's heading row starts `AP Name` on both: on a 9800 `AP Name
/// Slots AP Model Ethernet MAC Radio MAC ... IP Address State`, the
/// columns after the model in one of two orders by release; on AireOS
/// `AP Name Slots AP Model Ethernet MAC Location ... IP Address Clients`,
/// some releases without the address. Rows are read by their words, not
/// by column positions, which the 9800 does not keep under its headings:
/// the name first, the slots, the model, the first MAC, the first address,
/// and after it the state (9800) or the client count (AireOS).
pub(crate) fn summary_row(names: &[String], raw: &str) -> Option<Option<Row>> {
    let mut lines = raw.lines();
    let header = lines
        .by_ref()
        .find(|l| l.trim_start().starts_with("AP Name"))?;
    let has_state = header.split_whitespace().any(|w| w == "State");
    let has_clients = header.split_whitespace().any(|w| w == "Clients");
    let mut rows = Vec::new();
    for line in lines {
        let w: Vec<&str> = line.split_whitespace().collect();
        if w.is_empty() || w[0].starts_with("---") {
            continue;
        }
        if w.len() < 4 || !w[1].chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let mac = w[3..]
            .iter()
            .find(|x| mac_digits(x).is_some())
            .map(|x| x.to_string())
            .unwrap_or_default();
        let at = w[3..].iter().position(|x| is_address(x)).map(|i| i + 3);
        let after = at.and_then(|i| w.get(i + 1)).copied().unwrap_or_default();
        rows.push(Row {
            name: w[0].to_string(),
            model: w[2].to_string(),
            mac,
            address: at.map(|i| w[i].to_string()).unwrap_or_default(),
            state: if has_state {
                after.to_string()
            } else {
                "Registered".into()
            },
            clients: if has_clients && after.chars().all(|c| c.is_ascii_digit()) {
                after.to_string()
            } else {
                String::new()
            },
        });
    }
    Some(
        rows.into_iter()
            .find(|r| same(names, &r.name) || same(names, &r.address) || same_mac(names, &r.mac)),
    )
}

/// The access point's line of the list, as the playbook reads it.
pub(crate) fn summary_line(names: &[String], row: Option<&Row>) -> String {
    match row {
        Some(r) => format!(
            "ap\tname={}\tmodel={}\tmac={}\taddress={}\tstate={}\tclients={}",
            clean(&r.name),
            clean(&r.model),
            clean(&r.mac),
            clean(&r.address),
            clean(&r.state.to_ascii_lowercase()),
            clean(&r.clients),
        ),
        None => format!(
            "ap\tname={}\tmodel=\tmac=\taddress=\tstate=not listed\tclients=",
            clean(names.first().map(String::as_str).unwrap_or_default())
        ),
    }
}

/// One `label : value` (9800) or `label....... value` (AireOS) line, as
/// `(label, value)`: whichever of a colon or a run of dots comes first
/// ends the label, so a value with a colon in it (a time, a MAC) stays
/// whole. A line with neither is a section's heading, `(heading, "")`.
fn pair(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    if t.is_empty() || t.starts_with("---") || t.starts_with("===") {
        return None;
    }
    let colon = t.find(':');
    let dots = t.find("..");
    let cut = match (colon, dots) {
        (Some(c), Some(d)) => c.min(d),
        (Some(c), None) => c,
        (None, Some(d)) => d,
        (None, None) => return Some((t.to_string(), String::new())),
    };
    let label = t[..cut].trim().trim_end_matches('.').trim().to_string();
    let value = t[cut..].trim_start_matches(['.', ':']).trim().to_string();
    Some((label, value))
}

/// The answer's `label: value` lines under their section, all lower case
/// but the value: `("load information", "channel utilization", "1 %")`.
fn sections(raw: &str) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let mut section = String::new();
    for line in raw.lines() {
        let Some((label, value)) = pair(line) else {
            continue;
        };
        let label = label.to_ascii_lowercase();
        if value.is_empty() && !line.contains(':') && !line.contains("..") {
            section = label;
            continue;
        }
        out.push((section.clone(), label, value));
    }
    out
}

fn value_of<'a>(f: &'a [(String, String, String)], labels: &[&str]) -> &'a str {
    labels
        .iter()
        .find_map(|l| {
            f.iter()
                .find(|(_, k, _)| k == l)
                .map(|(_, _, v)| v.as_str())
        })
        .unwrap_or_default()
}

fn value_in<'a>(f: &'a [(String, String, String)], section: &str, label: &str) -> &'a str {
    f.iter()
        .find(|(s, k, _)| s == section && k == label)
        .map(|(_, _, v)| v.as_str())
        .unwrap_or_default()
}

/// The first whole number in a value: `1 %` and `12 clients` read 1 and 12.
fn number(v: &str) -> String {
    let n: String = v
        .trim_start_matches(|c: char| !c.is_ascii_digit() && c != '-')
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    if n.chars().any(|c| c.is_ascii_digit()) {
        n
    } else {
        String::new()
    }
}

/// A state as one word, lower case: AireOS's `ADMIN_ENABLED` and the
/// 9800's `Enabled` are both `enabled`; `REGISTERED` is `registered`.
fn state_word(v: &str) -> String {
    v.trim()
        .trim_start_matches("ADMIN_")
        .to_ascii_lowercase()
        .replace([' ', '_'], "-")
}

/// The answer to `show ap name <ap> config general` (9800) or `show ap
/// config general <ap>` (AireOS) as one line: the access point's
/// administrative and operational state, its mode, how long it has been up
/// and how long joined to this controller. `None` when the answer has
/// neither state (refused, or another command's answer).
pub(crate) fn general_line(raw: &str) -> Option<String> {
    let f = sections(raw);
    let admin = value_of(&f, &["administrative state"]);
    let oper = value_of(&f, &["operation state"]);
    if admin.is_empty() && oper.is_empty() {
        return None;
    }
    Some(format!(
        "general\tname={}\tadmin={}\toper={}\tmode={}\tmodel={}\tserial={}\tuptime={}\tjoined_for={}\tjoined_at={}\treboot_reason={}",
        clean(value_of(&f, &["cisco ap name", "ap name"])),
        clean(&state_word(admin)),
        clean(&state_word(oper)),
        clean(value_of(&f, &["ap mode"])),
        clean(value_of(&f, &["ap model"])),
        clean(value_of(&f, &["ap serial number"])),
        clean(value_of(&f, &["ap up time"])),
        clean(value_of(&f, &["ap capwap up time", "ap lwapp up time"])),
        clean(value_of(&f, &["join date and time"])),
        clean(value_of(&f, &["last reboot reason", "reset reason"])),
    ))
}

/// The answer to `show ap name <ap> auto-rf dot11 {5ghz|24ghz}` (9800) or
/// `show ap auto-rf {802.11a|802.11b} <ap>` (AireOS) as one line: what
/// Radio Resource Management measured on that radio. The noise,
/// interference, load and coverage profiles are RRM's own verdict against
/// its thresholds (`PASSED`, `FAILED`); the load's channel utilisation and
/// attached clients are the radio's own. `None` when there is no load
/// section (refused, or the access point has no such radio).
pub(crate) fn rf_line(raw: &str, band: &str) -> Option<String> {
    let f = sections(raw);
    let utilisation = value_in(&f, "load information", "channel utilization");
    let profile = |section: &str, label: &str| state_word(value_in(&f, section, label));
    if utilisation.is_empty() && profile("load information", "load profile").is_empty() {
        return None;
    }
    // The busiest channel the interference scan heard, and the loudest
    // noise floor: evidence beside RRM's verdicts.
    let busiest = f
        .iter()
        .filter(|(s, k, _)| s == "interference information" && k.starts_with("channel "))
        .filter_map(|(_, _, v)| v.split('@').nth(1).map(number))
        .filter_map(|n| n.parse::<i64>().ok())
        .max()
        .map(|n| n.to_string())
        .unwrap_or_default();
    let loudest = f
        .iter()
        .filter(|(s, k, _)| s == "noise information" && k.starts_with("channel "))
        .filter_map(|(_, _, v)| number(v).parse::<i64>().ok())
        .max()
        .map(|n| n.to_string())
        .unwrap_or_default();
    Some(format!(
        "radio\tband={band}\tchannel_utilization={}\trx_utilization={}\ttx_utilization={}\tclients={}\tload_profile={}\tnoise_profile={}\tinterference_profile={}\tcoverage_profile={}\tloudest_noise_dbm={loudest}\tbusiest_interference_pct={busiest}",
        number(utilisation),
        number(value_in(&f, "load information", "receive utilization")),
        number(value_in(&f, "load information", "transmit utilization")),
        number(value_in(&f, "load information", "attached clients")),
        profile("load information", "load profile"),
        profile("noise information", "noise profile"),
        profile("interference information", "interference profile"),
        profile("coverage information", "coverage profile"),
    ))
}

/// One answer, by its playbook command id, cut down to the access point
/// named `ap` and shaped into the lines its playbook reads.
fn shape(id: &str, raw: &str, ap: &str) -> Option<String> {
    match id {
        "general" => general_line(raw),
        "rf_5ghz" => rf_line(raw, "5 GHz"),
        "rf_24ghz" => rf_line(raw, "2.4 GHz"),
        "radio_5ghz" => radio_lines(raw, ap, "5 GHz"),
        "radio_24ghz" => radio_lines(raw, ap, "2.4 GHz"),
        _ => None,
    }
}

/// The access point's radios of one band, out of the controller's list of
/// every access point's radios: `show ap dot11 {5ghz|24ghz} summary` on a
/// 9800 (`AP Name  Mac Address  Slot  Admin State  Oper State  ...`, the
/// columns after the states in an order that changes by release) and
/// `show advanced 802.11{a|b} summary` on AireOS (`AP Name  MAC Address
/// Admin State  Operation State  Channel  TxPower`). Rows are read by their
/// words: the name, the MAC, the slot where there is a `Slot` column, then
/// the administrative and the operational state. One line per radio (an
/// access point can have two radios in one band); a radio not in the list
/// is one line saying so. `None` when the answer holds no such table.
pub(crate) fn radio_lines(raw: &str, ap: &str, band: &str) -> Option<String> {
    let mut lines = raw.lines();
    let header = lines
        .by_ref()
        .find(|l| l.trim_start().starts_with("AP Name") && l.contains("Admin"))?;
    let slotted = header.split_whitespace().any(|w| w == "Slot");
    let mut out = Vec::new();
    for line in lines {
        let w: Vec<&str> = line.split_whitespace().collect();
        if w.len() < 4 || !w[0].eq_ignore_ascii_case(ap) || mac_digits(w[1]).is_none() {
            continue;
        }
        let (slot, at) = if slotted { (w[2], 3) } else { ("", 2) };
        let (Some(admin), Some(oper)) = (w.get(at), w.get(at + 1)) else {
            continue;
        };
        out.push(format!(
            "radio\tband={band}\tslot={}\tadmin={}\toper={}",
            clean(slot),
            clean(&state_word(admin)),
            clean(&state_word(oper)),
        ));
    }
    if out.is_empty() {
        out.push(format!(
            "radio\tband={band}\tslot=\tadmin=not listed\toper=not listed"
        ));
    }
    Some(out.join("\n"))
}

/// Reads a lightweight access point through its Cisco wireless
/// controller: a session to the controller with the controller's login,
/// its list of access points read for this one, then the playbook's reads
/// about it with its name on the controller filled in. `recorded` when
/// discovery recorded this controller as the access point's: then an
/// access point it does not list is a finding (it has not joined);
/// otherwise the controller is one of the project's, asked whether it has
/// it, and one that does not is `Err`, so the next is asked. `Err` says why
/// the controller could not be asked.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn controller(
    state: &AppState,
    project_id: &str,
    // The port of a device nothing says another of.
    usual: u16,
    store: Arc<Mutex<HostKeyStore>>,
    names: &[String],
    controller: &str,
    recorded: bool,
    asked: &Asked<'_>,
    progress: &(dyn Fn(usize, usize, &str) + Send + Sync),
) -> Result<Collected, String> {
    let crate::mcp::Prepared {
        address,
        port,
        chain,
        ..
    } = crate::mcp::login_for(state, project_id, controller, usual)?;
    let label = names.first().cloned().unwrap_or_default();
    for (id, _) in chain.iter().take(1) {
        crate::vault_commands::note_use(
            state,
            Some(project_id),
            id,
            &format!("Diagnose: {label} read through its wireless controller"),
            &crate::device_port::place(&address, port),
        );
    }
    let logins: Vec<_> = chain.iter().map(|(_, c)| c.clone()).collect();
    let options = SshOptions {
        port,
        connect_timeout: session::CONNECT,
        command_timeout: session::COMMAND,
        ..SshOptions::default()
    };
    progress(0, 0, &format!("logging in to {controller}"));
    let (mut s, _) =
        connect_first_accepted_answering_shell_login(&address, &logins, options, store)
            .await
            .map_err(|e| {
                format!(
                    "its wireless controller {controller}: {}",
                    show::explain(&address, port, &e)
                )
            })?;
    // AireOS draws its name in round brackets, `(Cisco Controller) >`; a
    // 9800 draws an IOS-XE prompt.
    let aireos = s.prompt.text.trim_start().starts_with('(');
    let platform = if aireos {
        CONTROLLER_AIREOS
    } else {
        CONTROLLER_9800
    };
    let lib = corelens_diagnose::Library::embedded();
    let Some(pb) = lib.playbook(platform) else {
        s.close().await;
        return Err(format!("Corelens has no diagnose playbook for {platform}"));
    };
    let (plan, over) = planned(pb, asked);
    let total = plan.len() + 1;

    // The controller's list of its access points: whether this one has
    // joined, and the name the controller knows it by.
    progress(0, total, LIST);
    let listed = match show::precheck(LIST) {
        Err(why) => Err(why),
        Ok(()) => s
            .run(LIST)
            .await
            .map_err(|e| show::explain(&address, port, &e)),
    };
    let list_ms = super::now_ms();
    let listed = match listed {
        Ok(raw) => raw.replace("\r\n", "\n"),
        Err(e) => {
            s.close().await;
            return Err(format!(
                "its wireless controller {controller}: `{LIST}`: {e}"
            ));
        }
    };
    let Some(found) = summary_row(names, &listed) else {
        s.close().await;
        return Err(format!(
            "its wireless controller {controller} answered `{LIST}` with no list of access points"
        ));
    };
    if found.is_none() && !recorded {
        s.close().await;
        return Err(format!(
            "the wireless controller {controller} does not list {label} among its access points"
        ));
    }
    let ap_name = found.as_ref().map(|r| r.name.clone());
    let mut outputs = Vec::new();
    for (i, (id, line)) in plan.into_iter().enumerate() {
        progress(i + 1, total, &line);
        let (text, error, at_ms) = if line == LIST {
            (Some(summary_line(names, found.as_ref())), None, list_ms)
        } else {
            let filled = match &ap_name {
                None => Err(format!("not asked: {controller} does not list this access point")),
                Some(n) if !ap_name_ok(n) => Err(format!(
                    "not asked: the access point's name on {controller}, `{}`, has characters other than letters, digits, `-`, `_` and `.`, which a command line could take as more than a name",
                    show::shown(n)
                )),
                Some(n) => Ok(line.replace("{ap}", n)),
            };
            match filled {
                Err(e) => (None, Some(e), 0),
                Ok(typed) if asked.asked_before.contains(&typed) => continue,
                Ok(typed) => {
                    let answer = match show::precheck(&typed) {
                        Err(why) => Err(why),
                        Ok(()) => s
                            .run(&typed)
                            .await
                            .map_err(|e| show::explain(&address, port, &e)),
                    };
                    let at = super::now_ms();
                    let shaped = answer.and_then(|raw| {
                        let raw = raw.replace("\r\n", "\n");
                        shape(&id, &raw, ap_name.as_deref().unwrap_or_default()).ok_or_else(|| {
                            format!(
                                "{controller} answered `{typed}` with nothing Corelens reads: {}",
                                first_line(&raw)
                            )
                        })
                    });
                    outputs.push(match shaped {
                        Ok(t) => Output {
                            command_id: id,
                            command: typed,
                            text: Some(t),
                            error: None,
                            at_ms: at,
                        },
                        Err(e) => Output {
                            command_id: id,
                            command: typed,
                            text: None,
                            error: Some(e),
                            at_ms: 0,
                        },
                    });
                    continue;
                }
            }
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
    s.close().await;
    Ok(Collected {
        platform: platform.into(),
        outputs,
        unreachable: None,
        class: String::new(),
        via: Some(format!("its wireless controller {controller}")),
    })
}

/// The first line of an answer that was not read, for saying what came.
fn first_line(raw: &str) -> String {
    let l = raw
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("nothing");
    show::shown(&l.chars().take(120).collect::<String>())
}

/// Controller answers written as Cisco's command references lay them out
/// (see each command's reader), with invented names and addresses: what
/// the tests' fake controllers answer.
#[cfg(test)]
pub(crate) mod samples {
    /// A 9800's list in the layout of IOS XE 17.9 and later.
    pub const SUMMARY_9800: &str = "Number of APs: 2

CC = Country Code
RD = Regulatory Domain

AP Name                          Slots AP Model             Ethernet MAC   Radio MAC      CC   RD   IP Address                                State        Location
---------------------------------------------------------------------------------------------------------------------------------------------------------------------
LAB-AP-1                         2     C9120AXI-B           0000.5e00.5301 0000.5e00.5311 US   -B   127.0.0.82                               Registered   default location
LAB-AP-2                         2     C9120AXI-B           0000.5e00.5302 0000.5e00.5312 US   -B   192.0.2.62                               Registered   default location
";

    pub const GENERAL_9800: &str = "Cisco AP Name   : LAB-AP-1
=================================================

Cisco AP Identifier                             : 0000.5e00.5311
Country Code                                    : US  - United States
MAC Address                                     : 0000.5e00.5301
IP Address Configuration                        : DHCP
IP Address                                      : 127.0.0.82
Administrative State                            : Enabled
Operation State                                 : Registered
AP Mode                                         : Local
AP Submode                                      : Not Configured
Number of Slots                                 : 2
AP Model                                        : C9120AXI-B
AP Serial Number                                : FAKEAPSERIAL01
AP Up Time                                      : 2 hours 3 minutes 4 seconds
AP CAPWAP Up Time                               : 1 hour 58 minutes 40 seconds
Join Date and Time                              : 12/01/2026 04:48:56
Join Taken Time                                 : 4 minutes 24 seconds
";

    pub const RF_5_9800: &str = "Number of Slots                                   : 2
AP Name                                           : LAB-AP-1
MAC Address                                       : 0000.5e00.5311
  Slot ID                                         : 1
  Radio Type                                      : 802.11ax - 5 GHz
  Subband Type                                    : All
  Noise Information
    Noise Profile                                 : Passed
    Channel  36                                   :  -95 dBm
    Channel  40                                   :  -93 dBm
  Interference Information
    Interference Profile                          : Failed
    Channel  36                                   :  -52 dBm @ 63% busy
    Channel  40                                   : -128 dBm @  0% busy
  Load Information
    Load Profile                                : Failed
    Receive Utilization                         : 30%
    Transmit Utilization                        : 41%
    Channel Utilization                         : 86%
    Attached Clients                            : 12 clients
  Coverage Information
    Coverage Profile                            : Passed
    Failed Clients                              : 0 clients
  Channel Assignment Information via DCA
    Current Channel Average Energy                :  -88 dBm
    Last Channel Change Time                      : 12/01/2026 04:50:12
";

    pub const RF_24_9800: &str = "Number of Slots                                   : 2
AP Name                                           : LAB-AP-1
  Slot ID                                         : 0
  Radio Type                                      : 802.11n - 2.4 GHz
  Noise Information
    Noise Profile                                 : Passed
    Channel   1                                   :  -91 dBm
  Interference Information
    Interference Profile                          : Passed
    Channel   1                                   :  -80 dBm @  4% busy
  Load Information
    Load Profile                                : Passed
    Receive Utilization                         : 2%
    Transmit Utilization                        : 3%
    Channel Utilization                         : 11%
    Attached Clients                            : 3 clients
  Coverage Information
    Coverage Profile                            : Passed
    Failed Clients                              : 0 clients
";

    pub const RADIO_5_9800: &str = "AP Name             Mac Address       Slot    Admin State  Oper State  Channel    Width    Txpwr
--------------------------------------------------------------------------------------------------------
LAB-AP-1            0000.5e00.5311     1       Enabled      Up          (36)*      40       1(*)
LAB-AP-2            0000.5e00.5312     1       Enabled      Up          (44)*      40       1(*)
";

    pub const RADIO_24_9800: &str = "AP Name             Mac Address       Slot    Admin State  Oper State  Channel    Width    Txpwr
--------------------------------------------------------------------------------------------------------
LAB-AP-1            0000.5e00.5311     0       Disabled     Down        (1)*       20       1(*)
LAB-AP-2            0000.5e00.5312     0       Enabled      Up          (6)*       20       1(*)
";

    pub const SUMMARY_AIREOS: &str = "Number of APs.................................... 2

Global AP User Name.............................. Not Configured
Global AP Dot1x User Name........................ Not Configured

AP Name             Slots  AP Model              Ethernet MAC       Location          Country  IP Address       Clients
------------------  -----  --------------------  -----------------  ----------------  -------  ---------------  -------
LAB-AP-1             2     AIR-AP2802I-B-K9      00:00:5e:00:53:01  default location  US       127.0.0.82       57
LAB-AP-2             2     AIR-AP2802I-B-K9      00:00:5e:00:53:02  default location  US       192.0.2.62       4
";

    pub const GENERAL_AIREOS: &str = "Cisco AP Identifier.............................. 7
Cisco AP Name.................................... LAB-AP-1
MAC Address...................................... 00:00:5e:00:53:01
IP Address Configuration......................... DHCP
IP Address....................................... 127.0.0.82
Administrative State ............................ ADMIN_ENABLED
Operation State ................................. REGISTERED
AP Mode ......................................... Local
S/W  Version .................................... 8.10.190.0
Number Of Slots.................................. 2
AP Model......................................... AIR-AP2802I-B-K9
AP Serial Number................................. FAKEAPSERIAL02
AP Up Time....................................... 15 days, 16 h 19 m 57 s
AP LWAPP Up Time................................. 0 days, 00 h 04 m 56 s
Join Date and Time............................... Tue Dec  1 04:48:56 2026
Join Taken Time.................................. 0 days, 00 h 01 m 11 s
";

    pub const RF_A_AIREOS: &str = "Number Of Slots.................................. 2
AP Name.......................................... LAB-AP-1
MAC Address...................................... 00:00:5e:00:53:01
  Radio Type..................................... RADIO_TYPE_80211ac-5
  Noise Information
     Noise Profile................................ FAILED
     Channel 36...................................  -70 dBm
     Channel 40...................................  -88 dBm
  Interference Information
     Interference Profile......................... PASSED
     Channel 36...................................  -66 dBm @  1% busy
  Load Information
     Load Profile................................. FAILED
     Receive Utilization.......................... 10%
     Transmit Utilization......................... 12%
     Channel Utilization.......................... 48%
     Attached Clients............................. 57 clients
  Coverage Information
     Coverage Profile............................. PASSED
     Failed Clients............................... 0 clients
";

    pub const RF_B_AIREOS: &str = "Number Of Slots.................................. 2
AP Name.......................................... LAB-AP-1
  Radio Type..................................... RADIO_TYPE_80211n-2.4
  Noise Information
     Noise Profile................................ PASSED
     Channel 1....................................  -90 dBm
  Interference Information
     Interference Profile......................... PASSED
     Channel 1....................................  -80 dBm @  3% busy
  Load Information
     Load Profile................................. PASSED
     Receive Utilization.......................... 1%
     Transmit Utilization......................... 2%
     Channel Utilization.......................... 9%
     Attached Clients............................. 0 clients
  Coverage Information
     Coverage Profile............................. PASSED
     Failed Clients............................... 0 clients
";

    pub const RADIO_A_AIREOS: &str =
        "AP Name      MAC Address        Admin State  Operation State   Channel  TxPower
------------ ------------------ ------------ ----------------- -------  --------
LAB-AP-1     00:00:5e:00:53:01    ENABLED          DOWN           36       1( )
LAB-AP-2     00:00:5e:00:53:02    ENABLED          UP             44*      1(*)
";

    pub const RADIO_B_AIREOS: &str =
        "AP Name      MAC Address        Admin State  Operation State   Channel  TxPower
------------ ------------------ ------------ ----------------- -------  --------
LAB-AP-1     00:00:5e:00:53:01    ENABLED          UP             1*       1(*)
LAB-AP-2     00:00:5e:00:53:02    ENABLED          UP             6*       1(*)
";
}

#[cfg(test)]
mod tests {
    use super::samples::*;
    use super::*;

    #[test]
    fn a_9800_s_answers_become_the_playbook_s_lines() {
        let g = general_line(GENERAL_9800).unwrap();
        assert!(g.starts_with("general\tname=LAB-AP-1\tadmin=enabled\toper=registered\tmode=Local\tmodel=C9120AXI-B\tserial=FAKEAPSERIAL01\tuptime=2 hours 3 minutes 4 seconds\tjoined_for=1 hour 58 minutes 40 seconds\tjoined_at=12/01/2026 04:48:56"), "{g}");
        let rf = rf_line(RF_5_9800, "5 GHz").unwrap();
        assert_eq!(rf, "radio\tband=5 GHz\tchannel_utilization=86\trx_utilization=30\ttx_utilization=41\tclients=12\tload_profile=failed\tnoise_profile=passed\tinterference_profile=failed\tcoverage_profile=passed\tloudest_noise_dbm=-93\tbusiest_interference_pct=63");
        let radios = radio_lines(RADIO_24_9800, "LAB-AP-1", "2.4 GHz").unwrap();
        assert_eq!(
            radios,
            "radio\tband=2.4 GHz\tslot=0\tadmin=disabled\toper=down"
        );
        // A radio the list lacks says so; a refusal is no table at all.
        assert!(radio_lines(RADIO_5_9800, "LAB-AP-9", "5 GHz")
            .unwrap()
            .contains("admin=not listed"));
        assert_eq!(
            radio_lines(
                "% Invalid input detected at '^' marker.\n",
                "LAB-AP-1",
                "5 GHz"
            ),
            None
        );
        assert_eq!(
            general_line("% Invalid input detected at '^' marker.\n"),
            None
        );
        assert_eq!(
            rf_line("% Invalid input detected at '^' marker.\n", "5 GHz"),
            None
        );
    }

    #[test]
    fn an_aireos_controller_s_answers_become_the_same_lines() {
        let g = general_line(GENERAL_AIREOS).unwrap();
        assert!(
            g.contains("\tadmin=enabled\toper=registered\tmode=Local\t"),
            "{g}"
        );
        assert!(
            g.contains("\tuptime=15 days, 16 h 19 m 57 s\tjoined_for=0 days, 00 h 04 m 56 s\t"),
            "{g}"
        );
        let rf = rf_line(RF_A_AIREOS, "5 GHz").unwrap();
        assert!(
            rf.contains("\tchannel_utilization=48\t")
                && rf.contains("\tclients=57\t")
                && rf.contains("\tnoise_profile=failed\t")
                && rf.contains("\tloudest_noise_dbm=-70\t"),
            "{rf}"
        );
        let radios = radio_lines(RADIO_A_AIREOS, "LAB-AP-1", "5 GHz").unwrap();
        assert_eq!(radios, "radio\tband=5 GHz\tslot=\tadmin=enabled\toper=down");
        let row = summary_row(&names(&["LAB-AP-1"]), SUMMARY_AIREOS)
            .unwrap()
            .unwrap();
        assert_eq!(
            (row.clients.as_str(), row.address.as_str()),
            ("57", "127.0.0.82")
        );
        let row = summary_row(&names(&["0000.5e00.5302"]), SUMMARY_9800)
            .unwrap()
            .unwrap();
        assert_eq!(row.name, "LAB-AP-2");
    }

    /// Every line the readers make is one the playbooks' patterns read.
    #[test]
    fn the_playbooks_read_every_line_the_readers_make() {
        let lib = corelens_diagnose::Library::embedded();
        for (platform, answers) in [
            (
                CONTROLLER_9800,
                [
                    GENERAL_9800,
                    RF_5_9800,
                    RF_24_9800,
                    RADIO_5_9800,
                    RADIO_24_9800,
                ],
            ),
            (
                CONTROLLER_AIREOS,
                [
                    GENERAL_AIREOS,
                    RF_A_AIREOS,
                    RF_B_AIREOS,
                    RADIO_A_AIREOS,
                    RADIO_B_AIREOS,
                ],
            ),
        ] {
            let pb = lib.playbook(platform).unwrap();
            for (id, raw) in [
                "general",
                "rf_5ghz",
                "rf_24ghz",
                "radio_5ghz",
                "radio_24ghz",
            ]
            .iter()
            .zip(answers)
            {
                let line = shape(id, raw, "LAB-AP-1").unwrap();
                let c = pb.command(id).unwrap();
                let corelens_diagnose::playbook::Parser::Lines { lines } = &c.parser else {
                    panic!("{platform} {id}: not a lines parser");
                };
                let re = regex::Regex::new(&lines.pattern).unwrap();
                for l in line.lines() {
                    assert!(re.is_match(l), "{platform} {id}: {l:?}");
                }
            }
            let summary = pb.command("summary").unwrap();
            let corelens_diagnose::playbook::Parser::Lines { lines } = &summary.parser else {
                panic!("summary");
            };
            let re = regex::Regex::new(&lines.pattern).unwrap();
            let row = summary_row(&names(&["LAB-AP-1"]), SUMMARY_9800).unwrap();
            assert!(re.is_match(&summary_line(&names(&["LAB-AP-1"]), row.as_ref())));
            assert!(re.is_match(&summary_line(&names(&["LAB-AP-1"]), None)));
        }
    }

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// The ntc-templates captures of `show ap summary`: a 9800 in both of
    /// its layouts and an AireOS controller.
    const IOS_SUMMARY: &str = include_str!(
        "../../../resources/templates/tests/cisco_ios/show_ap_summary/cisco_ios_show_ap_summary2.raw"
    );
    const AIREOS_SUMMARY: &str = include_str!(
        "../../../resources/templates/tests/cisco_wlc_ssh/show_ap_summary/cisco_wlc_ssh_show_ap_summary.raw"
    );
    const C9800_SUMMARY: &str = include_str!(
        "../../../resources/templates/tests/cisco_wlc_ssh/show_ap_summary/cisco_wlc_ssh_show_ap_summary_C9800.raw"
    );

    #[test]
    fn an_access_point_s_row_is_found_by_its_name_address_or_mac() {
        let r = summary_row(&names(&["ICT02"]), IOS_SUMMARY)
            .unwrap()
            .unwrap();
        assert_eq!(
            (r.model.as_str(), r.address.as_str(), r.state.as_str()),
            ("AIR-CAP2702I-E-K9", "5.5.5.5", "Registered")
        );
        let r = summary_row(&names(&["11.11.11.11"]), C9800_SUMMARY)
            .unwrap()
            .unwrap();
        assert_eq!(
            (r.name.as_str(), r.state.as_str()),
            ("CISCO-WAP01", "Registered")
        );
        // By the MAC however it is written.
        let r = summary_row(&names(&["00:a7:42:f2:86:22"]), C9800_SUMMARY)
            .unwrap()
            .unwrap();
        assert_eq!(r.name, "CISCO-WAP02");
        // AireOS: no state column, a client count after the address.
        let r = summary_row(&names(&["2700-Server"]), AIREOS_SUMMARY)
            .unwrap()
            .unwrap();
        assert_eq!(
            (r.address.as_str(), r.clients.as_str(), r.state.as_str()),
            ("172.25.81.221", "0", "Registered")
        );
        // Listed nowhere, and no list at all, are told apart.
        assert_eq!(
            summary_row(&names(&["AP-ELSEWHERE"]), IOS_SUMMARY),
            Some(None)
        );
        assert_eq!(
            summary_row(
                &names(&["ICT02"]),
                "% Invalid input detected at '^' marker.\n"
            ),
            None
        );
        assert!(summary_line(&names(&["AP-ELSEWHERE"]), None).contains("state=not listed"));
    }

    #[test]
    fn only_a_plain_access_point_name_is_typed_into_a_command() {
        for ok in [
            "AP-1",
            "CISCO-WAP01",
            "ap_lobby.2",
            "2700-Server",
            corelens_diagnose::playbook::AP_SAMPLE,
        ] {
            assert!(ap_name_ok(ok), "{ok}");
        }
        for bad in [
            "",
            "AP 1",
            "AP-1;reload",
            "AP-1 | redirect flash:x",
            "AP\"1",
            "AP'1",
            "AP-1\nreload",
            "-AP",
            "{ap}",
            "AP$(x)",
            "AP-NAME-THAT-IS-LONGER-THAN-THIRTY-TWO",
        ] {
            assert!(!ap_name_ok(bad), "{bad:?}");
        }
    }
}
