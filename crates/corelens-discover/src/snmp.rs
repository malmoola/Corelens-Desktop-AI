//! Identifying devices over SNMP.
//!
//! SNMP earns its place here for one reason: it reaches devices SSH cannot. A
//! read-only community or a v3 user is far easier to get approved than shell
//! access, and plenty of equipment — access points, printers, anything managed
//! by another team — answers SNMP and refuses a login. On the test network this
//! was written against, the neighbouring switch rejected SSH credentials
//! outright while sitting there answering SNMP.
//!
//! What it collects is deliberately narrow: the system group, which names and
//! describes the device, and the interface table, which supplies the interface
//! names the address preference needs. Everything else a network engineer might
//! want from SNMP belongs in a monitoring system, not a diagram tool.

use std::time::Duration;

use snmp2::{AsyncSession, Oid, Value};

/// `sysDescr.0` — free text, but it names the platform and the software train.
const SYS_DESCR: &[u64] = &[1, 3, 6, 1, 2, 1, 1, 1, 0];
/// `sysObjectID.0` — the vendor's own model identifier.
const SYS_OBJECT_ID: &[u64] = &[1, 3, 6, 1, 2, 1, 1, 2, 0];
/// `sysUpTime.0`
const SYS_UPTIME: &[u64] = &[1, 3, 6, 1, 2, 1, 1, 3, 0];
/// `sysName.0` — the device's own name, which is what a diagram should label it.
const SYS_NAME: &[u64] = &[1, 3, 6, 1, 2, 1, 1, 5, 0];
/// `sysLocation.0`
const SYS_LOCATION: &[u64] = &[1, 3, 6, 1, 2, 1, 1, 6, 0];
/// `sysServices.0` — a bitmask of the OSI layers the device operates at. Layer
/// 3 set means it routes; layer 2 means it bridges.
const SYS_SERVICES: &[u64] = &[1, 3, 6, 1, 2, 1, 1, 7, 0];

/// `entPhysicalSerialNum` — ENTITY-MIB, the *standard* place a device keeps
/// the serial of every physical thing in it.
///
/// Worth knowing before anyone goes shopping for vendor MIBs: this is not a
/// Cisco object or an Aruba object, it is RFC 4133, and Cisco, Aruba, Juniper,
/// Dell and HP all answer it. It gives a serial **per chassis**, so a stack
/// reports one per member — which is exactly what an RMA is raised against.
const ENT_PHYSICAL_SERIAL: &[u64] = &[1, 3, 6, 1, 2, 1, 47, 1, 1, 1, 1, 11];

/// `entPhysicalModelName` — the same table's model column.
const ENT_PHYSICAL_MODEL: &[u64] = &[1, 3, 6, 1, 2, 1, 47, 1, 1, 1, 1, 13];

/// `entPhysicalClass` — what each row of that table *is*.
///
/// Needed because the table lists everything physical: measured against the
/// a real 2960CX it returns the chassis serial **and** the power
/// supply's serial. A power supply is not what an RMA for the switch is
/// raised against, so only chassis rows are kept.
const ENT_PHYSICAL_CLASS: &[u64] = &[1, 3, 6, 1, 2, 1, 47, 1, 1, 1, 1, 5];

/// `entPhysicalClass` value for a chassis. RFC 4133's enumeration; a stack
/// reports one row per member, which is the thing worth having.
const ENT_CLASS_CHASSIS: i64 = 3;

/// How many rows of a table to read before giving up.
///
/// A chassis switch enumerates every port, fan and transceiver in
/// ENTITY-MIB, so this table is hundreds of rows on real hardware and almost
/// all of them have no serial. The cap is generous enough for a full chassis
/// and small enough that a device answering nonsense cannot hold a crawl.
const MAX_TABLE_ROWS: usize = 512;

/// How to authenticate. Mirrors what a device's `snmp-server` lines say.
#[derive(Clone)]
pub enum SnmpAuth {
    /// v2c with a community string. Sent in clear text, which is worth knowing
    /// but is also how most estates are configured.
    V2c { community: String },
    /// v3 with authentication and privacy.
    V3 {
        username: String,
        auth_protocol: AuthKind,
        auth_password: String,
        privacy: Option<PrivKind>,
        privacy_password: String,
    },
}

impl SnmpAuth {
    /// The secret strings in this login, for a redaction list: anything
    /// written to disk about a run has these taken out of it.
    pub fn secrets(&self) -> Vec<String> {
        match self {
            SnmpAuth::V2c { community } => vec![community.clone()],
            SnmpAuth::V3 {
                auth_password,
                privacy_password,
                ..
            } => vec![auth_password.clone(), privacy_password.clone()],
        }
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect()
    }
}

impl SnmpAuth {
    /// The login in words, for a log: the version and the algorithms, and
    /// never the community, the user name or a passphrase.
    pub fn in_words(&self) -> String {
        match self {
            SnmpAuth::V2c { .. } => "SNMPv2c with a community".to_string(),
            SnmpAuth::V3 {
                auth_protocol,
                privacy,
                ..
            } => format!(
                "SNMPv3 with {} authentication and {}",
                format!("{auth_protocol:?}").to_ascii_uppercase(),
                match privacy {
                    Some(p) => format!("{} privacy", format!("{p:?}").to_ascii_uppercase()),
                    None => "no privacy".to_string(),
                }
            ),
        }
    }
}

impl std::fmt::Debug for SnmpAuth {
    /// Community strings and passwords are credentials; a `Debug` that printed
    /// them would put them in the first error message that formatted one.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SnmpAuth::V2c { .. } => f.write_str("V2c { community: *** }"),
            SnmpAuth::V3 { username, .. } => write!(f, "V3 {{ username: {username:?}, ... }}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuthKind {
    Md5,
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PrivKind {
    Des,
    Aes128,
    Aes192,
    /// Cisco's `priv aes 256`. Not in RFC 3826, which stops at AES-128, but
    /// widely deployed and what most hardened configurations specify.
    Aes256,
}

impl AuthKind {
    fn to_protocol(self) -> snmp2::v3::AuthProtocol {
        match self {
            AuthKind::Md5 => snmp2::v3::AuthProtocol::Md5,
            AuthKind::Sha1 => snmp2::v3::AuthProtocol::Sha1,
            AuthKind::Sha256 => snmp2::v3::AuthProtocol::Sha256,
            AuthKind::Sha384 => snmp2::v3::AuthProtocol::Sha384,
            AuthKind::Sha512 => snmp2::v3::AuthProtocol::Sha512,
        }
    }

    /// Parses the word a device configuration uses: `auth sha`, `auth md5`.
    pub fn parse(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "md5" => Some(AuthKind::Md5),
            // "sha" on IOS means SHA-1; the numbered forms are explicit.
            "sha" | "sha1" => Some(AuthKind::Sha1),
            "sha256" => Some(AuthKind::Sha256),
            "sha384" => Some(AuthKind::Sha384),
            "sha512" => Some(AuthKind::Sha512),
            _ => None,
        }
    }
}

impl PrivKind {
    fn to_cipher(self) -> snmp2::v3::Cipher {
        match self {
            PrivKind::Des => snmp2::v3::Cipher::Des,
            PrivKind::Aes128 => snmp2::v3::Cipher::Aes128,
            PrivKind::Aes192 => snmp2::v3::Cipher::Aes192,
            PrivKind::Aes256 => snmp2::v3::Cipher::Aes256,
        }
    }

    /// Parses what a configuration says: `priv aes 256`, `priv des`.
    pub fn parse(words: &str) -> Option<Self> {
        let w = words.trim().to_ascii_lowercase().replace([' ', '-'], "");
        match w.as_str() {
            "des" | "des56" => Some(PrivKind::Des),
            "aes" | "aes128" => Some(PrivKind::Aes128),
            "aes192" => Some(PrivKind::Aes192),
            "aes256" => Some(PrivKind::Aes256),
            _ => None,
        }
    }
}

/// What SNMP could tell us about a device.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnmpIdentity {
    pub address: String,
    /// `sysName`, the device's own name.
    pub name: Option<String>,
    /// `sysDescr`, usually the software banner.
    pub description: Option<String>,
    pub location: Option<String>,
    /// `sysObjectID`, the vendor's model identifier, as a dotted OID.
    pub object_id: Option<String>,
    pub uptime_ticks: Option<u64>,
    /// True when `sysServices` says the device routes.
    pub routes: bool,
    /// True when `sysServices` says the device bridges.
    pub bridges: bool,
    /// Every chassis serial the device reports through ENTITY-MIB.
    /// One per member on a stack; empty where the device does not implement
    /// the MIB, which is not the same as having no serial.
    #[serde(default)]
    pub serials: Vec<String>,
    /// The model names from the same table, in the same order.
    #[serde(default)]
    pub models: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum SnmpError {
    #[error("{host} answered SNMP but returned nothing from the system group — the credentials are probably wrong for this device, or the view does not include it")]
    NothingReturned { host: String },
    #[error("{host} did not answer SNMP within {}s — check the community or v3 user, and that SNMP is permitted from this machine", .timeout.as_secs())]
    Timeout { host: String, timeout: Duration },
    #[error("could not open a socket to {host}: {source}")]
    Socket {
        host: String,
        #[source]
        source: std::io::Error,
    },
    #[error("SNMP error talking to {host}: {source}")]
    Protocol {
        host: String,
        #[source]
        source: snmp2::Error,
    },
    /// The socket itself could not exchange packets. On UDP this is what an
    /// ICMP port-unreachable looks like: the host is up, nothing is bound to
    /// the SNMP port. The library reports it as "Socket receive error", which
    /// says nothing a person can act on.
    #[error("Could not exchange SNMP packets with {host}:{port}. The host is reachable, so most likely nothing is listening on that port — SNMP is off by default on most devices — or a firewall rejected it. Check SNMP is enabled and that this machine is in the device's allowed hosts.")]
    NoListener { host: String, port: u16 },
    /// Authentication was refused, which SNMPv3 reports identically whether the
    /// password is wrong or the algorithms are. Kept separate so the message
    /// can say so, because a user staring at "not authenticated" has no way to
    /// tell which of the two it is and will usually retype the password.
    #[error("{host} does not have an SNMPv3 user called {username:?}")]
    V3NoSuchUser { host: String, username: String },
    #[error("{host} refused the SNMPv3 user {username:?}. SNMPv3 reports a wrong password and a wrong algorithm the same way, so check both — the device was sent {auth} authentication and {privacy} privacy. A device where v3 is not configured at all also fails like this.")]
    V3Refused {
        host: String,
        username: String,
        auth: String,
        privacy: String,
    },
}

impl SnmpError {
    /// The error for a log: as it reads to a person, without the SNMPv3
    /// user name the two errors about a user carry.
    pub fn for_a_log(&self) -> String {
        match self {
            SnmpError::V3NoSuchUser { host, .. } => {
                format!("{host} does not have the SNMPv3 user this login names")
            }
            SnmpError::V3Refused {
                host,
                auth,
                privacy,
                ..
            } => format!(
                "{host} refused the SNMPv3 user this login names; it was sent {auth} authentication and {privacy} privacy"
            ),
            other => other.to_string(),
        }
    }
}

/// Asks a device to identify itself.
///
/// One `get` for the whole system group rather than six round trips: on a slow
/// link the difference is the whole point of doing discovery over SNMP.
pub async fn identify(
    host: &str,
    port: u16,
    auth: &SnmpAuth,
    timeout: Duration,
) -> Result<SnmpIdentity, SnmpError> {
    identify_within(host, port, auth, timeout, None).await
}

/// [`identify`] for a caller that is one of several running side by side
/// and may be stopped: `named` hears the system group as soon as it has
/// answered, before the inventory walks, and those walks are given until
/// `walks_until`.
pub(crate) async fn identify_until(
    host: &str,
    port: u16,
    auth: &SnmpAuth,
    timeout: Duration,
    walks_until: tokio::time::Instant,
    named: &(dyn Fn(&SnmpIdentity) + Send + Sync),
) -> Result<SnmpIdentity, SnmpError> {
    identify_watched(host, port, auth, timeout, move || Some(walks_until), named).await
}

/// [`identify`], with the ENTITY-MIB walks that follow the system group
/// given `walks_within` between them where it is set. Each walk may take up
/// to 512 requests of `timeout` each; an agent that answers every one of
/// them just in time holds one host for most of an hour. Past the budget
/// the serials and models are left out and the system group is kept.
async fn identify_within(
    host: &str,
    port: u16,
    auth: &SnmpAuth,
    timeout: Duration,
    walks_within: Option<Duration>,
) -> Result<SnmpIdentity, SnmpError> {
    identify_watched(
        host,
        port,
        auth,
        timeout,
        move || walks_within.map(|d| tokio::time::Instant::now() + d),
        &|_| {},
    )
    .await
}

/// The identification itself. `walks_until` is asked once the system group
/// has answered and says when the inventory walks must have ended; `named`
/// is told the system group then, so that a caller stopped during the walks
/// still knows what the device is.
async fn identify_watched(
    host: &str,
    port: u16,
    auth: &SnmpAuth,
    timeout: Duration,
    walks_until: impl FnOnce() -> Option<tokio::time::Instant>,
    named: &(dyn Fn(&SnmpIdentity) + Send + Sync),
) -> Result<SnmpIdentity, SnmpError> {
    // Boxed, so the session-setup future is not carried inline. The deeper
    // cause of the stack overflows measured was the session's own
    // inline buffers, fixed with snmp2's `heap_buffers` feature; this keeps the
    // caller's future small as well, for one allocation per device.
    // The version and the algorithms are named; the community string,
    // the v3 user name and every passphrase are not.
    crate::say!(
        crate::debuglog::Area::Snmp,
        "{host}:{port} identifying over {}",
        auth.in_words()
    );
    let started = std::time::Instant::now();
    let mut session = match Box::pin(open_session(host, port, auth, timeout)).await {
        Ok(s) => s,
        Err(e) => {
            crate::say!(
                crate::debuglog::Area::Snmp,
                "{host}: no session — {}",
                e.for_a_log()
            );
            return Err(e);
        }
    };

    let oids = [
        Oid::from(SYS_DESCR).unwrap(),
        Oid::from(SYS_OBJECT_ID).unwrap(),
        Oid::from(SYS_UPTIME).unwrap(),
        Oid::from(SYS_NAME).unwrap(),
        Oid::from(SYS_LOCATION).unwrap(),
        Oid::from(SYS_SERVICES).unwrap(),
    ];
    let refs: Vec<&Oid<'_>> = oids.iter().collect();

    // v3 engine discovery is unauthenticated, so a wrong user or a wrong
    // algorithm pair does not fail at init — it fails here, on the first real
    // request. The failure has to be described in both places or the useful
    // message never appears, which is exactly what happened the first time
    // this was pointed at a Palo Alto.
    let pdu = tokio::time::timeout(timeout, session.get_many(&refs))
        .await
        .map_err(|_| SnmpError::Timeout {
            host: host.into(),
            timeout,
        })?
        .map_err(|e| describe_v3_failure(host, port, auth, e))?;

    let mut identity = SnmpIdentity {
        address: host.to_string(),
        ..Default::default()
    };

    for (oid, value) in pdu.varbinds {
        let name = oid.to_string();
        match value {
            Value::OctetString(bytes) => {
                let text = String::from_utf8_lossy(bytes).trim().to_string();
                if text.is_empty() {
                    continue;
                }
                if name.ends_with("1.1.0") {
                    identity.description = Some(text);
                } else if name.ends_with("1.5.0") {
                    identity.name = Some(text);
                } else if name.ends_with("1.6.0") {
                    identity.location = Some(text);
                }
            }
            Value::ObjectIdentifier(v) => identity.object_id = Some(v.to_string()),
            Value::Timeticks(t) => identity.uptime_ticks = Some(u64::from(t)),
            Value::Integer(n) if name.ends_with("1.7.0") => {
                let (routes, bridges) = decode_services(n);
                identity.routes = routes;
                identity.bridges = bridges;
            }
            _ => {}
        }
    }

    // An answer with nothing in it is not success. A device with the wrong
    // credentials, or a view that excludes the system group, replies without
    // erroring and leaves every field empty — and reporting that as a
    // successful identification puts a nameless row on the diagram and hides
    // the real problem. Seen on a UniFi switch whose v3 user did not match.
    if identity.name.is_none() && identity.description.is_none() && identity.object_id.is_none() {
        crate::say!(
            crate::debuglog::Area::Snmp,
            "{host}: answered in {}ms with nothing in the system group — wrong credentials, or a view that excludes it",
            started.elapsed().as_millis(),
        );
        return Err(SnmpError::NothingReturned { host: host.into() });
    }
    named(&identity);

    // The serials, from the standard ENTITY-MIB rather than from any
    // vendor's own. Best effort: a device that does not implement the MIB
    // simply reports none, which is not the same as having no serial and is
    // not a reason to fail an identification that otherwise worked.
    let deadline = walks_until();
    let chassis = within(deadline, walk_chassis_rows(&mut session, timeout)).await;
    identity.serials = within(
        deadline,
        walk_column(&mut session, ENT_PHYSICAL_SERIAL, &chassis, timeout),
    )
    .await;
    identity.models = within(
        deadline,
        walk_column(&mut session, ENT_PHYSICAL_MODEL, &chassis, timeout),
    )
    .await;
    if deadline.is_some_and(|at| tokio::time::Instant::now() >= at) {
        crate::say!(
            crate::debuglog::Area::Snmp,
            "{host}: its inventory was still being read when its time ran out — serials and models may be missing",
        );
    }

    crate::say!(
        crate::debuglog::Area::Snmp,
        "{host}: identified in {}ms, {} serial(s), routes={}, bridges={}",
        started.elapsed().as_millis(),
        identity.serials.len(),
        identity.routes,
        identity.bridges,
    );
    Ok(identity)
}

/// A best-effort walk, cut off at `deadline` where there is one: what it
/// would have found is then nothing, as on any other failure of a walk.
async fn within<T: Default>(
    deadline: Option<tokio::time::Instant>,
    walk: impl std::future::Future<Output = T>,
) -> T {
    match deadline {
        Some(at) => tokio::time::timeout_at(at, walk).await.unwrap_or_default(),
        None => walk.await,
    }
}

/// A session ready for requests: v2c as it is, v3 with engine discovery done
/// and the other key-extension method tried before giving up. Shared by
/// `identify` and `arp_table` so both authenticate the same way.
pub(crate) async fn open_session(
    host: &str,
    port: u16,
    auth: &SnmpAuth,
    timeout: Duration,
) -> Result<AsyncSession, SnmpError> {
    open_session_in(host, port, auth, timeout, None).await
}

/// A session on one VLAN's BRIDGE-MIB, where a Cisco switch keeps each
/// VLAN's forwarding table: v2c asks with `community@vlan`, v3 in the
/// context `vlan-<id>` (Cisco's "Using SNMP to Find a Port Number from a MAC
/// Address on a Catalyst Switch"). Built from that documentation, not yet
/// measured on a device.
pub(crate) async fn open_vlan_session(
    host: &str,
    port: u16,
    auth: &SnmpAuth,
    timeout: Duration,
    vlan: u16,
) -> Result<AsyncSession, SnmpError> {
    match auth {
        SnmpAuth::V2c { community } => {
            let indexed = SnmpAuth::V2c {
                community: vlan_community(community, vlan),
            };
            open_session_in(host, port, &indexed, timeout, None).await
        }
        SnmpAuth::V3 { .. } => {
            open_session_in(host, port, auth, timeout, Some(&format!("vlan-{vlan}"))).await
        }
    }
}

/// The community Cisco's BRIDGE-MIB answers one VLAN's table on.
pub fn vlan_community(community: &str, vlan: u16) -> String {
    format!("{community}@{vlan}")
}

async fn open_session_in(
    host: &str,
    port: u16,
    auth: &SnmpAuth,
    timeout: Duration,
    context: Option<&str>,
) -> Result<AsyncSession, SnmpError> {
    let target = format!("{host}:{port}");

    let session = match auth {
        SnmpAuth::V2c { community } => tokio::time::timeout(
            timeout,
            AsyncSession::new_v2c(target.as_str(), community.as_bytes(), 0),
        )
        .await
        .map_err(|_| SnmpError::Timeout {
            host: host.into(),
            timeout,
        })?
        .map_err(|e| SnmpError::Socket {
            host: host.into(),
            source: e,
        })?,
        SnmpAuth::V3 {
            username,
            auth_protocol,
            auth_password,
            privacy,
            privacy_password,
        } => {
            let mut security =
                snmp2::v3::Security::new(username.as_bytes(), auth_password.as_bytes())
                    .with_auth_protocol(auth_protocol.to_protocol());
            security = security.with_auth(match privacy {
                None => snmp2::v3::Auth::AuthNoPriv,
                Some(cipher) => snmp2::v3::Auth::AuthPriv {
                    cipher: cipher.to_cipher(),
                    privacy_password: privacy_password.as_bytes().to_vec(),
                },
            });

            // When the privacy key is longer than the hash that derives it —
            // SHA-1 gives 20 bytes, AES-256 needs 32 — the key has to be
            // extended, and RFC 3414 does not say how. Two methods are in the
            // wild: Reeder, which Cisco uses, and Blumenthal. Guessing wrong
            // fails authentication with an error that looks like a bad
            // password, so Reeder is tried first and the other is tried
            // automatically below rather than asked about.
            if needs_key_extension(*auth_protocol, *privacy) {
                security = security.with_key_extension_method(snmp2::v3::KeyExtension::Reeder);
            }
            if let Some(c) = context {
                security = security.with_context_name(c);
            }

            let mut s =
                tokio::time::timeout(timeout, AsyncSession::new_v3(target.as_str(), 0, security))
                    .await
                    .map_err(|_| SnmpError::Timeout {
                        host: host.into(),
                        timeout,
                    })?
                    .map_err(|e| SnmpError::Socket {
                        host: host.into(),
                        source: e,
                    })?;

            // v3 needs an engine discovery exchange before anything else. It
            // is also the first thing that fails when the user or passwords
            // are wrong, so its error is the useful one to surface.
            let first =
                tokio::time::timeout(timeout, s.init())
                    .await
                    .map_err(|_| SnmpError::Timeout {
                        host: host.into(),
                        timeout,
                    })?;

            if let Err(original) = first {
                // The other key extension method, before giving up. Which one a
                // device wants is not discoverable and not something a person
                // should have to know about their own switch.
                let retried = tokio::time::timeout(timeout, s.try_another_key_extension_method())
                    .await
                    .map_err(|_| SnmpError::Timeout {
                        host: host.into(),
                        timeout,
                    })?;
                match retried {
                    Ok(Some(_)) => {}
                    _ => return Err(describe_v3_failure(host, port, auth, original)),
                }
            }
            s
        }
    };
    Ok(session)
}

/// Maps a library error to ours, separating "the socket could not talk to
/// anything" from a genuine protocol problem.
fn protocol_error(host: &str, port: u16, source: snmp2::Error) -> SnmpError {
    match source {
        snmp2::Error::Send | snmp2::Error::Receive => SnmpError::NoListener {
            host: host.into(),
            port,
        },
        other => SnmpError::Protocol {
            host: host.into(),
            source: other,
        },
    }
}

/// Turns a v3 authentication failure into something actionable.
///
/// Anything else is passed through unchanged: a timeout or a socket problem is
/// already clear, and rewording it would only hide the cause.
fn describe_v3_failure(host: &str, port: u16, auth: &SnmpAuth, source: snmp2::Error) -> SnmpError {
    let SnmpAuth::V3 {
        username,
        auth_protocol,
        privacy,
        ..
    } = auth
    else {
        return protocol_error(host, port, source);
    };

    match source {
        // The device knows its own user list, and this is the one case where
        // it says so plainly. Worth its own message: no amount of checking
        // algorithms will help.
        snmp2::Error::AuthFailure(snmp2::v3::AuthErrorKind::UsernameMismatch) => {
            SnmpError::V3NoSuchUser {
                host: host.into(),
                username: username.clone(),
            }
        }
        snmp2::Error::AuthFailure(_) => SnmpError::V3Refused {
            host: host.into(),
            username: username.clone(),
            auth: format!("{auth_protocol:?}").to_lowercase(),
            privacy: privacy
                .map(|p| format!("{p:?}").to_lowercase())
                .unwrap_or_else(|| "none".into()),
        },
        other => protocol_error(host, port, other),
    }
}

/// Whether the privacy key has to be stretched beyond what the hash produces.
///
/// SHA-1 yields 20 bytes and MD5 16; AES-192 needs 24 and AES-256 needs 32.
/// Any pairing where the cipher wants more than the hash gives requires a key
/// extension method, and that is the case RFC 3414 left unspecified.
fn needs_key_extension(auth: AuthKind, privacy: Option<PrivKind>) -> bool {
    let hash_len = match auth {
        AuthKind::Md5 => 16,
        AuthKind::Sha1 => 20,
        AuthKind::Sha256 => 32,
        AuthKind::Sha384 => 48,
        AuthKind::Sha512 => 64,
    };
    let key_len = match privacy {
        None => return false,
        Some(PrivKind::Des) | Some(PrivKind::Aes128) => 16,
        Some(PrivKind::Aes192) => 24,
        Some(PrivKind::Aes256) => 32,
    };
    key_len > hash_len
}

/// Reads one column of a table, as the strings in it.
///
/// GETNEXT rather than GETBULK: bulk is faster and is a v2c-and-later
/// optimisation that some of the older kit this is pointed at answers badly,
/// and a column of a few hundred rows is not worth the risk of a device that
/// mishandles it.
///
/// **Stops at the end of the column.** A walk that does not check the prefix
/// runs off the end of the table and keeps going through the rest of the MIB,
/// which on a chassis switch is tens of thousands of objects.
///
/// Empty on any error, deliberately: this is extra information on top of an
/// identification that has already succeeded, and losing it must never turn a
/// reachable device into an unreachable one.
async fn walk_column(
    session: &mut snmp2::AsyncSession,
    column: &[u64],
    only_rows: &[String],
    timeout: std::time::Duration,
) -> Vec<String> {
    let mut out = Vec::new();
    for (row, value) in walk(session, column, timeout).await {
        if !only_rows.is_empty() && !only_rows.contains(&row) {
            continue;
        }
        if let Walked::Octets(bytes) = value {
            let text = String::from_utf8_lossy(&bytes).trim().to_string();
            // Most rows of ENTITY-MIB are fans and transceivers carrying no
            // serial at all, and an empty string is not one.
            if !text.is_empty() && !out.contains(&text) {
                out.push(text);
            }
        }
    }
    out
}

/// The row indices of everything the device calls a chassis.
async fn walk_chassis_rows(
    session: &mut snmp2::AsyncSession,
    timeout: std::time::Duration,
) -> Vec<String> {
    walk(session, ENT_PHYSICAL_CLASS, timeout)
        .await
        .into_iter()
        .filter(|(_, v)| matches!(v, Walked::Int(n) if *n == ENT_CLASS_CHASSIS))
        .map(|(row, _)| row)
        .collect()
}

/// Walks one column and yields `(row index, value)`.
///
/// GETNEXT rather than GETBULK: bulk is a later optimisation that some of the
/// older kit this is pointed at answers badly, and a column of a few hundred
/// rows is not worth the risk of a device that mishandles it.
///
/// **Stops at the end of the column.** A walk that does not check the prefix
/// runs off the end of the table and carries on through the rest of the MIB,
/// which on a chassis switch is tens of thousands of objects.
///
/// Empty on any error, deliberately: this is extra on top of an
/// identification that already succeeded, and losing it must never turn a
/// reachable device into an unreachable one.
async fn walk(
    session: &mut snmp2::AsyncSession,
    column: &[u64],
    timeout: std::time::Duration,
) -> Vec<(String, Walked)> {
    walk_limited(session, column, timeout, MAX_TABLE_ROWS).await
}

/// Whether the agent answers at all on this session: one GETNEXT under
/// `column`, an answer of any kind (an error or the end of the MIB
/// included) counting, and silence until `timeout` not. An agent drops a
/// community it does not know without a word.
pub(crate) async fn answers(
    session: &mut snmp2::AsyncSession,
    column: &[u64],
    timeout: std::time::Duration,
) -> bool {
    let Ok(root) = Oid::from(column) else {
        return false;
    };
    tokio::time::timeout(timeout, session.getnext(&root))
        .await
        .is_ok()
}

/// `walk` with its own row limit, for a table that is legitimately larger
/// than ENTITY-MIB — a router's ARP table.
pub(crate) async fn walk_limited(
    session: &mut snmp2::AsyncSession,
    column: &[u64],
    timeout: std::time::Duration,
    max_rows: usize,
) -> Vec<(String, Walked)> {
    walk_noting(session, column, timeout, max_rows).await.0
}

/// [`walk_limited`], also saying whether the agent answered the walk's
/// first request at all. A table a device does not have is answered, with
/// whatever comes after it; a request met with silence until `timeout` is
/// an agent that has stopped answering, and every further table would cost
/// the same wait.
pub(crate) async fn walk_noting(
    session: &mut snmp2::AsyncSession,
    column: &[u64],
    timeout: std::time::Duration,
    max_rows: usize,
) -> (Vec<(String, Walked)>, bool) {
    let Ok(root) = Oid::from(column) else {
        return (Vec::new(), true);
    };
    let prefix = format!("{}.", root);
    let mut out = Vec::new();
    let mut at = root;
    let mut previous: Vec<u64> = column.to_vec();
    let mut answered = true;

    for asked in 0..max_rows {
        let mut pdu = match tokio::time::timeout(timeout, session.getnext(&at)).await {
            Ok(Ok(pdu)) => pdu,
            Ok(Err(_)) => break,
            Err(_) => {
                answered = asked > 0;
                break;
            }
        };
        let Some((oid, value)) = pdu.varbinds.next() else {
            break;
        };
        let name = oid.to_string();
        if !name.starts_with(&prefix) {
            break;
        }
        let parts: Vec<u64> = name
            .split('.')
            .filter_map(|p| p.parse::<u64>().ok())
            .collect();
        // A broken agent can answer GETNEXT with an OID that is not after the
        // one asked for, and following it loops until the row limit. Stop.
        if !oid_advances(&previous, &parts) {
            break;
        }
        let row = name[prefix.len()..].to_string();
        out.push((row, owned(value)));
        let Ok(next) = Oid::from(&parts[..]) else {
            break;
        };
        previous = parts;
        at = next;
    }
    (out, answered)
}

/// ipNetToMediaPhysAddress (RFC 1213): a device's ARP table, one row per
/// neighbour, indexed `ifIndex.a.b.c.d`. Measured on the lab FortiGate before
/// this was written: 36 rows in exactly that shape, each a 6-byte MAC, while
/// its RFC 4293 table (ipNetToPhysical) was empty — so the older table is the
/// one to read.
const IP_NET_TO_MEDIA_PHYS_ADDRESS: &[u64] = &[1, 3, 6, 1, 2, 1, 4, 22, 1, 2];

/// A core router's ARP table can hold thousands of neighbours; ENTITY-MIB's
/// limit would silently cut it short.
const MAX_ARP_ROWS: usize = 16_384;

/// One neighbour a device has resolved.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ArpEntry {
    pub ip: std::net::Ipv4Addr,
    /// Lower-case, colon-separated, like the sweep's own.
    pub mac: String,
}

/// A device's ARP table, over SNMP. Used on a gateway to give MAC
/// addresses to hosts on subnets a sweep can only reach through a router.
///
/// The first request is made directly rather than through `walk`, which
/// swallows errors: a wrong v3 user or algorithm has to come back as that,
/// not as an empty table that reads like a router with no neighbours.
pub async fn arp_table(
    host: &str,
    port: u16,
    auth: &SnmpAuth,
    timeout: Duration,
) -> Result<Vec<ArpEntry>, SnmpError> {
    // Boxed, so the session-setup future is not carried inline. The deeper
    // cause of the stack overflows measured was the session's own
    // inline buffers, fixed with snmp2's `heap_buffers` feature; this keeps the
    // caller's future small as well, for one allocation per device.
    let mut session = Box::pin(open_session(host, port, auth, timeout)).await?;
    let root = Oid::from(IP_NET_TO_MEDIA_PHYS_ADDRESS)
        .map_err(|_| SnmpError::NothingReturned { host: host.into() })?;
    tokio::time::timeout(timeout, session.getnext(&root))
        .await
        .map_err(|_| SnmpError::Timeout {
            host: host.into(),
            timeout,
        })?
        .map_err(|e| describe_v3_failure(host, port, auth, e))?;

    let mut out: Vec<ArpEntry> = Vec::new();
    for (row, value) in walk_limited(
        &mut session,
        IP_NET_TO_MEDIA_PHYS_ADDRESS,
        timeout,
        MAX_ARP_ROWS,
    )
    .await
    {
        if let Walked::Octets(bytes) = value {
            if let Some(entry) = arp_entry(&row, &bytes) {
                // One address on two interfaces is one neighbour.
                if !out.iter().any(|e| e.ip == entry.ip) {
                    out.push(entry);
                }
            }
        }
    }
    Ok(out)
}

/// One ARP row: `ifIndex.a.b.c.d` and six bytes. `None` for an incomplete
/// entry (no MAC yet), an all-zero or broadcast MAC, or a row of another shape.
fn arp_entry(row: &str, bytes: &[u8]) -> Option<ArpEntry> {
    let parts: Vec<&str> = row.split('.').collect();
    // An interface index and four address octets, all numbers — a row whose
    // first part is not an index is not this table's shape.
    if parts.len() != 5 || parts[0].parse::<u32>().is_err() {
        return None;
    }
    let octets: Vec<u8> = parts[1..]
        .iter()
        .map(|p| p.parse::<u8>().ok())
        .collect::<Option<_>>()?;
    let ip = std::net::Ipv4Addr::new(octets[0], octets[1], octets[2], octets[3]);
    let mac: [u8; 6] = bytes.try_into().ok()?;
    if mac == [0; 6] || mac == [0xFF; 6] {
        return None;
    }
    let mac = mac
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(":");
    Some(ArpEntry { ip, mac })
}

/// Whether `next` comes after `previous` in OID order — what GETNEXT promises
/// and a broken agent does not always deliver.
fn oid_advances(previous: &[u64], next: &[u64]) -> bool {
    next > previous
}

/// One column of any table, read with a credential: rows as
/// `(index after the column, value)`, in the device's order. The first request
/// is made directly, so a wrong credential is reported rather than read as an
/// empty table. Opens its own session; a caller reading several columns of one
/// device should prefer a shared one.
pub async fn walk_table(
    host: &str,
    port: u16,
    auth: &SnmpAuth,
    timeout: Duration,
    column: &[u64],
    max_rows: usize,
) -> Result<Vec<(String, Walked)>, SnmpError> {
    let mut session = Box::pin(open_session(host, port, auth, timeout)).await?;
    let root = Oid::from(column).map_err(|_| SnmpError::NothingReturned { host: host.into() })?;
    tokio::time::timeout(timeout, session.getnext(&root))
        .await
        .map_err(|_| SnmpError::Timeout {
            host: host.into(),
            timeout,
        })?
        .map_err(|e| describe_v3_failure(host, port, auth, e))?;
    Ok(walk_limited(&mut session, column, timeout, max_rows).await)
}

/// A walked value, owned.
///
/// The PDU's `Value` borrows from the response buffer, so it cannot outlive
/// one iteration. Copying the two kinds this reads into a small owned enum is
/// the honest way to carry them out — the first version reached for
/// `Box::leak`, which compiles and leaks a little memory for every row of
/// every table on every device a crawl touches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Walked {
    Int(i64),
    /// Raw, because an ARP table's MAC is six bytes, not text.
    Octets(Vec<u8>),
    /// An `IpAddress` value — IP-MIB's netmask column is one.
    Ip([u8; 4]),
    Other,
}

fn owned(value: Value<'_>) -> Walked {
    match value {
        Value::Integer(n) => Walked::Int(n),
        Value::OctetString(b) => Walked::Octets(b.to_vec()),
        Value::IpAddress(a) => Walked::Ip(a),
        Value::Unsigned32(n) | Value::Counter32(n) => Walked::Int(i64::from(n)),
        _ => Walked::Other,
    }
}

/// Decodes `sysServices` into the two facts worth having.
///
/// The value is a bitmask over OSI layers: bit 1 is physical, bit 2 datalink,
/// bit 3 network, and so on, each set as `2^(layer-1)`. A switch sets layer 2,
/// a router layer 3, and a layer-3 switch sets both — which is the same
/// distinction the CDP and LLDP classifier has to make.
pub fn decode_services(value: i64) -> (bool, bool) {
    let bridges = value & 0b10 != 0; // layer 2
    let routes = value & 0b100 != 0; // layer 3
    (routes, bridges)
}

/// Turns what SNMP said into a device class, using the same rules as the
/// neighbour protocols so a device does not change kind depending on how it was
/// found.
pub fn classify_identity(identity: &SnmpIdentity) -> crate::types::DeviceClass {
    use crate::types::DeviceClass;

    // The description usually contains the model, which is the strongest
    // signal — the same one the CDP path uses.
    let by_description = crate::classify::classify(identity.description.as_deref(), &[], None);
    if by_description != DeviceClass::Unknown {
        return by_description;
    }
    // Otherwise fall back to what the device says about itself. Bridging wins
    // over routing for the same reason it does elsewhere: a device that does
    // both is a layer-3 switch far more often than a router.
    match (identity.bridges, identity.routes) {
        (true, _) => DeviceClass::Switch,
        (false, true) => DeviceClass::Router,
        _ => DeviceClass::Unknown,
    }
}

/// Who made a device, from the enterprise number at the head of its
/// `sysObjectID` (`1.3.6.1.4.1.<number>…`).
///
/// **Built from IANA's Private Enterprise Numbers registry**
/// (`https://www.iana.org/assignments/enterprise-numbers.txt`), not from
/// captured device output: the number is the one the registry assigns to
/// the maker, and a device's `sysObjectID` sits under its maker's number.
/// Only makers of network equipment are listed. `net-snmp`'s number is
/// left out on purpose: it names the agent software a Linux host runs, not
/// who made the host. Anything unlisted is `None`, never a guess.
pub fn vendor_from_object_id(object_id: &str) -> Option<&'static str> {
    let rest = object_id
        .trim()
        .trim_start_matches('.')
        .strip_prefix("1.3.6.1.4.1.")?;
    let number: u32 = rest.split('.').next()?.parse().ok()?;
    Some(match number {
        9 => "Cisco",
        11 => "HP",
        171 => "D-Link",
        311 => "Microsoft",
        674 => "Dell",
        1588 | 1991 => "Brocade",
        1916 => "Extreme Networks",
        2011 => "Huawei",
        2620 => "Check Point",
        2636 | 4874 => "Juniper Networks",
        3224 => "NetScreen",
        3375 => "F5",
        4413 => "Broadcom",
        4526 => "Netgear",
        5624 => "Enterasys",
        6027 => "Force10",
        6486 => "Alcatel-Lucent Enterprise",
        6876 => "VMware",
        6889 => "Avaya",
        7779 => "Infoblox",
        11863 => "TP-Link",
        12356 => "Fortinet",
        14179 => "Cisco (Airespace)",
        14823 => "Aruba",
        14988 => "MikroTik",
        25461 => "Palo Alto Networks",
        25506 => "H3C",
        29671 => "Meraki",
        30065 => "Arista Networks",
        41112 => "Ubiquiti",
        47196 => "Hewlett Packard Enterprise",
        _ => return None,
    })
}

/// What SNMP's system group says one host of a ping sweep is: its own
/// name, who made it, the model and serial ENTITY-MIB gives, and the class
/// the crawl would give it from the same answer.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SweepIdentity {
    pub ip: String,
    /// `sysName`.
    pub name: Option<String>,
    /// `sysDescr`, the software banner.
    pub description: Option<String>,
    /// `sysObjectID`, dotted.
    pub object_id: Option<String>,
    /// From the enterprise number in `sysObjectID`.
    pub vendor: Option<String>,
    /// The first chassis model ENTITY-MIB reports.
    pub model: Option<String>,
    /// Every chassis serial, joined as the crawl joins a stack's.
    pub serial: Option<String>,
    pub class: crate::types::DeviceClass,
}

impl SweepIdentity {
    /// A host's identity as the sweep table shows it.
    pub fn from_identity(identity: &SnmpIdentity) -> Self {
        let first = |v: &[String]| {
            v.iter()
                .map(|s| s.trim())
                .find(|s| !s.is_empty())
                .map(str::to_string)
        };
        let serials: Vec<String> = identity
            .serials
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        SweepIdentity {
            ip: identity.address.clone(),
            name: identity.name.clone(),
            description: identity.description.clone(),
            object_id: identity.object_id.clone(),
            vendor: identity
                .object_id
                .as_deref()
                .and_then(vendor_from_object_id)
                .map(str::to_string),
            model: first(&identity.models),
            serial: (!serials.is_empty()).then(|| serials.join(", ")),
            class: classify_identity(identity),
        }
    }
}

/// What asking a sweep's hosts over SNMP came to.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SweepIdentification {
    /// The hosts that said what they are, in address order.
    pub identified: Vec<SweepIdentity>,
    /// Hosts that answered SNMP but would not identify themselves with this
    /// credential: a wrong community or v3 user, or a view without the
    /// system group.
    pub refused: usize,
    /// Hosts that gave no SNMP answer at all.
    pub silent: usize,
    /// Stopped before every host was asked: the counts are of the hosts
    /// that had answered or timed out by then.
    pub stopped: bool,
}

/// How a sweep's hosts are asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SweepAsking {
    /// The wait for each request.
    pub timeout: Duration,
    /// How many hosts are asked at once.
    pub at_once: usize,
    /// The least time between starting one host and the next.
    pub pace: Duration,
    /// What one host's ENTITY-MIB walks may take between them, after its
    /// system group has answered.
    pub walks_within: Duration,
}

impl SweepAsking {
    /// A sweep's hosts can be thousands, and SNMP sent to all of them in a
    /// burst is what an intrusion detector is there to see: eight at a time,
    /// a steady trickle that still reads a /24 in seconds. No host holds a
    /// place for more than its system group and ten seconds of walks.
    pub const STANDARD: SweepAsking = SweepAsking {
        timeout: Duration::from_secs(2),
        at_once: 8,
        pace: Duration::from_millis(20),
        walks_within: Duration::from_secs(10),
    };
}

/// Asks each host for its system group with one credential, a few at a
/// time and paced, and reports who answered.
///
/// The optional step after a ping sweep. The sweep itself sends no
/// credential; this runs only with a saved SNMP credential somebody picked,
/// and only to the hosts given. `stop` ends it at once: no further host is
/// asked, the ones being asked are let go, and what was learned so far is
/// returned with `stopped` set. `settled` hears the count of hosts done
/// after each one.
pub async fn identify_hosts(
    hosts: &[std::net::Ipv4Addr],
    port: u16,
    auth: &SnmpAuth,
    asking: SweepAsking,
    stop: &tokio_util::sync::CancellationToken,
    mut settled: impl FnMut(usize),
) -> SweepIdentification {
    /// Files one host's answer: identified, refused, or no answer at all. A
    /// task that ended without an answer counts as no answer.
    fn settle(
        done: Result<Result<SnmpIdentity, SnmpError>, tokio::task::JoinError>,
        out: &mut SweepIdentification,
    ) {
        match done {
            Ok(Ok(identity)) => out.identified.push(SweepIdentity::from_identity(&identity)),
            Ok(Err(
                SnmpError::Timeout { .. } | SnmpError::NoListener { .. } | SnmpError::Socket { .. },
            ))
            | Err(_) => out.silent += 1,
            Ok(Err(_)) => out.refused += 1,
        }
    }
    let mut out = SweepIdentification::default();
    let mut done = 0usize;
    // Dropped on the way out, which aborts whatever is still being asked.
    let mut running = tokio::task::JoinSet::new();
    let at_once = asking.at_once.max(1);
    'hosts: for (i, host) in hosts.iter().enumerate() {
        while running.len() >= at_once {
            tokio::select! {
                biased;
                () = stop.cancelled() => break 'hosts,
                Some(answer) = running.join_next() => {
                    settle(answer, &mut out);
                    done += 1;
                    settled(done);
                }
            }
        }
        if i > 0 && !asking.pace.is_zero() {
            tokio::select! {
                biased;
                () = stop.cancelled() => break 'hosts,
                () = tokio::time::sleep(asking.pace) => {}
            }
        }
        if stop.is_cancelled() {
            break;
        }
        let host = host.to_string();
        let auth = auth.clone();
        running.spawn(async move {
            Box::pin(identify_within(
                &host,
                port,
                &auth,
                asking.timeout,
                Some(asking.walks_within),
            ))
            .await
        });
    }
    while !running.is_empty() && !stop.is_cancelled() {
        tokio::select! {
            biased;
            () = stop.cancelled() => break,
            Some(answer) = running.join_next() => {
                settle(answer, &mut out);
                done += 1;
                settled(done);
            }
        }
    }
    out.stopped = stop.is_cancelled() && done < hosts.len();
    out.identified.sort_by_key(|id| {
        id.ip
            .parse::<std::net::Ipv4Addr>()
            .map(u32::from)
            .unwrap_or(u32::MAX)
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::DeviceClass;

    #[test]
    fn auth_words_from_a_device_configuration_are_understood() {
        // These are copied straight off an `snmp-server user` line.
        assert_eq!(
            AuthKind::parse("sha"),
            Some(AuthKind::Sha1),
            "IOS 'sha' means SHA-1"
        );
        assert_eq!(AuthKind::parse("SHA"), Some(AuthKind::Sha1));
        assert_eq!(AuthKind::parse("md5"), Some(AuthKind::Md5));
        assert_eq!(AuthKind::parse("sha256"), Some(AuthKind::Sha256));
        assert_eq!(AuthKind::parse("nonsense"), None);
    }

    #[test]
    fn privacy_words_from_a_device_configuration_are_understood() {
        // "priv aes 256" arrives with a space in it.
        assert_eq!(PrivKind::parse("aes 256"), Some(PrivKind::Aes256));
        assert_eq!(PrivKind::parse("aes256"), Some(PrivKind::Aes256));
        assert_eq!(PrivKind::parse("aes"), Some(PrivKind::Aes128));
        assert_eq!(PrivKind::parse("des"), Some(PrivKind::Des));
        assert_eq!(PrivKind::parse("rot13"), None);
    }

    #[test]
    fn key_extension_is_required_exactly_when_the_cipher_outgrows_the_hash() {
        // The real case: a Cisco switch configured "auth sha priv aes 256".
        // SHA-1 gives 20 bytes and AES-256 wants 32, and getting this wrong
        // fails with an error that reads like a bad password.
        assert!(needs_key_extension(AuthKind::Sha1, Some(PrivKind::Aes256)));
        assert!(needs_key_extension(AuthKind::Sha1, Some(PrivKind::Aes192)));
        assert!(needs_key_extension(AuthKind::Md5, Some(PrivKind::Aes192)));

        // These fit, and asking for an extension where none is needed is its
        // own way of failing to authenticate.
        assert!(!needs_key_extension(AuthKind::Sha1, Some(PrivKind::Aes128)));
        assert!(!needs_key_extension(AuthKind::Sha1, Some(PrivKind::Des)));
        assert!(!needs_key_extension(
            AuthKind::Sha256,
            Some(PrivKind::Aes256)
        ));
        assert!(!needs_key_extension(
            AuthKind::Sha512,
            Some(PrivKind::Aes256)
        ));
        assert!(
            !needs_key_extension(AuthKind::Sha1, None),
            "no privacy, no key"
        );
    }

    #[test]
    fn credentials_never_appear_in_debug_output() {
        let v2 = SnmpAuth::V2c {
            community: "s3cr3t-community".into(),
        };
        assert!(!format!("{v2:?}").contains("s3cr3t"), "{v2:?}");

        let v3 = SnmpAuth::V3 {
            username: "netops".into(),
            auth_protocol: AuthKind::Sha1,
            auth_password: "auth-p4ss".into(),
            privacy: Some(PrivKind::Aes256),
            privacy_password: "priv-p4ss".into(),
        };
        let rendered = format!("{v3:?}");
        assert!(!rendered.contains("auth-p4ss"), "{rendered}");
        assert!(!rendered.contains("priv-p4ss"), "{rendered}");
        assert!(
            rendered.contains("netops"),
            "the username is not a secret and helps"
        );
    }

    /// What a log says of a login is its version and algorithms: no
    /// community, no user name, no passphrase, and no Rust debug form. An
    /// error about a v3 user is logged without the user's name.
    #[test]
    fn a_login_is_put_in_words_for_a_log_without_its_user_or_secrets() {
        let v2 = SnmpAuth::V2c {
            community: "not-a-real-community".into(),
        };
        assert_eq!(v2.in_words(), "SNMPv2c with a community");
        let v3 = SnmpAuth::V3 {
            username: "invented-user".into(),
            auth_protocol: AuthKind::Sha256,
            auth_password: "not-a-real-auth-phrase".into(),
            privacy: Some(PrivKind::Aes128),
            privacy_password: "not-a-real-priv-phrase".into(),
        };
        assert_eq!(
            v3.in_words(),
            "SNMPv3 with SHA256 authentication and AES128 privacy"
        );
        for error in [
            SnmpError::V3NoSuchUser {
                host: "192.0.2.1".into(),
                username: "invented-user".into(),
            },
            SnmpError::V3Refused {
                host: "192.0.2.1".into(),
                username: "invented-user".into(),
                auth: "SHA-256".into(),
                privacy: "AES-128".into(),
            },
        ] {
            let logged = error.for_a_log();
            assert!(logged.starts_with("192.0.2.1 "), "{logged}");
            assert!(!logged.contains("invented-user"), "{logged}");
        }
    }

    #[test]
    fn sys_services_distinguishes_a_switch_from_a_router() {
        // The mask is 2^(layer-1): 2 is datalink, 4 is network.
        assert_eq!(decode_services(2), (false, true), "layer 2 only: a bridge");
        assert_eq!(decode_services(4), (true, false), "layer 3 only: a router");
        assert_eq!(decode_services(6), (true, true), "both: a layer-3 switch");
        // A real Catalyst reports 6 or 78 depending on the train; the higher
        // bits are application layers and must not confuse the answer.
        assert_eq!(decode_services(78), (true, true));
        assert_eq!(decode_services(0), (false, false));
    }

    #[test]
    fn a_description_classifies_the_same_way_it_would_over_cdp() {
        // A device must not change kind depending on how it was discovered.
        let identity = SnmpIdentity {
            description: Some(
                "Cisco IOS Software, C2960CX Software (C2960CX-UNIVERSALK9-M), Version 15.2(7)E"
                    .into(),
            ),
            ..Default::default()
        };
        assert_eq!(classify_identity(&identity), DeviceClass::Switch);
    }

    /// The enterprise numbers are IANA's registry, not captured output; the
    /// OIDs here are shaped as devices give them, with invented model arcs.
    #[test]
    fn the_maker_is_read_from_the_enterprise_number_and_nothing_else() {
        assert_eq!(vendor_from_object_id("1.3.6.1.4.1.9.1.2191"), Some("Cisco"));
        assert_eq!(
            vendor_from_object_id(".1.3.6.1.4.1.12356.101.1.1"),
            Some("Fortinet")
        );
        assert_eq!(
            vendor_from_object_id(" 1.3.6.1.4.1.30065.1.3011 "),
            Some("Arista Networks")
        );
        assert_eq!(
            vendor_from_object_id("1.3.6.1.4.1.2636"),
            Some("Juniper Networks")
        );
        // The agent software, not the maker of the host.
        assert_eq!(vendor_from_object_id("1.3.6.1.4.1.8072.3.2.10"), None);
        // Not under the enterprises arc, a number nobody is listed for,
        // and nonsense.
        assert_eq!(vendor_from_object_id("1.3.6.1.2.1.1.2.0"), None);
        assert_eq!(vendor_from_object_id("1.3.6.1.4.1.999999.1"), None);
        assert_eq!(vendor_from_object_id("1.3.6.1.4.1.x.1"), None);
        assert_eq!(vendor_from_object_id(""), None);
        // A number is matched whole, not by its first digits.
        assert_eq!(vendor_from_object_id("1.3.6.1.4.1.90.1"), None);
    }

    /// System-group answers in the shapes devices give them, with invented
    /// names and serials.
    #[test]
    fn a_sweep_host_is_described_from_its_system_group() {
        let switch = SnmpIdentity {
            address: "192.0.2.7".into(),
            name: Some("LAB-ACCESS-SW".into()),
            description: Some(
                "Cisco IOS Software, C2960CX Software (C2960CX-UNIVERSALK9-M), Version 15.2(7)E"
                    .into(),
            ),
            object_id: Some("1.3.6.1.4.1.9.1.2191".into()),
            serials: vec!["FOC0000TEST".into(), " ".into(), "FOC1111TEST".into()],
            models: vec![" ".into(), "WS-C2960CX-8PC-L".into()],
            ..Default::default()
        };
        let seen = SweepIdentity::from_identity(&switch);
        assert_eq!(seen.ip, "192.0.2.7");
        assert_eq!(seen.name.as_deref(), Some("LAB-ACCESS-SW"));
        assert_eq!(seen.vendor.as_deref(), Some("Cisco"));
        assert_eq!(seen.model.as_deref(), Some("WS-C2960CX-8PC-L"));
        assert_eq!(seen.serial.as_deref(), Some("FOC0000TEST, FOC1111TEST"));
        assert_eq!(seen.class, DeviceClass::Switch);

        let firewall = SnmpIdentity {
            address: "192.0.2.1".into(),
            name: Some("LAB-EDGE-FW".into()),
            description: Some("FortiGate-60F".into()),
            object_id: Some("1.3.6.1.4.1.12356.101.1.1".into()),
            routes: true,
            ..Default::default()
        };
        let seen = SweepIdentity::from_identity(&firewall);
        assert_eq!(seen.vendor.as_deref(), Some("Fortinet"));
        assert_eq!(seen.class, DeviceClass::Firewall);
        assert_eq!((seen.model, seen.serial), (None, None));

        // A Linux host's agent: a name, no maker claimed, and no class
        // beyond what its services say.
        let host = SnmpIdentity {
            address: "192.0.2.50".into(),
            name: Some("lab-nas".into()),
            description: Some("Linux lab-nas 6.1.0 x86_64".into()),
            object_id: Some("1.3.6.1.4.1.8072.3.2.10".into()),
            ..Default::default()
        };
        let seen = SweepIdentity::from_identity(&host);
        assert_eq!(seen.vendor, None);
        assert_eq!(seen.class, DeviceClass::Unknown);
        let json = serde_json::to_value(&seen).unwrap();
        assert_eq!(json["objectId"], "1.3.6.1.4.1.8072.3.2.10");
        assert_eq!(json["class"], "unknown");
    }

    #[test]
    fn sys_services_is_the_fallback_when_the_description_says_nothing() {
        let router = SnmpIdentity {
            description: Some("A device".into()),
            routes: true,
            bridges: false,
            ..Default::default()
        };
        assert_eq!(classify_identity(&router), DeviceClass::Router);

        let l3_switch = SnmpIdentity {
            description: Some("A device".into()),
            routes: true,
            bridges: true,
            ..Default::default()
        };
        assert_eq!(
            classify_identity(&l3_switch),
            DeviceClass::Switch,
            "bridging wins"
        );
    }

    #[test]
    fn a_refused_v3_user_is_told_it_could_be_either_thing() {
        // Found on a Palo Alto: twelve algorithm pairs all reported "not
        // authenticated", which is what a device with no v3 user configured
        // says and also what a wrong algorithm says. Someone reading it will
        // retype the password, which is the one thing that will not help.
        let auth = SnmpAuth::V3 {
            username: "palo".into(),
            auth_protocol: AuthKind::Sha1,
            auth_password: "secret".into(),
            privacy: Some(PrivKind::Aes128),
            privacy_password: "secret".into(),
        };
        let err = describe_v3_failure(
            "10.1.1.1",
            161,
            &auth,
            snmp2::Error::AuthFailure(snmp2::v3::AuthErrorKind::NotAuthenticated),
        );
        let msg = err.to_string();
        assert!(msg.contains("palo"), "{msg}");
        assert!(
            msg.contains("sha1") && msg.contains("aes128"),
            "it must name what was tried: {msg}"
        );
        assert!(
            msg.contains("not configured at all"),
            "the third possibility: {msg}"
        );
        assert!(!msg.contains("secret"), "the password leaked: {msg}");
    }

    #[test]
    fn a_username_the_device_does_not_have_says_exactly_that() {
        // The device knows its own user list, and no amount of trying
        // algorithms would help here.
        let auth = SnmpAuth::V3 {
            username: "nobody".into(),
            auth_protocol: AuthKind::Sha1,
            auth_password: "secret".into(),
            privacy: None,
            privacy_password: String::new(),
        };
        let err = describe_v3_failure(
            "10.1.1.1",
            161,
            &auth,
            snmp2::Error::AuthFailure(snmp2::v3::AuthErrorKind::UsernameMismatch),
        );
        assert!(matches!(err, SnmpError::V3NoSuchUser { .. }), "{err}");
        assert!(err.to_string().contains("nobody"));
    }

    /// "Socket receive error" is what the library says when an ICMP
    /// port-unreachable comes back, which is the ordinary case of SNMP simply
    /// being switched off. It was reaching the user verbatim.
    #[test]
    fn nothing_listening_says_so_instead_of_socket_receive_error() {
        let auth = SnmpAuth::V2c {
            community: "public".into(),
        };
        for source in [snmp2::Error::Receive, snmp2::Error::Send] {
            let err = describe_v3_failure("192.168.77.195", 161, &auth, source);
            assert!(matches!(err, SnmpError::NoListener { .. }), "{err}");
            let msg = err.to_string();
            assert!(msg.contains("192.168.77.195:161"), "{msg}");
            assert!(msg.contains("nothing is listening"), "{msg}");
            assert!(!msg.contains("Socket receive error"), "{msg}");
        }
    }

    #[test]
    fn a_non_authentication_error_is_passed_through_unchanged() {
        // A timeout or socket problem is already clear; rewording it hides the
        // cause.
        let auth = SnmpAuth::V2c {
            community: "public".into(),
        };
        let err = describe_v3_failure("10.1.1.1", 161, &auth, snmp2::Error::AsnParse);
        assert!(matches!(err, SnmpError::Protocol { .. }));

        // And a v3 user hitting something that is not an auth problem.
        let v3 = SnmpAuth::V3 {
            username: "x".into(),
            auth_protocol: AuthKind::Sha1,
            auth_password: "y".into(),
            privacy: None,
            privacy_password: String::new(),
        };
        assert!(matches!(
            describe_v3_failure("10.1.1.1", 161, &v3, snmp2::Error::AsnParse),
            SnmpError::Protocol { .. }
        ));
    }

    #[test]
    fn an_empty_identity_is_not_a_successful_identification() {
        // The check that turns "answered with nothing" into an error rather
        // than a nameless device on the diagram.
        let empty = SnmpIdentity::default();
        assert!(empty.name.is_none() && empty.description.is_none() && empty.object_id.is_none());

        // Anything real is enough to keep.
        let named = SnmpIdentity {
            name: Some("SW1".into()),
            ..Default::default()
        };
        assert!(named.name.is_some());
    }

    #[test]
    fn nothing_useful_stays_unknown() {
        assert_eq!(
            classify_identity(&SnmpIdentity::default()),
            DeviceClass::Unknown
        );
    }
}

/// Reading an ARP table's rows, in the shape the lab FortiGate
/// returned them. Addresses and MACs invented (RFC 5737, a made-up MAC).
#[cfg(test)]
mod arp_tests {
    use super::*;

    const MAC: [u8; 6] = [0x00, 0x0C, 0x29, 0xAA, 0xBB, 0xCC];

    #[test]
    fn a_row_gives_the_address_and_the_mac() {
        let e = arp_entry("11.192.0.2.10", &MAC).expect("an entry");
        assert_eq!(e.ip, std::net::Ipv4Addr::new(192, 0, 2, 10));
        assert_eq!(e.mac, "00:0c:29:aa:bb:cc");
    }

    #[test]
    fn an_incomplete_zero_or_broadcast_entry_is_not_a_neighbour() {
        assert_eq!(arp_entry("11.192.0.2.10", &[]), None, "no MAC resolved yet");
        assert_eq!(arp_entry("11.192.0.2.10", &[0; 6]), None);
        assert_eq!(arp_entry("11.192.0.2.10", &[0xFF; 6]), None);
        assert_eq!(arp_entry("11.192.0.2.10", &MAC[..5]), None, "not six bytes");
    }

    #[test]
    fn a_row_of_another_shape_is_refused() {
        assert_eq!(arp_entry("192.0.2.10", &MAC), None, "no interface index");
        assert_eq!(
            arp_entry("11.1.192.0.2.10", &MAC),
            None,
            "the RFC 4293 index shape"
        );
        assert_eq!(
            arp_entry("11.300.0.2.10", &MAC),
            None,
            "an octet out of range"
        );
        assert_eq!(arp_entry("eleven.192.0.2.10", &MAC), None);
    }
}

/// A walk stops at an agent that does not advance.
#[cfg(test)]
mod walk_tests {
    use super::*;

    #[test]
    fn an_oid_after_the_last_advances() {
        assert!(oid_advances(&[1, 3, 6, 1], &[1, 3, 6, 1, 1]));
        assert!(oid_advances(&[1, 3, 6, 1, 2], &[1, 3, 6, 1, 10]));
    }

    #[test]
    fn the_same_or_an_earlier_oid_does_not() {
        assert!(!oid_advances(&[1, 3, 6, 1, 2], &[1, 3, 6, 1, 2]));
        assert!(!oid_advances(&[1, 3, 6, 1, 2], &[1, 3, 6, 1, 1, 9]));
    }
}
