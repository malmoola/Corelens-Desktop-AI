//! Telling a Windows computer, or another server, from a network device
//! before a login is sent.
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
//!
//! A server that is not Windows is a different matter: it is logged in to
//! where Servers is ticked under "Log in to", and only then. Before a login
//! the one thing that can say so of an address nothing has described is the
//! same version line, where it names an operating system servers run
//! ([`says_server`], [`answers_as_server`]).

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

/// The operating system an SSH server's version line (`SSH-2.0-…`) names,
/// where it is one that general-purpose servers run and no network device
/// this application reads does; `None` for every other line.
///
/// Deliberately short. Most network devices run OpenSSH, and many are built
/// on Debian, so `OpenSSH_9.6` or `Debian-5` says nothing of what answered.
/// A server whose line carries no such name (most other Linux distributions
/// send none) cannot be told from a network device before a login.
pub fn says_server(version: &[u8]) -> Option<&'static str> {
    let said = String::from_utf8_lossy(version).to_ascii_lowercase();
    [("ubuntu", "Ubuntu"), ("raspbian", "Raspbian")]
        .iter()
        .find(|(word, _)| said.contains(word))
        .map(|(_, name)| *name)
}

/// The most of a version line that is read, and of what may come before it.
const VERSION_MOST: usize = 4096;

/// The version line the SSH server at `host:port` sends when a connection
/// opens, without its line end; `None` where nothing is listening, or
/// nothing that begins `SSH-` arrived in `wait`. Nothing is sent: the
/// connection is closed as soon as the line is read, before the key
/// exchange and so before any login could be offered.
pub async fn ssh_version(host: &str, port: u16, wait: Duration) -> Option<Vec<u8>> {
    use tokio::io::AsyncReadExt;
    let read = async {
        let mut stream = tokio::net::TcpStream::connect((host.trim(), port))
            .await
            .ok()?;
        let mut got: Vec<u8> = Vec::new();
        let mut buf = [0u8; 512];
        loop {
            // Lines before the version line are allowed, and skipped.
            while let Some(end) = got.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = got.drain(..=end).collect();
                let line = line.strip_suffix(b"\n").unwrap_or(&line);
                let line = line.strip_suffix(b"\r").unwrap_or(line);
                if line.starts_with(b"SSH-") {
                    return Some(line.to_vec());
                }
            }
            if got.len() > VERSION_MOST {
                return None;
            }
            match stream.read(&mut buf).await {
                Ok(n) if n > 0 => got.extend_from_slice(&buf[..n]),
                _ => return None,
            }
        }
    };
    tokio::time::timeout(wait, read).await.ok().flatten()
}

/// Why the computer at `host` is taken for a server and not a network
/// device, from the version line its SSH server sends first
/// ([`says_server`]); `None` where the line does not say, or none came.
pub async fn answers_as_server(host: &str, port: u16, wait: Duration) -> Option<String> {
    let line = ssh_version(host, port, wait).await?;
    says_server(&line).map(|os| format!("its SSH server says it runs on {os}"))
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

    #[test]
    fn a_server_operating_system_is_named_only_where_the_line_names_one() {
        assert_eq!(
            says_server(b"SSH-2.0-OpenSSH_8.9p1 Ubuntu-3ubuntu0.6"),
            Some("Ubuntu")
        );
        assert_eq!(
            says_server(b"SSH-2.0-OpenSSH_7.9p1 Raspbian-10+deb10u2"),
            Some("Raspbian")
        );
        // Network devices: plain OpenSSH, Debian underneath, or their own.
        for device in [
            "SSH-2.0-Cisco-1.25",
            "SSH-2.0-OpenSSH_8.4p1 Debian-5",
            "SSH-2.0-OpenSSH_9.6",
            "SSH-2.0-OpenSSH_7.5 FreeBSD-20170903",
            "SSH-2.0-ROSSSH",
            "SSH-2.0-OpenSSH_for_Windows_9.5",
            "",
        ] {
            assert_eq!(says_server(device.as_bytes()), None, "{device}");
        }
    }

    /// Something on the loopback that sends `first` when a connection
    /// opens and counts every byte sent to it.
    async fn says_first(
        first: &'static [u8],
    ) -> (u16, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let sent = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = std::sync::Arc::clone(&sent);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let counted = std::sync::Arc::clone(&counted);
                tokio::spawn(async move {
                    let _ = stream.write_all(first).await;
                    let mut buf = [0u8; 256];
                    while let Ok(n) = stream.read(&mut buf).await {
                        if n == 0 {
                            break;
                        }
                        counted.fetch_add(n, std::sync::atomic::Ordering::SeqCst);
                    }
                });
            }
        });
        (port, sent)
    }

    #[tokio::test]
    async fn the_version_line_is_read_and_nothing_is_sent() {
        let wait = Duration::from_secs(2);
        let (port, sent) = says_first(b"SSH-2.0-OpenSSH_8.9p1 Ubuntu-3ubuntu0.6\r\n").await;
        assert_eq!(
            ssh_version("127.0.0.1", port, wait).await.as_deref(),
            Some(&b"SSH-2.0-OpenSSH_8.9p1 Ubuntu-3ubuntu0.6"[..])
        );
        assert_eq!(
            answers_as_server("127.0.0.1", port, wait).await.as_deref(),
            Some("its SSH server says it runs on Ubuntu")
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(sent.load(std::sync::atomic::Ordering::SeqCst), 0);

        // Lines before it are skipped; a switch's line names no server.
        let (port, _) = says_first(b"Authorised use only\r\nSSH-2.0-Cisco-1.25\n").await;
        assert_eq!(
            ssh_version("127.0.0.1", port, wait).await.as_deref(),
            Some(&b"SSH-2.0-Cisco-1.25"[..])
        );
        assert_eq!(answers_as_server("127.0.0.1", port, wait).await, None);

        // Something that is not SSH, and nothing at all.
        let (port, _) = says_first(b"login: ").await;
        assert_eq!(
            ssh_version("127.0.0.1", port, Duration::from_millis(300)).await,
            None
        );
        let closed = {
            let l = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                .await
                .unwrap();
            l.local_addr().unwrap().port()
        };
        assert_eq!(ssh_version("127.0.0.1", closed, wait).await, None);
    }

    #[tokio::test]
    async fn this_computer_is_not_asked() {
        for own in ["127.0.0.1", "::1", "localhost"] {
            assert_eq!(listens_as_windows(own, LOOK).await, None, "{own}");
        }
    }
}
