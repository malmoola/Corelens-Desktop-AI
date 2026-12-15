//! FortiOS: FortiSwitch and FortiGate.
//!
//! These answer SSH and then reject every IOS command with a parse error, so a
//! crawl that only speaks IOS logs in, learns the hostname from the prompt and
//! nothing else. They are common enough in the networks this app is for that
//! "we got in and found out nothing" is not good enough.
//!
//! The fixtures below are verbatim output from a FortiSwitch 224E on
//! 7.6.1, captured with `examples/try_commands.rs`. Guessing this from
//! documentation is how a parser ends up working on nothing real.

use crate::types::{DeviceAddress, DeviceClass, Neighbor, Protocol};

/// Whether output is a FortiOS rejection rather than a real answer.
///
/// The point of asking is to decide whether to try the FortiOS command set,
/// so it errs towards saying no: a false positive costs a wasted round trip,
/// a false negative costs the whole device.
pub fn rejected_command(output: &str) -> bool {
    let l = output.to_ascii_lowercase();
    l.contains("command parse error")
        || l.contains("command fail. return code")
        // What a least-privilege account gets for a `diagnose` it may
        // not run. Confirmed on a FortiGate-60F: `diagnose user-device-store
        // device memory list` and `diagnose switch-controller switch-info
        // mac-table` both answer "Unknown action 0" and nothing else. Without
        // this the crawl cannot tell "no endpoints here" from "this account
        // may not ask", and quietly reports the first.
        || l.contains("unknown action")
}

/// Identity from `get system status`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SystemStatus {
    pub hostname: Option<String>,
    /// "FortiSwitch-224E", the part a classifier can use.
    pub model: Option<String>,
    /// The whole version line, for display.
    pub version: Option<String>,
    pub serial: Option<String>,
    /// Whether the device keeps its configuration in virtual domains, so the
    /// crawler knows it has to enter one before asking about a network.
    pub vdoms_enabled: bool,
}

fn value_after(line: &str, label: &str) -> Option<String> {
    let (name, value) = line.split_once(':')?;
    if !name.trim().eq_ignore_ascii_case(label) {
        return None;
    }
    let v = value.trim();
    (!v.is_empty()).then(|| v.to_string())
}

pub fn parse_system_status(out: &str) -> SystemStatus {
    let mut s = SystemStatus::default();
    for line in out.lines() {
        if let Some(v) = value_after(line, "Hostname") {
            s.hostname = Some(v);
        } else if let Some(v) = value_after(line, "Serial-Number") {
            s.serial = Some(v);
        } else if let Some(v) = value_after(line, "Virtual domain configuration") {
            s.vdoms_enabled = parse_vdom_mode(&v);
        } else if let Some(v) = value_after(line, "Version") {
            // "FortiSwitch-224E v7.6.1,build1047,241217 (GA)" — the model is
            // the first word, and it is what identifies the platform.
            s.model = v.split_whitespace().next().map(str::to_string);
            s.version = Some(v);
        }
    }
    s
}

/// Addresses from `get system interface`.
///
/// Unconfigured DHCP interfaces report 0.0.0.0 and are skipped: an address
/// that routes nowhere is worse than no address, because the crawler would
/// try to reach the device on it.
pub fn parse_system_interface(out: &str) -> Vec<DeviceAddress> {
    let mut found = Vec::new();
    for line in out.lines() {
        let t = line.trim();
        if !t.starts_with("name:") {
            continue;
        }
        let name = t
            .split_whitespace()
            .nth(1)
            .filter(|n| !n.is_empty())
            .map(str::to_string);
        let Some(rest) = t.split("ip:").nth(1) else {
            continue;
        };
        let Some(ip) = rest.split_whitespace().next() else {
            continue;
        };
        if ip == "0.0.0.0" || ip.parse::<std::net::Ipv4Addr>().is_err() {
            continue;
        }
        let lower = name.as_deref().unwrap_or("").to_ascii_lowercase();
        found.push(DeviceAddress {
            ip: ip.to_string(),
            interface: name,
            is_management: lower.contains("mgmt") || lower.contains("internal"),
        });
    }
    found
}

/// Neighbours from `get switch lldp neighbors-summary`.
///
/// A fixed-width table. Ports with nothing attached fill every column with a
/// single dash, which is most of the table on a real switch.
pub fn parse_lldp_summary(out: &str) -> Vec<Neighbor> {
    let mut header: Option<Vec<(usize, String)>> = None;
    let mut neighbors = Vec::new();

    for line in out.lines() {
        let t = line.trim_end();
        if header.is_none() {
            if t.contains("Portname") && t.contains("Device-name") {
                // Column starts, so the fields can be cut by position: the
                // values contain spaces and splitting on whitespace merges
                // them into the wrong columns.
                let mut cols = Vec::new();
                for name in [
                    "Portname",
                    "Status",
                    "Device-name",
                    "TTL",
                    "Capability",
                    "MED-type",
                    "Port-ID",
                ] {
                    if let Some(at) = t.find(name) {
                        cols.push((at, name.to_string()));
                    }
                }
                cols.sort_by_key(|c| c.0);
                header = Some(cols);
            }
            continue;
        }
        let cols = header.as_ref().unwrap();
        if t.trim().is_empty() || t.trim_start().starts_with('_') {
            continue;
        }

        let cut = |name: &str| -> String {
            let Some(i) = cols.iter().position(|c| c.1 == name) else {
                return String::new();
            };
            let start = cols[i].0;
            let end = cols.get(i + 1).map(|c| c.0).unwrap_or(t.len());
            t.get(start..end.min(t.len()))
                .unwrap_or("")
                .trim()
                .to_string()
        };

        let port = cut("Portname");
        let name = cut("Device-name");
        if port.is_empty() || name.is_empty() || name == "-" {
            continue;
        }
        let capabilities: Vec<String> = cut("Capability")
            .split(',')
            .map(str::trim)
            .filter(|c| !c.is_empty() && *c != "-")
            .map(str::to_string)
            .collect();
        let remote = cut("Port-ID");

        neighbors.push(Neighbor {
            // FortiOS and LLDP do not advertise one.
            serial: None,
            device_id: name.clone(),
            short_name: name.split('.').next().unwrap_or(&name).to_string(),
            addresses: Vec::new(),
            local_interface: Some(port),
            remote_interface: (!remote.is_empty() && remote != "-").then_some(remote),
            platform: None,
            capabilities: capabilities.clone(),
            version: None,
            // Single letters here, not words: R:Router, B:Bridge, W:WLAN
            // Access Point, T:Telephone.
            class: class_from_codes(&capabilities),
            discovered_by: Protocol::Lldp,
            chassis_id: None,
            peer_mac: None,
            address_source: None,
            vendor: None,
        });
    }
    neighbors
}

/// The summary is the list; the detail fills it in. Merged on the local
/// port, which is the one thing both forms always agree on — a summary row
/// with no detail keeps exactly what it had, and a neighbour the detail saw
/// and the summary did not is still a neighbour.
pub fn merge_lldp(mut summary: Vec<Neighbor>, detail: Vec<Neighbor>) -> Vec<Neighbor> {
    for d in detail {
        let Some(port) = d.local_interface.as_deref() else {
            continue;
        };
        match summary
            .iter_mut()
            .find(|n| n.local_interface.as_deref() == Some(port))
        {
            Some(n) => {
                if n.chassis_id.is_none() {
                    n.chassis_id = d.chassis_id;
                }
                if n.addresses.is_empty() {
                    n.addresses = d.addresses;
                }
                if n.version.is_none() {
                    n.version = d.version;
                }
                if n.remote_interface.is_none() {
                    n.remote_interface = d.remote_interface;
                }
                // And what it is. The summary knows only capability
                // codes; the detail also has the system description, and a
                // neighbour left Unknown is one the crawl never logs into.
                if n.class == DeviceClass::Unknown {
                    n.class = d.class;
                }
                if n.capabilities.is_empty() {
                    n.capabilities = d.capabilities;
                }
                if n.platform.is_none() {
                    n.platform = d.platform;
                }
            }
            None => summary.push(d),
        }
    }
    summary
}

/// Neighbours from `get switch lldp neighbors-detail`.
///
/// The summary table gives the link and little else. This form gives what the
/// summary cannot: the neighbour's **chassis MAC** and its **management
/// address**, which are the two keys that let a crawled neighbour be joined to
/// a host a sweep already drew. Without them a neighbour that is not
/// reachable by name stays a separate node beside the one it actually is.
///
/// The shape, from a real FortiSwitch 224E:
///
/// ```text
/// _______________________________________________________________
/// Neighbor learned on port port24 by LLDP protocol
/// Chassis ID: cc:7f:75:00:00:01 (mac)
/// System Name: CORE-SW.example.internal
/// System Description:
/// Cisco IOS Software, C2960CX Software ...
/// System Capabilities: BR
/// Management IP Address: 192.0.2.7
/// Port ID: Gi0/9 (ifname)
/// ```
///
/// Blocks are separated by the underscore rule, and the fields are
/// `Label: value` except the description, which runs on to the next label.
pub fn parse_lldp_detail(out: &str) -> Vec<Neighbor> {
    let mut found = Vec::new();
    // Each block starts with this line; the row of underscores before it ends
    // up harmlessly at the tail of the previous block.
    for block in out.split("Neighbor learned on").skip(1) {
        // `Neighbor learned on port port24 by LLDP protocol`
        let local = block
            .split_whitespace()
            .nth(1)
            .filter(|p| !p.is_empty())
            .map(str::to_string);

        let field = |label: &str| -> Option<String> {
            block.lines().find_map(|l| {
                let t = l.trim();
                let rest = t.strip_prefix(label)?.strip_prefix(':')?;
                let v = rest.trim();
                (!v.is_empty()).then(|| v.to_string())
            })
        };

        let Some(name) = field("System Name") else {
            continue;
        };
        // `cc:7f:75:00:00:01 (mac)` — the parenthesised subtype is not part of
        // the identifier.
        let chassis = field("Chassis ID")
            .and_then(|v| crate::arp::normalise_mac(v.split_whitespace().next().unwrap_or("")));
        let management =
            field("Management IP Address").filter(|ip| ip.parse::<std::net::Ipv4Addr>().is_ok());
        let capabilities: Vec<String> = field("Enabled Capabilities")
            .or_else(|| field("System Capabilities"))
            .map(|c| {
                c.chars()
                    .filter(|c| c.is_ascii_alphabetic())
                    .map(|c| c.to_string())
                    .collect()
            })
            .unwrap_or_default();
        // `Gi0/9 (ifname)` — same shape as the chassis id.
        let remote =
            field("Port ID").map(|v| v.split_whitespace().next().unwrap_or("").to_string());
        // The description runs on for several lines; the first is the useful
        // one and the rest is a copyright notice.
        let version = block
            .lines()
            .skip_while(|l| l.trim() != "System Description:")
            .nth(1)
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.contains(':'))
            .map(str::to_string);

        let described = crate::classify::classify(None, &[], version.as_deref());
        found.push(Neighbor {
            serial: None,
            device_id: name.clone(),
            short_name: name.split('.').next().unwrap_or(&name).to_string(),
            addresses: management
                .clone()
                .map(|ip| {
                    vec![DeviceAddress {
                        ip,
                        interface: None,
                        is_management: true,
                    }]
                })
                .unwrap_or_default(),
            local_interface: local,
            remote_interface: remote.filter(|r| !r.is_empty()),
            platform: None,
            capabilities: capabilities.clone(),
            version,
            // The codes decide when there are any; when there are
            // none, the description does — the way `lldp::parse_lldp_detail`
            // has always done it. Codes alone left a switch that advertised
            // none as Unknown, and a crawl does not log into Unknown.
            class: match class_from_codes(&capabilities) {
                DeviceClass::Unknown => described,
                known => known,
            },
            discovered_by: Protocol::Lldp,
            chassis_id: chassis,
            peer_mac: None,
            address_source: None,
            vendor: None,
        });
    }
    found
}

/// FortiOS abbreviates capabilities to single letters, which the shared
/// classifier does not know.
fn class_from_codes(codes: &[String]) -> DeviceClass {
    let has = |c: &str| codes.iter().any(|x| x.eq_ignore_ascii_case(c));
    // Bridging wins over routing: a switch that also routes is still a switch
    // on a diagram.
    if has("B") {
        DeviceClass::Switch
    } else if has("W") {
        DeviceClass::AccessPoint
    } else if has("T") {
        DeviceClass::Phone
    } else if has("R") {
        DeviceClass::Router
    } else {
        DeviceClass::Unknown
    }
}

#[cfg(test)]
mod tests {
    /// Verbatim from a FortiSwitch 224E, with the address, hostname and
    /// chassis MAC replaced. The trailing TLVs are trimmed.
    const DETAIL: &str = r#"
Capability codes:
        R:Router, B:Bridge, T:Telephone, C:DOCSIS Cable Device

_______________________________________________________________
Neighbor learned on port port24 by LLDP protocol
Last change 1182448 seconds ago
Last packet received 29 seconds ago

Chassis ID: cc:7f:75:00:00:01 (mac)
System Name: CORE-SW.example.internal
System Description:
Cisco IOS Software, C2960CX Software (C2960CX-UNIVERSALK9-M), Version 15.2(7)E, RELEASE SOFTWARE (fc3)
Technical Support: http://www.cisco.com/techsupport

Time To Live: 120 seconds
System Capabilities: BR
Enabled Capabilities: BR
Management IP Address: 192.0.2.7
Management IP Interface Subtype: unknown, Index: 0

Port ID: Gi0/9 (ifname)
Port description: GigabitEthernet0/9
IEEE802.1, Port VLAN ID: 1
"#;

    /// A neighbour whose capability lines carry no codes was Unknown
    /// through a FortiSwitch — and an Unknown neighbour is not logged into —
    /// where the same neighbour through a Cisco is classified from its system
    /// description. Built from the captured block above with the capability
    /// lines emptied; real output is what will say whether this is the case
    /// seen in the field.
    #[test]
    fn a_neighbour_with_no_capability_codes_is_classified_from_its_description() {
        let blank = DETAIL
            .replace("System Capabilities: BR", "System Capabilities:")
            .replace("Enabled Capabilities: BR", "Enabled Capabilities:");
        let n = super::parse_lldp_detail(&blank);
        assert_eq!(n.len(), 1, "{n:?}");
        assert_eq!(
            n[0].class,
            crate::types::DeviceClass::Switch,
            "C2960CX in the description is a switch"
        );
        // Codes that are there still decide, as before.
        assert_eq!(
            super::parse_lldp_detail(DETAIL)[0].class,
            crate::types::DeviceClass::Switch
        );
        let router = DETAIL
            .replace("BR", "R")
            .replace("C2960CX Software (C2960CX-UNIVERSALK9-M)", "Software");
        assert_eq!(
            super::parse_lldp_detail(&router)[0].class,
            crate::types::DeviceClass::Router
        );
    }

    /// The real cause: the crawl lists a FortiSwitch's neighbours from
    /// the summary and fills them in from the detail — and never took the
    /// detail's kind. A Cisco whose summary row carried no capability codes
    /// stayed Unknown, and a crawl does not log into Unknown, so it stopped at
    /// the FortiSwitch. The fix to the detail reader alone could not reach it.
    #[test]
    fn the_detail_decides_the_kind_the_summary_could_not() {
        let mut summary = super::parse_lldp_detail(DETAIL);
        summary[0].class = crate::types::DeviceClass::Unknown;
        summary[0].version = None;
        let merged = super::merge_lldp(summary, super::parse_lldp_detail(DETAIL));
        assert_eq!(merged.len(), 1);
        assert_eq!(
            merged[0].class,
            crate::types::DeviceClass::Switch,
            "the detail knew it was a switch"
        );
        // A kind the summary did know is not overridden.
        let mut known = super::parse_lldp_detail(DETAIL);
        known[0].class = crate::types::DeviceClass::Router;
        assert_eq!(
            super::merge_lldp(known, super::parse_lldp_detail(DETAIL))[0].class,
            crate::types::DeviceClass::Router
        );
    }

    #[test]
    fn the_detail_form_gives_what_the_summary_cannot() {
        // The chassis MAC and the management address are the two keys that
        // join a neighbour to a host a sweep already drew.
        let n = super::parse_lldp_detail(DETAIL);
        assert_eq!(n.len(), 1, "{n:?}");
        let one = &n[0];
        assert_eq!(one.chassis_id.as_deref(), Some("cc7f75000001"));
        assert_eq!(
            one.addresses.first().map(|a| a.ip.as_str()),
            Some("192.0.2.7")
        );
        assert!(one.addresses[0].is_management);
    }

    #[test]
    fn it_reads_both_ends_of_the_cable_and_the_name() {
        let one = &super::parse_lldp_detail(DETAIL)[0];
        assert_eq!(one.local_interface.as_deref(), Some("port24"));
        assert_eq!(one.remote_interface.as_deref(), Some("Gi0/9"));
        assert_eq!(one.device_id, "CORE-SW.example.internal");
        // The short name is what a diagram can label a box with.
        assert_eq!(one.short_name, "CORE-SW");
    }

    #[test]
    fn a_bridge_is_classified_as_a_switch_and_described_by_its_first_line() {
        let one = &super::parse_lldp_detail(DETAIL)[0];
        assert_eq!(one.class, super::DeviceClass::Switch);
        assert!(one
            .version
            .as_deref()
            .unwrap_or("")
            .starts_with("Cisco IOS Software"));
        // Not the copyright line that follows it.
        assert!(!one
            .version
            .as_deref()
            .unwrap_or("")
            .contains("Technical Support"));
    }

    #[test]
    fn the_header_alone_is_not_a_neighbour() {
        // Every run prints the capability legend, and a switch with nothing
        // plugged in prints only that.
        assert!(super::parse_lldp_detail("Capability codes:\n  R:Router, B:Bridge").is_empty());
        assert!(super::parse_lldp_detail("").is_empty());
    }

    #[test]
    fn a_diagnose_a_read_only_account_may_not_run_reads_as_refused() {
        // Verbatim from a FortiGate-60F on a non-super_admin profile, which is
        // what a discovery account should be.
        assert!(super::rejected_command("Unknown action 0"));
        assert!(super::rejected_command("command parse error before '^'"));
        // And output that merely mentions an action is not a refusal.
        assert!(!super::rejected_command("Action: allow"));
    }

    use super::*;

    /// Verbatim from a FortiSwitch 224E running 7.6.1.
    const STATUS: &str = r#"
Version: FortiSwitch-224E v7.6.1,build1047,241217 (GA)
Serial-Number: S000TESTSERIAL00
Firmware Signature: valid
Boot: Coldboot
BIOS version: 04000006
System Part-Number: P21932-05
Burn in MAC: e8:1c:ba:00:00:4a
Hostname: S000TESTSERIAL00
Security mode: none
"#;

    /// Verbatim from the same switch.
    const INTERFACES: &str = r#"
== [ mgmt ]
name: mgmt    status: up    mode: dhcp    ip: 0.0.0.0 0.0.0.0   type: physical   dhcp-client-status: initial
== [ internal ]
name: internal    status: up    mode: static    ip: 192.168.77.203 255.255.255.0   type: physical
== [ 90_lab ]
name: 90_lab    status: up    mode: dhcp    ip: 0.0.0.0 0.0.0.0   type: vlan   dhcp-client-status: initial    vlanid: 90
"#;

    /// The header and the empty rows are verbatim. The two rows with a
    /// neighbour are built to the same column positions: the switch tested
    /// against has LLDP off, so a populated table was not observed.
    const LLDP: &str = r#"
Capability codes:
	R:Router, B:Bridge, T:Telephone, C:DOCSIS Cable Device
MED type codes:
	Generic:Generic Endpoint (Class 1), Media:Media Endpoint (Class 2)

  Portname    Status   Device-name                 TTL   Capability  MED-type  Port-ID
  __________  _______  __________________________  ____  __________  ________  _______
  port1       Down     -                           -     -           -         -
  port9       Up       LAB-CORE-SW1.lab.local      120   B,R         -         Gi0/9
  port12      Up       Lab Office AP               120   W           -         eth1
  port13      Down     -                           -     -           -         -
"#;

    #[test]
    fn an_ios_command_on_fortios_is_recognised_as_a_rejection() {
        assert!(rejected_command(
            "command parse error before 'cdp'\nCommand fail. Return code -61"
        ));
        assert!(!rejected_command("Version: FortiSwitch-224E v7.6.1"));
        // A Cisco rejection is not a FortiOS one; it must not send the crawl
        // down this path.
        assert!(!rejected_command("% Invalid input detected at '^' marker."));
    }

    #[test]
    fn reads_the_identity_a_fortiswitch_reports() {
        let s = parse_system_status(STATUS);
        assert_eq!(s.hostname.as_deref(), Some("S000TESTSERIAL00"));
        assert_eq!(s.model.as_deref(), Some("FortiSwitch-224E"));
        assert_eq!(s.serial.as_deref(), Some("S000TESTSERIAL00"));
        assert!(s.version.as_deref().unwrap().contains("7.6.1"));
    }

    #[test]
    fn skips_interfaces_dhcp_never_configured() {
        // 0.0.0.0 is not somewhere the crawler can reach the device, and
        // keeping it would have it try.
        let a = parse_system_interface(INTERFACES);
        assert_eq!(a.len(), 1, "{a:?}");
        assert_eq!(a[0].ip, "192.168.77.203");
        assert_eq!(a[0].interface.as_deref(), Some("internal"));
        assert!(a[0].is_management);
    }

    #[test]
    fn reads_neighbours_and_ignores_empty_ports() {
        let n = parse_lldp_summary(LLDP);
        assert_eq!(n.len(), 2, "{n:?}");

        assert_eq!(n[0].short_name, "LAB-CORE-SW1");
        assert_eq!(n[0].local_interface.as_deref(), Some("port9"));
        assert_eq!(n[0].remote_interface.as_deref(), Some("Gi0/9"));
        assert_eq!(n[0].class, DeviceClass::Switch);

        // A name with spaces in it, which is why the table is cut by column
        // position rather than split on whitespace.
        assert_eq!(n[1].short_name, "Lab Office AP");
        assert_eq!(n[1].class, DeviceClass::AccessPoint);
    }

    #[test]
    fn a_table_with_nothing_attached_yields_nothing() {
        let empty = LLDP
            .replace("LAB-CORE-SW1.lab.local", "-                     ")
            .replace("Lab Office AP", "-            ");
        assert!(parse_lldp_summary(&empty).is_empty());
    }
}

// ---------------------------------------------------------------------------
// FortiGate
//
// A FortiSwitch answers the commands above. A FortiGate is a different problem:
// it can sit behind a FIPS banner that swallows the first command, it can hide
// everything interesting inside a VDOM, and it knows far more about what is
// plugged into the network than ARP alone can say — hostnames, operating
// systems, hardware types, which SSID a device is on.
//
// The shapes parsed below come from a working script run against a real
// FortiGate, which is evidence of the real format rather than of the
// documented one. They have not yet been checked against a live FortiGate from
// inside this app; a FortiSwitch does not have a device store to check against.
// ---------------------------------------------------------------------------

/// Whether the box is holding a banner open and will ignore anything else.
///
/// A FIPS-CC FortiGate prints its banner and waits for a literal `a`. Until it
/// gets one, every command sent is read as the answer to the banner, so a
/// crawler that does not notice this collects one long banner and no data.
pub fn fips_banner_pending(out: &str) -> bool {
    out.contains("(Press 'a' to accept)")
}

/// What FortiOS prints between the pages of a long list.
const CONTINUE_QUESTION: &str = "do you want to continue? (y/n)";

/// Whether output stopped at a pager rather than at the end: the question
/// is the last thing in it. A question further up was answered already,
/// and stays in the text with its answer after it
/// (`Do you want to continue? (y/n)y`).
pub fn pagination_pending(out: &str) -> bool {
    crate::cli::visible_text(out.trim_end().lines().last().unwrap_or(""))
        .trim_end()
        .to_ascii_lowercase()
        .ends_with(CONTINUE_QUESTION)
}

/// A list FortiOS prints a page at a time, put together from the replies.
///
/// A session that answers the question between two pages returns the whole
/// list at once and nothing is waiting. One that returns at the question
/// has the next page asked for, a `y` each, for as long as each reply is
/// another page of records that stops at the question again. It ends at a
/// reply that does not stop at the question, at one that holds no record
/// (a refusal, an echo, the question alone), and at [`PagedList::MAX_PAGES`].
#[derive(Debug)]
pub struct PagedList {
    text: String,
    waiting: bool,
    pages: usize,
}

impl PagedList {
    /// How many pages are asked for before giving up. A large FortiGate
    /// holds thousands of devices and each page is a round trip; a device
    /// that kept answering with one more page could otherwise hold a crawl
    /// open for ever. Reaching it costs a list cut short.
    pub const MAX_PAGES: usize = 200;

    /// The reply to the command that printed the list.
    pub fn new(first: String) -> Self {
        Self {
            waiting: pagination_pending(&first),
            text: first,
            pages: 0,
        }
    }

    /// Whether the device is waiting at the question and another page is
    /// worth asking for.
    pub fn wants_next(&self) -> bool {
        self.waiting && self.pages < Self::MAX_PAGES
    }

    /// The reply to the `y` that asked for the next page, or `None` where
    /// the session gave none.
    pub fn page(&mut self, reply: Option<String>) {
        self.pages += 1;
        match reply {
            Some(next) if next.contains("Record #") => {
                self.waiting = pagination_pending(&next);
                self.text.push_str(&next);
            }
            _ => self.waiting = false,
        }
    }

    /// How many pages were asked for after the first.
    pub fn pages_asked(&self) -> usize {
        self.pages
    }

    /// Everything read.
    pub fn into_text(self) -> String {
        self.text
    }
}

/// Whether this device keeps its configuration in virtual domains.
///
/// When it does, `get system arp` in the wrong place answers for the wrong
/// network, so the crawler has to enter a VDOM before it asks anything.
fn parse_vdom_mode(line_value: &str) -> bool {
    let v = line_value.trim().to_ascii_lowercase();
    v != "disable"
}

/// One device as the FortiGate itself understands it.
///
/// This is richer than anything a switch can offer. An ARP table gives an
/// address and a MAC, and an OUI lookup turns the MAC into a manufacturer —
/// so a printer arrives as "Hewlett Packard". Here it arrives as a printer,
/// with its name.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Endpoint {
    pub mac: String,
    pub address: Option<String>,
    pub hostname: Option<String>,
    pub hardware_vendor: Option<String>,
    pub hardware_type: Option<String>,
    pub os_name: Option<String>,
    pub os_version: Option<String>,
    pub interface: Option<String>,
    /// The SSID, when the FortiGate learned about it through a FortiAP.
    pub fortiap_ssid: Option<String>,
    /// The access point a wireless client is on, by name, where the source
    /// gives a name: the device store does.
    pub fortiap_name: Option<String>,
    /// The same access point by its id, which is its serial: the device
    /// store gives it beside the name, and a lease gives it alone.
    pub fortiap_id: Option<String>,
    pub online: bool,
}

/// Read `'label' = 'value'` out of one record.
///
/// The leading quote in the search is what keeps `'name'` from matching inside
/// `'os_name'`, so the fields stay distinct without a regex engine.
fn quoted_field(record: &str, label: &str) -> Option<String> {
    let needle = format!("'{label}'");
    let mut rest = record
        .get(record.find(&needle)? + needle.len()..)?
        .trim_start();
    rest = rest.strip_prefix('=')?.trim_start();
    let value = rest.strip_prefix('\'')?;
    let end = value.find('\'')?;
    let v = &value[..end];
    (!v.is_empty()).then(|| v.to_string())
}

/// Every device the FortiGate is currently holding in its device store.
///
/// Records with no usable MAC are dropped: a device store entry that cannot be
/// tied to a MAC cannot be matched against anything else the crawl found, so
/// carrying it forward would only produce a duplicate node.
pub fn parse_device_store(out: &str) -> Vec<Endpoint> {
    let mut found = Vec::new();
    for record in out.split("Record #").skip(1) {
        let Some(mac) = quoted_field(record, "mac").and_then(|m| crate::arp::normalise_mac(&m))
        else {
            continue;
        };
        found.push(Endpoint {
            mac,
            address: quoted_field(record, "ipv4_address"),
            hostname: quoted_field(record, "hostname"),
            hardware_vendor: quoted_field(record, "hardware_vendor"),
            hardware_type: quoted_field(record, "hardware_type"),
            os_name: quoted_field(record, "os_name"),
            os_version: quoted_field(record, "os_version"),
            interface: quoted_field(record, "detected_interface"),
            fortiap_ssid: quoted_field(record, "fortiap_ssid"),
            fortiap_name: quoted_field(record, "fortiap_name"),
            fortiap_id: quoted_field(record, "fortiap_id"),
            online: quoted_field(record, "is_online")
                .is_some_and(|v| v.eq_ignore_ascii_case("1") || v.eq_ignore_ascii_case("true")),
        });
    }
    found
}

/// A FortiAP as the FortiGate sees it, from `get wireless-controller
/// wtp-status`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AccessPoint {
    pub name: String,
    /// Serial, which is what the DHCP lease list calls the AP a client is on.
    pub serial: Option<String>,
    pub address: Option<String>,
    pub mac: Option<String>,
    pub software_version: Option<String>,
    pub connected: bool,
    /// What the AP itself sees on its wired port. This is the AP's uplink —
    /// a real cable, evidenced by LLDP — and it is often to a switch the
    /// crawl has no other way of reaching. Its far port is the switch's
    /// port id where that names an interface, and the description
    /// otherwise.
    pub uplink: Option<Neighbor>,
    /// The switch's LLDP port id, where it names an interface: `Gi0/8`,
    /// `port8`. `None` where it is a MAC address, a bare number or the
    /// bare word `Port`, which name nothing a person or a lookup can find.
    pub uplink_port_id: Option<String>,
    /// The switch's LLDP port description: the port's name on a switch
    /// whose port id is not one (`Port 3`), a label somebody typed on one
    /// whose port id is (`AP-LOBBY`).
    pub uplink_port_description: Option<String>,
}

/// The access points a FortiGate manages, and what each one is plugged into.
///
/// The tunnel from a FortiGate to a FortiAP is a control relationship over the
/// network, not a cable, so it is deliberately not returned as a link. The
/// LLDP block inside each AP's entry is a cable, and on the network this was
/// built against it is the only evidence of a UniFi switch that speaks nothing
/// else the crawler can use.
///
/// Captured from a FortiGate-60F on 7.6.7 managing three APs.
pub fn parse_wtp_status(out: &str) -> Vec<AccessPoint> {
    let mut found: Vec<AccessPoint> = Vec::new();
    // LLDP fields are indented under the AP they belong to and are collected
    // separately, because they describe the neighbour and not the AP.
    let mut lldp: Vec<(String, String)> = Vec::new();
    let mut in_lldp = false;

    let finish = |ap: &mut AccessPoint, lldp: &mut Vec<(String, String)>| {
        ap.uplink = uplink_from(lldp);
        if ap.uplink.is_some() {
            ap.uplink_port_id = lldp_field(lldp, "port id")
                .filter(|id| names_an_interface(id))
                .map(str::to_string);
            ap.uplink_port_description = lldp_field(lldp, "port description").map(str::to_string);
        }
        lldp.clear();
    };

    for line in out.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("WTP:") {
            if let Some(last) = found.last_mut() {
                finish(last, &mut lldp);
            }
            in_lldp = false;
            // "LAB_FAP231_0003  0-192.168.77.110:5246" — the name is the
            // first word; the rest is the control tunnel, not an interface.
            let name = rest.split_whitespace().next().unwrap_or("").to_string();
            if name.is_empty() {
                continue;
            }
            found.push(AccessPoint {
                name,
                ..AccessPoint::default()
            });
            continue;
        }
        let Some(ap) = found.last_mut() else {
            continue;
        };
        let Some((label, value)) = t.split_once(':') else {
            continue;
        };
        let label = label.trim();
        let value = value.trim();
        if label == "LLDP" {
            in_lldp = true;
            continue;
        }
        // A radio block ends the LLDP section; so does the next AP.
        if label.starts_with("Radio") || label == "SNMP" {
            in_lldp = false;
            continue;
        }
        if in_lldp {
            lldp.push((label.to_string(), value.to_string()));
            continue;
        }
        match label {
            "wtp-id" => ap.serial = (!value.is_empty()).then(|| value.to_string()),
            // Written `local-ip-addr   :` with one space fewer than the rest.
            "local-ip-addr" => ap.address = (!value.is_empty()).then(|| value.to_string()),
            "board-mac" => ap.mac = crate::arp::normalise_mac(value),
            "software-version" => {
                ap.software_version = (!value.is_empty()).then(|| value.to_string());
            }
            "connection-state" => ap.connected = value.eq_ignore_ascii_case("Connected"),
            _ => {}
        }
    }
    if let Some(last) = found.last_mut() {
        finish(last, &mut lldp);
    }
    found
}

/// One field of the LLDP block under an AP; `None` where it is empty.
fn lldp_field<'a>(fields: &'a [(String, String)], name: &str) -> Option<&'a str> {
    fields
        .iter()
        .find(|(l, _)| l == name)
        .map(|(_, v)| v.trim())
        .filter(|v| !v.is_empty() && *v != "-")
}

/// Whether an LLDP port id is the port's name. The standard lets a device
/// send its MAC address, a number of its own or anything else there: a
/// Catalyst sends `Gi0/8` and a FortiSwitch `port8`, where a UniFi switch
/// sends the bare word `Port` for every port and others the port's MAC or
/// its interface index.
fn names_an_interface(port_id: &str) -> bool {
    let id = port_id.trim();
    !(id.is_empty()
        || id.eq_ignore_ascii_case("port")
        || id.chars().all(|c| c.is_ascii_digit())
        || crate::arp::normalise_mac(id).is_some())
}

/// The AP's wired neighbour, built from the LLDP block under it.
fn uplink_from(fields: &[(String, String)]) -> Option<Neighbor> {
    let get = |name: &str| lldp_field(fields, name);
    let name = get("sys name")?;
    // "mac 74:ac:b9:00:00:05" — the word says what kind of id it is.
    let chassis = get("chassis id")
        .and_then(|v| v.split_whitespace().last())
        .and_then(crate::arp::normalise_mac);
    Some(Neighbor {
        serial: None,
        device_id: name.to_string(),
        short_name: name.split('.').next().unwrap_or(name).to_string(),
        // The address the switch advertised, where it is one to reach it
        // on: a switch that advertises none prints its link-local one here.
        addresses: get("ip")
            .filter(|ip| {
                ip.parse::<std::net::Ipv4Addr>().is_ok_and(|a| {
                    !(a.is_unspecified()
                        || a.is_link_local()
                        || a.is_broadcast()
                        || a.is_multicast())
                })
            })
            .map(DeviceAddress::management)
            .into_iter()
            .collect(),
        local_interface: get("local port").map(str::to_string),
        // The port's own name where the port id is one (`Gi0/8`): its
        // description is then whatever somebody typed on the port. Where
        // the port id names nothing (`Port`, for every port of a UniFi
        // switch) the description is the port: `Port 3`.
        remote_interface: get("port id")
            .filter(|id| names_an_interface(id))
            .or_else(|| get("port description"))
            .map(str::to_string),
        // The model, apart from the version the description gives with it.
        platform: crate::lldp::platform_from_description(get("sys description")),
        capabilities: get("capability")
            .map(|c| c.split_whitespace().map(str::to_string).collect())
            .unwrap_or_default(),
        version: None,
        class: crate::classify::classify(
            get("sys description"),
            &get("capability")
                .map(|c| c.split_whitespace().map(str::to_string).collect::<Vec<_>>())
                .unwrap_or_default(),
            None,
        ),
        discovered_by: Protocol::Lldp,
        chassis_id: chassis.clone(),
        peer_mac: None,
        address_source: None,
        vendor: chassis
            .as_deref()
            .and_then(crate::oui::vendor)
            .map(str::to_string),
    })
}

/// The command that lists a FortiGate's NICs, and, with a NIC's name after
/// it, describes that one.
pub const HARDWARE_NIC: &str = "get hardware nic";

/// The most NICs of one FortiGate that are asked about one by one. A list
/// longer than this is cut here, so that no reply can make a run send
/// commands without end.
pub const MAX_NICS: usize = 64;

/// Whether a name a FortiGate listed can be put into a command as one
/// word: letters, digits, and the marks an interface name carries.
/// Anything else, a space or a `;` or a pipe among them, is never sent.
pub fn nic_name_can_be_sent(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '/' | ':'))
}

/// `get hardware nic` with no name: a line `The following NICs are
/// available:` and then each NIC on a line of its own behind a tab. Each
/// NIC's name, once, in the device's order: what `get hardware nic <name>`
/// is then asked with. A line that is not one indented word under that
/// heading (a refusal, a notice) names nothing.
///
/// The layout is the one a FortiGate 60F on FortiOS 7.6 prints.
pub fn parse_hardware_nic_list(out: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut listing = false;
    for line in out.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if !line.starts_with(char::is_whitespace) {
            listing = t.ends_with(':') && t.contains("NIC");
            continue;
        }
        if listing && !t.contains(char::is_whitespace) && !names.iter().any(|n| n == t) {
            names.push(t.to_string());
        }
    }
    names
}

/// The addresses one NIC's own page gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NicAddresses {
    /// `Current_HWaddr`, the MAC the port answers with: six pairs of
    /// hexadecimal digits with colons, in lower case.
    pub mac: String,
    /// `Permanent_HWaddr`, the MAC the port was made with, where it is
    /// not the one it answers with.
    pub permanent_mac: Option<String>,
}

/// A MAC address as six pairs of hexadecimal digits with colons, in
/// lower case; `None` for anything else.
fn colon_mac(s: &str) -> Option<String> {
    let s = s.trim();
    let pairs: Vec<&str> = s.split(':').collect();
    (pairs.len() == 6
        && pairs
            .iter()
            .all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit())))
    .then(|| s.to_ascii_lowercase())
}

/// `get hardware nic <name>`: lines of `Key<spaces>:value` about one NIC,
/// among them two with no colon after the key, `Current_HWaddr` (the MAC
/// the port answers with) and `Permanent_HWaddr` (the one it was made
/// with). The reply does not name the NIC; whoever asked knows which it
/// was. A reply with no `Current_HWaddr` (a name that is no NIC is
/// refused) is `None`.
///
/// The layout is the one a FortiGate 60F on FortiOS 7.6 prints.
pub fn parse_hardware_nic(out: &str) -> Option<NicAddresses> {
    let value = |key: &str| -> Option<String> {
        out.lines().find_map(|line| {
            let rest = line.trim().strip_prefix(key)?;
            if !rest.starts_with(char::is_whitespace) && !rest.starts_with(':') {
                return None;
            }
            colon_mac(rest.trim_start().trim_start_matches(':'))
        })
    };
    let mac = value("Current_HWaddr")?;
    let permanent_mac = value("Permanent_HWaddr").filter(|p| *p != mac);
    Some(NicAddresses { mac, permanent_mac })
}

/// FortiSwitches this FortiGate manages, from `show switch-controller
/// managed-switch`.
///
/// A FortiGate that manages a switch is not overhearing an advertisement about
/// it — it is administering it, so that the switch exists and whose it is are
/// certain. Where it is plugged in is not: the entry is the same whichever
/// port, switch or routed path FortiLink runs over, and stays when the switch
/// is switched off. It says a relation and no cable, which is why it carries
/// no port at either end. Without this the FortiGate is a dead end: it cannot
/// run `diagnose`, its LLDP command is rejected, and a crawl that starts there
/// reaches one device and stops.
///
/// The switch is identified by serial number, because that is all the
/// FortiGate says. A FortiSwitch reached directly reports the same serial in
/// `get system status`, which is what lets the two be recognised as one
/// device rather than drawn twice.
pub fn parse_managed_switches(out: &str) -> Vec<Neighbor> {
    let mut found = Vec::new();
    // Depth inside the managed-switch block. A switch is an `edit` at depth 1;
    // anything deeper is a nested `config ports` block, whose own `edit
    // "port1"` lines are ports. Counting rather than latching is what lets
    // the scan resume for the second switch after the first one's ports.
    let mut depth = 0usize;
    for line in out.lines() {
        let t = line.trim();
        if depth == 0 {
            if t.starts_with("config switch-controller managed-switch") {
                depth = 1;
            }
            continue;
        }
        if t.starts_with("config ") {
            depth += 1;
            continue;
        }
        if t == "end" {
            depth -= 1;
            if depth == 0 {
                break;
            }
            continue;
        }
        if depth != 1 {
            continue;
        }
        let Some(rest) = t.strip_prefix("edit ") else {
            continue;
        };
        let serial = rest.trim().trim_matches('"').trim();
        if serial.is_empty() {
            continue;
        }
        found.push(Neighbor {
            serial: None,
            device_id: serial.to_string(),
            short_name: serial.to_string(),
            addresses: Vec::new(),
            // FortiLink runs over whichever port is in the FortiLink
            // interface; the config does not say which, and inventing one
            // would put a wrong port label on the diagram.
            local_interface: None,
            remote_interface: None,
            platform: None,
            capabilities: Vec::new(),
            version: None,
            class: DeviceClass::Switch,
            discovered_by: Protocol::FortiLink,
            chassis_id: None,
            peer_mac: None,
            address_source: None,
            vendor: Some("Fortinet".to_string()),
        });
    }
    found
}

/// Every current DHCP lease, which is the best list of named endpoints a
/// restricted account can get.
///
/// `diagnose user-device-store device memory list` is richer, but `diagnose`
/// is refused outright by an admin profile that is not super_admin — the
/// FortiGate answers "Unknown action 0" to the bare word. A read-only account
/// is exactly what anyone sensible gives a discovery tool, so the lease list
/// is what actually runs. It gives a name, a MAC, an address, the DHCP vendor
/// class (which identifies the operating system), and for wireless clients the
/// SSID and the access point they are on.
///
/// Captured from a FortiGate-60F on 7.6.7.
pub fn parse_dhcp_leases(out: &str) -> Vec<Endpoint> {
    let mut found = Vec::new();
    // Leases are grouped under the interface serving them, as a bare line.
    let mut interface: Option<String> = None;
    // Column offsets are read from each group's header rather than assumed,
    // because the widths are a display choice and not a promise.
    let mut columns: Vec<(String, usize)> = Vec::new();

    for line in out.lines() {
        if line.trim().is_empty() {
            continue;
        }
        // The columns after the MAC are fixed width; the first two are
        // tab-separated. Splitting on tabs first is what keeps a hostname
        // containing spaces from being read as two fields.
        let mut parts = line.split('\t');
        let first = parts.next().unwrap_or("").trim();
        let rest: Vec<&str> = parts.filter(|p| !p.trim().is_empty()).collect();

        if first == "IP" {
            columns = header_columns(rest.last().unwrap_or(&""));
            continue;
        }
        if rest.is_empty() {
            // A bare line with no tabs is the interface this group is on.
            if !line.starts_with(' ') || !first.is_empty() {
                interface = Some(first.to_string());
            }
            continue;
        }
        let Some(mac) = rest.first().and_then(|m| normalise_mac(m.trim())) else {
            continue;
        };
        let tail = rest.get(1).copied().unwrap_or("");
        let field = |name: &str| column_value(tail, &columns, name);
        found.push(Endpoint {
            mac,
            address: (!first.is_empty()).then(|| first.to_string()),
            hostname: field("Hostname"),
            // The DHCP vendor class: "MSFT 5.0", "android-dhcp-14", "PS5".
            // The device said this about itself, so it is evidence.
            os_name: field("VCI"),
            interface: interface.clone(),
            fortiap_ssid: field("SSID"),
            // The lease's AP column holds the access point's serial, not
            // the name it was given.
            fortiap_name: None,
            fortiap_id: field("AP"),
            hardware_vendor: None,
            hardware_type: None,
            os_version: None,
            // A lease is not a statement that something is connected right
            // now. Claiming otherwise would put a device on the diagram as
            // present when it went home hours ago.
            online: false,
        });
    }
    found
}

fn normalise_mac(v: &str) -> Option<String> {
    crate::arp::normalise_mac(v)
}

/// Where each named column begins, read off the header line.
fn header_columns(header: &str) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    let mut index = 0;
    let bytes: Vec<char> = header.chars().collect();
    while index < bytes.len() {
        if bytes[index] == ' ' {
            index += 1;
            continue;
        }
        let start = index;
        // A label runs until two spaces; one space can sit inside one.
        while index < bytes.len()
            && !(bytes[index] == ' ' && bytes.get(index + 1).is_some_and(|c| *c == ' '))
        {
            index += 1;
        }
        let label: String = bytes[start..index].iter().collect();
        out.push((label.trim().to_string(), start));
        index += 1;
    }
    out
}

/// One column out of a fixed-width row, or `None` when it is blank.
fn column_value(row: &str, columns: &[(String, usize)], name: &str) -> Option<String> {
    let at = columns.iter().position(|(label, _)| label == name)?;
    let start = columns[at].1;
    let end = columns.get(at + 1).map_or(usize::MAX, |(_, s)| *s);
    let chars: Vec<char> = row.chars().collect();
    if start >= chars.len() {
        return None;
    }
    let slice: String = chars[start..end.min(chars.len())].iter().collect();
    let v = slice.trim();
    (!v.is_empty()).then(|| v.to_string())
}

/// What a FortiGate device store entry says this thing is.
///
/// The FortiGate's own words are better evidence than an OUI: "Printer" is a
/// fact about the device, where "Hewlett Packard" is a fact about who made the
/// chip in it. Where it says nothing useful, this says nothing rather than
/// guessing, and the OUI classifier keeps its turn.
///
/// The type and operating system are judged by
/// [`crate::classify::class_from_device_list`], the one reading of a device
/// list every engine shares. Where that settles nothing, the words this
/// has always known still count: a type that contains a kind of device
/// without being exactly it, and the DHCP vendor class a lease carries in
/// place of an operating system.
pub fn endpoint_class(e: &Endpoint) -> Option<DeviceClass> {
    let os = match (e.os_name.as_deref(), e.os_version.as_deref()) {
        (Some(name), Some(version)) => Some(format!("{name} {version}")),
        (Some(name), None) => Some(name.to_string()),
        _ => None,
    };
    let shared =
        crate::classify::class_from_device_list(None, e.hardware_type.as_deref(), os.as_deref());
    if shared != DeviceClass::Unknown {
        return Some(shared);
    }
    let hint = format!(
        "{} {}",
        e.hardware_type.as_deref().unwrap_or(""),
        e.os_name.as_deref().unwrap_or("")
    )
    .to_ascii_lowercase();
    if hint.contains("printer") {
        Some(DeviceClass::Printer)
    } else if hint.contains("server") {
        Some(DeviceClass::Server)
    } else if hint.contains("phone") || hint.contains("ip-phone") {
        Some(DeviceClass::Phone)
    } else if hint.contains("firewall") {
        Some(DeviceClass::Firewall)
    } else if hint.contains("router") {
        Some(DeviceClass::Router)
    } else if hint.contains("switch") {
        Some(DeviceClass::Switch)
    } else if hint.contains("windows")
        || hint.contains("mac os")
        || hint.contains("linux")
        // DHCP vendor class identifiers, which are what a lease list carries:
        // "MSFT 5.0" is every Windows machine, "android-dhcp-14" every Android.
        || hint.contains("msft")
        || hint.contains("android")
    {
        Some(DeviceClass::Endpoint)
    } else {
        None
    }
}

#[cfg(test)]
mod fortigate_tests {
    use super::*;

    /// The shape a working script proved, with the fields it actually read.
    const DEVICE_STORE: &str = r"
Record #1:
  'mac' = '00:0c:29:1a:2b:3c'
  'ipv4_address' = '192.168.77.50'
  'hostname' = 'DESKTOP-QA1'
  'hardware_vendor' = 'VMware'
  'hardware_type' = 'Computer'
  'os_name' = 'Windows'
  'os_version' = '10'
  'detected_interface' = 'internal1'
  'is_online' = '1'
  'host_src' = 'arp'
Record #2:
  'mac' = 'b8:27:eb:44:55:66'
  'ipv4_address' = '192.168.77.71'
  'hostname' = 'HPLJ-3rdfloor'
  'hardware_vendor' = 'Hewlett Packard'
  'hardware_type' = 'Printer'
  'detected_interface' = 'internal3'
  'is_online' = '0'
Record #3:
  'mac' = '3c:22:fb:aa:bb:cc'
  'hostname' = 'iPhone'
  'fortiap_ssid' = 'CorpWiFi'
  'fortiap_name' = 'AP-Lobby'
  'is_online' = '1'
";

    #[test]
    fn reads_every_record() {
        let found = parse_device_store(DEVICE_STORE);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].hostname.as_deref(), Some("DESKTOP-QA1"));
        assert_eq!(found[1].address.as_deref(), Some("192.168.77.71"));
    }

    #[test]
    fn normalises_the_mac_so_it_matches_the_arp_table() {
        // The whole value of the device store is being able to attach a name
        // to something the crawl already found by MAC. Two spellings of the
        // same MAC would produce two nodes instead of one named node.
        let found = parse_device_store(DEVICE_STORE);
        assert_eq!(
            found[0].mac,
            crate::arp::normalise_mac("000C.291A.2B3C").expect("a valid MAC normalises")
        );
    }

    #[test]
    fn does_not_confuse_one_field_for_another() {
        // 'os_name' ends in name'; a looser search would read it as 'name'.
        let found = parse_device_store(DEVICE_STORE);
        assert_eq!(found[0].os_name.as_deref(), Some("Windows"));
        assert_eq!(found[0].hardware_vendor.as_deref(), Some("VMware"));
    }

    #[test]
    fn absent_fields_are_absent_rather_than_empty() {
        let found = parse_device_store(DEVICE_STORE);
        assert_eq!(found[2].address, None);
        assert_eq!(found[2].hardware_type, None);
    }

    #[test]
    fn reads_whether_a_device_is_online() {
        let found = parse_device_store(DEVICE_STORE);
        assert!(found[0].online);
        assert!(!found[1].online);
    }

    #[test]
    fn keeps_the_wireless_details() {
        let found = parse_device_store(DEVICE_STORE);
        assert_eq!(found[2].fortiap_ssid.as_deref(), Some("CorpWiFi"));
        assert_eq!(found[2].fortiap_name.as_deref(), Some("AP-Lobby"));
    }

    #[test]
    fn a_record_with_no_mac_is_dropped() {
        // It could not be matched against anything else the crawl found, so
        // keeping it would only add a duplicate node.
        let out = "Record #1:\n  'hostname' = 'ghost'\nRecord #2:\n  'mac' = 'aa:bb:cc:dd:ee:ff'\n";
        let found = parse_device_store(out);
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn a_record_whose_mac_is_not_a_mac_is_dropped() {
        let out = "Record #1:\n  'mac' = 'unknown'\n  'hostname' = 'ghost'\n";
        assert!(parse_device_store(out).is_empty());
    }

    #[test]
    fn empty_output_is_no_devices_not_a_panic() {
        assert!(parse_device_store("").is_empty());
        assert!(parse_device_store("Record #1:\n").is_empty());
    }

    #[test]
    fn classifies_from_what_the_fortigate_says() {
        let found = parse_device_store(DEVICE_STORE);
        assert_eq!(endpoint_class(&found[0]), Some(DeviceClass::Endpoint));
        assert_eq!(endpoint_class(&found[1]), Some(DeviceClass::Printer));
    }

    /// The types and systems a device list gives the things that use a
    /// network are read as the shared judgment reads them: a tablet by its
    /// system, a console by its type. A router's `IOS` is not a
    /// telephone's `iOS`.
    #[test]
    fn a_device_store_entry_is_judged_as_every_engine_judges_a_device_list() {
        let entry = |kind: Option<&str>, os: Option<&str>| Endpoint {
            mac: "025e00000001".into(),
            hardware_type: kind.map(str::to_string),
            os_name: os.map(str::to_string),
            ..Endpoint::default()
        };
        for (kind, os) in [
            (Some("Game Console"), Some("Orbis OS")),
            (Some("Smart Device"), None),
            (Some("Voice Control"), Some("Fire OS")),
            (Some("Mobile"), Some("iOS")),
            (None, Some("ChromeOS")),
            (Some("Laptop"), Some("macOS")),
        ] {
            assert_eq!(
                endpoint_class(&entry(kind, os)),
                Some(DeviceClass::Endpoint),
                "{kind:?} {os:?}"
            );
        }
        assert_ne!(
            endpoint_class(&entry(None, Some("IOS"))),
            Some(DeviceClass::Endpoint)
        );
        // What it has always known is still known.
        assert_eq!(
            endpoint_class(&entry(Some("Server"), Some("Debian"))),
            Some(DeviceClass::Server)
        );
        assert_eq!(
            endpoint_class(&entry(None, Some("MSFT 5.0"))),
            Some(DeviceClass::Endpoint)
        );
    }

    #[test]
    fn says_nothing_rather_than_guessing() {
        // Record 3 has no hardware type and no OS. Claiming a class here
        // would overwrite whatever the OUI lookup could have contributed.
        let found = parse_device_store(DEVICE_STORE);
        assert_eq!(endpoint_class(&found[2]), None);
    }

    #[test]
    fn notices_a_banner_holding_the_session() {
        assert!(fips_banner_pending(
            "FIPS-CC mode\nYou are about to access a private network\n(Press 'a' to accept)"
        ));
        assert!(!fips_banner_pending("FGT # "));
    }

    #[test]
    fn notices_output_that_stopped_at_a_pager() {
        assert!(pagination_pending(
            "Record #1:\n  'mac' = 'aa'\n--More--\nDo you want to continue? (y/n)"
        ));
        assert!(!pagination_pending("Record #1:\n  'mac' = 'aa'\nFGT # "));
    }

    /// The question between two pages stays in the text once it has been
    /// answered, with the answer after it. Only a question the text ends
    /// on is still waiting.
    #[test]
    fn a_question_that_was_answered_is_not_a_pager_still_waiting() {
        let answered = "Record #1:\n\t\t'mac' = '02:5e:00:00:00:01'\n\nReturned 1 records.\nTraverse through more data?\nDo you want to continue? (y/n)y\n\n\nRecord #2:\n\t\t'mac' = '02:5e:00:00:00:02'\n\nReturned a total of 2 Records.\n";
        assert!(!pagination_pending(answered));
        let waiting = "Record #1:\n\t\t'mac' = '02:5e:00:00:00:01'\n\nReturned 1 records.\nTraverse through more data?\nDo you want to continue? (y/n)\n";
        assert!(pagination_pending(waiting));
    }

    /// A page of one record that stops at the question, as a session that
    /// does not answer it returns it.
    fn page(n: usize) -> String {
        format!(
            "Record #{n}:\n\n\tdevice_info\n\t\t'mac' = '02:5e:00:00:00:{n:02x}'\n\nReturned 1 records.\nTraverse through more data?\nDo you want to continue? (y/n)"
        )
    }

    #[test]
    fn a_list_that_arrived_whole_asks_for_no_page() {
        let whole = format!(
            "{}y\n\n\nRecord #2:\n\n\tdevice_info\n\t\t'mac' = '02:5e:00:00:00:02'\n\nReturned a total of 2 Records.\n",
            page(1)
        );
        let list = PagedList::new(whole);
        assert!(!list.wants_next());
        assert_eq!(parse_device_store(&list.into_text()).len(), 2);
    }

    #[test]
    fn a_list_left_at_the_question_is_paged_to_its_end() {
        let mut list = PagedList::new(page(1));
        assert!(list.wants_next());
        list.page(Some(format!("y\n\n\n{}", page(2))));
        assert!(
            list.wants_next(),
            "the second page stops at the question too"
        );
        list.page(Some(
            "y\n\n\nRecord #3:\n\n\tdevice_info\n\t\t'mac' = '02:5e:00:00:00:03'\n\nReturned a total of 3 Records.\n"
                .into(),
        ));
        assert!(!list.wants_next(), "the last page ends the list");
        assert_eq!(list.pages_asked(), 2);
        assert_eq!(parse_device_store(&list.into_text()).len(), 3);
    }

    #[test]
    fn a_reply_that_is_no_page_ends_the_list() {
        // The device had finished and refuses the letter.
        let mut list = PagedList::new(page(1));
        list.page(Some("Unknown action 0\n".into()));
        assert!(!list.wants_next());
        assert_eq!(list.pages_asked(), 1);
        assert_eq!(parse_device_store(&list.into_text()).len(), 1);
        // The question again with no record before it.
        let mut list = PagedList::new(page(1));
        list.page(Some("Do you want to continue? (y/n)".into()));
        assert!(!list.wants_next());
        // Nothing at all.
        let mut list = PagedList::new(page(1));
        list.page(None);
        assert!(!list.wants_next());
    }

    #[test]
    fn a_device_that_never_stops_paging_is_given_up_on() {
        let mut list = PagedList::new(page(1));
        let mut asked = 0;
        while list.wants_next() {
            asked += 1;
            list.page(Some(page(asked + 1)));
        }
        assert_eq!(asked, PagedList::MAX_PAGES);
    }

    #[test]
    fn reads_whether_vdoms_are_in_use() {
        let multi = "Hostname: FGT-1\nVirtual domain configuration: multiple\nVersion: FortiGate-60F v7.4.4,build2662,240514 (GA)";
        assert!(parse_system_status(multi).vdoms_enabled);
        let single = "Hostname: FGT-1\nVirtual domain configuration: disable\nVersion: FortiGate-60F v7.4.4,build2662,240514 (GA)";
        assert!(!parse_system_status(single).vdoms_enabled);
    }

    #[test]
    fn a_fortiswitch_status_still_parses() {
        // The FortiSwitch output has no virtual domain line at all, and the
        // new field must not change what was already working.
        let s = parse_system_status(
            "Version: FortiSwitch-224E v7.6.1,build1047,241217 (GA)\nSerial-Number: S224ENTF00000000\nHostname: FSW-224E",
        );
        assert_eq!(s.model.as_deref(), Some("FortiSwitch-224E"));
        assert_eq!(s.hostname.as_deref(), Some("FSW-224E"));
        assert!(!s.vdoms_enabled);
    }
}

#[cfg(test)]
mod dhcp_lease_tests {
    use super::*;

    /// Verbatim from a FortiGate-60F on 7.6.7, tabs and all. The blank
    /// hostnames and blank VCIs are real and are the whole difficulty.
    const LEASES: &str = "STAFFWLAN\n  IP\t\tMAC-Address\t\tHostname            VCI                 SSID                AP                  SERVER-ID           Expiry\n  192.168.1.204\tac:3d:cb:00:00:eb\tPC-012              MSFT 5.0            STAFF-IT            PU431F0000000002    22                  Thu Sep  3 07:51:56 2026\n  192.168.1.205\t42:59:ba:00:00:cb\tiPhone                                  STAFF-IT            FP231FTF00000001    22                  Fri Sep  4 21:20:35 2026\nGUESTWLAN\n  IP\t\tMAC-Address\t\tHostname            VCI                 SSID                AP                  SERVER-ID           Expiry\n  172.16.99.21\t1e:6e:5b:00:00:a2\t                                        GUESTS1             PU431F0000000002    21                  Mon Aug 31 10:37:11 2026\n  172.16.99.18\tda:b6:b2:00:00:8d\t                    android-dhcp-14     GUESTS1             PU431F0000000002    21                  Wed Sep  2 07:43:07 2026\n  172.16.99.19\tc4:db:ad:00:00:d3\tDoorbellCamera-0001                     GUESTS1             PU431F0000000002    21                  Sat Sep  5 23:45:43 2026\n";

    #[test]
    fn reads_every_lease() {
        assert_eq!(parse_dhcp_leases(LEASES).len(), 5);
    }

    #[test]
    fn reads_a_full_row() {
        let l = &parse_dhcp_leases(LEASES)[0];
        assert_eq!(l.address.as_deref(), Some("192.168.1.204"));
        assert_eq!(l.hostname.as_deref(), Some("PC-012"));
        assert_eq!(l.os_name.as_deref(), Some("MSFT 5.0"));
        assert_eq!(l.fortiap_ssid.as_deref(), Some("STAFF-IT"));
        // The column holds the access point's serial, which is its id and
        // not its name.
        assert_eq!(l.fortiap_id.as_deref(), Some("PU431F0000000002"));
        assert_eq!(l.fortiap_name, None);
    }

    #[test]
    fn a_hostname_with_a_space_in_its_vci_is_not_split() {
        // "MSFT 5.0" has a space in it. Splitting the row on whitespace would
        // shift every column after it by one and put "5.0" in the SSID.
        let l = &parse_dhcp_leases(LEASES)[0];
        assert_eq!(l.os_name.as_deref(), Some("MSFT 5.0"));
        assert_eq!(l.fortiap_ssid.as_deref(), Some("STAFF-IT"));
    }

    #[test]
    fn a_blank_hostname_stays_blank_and_does_not_borrow_the_next_column() {
        // The commonest row on a real network: a device that never sent a
        // name. Reading "GUESTS1" as its hostname would name a dozen devices
        // after the SSID they are on.
        let l = &parse_dhcp_leases(LEASES)[2];
        assert_eq!(l.hostname, None);
        assert_eq!(l.fortiap_ssid.as_deref(), Some("GUESTS1"));
    }

    #[test]
    fn a_blank_hostname_with_a_vci_still_reads_the_vci() {
        let l = &parse_dhcp_leases(LEASES)[3];
        assert_eq!(l.hostname, None);
        assert_eq!(l.os_name.as_deref(), Some("android-dhcp-14"));
    }

    #[test]
    fn each_lease_carries_the_interface_it_was_served_on() {
        let all = parse_dhcp_leases(LEASES);
        assert_eq!(all[0].interface.as_deref(), Some("STAFFWLAN"));
        assert_eq!(all[2].interface.as_deref(), Some("GUESTWLAN"));
    }

    #[test]
    fn the_header_row_is_not_read_as_a_lease() {
        let all = parse_dhcp_leases(LEASES);
        assert!(all
            .iter()
            .all(|l| l.hostname.as_deref() != Some("Hostname")));
    }

    #[test]
    fn a_lease_is_not_a_claim_that_the_device_is_here_now() {
        // Leases outlive the device by days. Reporting them as online would
        // put a laptop that went home on the diagram as present.
        assert!(parse_dhcp_leases(LEASES).iter().all(|l| !l.online));
    }

    #[test]
    fn the_mac_matches_the_arp_table_spelling() {
        let l = &parse_dhcp_leases(LEASES)[0];
        assert_eq!(
            l.mac,
            crate::arp::normalise_mac("AC3D.CB00.00EB").expect("valid")
        );
    }

    #[test]
    fn no_leases_is_no_devices() {
        assert!(parse_dhcp_leases("").is_empty());
        assert!(parse_dhcp_leases("STAFFWLAN\n").is_empty());
    }
}

#[cfg(test)]
mod managed_switch_tests {
    use super::*;

    /// Verbatim from a FortiGate-60F on 7.6.7, trimmed to two switches and
    /// the nested port block that is the whole difficulty.
    const MANAGED: &str = r#"config switch-controller managed-switch
    edit "S000TESTSERIAL00"
        set sn "S000TESTSERIAL00"
        set fsw-wan1-peer "Fortilink"
        set fsw-wan1-admin enable
        config ports
            edit "port1"
                set vlan "PRINTERS-01"
            next
            edit "port2"
                set vlan "_default"
            next
        end
    next
    edit "S248EPTF18001234"
        set sn "S248EPTF18001234"
    next
end
"#;

    #[test]
    fn finds_the_switches_it_manages() {
        let found = parse_managed_switches(MANAGED);
        assert_eq!(
            found
                .iter()
                .map(|n| n.short_name.as_str())
                .collect::<Vec<_>>(),
            ["S000TESTSERIAL00", "S248EPTF18001234"]
        );
    }

    #[test]
    fn a_port_is_not_a_switch() {
        // The nested `config ports` block has its own `edit "port1"` lines.
        // Reading those as switches would put a node on the diagram for every
        // port on every switch.
        let found = parse_managed_switches(MANAGED);
        assert!(found.iter().all(|n| !n.short_name.starts_with("port")));
        assert_eq!(found.len(), 2);
    }

    #[test]
    fn the_link_is_marked_as_fortilink_not_a_discovery_protocol() {
        // The FortiGate administers this switch rather than overhearing it.
        // Labelling it CDP would claim evidence that does not exist.
        let found = parse_managed_switches(MANAGED);
        assert_eq!(found[0].discovered_by, Protocol::FortiLink);
        assert_eq!(found[0].class, DeviceClass::Switch);
    }

    #[test]
    fn no_port_is_claimed_because_the_config_does_not_say() {
        let found = parse_managed_switches(MANAGED);
        assert_eq!(found[0].local_interface, None);
        assert_eq!(found[0].remote_interface, None);
    }

    #[test]
    fn a_fortigate_that_manages_nothing_reports_nothing() {
        assert!(
            parse_managed_switches("config switch-controller managed-switch\nend\n").is_empty()
        );
        assert!(parse_managed_switches("").is_empty());
    }

    #[test]
    fn other_configuration_is_not_read_as_switches() {
        let other = "config system interface\n    edit \"wan1\"\n    next\nend\n";
        assert!(parse_managed_switches(other).is_empty());
    }
}

/// `get switch vlan` on a FortiSwitch.
///
/// ```text
/// == [ 210 ]
/// id: 210   description: Office
/// == [ 1118 ]
/// id: 1118   description: (null)
/// ```
///
/// Read from a real FortiSwitch-224E on 7.6.1. Two things it does that a
/// Cisco does not: the id is stated twice, once in the `== [ ]` banner and
/// once in the row, and a VLAN with no description says `(null)` in words —
/// which is not a name, and putting it on a diagram as one would be worse
/// than leaving it blank.
pub fn parse_switch_vlans(out: &str) -> Vec<crate::vlans::Vlan> {
    out.lines()
        .filter_map(|line| {
            let t = line.trim();
            let rest = t.strip_prefix("id:")?;
            let (id_text, description) = match rest.split_once("description:") {
                Some((a, b)) => (a, b.trim()),
                None => (rest, ""),
            };
            let id: u16 = id_text.trim().parse().ok()?;
            let name = if description.eq_ignore_ascii_case("(null)") {
                ""
            } else {
                description
            };
            Some(crate::vlans::Vlan {
                id,
                name: name.to_string(),
                status: "active".into(),
                ports: Vec::new(),
            })
        })
        .collect()
}

/// `get switch physical-port` on a FortiSwitch.
///
/// ```text
/// == [ port1 ]
/// name: port1    link-status: down   status: up
/// ```
///
/// **`status` and `link-status` mean opposite kinds of thing**, which is the
/// trap here. `status` is whether the port is administratively enabled;
/// `link-status` is whether anything is plugged into it. A reader of Cisco
/// output expects one column that means both, and taking `status` would draw
/// every empty port as connected.
pub fn parse_physical_ports(out: &str) -> Vec<crate::vlans::PortStatus> {
    out.lines()
        .filter_map(|line| {
            let t = line.trim();
            if !t.starts_with("name:") {
                return None;
            }
            // Paired by walking the tokens, not by searching for the key:
            // `link-status:` *contains* `status:`, so a find() for the latter
            // lands inside the former and reads the wrong value. That is not
            // hypothetical — it is what this did first, and every empty port
            // came out `disabled`.
            let tokens: Vec<&str> = t.split_whitespace().collect();
            let field = |key: &str| -> Option<String> {
                let at = tokens.iter().position(|token| *token == key)?;
                tokens.get(at + 1).map(|v| v.to_string())
            };
            let port = field("name:")?;
            let link = field("link-status:").unwrap_or_default();
            let admin = field("status:").unwrap_or_default();
            // Cisco's vocabulary, because everything downstream speaks it.
            let status = if admin.eq_ignore_ascii_case("down") {
                "disabled"
            } else if link.eq_ignore_ascii_case("up") {
                "connected"
            } else {
                "notconnect"
            };
            Some(crate::vlans::PortStatus {
                port,
                description: String::new(),
                status: status.into(),
                vlan: String::new(),
                duplex: String::new(),
                speed: String::new(),
                media: String::new(),
            })
        })
        .collect()
}

#[cfg(test)]
mod wtp_status_tests {
    use super::*;

    /// Verbatim from a FortiGate-60F on 7.6.7 managing three APs — two with an
    /// LLDP block, one without.
    const WTP: &str = r#"WTP: LAB_FAP231_0003  0-192.168.77.110:5246
    vdom             : root
    vap in user      : no
    wtp-id           : FP231FTF00000001
    region-code      : A 
    name             : LAB_FAP231_0003
    mgmt_vlanid      : 0
    data-chan-sec    : clear-text
    mesh-uplink      : ethernet
    mesh-hop-count   : 0
    parent-wtp-id    : 
    software-version : FP231F-v7.4.6-build0771
    local-ip-addr   : 192.168.77.110
    board-mac        : 74:78:a6:00:00:68
    ble-mac          : f4:78:a6:00:00:6f
    join-time        : Tue Aug 18 22:05:16 2026
    connection-state : Connected
    image-download-progress: 0
    last-failure     : 20 -- ECHO REQ is missing
    last-failure-param: N/A
    last-failure-time: Tue Aug 18 22:04:43 2026
  LLDP               : enabled (total 1)
    local port       : lan1
    chassis id       : mac 74:ac:b9:00:00:05
    sys name         : LAB-ACC-SW
    sys description  : UBNT-USL8L
    capability       : Bridge 
    port id          : Port
    port description : Port 3
    MAU oper type    : 
    ip               : fe80::76ac:b9ff
WTP: LAB-OFFICE-AP-0001  0-192.168.77.114:15246
    vdom             : root
    vap in user      : no
    wtp-id           : PU431F0000000002
    region-code      : A 
    name             : LAB-OFFICE-AP-0001
    mgmt_vlanid      : 0
    data-chan-sec    : clear-text
    mesh-uplink      : ethernet
    mesh-hop-count   : 0
    parent-wtp-id    : 
    software-version : PU431F-v7.0.6-build0159
    local-ip-addr   : 192.168.77.114
    board-mac        : 00:0c:e6:00:00:a0
    ble-mac          : 00:00:00:00:00:00
    join-time        : Tue Aug 18 22:05:42 2026
    connection-state : Connected
    image-download-progress: 0
WTP: LAB_AP431F_0002  0-192.168.77.141:5246
    vdom             : root
    vap in user      : no
    wtp-id           : PU431F0000000003
    region-code      : A 
    name             : LAB_AP431F_0002
    mgmt_vlanid      : 0
    data-chan-sec    : clear-text
    mesh-uplink      : ethernet
    mesh-hop-count   : 0
    parent-wtp-id    : 
    software-version : PU431F-v7.0.6-build0159
    local-ip-addr   : 192.168.77.141
    board-mac        : 00:0c:e6:00:01:a0
    ble-mac          : 00:00:00:00:00:00
    join-time        : Tue Aug 18 22:06:21 2026
    connection-state : Connected
    image-download-progress: 0
    last-failure     : 20 -- ECHO REQ is missing
    last-failure-param: N/A
    last-failure-time: Tue Aug 18 22:04:59 2026
  LLDP               : enabled (total 1)
    local port       : eth1
    chassis id       : mac 74:ac:b9:00:00:05
    sys name         : LAB-ACC-SW
    sys description  : UBNT-USL8L
    capability       : Bridge 
    port id          : Port
    port description : Port 2
    MAU oper type    : 
    ip               : fe80::76ac:b9ff
    vlan id          : 0
  SNMP               : disabled
  Temperature in Celsius: 1 (68)
"#;

    #[test]
    fn finds_every_access_point() {
        let aps = parse_wtp_status(WTP);
        assert_eq!(
            aps.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
            ["LAB_FAP231_0003", "LAB-OFFICE-AP-0001", "LAB_AP431F_0002"]
        );
    }

    #[test]
    fn reads_the_address_the_ap_is_actually_on() {
        // The address after the name is the control tunnel endpoint with a
        // port on it; `local-ip-addr` is the AP itself.
        let aps = parse_wtp_status(WTP);
        assert_eq!(aps[0].address.as_deref(), Some("192.168.77.110"));
        assert_eq!(aps[2].address.as_deref(), Some("192.168.77.141"));
    }

    #[test]
    fn reads_the_serial_and_state() {
        let aps = parse_wtp_status(WTP);
        assert_eq!(aps[0].serial.as_deref(), Some("FP231FTF00000001"));
        assert!(aps[0].connected);
        assert_eq!(
            aps[0].software_version.as_deref(),
            Some("FP231F-v7.4.6-build0771")
        );
    }

    #[test]
    fn finds_what_the_ap_is_plugged_into() {
        // This is the only evidence of that switch anywhere in the crawl: it
        // speaks no CDP, and the account cannot run diagnose.
        let up = parse_wtp_status(WTP)[0].uplink.clone().expect("an uplink");
        assert_eq!(up.short_name, "LAB-ACC-SW");
        assert_eq!(up.local_interface.as_deref(), Some("lan1"));
        assert_eq!(up.platform.as_deref(), Some("UBNT-USL8L"));
    }

    #[test]
    fn labels_the_link_with_the_port_a_human_can_find() {
        // "port id : Port" is not a port number and would label every link on
        // the switch identically; "port description : Port 3" is the socket.
        let up = parse_wtp_status(WTP)[0].uplink.clone().expect("an uplink");
        assert_eq!(up.remote_interface.as_deref(), Some("Port 3"));
        let other = parse_wtp_status(WTP)[2].uplink.clone().expect("an uplink");
        assert_eq!(other.remote_interface.as_deref(), Some("Port 2"));
    }

    /// A switch that names its ports in LLDP's port id, with the description
    /// somebody typed on the port beside it and the address it advertised.
    const WTP_NAMED_PORT: &str = r#"WTP: LAB-AP-LOBBY  0-192.0.2.41:5246
    vdom             : root
    wtp-id           : FP231FFAKE00001
    name             : LAB-AP-LOBBY
    software-version : FP231F-v7.4.6-build0771
    local-ip-addr   : 192.0.2.41
    board-mac        : 02:5e:00:00:00:41
    connection-state : Connected
  LLDP               : enabled (total 1)
    local port       : eth1
    chassis id       : mac 02:5e:00:00:00:05
    sys name         : SW1.example.net
    sys description  : Cisco IOS Software, C2960X Software (C2960X-UNIVERSALK9-M), V
    capability       : Bridge 
    port id          : Gi0/8
    port description : AP-LOBBY
    MAU oper type    : 1000BaseTFD - Four-pair Category 5 UTP, full duplex mode
    ip               : 192.0.2.7
    vlan id          : 0
  SNMP               : disabled
"#;

    #[test]
    fn a_port_id_that_names_the_port_is_the_port_and_the_address_is_kept() {
        let up = parse_wtp_status(WTP_NAMED_PORT)[0]
            .uplink
            .clone()
            .expect("an uplink");
        assert_eq!(up.remote_interface.as_deref(), Some("Gi0/8"));
        assert_eq!(
            up.addresses,
            [DeviceAddress {
                ip: "192.0.2.7".into(),
                interface: None,
                is_management: true
            }]
        );
        // A link-local address is nowhere to reach the switch, and the bare
        // word `Port` names no port: the description stays the port.
        let other = parse_wtp_status(WTP)[0].uplink.clone().expect("an uplink");
        assert_eq!(other.remote_interface.as_deref(), Some("Port 3"));
        assert!(other.addresses.is_empty(), "{:?}", other.addresses);
    }

    #[test]
    fn the_uplink_mac_is_kept_so_arp_can_resolve_it() {
        let up = parse_wtp_status(WTP)[0].uplink.clone().expect("an uplink");
        assert_eq!(
            up.chassis_id,
            crate::arp::normalise_mac("74:ac:b9:00:00:05")
        );
        assert_eq!(up.vendor.as_deref(), Some("Ubiquiti"));
    }

    #[test]
    fn an_ap_with_no_lldp_reports_no_uplink() {
        // Claiming one would invent a cable. The AP is still a real device
        // with a real address and belongs on the diagram.
        let aps = parse_wtp_status(WTP);
        assert_eq!(aps[1].uplink, None);
        assert_eq!(aps[1].address.as_deref(), Some("192.168.77.114"));
    }

    #[test]
    fn one_aps_uplink_does_not_leak_into_the_next() {
        // The LLDP block is indented under its AP and there is no marker
        // closing it. The AP between the two that have one is the test.
        let aps = parse_wtp_status(WTP);
        assert!(aps[0].uplink.is_some());
        assert!(aps[1].uplink.is_none());
        assert!(aps[2].uplink.is_some());
    }

    #[test]
    fn no_access_points_is_not_a_panic() {
        assert!(parse_wtp_status("").is_empty());
        assert!(parse_wtp_status("WTP: \n").is_empty());
    }
}

#[cfg(test)]
mod fortiswitch_tests {
    use super::*;

    /// The shapes are a FortiSwitch-224E's on 7.6.1; the values are invented.
    /// A real switch's VLAN names are a customer's own words.
    #[test]
    fn vlans_are_read_and_a_null_description_is_not_a_name() {
        let out = "\
== [ 210 ]
id: 210   description: Office
== [ 1118 ]
id: 1118   description: (null)
== [ 8 ]
id: 8   description: Lab-Eight
";
        let vlans = parse_switch_vlans(out);
        assert_eq!(vlans.len(), 3, "{vlans:#?}");
        assert_eq!((vlans[0].id, vlans[0].name.as_str()), (210, "Office"));
        // `(null)` is the switch saying there is no description. Taken
        // literally it would put a VLAN called "(null)" on the diagram.
        assert_eq!(vlans[1].id, 1118);
        assert_eq!(vlans[1].name, "", "a null description is not a name");
        assert_eq!(vlans[2].id, 8);
    }

    #[test]
    fn a_vlan_list_from_another_platform_is_not_read_as_a_fortiswitch_one() {
        // The Cisco table, which has no `id:` rows at all.
        let cisco = "VLAN Name                             Status    Ports\n1    default                          active    Gi1/0/1\n";
        assert!(parse_switch_vlans(cisco).is_empty());
        assert!(parse_switch_vlans("").is_empty());
    }

    #[test]
    fn an_empty_port_is_not_reported_as_connected() {
        // The trap: `status` is admin state, `link-status` is whether
        // anything is plugged in. Reading `status` would draw all 24 ports of
        // an empty switch as live.
        let out = "\
== [ port1 ]
name: port1    link-status: down   status: up
== [ port13 ]
name: port13    link-status: up   status: up
== [ port24 ]
name: port24    link-status: down   status: down
";
        let ports = parse_physical_ports(out);
        assert_eq!(ports.len(), 3, "{ports:#?}");
        assert_eq!(ports[0].port, "port1");
        assert_eq!(
            ports[0].status, "notconnect",
            "enabled but nothing plugged in"
        );
        assert_eq!(ports[1].status, "connected", "enabled and live");
        assert_eq!(ports[2].status, "disabled", "shut down by an administrator");
    }

    #[test]
    fn nothing_is_read_from_output_that_has_no_ports_in_it() {
        assert!(parse_physical_ports("").is_empty());
        assert!(
            parse_physical_ports("== [ port1 ]\n").is_empty(),
            "a banner alone is not a port"
        );
    }
}
