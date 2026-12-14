//! A ping sent by Windows' own ICMP call, `IcmpSendEcho` in iphlpapi.dll,
//! rather than by starting one `ping.exe` per address.
//!
//! The call answers with a number, an `IP_STATUS`, where `ping.exe`
//! answers with text in the system's language (and exits 0 on a router's
//! error); a sweep of many addresses is many calls rather than many
//! processes. Only an IPv4 address goes this way: a name and an IPv6
//! address stay with `ping.exe`, which looks the name up and speaks IPv6.
//! Wherever the call cannot be made, or comes back with something that is
//! not an answer about the target, `ping` says so and `icmp::ping_once`
//! starts `ping.exe` instead.
//!
//! Built from Microsoft's documentation of `IcmpSendEcho`, `ICMP_ECHO_REPLY`
//! and the `IP_STATUS` values in ipexport.h; the mapping is tested on every
//! platform, the call itself only on Windows.

use std::net::Ipv4Addr;

use crate::icmp::{format_rtt, PingParse};
use crate::types::Outcome;
use crate::validate::Target;

/// The `IP_STATUS` values of ipexport.h, written here so the mapping can be
/// tested on any platform. A test on Windows holds them to windows-sys's.
pub mod status {
    pub const IP_SUCCESS: u32 = 0;
    pub const IP_BUF_TOO_SMALL: u32 = 11001;
    pub const IP_DEST_NET_UNREACHABLE: u32 = 11002;
    pub const IP_DEST_HOST_UNREACHABLE: u32 = 11003;
    pub const IP_DEST_PROT_UNREACHABLE: u32 = 11004;
    pub const IP_DEST_PORT_UNREACHABLE: u32 = 11005;
    pub const IP_NO_RESOURCES: u32 = 11006;
    pub const IP_BAD_OPTION: u32 = 11007;
    pub const IP_HW_ERROR: u32 = 11008;
    pub const IP_PACKET_TOO_BIG: u32 = 11009;
    pub const IP_REQ_TIMED_OUT: u32 = 11010;
    pub const IP_BAD_REQ: u32 = 11011;
    pub const IP_BAD_ROUTE: u32 = 11012;
    pub const IP_TTL_EXPIRED_TRANSIT: u32 = 11013;
    pub const IP_TTL_EXPIRED_REASSEM: u32 = 11014;
    pub const IP_PARAM_PROBLEM: u32 = 11015;
    pub const IP_SOURCE_QUENCH: u32 = 11016;
    pub const IP_OPTION_TOO_BIG: u32 = 11017;
    pub const IP_BAD_DESTINATION: u32 = 11018;
    pub const IP_NEGOTIATING_IPSEC: u32 = 11032;
    pub const IP_DEST_UNREACHABLE: u32 = 11040;
    pub const IP_TIME_EXCEEDED: u32 = 11041;
    pub const IP_BAD_HEADER: u32 = 11042;
    pub const IP_UNRECOGNIZED_NEXT_HEADER: u32 = 11043;
    pub const IP_ICMP_ERROR: u32 = 11044;
    pub const IP_DEST_SCOPE_MISMATCH: u32 = 11045;
    pub const IP_GENERAL_FAILURE: u32 = 11050;
}

use status::*;

/// What one call came back with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    /// A reply in the buffer: its status, the address it came from, and its
    /// round trip in milliseconds.
    Reply {
        status: u32,
        from: Ipv4Addr,
        rtt_ms: u32,
    },
    /// No reply in the buffer: the call's last error.
    Failed { error: u32 },
}

/// The address the call is sent to, or `None` where `ping.exe` is asked:
/// a name, or an IPv6 address.
pub fn sent_by_call(target: &Target) -> Option<Ipv4Addr> {
    match target {
        Target::Ip(std::net::IpAddr::V4(ip)) => Some(*ip),
        _ => None,
    }
}

/// An address as `IcmpSendEcho` takes it, an `IPAddr`: network order, the
/// octets in memory as they are written.
pub fn network_order(ip: Ipv4Addr) -> u32 {
    u32::from_ne_bytes(ip.octets())
}

/// The reverse of [`network_order`], for the address a reply came from.
pub fn from_network_order(addr: u32) -> Ipv4Addr {
    Ipv4Addr::from(addr.to_ne_bytes())
}

/// The call's timeout: milliseconds, at least one, and no wrap past `u32`.
pub fn call_timeout(timeout_ms: u64) -> u32 {
    u32::try_from(timeout_ms.max(1)).unwrap_or(u32::MAX)
}

/// What a call came to, in the words `icmp::parse_ping_output` gives
/// `ping.exe`'s text, so a check reads the same whichever way it was sent.
/// `None` where it is not an answer about the target (a status not known
/// here, a buffer too small, a Windows error that is no `IP_STATUS`): the
/// caller asks `ping.exe` instead.
pub fn outcome_of(sent: Sent, target: Ipv4Addr) -> Option<PingParse> {
    let (status, from, rtt_ms) = match sent {
        Sent::Reply {
            status,
            from,
            rtt_ms,
        } => (status, Some(from), rtt_ms),
        Sent::Failed { error } => (error, None, 0),
    };
    // Who answered, where that is someone other than the target.
    let other = from.filter(|a| *a != target && !a.is_unspecified());
    let router = match other {
        Some(a) => format!("A router on the way ({a})"),
        None => "A router on the way".to_string(),
    };
    let parsed = |outcome, summary: String| PingParse {
        outcome,
        rtt_ms: None,
        summary,
    };
    Some(match status {
        IP_SUCCESS if from.is_some() => {
            // `ping.exe` prints a round trip of 0 as "time<1ms".
            let rtt = if rtt_ms == 0 { 0.5 } else { f64::from(rtt_ms) };
            PingParse {
                outcome: Outcome::Success,
                rtt_ms: Some(rtt),
                summary: format!("Reply, {} ms", format_rtt(rtt)),
            }
        }
        IP_REQ_TIMED_OUT => parsed(Outcome::Timeout, "Request timed out".into()),
        IP_TTL_EXPIRED_TRANSIT | IP_TTL_EXPIRED_REASSEM | IP_TIME_EXCEEDED => parsed(
            Outcome::Unreachable,
            format!(
                "{router} answered that the packet's time to live ran out (a routing loop, or too long a path); the target did not answer"
            ),
        ),
        IP_DEST_NET_UNREACHABLE
        | IP_DEST_HOST_UNREACHABLE
        | IP_DEST_PROT_UNREACHABLE
        | IP_DEST_PORT_UNREACHABLE
        | IP_BAD_ROUTE
        | IP_DEST_UNREACHABLE
        | IP_DEST_SCOPE_MISMATCH => parsed(
            Outcome::Unreachable,
            match other {
                Some(a) => format!("Destination unreachable (answered by {a})"),
                None => "Destination unreachable".into(),
            },
        ),
        IP_PACKET_TOO_BIG
        | IP_PARAM_PROBLEM
        | IP_SOURCE_QUENCH
        | IP_UNRECOGNIZED_NEXT_HEADER
        | IP_ICMP_ERROR => parsed(
            Outcome::Unreachable,
            format!(
                "{router} answered with an ICMP error ({}, status {status}); the target did not answer",
                router_error(status)
            ),
        ),
        IP_NO_RESOURCES
        | IP_BAD_OPTION
        | IP_HW_ERROR
        | IP_BAD_REQ
        | IP_OPTION_TOO_BIG
        | IP_BAD_DESTINATION
        | IP_NEGOTIATING_IPSEC
        | IP_BAD_HEADER
        | IP_GENERAL_FAILURE => parsed(
            Outcome::OsError,
            format!(
                "Windows could not send the ping: {} (status {status})",
                local_failure(status)
            ),
        ),
        _ => return None,
    })
}

fn router_error(status: u32) -> &'static str {
    match status {
        IP_PACKET_TOO_BIG => "packet too big",
        IP_PARAM_PROBLEM => "parameter problem",
        IP_SOURCE_QUENCH => "source quench",
        IP_UNRECOGNIZED_NEXT_HEADER => "unrecognised next header",
        _ => "an error of another kind",
    }
}

fn local_failure(status: u32) -> &'static str {
    match status {
        IP_NO_RESOURCES => "not enough resources",
        IP_BAD_OPTION => "a bad IP option",
        IP_HW_ERROR => "a hardware error",
        IP_BAD_REQ => "a bad request",
        IP_OPTION_TOO_BIG => "an IP option too big",
        IP_BAD_DESTINATION => "a destination it will not send to",
        IP_NEGOTIATING_IPSEC => "IPsec still being negotiated",
        IP_BAD_HEADER => "a bad header",
        _ => "general failure",
    }
}

/// The call could not be made here, or did not answer about the target:
/// the caller starts `ping.exe` instead.
#[derive(Debug)]
pub struct NotSent;

/// What became of a blocking call given a time to finish in.
#[derive(Debug, PartialEq, Eq)]
pub enum Blocking<T> {
    /// It returned, with this.
    Done(T),
    /// It started and had not returned when the time was up.
    Overran,
    /// It never ran to an end: the runtime dropped it, or it panicked.
    Lost,
}

/// Runs `call` on tokio's blocking pool and waits at most `wall` for it,
/// counted from when it starts. A call queued behind a busy pool (another
/// sweep, the checks, the app's own blocking work) has not been sent yet,
/// and counting its wait as the target's silence would report a host that
/// answers as timed out. A call whose caller has gone by the time a thread
/// takes it up (a stopped sweep) is not made at all.
pub async fn within<T, F>(call: F, wall: std::time::Duration) -> Blocking<T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let (started, has_started) = tokio::sync::oneshot::channel::<()>();
    let task = tokio::task::spawn_blocking(move || {
        // No one waiting any more: the caller was dropped while this sat
        // in the queue.
        started.send(()).ok()?;
        Some(call())
    });
    // Dropped unsent: the runtime let the task go before it ran.
    if has_started.await.is_err() {
        return Blocking::Lost;
    }
    match tokio::time::timeout(wall, task).await {
        Err(_) => Blocking::Overran,
        Ok(Err(_)) | Ok(Ok(None)) => Blocking::Lost,
        Ok(Ok(Some(v))) => Blocking::Done(v),
    }
}

/// One echo to an IPv4 address through `IcmpSendEcho`, answered within
/// `timeout_ms` or not. The call blocks, so it runs on tokio's blocking
/// pool; the sweep's own limit on pings at once bounds how many do.
#[cfg(windows)]
pub async fn ping(target: &Target, timeout_ms: u64) -> Result<PingParse, NotSent> {
    use std::time::Duration;

    let ip = sent_by_call(target).ok_or(NotSent)?;
    let wait = call_timeout(timeout_ms);
    // The call ends at its own timeout; this is only so a call that never
    // returns cannot hold a slot of the sweep.
    let wall = Duration::from_millis(timeout_ms.saturating_add(2_000));
    let sent = match within(move || sys::send(ip, wait), wall).await {
        Blocking::Overran => {
            return Ok(PingParse {
                outcome: Outcome::Timeout,
                rtt_ms: None,
                summary: "Ping did not return within the timeout".into(),
            })
        }
        Blocking::Lost | Blocking::Done(Err(NotSent)) => return Err(NotSent),
        Blocking::Done(Ok(sent)) => sent,
    };
    outcome_of(sent, ip).ok_or(NotSent)
}

#[cfg(windows)]
mod sys {
    use std::net::Ipv4Addr;

    use windows_sys::Win32::Foundation::{GetLastError, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, ICMP_ECHO_REPLY,
    };

    use super::{from_network_order, network_order, NotSent, Sent};

    /// The echo's data: the 32 bytes `ping.exe` sends.
    const REQUEST: &[u8; 32] = b"abcdefghijklmnopqrstuvwabcdefghi";

    /// A handle from `IcmpCreateFile`, closed when dropped. One per call:
    /// Microsoft's documentation does not say one handle may be used by
    /// several threads at once, and opening one is a call, not a process.
    struct Handle(HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: the handle came from IcmpCreateFile, was checked valid,
            // and is closed once, here.
            unsafe { IcmpCloseHandle(self.0) };
        }
    }

    pub(super) fn send(ip: Ipv4Addr, timeout_ms: u32) -> Result<Sent, NotSent> {
        // SAFETY: no arguments; the result is checked before it is used.
        let handle = unsafe { IcmpCreateFile() };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return Err(NotSent);
        }
        let handle = Handle(handle);

        // One ICMP_ECHO_REPLY, the echoed data, the eight bytes of an ICMP
        // error message, and room to spare; as u64s, so the reply at its
        // start is aligned for the pointer it holds.
        let bytes = std::mem::size_of::<ICMP_ECHO_REPLY>() + REQUEST.len() + 8 + 256;
        let mut buffer = vec![0u64; bytes.div_ceil(8)];
        let size = u32::try_from(buffer.len() * 8).map_err(|_| NotSent)?;

        // SAFETY: the handle is open; the request data and the reply buffer
        // outlive the call, which returns only when it is done with them;
        // the sizes given are theirs; no options are passed.
        let replies = unsafe {
            IcmpSendEcho(
                handle.0,
                network_order(ip),
                REQUEST.as_ptr().cast(),
                REQUEST.len() as u16,
                std::ptr::null(),
                buffer.as_mut_ptr().cast(),
                size,
                timeout_ms,
            )
        };
        if replies == 0 {
            // SAFETY: no arguments; read straight after the call it is about.
            let error = unsafe { GetLastError() };
            return Ok(Sent::Failed { error });
        }
        // SAFETY: the call wrote at least one ICMP_ECHO_REPLY at the start of
        // the buffer, which is large enough for it and aligned for it.
        let reply = unsafe { std::ptr::read(buffer.as_ptr().cast::<ICMP_ECHO_REPLY>()) };
        Ok(Sent::Reply {
            status: reply.Status,
            from: from_network_order(reply.Address),
            rtt_ms: reply.RoundTripTime,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Outcome;
    use crate::validate::parse_target;

    const TARGET: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 9);
    const ROUTER: Ipv4Addr = Ipv4Addr::new(198, 51, 100, 1);

    fn reply(status: u32, from: Ipv4Addr, rtt_ms: u32) -> Option<PingParse> {
        outcome_of(
            Sent::Reply {
                status,
                from,
                rtt_ms,
            },
            TARGET,
        )
    }

    #[test]
    fn an_echo_reply_is_a_reply_with_its_time() {
        let p = reply(IP_SUCCESS, TARGET, 3).unwrap();
        assert_eq!(
            (p.outcome, p.rtt_ms, p.summary.as_str()),
            (Outcome::Success, Some(3.0), "Reply, 3 ms")
        );
        // Under a millisecond reads as ping.exe's "time<1ms" does.
        let p = reply(IP_SUCCESS, TARGET, 0).unwrap();
        assert_eq!(
            (p.outcome, p.rtt_ms, p.summary.as_str()),
            (Outcome::Success, Some(0.5), "Reply, <1 ms")
        );
    }

    #[test]
    fn a_time_to_live_running_out_on_the_way_is_not_a_reply() {
        for status in [
            IP_TTL_EXPIRED_TRANSIT,
            IP_TTL_EXPIRED_REASSEM,
            IP_TIME_EXCEEDED,
        ] {
            let p = reply(status, ROUTER, 4).unwrap();
            assert_eq!(p.outcome, Outcome::Unreachable, "{status}");
            assert_eq!(p.rtt_ms, None, "{status}");
            assert!(p.summary.contains("198.51.100.1"), "{status}: {p:?}");
            assert!(p.summary.contains("time to live"), "{status}: {p:?}");
        }
    }

    #[test]
    fn every_unreachable_code_is_unreachable() {
        for status in [
            IP_DEST_NET_UNREACHABLE,
            IP_DEST_HOST_UNREACHABLE,
            IP_DEST_PROT_UNREACHABLE,
            IP_DEST_PORT_UNREACHABLE,
            IP_BAD_ROUTE,
            IP_DEST_UNREACHABLE,
            IP_DEST_SCOPE_MISMATCH,
        ] {
            // From a router on the way, which is named.
            let p = reply(status, ROUTER, 1).unwrap();
            assert_eq!(p.outcome, Outcome::Unreachable, "{status}");
            assert_eq!(p.rtt_ms, None);
            assert_eq!(
                p.summary, "Destination unreachable (answered by 198.51.100.1)",
                "{status}"
            );
            // From the target itself, or from no address at all.
            for from in [TARGET, Ipv4Addr::UNSPECIFIED] {
                let p = reply(status, from, 1).unwrap();
                assert_eq!(
                    (p.outcome, p.summary.as_str()),
                    (Outcome::Unreachable, "Destination unreachable"),
                    "{status} {from}"
                );
            }
        }
    }

    /// A host missing from this machine's own network: Windows answers for
    /// it from this machine's address, and `ping.exe` exits 0 on that.
    #[test]
    fn a_neighbour_that_never_answered_is_unreachable_not_a_reply() {
        let own = Ipv4Addr::new(192, 0, 2, 5);
        let p = reply(IP_DEST_HOST_UNREACHABLE, own, 0).unwrap();
        assert_eq!(p.outcome, Outcome::Unreachable);
        assert!(!p.outcome.is_success());
    }

    #[test]
    fn another_icmp_error_from_the_way_is_not_a_reply() {
        for status in [
            IP_PACKET_TOO_BIG,
            IP_PARAM_PROBLEM,
            IP_SOURCE_QUENCH,
            IP_UNRECOGNIZED_NEXT_HEADER,
            IP_ICMP_ERROR,
        ] {
            let p = reply(status, ROUTER, 1).unwrap();
            assert_eq!(p.outcome, Outcome::Unreachable, "{status}");
            assert!(p.summary.contains("198.51.100.1"), "{status}: {p:?}");
            assert!(p.summary.contains("did not answer"), "{status}: {p:?}");
        }
    }

    #[test]
    fn no_answer_in_time_is_a_timeout() {
        let p = reply(IP_REQ_TIMED_OUT, Ipv4Addr::UNSPECIFIED, 0).unwrap();
        assert_eq!(
            (p.outcome, p.rtt_ms, p.summary.as_str()),
            (Outcome::Timeout, None, "Request timed out")
        );
        // The call itself returning nothing, with the same status as its
        // last error, is the same timeout.
        let p = outcome_of(
            Sent::Failed {
                error: IP_REQ_TIMED_OUT,
            },
            TARGET,
        )
        .unwrap();
        assert_eq!(p.outcome, Outcome::Timeout);
        let p = outcome_of(
            Sent::Failed {
                error: IP_DEST_HOST_UNREACHABLE,
            },
            TARGET,
        )
        .unwrap();
        assert_eq!(
            (p.outcome, p.summary.as_str()),
            (Outcome::Unreachable, "Destination unreachable")
        );
    }

    #[test]
    fn a_failure_on_this_machine_is_an_os_error_naming_it() {
        for status in [
            IP_NO_RESOURCES,
            IP_BAD_OPTION,
            IP_HW_ERROR,
            IP_BAD_REQ,
            IP_OPTION_TOO_BIG,
            IP_BAD_DESTINATION,
            IP_NEGOTIATING_IPSEC,
            IP_BAD_HEADER,
            IP_GENERAL_FAILURE,
        ] {
            let p = reply(status, Ipv4Addr::UNSPECIFIED, 0).unwrap();
            assert_eq!(p.outcome, Outcome::OsError, "{status}");
            assert!(p.summary.contains(&status.to_string()), "{p:?}");
            let p = outcome_of(Sent::Failed { error: status }, TARGET).unwrap();
            assert_eq!(p.outcome, Outcome::OsError, "{status}");
        }
    }

    /// What is not an answer about the target at all (a buffer this program
    /// sized wrong, a Windows error that is not an IP status) is handed back,
    /// so `ping.exe` is asked instead.
    #[test]
    fn what_is_not_an_answer_goes_back_to_ping_exe() {
        assert_eq!(reply(IP_BUF_TOO_SMALL, TARGET, 0), None);
        assert_eq!(reply(12_345, TARGET, 0), None);
        // ERROR_INVALID_PARAMETER and ERROR_NOT_ENOUGH_MEMORY.
        assert_eq!(outcome_of(Sent::Failed { error: 87 }, TARGET), None);
        assert_eq!(outcome_of(Sent::Failed { error: 8 }, TARGET), None);
        assert_eq!(
            outcome_of(
                Sent::Failed {
                    error: IP_BUF_TOO_SMALL
                },
                TARGET
            ),
            None
        );
    }

    #[test]
    fn only_an_ipv4_address_goes_through_the_call() {
        let v4 = parse_target("192.0.2.1").unwrap();
        let v6 = parse_target("2001:db8::1").unwrap();
        let name = parse_target("core-sw1.example.test").unwrap();
        assert_eq!(sent_by_call(&v4), Some(Ipv4Addr::new(192, 0, 2, 1)));
        assert_eq!(sent_by_call(&v6), None);
        assert_eq!(sent_by_call(&name), None);
    }

    /// The address is handed to Windows in network order: the octets in
    /// memory as they are written.
    #[test]
    fn the_address_goes_to_windows_in_network_order() {
        let a = Ipv4Addr::new(192, 0, 2, 9);
        assert_eq!(network_order(a).to_ne_bytes(), [192, 0, 2, 9]);
        assert_eq!(from_network_order(network_order(a)), a);
    }

    #[test]
    fn the_timeout_is_never_zero_and_never_wraps() {
        assert_eq!(call_timeout(0), 1);
        assert_eq!(call_timeout(1500), 1500);
        assert_eq!(call_timeout(u64::MAX), u32::MAX);
    }

    /// A call waiting for a thread of a busy blocking pool has not started:
    /// the time it is given counts from when it starts, so a host that would
    /// answer is not reported as timed out because other work held the pool.
    #[test]
    fn time_waiting_for_a_thread_is_not_the_calls_time() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .max_blocking_threads(1)
            .enable_time()
            .build()
            .unwrap();
        rt.block_on(async {
            // The pool's one thread, busy for longer than the call's time.
            let busy = tokio::task::spawn_blocking(|| {
                std::thread::sleep(std::time::Duration::from_millis(400))
            });
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            let got = within(|| 7, std::time::Duration::from_millis(150)).await;
            assert_eq!(got, Blocking::Done(7));
            busy.await.unwrap();
        });
    }

    /// A sweep that is stopped drops its pings. One still queued for a
    /// thread of a busy pool is not sent afterwards: stopping stops the
    /// echoes, as killing `ping.exe` did.
    #[test]
    fn a_call_given_up_before_it_started_is_never_made() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        use std::time::Duration;

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .max_blocking_threads(1)
            .enable_time()
            .build()
            .unwrap();
        let made = Arc::new(AtomicBool::new(false));
        rt.block_on(async {
            // The pool's one thread is held until the call has been given
            // up, however slow the machine: no clock decides the order.
            let (release, held) = std::sync::mpsc::channel::<()>();
            let started = Arc::new(AtomicBool::new(false));
            let running = Arc::clone(&started);
            let busy = tokio::task::spawn_blocking(move || {
                running.store(true, Ordering::SeqCst);
                let _ = held.recv();
            });
            while !started.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            let flag = Arc::clone(&made);
            // Queued behind the busy thread, then given up, as a stopped
            // sweep's select gives up its ping.
            let given_up = tokio::time::timeout(
                Duration::from_millis(30),
                within(
                    move || flag.store(true, Ordering::SeqCst),
                    Duration::from_secs(5),
                ),
            )
            .await;
            assert!(given_up.is_err());
            release.send(()).unwrap();
            busy.await.unwrap();
            // Room for the queued task to run, if it were going to.
            tokio::time::sleep(Duration::from_millis(100)).await;
        });
        assert!(
            !made.load(Ordering::SeqCst),
            "the call was made after it was given up"
        );
    }

    /// A call that runs past its time is told apart from one that returned.
    #[test]
    fn a_call_that_runs_past_its_time_overran() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_time()
            .build()
            .unwrap();
        rt.block_on(async {
            let got = within(
                || std::thread::sleep(std::time::Duration::from_millis(300)),
                std::time::Duration::from_millis(50),
            )
            .await;
            assert_eq!(got, Blocking::Overran);
        });
    }

    /// The status numbers written here are the ones Windows uses.
    #[cfg(windows)]
    #[test]
    fn the_status_numbers_are_windows_own() {
        use windows_sys::Win32::NetworkManagement::IpHelper as ip;
        let pairs = [
            (IP_SUCCESS, ip::IP_SUCCESS),
            (IP_BUF_TOO_SMALL, ip::IP_BUF_TOO_SMALL),
            (IP_DEST_NET_UNREACHABLE, ip::IP_DEST_NET_UNREACHABLE),
            (IP_DEST_HOST_UNREACHABLE, ip::IP_DEST_HOST_UNREACHABLE),
            (IP_DEST_PROT_UNREACHABLE, ip::IP_DEST_PROT_UNREACHABLE),
            (IP_DEST_PORT_UNREACHABLE, ip::IP_DEST_PORT_UNREACHABLE),
            (IP_NO_RESOURCES, ip::IP_NO_RESOURCES),
            (IP_BAD_OPTION, ip::IP_BAD_OPTION),
            (IP_HW_ERROR, ip::IP_HW_ERROR),
            (IP_PACKET_TOO_BIG, ip::IP_PACKET_TOO_BIG),
            (IP_REQ_TIMED_OUT, ip::IP_REQ_TIMED_OUT),
            (IP_BAD_REQ, ip::IP_BAD_REQ),
            (IP_BAD_ROUTE, ip::IP_BAD_ROUTE),
            (IP_TTL_EXPIRED_TRANSIT, ip::IP_TTL_EXPIRED_TRANSIT),
            (IP_TTL_EXPIRED_REASSEM, ip::IP_TTL_EXPIRED_REASSEM),
            (IP_PARAM_PROBLEM, ip::IP_PARAM_PROBLEM),
            (IP_SOURCE_QUENCH, ip::IP_SOURCE_QUENCH),
            (IP_OPTION_TOO_BIG, ip::IP_OPTION_TOO_BIG),
            (IP_BAD_DESTINATION, ip::IP_BAD_DESTINATION),
            (IP_NEGOTIATING_IPSEC, ip::IP_NEGOTIATING_IPSEC),
            (IP_DEST_UNREACHABLE, ip::IP_DEST_UNREACHABLE),
            (IP_TIME_EXCEEDED, ip::IP_TIME_EXCEEDED),
            (IP_BAD_HEADER, ip::IP_BAD_HEADER),
            (IP_UNRECOGNIZED_NEXT_HEADER, ip::IP_UNRECOGNIZED_NEXT_HEADER),
            (IP_ICMP_ERROR, ip::IP_ICMP_ERROR),
            (IP_DEST_SCOPE_MISMATCH, ip::IP_DEST_SCOPE_MISMATCH),
            (IP_GENERAL_FAILURE, ip::IP_GENERAL_FAILURE),
        ];
        for (here, windows) in pairs {
            assert_eq!(here, windows);
        }
    }

    /// The call itself, against this machine: run only on Windows.
    #[cfg(windows)]
    #[tokio::test]
    async fn loopback_answers_through_the_call() {
        let t = parse_target("127.0.0.1").unwrap();
        let p = ping(&t, 1_000).await.expect("the ICMP call is there");
        assert_eq!(p.outcome, Outcome::Success, "{p:?}");
        assert!(p.rtt_ms.is_some());
    }

    /// An address no one holds (TEST-NET-1) does not answer: a timeout or
    /// an unreachable, never a reply. Run only on Windows.
    #[cfg(windows)]
    #[tokio::test]
    async fn an_address_no_one_holds_does_not_answer_through_the_call() {
        let t = parse_target("192.0.2.1").unwrap();
        let p = ping(&t, 500).await.expect("the ICMP call is there");
        assert!(!p.outcome.is_success(), "{p:?}");
    }
}
