//! What a device reached only over SNMP says about its links and ports
//!
//! A device the crawl could not log into but could identify over SNMP used to
//! be drawn as a box with no links. The standard MIBs carry both halves of what
//! the SSH path reads from the CLI: LLDP-MIB its neighbours, and BRIDGE-MIB /
//! Q-BRIDGE-MIB the MAC addresses learned on its ports.
//!
//! **Written against measured tables, not the MIB alone** (structure only was
//! recorded, in the roadmap). What the lab devices actually returned decides
//! every rule here:
//!
//! * The management-address index is `…remIndex.subtype.len.a.b.c.d` on a
//!   Cisco and `…remIndex.subtype.a.b.c.d` — **no length byte** — on a
//!   FortiSwitch. Both are read. IPv6 is ignored, as the CLI parser ignores it,
//!   because the subnet filter is IPv4.
//! * A Cisco neighbour came back with an **empty system name**, so a neighbour
//!   is named by its chassis id when it has no name.
//! * Remote port ids are MACs as often as names, so a port id is rendered by
//!   its subtype, and a readable port description is preferred for the label.
//! * On a Cisco the forwarding table's port numbers are **bridge ports** and
//!   must go through `dot1dBasePortIfIndex`. A UniFi switch has no such table
//!   and its port numbers are interface indexes. Without the map, a port number
//!   is taken as an interface index only when **every** one of them is a known
//!   interface; otherwise nothing is guessed.
//! * A FortiSwitch's `dot1dTpFdbPort` is not the standard table — its index is
//!   a one-part counter, not a MAC — so any row whose index is not a MAC is
//!   refused rather than trusted by the table's name.
//! * Over SNMP a Cisco's forwarding table covers VLAN 1 only; every other
//!   VLAN's is read in that VLAN's own context (`community@vlan`, or the v3
//!   context `vlan-<id>`), for each VLAN CISCO-VTP-MIB lists as operational.
//!   From Cisco's documentation of community string indexing; not yet
//!   measured on a device.
//! * Q-BRIDGE indexes its forwarding table by filtering database, not by
//!   VLAN; `dot1qVlanFdbId` says which VLAN each database is, and a
//!   database several VLANs share names none of them.
//! * LLDP's local port number is not an interface index. Its port ID and
//!   description are looked up among the device's own interface names,
//!   descriptions and MACs; only what matches one names the port.

use std::collections::{BTreeSet, HashMap};
use std::net::Ipv4Addr;
use std::time::Duration;

use crate::crawl::AttachedDevice;
use crate::mac_table::MacEntry;
use crate::snmp::{SnmpAuth, SnmpError, Walked};
use crate::types::{DeviceAddress, Neighbor, Protocol};

/// `lldpRemEntry`; a column number is appended.
const LLDP_REM_ENTRY: &[u64] = &[1, 0, 8802, 1, 1, 2, 1, 4, 1, 1];
const LLDP_REM_MAN_ADDR_IF_SUBTYPE: &[u64] = &[1, 0, 8802, 1, 1, 2, 1, 4, 2, 1, 3];
const LLDP_LOC_PORT_ID_SUBTYPE: &[u64] = &[1, 0, 8802, 1, 1, 2, 1, 3, 7, 1, 2];
const LLDP_LOC_PORT_ID: &[u64] = &[1, 0, 8802, 1, 1, 2, 1, 3, 7, 1, 3];
const LLDP_LOC_PORT_DESC: &[u64] = &[1, 0, 8802, 1, 1, 2, 1, 3, 7, 1, 4];
const IF_NAME: &[u64] = &[1, 3, 6, 1, 2, 1, 31, 1, 1, 1, 1];
const IF_DESCR: &[u64] = &[1, 3, 6, 1, 2, 1, 2, 2, 1, 2];
const IF_PHYS_ADDRESS: &[u64] = &[1, 3, 6, 1, 2, 1, 2, 2, 1, 6];
/// `dot1qVlanFdbId`, indexed `timeMark.vlan`: the filtering database a VLAN learns into.
const DOT1Q_VLAN_FDB_ID: &[u64] = &[1, 3, 6, 1, 2, 1, 17, 7, 1, 4, 2, 1, 3];
/// CISCO-VTP-MIB `vtpVlanState`, indexed `domain.vlan`; 1 is operational.
const VTP_VLAN_STATE: &[u64] = &[1, 3, 6, 1, 4, 1, 9, 9, 46, 1, 3, 1, 1, 2];
/// VLANs a Catalyst keeps for FDDI and Token Ring, with no forwarding table.
const RESERVED_VLANS: std::ops::RangeInclusive<u16> = 1002..=1005;
/// At most this many VLANs' tables are read, one session each.
const MAX_VLAN_CONTEXTS: usize = 256;
const DOT1D_BASE_PORT_IF_INDEX: &[u64] = &[1, 3, 6, 1, 2, 1, 17, 1, 4, 1, 2];
const DOT1D_TP_FDB_PORT: &[u64] = &[1, 3, 6, 1, 2, 1, 17, 4, 3, 1, 2];
const DOT1D_TP_FDB_STATUS: &[u64] = &[1, 3, 6, 1, 2, 1, 17, 4, 3, 1, 3];
const DOT1Q_TP_FDB_PORT: &[u64] = &[1, 3, 6, 1, 2, 1, 17, 7, 1, 2, 2, 1, 2];
const DOT1Q_TP_FDB_STATUS: &[u64] = &[1, 3, 6, 1, 2, 1, 17, 7, 1, 2, 2, 1, 3];

/// Forwarding and neighbour tables can be large on a core switch.
const MAX_ROWS: usize = 16_384;

/// `dot1dTpFdbStatus` / `dot1qTpFdbStatus` for an address learned from traffic.
/// The others — `self`, `mgmt`, `invalid` — are not devices plugged in.
const FDB_STATUS_LEARNED: i64 = 3;

/// LLDP chassis and port id subtypes this renders specially.
const CHASSIS_MAC: i64 = 4;
const CHASSIS_NETWORK_ADDRESS: i64 = 5;
const PORT_MAC: i64 = 3;
const PORT_NETWORK_ADDRESS: i64 = 4;

/// One walked column: `(index after the column, value)`.
pub type Column = Vec<(String, Walked)>;

/// The LLDP-MIB columns a neighbour is built from.
#[derive(Debug, Default, Clone)]
pub struct LldpColumns {
    pub chassis_subtype: Column,
    pub chassis_id: Column,
    pub port_subtype: Column,
    pub port_id: Column,
    pub port_desc: Column,
    pub sys_name: Column,
    pub sys_desc: Column,
    pub caps_enabled: Column,
    pub man_addr: Column,
    pub loc_port_subtype: Column,
    pub loc_port_id: Column,
    pub loc_port_desc: Column,
    /// The device's own interfaces, which a local port is found among.
    pub if_name: Column,
    pub if_descr: Column,
    pub if_phys: Column,
}

/// The bridge columns attached devices are built from.
#[derive(Debug, Default, Clone)]
pub struct BridgeColumns {
    pub if_name: Column,
    pub base_port_if_index: Column,
    pub fdb_port: Column,
    pub fdb_status: Column,
    pub qfdb_port: Column,
    pub qfdb_status: Column,
    pub vlan_fdb_id: Column,
}

/// What a device reached over SNMP said about its links and ports.
#[derive(Debug, Default, Clone)]
pub struct SnmpTopology {
    pub neighbors: Vec<Neighbor>,
    pub mac_entries: Vec<MacEntry>,
    /// Whether the forwarding tables were read to their end, each VLAN's
    /// own among them where the device keeps them apart. Unset, an empty
    /// `mac_entries` may only not have been read.
    pub mac_table_read: bool,
    /// Whether the LLDP tables were read to their end. Unset, an empty
    /// `neighbors` may only not have been read.
    pub neighbors_read: bool,
}

/// Reads a device's LLDP and bridge tables over one session, with a credential
/// already known to work. Best effort per table: a table a device does not
/// implement comes back empty and costs nothing else.
pub async fn read_topology(
    host: &str,
    auth: &SnmpAuth,
    timeout: Duration,
) -> Result<SnmpTopology, SnmpError> {
    read_topology_on(host, 161, auth, timeout).await
}

/// The same, on a port of the caller's choosing (the tests run an agent
/// on a free port).
pub async fn read_topology_on(
    host: &str,
    port: u16,
    auth: &SnmpAuth,
    timeout: Duration,
) -> Result<SnmpTopology, SnmpError> {
    read_topology_watched(host, port, auth, timeout, None, &|_| {}).await
}

/// How many tables in a row an agent may leave unanswered before the rest
/// are not asked for. A table a device does not have is answered; silence
/// is an agent that has stopped answering, and each further table would
/// cost one more wait of the request's whole time limit.
const SILENT_TABLES_ALLOWED: u32 = 2;

/// The state of one device's read: when it must have ended, and how many
/// tables in a row its agent has met with silence.
struct Reader {
    timeout: Duration,
    deadline: Option<tokio::time::Instant>,
    silent: u32,
    /// The time ran out during a walk, whose rows were let go.
    late: bool,
}

impl Reader {
    /// Why no further table is asked for, when none is.
    fn stopped(&self) -> Option<&'static str> {
        if self.late
            || self
                .deadline
                .is_some_and(|at| tokio::time::Instant::now() >= at)
        {
            Some("the time one device may take ran out")
        } else if self.silent >= SILENT_TABLES_ALLOWED {
            Some("its agent stopped answering")
        } else {
            None
        }
    }

    /// One column, or nothing once the read has stopped. A walk the time
    /// runs out on gives nothing: half a column joined to whole ones would
    /// describe ports and neighbours that are not there.
    async fn column(&mut self, session: &mut snmp2::AsyncSession, oid: &[u64]) -> Column {
        if self.stopped().is_some() {
            return Column::new();
        }
        let walk = crate::snmp::walk_noting(session, oid, self.timeout, MAX_ROWS);
        let (rows, answered) = match self.deadline {
            Some(at) => match tokio::time::timeout_at(at, walk).await {
                Ok(read) => read,
                Err(_) => {
                    self.late = true;
                    return Column::new();
                }
            },
            None => walk.await,
        };
        self.silent = if answered { 0 } else { self.silent + 1 };
        rows
    }
}

/// [`read_topology_on`] for a caller that bounds and watches it: nothing is
/// asked after `deadline`, a group of tables the deadline falls in is left
/// out whole, an agent that stops answering is not asked table after table,
/// and `progress` hears what has been read after each group, so a caller
/// stopped part way holds it. Each group is one line in the debug log.
pub(crate) async fn read_topology_watched(
    host: &str,
    port: u16,
    auth: &SnmpAuth,
    timeout: Duration,
    deadline: Option<tokio::time::Instant>,
    progress: &(dyn Fn(&SnmpTopology) + Send + Sync),
) -> Result<SnmpTopology, SnmpError> {
    let mut session = Box::pin(crate::snmp::open_session(host, port, auth, timeout)).await?;
    let mut reader = Reader {
        timeout,
        deadline,
        silent: 0,
        late: false,
    };
    let mut read = SnmpTopology::default();
    // The forwarding tables first, so they are read as close as can be to
    // the ARP table the caller read just before.
    let mut bridge = BridgeColumns::default();
    let asked_for_bridge = reader.stopped().is_none();
    for (slot, oid) in [
        (&mut bridge.if_name, IF_NAME),
        (&mut bridge.base_port_if_index, DOT1D_BASE_PORT_IF_INDEX),
        (&mut bridge.fdb_port, DOT1D_TP_FDB_PORT),
        (&mut bridge.fdb_status, DOT1D_TP_FDB_STATUS),
        (&mut bridge.qfdb_port, DOT1Q_TP_FDB_PORT),
        (&mut bridge.qfdb_status, DOT1Q_TP_FDB_STATUS),
        (&mut bridge.vlan_fdb_id, DOT1Q_VLAN_FDB_ID),
    ] {
        *slot = reader.column(&mut session, oid).await;
    }
    if asked_for_bridge && !reader.late {
        read.mac_entries = fdb_entries(&bridge);
        crate::say!(
            crate::debuglog::Area::Snmp,
            "{host}: forwarding tables read, {} interface name(s), {} address(es) learned",
            bridge.if_name.len(),
            read.mac_entries.len(),
        );
        progress(&read);
    }
    let vlans = operational_vlans(&reader.column(&mut session, VTP_VLAN_STATE).await);
    let mut contexts = 0usize;
    for vlan in vlans {
        if reader.stopped().is_some() {
            break;
        }
        let Ok(mut s) = Box::pin(crate::snmp::open_vlan_session(
            host, port, auth, timeout, vlan,
        ))
        .await
        else {
            continue;
        };
        // An agent without community string indexing or VLAN contexts drops
        // every one of them unanswered; each would cost three timeouts, so
        // the first that is not answered ends the per-VLAN reads.
        if !crate::snmp::answers(&mut s, DOT1D_BASE_PORT_IF_INDEX, timeout).await {
            break;
        }
        let mut per = BridgeColumns {
            if_name: bridge.if_name.clone(),
            ..Default::default()
        };
        for (slot, oid) in [
            (&mut per.base_port_if_index, DOT1D_BASE_PORT_IF_INDEX),
            (&mut per.fdb_port, DOT1D_TP_FDB_PORT),
            (&mut per.fdb_status, DOT1D_TP_FDB_STATUS),
        ] {
            *slot = reader.column(&mut s, oid).await;
        }
        if reader.late {
            break;
        }
        contexts += 1;
        for e in fdb_entries_in(&per, Some(&vlan.to_string())) {
            // The same MAC and port read without a VLAN gives way to this
            // VLAN's row; the same row twice is kept once.
            if !read
                .mac_entries
                .iter()
                .any(|x| x.mac == e.mac && x.port == e.port && x.vlan == e.vlan)
            {
                read.mac_entries
                    .retain(|x| !(x.mac == e.mac && x.port == e.port && x.vlan.is_none()));
                read.mac_entries.push(e);
            }
        }
    }
    if contexts > 0 {
        crate::say!(
            crate::debuglog::Area::Snmp,
            "{host}: forwarding tables of {contexts} more VLAN(s) read, {} address(es) learned in all",
            read.mac_entries.len(),
        );
    }
    // Read to the end only where nothing stopped the read on the way: the
    // first tables and every VLAN's after them.
    if asked_for_bridge && reader.stopped().is_none() {
        read.mac_table_read = true;
    }
    if contexts > 0 || read.mac_table_read {
        progress(&read);
    }
    let rem = |n: u64| {
        let mut oid = LLDP_REM_ENTRY.to_vec();
        oid.push(n);
        oid
    };
    let mut lldp = LldpColumns {
        if_name: bridge.if_name.clone(),
        ..Default::default()
    };
    // Not asked for at all once the read has stopped: nothing is then said
    // of the device's neighbours, which is not the same as it having none.
    let asked_for_lldp = reader.stopped().is_none();
    for (slot, oid) in [
        (&mut lldp.chassis_subtype, rem(4)),
        (&mut lldp.chassis_id, rem(5)),
        (&mut lldp.port_subtype, rem(6)),
        (&mut lldp.port_id, rem(7)),
        (&mut lldp.port_desc, rem(8)),
        (&mut lldp.sys_name, rem(9)),
        (&mut lldp.sys_desc, rem(10)),
        (&mut lldp.caps_enabled, rem(12)),
        (&mut lldp.man_addr, LLDP_REM_MAN_ADDR_IF_SUBTYPE.to_vec()),
        (
            &mut lldp.loc_port_subtype,
            LLDP_LOC_PORT_ID_SUBTYPE.to_vec(),
        ),
        (&mut lldp.loc_port_id, LLDP_LOC_PORT_ID.to_vec()),
        (&mut lldp.loc_port_desc, LLDP_LOC_PORT_DESC.to_vec()),
        (&mut lldp.if_descr, IF_DESCR.to_vec()),
        (&mut lldp.if_phys, IF_PHYS_ADDRESS.to_vec()),
    ] {
        *slot = reader.column(&mut session, &oid).await;
    }
    if asked_for_lldp && !reader.late {
        read.neighbors = lldp_neighbors(&lldp);
        read.neighbors_read = reader.stopped().is_none();
        crate::say!(
            crate::debuglog::Area::Snmp,
            "{host}: LLDP tables read, {} neighbour(s)",
            read.neighbors.len(),
        );
        progress(&read);
    }
    if let Some(why) = reader.stopped() {
        crate::say!(
            crate::debuglog::Area::Snmp,
            "{host}: {why} before all its tables were read — kept {} neighbour(s) and {} learned address(es)",
            read.neighbors.len(),
            read.mac_entries.len(),
        );
    }
    Ok(read)
}

/// The VLANs CISCO-VTP-MIB lists as operational, other than VLAN 1 (whose
/// table the plain community already reads) and the reserved ones.
pub fn operational_vlans(state: &Column) -> Vec<u16> {
    let mut out: Vec<u16> = state
        .iter()
        .filter(|(_, v)| matches!(v, Walked::Int(1)))
        .filter_map(|(i, _)| i.rsplit('.').next()?.parse::<u16>().ok())
        .filter(|v| *v > 1 && !RESERVED_VLANS.contains(v) && *v < 4095)
        .collect();
    out.sort_unstable();
    out.dedup();
    out.truncate(MAX_VLAN_CONTEXTS);
    out
}

/// The local port an LLDP row was heard on, by the device's own tables:
/// the port ID where it is one of the device's interface names or MACs,
/// else the port description where it is one interface's name or
/// description, else the port ID as sent.
fn local_port_name(
    cols: &LldpColumns,
    local: &str,
    loc_subtype: &HashMap<&str, i64>,
    loc_id: &HashMap<&str, &[u8]>,
    loc_desc: &HashMap<&str, &[u8]>,
) -> Option<String> {
    let names: HashMap<&str, String> = cols
        .if_name
        .iter()
        .filter_map(|(i, v)| match v {
            Walked::Octets(b) => Some((i.as_str(), text(b)?)),
            _ => None,
        })
        .collect();
    let descrs: HashMap<&str, String> = cols
        .if_descr
        .iter()
        .filter_map(|(i, v)| match v {
            Walked::Octets(b) => Some((i.as_str(), text(b)?)),
            _ => None,
        })
        .collect();
    let name_of = |ifindex: &str| {
        names
            .get(ifindex)
            .cloned()
            .or_else(|| descrs.get(ifindex).cloned())
    };
    // One interface whose name or description is `t`.
    let by_text = |t: &str| -> Option<String> {
        let t = t.trim();
        let hits: BTreeSet<&str> = names
            .iter()
            .chain(descrs.iter())
            .filter(|(_, n)| n.eq_ignore_ascii_case(t))
            .map(|(i, _)| *i)
            .collect();
        match hits.len() {
            1 => hits.into_iter().next().and_then(name_of),
            _ => None,
        }
    };
    let id = loc_id.get(local).copied();
    let rendered = id.and_then(|b| {
        render_id(
            loc_subtype.get(local).copied(),
            b,
            PORT_MAC,
            PORT_NETWORK_ADDRESS,
        )
    });
    if loc_subtype.get(local) == Some(&PORT_MAC) {
        if let Some(mac) = id.filter(|b| b.len() == 6) {
            let hits: Vec<&str> = cols
                .if_phys
                .iter()
                .filter(|(_, v)| matches!(v, Walked::Octets(b) if b.as_slice() == mac))
                .map(|(i, _)| i.as_str())
                .collect();
            if let [one] = hits[..] {
                if let Some(n) = name_of(one) {
                    return Some(n);
                }
            }
        }
    }
    rendered
        .as_deref()
        .and_then(by_text)
        .or_else(|| {
            loc_desc
                .get(local)
                .and_then(|b| text(b))
                .as_deref()
                .and_then(by_text)
        })
        .or(rendered)
}

fn ints(col: &Column) -> HashMap<&str, i64> {
    col.iter()
        .filter_map(|(i, v)| match v {
            Walked::Int(n) => Some((i.as_str(), *n)),
            _ => None,
        })
        .collect()
}

fn octets(col: &Column) -> HashMap<&str, &[u8]> {
    col.iter()
        .filter_map(|(i, v)| match v {
            Walked::Octets(b) => Some((i.as_str(), b.as_slice())),
            _ => None,
        })
        .collect()
}

/// Printable text, trimmed; `None` for anything binary or empty.
fn text(bytes: &[u8]) -> Option<String> {
    let s = std::str::from_utf8(bytes).ok()?.trim();
    (!s.is_empty() && s.chars().all(|c| !c.is_control())).then(|| s.to_string())
}

fn mac_colons(bytes: &[u8]) -> Option<String> {
    (bytes.len() == 6).then(|| {
        bytes
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<Vec<_>>()
            .join(":")
    })
}

/// An LLDP network address: an IANA family byte (1 = IPv4), then the address.
fn network_address(bytes: &[u8]) -> Option<String> {
    match bytes {
        [1, a, b, c, d] => Some(Ipv4Addr::new(*a, *b, *c, *d).to_string()),
        _ => None,
    }
}

/// A chassis or port id, rendered by its subtype.
fn render_id(
    subtype: Option<i64>,
    bytes: &[u8],
    mac_subtype: i64,
    network_subtype: i64,
) -> Option<String> {
    match subtype {
        Some(s) if s == mac_subtype => mac_colons(bytes),
        Some(s) if s == network_subtype => network_address(bytes),
        _ => text(bytes).or_else(|| mac_colons(bytes)),
    }
}

/// LLDP's system-capabilities bitmap as the words the CLI shows, which is what
/// `classify` reads. Bit 0 is the most significant bit of the first octet.
fn capability_words(bits: &[u8]) -> Vec<String> {
    let b = bits.first().copied().unwrap_or(0);
    [
        (0x80, "Other"),
        (0x40, "Repeater"),
        (0x20, "Bridge"),
        (0x10, "WLAN Access Point"),
        (0x08, "Router"),
        (0x04, "Telephone"),
        (0x02, "DOCSIS Cable Device"),
        (0x01, "Station Only"),
    ]
    .iter()
    .filter(|(mask, _)| b & mask != 0)
    .map(|(_, word)| word.to_string())
    .collect()
}

/// A management-address row's neighbour key (`timeMark.localPort.remIndex`)
/// and IPv4 address, with or without the length byte before the address.
fn management_address(index: &str) -> Option<(String, Ipv4Addr)> {
    let parts: Vec<u32> = index
        .split('.')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    if parts.len() < 8 || parts[3] != 1 {
        return None;
    }
    let address = match &parts[4..] {
        [a, b, c, d] => [*a, *b, *c, *d],
        [4, a, b, c, d] => [*a, *b, *c, *d],
        _ => return None,
    };
    let o: Vec<u8> = address
        .iter()
        .map(|x| u8::try_from(*x).ok())
        .collect::<Option<_>>()?;
    Some((
        format!("{}.{}.{}", parts[0], parts[1], parts[2]),
        Ipv4Addr::new(o[0], o[1], o[2], o[3]),
    ))
}

/// Every LLDP neighbour, built the way `lldp::parse_lldp_detail` builds one
/// from the CLI, so the two paths produce the same kind of record.
pub fn lldp_neighbors(cols: &LldpColumns) -> Vec<Neighbor> {
    let chassis_subtype = ints(&cols.chassis_subtype);
    let chassis_id = octets(&cols.chassis_id);
    let port_subtype = ints(&cols.port_subtype);
    let port_id = octets(&cols.port_id);
    let port_desc = octets(&cols.port_desc);
    let sys_name = octets(&cols.sys_name);
    let sys_desc = octets(&cols.sys_desc);
    let caps = octets(&cols.caps_enabled);
    let loc_subtype = ints(&cols.loc_port_subtype);
    let loc_id = octets(&cols.loc_port_id);
    let loc_desc = octets(&cols.loc_port_desc);

    let mut addresses: HashMap<String, Vec<DeviceAddress>> = HashMap::new();
    for (index, _) in &cols.man_addr {
        if let Some((key, ip)) = management_address(index) {
            let list = addresses.entry(key).or_default();
            if !list.iter().any(|a| a.ip == ip.to_string()) {
                list.push(DeviceAddress::management(ip.to_string()));
            }
        }
    }

    // A neighbour is a `timeMark.localPort.remIndex` key present in either
    // the chassis or the name column.
    let keys: BTreeSet<&str> = chassis_id
        .keys()
        .chain(sys_name.keys())
        .copied()
        .filter(|k| k.split('.').count() == 3)
        .collect();

    let mut out = Vec::new();
    for key in keys {
        let chassis = chassis_id.get(key).and_then(|b| {
            render_id(
                chassis_subtype.get(key).copied(),
                b,
                CHASSIS_MAC,
                CHASSIS_NETWORK_ADDRESS,
            )
        });
        // An empty system name is common; the chassis id names it instead.
        let Some(device_id) = sys_name
            .get(key)
            .and_then(|b| text(b))
            .or_else(|| chassis.clone())
        else {
            continue;
        };
        let local_port = key.split('.').nth(1).unwrap_or("");
        let local_interface = local_port_name(cols, local_port, &loc_subtype, &loc_id, &loc_desc);
        let remote_port = port_id.get(key).and_then(|b| {
            render_id(
                port_subtype.get(key).copied(),
                b,
                PORT_MAC,
                PORT_NETWORK_ADDRESS,
            )
        });
        // A description is often a whole version banner. Its first line
        // that says anything is taken, and that line is what has to be
        // printable: judged whole, the line breaks made it "binary" and it
        // was thrown away before its first line could be had.
        let description = sys_desc
            .get(key)
            .and_then(|b| std::str::from_utf8(b).ok())
            .and_then(|d| d.lines().find(|l| !l.trim().is_empty()))
            .and_then(|l| text(l.as_bytes()));
        let capabilities = caps
            .get(key)
            .map(|b| capability_words(b))
            .unwrap_or_default();
        let platform = crate::lldp::platform_from_description(description.as_deref());
        let class = crate::classify::classify(
            crate::lldp::classing_words(description.as_deref()).as_deref(),
            &capabilities,
            description.as_deref(),
        );
        let vendor = match chassis_subtype.get(key) {
            Some(&CHASSIS_MAC) => chassis
                .as_deref()
                .and_then(crate::oui::vendor)
                .map(str::to_string),
            _ => None,
        };
        out.push(Neighbor {
            serial: None,
            short_name: crate::cdp::short_name(&device_id),
            device_id,
            addresses: addresses.remove(key).unwrap_or_default(),
            local_interface,
            // As the CLI parser does: a readable port description beats a port
            // id that is often a MAC.
            remote_interface: port_desc.get(key).and_then(|b| text(b)).or(remote_port),
            platform,
            capabilities,
            version: description,
            class,
            discovered_by: Protocol::Lldp,
            vendor,
            chassis_id: chassis,
            peer_mac: None,
            address_source: None,
        });
    }
    out
}

/// A six-octet MAC from index parts, as twelve lowercase hex digits. `None`
/// for anything that is not exactly a unicast MAC.
fn mac_from_parts(parts: &[&str]) -> Option<String> {
    if parts.len() != 6 {
        return None;
    }
    let bytes: Vec<u8> = parts
        .iter()
        .map(|p| p.parse::<u8>().ok())
        .collect::<Option<_>>()?;
    // The low bit of the first octet marks a multicast or broadcast address,
    // which is not a device plugged into a port.
    if bytes[0] & 1 == 1 || bytes.iter().all(|b| *b == 0) {
        return None;
    }
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Learned MAC addresses and the ports they were learned on.
pub fn fdb_entries(cols: &BridgeColumns) -> Vec<MacEntry> {
    fdb_entries_in(cols, None)
}

/// The filtering database each VLAN learns into, as `fdb id → VLAN`; a
/// database several VLANs share maps to none of them.
fn vlans_by_fdb(col: &Column) -> HashMap<String, Option<String>> {
    let mut out: HashMap<String, Option<String>> = HashMap::new();
    for (index, v) in col {
        let (Walked::Int(fdb), Some(vlan)) = (v, index.rsplit('.').next()) else {
            continue;
        };
        out.entry(fdb.to_string())
            .and_modify(|x| {
                if x.as_deref() != Some(vlan) {
                    *x = None;
                }
            })
            .or_insert_with(|| Some(vlan.to_string()));
    }
    out
}

/// The same, read in one VLAN's context: a plain BRIDGE-MIB row there is
/// that VLAN's.
pub fn fdb_entries_in(cols: &BridgeColumns, context_vlan: Option<&str>) -> Vec<MacEntry> {
    let names: HashMap<i64, String> = cols
        .if_name
        .iter()
        .filter_map(|(i, v)| match v {
            Walked::Octets(b) => Some((i.parse().ok()?, text(b)?)),
            _ => None,
        })
        .collect();
    let base: HashMap<i64, i64> = cols
        .base_port_if_index
        .iter()
        .filter_map(|(i, v)| match v {
            Walked::Int(n) => Some((i.parse().ok()?, *n)),
            _ => None,
        })
        .collect();
    let fdb_status = ints(&cols.fdb_status);
    let qfdb_status = ints(&cols.qfdb_status);
    let fdb_vlans = vlans_by_fdb(&cols.vlan_fdb_id);

    // (mac, bridge port, vlan) from both tables, refusing any row whose index
    // is not the table's MAC shape.
    let mut raw: Vec<(String, i64, Option<String>)> = Vec::new();
    for (index, value) in &cols.qfdb_port {
        let Walked::Int(port) = value else { continue };
        let parts: Vec<&str> = index.split('.').collect();
        if parts.len() != 7
            || qfdb_status
                .get(index.as_str())
                .is_some_and(|s| *s != FDB_STATUS_LEARNED)
        {
            continue;
        }
        if let Some(mac) = mac_from_parts(&parts[1..]) {
            // The index's first part is a filtering database, which is the
            // VLAN only where the device says so or says nothing.
            let vlan = if fdb_vlans.is_empty() {
                Some(parts[0].to_string())
            } else {
                fdb_vlans.get(parts[0]).cloned().flatten()
            };
            raw.push((mac, *port, vlan));
        }
    }
    for (index, value) in &cols.fdb_port {
        let Walked::Int(port) = value else { continue };
        let parts: Vec<&str> = index.split('.').collect();
        if fdb_status
            .get(index.as_str())
            .is_some_and(|s| *s != FDB_STATUS_LEARNED)
        {
            continue;
        }
        if let Some(mac) = mac_from_parts(&parts) {
            raw.push((mac, *port, context_vlan.map(str::to_string)));
        }
    }

    let ports: BTreeSet<i64> = raw.iter().map(|(_, p, _)| *p).filter(|p| *p != 0).collect();
    // No bridge-port map: a port number is an interface index only when every
    // one of them names a known interface. Otherwise nothing is guessed.
    let identity =
        base.is_empty() && !ports.is_empty() && ports.iter().all(|p| names.contains_key(p));
    let if_index = |port: i64| {
        if base.is_empty() {
            identity.then_some(port)
        } else {
            base.get(&port).copied()
        }
    };

    let mut out: Vec<MacEntry> = Vec::new();
    for (mac, port, vlan) in raw {
        if port == 0 {
            continue;
        }
        let Some(name) = if_index(port).and_then(|i| names.get(&i)) else {
            continue;
        };
        // The VLAN-aware row came first and carries the VLAN; a plain row for
        // the same MAC on the same port adds nothing.
        if out.iter().any(|e| e.mac == mac && &e.port == name) {
            continue;
        }
        out.push(MacEntry {
            mac,
            port: name.clone(),
            vlan,
        });
    }
    out
}

/// Attached devices from learned MACs, the way the SSH path builds them: ports
/// that lead to an LLDP neighbour are links, not attachments, and a port's
/// population says whether it is one device or another switch.
pub fn attached_devices(
    neighbors: &[Neighbor],
    entries: &[MacEntry],
    arp: &HashMap<String, String>,
) -> Vec<AttachedDevice> {
    let uplinks: Vec<&str> = neighbors
        .iter()
        .filter_map(|n| n.local_interface.as_deref())
        .collect();
    let population = crate::mac_table::count_by_port(entries);
    entries
        .iter()
        .filter(|e| {
            !uplinks
                .iter()
                .any(|u| crate::crawl::same_interface(u, &e.port))
        })
        .map(|e| {
            let vendor = crate::oui::vendor(&e.mac).map(str::to_string);
            AttachedDevice {
                address: arp.get(&e.mac).cloned(),
                // Nothing here logged in, so the OUI is the only
                // evidence there is. It names a class only where the maker
                // implies one and stays `None` otherwise — a wrong class is
                // worse than an absent one, because a wrong one is believed.
                class: vendor
                    .as_deref()
                    .and_then(crate::classify::class_from_vendor),
                vendor,
                port_population: population.get(&e.port).copied().unwrap_or(1),
                mac: e.mac.clone(),
                port: e.port.clone(),
                hostname: None,
                vlan: e.vlan.clone(),
                port_kind: crate::crawl::PortKind::SwitchPort,
                access_point: None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::DeviceClass;

    // Invented names, RFC 5737 addresses and made-up MACs, in the
    // shapes the lab devices returned.
    fn int(index: &str, n: i64) -> (String, Walked) {
        (index.to_string(), Walked::Int(n))
    }
    fn oct(index: &str, b: &[u8]) -> (String, Walked) {
        (index.to_string(), Walked::Octets(b.to_vec()))
    }
    const MAC_A: [u8; 6] = [0x00, 0x0c, 0x29, 0x00, 0x00, 0x01];
    const MAC_B: [u8; 6] = [0x00, 0x0c, 0x29, 0x00, 0x00, 0x02];

    /// Cisco-shaped: one neighbour named, one with an empty name, MAC and
    /// interface-name port ids, a management address with the length byte and
    /// an IPv6 one.
    fn cisco_lldp() -> LldpColumns {
        LldpColumns {
            chassis_subtype: vec![int("100.3.1", 4), int("100.5.2", 4)],
            chassis_id: vec![oct("100.3.1", &MAC_A), oct("100.5.2", &MAC_B)],
            port_subtype: vec![int("100.3.1", 5), int("100.5.2", 3)],
            port_id: vec![oct("100.3.1", b"Gi1/0/1"), oct("100.5.2", &MAC_B)],
            port_desc: vec![oct("100.5.2", b"uplink to core")],
            sys_name: vec![
                oct("100.3.1", b"LAB-DIST-1.example.test"),
                oct("100.5.2", b""),
            ],
            sys_desc: vec![oct("100.3.1", b"Cisco IOS Software, C9300 Software\nmore")],
            caps_enabled: vec![oct("100.3.1", &[0x28, 0x00]), oct("100.5.2", &[0x30, 0x00])],
            man_addr: vec![
                int("100.3.1.1.4.192.0.2.10", 2),
                int("100.5.2.2.16.32.1.13.184.0.0.0.0.0.0.0.0.0.0.0.1", 2),
            ],
            loc_port_subtype: vec![int("3", 5), int("5", 5)],
            loc_port_id: vec![oct("3", b"Gi1/0/24"), oct("5", b"Gi1/0/12")],
            ..Default::default()
        }
    }

    #[test]
    fn a_neighbour_is_named_linked_classified_and_addressed() {
        let n = lldp_neighbors(&cisco_lldp());
        let dist = n
            .iter()
            .find(|x| x.device_id == "LAB-DIST-1.example.test")
            .expect("named neighbour");
        assert_eq!(dist.short_name, "LAB-DIST-1");
        assert_eq!(dist.local_interface.as_deref(), Some("Gi1/0/24"));
        assert_eq!(dist.remote_interface.as_deref(), Some("Gi1/0/1"));
        assert_eq!(
            dist.class,
            DeviceClass::Switch,
            "bridge + router is a layer-3 switch"
        );
        assert_eq!(
            dist.addresses,
            vec![DeviceAddress::management("192.0.2.10")]
        );
        assert_eq!(dist.discovered_by, Protocol::Lldp);
        assert_eq!(dist.chassis_id.as_deref(), Some("00:0c:29:00:00:01"));
        assert!(dist.vendor.is_some(), "a MAC chassis id names its maker");
        // Its description is its version banner, of several lines: the
        // first is kept. The whole was once refused for its line break
        // before the first line could be taken, and the neighbour had no
        // description and no platform.
        assert_eq!(
            dist.version.as_deref(),
            Some("Cisco IOS Software, C9300 Software")
        );
        // Its platform is the model the banner names, not the software's
        // name that stands first in it.
        assert_eq!(dist.platform.as_deref(), Some("C9300"));
    }

    #[test]
    fn an_empty_name_falls_back_to_the_chassis_id_and_a_mac_port_to_its_description() {
        let n = lldp_neighbors(&cisco_lldp());
        let ap = n
            .iter()
            .find(|x| x.device_id == "00:0c:29:00:00:02")
            .expect("named by chassis id");
        assert_eq!(ap.remote_interface.as_deref(), Some("uplink to core"));
        assert_eq!(ap.class, DeviceClass::AccessPoint, "bridge + WLAN AP");
        assert!(
            ap.addresses.is_empty(),
            "an IPv6 management address is not used"
        );
    }

    #[test]
    fn a_management_address_without_its_length_byte_is_read_too() {
        let forti = LldpColumns {
            chassis_subtype: vec![int("136365976.24.1", 4)],
            chassis_id: vec![oct("136365976.24.1", &MAC_A)],
            port_subtype: vec![int("136365976.24.1", 5)],
            port_id: vec![oct("136365976.24.1", b"port9")],
            sys_name: vec![oct("136365976.24.1", b"LAB-SW-2")],
            man_addr: vec![int("136365976.24.1.1.192.0.2.20", 2)],
            loc_port_subtype: vec![int("24", 5)],
            loc_port_id: vec![oct("24", b"port24")],
            ..Default::default()
        };
        let n = lldp_neighbors(&forti);
        assert_eq!(n.len(), 1);
        assert_eq!(
            n[0].addresses,
            vec![DeviceAddress::management("192.0.2.20")]
        );
        assert_eq!(n[0].local_interface.as_deref(), Some("port24"));
    }

    #[test]
    fn capability_bits_become_the_words_the_classifier_reads() {
        assert_eq!(capability_words(&[0x28, 0]), vec!["Bridge", "Router"]);
        assert_eq!(
            capability_words(&[0x30, 0]),
            vec!["Bridge", "WLAN Access Point"]
        );
        assert_eq!(capability_words(&[0x01]), vec!["Station Only"]);
        assert!(capability_words(&[]).is_empty());
    }

    #[test]
    fn management_address_shapes() {
        assert_eq!(
            management_address("1.2.3.1.4.192.0.2.1").map(|(_, ip)| ip),
            Some(Ipv4Addr::new(192, 0, 2, 1))
        );
        assert_eq!(
            management_address("1.2.3.1.192.0.2.1")
                .map(|(k, _)| k)
                .as_deref(),
            Some("1.2.3")
        );
        assert_eq!(management_address("1.2.3.1.4.300.0.2.1"), None);
        assert_eq!(
            management_address("1.2.3.2.16.1.2.3.4.5.6.7.8.9.10.11.12.13.14.15.16"),
            None
        );
    }

    fn if_names(pairs: &[(&str, &str)]) -> Column {
        pairs.iter().map(|(i, n)| oct(i, n.as_bytes())).collect()
    }

    #[test]
    fn a_cisco_style_table_goes_through_the_bridge_port_map() {
        let cols = BridgeColumns {
            if_name: if_names(&[("10101", "Gi1/0/1"), ("10102", "Gi1/0/2")]),
            base_port_if_index: vec![int("1", 10101), int("2", 10102)],
            fdb_port: vec![
                int("0.12.41.0.0.1", 1),
                int("0.12.41.0.0.2", 2),
                int("0.12.41.0.0.3", 2), // the switch's own address
                int("1.0.94.0.0.1", 1),  // multicast
                int("0.12.41.0.0.4", 0), // port 0: not a port
            ],
            fdb_status: vec![
                int("0.12.41.0.0.1", 3),
                int("0.12.41.0.0.2", 3),
                int("0.12.41.0.0.3", 4),
            ],
            ..Default::default()
        };
        let got = fdb_entries(&cols);
        assert_eq!(
            got,
            vec![
                MacEntry {
                    mac: "000c29000001".into(),
                    port: "Gi1/0/1".into(),
                    vlan: None
                },
                MacEntry {
                    mac: "000c29000002".into(),
                    port: "Gi1/0/2".into(),
                    vlan: None
                },
            ]
        );
    }

    #[test]
    fn without_a_map_port_numbers_are_interfaces_only_when_all_of_them_are() {
        let unifi = BridgeColumns {
            if_name: if_names(&[("1", "eth0"), ("2", "eth1")]),
            fdb_port: vec![int("0.12.41.0.0.1", 1)],
            qfdb_port: vec![int("1.0.12.41.0.0.1", 1), int("1.0.12.41.0.0.2", 2)],
            ..Default::default()
        };
        let got = fdb_entries(&unifi);
        assert_eq!(
            got,
            vec![
                MacEntry {
                    mac: "000c29000001".into(),
                    port: "eth0".into(),
                    vlan: Some("1".into())
                },
                MacEntry {
                    mac: "000c29000002".into(),
                    port: "eth1".into(),
                    vlan: Some("1".into())
                },
            ],
            "the VLAN-aware row wins and the plain duplicate adds nothing"
        );

        let unknown = BridgeColumns {
            if_name: if_names(&[("1", "eth0")]),
            fdb_port: vec![int("0.12.41.0.0.1", 1), int("0.12.41.0.0.2", 7)],
            ..Default::default()
        };
        assert!(
            fdb_entries(&unknown).is_empty(),
            "port 7 is no interface, so none are guessed"
        );
    }

    #[test]
    fn a_forwarding_table_whose_index_is_not_a_mac_is_refused() {
        // FortiSwitch-shaped: a one-part counter where the MAC should be.
        let forti = BridgeColumns {
            if_name: if_names(&[("1", "port1")]),
            base_port_if_index: vec![int("1", 1)],
            fdb_port: (1..=50).map(|i| int(&i.to_string(), 1)).collect(),
            ..Default::default()
        };
        assert!(fdb_entries(&forti).is_empty());
    }

    #[test]
    fn attached_devices_skip_uplinks_and_count_each_port() {
        let neighbors = lldp_neighbors(&cisco_lldp()); // uplinks Gi1/0/24 and Gi1/0/12
        let entries = vec![
            MacEntry {
                mac: "000c29000001".into(),
                port: "Gi1/0/3".into(),
                vlan: None,
            },
            MacEntry {
                mac: "000c29000002".into(),
                port: "Gi1/0/24".into(),
                vlan: None,
            },
            MacEntry {
                mac: "000c29000005".into(),
                port: "Gi1/0/4".into(),
                vlan: Some("10".into()),
            },
            MacEntry {
                mac: "000c29000006".into(),
                port: "Gi1/0/4".into(),
                vlan: Some("10".into()),
            },
        ];
        let arp = HashMap::from([("000c29000001".to_string(), "192.0.2.50".to_string())]);
        let got = attached_devices(&neighbors, &entries, &arp);
        assert_eq!(
            got.len(),
            3,
            "the MAC behind the uplink is not attached here"
        );
        let one = got.iter().find(|a| a.port == "Gi1/0/3").unwrap();
        assert_eq!(
            (one.address.as_deref(), one.port_population),
            (Some("192.0.2.50"), 1)
        );
        assert!(got
            .iter()
            .filter(|a| a.port == "Gi1/0/4")
            .all(|a| a.port_population == 2));
    }
}
