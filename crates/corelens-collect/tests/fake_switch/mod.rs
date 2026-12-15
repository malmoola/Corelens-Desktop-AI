//! A fake IOS switch served by russh, for the session engines to log
//! into: it echoes what is typed, answers a few `show` commands and
//! refuses the rest as IOS does. A password it refuses leaves both the
//! password method and keyboard-interactive on offer, as a switch's does.
//! Each one records what it saw.
#![allow(dead_code)] // each test binary uses part of it

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::server::{self, Auth as SshAuth, Msg, Session};
use russh::{Channel, ChannelId, MethodKind, MethodSet};

/// One per connection (russh clones the handler); `pending` holds input
/// until a newline, the way a real console does — scrapli writes the
/// command and the return as two packets, and answering the first would
/// hand it the whole reply as the echo.
#[derive(Clone, Default)]
pub struct FakeSwitch {
    pending: String,
    tap: Tap,
    /// Which connection this is, from 1.
    connection: usize,
    /// The switch some minutes on: a longer uptime and one more ARP entry.
    moved_on: bool,
}

/// What one fake switch saw: how many times a password was offered to it
/// (by the password method or as the answer to a keyboard-interactive
/// prompt), how many connections it took, the terminal each session asked
/// for, every line typed to it, in order, and which connection each
/// thing happened on.
#[derive(Clone, Default)]
pub struct Tap {
    pub offered: Arc<AtomicUsize>,
    pub connections: Arc<AtomicUsize>,
    pub terminals: Arc<Mutex<Vec<(String, u32, u32)>>>,
    pub typed: Arc<Mutex<Vec<String>>>,
    pub order: Arc<Mutex<Vec<usize>>>,
}

impl Tap {
    pub fn offered(&self) -> usize {
        self.offered.load(Ordering::SeqCst)
    }

    pub fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }

    /// The terminal type, columns and rows of each session, in order.
    pub fn terminals(&self) -> Vec<(String, u32, u32)> {
        self.terminals.lock().unwrap().clone()
    }

    pub fn typed(&self) -> Vec<String> {
        self.typed.lock().unwrap().clone()
    }

    /// The connection, from 1, of each thing the switch saw, in the order
    /// it saw them: a connection taken, then every line typed on it. One
    /// session at a time is a list that never goes back to an earlier
    /// connection.
    pub fn order(&self) -> Vec<usize> {
        self.order.lock().unwrap().clone()
    }
}

impl server::Handler for FakeSwitch {
    type Error = russh::Error;

    async fn auth_password(&mut self, _user: &str, password: &str) -> Result<SshAuth, Self::Error> {
        self.tap.offered.fetch_add(1, Ordering::SeqCst);
        if password == "correct-horse-fixture" {
            Ok(SshAuth::Accept)
        } else {
            Ok(refused())
        }
    }

    /// Asks for the password, counts the answer as a password offered and
    /// refuses it: the same account, the same failed login.
    async fn auth_keyboard_interactive(
        &mut self,
        _user: &str,
        _submethods: &str,
        response: Option<server::Response<'_>>,
    ) -> Result<SshAuth, Self::Error> {
        let Some(answers) = response else {
            return Ok(SshAuth::Partial {
                name: "".into(),
                instructions: "".into(),
                prompts: vec![("Password: ".into(), false)].into(),
            });
        };
        if answers.into_iter().any(|a| !a.is_empty()) {
            self.tap.offered.fetch_add(1, Ordering::SeqCst);
        }
        Ok(refused())
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn pty_request(
        &mut self,
        channel: ChannelId,
        term: &str,
        cols: u32,
        rows: u32,
        _pw: u32,
        _ph: u32,
        _modes: &[(russh::Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.tap
            .terminals
            .lock()
            .unwrap()
            .push((term.to_string(), cols, rows));
        // paramiko waits for the request's answer; a real device sends one.
        session.channel_success(channel)?;
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        session.data(channel, b"\r\nSW1#".to_vec())?;
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let typed = String::from_utf8_lossy(data).to_string();
        // A console echoes what is typed as it is typed, and runs the line on return.
        session.data(channel, typed.replace('\n', "\r\n").into_bytes())?;
        self.pending.push_str(&typed);
        let Some(nl) = self.pending.find(['\n', '\r']) else {
            return Ok(());
        };
        let line: String = self.pending.drain(..=nl).collect();
        self.pending = self.pending.trim_start_matches(['\r', '\n']).to_string();
        let command = line.trim();
        self.tap.typed.lock().unwrap().push(command.to_string());
        self.tap.order.lock().unwrap().push(self.connection);
        if command == SLOW_COMMAND {
            // The echo at once, as a console gives it; then nothing at all
            // for a while, then the whole answer.
            let later = session.handle();
            tokio::spawn(async move {
                tokio::time::sleep(SLOW_FOR).await;
                let _ = later
                    .data(
                        channel,
                        b"Temperature Value: 41 Degree Celsius\r\nSystem Temperature State: GREEN\r\nSW1#".to_vec(),
                    )
                    .await;
            });
            return Ok(());
        }
        let body: String = match command {
            "" | "terminal length 0" | "terminal width 512" | "terminal width 511" | "enable" => String::new(),
            "show version" => "Cisco IOS Software, C2960X Software (C2960X-UNIVERSALK9-M), Version 15.2(4)E7, RELEASE SOFTWARE (fc2)\r\n\
                 Technical Support: http://www.cisco.com/techsupport\r\n\
                 Copyright (c) 1986-2018 by Cisco Systems, Inc.\r\n\
                 Compiled Tue 18-Sep-18 13:07 by prod_rel_team\r\n\r\n\
                 ROM: Bootstrap program is C2960X boot loader\r\n\
                 BOOTLDR: C2960X Boot Loader (C2960X-HBOOT-M) Version 15.2(3r)E, RELEASE SOFTWARE (fc1)\r\n\r\n\
                 SW1 uptime is 3 weeks, 2 days, 4 hours, 12 minutes\r\n\
                 System returned to ROM by power-on\r\n\
                 System image file is \"flash:/c2960x-universalk9-mz.152-4.E7/c2960x-universalk9-mz.152-4.E7.bin\"\r\n\r\n\
                 cisco WS-C2960X-24TS-L (APM86XXX) processor (revision A0) with 524288K bytes of memory.\r\n\
                 Processor board ID FAKE0000001\r\n\
                 Last reset from power-on\r\n\
                 24 Gigabit Ethernet interfaces\r\n\
                 512K bytes of flash-simulated non-volatile configuration memory.\r\n\
                 Base ethernet MAC Address       : 00:00:00:00:00:01\r\n\
                 Model number                    : WS-C2960X-24TS-L\r\n\
                 System serial number            : FAKE0000001\r\n\r\n\
                 Switch Ports Model                     SW Version            SW Image\r\n\
                 ------ ----- -----                     ----------            ----------\r\n\
                 *    1 28    WS-C2960X-24TS-L          15.2(4)E7             C2960X-UNIVERSALK9-M\r\n\r\n\
                 Configuration register is 0xF\r\n"
                .into(),
            "show ip protocols" => "*** IP Routing is NSF aware ***\r\n\r\nRouting Protocol is \"ospf 1\"\r\n  Router ID 192.0.2.10\r\n".into(),
            "show ip arp" => "Protocol  Address          Age (min)  Hardware Addr   Type   Interface\r\n\
                 Internet  192.0.2.1               0   0000.0000.0001  ARPA   Vlan10\r\n\
                 Internet  192.0.2.10              -   0000.0000.0010  ARPA   Vlan10\r\n"
                .into(),
            "show ip interface brief" => "Interface              IP-Address      OK? Method Status                Protocol\r\n\
                 Vlan10                 192.0.2.10      YES NVRAM  up                    up\r\n\
                 GigabitEthernet1/0/1   unassigned      YES unset  up                    up\r\n"
                .into(),
            "show cdp neighbors detail" => "-------------------------\r\n\
                 Device ID: SW2.lab.example.net\r\n\
                 Entry address(es):\r\n  IP address: 192.0.2.11\r\n\
                 Platform: cisco WS-C2960X-24TS-L,  Capabilities: Switch IGMP\r\n\
                 Interface: GigabitEthernet1/0/1,  Port ID (outgoing port): GigabitEthernet1/0/2\r\n\
                 Holdtime : 137 sec\r\n\r\n\
                 Version :\r\nCisco IOS Software, C2960X Software (C2960X-UNIVERSALK9-M), Version 15.2(4)E7\r\n\r\n\
                 advertisement version: 2\r\n\
                 Total cdp entries displayed : 1\r\n"
                .into(),
            // What a live check asks about one destination.
            "show ip route 203.0.113.5" => "Routing entry for 203.0.113.0/24\r\n\
                 \x20 Known via \"ospf 1\", distance 110, metric 3, type inter area\r\n\
                 \x20 Last update from 198.51.100.2 on GigabitEthernet1/0/49, 00:10:11 ago\r\n\
                 \x20 Routing Descriptor Blocks:\r\n\
                 \x20 * 198.51.100.2, from 192.0.2.254, 00:10:11 ago, via GigabitEthernet1/0/49\r\n\
                 \x20     Route metric is 3, traffic share count is 1\r\n"
                .into(),
            "show ip cef exact-route 192.0.2.10 203.0.113.5" => "192.0.2.10 -> 203.0.113.5 =>IP adj out of GigabitEthernet1/0/49, addr 198.51.100.2\r\n".into(),
            "show running-config" => "Building configuration...\r\n\r\nhostname SW1\r\nenable secret 5 $1$FAKE$notarealhash\r\nsnmp-server community FAKE-COMMUNITY RO\r\nend\r\n".into(),
            _ => "% Invalid input detected at '^' marker.\r\n".into(),
        };
        let body = if self.moved_on {
            moved_on(command, body)
        } else {
            body
        };
        session.data(channel, format!("{body}SW1#").into_bytes())?;
        Ok(())
    }
}

/// A reply as the switch gives it some minutes later: the uptime has
/// grown, and the ARP table has one more entry.
fn moved_on(command: &str, body: String) -> String {
    match command {
        "show version" => body.replace("4 hours, 12 minutes", "4 hours, 19 minutes"),
        "show ip arp" => {
            format!("{body}Internet  192.0.2.77              5   0000.0000.0077  ARPA   Vlan10\r\n")
        }
        _ => body,
    }
}

/// A command the switch says nothing to for [`SLOW_FOR`] before answering.
pub const SLOW_COMMAND: &str = "show env temperature";
pub const SLOW_FOR: Duration = Duration::from_secs(4);

/// A login refused as a switch refuses one: the password method and
/// keyboard-interactive both stay on offer.
fn refused() -> SshAuth {
    SshAuth::Reject {
        proceed_with_methods: Some(MethodSet::from(
            &[MethodKind::Password, MethodKind::KeyboardInteractive][..],
        )),
        partial_success: false,
    }
}

pub async fn start_switch() -> u16 {
    start_tapped().await.0
}

/// A fake switch, and what it sees.
pub async fn start_tapped() -> (u16, Tap) {
    start_offering(russh::Preferred::DEFAULT).await
}

/// A fake switch that agrees only on what an old one does: a SHA-1 key
/// exchange, a CBC cipher and a SHA-1 MAC.
pub async fn start_old() -> (u16, Tap) {
    use russh::{cipher, kex, mac};
    let old = russh::Preferred {
        kex: std::borrow::Cow::Borrowed(&[kex::DH_G14_SHA1]),
        cipher: std::borrow::Cow::Borrowed(&[cipher::AES_128_CBC]),
        mac: std::borrow::Cow::Borrowed(&[mac::HMAC_SHA1]),
        ..russh::Preferred::DEFAULT
    };
    start_offering(old).await
}

/// A fake switch whose answers move on after its first `after`
/// connections: every later one sees a longer uptime and one more ARP
/// entry, as two sessions some minutes apart do.
pub async fn start_moving_on(after: usize) -> (u16, Tap) {
    start_as(russh::Preferred::DEFAULT, Some(after)).await
}

/// A fake switch offering `preferred`, and what it sees.
pub async fn start_offering(preferred: russh::Preferred) -> (u16, Tap) {
    start_as(preferred, None).await
}

async fn start_as(preferred: russh::Preferred, moves_on_after: Option<usize>) -> (u16, Tap) {
    let tap = Tap::default();
    let key = russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519)
        .expect("host key");
    let config = Arc::new(server::Config {
        inactivity_timeout: Some(Duration::from_secs(60)),
        auth_rejection_time: Duration::from_millis(1),
        keys: vec![key],
        preferred,
        ..Default::default()
    });
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = tap.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let connection = seen.connections.fetch_add(1, Ordering::SeqCst) + 1;
            seen.order.lock().unwrap().push(connection);
            let config = Arc::clone(&config);
            let seen = seen.clone();
            tokio::spawn(async move {
                let _ = server::run_stream(
                    config,
                    stream,
                    FakeSwitch {
                        pending: String::new(),
                        tap: seen.clone(),
                        connection,
                        moved_on: moves_on_after.is_some_and(|after| connection > after),
                    },
                )
                .await;
            });
        }
    });
    (port, tap)
}

/// A listener that passes each connection on to `port` and keeps the
/// first bytes the client sent on each: its SSH banner and, in clear, the
/// algorithms it offers.
pub async fn offers_seen(port: u16) -> (u16, Arc<Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&seen);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let front = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            let kept = Arc::clone(&kept);
            tokio::spawn(async move {
                let Ok(device) = tokio::net::TcpStream::connect(("127.0.0.1", port)).await else {
                    return;
                };
                let (mut from_client, mut to_client) = client.into_split();
                let (mut from_device, mut to_device) = device.into_split();
                tokio::spawn(async move {
                    let _ = tokio::io::copy(&mut from_device, &mut to_client).await;
                });
                let slot = {
                    let mut all = kept.lock().unwrap();
                    all.push(String::new());
                    all.len() - 1
                };
                let mut buf = [0u8; 4096];
                while let Ok(n) = from_client.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    {
                        let mut all = kept.lock().unwrap();
                        if all[slot].len() < 8192 {
                            all[slot].push_str(&String::from_utf8_lossy(&buf[..n]));
                        }
                    }
                    if to_device.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                }
            });
        }
    });
    (front, seen)
}

/// The older algorithms' names, as an offer carries them.
pub const OLDER_NAMES: [&str; 6] = [
    "diffie-hellman-group14-sha1",
    "diffie-hellman-group-exchange-sha1",
    "diffie-hellman-group1-sha1",
    "aes128-cbc",
    "aes256-cbc",
    "hmac-sha1",
];

/// The development sidecar (`CORELENS_SIDECAR_PYTHON`, or `sidecar/.venv`),
/// where there is one: a test that also drives the sidecar says so and
/// skips that half without it, because `cargo test` must run with no Python.
pub fn dev_sidecar() -> Option<corelens_collect::sidecar::SidecarLocation> {
    use std::path::PathBuf;
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let templates = repo.join("resources/templates/ntc");
    if let Ok(python) = std::env::var("CORELENS_SIDECAR_PYTHON") {
        let cwd = std::env::var("CORELENS_SIDECAR_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| repo.join("sidecar"));
        return Some(corelens_collect::sidecar::SidecarLocation {
            python: PathBuf::from(python),
            cwd,
            templates_dir: templates,
        });
    }
    let venv = repo.join("sidecar/.venv/bin/python");
    venv.exists()
        .then(|| corelens_collect::sidecar::SidecarLocation {
            python: venv,
            cwd: repo.join("sidecar"),
            templates_dir: templates,
        })
}
