//! Telling a Windows computer from a network device before a login is sent.
//!
//! A discovery offers the project's network logins to addresses nobody has
//! described yet: a route's next hop, what answered a scan of a subnet, a
//! neighbour that said nothing of what it is. Where a Windows server or a
//! workstation answers, those logins are failed logins against its domain,
//! which count towards locking an account, and nothing there would answer a
//! network device's commands anyway. So a discovery logs in to none.
//!
//! Two things say a computer runs Windows, and neither needs a login:
//!
//! - its SSH server's own version line, which arrives before the key
//!   exchange ([`says_windows`]);
//! - the ports only Windows listens on ([`listens_as_windows`]): the RPC
//!   endpoint mapper (135) or remote management (5985, or 5986 over HTTPS),
//!   or file sharing and remote desktop together. One of the last two alone
//!   says nothing: Samba
//!   and xrdp run on anything, and a firewall may forward one of them to a
//!   computer behind it.

use std::net::IpAddr;
use std::time::Duration;

/// How long one port may take to accept.
pub const LOOK: Duration = Duration::from_millis(800);

const RPC: u16 = 135;
const SMB: u16 = 445;
const RDP: u16 = 3389;
const WINRM: u16 = 5985;
const WINRM_HTTPS: u16 = 5986;
/// A port nothing listens on. A firewall or a load balancer that accepts a
/// connection on every port accepts one here too, and then no open port of
/// its says anything.
const NOTHING: u16 = 1;

/// Whether an SSH server's version line (`SSH-2.0-…`) is one of a server
/// that runs only on Windows.
pub fn says_windows(version: &[u8]) -> bool {
    let said = String::from_utf8_lossy(version).to_ascii_lowercase();
    ["for_windows", "winsshd", "bitvise"]
        .iter()
        .any(|w| said.contains(w))
}

/// What the open ports say, or `None` where they do not say Windows.
fn read(open: &[u16]) -> Option<&'static str> {
    let has = |p: u16| open.contains(&p);
    if has(WINRM) {
        Some("it listens for Windows remote management (5985)")
    } else if has(WINRM_HTTPS) {
        Some("it listens for Windows remote management over HTTPS (5986)")
    } else if has(RPC) {
        Some("it listens for Windows RPC (135)")
    } else if has(SMB) && has(RDP) {
        Some("it listens for Windows file sharing and remote desktop (445 and 3389)")
    } else {
        None
    }
}

/// Why the computer at `host` is taken for a Windows one, from the ports it
/// accepts a connection on; `None` where they do not say so. Each is a
/// connection closed at once, with nothing sent. This computer itself is
/// not asked: it is Windows wherever Corelens runs on Windows, and what is
/// reached on it is a tunnel to something else.
pub async fn listens_as_windows(host: &str, wait: Duration) -> Option<&'static str> {
    let host = host.trim();
    if host.eq_ignore_ascii_case("localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
    {
        return None;
    }
    let (rpc, smb, rdp, winrm, winrm_https, nothing) = tokio::join!(
        accepts(host, RPC, wait),
        accepts(host, SMB, wait),
        accepts(host, RDP, wait),
        accepts(host, WINRM, wait),
        accepts(host, WINRM_HTTPS, wait),
        accepts(host, NOTHING, wait),
    );
    if nothing.is_some() {
        return None;
    }
    let open: Vec<u16> = [rpc, smb, rdp, winrm, winrm_https]
        .into_iter()
        .flatten()
        .collect();
    read(&open)
}

async fn accepts(host: &str, port: u16, wait: Duration) -> Option<u16> {
    let dialled = tokio::net::TcpStream::connect((host, port));
    matches!(tokio::time::timeout(wait, dialled).await, Ok(Ok(_))).then_some(port)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_windows_ssh_server_says_so_and_a_switch_does_not() {
        for windows in [
            "SSH-2.0-OpenSSH_for_Windows_9.5",
            "SSH-2.0-9.99 FlowSsh: Bitvise SSH Server (WinSSHD) 9.99",
        ] {
            assert!(says_windows(windows.as_bytes()), "{windows}");
        }
        for device in [
            "SSH-2.0-Cisco-1.25",
            "SSH-1.99-Cisco-1.25",
            "SSH-2.0-OpenSSH_8.4p1 Debian-5",
            "SSH-2.0-OpenSSH_9.6",
            "SSH-2.0-ROSSSH",
            "",
        ] {
            assert!(!says_windows(device.as_bytes()), "{device}");
        }
    }

    #[test]
    fn only_ports_that_are_windows_own_say_windows() {
        assert!(read(&[RPC]).is_some());
        assert!(read(&[WINRM]).is_some());
        // A server that listens for remote management over HTTPS alone.
        assert!(read(&[WINRM_HTTPS]).is_some_and(|why| why.contains("5986")));
        assert!(read(&[SMB, RDP]).is_some());
        // Samba, or a forwarded remote desktop, on something else.
        assert!(read(&[SMB]).is_none());
        assert!(read(&[RDP]).is_none());
        assert!(read(&[]).is_none());
    }

    #[tokio::test]
    async fn this_computer_is_not_asked() {
        for own in ["127.0.0.1", "::1", "localhost"] {
            assert_eq!(listens_as_windows(own, LOOK).await, None, "{own}");
        }
    }
}
