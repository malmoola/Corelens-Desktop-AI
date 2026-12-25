//! A ping sent by this program, not by starting the system's `ping`.
//!
//! A sandboxed Mac application may not start most of the system's programs,
//! and a ping that depends on one is a ping that is not there. macOS lets
//! any user open an ICMP socket of the datagram kind, without privileges,
//! so the echo is written and its answer read here. Linux allows the same
//! socket to the groups in `net.ipv4.ping_group_range`; where it is refused,
//! [`ping`] says so and `icmp::ping_once` starts the system's `ping`
//! instead.
//!
//! What can come back, and how it is told apart:
//! - the target's echo reply: the same sequence number, the same sixteen
//!   bytes of token this request carried, from the target's address, and the
//!   same identifier where the kernel has not set its own (Linux does);
//! - a router's error about this request (time exceeded, unreachable), which
//!   carries the start of the request it is about: its destination, its
//!   identifier and its sequence;
//! - anything else, which on a Mac includes every other ping's replies,
//!   because every ICMP socket there is handed every one of them.
//!
//! macOS and the BSDs put the IPv4 header in front of what is read; Linux
//! does not; neither does it for IPv6. Built from the platforms' manual
//! pages and the ICMP RFCs (792, 4443); run against loopback on Linux, not
//! yet on a Mac.

use std::net::IpAddr;

use crate::icmp::{format_rtt, PingParse};
use crate::types::Outcome;

/// How a ping is sent on this platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PingMethod {
    /// Written and read here, over an unprivileged ICMP socket.
    Socket,
    /// The system's `ping`, started with an argument vector.
    Program,
    /// Windows' own ICMP call, `IcmpSendEcho` in iphlpapi.dll
    /// (`icmp_windows`): one call per echo, its answer a number rather
    /// than text in the system's language.
    IcmpApi,
}

impl PingMethod {
    /// For an operating system by the name `std::env::consts::OS` gives it.
    /// macOS pings from this program: there a sandbox may forbid the
    /// system's `ping`. Windows asks its own ICMP call, which answers with
    /// a status number rather than `ping.exe`'s text in the system's
    /// language, and costs no process per address. Linux keeps the
    /// program, which reports a router's errors that its datagram socket
    /// does not hand on.
    pub fn for_os(os: &str) -> Self {
        match os {
            "macos" => PingMethod::Socket,
            "windows" => PingMethod::IcmpApi,
            _ => PingMethod::Program,
        }
    }

    pub fn here() -> Self {
        Self::for_os(std::env::consts::OS)
    }
}

/// Which error a router sent back about the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The request's time to live (hop limit) ran out on the way.
    TimeExceeded,
    /// No way on to the target, for whatever reason the code gives.
    Unreachable,
}

/// What one packet read from the socket is, for this request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    Reply,
    Error { kind: ErrorKind, from: IpAddr },
    NotOurs,
}

/// The internet checksum (RFC 1071) of `data`.
pub fn checksum(data: &[u8]) -> u16 {
    let mut sum: u32 = 0;
    for pair in data.chunks(2) {
        let word = u16::from_be_bytes([pair[0], *pair.get(1).unwrap_or(&0)]);
        sum += u32::from(word);
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

/// One echo request: type, code, checksum, identifier, sequence, token.
/// IPv4's checksum is written here; IPv6's covers the addresses and the
/// kernel writes it.
pub fn echo_request(v6: bool, id: u16, seq: u16, token: &[u8; 16]) -> Vec<u8> {
    let mut p = vec![if v6 { 128 } else { 8 }, 0, 0, 0];
    p.extend_from_slice(&id.to_be_bytes());
    p.extend_from_slice(&seq.to_be_bytes());
    p.extend_from_slice(token);
    if !v6 {
        let sum = checksum(&p);
        p[2..4].copy_from_slice(&sum.to_be_bytes());
    }
    p
}

/// The ICMP message in a packet read from the socket: past the IPv4 header
/// where the platform puts one in front.
fn icmp_part(packet: &[u8]) -> &[u8] {
    // No ICMP type that comes back here has 4 in its high nibble, and an
    // IPv4 header always does, with protocol 1 at byte 9.
    if packet.len() >= 20 && packet[0] >> 4 == 4 && packet[9] == 1 {
        let ihl = usize::from(packet[0] & 0x0f) * 4;
        if ihl >= 20 && packet.len() >= ihl {
            return &packet[ihl..];
        }
    }
    packet
}

/// Read one packet that came from `from`, for the request with this
/// identifier, sequence and token sent to `target`. `id_set_by_kernel` is
/// true where the kernel gives the socket an identifier of its own (Linux),
/// so the one written here is not the one that comes back.
pub fn read_answer(
    packet: &[u8],
    from: IpAddr,
    target: IpAddr,
    id: u16,
    seq: u16,
    token: &[u8; 16],
    id_set_by_kernel: bool,
) -> Heard {
    let v6 = target.is_ipv6();
    let icmp = icmp_part(packet);
    if icmp.len() < 8 {
        return Heard::NotOurs;
    }
    let (kind, rest) = (icmp[0], &icmp[8..]);
    let same_id = |got: u16| id_set_by_kernel || got == id;
    let word = |b: &[u8], at: usize| u16::from_be_bytes([b[at], b[at + 1]]);

    let reply = if v6 { 129 } else { 0 };
    if kind == reply {
        let ours = word(icmp, 6) == seq
            && same_id(word(icmp, 4))
            && rest.get(..16) == Some(&token[..])
            && from == target;
        return if ours { Heard::Reply } else { Heard::NotOurs };
    }

    let error = match (v6, kind) {
        (false, 11) | (true, 3) => ErrorKind::TimeExceeded,
        (false, 3) | (true, 1) => ErrorKind::Unreachable,
        _ => return Heard::NotOurs,
    };
    // The request this error is about: its IP header, then its first eight
    // bytes, which hold the identifier and the sequence.
    let (dest, inner) = if v6 {
        if rest.len() < 40 || rest[0] >> 4 != 6 || rest[6] != 58 {
            return Heard::NotOurs;
        }
        let mut a = [0u8; 16];
        a.copy_from_slice(&rest[24..40]);
        (IpAddr::from(a), &rest[40..])
    } else {
        if rest.len() < 20 || rest[0] >> 4 != 4 || rest[9] != 1 {
            return Heard::NotOurs;
        }
        let ihl = usize::from(rest[0] & 0x0f) * 4;
        if ihl < 20 || rest.len() < ihl {
            return Heard::NotOurs;
        }
        (
            IpAddr::from([rest[16], rest[17], rest[18], rest[19]]),
            &rest[ihl..],
        )
    };
    let request = if v6 { 128 } else { 8 };
    if inner.len() < 8
        || inner[0] != request
        || dest != target
        || word(inner, 6) != seq
        || !same_id(word(inner, 4))
    {
        return Heard::NotOurs;
    }
    Heard::Error { kind: error, from }
}

/// What was heard, in the words `icmp::parse_ping_output` gives the
/// system's ping, so a check reads the same whichever way it was sent.
pub fn outcome_of(heard: Option<Heard>, rtt_ms: Option<f64>, target: IpAddr) -> PingParse {
    match heard {
        Some(Heard::Reply) => PingParse {
            outcome: Outcome::Success,
            rtt_ms,
            summary: match rtt_ms {
                Some(rtt) => format!("Reply, {} ms", format_rtt(rtt)),
                None => "Reply received".into(),
            },
        },
        Some(Heard::Error { kind: ErrorKind::TimeExceeded, from }) => PingParse {
            outcome: Outcome::Unreachable,
            rtt_ms: None,
            summary: format!("A router on the way ({from}) answered that the packet's time to live ran out (a routing loop, or too long a path); the target did not answer"),
        },
        Some(Heard::Error { kind: ErrorKind::Unreachable, from }) => PingParse {
            outcome: Outcome::Unreachable,
            rtt_ms: None,
            summary: if from == target { "Destination unreachable".into() } else { format!("Destination unreachable (answered by {from})") },
        },
        Some(Heard::NotOurs) | None => PingParse {
            outcome: Outcome::Timeout,
            rtt_ms: None,
            summary: "Request timed out".into(),
        },
    }
}

/// The socket could not be opened here: the caller starts the system's
/// `ping` instead.
#[derive(Debug)]
pub struct Refused(pub std::io::Error);

/// A token no other ping shares, and an identifier and sequence to go with
/// it. Not secret: it only tells this request's answer from another's.
#[cfg(unix)]
fn fresh() -> (u16, u16, [u8; 16]) {
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    let mut token = [0u8; 16];
    for (i, half) in token.chunks_mut(8).enumerate() {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(n);
        h.write_usize(i);
        h.write_u32(std::process::id());
        half.copy_from_slice(&h.finish().to_be_bytes());
    }
    let id = u16::from_be_bytes([token[0], token[1]]);
    let seq = u16::from_be_bytes([token[2], token[3]]);
    (id, seq, token)
}

/// The address a target names: itself, or the first its name resolves to.
#[cfg(unix)]
async fn address_of(target: &crate::validate::Target) -> Option<IpAddr> {
    match target {
        crate::validate::Target::Ip(ip) => Some(*ip),
        crate::validate::Target::Host(name) => tokio::net::lookup_host((name.as_str(), 0))
            .await
            .ok()?
            .next()
            .map(|a| a.ip()),
    }
}

/// What looking a target's address up came to, in the time it was given.
#[cfg(unix)]
enum Looked {
    Address(IpAddr),
    Unknown,
    TimedOut,
}

/// The address `lookup` finds, or that it found none by `deadline`. Where
/// no name server answers, the system's resolver keeps its caller for tens
/// of seconds, which no check's timeout allows: the program this replaces
/// was stopped at its timeout, the lookup with it.
#[cfg(unix)]
async fn looked_up(
    lookup: impl std::future::Future<Output = Option<IpAddr>>,
    deadline: tokio::time::Instant,
) -> Looked {
    match tokio::time::timeout_at(deadline, lookup).await {
        Err(_) => Looked::TimedOut,
        Ok(None) => Looked::Unknown,
        Ok(Some(ip)) => Looked::Address(ip),
    }
}

/// An unprivileged ICMP socket for this address's family, under tokio's
/// datagram type: it reads and writes whole datagrams with their address,
/// which is all an ICMP socket needs.
#[cfg(unix)]
fn open(ip: IpAddr) -> Result<tokio::net::UdpSocket, Refused> {
    use socket2::{Domain, Protocol, Socket, Type};
    let (domain, protocol) = if ip.is_ipv6() {
        (Domain::IPV6, Protocol::ICMPV6)
    } else {
        (Domain::IPV4, Protocol::ICMPV4)
    };
    let socket = Socket::new(domain, Type::DGRAM, Some(protocol)).map_err(Refused)?;
    socket.set_nonblocking(true).map_err(Refused)?;
    tokio::net::UdpSocket::from_std(std::net::UdpSocket::from(socket)).map_err(Refused)
}

/// Waits until `deadline` for this request's answer: what was heard and
/// how long after `sent`, or nothing.
#[cfg(unix)]
async fn listen(
    socket: &tokio::net::UdpSocket,
    ip: IpAddr,
    id: u16,
    seq: u16,
    token: &[u8; 16],
    sent: std::time::Instant,
    deadline: tokio::time::Instant,
) -> Result<Option<(Heard, f64)>, std::io::Error> {
    let id_set_by_kernel = cfg!(target_os = "linux");
    let mut buf = vec![0u8; 2048];
    loop {
        let (n, from) = match tokio::time::timeout_at(deadline, socket.recv_from(&mut buf)).await {
            Err(_) => return Ok(None),
            Ok(read) => read?,
        };
        let heard = read_answer(&buf[..n], from.ip(), ip, id, seq, token, id_set_by_kernel);
        if heard != Heard::NotOurs {
            return Ok(Some((heard, sent.elapsed().as_secs_f64() * 1000.0)));
        }
    }
}

/// One echo to the target, answered within `timeout_ms` or not.
#[cfg(unix)]
pub async fn ping(target: &crate::validate::Target, timeout_ms: u64) -> Result<PingParse, Refused> {
    ping_at(address_of(target), timeout_ms).await
}

/// [`ping`], to the address `lookup` finds: each of finding it and waiting
/// for the answer has `timeout_ms`.
#[cfg(unix)]
async fn ping_at(
    lookup: impl std::future::Future<Output = Option<IpAddr>>,
    timeout_ms: u64,
) -> Result<PingParse, Refused> {
    use std::net::SocketAddr;
    use std::time::{Duration, Instant};

    let ip = match looked_up(
        lookup,
        tokio::time::Instant::now() + Duration::from_millis(timeout_ms.max(1)),
    )
    .await
    {
        Looked::Address(ip) => ip,
        Looked::Unknown => {
            return Ok(PingParse {
                outcome: Outcome::DnsFailure,
                rtt_ms: None,
                summary: "Host name could not be resolved".into(),
            })
        }
        // In the words of the DNS check, which is cut off the same way.
        Looked::TimedOut => {
            return Ok(PingParse {
                outcome: Outcome::Timeout,
                rtt_ms: None,
                summary: "DNS lookup timed out".into(),
            })
        }
    };
    let socket = open(ip)?;
    let (id, seq, token) = fresh();
    let packet = echo_request(ip.is_ipv6(), id, seq, &token);
    let sent = Instant::now();
    if let Err(e) = socket.send_to(&packet, SocketAddr::new(ip, 0)).await {
        return Ok(if no_way_there(&e) {
            PingParse {
                outcome: Outcome::Unreachable,
                rtt_ms: None,
                summary: format!("Destination unreachable ({e})"),
            }
        } else {
            PingParse {
                outcome: Outcome::OsError,
                rtt_ms: None,
                summary: format!("Could not send the ping: {e}"),
            }
        });
    }
    let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms.max(1));
    match listen(&socket, ip, id, seq, &token, sent, deadline).await {
        Ok(Some((heard, rtt))) => Ok(outcome_of(
            Some(heard),
            (heard == Heard::Reply).then_some(rtt),
            ip,
        )),
        Ok(None) => Ok(outcome_of(None, None, ip)),
        Err(e) => Ok(PingParse {
            outcome: Outcome::OsError,
            rtt_ms: None,
            summary: format!("Could not read the answer: {e}"),
        }),
    }
}

/// Whether a hop's answers end the trace: the target answered, or a router
/// said there is no way on.
pub fn ends_trace(answers: &[Option<Heard>]) -> bool {
    answers.iter().flatten().any(|h| {
        matches!(
            h,
            Heard::Reply
                | Heard::Error {
                    kind: ErrorKind::Unreachable,
                    ..
                }
        )
    })
}

/// A hop as the system's traceroute reports one: who answered each probe,
/// and when.
pub fn hop_from(
    hop: u32,
    probes: &[(Option<Heard>, Option<f64>)],
    target: IpAddr,
) -> crate::traceroute::TracerouteHop {
    let probes = probes
        .iter()
        .map(|(heard, rtt)| {
            let host = match heard {
                Some(Heard::Reply) => Some(target.to_string()),
                Some(Heard::Error { from, .. }) => Some(from.to_string()),
                _ => None,
            };
            crate::traceroute::TracerouteProbe {
                rtt_ms: if host.is_some() { *rtt } else { None },
                host,
            }
        })
        .collect();
    crate::traceroute::TracerouteHop { hop, probes }
}

/// Probes per hop, how long each waits, and how far a trace goes: the
/// system traceroute's defaults, but for a two-second wait.
#[cfg(unix)]
const TRACE_PROBES: u32 = 3;
#[cfg(unix)]
const TRACE_WAIT_MS: u64 = 2_000;
#[cfg(unix)]
const TRACE_MAX_HOPS: u32 = 30;

/// A traceroute sent from this program: echoes with a time to live of one,
/// two, three…, each router on the way answering that it ran out, until the
/// target answers, `timeout_ms` is spent or `stop` is ready. `complete` is
/// false when the time or the stop ended it, and the hops found by then are
/// there. A refusal leaves `stop` unheard. A Mac hands the routers' errors
/// to the socket; Linux does not, which is why Linux keeps its traceroute
/// program.
#[cfg(unix)]
pub async fn trace(
    target: &crate::validate::Target,
    timeout_ms: u64,
    stop: impl std::future::Future<Output = ()>,
) -> Result<crate::traceroute::TracerouteResult, Refused> {
    trace_at(target.as_str(), address_of(target), timeout_ms, stop).await
}

/// [`trace`], to the address `lookup` finds for `name`, all of it within
/// `timeout_ms`. No hops are returned only where no probe was sent, or none
/// was waited for: the name is not known (finished), the time went on
/// asking (not finished), or it was stopped by then (stopped).
#[cfg(unix)]
async fn trace_at(
    name: String,
    lookup: impl std::future::Future<Output = Option<IpAddr>>,
    timeout_ms: u64,
    stop: impl std::future::Future<Output = ()>,
) -> Result<crate::traceroute::TracerouteResult, Refused> {
    use socket2::SockRef;
    use std::net::SocketAddr;
    use std::time::{Duration, Instant};

    tokio::pin!(stop);
    let end = tokio::time::Instant::now() + Duration::from_millis(timeout_ms.max(1));
    let unsent = |complete, stopped| crate::traceroute::TracerouteResult {
        target: name.clone(),
        hops: Vec::new(),
        complete,
        stopped,
        address: None,
    };
    let looked = tokio::select! {
        biased;
        () = &mut stop => return Ok(unsent(false, true)),
        looked = looked_up(lookup, end) => looked,
    };
    let ip = match looked {
        Looked::Address(ip) => ip,
        Looked::Unknown => return Ok(unsent(true, false)),
        Looked::TimedOut => return Ok(unsent(false, false)),
    };
    let socket = open(ip)?;
    let (id, first, token) = fresh();
    let mut seq = first;
    let (socket, token) = (&socket, &token);
    walk(name, ip, end, stop, |ttl| {
        seq = seq.wrapping_add(1);
        let seq = seq;
        async move {
            let set = if ip.is_ipv6() {
                SockRef::from(socket).set_unicast_hops_v6(ttl)
            } else {
                socket.set_ttl(ttl)
            };
            set.map_err(Refused)?;
            let packet = echo_request(ip.is_ipv6(), id, seq, token);
            let sent = Instant::now();
            // A send with no way on, or to an address that is down, is a
            // lost probe; any other refusal of the socket, the sandbox's
            // included, ends the trace so the caller can say so or try the
            // program, rather than report thirty hops of silence.
            match socket.send_to(&packet, SocketAddr::new(ip, 0)).await {
                Err(e) if no_way_there(&e) => Ok(None),
                Err(e) => Err(Refused(e)),
                Ok(_) => {
                    let deadline = (tokio::time::Instant::now()
                        + Duration::from_millis(TRACE_WAIT_MS))
                    .min(end);
                    match listen(socket, ip, id, seq, token, sent, deadline).await {
                        Err(e) if no_way_there(&e) => Ok(None),
                        read => read.map_err(Refused),
                    }
                }
            }
        }
    })
    .await
}

/// The hops to `ip`, each from [`TRACE_PROBES`] calls of `probe` with its
/// time to live, until one ends the trace, `end` comes or `stop` is ready.
/// Cut short, it has every probe that was answered or lost by then; the one
/// still waited for is neither.
#[cfg(unix)]
async fn walk<P>(
    name: String,
    ip: IpAddr,
    end: tokio::time::Instant,
    stop: impl std::future::Future<Output = ()>,
    mut probe: impl FnMut(u32) -> P,
) -> Result<crate::traceroute::TracerouteResult, Refused>
where
    P: std::future::Future<Output = Result<Option<(Heard, f64)>, Refused>>,
{
    tokio::pin!(stop);
    let mut hops = Vec::new();
    let came_to = |hops, complete, stopped| crate::traceroute::TracerouteResult {
        target: name,
        hops,
        complete,
        stopped,
        address: Some(ip.to_string()),
    };
    for ttl in 1..=TRACE_MAX_HOPS {
        let mut answers = Vec::new();
        for _ in 0..TRACE_PROBES {
            let out_of_time = tokio::time::Instant::now() >= end;
            let heard = if out_of_time {
                None
            } else {
                tokio::select! {
                    biased;
                    () = &mut stop => None,
                    heard = probe(ttl) => Some(heard?),
                }
            };
            let Some(heard) = heard else {
                if !answers.is_empty() {
                    hops.push(hop_from(ttl, &answers, ip));
                }
                return Ok(came_to(hops, false, !out_of_time));
            };
            answers.push(heard.map_or((None, None), |(h, rtt)| (Some(h), Some(rtt))));
        }
        let done = ends_trace(&answers.iter().map(|(h, _)| *h).collect::<Vec<_>>());
        hops.push(hop_from(ttl, &answers, ip));
        if done {
            break;
        }
    }
    Ok(came_to(hops, true, false))
}

/// Whether a send's or a read's error is news of the address (no route to
/// it, its network out of reach, or, on its own subnet, nothing answering
/// for it) and not the socket being refused.
#[cfg(unix)]
fn no_way_there(e: &std::io::Error) -> bool {
    matches!(
        e.raw_os_error(),
        Some(libc_codes::EHOSTUNREACH | libc_codes::ENETUNREACH | libc_codes::EHOSTDOWN)
    )
}

/// The three errors a send can give that mean "no way there", by number, so
/// this needs no binding to the C library for three constants.
#[cfg(unix)]
mod libc_codes {
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly"
    ))]
    pub const EHOSTDOWN: i32 = 64;
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly"
    )))]
    pub const EHOSTDOWN: i32 = 112;
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly"
    ))]
    pub const EHOSTUNREACH: i32 = 65;
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly"
    ))]
    pub const ENETUNREACH: i32 = 51;
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly"
    )))]
    pub const EHOSTUNREACH: i32 = 113;
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly"
    )))]
    pub const ENETUNREACH: i32 = 101;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    const TOKEN: [u8; 16] = *b"corelens-echo-01";
    const TARGET4: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 7));
    const ROUTER4: IpAddr = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 1));

    /// An IPv4 header as the kernel puts it in front, on macOS and the BSDs.
    fn ipv4_header(src: Ipv4Addr, dst: Ipv4Addr, payload_len: usize) -> Vec<u8> {
        let total = (20 + payload_len) as u16;
        let mut h = vec![
            0x45,
            0,
            (total >> 8) as u8,
            total as u8,
            0,
            0,
            0,
            0,
            64,
            1,
            0,
            0,
        ];
        h.extend_from_slice(&src.octets());
        h.extend_from_slice(&dst.octets());
        h
    }

    fn reply4(id: u16, seq: u16, token: &[u8; 16]) -> Vec<u8> {
        let mut p = echo_request(false, id, seq, token);
        p[0] = 0; // echo reply
        p
    }

    #[test]
    fn the_echo_request_is_an_icmp_echo_with_a_good_checksum() {
        let p = echo_request(false, 0x1234, 7, &TOKEN);
        assert_eq!(&p[..2], &[8, 0], "type 8, code 0");
        assert_eq!(&p[4..8], &[0x12, 0x34, 0, 7], "identifier, then sequence");
        assert_eq!(&p[8..], &TOKEN);
        // A packet with its checksum in place sums to zero.
        assert_eq!(checksum(&p), 0);
        // IPv6's checksum covers addresses this program does not choose: the
        // kernel writes it.
        let p6 = echo_request(true, 0x1234, 7, &TOKEN);
        assert_eq!(&p6[..4], &[128, 0, 0, 0]);
    }

    #[test]
    fn a_reply_is_read_with_or_without_the_ip_header_in_front() {
        let linux = reply4(0x1234, 7, &TOKEN);
        assert_eq!(
            read_answer(&linux, TARGET4, TARGET4, 0x1234, 7, &TOKEN, false),
            Heard::Reply
        );
        let mut bsd = ipv4_header(
            Ipv4Addr::new(192, 0, 2, 7),
            Ipv4Addr::new(192, 0, 2, 100),
            linux.len(),
        );
        bsd.extend_from_slice(&linux);
        assert_eq!(
            read_answer(&bsd, TARGET4, TARGET4, 0x1234, 7, &TOKEN, false),
            Heard::Reply
        );
    }

    #[test]
    fn a_reply_to_some_other_ping_is_not_ours() {
        // Every ICMP socket on a Mac is given every echo reply: another ping
        // running at the same time is not this one's answer.
        let other_seq = reply4(0x1234, 8, &TOKEN);
        assert_eq!(
            read_answer(&other_seq, TARGET4, TARGET4, 0x1234, 7, &TOKEN, false),
            Heard::NotOurs
        );
        let other_id = reply4(0x9999, 7, &TOKEN);
        assert_eq!(
            read_answer(&other_id, TARGET4, TARGET4, 0x1234, 7, &TOKEN, false),
            Heard::NotOurs
        );
        let other_token = reply4(0x1234, 7, b"somebody-else-01");
        assert_eq!(
            read_answer(&other_token, TARGET4, TARGET4, 0x1234, 7, &TOKEN, false),
            Heard::NotOurs
        );
        // From another address: not the target answering.
        assert_eq!(
            read_answer(
                &reply4(0x1234, 7, &TOKEN),
                ROUTER4,
                TARGET4,
                0x1234,
                7,
                &TOKEN,
                false
            ),
            Heard::NotOurs
        );
        // Our own request, looped back to us on the way out, is not a reply.
        let ours = echo_request(false, 0x1234, 7, &TOKEN);
        assert_eq!(
            read_answer(&ours, TARGET4, TARGET4, 0x1234, 7, &TOKEN, false),
            Heard::NotOurs
        );
        // Short or empty: nothing.
        assert_eq!(
            read_answer(&[0, 0, 0], TARGET4, TARGET4, 0x1234, 7, &TOKEN, false),
            Heard::NotOurs
        );
        assert_eq!(
            read_answer(&[], TARGET4, TARGET4, 0x1234, 7, &TOKEN, false),
            Heard::NotOurs
        );
    }

    #[test]
    fn where_the_kernel_sets_the_identifier_it_is_not_compared() {
        // Linux gives a datagram ICMP socket its own identifier and hands it
        // only its own replies; the sequence and the token still have to match.
        let rewritten = reply4(0x0042, 7, &TOKEN);
        assert_eq!(
            read_answer(&rewritten, TARGET4, TARGET4, 0x1234, 7, &TOKEN, true),
            Heard::Reply
        );
        assert_eq!(
            read_answer(
                &reply4(0x0042, 8, &TOKEN),
                TARGET4,
                TARGET4,
                0x1234,
                7,
                &TOKEN,
                true
            ),
            Heard::NotOurs
        );
    }

    /// A router's error carries the start of the packet it is about: our
    /// request's IPv4 header and its first eight bytes.
    fn error4(kind: u8, code: u8, id: u16, seq: u16, to: Ipv4Addr) -> Vec<u8> {
        let mut p = vec![kind, code, 0, 0, 0, 0, 0, 0];
        let req = echo_request(false, id, seq, &TOKEN);
        p.extend_from_slice(&ipv4_header(Ipv4Addr::new(192, 0, 2, 100), to, req.len()));
        p.extend_from_slice(&req[..8]);
        p
    }

    #[test]
    fn a_routers_error_about_our_request_is_the_answer() {
        let expired = error4(11, 0, 0x1234, 7, Ipv4Addr::new(192, 0, 2, 7));
        assert_eq!(
            read_answer(&expired, ROUTER4, TARGET4, 0x1234, 7, &TOKEN, false),
            Heard::Error {
                kind: ErrorKind::TimeExceeded,
                from: ROUTER4
            }
        );
        let unreachable = error4(3, 1, 0x1234, 7, Ipv4Addr::new(192, 0, 2, 7));
        assert_eq!(
            read_answer(&unreachable, ROUTER4, TARGET4, 0x1234, 7, &TOKEN, false),
            Heard::Error {
                kind: ErrorKind::Unreachable,
                from: ROUTER4
            }
        );
        // With the outer header in front, as a Mac delivers it.
        let mut bsd = ipv4_header(
            Ipv4Addr::new(198, 51, 100, 1),
            Ipv4Addr::new(192, 0, 2, 100),
            expired.len(),
        );
        bsd.extend_from_slice(&expired);
        assert_eq!(
            read_answer(&bsd, ROUTER4, TARGET4, 0x1234, 7, &TOKEN, false),
            Heard::Error {
                kind: ErrorKind::TimeExceeded,
                from: ROUTER4
            }
        );
    }

    #[test]
    fn an_error_about_someone_elses_packet_is_not_ours() {
        let other_seq = error4(11, 0, 0x1234, 8, Ipv4Addr::new(192, 0, 2, 7));
        assert_eq!(
            read_answer(&other_seq, ROUTER4, TARGET4, 0x1234, 7, &TOKEN, false),
            Heard::NotOurs
        );
        let other_dest = error4(3, 1, 0x1234, 7, Ipv4Addr::new(192, 0, 2, 8));
        assert_eq!(
            read_answer(&other_dest, ROUTER4, TARGET4, 0x1234, 7, &TOKEN, false),
            Heard::NotOurs
        );
        // Cut short before the request's sequence: not enough to say.
        let mut short = error4(11, 0, 0x1234, 7, Ipv4Addr::new(192, 0, 2, 7));
        short.truncate(8 + 20 + 4);
        assert_eq!(
            read_answer(&short, ROUTER4, TARGET4, 0x1234, 7, &TOKEN, false),
            Heard::NotOurs
        );
    }

    #[test]
    fn ipv6_replies_and_errors_are_read() {
        let target: IpAddr = "2001:db8::7".parse().unwrap();
        let router: IpAddr = "2001:db8:ffff::1".parse().unwrap();
        let mut reply = echo_request(true, 0x1234, 7, &TOKEN);
        reply[0] = 129;
        assert_eq!(
            read_answer(&reply, target, target, 0x1234, 7, &TOKEN, false),
            Heard::Reply
        );
        // Time exceeded: the error, our request's IPv6 header, its first eight bytes.
        let mut err = vec![3, 0, 0, 0, 0, 0, 0, 0];
        let mut ip6 = vec![0x60, 0, 0, 0, 0, 24, 58, 1];
        ip6.extend_from_slice(&"2001:db8::100".parse::<Ipv6Addr>().unwrap().octets());
        ip6.extend_from_slice(&"2001:db8::7".parse::<Ipv6Addr>().unwrap().octets());
        err.extend_from_slice(&ip6);
        err.extend_from_slice(&echo_request(true, 0x1234, 7, &TOKEN)[..8]);
        assert_eq!(
            read_answer(&err, router, target, 0x1234, 7, &TOKEN, false),
            Heard::Error {
                kind: ErrorKind::TimeExceeded,
                from: router
            }
        );
        err[0] = 1;
        assert_eq!(
            read_answer(&err, router, target, 0x1234, 7, &TOKEN, false),
            Heard::Error {
                kind: ErrorKind::Unreachable,
                from: router
            }
        );
    }

    #[test]
    fn what_was_heard_is_said_as_the_spawned_ping_says_it() {
        let ok = outcome_of(Some(Heard::Reply), Some(2.25), TARGET4);
        assert_eq!(
            (ok.outcome, ok.rtt_ms, ok.summary.as_str()),
            (Outcome::Success, Some(2.25), "Reply, 2.2 ms")
        );
        assert_eq!(
            outcome_of(Some(Heard::Reply), Some(0.2), TARGET4).summary,
            "Reply, <1 ms"
        );
        let t = outcome_of(None, None, TARGET4);
        assert_eq!(
            (t.outcome, t.summary.as_str()),
            (Outcome::Timeout, "Request timed out")
        );
        let e = outcome_of(
            Some(Heard::Error {
                kind: ErrorKind::TimeExceeded,
                from: ROUTER4,
            }),
            None,
            TARGET4,
        );
        assert_eq!(e.outcome, Outcome::Unreachable);
        assert!(
            e.summary.contains("time to live") && e.summary.contains("198.51.100.1"),
            "{}",
            e.summary
        );
        let u = outcome_of(
            Some(Heard::Error {
                kind: ErrorKind::Unreachable,
                from: ROUTER4,
            }),
            None,
            TARGET4,
        );
        assert_eq!(u.outcome, Outcome::Unreachable);
        assert!(
            u.summary.starts_with("Destination unreachable") && u.summary.contains("198.51.100.1"),
            "{}",
            u.summary
        );
    }

    /// The real socket, to this machine's own address: what macOS does with
    /// every ping, and Linux where its kernel lets this user open one.
    #[cfg(unix)]
    #[tokio::test]
    async fn loopback_answers_an_echo_sent_from_this_program() {
        let target = crate::validate::parse_target("127.0.0.1").unwrap();
        match ping(&target, 2_000).await {
            Ok(p) => {
                assert_eq!(p.outcome, Outcome::Success, "{}", p.summary);
                assert!(p.rtt_ms.is_some());
            }
            // Linux opens one only to the groups in ping_group_range; outside
            // them the socket is refused, which is what sends ping_once to the
            // system's ping instead. Refused is right there, and nowhere else.
            Err(Refused(e)) => {
                assert_eq!(
                    std::env::consts::OS,
                    "linux",
                    "the socket was refused on a platform that always allows it: {e}"
                );
                let range = std::fs::read_to_string("/proc/sys/net/ipv4/ping_group_range")
                    .unwrap_or_default();
                let gid = std::fs::read_to_string("/proc/self/status")
                    .unwrap_or_default()
                    .lines()
                    .find_map(|l| {
                        l.strip_prefix("Gid:")
                            .and_then(|r| r.split_whitespace().next())
                            .and_then(|g| g.parse::<u64>().ok())
                    })
                    .unwrap_or(0);
                let mut it = range
                    .split_whitespace()
                    .filter_map(|n| n.parse::<u64>().ok());
                let (lo, hi) = (it.next().unwrap_or(1), it.next().unwrap_or(0));
                assert!(
                    !(lo..=hi).contains(&gid),
                    "refused although group {gid} is in ping_group_range {range}: {e}"
                );
            }
        }
    }

    /// On the runtime's own clock, held still and moved on only when
    /// nothing is left to do: how long the ping waited is then its own
    /// timeout, and not also however long a busy machine took to run it.
    #[cfg(unix)]
    #[tokio::test(start_paused = true)]
    async fn a_documentation_address_is_silent_within_the_timeout() {
        let target = crate::validate::parse_target("192.0.2.1").unwrap();
        let started = tokio::time::Instant::now();
        if let Ok(p) = ping(&target, 300).await {
            assert_ne!(p.outcome, Outcome::Success, "{}", p.summary);
            assert!(
                started.elapsed() < std::time::Duration::from_millis(1_500),
                "{:?}",
                started.elapsed()
            );
        }
    }

    #[test]
    fn a_trace_ends_at_the_target_or_where_the_way_is_shut() {
        let router = ROUTER4;
        assert!(!ends_trace(&[
            Some(Heard::Error {
                kind: ErrorKind::TimeExceeded,
                from: router
            }),
            None
        ]));
        assert!(!ends_trace(&[None, None, None]));
        assert!(ends_trace(&[None, Some(Heard::Reply)]));
        assert!(ends_trace(&[Some(Heard::Error {
            kind: ErrorKind::Unreachable,
            from: router
        })]));
    }

    #[test]
    fn a_hops_probes_name_who_answered_and_how_long_it_took() {
        let hop = hop_from(
            3,
            &[
                (
                    Some(Heard::Error {
                        kind: ErrorKind::TimeExceeded,
                        from: ROUTER4,
                    }),
                    Some(4.5),
                ),
                (None, None),
                (Some(Heard::Reply), Some(6.0)),
            ],
            TARGET4,
        );
        assert_eq!(hop.hop, 3);
        use crate::traceroute::TracerouteProbe;
        assert_eq!(
            hop.probes[0],
            TracerouteProbe {
                host: Some("198.51.100.1".into()),
                rtt_ms: Some(4.5)
            }
        );
        assert_eq!(
            hop.probes[1],
            TracerouteProbe {
                host: None,
                rtt_ms: None
            }
        );
        assert_eq!(
            hop.probes[2],
            TracerouteProbe {
                host: Some("192.0.2.7".into()),
                rtt_ms: Some(6.0)
            }
        );
    }

    /// "Host is down" is what a Mac answers a send to an address on its own
    /// subnet that nothing holds. It is news of the address, like "no route
    /// to host", and not the socket being refused.
    #[cfg(unix)]
    #[test]
    fn an_address_that_is_down_or_out_of_reach_is_no_way_there_and_not_a_refusal() {
        for code in [
            libc_codes::EHOSTUNREACH,
            libc_codes::ENETUNREACH,
            libc_codes::EHOSTDOWN,
        ] {
            assert!(
                no_way_there(&std::io::Error::from_raw_os_error(code)),
                "{code}"
            );
        }
        // The numbers are each platform's own: the system says what they mean.
        let said = |code| {
            std::io::Error::from_raw_os_error(code)
                .to_string()
                .to_lowercase()
        };
        assert!(
            said(libc_codes::EHOSTDOWN).contains("host is down"),
            "{}",
            said(libc_codes::EHOSTDOWN)
        );
        assert!(
            said(libc_codes::EHOSTUNREACH).contains("no route to host"),
            "{}",
            said(libc_codes::EHOSTUNREACH)
        );
        assert!(
            said(libc_codes::ENETUNREACH).contains("network is unreachable"),
            "{}",
            said(libc_codes::ENETUNREACH)
        );
        // What a sandbox answers is a refusal, and so is anything else.
        assert!(!no_way_there(&std::io::Error::from(
            std::io::ErrorKind::PermissionDenied
        )));
        assert!(!no_way_there(&std::io::Error::other("something else")));
    }

    /// A resolver that never answers keeps neither a ping nor a trace past
    /// its timeout: no name server answering is an ordinary day on a
    /// management network.
    #[cfg(unix)]
    #[tokio::test(start_paused = true)]
    async fn a_name_lookup_that_never_answers_ends_at_the_timeout() {
        let never = || std::future::pending::<Option<IpAddr>>();
        // The runtime's clock, as above: the waits measured are the lookups'.
        let started = tokio::time::Instant::now();
        let p = ping_at(never(), 200)
            .await
            .expect("no socket is opened before the address is known");
        assert_eq!(p.outcome, Outcome::Timeout, "{}", p.summary);
        assert_eq!(p.summary, "DNS lookup timed out");
        let t = trace_at("core.example".into(), never(), 200, std::future::pending())
            .await
            .expect("no socket is opened before the address is known");
        assert!(t.hops.is_empty() && !t.complete, "{t:?}");
        assert!(
            started.elapsed() < std::time::Duration::from_millis(2_000),
            "{:?}",
            started.elapsed()
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_name_nobody_knows_is_said_so() {
        let p = ping_at(async { None }, 200)
            .await
            .expect("no socket is opened before the address is known");
        assert_eq!(p.outcome, Outcome::DnsFailure, "{}", p.summary);
        // Finished, with nothing sent: `traceroute::socket_trace_answer` says why.
        let t = trace_at(
            "core.example".into(),
            async { None },
            200,
            std::future::pending(),
        )
        .await
        .expect("no socket is opened before the address is known");
        assert!(t.hops.is_empty() && t.complete, "{t:?}");
    }

    /// Stopped, a trace has the hops it found by then, as one whose time ran
    /// out has: five routers answered, and the sixth hop was silent.
    #[cfg(unix)]
    #[tokio::test(start_paused = true)]
    async fn a_trace_stopped_by_hand_keeps_the_hops_it_found() {
        let router = |ttl: u32| IpAddr::from([198, 51, 100, ttl as u8]);
        // Each probe a tenth of a second; past the fifth hop none answers.
        let probe = |ttl: u32| async move {
            if ttl > 5 {
                tokio::time::sleep(std::time::Duration::from_millis(TRACE_WAIT_MS)).await;
                return Ok(None);
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            let kind = ErrorKind::TimeExceeded;
            Ok(Some((
                Heard::Error {
                    kind,
                    from: router(ttl),
                },
                100.0,
            )))
        };
        let after = |ms| tokio::time::sleep(std::time::Duration::from_millis(ms));
        let start = tokio::time::Instant::now();
        let end = start + std::time::Duration::from_secs(30);
        // 1.5 s for the five, 2 s for the sixth's first probe, and the stop
        // in the middle of its second.
        let t = walk("core.example".into(), TARGET4, end, after(4_500), probe)
            .await
            .unwrap();
        assert_eq!(start.elapsed(), std::time::Duration::from_millis(4_500));
        assert!(t.stopped && !t.complete, "{t:?}");
        assert_eq!(t.address, Some(TARGET4.to_string()));
        assert_eq!(t.hops.len(), 6, "{t:?}");
        for (i, hop) in t.hops[..5].iter().enumerate() {
            let at = router(i as u32 + 1).to_string();
            assert!(
                hop.probes.len() == 3 && hop.probes.iter().all(|p| p.host == Some(at.clone())),
                "{hop:?}"
            );
        }
        // One probe lost; the one waited for when it was stopped is not.
        assert_eq!(t.hops[5].probes.len(), 1, "{t:?}");

        // Out of time, not stopped.
        let end = tokio::time::Instant::now() + std::time::Duration::from_millis(1_000);
        let t = walk("core.example".into(), TARGET4, end, after(60_000), probe)
            .await
            .unwrap();
        assert!(!t.stopped && !t.complete && t.hops.len() == 4, "{t:?}");
    }

    /// Stopped while the name is still looked up, there is no hop to keep.
    #[cfg(unix)]
    #[tokio::test(start_paused = true)]
    async fn a_trace_stopped_while_its_name_is_looked_up_ends_at_once() {
        let started = tokio::time::Instant::now();
        let t = trace_at(
            "core.example".into(),
            std::future::pending(),
            30_000,
            tokio::time::sleep(std::time::Duration::from_millis(300)),
        )
        .await
        .expect("no socket is opened before the address is known");
        assert!(t.stopped && !t.complete && t.hops.is_empty(), "{t:?}");
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
    }

    /// Loopback is one hop away and answers it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_trace_to_loopback_is_one_hop_that_answers() {
        let target = crate::validate::parse_target("127.0.0.1").unwrap();
        if let Ok(r) = trace(&target, 10_000, std::future::pending()).await {
            assert!(r.complete, "{r:?}");
            assert_eq!(r.hops.len(), 1, "{r:?}");
            assert!(
                r.hops[0]
                    .probes
                    .iter()
                    .any(|p| p.host.as_deref() == Some("127.0.0.1") && p.rtt_ms.is_some()),
                "{r:?}"
            );
        }
    }

    #[test]
    fn a_mac_pings_from_this_program_windows_by_its_icmp_call_and_linux_starts_ping() {
        assert_eq!(PingMethod::for_os("macos"), PingMethod::Socket);
        assert_eq!(PingMethod::for_os("linux"), PingMethod::Program);
        assert_eq!(PingMethod::for_os("windows"), PingMethod::IcmpApi);
        assert_eq!(PingMethod::here(), PingMethod::for_os(std::env::consts::OS));
    }
}
