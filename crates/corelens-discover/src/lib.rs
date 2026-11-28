//! Device discovery and configuration backup.
//!
//! Deliberately free of any Tauri dependency, for the same reason
//! `corelens-probe` is: everything security-critical here — credential
//! handling, command construction, the parsers that decide what to connect to
//! next — is testable with plain `cargo test` and none of the GTK/WebKit stack.
//!
//! The shape of a discovery run is deliberately three separate steps rather
//! than one:
//!
//!   1. **Discover.** Sweep and crawl, collecting everything reachable.
//!   2. **Filter.** Choose what you actually want out of it, by subnet,
//!      device class, name or address.
//!   3. **Build.** Turn what survived into a topology.
//!
//! Keeping them apart is what makes discovery on a real network usable: the
//! first step finds four hundred phones whether you want them or not, and the
//! decision about what to draw should not be buried inside the crawl.

pub mod arista;
pub mod arp;
pub mod awake;
pub mod asa;
pub mod bindings;
pub mod backup;
pub mod capture;
pub mod deviceinfo;
pub mod devicelinks;
pub mod ifmacs;
pub mod dialect;
pub mod cdp;
pub mod checks;
pub mod cli;
pub mod compare;
pub mod console;
pub mod comware;
pub mod crawl;
pub mod cumulus;
pub mod nvue;
pub mod defaultroute;
pub mod classify;
pub mod counters;
pub mod filter;
pub mod fortios;
pub mod gaia;
pub mod hop;
pub mod hostkeys;
pub mod huawei;
pub mod interfaces;
pub mod junos;
/// Who made a device, from its MAC. The table itself lives in
/// `corelens-probe`, because the ping sweep names its hits from it too
/// and this crate is the one that depends on that one.
pub use corelens_probe::oui;
pub mod reached;
pub mod snmp;
pub mod sonic;
pub mod snmp_topology;
pub mod snmp_collect;
pub mod snmp_backup;
pub mod sftp;
pub mod stacking;
pub mod subnetscan;
pub mod showcmd;
pub mod ssh;
pub mod lldp;
pub mod etherchannel;
pub mod mac_table;
pub mod pathcheck;
pub mod policyroutes;
pub mod ptr;
pub mod routeros;
pub mod routes;
pub mod seeds;
pub mod arubacx;
pub mod arubasw;
pub mod debuglog;
pub mod dell;
pub mod screen;
pub mod sessionlog;
pub mod otv;
pub mod p2p;
pub mod overlay;
pub mod panos;
pub mod vrftables;
pub mod stp;
pub mod support;
pub mod uptime;
pub mod vlans;
pub mod vyatta;
pub mod walkfile;
pub mod wlc;
#[cfg(test)]
mod parser_properties;
pub mod telnet;
pub mod trace;
pub mod types;
pub mod vault;

pub use backup::{backup_path, is_inside, safe_component, BackupKind, BackupPathError};
pub use capture::{count_changes, diff, list_captures, run_backups, BackupEvent, BackupOptions, BackupTarget, DiffLine};
pub use cli::{extract_output, find_prompt, find_prompt_on_screen, looks_like_config, Prompt};
pub use crawl::{crawl, CrawlEvent, CrawlFailure, CrawlOptions, CrawlResult, CrawledDevice};
pub use interfaces::{addresses_from, parse_ip_interface_brief, Interface};
pub use hostkeys::{changed_key_message, HostKeyStore, HostKeyVerdict};
pub use snmp::{identify, AuthKind, PrivKind, SnmpAuth, SnmpIdentity};
pub use ssh::{Credentials, Device, Secret, SshError, SshOptions, SshProgress};
pub use cdp::{parse_cdp_detail, short_name};
pub use classify::classify;
pub use filter::{count_by_class, DiscoveryFilter};
pub use lldp::parse_lldp_detail;
pub use types::{AddressPreference, DeviceAddress, DeviceClass, Neighbor, Protocol};
pub use vault::{create, open, seal, unlock, SealedSecret, VaultError, VaultHeader, VaultKey};
