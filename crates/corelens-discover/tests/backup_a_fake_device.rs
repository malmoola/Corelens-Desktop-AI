//! Takes a real backup off a fake device, over a real SSH session.
//!
//! The unit tests cover the writer with text handed to it directly. This covers
//! the part in between: that a configuration read off a terminal — echoed,
//! prompt-terminated, containing a banner with a bare `#` — reaches the file
//! intact, and that a device which cannot produce one leaves no file behind.

use std::sync::Arc;
use std::time::Duration;

use russh::server::{self, Auth, Msg, Session};
use russh::{Channel, ChannelId};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use corelens_discover::backup::BackupKind;
use corelens_discover::capture::{run_backups, BackupOptions, BackupTarget};
use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::{Credentials, Secret, SshOptions};

/// A configuration with the things that trip a naive capture: a banner
/// containing a bare `#`, and enough lines to be plausible.
fn running_config(hostname: &str) -> String {
    let mut c = String::from("Building configuration...\r\n\r\nCurrent configuration : 2048 bytes\r\n!\r\nversion 15.2\r\n!\r\n");
    c.push_str(&format!("hostname {hostname}\r\n!\r\n"));
    c.push_str("banner motd #\r\nUnauthorized access prohibited\r\n#\r\n!\r\n");
    for i in 1..=6 {
        c.push_str(&format!(
            "interface GigabitEthernet0/{i}\r\n switchport mode access\r\n!\r\n"
        ));
    }
    c.push_str("snmp-server community s3cr3t RO\r\n!\r\nend\r\n");
    c
}

#[derive(Clone)]
struct FakeSwitch {
    hostname: String,
    /// The device logs in at `>` and refuses to escalate, like an account
    /// without privilege 15.
    stuck_in_user_mode: bool,
    enabled: Arc<std::sync::Mutex<bool>>,
    /// Every line the device received, in order.
    received: Arc<std::sync::Mutex<Vec<String>>>,
    /// A FortiGate or FortiSwitch, drawing `host # ` for a
    /// super_admin or `host $ ` for a read-only profile, with FortiOS's
    /// refusal for anything it does not have.
    fortios: Option<char>,
    /// An FTD managed by an FMC, as its own CLI greets a login: a banner,
    /// then a bare `> ` with no hostname in front, no `enable`, and its
    /// configuration as `show running-config`. From Cisco's documentation
    /// of the FTD command line, not a capture.
    ftd: bool,
    /// A FortiOS console left at its default, `output more`, when the host
    /// name begins `PAGED-`: a reply longer than a page stops at `--More-- `
    /// until a space is typed, and these are the pages still to come.
    pages: Arc<std::sync::Mutex<Vec<String>>>,
    /// Where `show running-config` waits, shared by several devices, to see
    /// how many of them are being read at once.
    gate: Option<Arc<Gate>>,
}

/// A place several fake devices pass through while their configuration is
/// read: it counts how many are inside together, and holds each one there
/// until enough have arrived, for a fixed while, or until it is opened.
struct Gate {
    inside: std::sync::atomic::AtomicUsize,
    peak: std::sync::atomic::AtomicUsize,
    /// How many have arrived so far.
    arrived: tokio::sync::watch::Sender<usize>,
    /// Opens the gate for everyone once this many have arrived.
    meet: usize,
    /// Each is held this long instead of waiting for the gate to open.
    hold: Option<Duration>,
    open: tokio::sync::watch::Sender<bool>,
}

impl Gate {
    fn new(meet: usize, hold: Option<Duration>) -> Arc<Gate> {
        Arc::new(Gate {
            inside: Default::default(),
            peak: Default::default(),
            arrived: tokio::sync::watch::Sender::new(0),
            meet,
            hold,
            open: tokio::sync::watch::Sender::new(false),
        })
    }

    /// Holds every arrival until `meet` of them are inside together.
    fn meeting(meet: usize) -> Arc<Gate> {
        Gate::new(meet, None)
    }

    /// Holds every arrival for `hold`, whoever else is there.
    fn holding(hold: Duration) -> Arc<Gate> {
        Gate::new(usize::MAX, Some(hold))
    }

    /// Holds every arrival until [`Gate::release`].
    fn closed() -> Arc<Gate> {
        Gate::new(usize::MAX, None)
    }

    fn release(&self) {
        self.open.send_replace(true);
    }

    /// The most that were ever inside at once.
    fn peak(&self) -> usize {
        self.peak.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn arrivals(&self) -> usize {
        *self.arrived.borrow()
    }

    async fn until_arrived(&self, n: usize) {
        let mut seen = self.arrived.subscribe();
        let _ = seen.wait_for(|a| *a >= n).await;
    }

    async fn pass(&self) {
        use std::sync::atomic::Ordering::SeqCst;
        let now = self.inside.fetch_add(1, SeqCst) + 1;
        self.peak.fetch_max(now, SeqCst);
        let mut count = 0;
        self.arrived.send_modify(|a| {
            *a += 1;
            count = *a;
        });
        if count >= self.meet {
            self.release();
        }
        match self.hold {
            Some(hold) => tokio::time::sleep(hold).await,
            None => {
                let mut open = self.open.subscribe();
                let _ = open.wait_for(|o| *o).await;
            }
        }
        self.inside.fetch_sub(1, SeqCst);
    }
}

/// An FTD's `show running-config`, as the FTD CLI prints it. Invented values.
fn ftd_config() -> String {
    let mut c = String::from(": Saved\r\n\r\n: \r\n: Serial Number: EXAMPLE0001\r\n: Hardware:   FPR-1120, 7765 MB RAM, CPU Atom C3000 series 2200 MHz, 1 CPU (8 cores)\r\n:\r\nNGFW Version 7.4.1 \r\n!\r\nhostname FTD-EXAMPLE\r\n");
    for i in 1..=4 {
        c.push_str(&format!("!\r\ninterface Ethernet1/{i}\r\n nameif inside{i}\r\n security-level 0\r\n ip address 192.0.2.{i} 255.255.255.0\r\n"));
    }
    c.push_str("!\r\nsnmp-server community not-a-real-community\r\n: end\r\n");
    c
}

/// A FortiOS configuration as `show` prints it: the version header, then
/// `config` blocks. Invented values.
fn fortios_config(hostname: &str) -> String {
    let mut c = String::from("#config-version=FGT60F-7.6.7-FW-build3704-260601:opmode=0:vdom=0:user=reader\r\n#conf_file_ver=1\r\n#buildno=3704\r\n#global_vdom=1\r\n");
    c.push_str(&format!("config system global\r\n    set hostname \"{hostname}\"\r\n    set timezone \"US/Central\"\r\nend\r\n"));
    for i in 1..=4 {
        c.push_str(&format!("config system interface\r\n    edit \"internal{i}\"\r\n        set vdom \"root\"\r\n        set type physical\r\n    next\r\nend\r\n"));
    }
    c
}

impl server::Handler for FakeSwitch {
    type Error = russh::Error;

    async fn auth_password(&mut self, _user: &str, password: &str) -> Result<Auth, Self::Error> {
        if password == "correct-horse" {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::Reject {
                proceed_with_methods: None,
                partial_success: false,
            })
        }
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

    async fn pty_request(
        &mut self,
        _channel: ChannelId,
        _term: &str,
        _cw: u32,
        _rh: u32,
        _pw: u32,
        _ph: u32,
        _modes: &[(russh::Pty, u32)],
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        // User mode draws '>', enable mode draws '#'. That difference is the
        // whole reason `enable` exists.
        if let Some(mark) = self.fortios {
            session.data(
                channel,
                format!("\r\n{} {mark} ", self.hostname).into_bytes(),
            )?;
            return Ok(());
        }
        if self.ftd {
            session.data(
                channel,
                b"\r\nCopyright 2004-2026, Cisco and/or its affiliates. All rights reserved.\r\nCisco Firepower Extensible Operating System (FX-OS) v2.14.1 (build 131)\r\nCisco Firepower 1120 Threat Defense v7.4.1 (build 172)\r\n\r\n> ".to_vec(),
            )?;
            return Ok(());
        }
        let mark = if self.stuck_in_user_mode { '>' } else { '#' };
        session.data(channel, format!("\r\n{}{mark}", self.hostname).into_bytes())?;
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let line = String::from_utf8_lossy(data);
        if let Some(mark) = self.fortios {
            let next = {
                let mut pages = self.pages.lock().unwrap();
                (!pages.is_empty()).then(|| (pages.remove(0), pages.is_empty()))
            };
            if let Some((page, last)) = next {
                // FortiOS answers the pager's keys without echoing them:
                // a space shows the next page, anything else ends the reply.
                self.received
                    .lock()
                    .unwrap()
                    .push(format!("<pager {:?}>", line.as_ref()));
                let tail = if line.as_ref() != " " {
                    self.pages.lock().unwrap().clear();
                    format!("\r\n{} {mark} ", self.hostname)
                } else if last {
                    format!("{} {mark} ", self.hostname)
                } else {
                    "--More-- ".to_string()
                };
                let body = if line.as_ref() == " " {
                    page
                } else {
                    String::new()
                };
                session.data(channel, format!("\r         \r{body}{tail}").into_bytes())?;
                return Ok(());
            }
        }
        let command = line.trim();
        if !command.is_empty() {
            self.received.lock().unwrap().push(command.to_string());
        }
        if let Some(mark) = self.fortios {
            // FortiOS has no `enable`, no `terminal length`, no running-config:
            // its configuration is `show`, for a read-only profile too.
            let body = match command {
                "" => String::new(),
                "show" | "show full-configuration" => fortios_config(&self.hostname),
                "get system status" => format!(
                    "Version: FortiGate-60F v7.6.7,build3704,260601 (GA.M)\r\nHostname: {}\r\n",
                    self.hostname
                ),
                other => format!(
                    "command parse error before '{}'\r\nCommand fail. Return code -61\r\n",
                    other.split_whitespace().last().unwrap_or(other)
                ),
            };
            if self.hostname.starts_with("PAGED-") {
                let lines: Vec<String> = body.split_inclusive("\r\n").map(str::to_string).collect();
                let mut pages: Vec<String> = lines.chunks(8).map(|c| c.concat()).collect();
                if pages.len() > 1 {
                    let first = pages.remove(0);
                    *self.pages.lock().unwrap() = pages;
                    session.data(
                        channel,
                        format!("{command}\r\n{first}--More-- ").into_bytes(),
                    )?;
                    return Ok(());
                }
            }
            session.data(
                channel,
                format!("{command}\r\n{body}{} {mark} ", self.hostname).into_bytes(),
            )?;
            return Ok(());
        }
        if self.ftd {
            let body = match command {
                "" => String::new(),
                "show running-config" => ftd_config(),
                "show version" => "-------------------[ FTD-EXAMPLE ]--------------------\r\nModel                     : Cisco Firepower 1120 Threat Defense (77) Version 7.4.1 (Build 172)\r\n".into(),
                _ => "Syntax error: Illegal parameter\r\n".into(),
            };
            session.data(channel, format!("{command}\r\n{body}> ").into_bytes())?;
            return Ok(());
        }
        let is_enabled = *self.enabled.lock().unwrap() || !self.stuck_in_user_mode;

        if command == "enable" {
            if self.stuck_in_user_mode {
                // Asks for a password and then refuses, staying at '>'.
                session.data(
                    channel,
                    format!("Password: \r\n% Access denied\r\n{}>", self.hostname).into_bytes(),
                )?;
            } else {
                *self.enabled.lock().unwrap() = true;
                session.data(channel, format!("\r\n{}#", self.hostname).into_bytes())?;
            }
            return Ok(());
        }

        if command == "show running-config" && is_enabled {
            if let Some(gate) = &self.gate {
                gate.pass().await;
            }
        }

        // A Nexus leaf, by its name: every table per VRF, the way NX-OS
        // prints them. The shapes are written from the platform's
        // documented output, not captured; the addresses are the
        // documentation ranges. It has no `vrf all` for IPv6 routes, so
        // that the plain spelling is seen to be fallen back to.
        let nexus = self.hostname.starts_with("NX-");
        let body: String = match command {
            "terminal length 0" | "terminal pager 0" => String::new(),
            "show version" if nexus => "Cisco Nexus Operating System (NX-OS) Software\r\nSoftware\r\n  NXOS: version 10.3(1)\r\n".into(),
            "show ip interface brief vrf all" if nexus => "IP Interface Status for VRF \"default\"(1)\r\nInterface            IP Address      Interface Status\r\nLo0                  192.0.2.1       protocol-up/link-up/admin-up\r\n\r\nIP Interface Status for VRF \"TENANT-A\"(3)\r\nInterface            IP Address      Interface Status\r\nVlan10               198.51.100.1    protocol-up/link-up/admin-up\r\n".into(),
            "show ip interface brief" if nexus => "IP Interface Status for VRF \"default\"(1)\r\nInterface            IP Address      Interface Status\r\nLo0                  192.0.2.1       protocol-up/link-up/admin-up\r\n".into(),
            "show ip route vrf all" if nexus => "IP Route Table for VRF \"default\"\r\n192.0.2.1/32, ubest/mbest: 2/0, attached\r\n    *via 192.0.2.1, Lo0, [0/0], 1d00h, local\r\n\r\nIP Route Table for VRF \"TENANT-A\"\r\n198.51.100.0/24, ubest/mbest: 1/0, attached\r\n    *via 198.51.100.1, Vlan10, [0/0], 1d00h, direct\r\n".into(),
            "show ipv6 route" if nexus => "IPv6 Routing Table for VRF \"default\"\r\n'*' denotes best ucast next-hop\r\n".into(),
            _ if nexus && command.ends_with("vrf all") => "% Invalid command at '^' marker.\r\n".into(),
            "show version" => "Fake Switch Software, Version 1.0\r\nuptime is 1 day\r\n".into(),
            "show clock" => "*12:00:00.000 UTC Thu Jan 1 2026\r\n".into(),
            "show ip interface brief" => "Interface              IP-Address      OK? Method Status                Protocol\r\nVlan10                 192.0.2.1       YES NVRAM  up                    up\r\n".into(),
            "show ip arp" => "Protocol  Address          Age (min)  Hardware Addr   Type   Interface\r\nInternet  192.0.2.7                0   0000.5e00.5301  ARPA   Vlan10\r\n".into(),
            // A device whose answer stops short of its closing line, by its
            // name: whatever cut it, the prompt came back after it.
            "show running-config" if is_enabled && self.hostname.starts_with("CUT-") => running_config(&self.hostname).replace("!\r\nend\r\n", ""),
            "show running-config" if is_enabled => running_config(&self.hostname),
            "show running-config" => "% Invalid input detected at '^' marker.\r\n".into(),
            "show startup-config" if is_enabled => running_config(&self.hostname),
            _ => "% Invalid input detected at '^' marker.\r\n".into(),
        };

        let mark = if is_enabled { '#' } else { '>' };
        session.data(
            channel,
            format!("{command}\r\n{body}{}{mark}", self.hostname).into_bytes(),
        )?;
        Ok(())
    }
}

async fn start(hostname: &str, stuck_in_user_mode: bool) -> u16 {
    start_with_log(hostname, stuck_in_user_mode).await.0
}

async fn start_with_log(
    hostname: &str,
    stuck_in_user_mode: bool,
) -> (u16, Arc<std::sync::Mutex<Vec<String>>>) {
    start_device(hostname, stuck_in_user_mode, None).await
}

async fn start_device(
    hostname: &str,
    stuck_in_user_mode: bool,
    fortios: Option<char>,
) -> (u16, Arc<std::sync::Mutex<Vec<String>>>) {
    start_any(hostname, stuck_in_user_mode, fortios, false).await
}

async fn start_any(
    hostname: &str,
    stuck_in_user_mode: bool,
    fortios: Option<char>,
    ftd: bool,
) -> (u16, Arc<std::sync::Mutex<Vec<String>>>) {
    let received = Arc::new(std::sync::Mutex::new(Vec::new()));
    let key =
        russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519).unwrap();
    let config = Arc::new(server::Config {
        inactivity_timeout: Some(Duration::from_secs(30)),
        auth_rejection_time: Duration::from_millis(1),
        keys: vec![key],
        ..Default::default()
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let switch = FakeSwitch {
        hostname: hostname.to_string(),
        stuck_in_user_mode,
        enabled: Arc::new(std::sync::Mutex::new(false)),
        pages: Arc::new(std::sync::Mutex::new(Vec::new())),
        received: Arc::clone(&received),
        fortios,
        ftd,
        gate: None,
    };
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let config = Arc::clone(&config);
            let switch = FakeSwitch {
                enabled: Arc::new(std::sync::Mutex::new(false)),
                pages: Arc::new(std::sync::Mutex::new(Vec::new())),
                ..switch.clone()
            };
            tokio::spawn(async move {
                let _ = server::run_stream(config, stream, switch).await;
            });
        }
    });
    (port, received)
}

fn temp_root(label: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("corelens-e2e-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn creds(password: &str) -> Credentials {
    Credentials {
        username: "admin".into(),
        password: Secret::new(password),
        enable_password: Some(Secret::new("enable-secret")),
    }
}

fn options(root: std::path::PathBuf, port: u16, kinds: Vec<BackupKind>) -> BackupOptions {
    BackupOptions {
        root,
        kinds,
        ssh: SshOptions {
            port,
            connect_timeout: Duration::from_secs(5),
            auth_timeout: Duration::from_secs(10),
            command_timeout: Duration::from_secs(10),
            login_transcript: None,
            support_capture: None,
            max_output_bytes: corelens_discover::ssh::DEFAULT_MAX_OUTPUT_BYTES,
        },
        second_factor: false,
        show: None,
        file_pattern: None,
        fallback_credentials: Vec::new(),
        remembered_logins: Default::default(),
        tables: false,
        snmp_copy: None,
        transport: Default::default(),
        telnet_port: 23,
    }
}

#[tokio::test]
async fn a_configuration_read_off_a_terminal_reaches_the_file_intact() {
    let port = start("CORE-SW-01", false).await;
    let root = temp_root("intact");
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(128);

    let run = run_backups(
        vec![BackupTarget {
            address: "127.0.0.1".into(),
            name: "seed-name".into(),
            commands: Vec::new(),
            site: String::new(),
        }],
        creds("correct-horse"),
        options(root.clone(), port, vec![BackupKind::Running]),
        store,
        "20260828-120000".into(),
        tx,
        CancellationToken::new(),
    )
    .await;

    assert!(
        run.failed.is_empty(),
        "unexpected failures: {:?}",
        run.failed
    );
    assert_eq!(run.saved.len(), 1);

    let saved = &run.saved[0];
    // Filed under the device's own name, not the one the caller guessed.
    assert_eq!(saved.name, "CORE-SW-01", "the device's own name should win");
    assert!(saved.path.contains("CORE-SW-01"), "got {}", saved.path);

    let text = std::fs::read_to_string(&saved.path).unwrap();
    assert!(text.contains("hostname CORE-SW-01"));
    // The banner's bare '#' must not have truncated the capture.
    assert!(
        text.contains("interface GigabitEthernet0/6"),
        "capture stopped early:\n{text}"
    );
    assert!(
        text.contains("snmp-server community"),
        "capture stopped early:\n{text}"
    );
    assert!(text.trim().ends_with("end"));
    // And the terminal's own noise must not have got in.
    assert!(
        !text.contains("CORE-SW-01#"),
        "a prompt reached the file:\n{text}"
    );
    assert!(
        !text.contains("show running-config"),
        "the echo reached the file:\n{text}"
    );

    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn an_ftd_at_its_bare_prompt_is_backed_up_from_show_running_config() {
    // An FTD managed by an FMC: the login lands at `> `, there is no enable,
    // and `show running-config` is what an engineer copies by hand.
    let (port, received) = start_any("", false, None, true).await;
    let root = temp_root("ftd");
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(128);

    let run = tokio::time::timeout(
        Duration::from_secs(60),
        run_backups(
            vec![BackupTarget {
                address: "127.0.0.1".into(),
                name: "FTD-1".into(),
                commands: Vec::new(),
                site: String::new(),
            }],
            creds("correct-horse"),
            options(
                root.clone(),
                port,
                vec![BackupKind::Running, BackupKind::Startup],
            ),
            store,
            "20260828-120000".into(),
            tx,
            CancellationToken::new(),
        ),
    )
    .await
    .expect("the backup finished");

    assert!(
        run.failed.is_empty(),
        "unexpected failures: {:?}",
        run.failed
    );
    assert_eq!(
        run.saved.len(),
        1,
        "the running configuration, and only it: {:?}",
        run.saved
    );
    let saved = &run.saved[0];
    assert_eq!(saved.kind, BackupKind::Running);
    // No hostname in the prompt: filed under the name it was drawn with.
    assert_eq!(saved.name, "FTD-1");
    let text = std::fs::read_to_string(&saved.path).unwrap();
    assert!(
        text.contains("NGFW Version 7.4.1") && text.contains("hostname FTD-EXAMPLE"),
        "{text}"
    );
    assert!(
        text.contains("interface Ethernet1/4") && text.trim_end().ends_with(": end"),
        "capture stopped early:\n{text}"
    );
    assert!(
        !text.trim_end().ends_with('>'),
        "the prompt reached the file:\n{text}"
    );
    let sent = received.lock().unwrap().clone();
    assert!(
        !sent.iter().any(|c| c == "enable"),
        "an FTD has no enable: {sent:?}"
    );
    assert!(
        !sent.iter().any(|c| c == "show startup-config"),
        "an FTD has no startup configuration to ask for: {sent:?}"
    );
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn a_device_stuck_in_user_mode_fails_instead_of_filing_an_error() {
    // The failure this is built to prevent: a file under the device's name
    // containing "% Invalid input", which looks like a backup until you need it.
    let port = start("EDGE-RTR", true).await;
    let root = temp_root("usermode");
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(128);

    let run = run_backups(
        vec![BackupTarget {
            address: "127.0.0.1".into(),
            name: "EDGE-RTR".into(),
            commands: Vec::new(),
            site: String::new(),
        }],
        creds("correct-horse"),
        options(root.clone(), port, vec![BackupKind::Running]),
        store,
        "20260828-120000".into(),
        tx,
        CancellationToken::new(),
    )
    .await;

    assert!(run.saved.is_empty(), "nothing should have been written");
    assert_eq!(run.failed.len(), 1);
    assert!(
        run.failed[0].reason.contains("user mode"),
        "the reason should name the cause: {}",
        run.failed[0].reason
    );

    // No stray folder suggesting the device was ever backed up.
    assert!(
        !root.join("EDGE-RTR").exists(),
        "an empty device folder was left behind"
    );
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn both_configurations_are_captured_separately() {
    let port = start("SW1", false).await;
    let root = temp_root("both");
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(128);

    let run = run_backups(
        vec![BackupTarget {
            address: "127.0.0.1".into(),
            name: "SW1".into(),
            commands: Vec::new(),
            site: String::new(),
        }],
        creds("correct-horse"),
        options(
            root.clone(),
            port,
            vec![BackupKind::Running, BackupKind::Startup],
        ),
        store,
        "20260828-120000".into(),
        tx,
        CancellationToken::new(),
    )
    .await;

    assert_eq!(run.saved.len(), 2, "got {:?}", run.saved);
    assert!(run.saved.iter().any(|s| s.path.contains("running-config")));
    assert!(run.saved.iter().any(|s| s.path.contains("startup-config")));
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn one_bad_device_does_not_stop_the_rest_of_a_bulk_run() {
    // Ninety-nine switches must not go unbacked because the hundredth is off.
    let good = start("SW-GOOD", false).await;
    let root = temp_root("bulk");
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);

    let run = run_backups(
        vec![
            BackupTarget {
                address: "127.0.0.9".into(),
                name: "SW-DEAD".into(),
                commands: Vec::new(),
                site: String::new(),
            },
            BackupTarget {
                address: "127.0.0.1".into(),
                name: "SW-GOOD".into(),
                commands: Vec::new(),
                site: String::new(),
            },
        ],
        creds("correct-horse"),
        options(root.clone(), good, vec![BackupKind::Running]),
        store,
        "20260828-120000".into(),
        tx,
        CancellationToken::new(),
    )
    .await;

    assert_eq!(run.failed.len(), 1, "the dead one should be recorded");
    assert_eq!(
        run.saved.len(),
        1,
        "the live one should still have been backed up"
    );
    assert_eq!(run.saved[0].name, "SW-GOOD");
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn with_no_backup_folder_chosen_nothing_is_attempted() {
    let port = start("SW1", false).await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(128);

    let run = run_backups(
        vec![BackupTarget {
            address: "127.0.0.1".into(),
            name: "SW1".into(),
            commands: Vec::new(),
            site: String::new(),
        }],
        creds("correct-horse"),
        options(std::path::PathBuf::new(), port, vec![BackupKind::Running]),
        store,
        "20260828-120000".into(),
        tx,
        CancellationToken::new(),
    )
    .await;

    assert!(run.saved.is_empty());
    assert_eq!(run.failed.len(), 1);
    assert!(
        run.failed[0].reason.contains("folder"),
        "got: {}",
        run.failed[0].reason
    );
}

// ------------------------------------------------------------------

fn show_options(
    root: std::path::PathBuf,
    port: u16,
    kinds: Vec<BackupKind>,
    commands: &[&str],
    paging: corelens_discover::showcmd::Paging,
) -> BackupOptions {
    let mut o = options(root, port, kinds);
    o.show = Some(corelens_discover::capture::ShowPlan {
        commands: commands.iter().map(|c| c.to_string()).collect(),
        paging,
    });
    o
}

#[tokio::test]
async fn show_commands_are_filed_as_one_capture_in_the_backup_folder() {
    let (port, received) = start_with_log("SW-SHOW", false).await;
    let root = temp_root("show");
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(128);

    let run = run_backups(
        vec![BackupTarget {
            address: "127.0.0.1".into(),
            name: "SW-SHOW".into(),
            // Per-device, on top of the global list.
            commands: vec!["show bogus".into()],
            site: String::new(),
        }],
        creds("correct-horse"),
        show_options(
            root.clone(),
            port,
            Vec::new(),
            &["show version", "show clock"],
            corelens_discover::showcmd::Paging::CiscoAsa,
        ),
        store,
        "20260101-120000".into(),
        tx,
        CancellationToken::new(),
    )
    .await;

    assert!(
        run.failed.is_empty(),
        "unexpected failures: {:?}",
        run.failed
    );
    assert_eq!(
        run.saved.len(),
        1,
        "one file per device per run: {:?}",
        run.saved
    );
    let saved = &run.saved[0];
    assert!(
        saved.path.contains("SW-SHOW"),
        "filed under the device: {}",
        saved.path
    );
    // The kind is still in the name, but the default now carries the
    // device and address after it, so the file identifies itself once it is
    // copied out of the folder.
    assert!(saved.path.contains("show-commands"), "got {}", saved.path);
    assert!(saved.path.ends_with(".txt"), "got {}", saved.path);

    let text = std::fs::read_to_string(&saved.path).unwrap();
    let v = text.find("show version").expect("show version heading");
    let c = text.find("show clock").expect("show clock heading");
    let b = text.find("show bogus").expect("per-device command heading");
    assert!(
        v < c && c < b,
        "global commands first, then the device's own:\n{text}"
    );
    assert!(text.contains("Fake Switch Software, Version 1.0"));
    assert!(text.contains("*12:00:00.000 UTC"));
    // A command the device refused is kept and marked, not silently dropped.
    assert!(text.contains("[not accepted by this device]"), "{text}");
    // The terminal's own noise stays out.
    assert!(
        !text.contains("SW-SHOW#"),
        "a prompt reached the file:\n{text}"
    );

    // The vendor paging command went out before the first show command.
    let log = received.lock().unwrap().clone();
    let pager = log
        .iter()
        .position(|c| c == "terminal pager 0")
        .expect("pager command sent");
    let first = log
        .iter()
        .position(|c| c == "show version")
        .expect("show version sent");
    assert!(
        pager < first,
        "paging must be set before the first command: {log:?}"
    );
    std::fs::remove_dir_all(&root).ok();
}

/// The guard the feature exists around. This tool is given to strangers, and
/// a command that could change a device must never reach it — not refused by
/// the device, never *sent*.
#[tokio::test]
async fn a_command_that_could_change_the_device_is_never_sent() {
    let (port, received) = start_with_log("SW-GUARD", false).await;
    let root = temp_root("guard");
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(128);

    let run = run_backups(
        vec![BackupTarget {
            address: "127.0.0.1".into(),
            name: "SW-GUARD".into(),
            commands: vec![
                "reload".into(),
                "show running-config | redirect flash:x".into(),
            ],
            site: String::new(),
        }],
        creds("correct-horse"),
        show_options(
            root.clone(),
            port,
            Vec::new(),
            &["show version"],
            corelens_discover::showcmd::Paging::Auto,
        ),
        store,
        "20260101-120000".into(),
        tx,
        CancellationToken::new(),
    )
    .await;

    let log = received.lock().unwrap().clone();
    assert!(
        !log.iter().any(|c| c.starts_with("reload")),
        "reload reached the device: {log:?}"
    );
    assert!(
        !log.iter().any(|c| c.contains("redirect")),
        "a redirect reached the device: {log:?}"
    );

    assert_eq!(run.saved.len(), 1, "{:?}", run.failed);
    let text = std::fs::read_to_string(&run.saved[0].path).unwrap();
    assert!(
        text.contains("(not sent:"),
        "the refusal is recorded in the file:\n{text}"
    );
    std::fs::remove_dir_all(&root).ok();
}

/// Most show commands need no privilege, so a device that refuses enable still
/// yields its show output — where a configuration backup of it rightly fails.
#[tokio::test]
async fn show_commands_still_run_on_a_device_stuck_in_user_mode() {
    let port = start("SW-USER", true).await;
    let root = temp_root("show-user");
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(128);

    let run = run_backups(
        vec![BackupTarget {
            address: "127.0.0.1".into(),
            name: "SW-USER".into(),
            commands: Vec::new(),
            site: String::new(),
        }],
        creds("correct-horse"),
        show_options(
            root.clone(),
            port,
            vec![BackupKind::Running],
            &["show version"],
            corelens_discover::showcmd::Paging::Auto,
        ),
        store,
        "20260101-120000".into(),
        tx,
        CancellationToken::new(),
    )
    .await;

    assert_eq!(
        run.saved.len(),
        1,
        "show output should still be filed: {:?}",
        run.failed
    );
    assert!(
        run.saved[0].path.contains("show-commands"),
        "got {}",
        run.saved[0].path
    );
    assert!(
        run.saved[0].path.ends_with(".txt"),
        "got {}",
        run.saved[0].path
    );
    let text = std::fs::read_to_string(&run.saved[0].path).unwrap();
    assert!(text.starts_with("# Ran in user mode"), "{text}");
    // And no running-config was invented out of an error message.
    assert!(!run.saved.iter().any(|s| s.path.contains("running-config")));
    std::fs::remove_dir_all(&root).ok();
}

/// What was asked for and not taken is a failure, whatever else was filed.
/// The show output of a device stuck in user mode used to be the whole
/// result: one file saved, nothing failed, and no word that its
/// configuration, the thing the backup is for, was not read.
#[tokio::test]
async fn a_configuration_that_was_not_read_is_a_failure_beside_what_was_filed() {
    let port = start("SW-USER", true).await;
    let root = temp_root("show-user-failed");
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, mut rx) = mpsc::channel(128);

    let run = run_backups(
        vec![BackupTarget {
            address: "127.0.0.1".into(),
            name: "SW-USER".into(),
            commands: Vec::new(),
            site: String::new(),
        }],
        creds("correct-horse"),
        show_options(
            root.clone(),
            port,
            vec![BackupKind::Running],
            &["show version"],
            corelens_discover::showcmd::Paging::Auto,
        ),
        store,
        "20260101-120000".into(),
        tx,
        CancellationToken::new(),
    )
    .await;

    assert_eq!(
        run.saved.len(),
        1,
        "the show output is still filed: {:?}",
        run.failed
    );
    assert_eq!(
        run.failed.len(),
        1,
        "the configuration that was not read is a failure"
    );
    let reason = &run.failed[0].reason;
    assert!(
        reason.contains("running-config") && reason.contains("user mode"),
        "got: {reason}"
    );
    let mut finished = None;
    let mut told = 0;
    while let Ok(event) = rx.try_recv() {
        match event {
            corelens_discover::capture::BackupEvent::Failed(_) => told += 1,
            corelens_discover::capture::BackupEvent::Finished { saved, failed, .. } => {
                finished = Some((saved, failed))
            }
            _ => {}
        }
    }
    assert_eq!(told, 1, "and the page is told so");
    assert_eq!(finished, Some((1, 1)));
    std::fs::remove_dir_all(&root).ok();
}

/// The enable secret is the answer to a password prompt, and to nothing
/// else. A device that refuses `enable` and is back at its prompt, with the
/// word "password" somewhere in what it said, was sent the secret as a
/// command: echoed, kept in its history and in its command accounting.
#[tokio::test]
async fn the_enable_secret_is_never_typed_at_a_command_prompt() {
    let (port, received) = start_with_log("SW-USER", true).await;
    let root = temp_root("enable-secret");
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(128);
    let _ = run_backups(
        vec![BackupTarget {
            address: "127.0.0.1".into(),
            name: "SW-USER".into(),
            commands: Vec::new(),
            site: String::new(),
        }],
        creds("correct-horse"),
        show_options(
            root.clone(),
            port,
            vec![BackupKind::Running],
            &["show version"],
            corelens_discover::showcmd::Paging::Auto,
        ),
        store,
        "20260101-120000".into(),
        tx,
        CancellationToken::new(),
    )
    .await;
    let lines = received.lock().unwrap().clone();
    assert!(
        lines.iter().any(|l| l == "enable"),
        "enable was asked for: {lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l.contains("enable-secret")),
        "the secret reached the device's command line: {lines:?}"
    );
    std::fs::remove_dir_all(&root).ok();
}

/// Stop is looked at before each device. Pressed while the last device of
/// a run is being read, there was no next device to look before: the run
/// ended as not stopped, and an ordered collection went on to its next
/// group, logging in to the devices the engineer had just stopped.
#[tokio::test]
async fn stop_pressed_during_the_last_device_ends_the_run_as_stopped() {
    let port = start("SW1", false).await;
    let root = temp_root("stop-last");
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, mut rx) = mpsc::channel(128);
    let cancel = CancellationToken::new();
    let pressed = cancel.clone();
    // Pressed as soon as the device is being connected to.
    let watch = tokio::spawn(async move {
        let mut finished = None;
        while let Some(event) = rx.recv().await {
            match event {
                corelens_discover::capture::BackupEvent::Ssh(_) => pressed.cancel(),
                corelens_discover::capture::BackupEvent::Finished { cancelled, .. } => {
                    finished = Some(cancelled)
                }
                _ => {}
            }
        }
        finished
    });
    let run = run_backups(
        vec![BackupTarget {
            address: "127.0.0.1".into(),
            name: "SW1".into(),
            commands: Vec::new(),
            site: String::new(),
        }],
        creds("correct-horse"),
        options(root.clone(), port, vec![BackupKind::Running]),
        store,
        "20260101-120000".into(),
        tx,
        cancel,
    )
    .await;
    assert!(
        run.cancelled,
        "the run was stopped, whether or not a device was left to skip"
    );
    assert_eq!(
        watch.await.unwrap(),
        Some(true),
        "and its last event says so"
    );
    std::fs::remove_dir_all(&root).ok();
}

/// A FortiGate whose console is at its default, `output more`: every page
/// of the configuration is read by answering the pager with a space, and
/// the console is never changed, so no `config` line is ever typed.
#[tokio::test]
async fn a_paging_fortigate_is_read_whole_without_touching_its_console() {
    let name = "PAGED-FGT";
    let (port, received) = start_device(name, false, Some('$')).await;
    let root = temp_root("fortios-paged");
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(128);
    let run = run_backups(
        vec![BackupTarget {
            address: "127.0.0.1".into(),
            name: name.into(),
            commands: Vec::new(),
            site: String::new(),
        }],
        creds("correct-horse"),
        options(root.clone(), port, vec![BackupKind::Running]),
        store,
        "20260929-120000".into(),
        tx,
        CancellationToken::new(),
    )
    .await;
    assert_eq!(run.saved.len(), 1, "{:?}", run.failed);
    let text = std::fs::read_to_string(&run.saved[0].path).unwrap();
    let whole = fortios_config(name).replace("\r\n", "\n");
    assert_eq!(
        text.trim_end().replace("\r\n", "\n"),
        whole.trim_end(),
        "the file:\n{text}"
    );
    let sent = received.lock().unwrap().clone();
    assert!(
        sent.iter().any(|c| c == "<pager \" \">"),
        "the pager was never answered: {sent:?}"
    );
    assert!(
        !sent
            .iter()
            .any(|c| c.starts_with("config ") || c.starts_with("set ") || c == "end"),
        "a configuration line was typed: {sent:?}"
    );
    std::fs::remove_dir_all(&root).ok();
}

/// A FortiGate logged in with a read-only profile (`$`) and
/// a FortiSwitch as super_admin (`#`). FortiOS has no `show running-config`
/// and no `enable`; its configuration is read whole with `show
/// full-configuration`.
#[tokio::test]
async fn a_fortios_configuration_is_read_whole_whichever_prompt_it_draws() {
    for (name, mark) in [("LAB-FGT", '$'), ("LAB-FSW", '#')] {
        let (port, received) = start_device(name, false, Some(mark)).await;
        let root = temp_root(&format!("fortios-{name}"));
        let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
        let (tx, _rx) = mpsc::channel(128);
        let run = run_backups(
            vec![BackupTarget {
                address: "127.0.0.1".into(),
                name: name.into(),
                commands: Vec::new(),
                site: String::new(),
            }],
            creds("correct-horse"),
            options(
                root.clone(),
                port,
                vec![BackupKind::Running, BackupKind::Startup],
            ),
            store,
            "20260929-120000".into(),
            tx,
            CancellationToken::new(),
        )
        .await;
        assert_eq!(run.saved.len(), 1, "{name} at {mark}: {:?}", run.failed);
        let text = std::fs::read_to_string(&run.saved[0].path).unwrap();
        assert!(
            text.starts_with("#config-version=") && text.contains("edit \"internal4\""),
            "{name}: {text}"
        );
        assert!(
            !text.contains(&format!("{name} {mark}")),
            "a prompt reached the file:\n{text}"
        );
        let sent = received.lock().unwrap().clone();
        assert!(
            !sent
                .iter()
                .any(|c| c == "enable" || c == "show running-config" || c == "show startup-config"),
            "{name}: FortiOS was sent {sent:?}"
        );
        // The whole configuration, defaults included.
        assert!(
            sent.iter().any(|c| c == "show full-configuration"),
            "{name}: {sent:?}"
        );
        // One configuration on FortiOS: the startup backup says so rather than failing.
        assert!(
            run.failed
                .iter()
                .all(|f| f.reason.contains("one configuration")),
            "{name}: {:?}",
            run.failed
        );
        std::fs::remove_dir_all(&root).ok();
    }
}

/// A device that refuses the run's login is tried with every other saved
/// login, and the capture is taken with the one it accepts — its enable
/// password included.
#[tokio::test]
async fn a_refused_login_falls_back_to_the_next_saved_one() {
    let port = start("ACCESS-SW-07", false).await;
    let root = temp_root("fallback");
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(128);
    let mut opts = options(root.clone(), port, vec![BackupKind::Running]);
    opts.fallback_credentials = vec![creds("also-not-it"), creds("correct-horse")];

    let run = run_backups(
        vec![BackupTarget {
            address: "127.0.0.1".into(),
            name: "seed-name".into(),
            commands: Vec::new(),
            site: String::new(),
        }],
        creds("not-this-one"),
        opts,
        store,
        "20260828-120000".into(),
        tx,
        CancellationToken::new(),
    )
    .await;

    assert!(
        run.failed.is_empty(),
        "unexpected failures: {:?}",
        run.failed
    );
    assert_eq!(run.saved.len(), 1);
    let text = std::fs::read_to_string(&run.saved[0].path).unwrap();
    assert!(text.contains("hostname ACCESS-SW-07"));

    std::fs::remove_dir_all(&root).ok();
}

/// The device's own tables are filed with its backup when asked for, each
/// asked once; what the device refuses is left out, not filed as an error.
#[tokio::test]
async fn a_backup_files_the_devices_tables_beside_its_configuration() {
    let (port, received) = start_with_log("SW-TABLES", false).await;
    let root = temp_root("tables");
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(128);
    let mut options = show_options(
        root.clone(),
        port,
        vec![BackupKind::Running],
        &["show clock"],
        corelens_discover::showcmd::Paging::Auto,
    );
    options.tables = true;

    let run = run_backups(
        vec![BackupTarget {
            address: "127.0.0.1".into(),
            name: "SW-TABLES".into(),
            commands: Vec::new(),
            site: String::new(),
        }],
        creds("correct-horse"),
        options,
        store,
        "20260101-120000".into(),
        tx,
        CancellationToken::new(),
    )
    .await;

    assert!(run.failed.is_empty(), "{:?}", run.failed);
    assert_eq!(
        run.saved.len(),
        2,
        "the configuration and one capture: {:?}",
        run.saved
    );
    let capture = run
        .saved
        .iter()
        .find(|s| !s.path.contains("running"))
        .expect("a show capture");
    let text = std::fs::read_to_string(&capture.path).unwrap();
    assert!(
        text.contains("show ip interface brief") && text.contains("192.0.2.1"),
        "{text}"
    );
    assert!(
        text.contains("show ip arp") && text.contains("0000.5e00.5301"),
        "{text}"
    );
    assert!(
        text.contains("show clock"),
        "the listed command is still there: {text}"
    );
    assert!(
        !text.contains("Invalid input"),
        "a table the device refused is not filed: {text}"
    );

    let got = received.lock().unwrap().clone();
    assert_eq!(
        got.iter().filter(|c| c.as_str() == "show ip arp").count(),
        1,
        "{got:?}"
    );
    for c in &got {
        assert!(
            !c.starts_with("conf") && !c.starts_with("copy") && !c.starts_with("write"),
            "`{c}` was sent"
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// A Nexus answers its interface and route commands for the default VRF
/// alone. Its tables are asked for across every VRF, and where the device
/// has no such spelling the plain one is asked instead.
#[tokio::test]
async fn a_nexus_backup_files_every_vrfs_tables_not_the_default_alone() {
    let (port, received) = start_with_log("NX-LEAF-EXAMPLE", false).await;
    let root = temp_root("nexus-tables");
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(128);
    let mut options = show_options(
        root.clone(),
        port,
        vec![BackupKind::Running],
        &[],
        corelens_discover::showcmd::Paging::Auto,
    );
    options.tables = true;

    let run = run_backups(
        vec![BackupTarget {
            address: "127.0.0.1".into(),
            name: "NX-LEAF-EXAMPLE".into(),
            commands: Vec::new(),
            site: String::new(),
        }],
        creds("correct-horse"),
        options,
        store,
        "20260101-120000".into(),
        tx,
        CancellationToken::new(),
    )
    .await;

    assert!(run.failed.is_empty(), "{:?}", run.failed);
    let capture = run
        .saved
        .iter()
        .find(|s| !s.path.contains("running"))
        .expect("a show capture");
    let text = std::fs::read_to_string(&capture.path).unwrap();
    // The tenant's interface and route, which the plain commands leave out.
    assert!(
        text.contains("show ip interface brief vrf all")
            && text.contains("Vlan10               198.51.100.1"),
        "{text}"
    );
    assert!(
        text.contains("show ip route vrf all")
            && text.contains("IP Route Table for VRF \"TENANT-A\""),
        "{text}"
    );
    // IPv6 has no `vrf all` on this one: the plain table is filed, the refusal is not.
    assert!(
        text.contains("IPv6 Routing Table for VRF \"default\""),
        "{text}"
    );
    assert!(
        !text.contains("Invalid command"),
        "a spelling the device refused is not filed: {text}"
    );

    let got = received.lock().unwrap().clone();
    let asked = |c: &str| got.iter().filter(|g| g.as_str() == c).count();
    assert_eq!(asked("show ip interface brief vrf all"), 1, "{got:?}");
    assert_eq!(
        asked("show ip interface brief"),
        0,
        "the default VRF alone is not asked for again: {got:?}"
    );
    assert_eq!(asked("show ip route vrf all"), 1, "{got:?}");
    assert_eq!(asked("show ip route"), 0, "{got:?}");
    assert_eq!(
        (asked("show ipv6 route vrf all"), asked("show ipv6 route")),
        (1, 1),
        "{got:?}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// A configuration of a kind that closes with one fixed line, filed without
/// it, is still filed and is said to be possibly cut short; a whole one is
/// not marked.
#[tokio::test]
async fn a_configuration_missing_its_closing_line_is_filed_and_marked() {
    let (cut, _) = start_with_log("CUT-SW-EXAMPLE", false).await;
    let (whole, _) = start_with_log("SW-WHOLE", false).await;
    let (ftd, _) = start_any("FTD-EXAMPLE", false, None, true).await;
    for (port, name, marked) in [
        (cut, "CUT-SW-EXAMPLE", true),
        (whole, "SW-WHOLE", false),
        (ftd, "FTD-EXAMPLE", false),
    ] {
        let root = temp_root(&format!("closing-{name}"));
        let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
        let (tx, _rx) = mpsc::channel(128);
        let run = run_backups(
            vec![BackupTarget {
                address: "127.0.0.1".into(),
                name: name.into(),
                commands: Vec::new(),
                site: String::new(),
            }],
            creds("correct-horse"),
            options(root.clone(), port, vec![BackupKind::Running]),
            store,
            "20260101-120000".into(),
            tx,
            CancellationToken::new(),
        )
        .await;
        assert!(run.failed.is_empty(), "{name}: {:?}", run.failed);
        assert_eq!(run.saved.len(), 1, "{name}: {:?}", run.saved);
        assert_eq!(
            run.saved[0].ends_early, marked,
            "{name}: {:?}",
            run.saved[0]
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// And not when it was not asked for: an ordinary backup sends nothing more.
#[tokio::test]
async fn a_backup_without_the_tables_asks_for_none() {
    let (port, received) = start_with_log("SW-PLAIN", false).await;
    let root = temp_root("no-tables");
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(128);
    let run = run_backups(
        vec![BackupTarget {
            address: "127.0.0.1".into(),
            name: "SW-PLAIN".into(),
            commands: Vec::new(),
            site: String::new(),
        }],
        creds("correct-horse"),
        show_options(
            root.clone(),
            port,
            vec![BackupKind::Running],
            &[],
            corelens_discover::showcmd::Paging::Auto,
        ),
        store,
        "20260101-120000".into(),
        tx,
        CancellationToken::new(),
    )
    .await;
    assert_eq!(run.saved.len(), 1, "{:?}", run.saved);
    let got = received.lock().unwrap().clone();
    assert!(
        !got.iter()
            .any(|c| c.contains("arp") || c.contains("interface brief") || c.contains("route")),
        "{got:?}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// A device listed twice is one device: logged in to once, filed once.
#[tokio::test]
async fn a_device_listed_twice_is_backed_up_once() {
    let (port, received) = start_with_log("SW-TWICE", false).await;
    let root = temp_root("twice");
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(128);
    let target = || BackupTarget {
        address: "127.0.0.1".into(),
        name: "SW-TWICE".into(),
        commands: Vec::new(),
        site: String::new(),
    };
    let run = run_backups(
        vec![target(), target()],
        creds("correct-horse"),
        options(root.clone(), port, vec![BackupKind::Running]),
        store,
        "20260101-120000".into(),
        tx,
        CancellationToken::new(),
    )
    .await;
    assert!(run.failed.is_empty(), "{:?}", run.failed);
    assert_eq!(run.saved.len(), 1, "{:?}", run.saved);
    let asked = received
        .lock()
        .unwrap()
        .iter()
        .filter(|c| c.as_str() == "show running-config")
        .count();
    assert_eq!(asked, 1, "the configuration was read once");
    let _ = std::fs::remove_dir_all(&root);
}

/// A device that takes one SSH connection and then refuses every other, as
/// one that blocks logins after a failed password does.
async fn start_once(hostname: &str) -> u16 {
    let key =
        russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519).unwrap();
    let config = Arc::new(server::Config {
        inactivity_timeout: Some(Duration::from_secs(30)),
        auth_rejection_time: Duration::from_millis(1),
        keys: vec![key],
        ..Default::default()
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let switch = FakeSwitch {
        hostname: hostname.to_string(),
        stuck_in_user_mode: false,
        enabled: Arc::new(std::sync::Mutex::new(false)),
        pages: Arc::new(std::sync::Mutex::new(Vec::new())),
        received: Arc::new(std::sync::Mutex::new(Vec::new())),
        fortios: None,
        ftd: false,
        gate: None,
    };
    tokio::spawn(async move {
        if let Ok((stream, _)) = listener.accept().await {
            drop(listener);
            let _ = server::run_stream(config, stream, switch).await;
        }
    });
    port
}

/// A device whose SSH refused a login has an SSH server. Where its next
/// connection is refused, the logins are not sent again over telnet in
/// clear text: the run fails instead.
#[tokio::test]
async fn ssh_then_telnet_sends_nothing_over_telnet_after_a_login_was_refused() {
    let port = start_once("BLOCKS-AFTER-ONE").await;
    let telnet = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let telnet_port = telnet.local_addr().unwrap().port();
    let reached = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = Arc::clone(&reached);
    tokio::spawn(async move {
        while let Ok((_s, _)) = telnet.accept().await {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    });
    let root = temp_root("refused-then-closed");
    let mut opts = options(root.clone(), port, vec![BackupKind::Running]);
    opts.fallback_credentials = vec![creds("correct-horse")];
    opts.transport = corelens_discover::crawl::Transport::SshThenTelnet;
    opts.telnet_port = telnet_port;
    let (tx, _rx) = mpsc::channel(128);
    let run = run_backups(
        vec![BackupTarget {
            address: "127.0.0.1".into(),
            name: "x".into(),
            commands: Vec::new(),
            site: String::new(),
        }],
        creds("not-this-one"),
        opts,
        Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
        "20261202-120000".into(),
        tx,
        CancellationToken::new(),
    )
    .await;
    assert!(
        run.saved.is_empty() && run.failed.len() == 1,
        "{:?} {:?}",
        run.saved,
        run.failed
    );
    assert_eq!(
        reached.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "a login went to the telnet port"
    );
    std::fs::remove_dir_all(&root).ok();
}

/// Fake devices on loopback addresses of their own, all on one port, as a
/// backup dials every device on the same port, each passing `gate`.
///
/// The port is found by binding it on every address at once, and taken
/// again from the start if any address already has it.
async fn start_on(devices: &[(&str, &str)], gate: &Arc<Gate>) -> u16 {
    'pick: for _ in 0..1_000 {
        let first = tokio::net::TcpListener::bind((devices[0].0, 0))
            .await
            .unwrap();
        let port = first.local_addr().unwrap().port();
        let mut listeners = vec![first];
        for (ip, _) in &devices[1..] {
            let Ok(l) = tokio::net::TcpListener::bind((*ip, port)).await else {
                continue 'pick;
            };
            listeners.push(l);
        }
        for (listener, (_, hostname)) in listeners.into_iter().zip(devices) {
            let key =
                russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519)
                    .unwrap();
            let config = Arc::new(server::Config {
                inactivity_timeout: Some(Duration::from_secs(600)),
                auth_rejection_time: Duration::from_millis(1),
                keys: vec![key],
                ..Default::default()
            });
            let switch = FakeSwitch {
                hostname: hostname.to_string(),
                stuck_in_user_mode: false,
                enabled: Arc::new(std::sync::Mutex::new(false)),
                pages: Arc::new(std::sync::Mutex::new(Vec::new())),
                received: Arc::new(std::sync::Mutex::new(Vec::new())),
                fortios: None,
                ftd: false,
                gate: Some(Arc::clone(gate)),
            };
            tokio::spawn(async move {
                while let Ok((stream, _)) = listener.accept().await {
                    let config = Arc::clone(&config);
                    let switch = FakeSwitch {
                        enabled: Arc::new(std::sync::Mutex::new(false)),
                        pages: Arc::new(std::sync::Mutex::new(Vec::new())),
                        ..switch.clone()
                    };
                    tokio::spawn(async move {
                        let _ = server::run_stream(config, stream, switch).await;
                    });
                }
            });
        }
        return port;
    }
    panic!("no port was free on every one of {devices:?}");
}

fn listed(devices: &[(&str, &str)]) -> Vec<BackupTarget> {
    devices
        .iter()
        .map(|(ip, name)| BackupTarget {
            address: ip.to_string(),
            name: name.to_string(),
            commands: Vec::new(),
            site: String::new(),
        })
        .collect()
}

/// Options for a run whose devices may wait at a gate: a command is given
/// far longer than any of them waits there.
fn patient(root: std::path::PathBuf, port: u16) -> BackupOptions {
    let mut o = options(root, port, vec![BackupKind::Running]);
    o.ssh.command_timeout = Duration::from_secs(600);
    o
}

/// Four devices are read side by side, and a fifth and sixth only as one of
/// those has finished. Each device is held at its configuration until four
/// are being read together: one after another, the first would wait there
/// until its command timed out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn four_devices_are_backed_up_at_once_and_never_more() {
    let devices = [
        ("127.0.3.1", "PAR-SW-1"),
        ("127.0.3.2", "PAR-SW-2"),
        ("127.0.3.3", "PAR-SW-3"),
        ("127.0.3.4", "PAR-SW-4"),
        ("127.0.3.5", "PAR-SW-5"),
        ("127.0.3.6", "PAR-SW-6"),
    ];
    let gate = Gate::meeting(4);
    let port = start_on(&devices, &gate).await;
    let root = temp_root("four-at-once");
    let (tx, _rx) = mpsc::channel(1024);
    let run = tokio::time::timeout(
        Duration::from_secs(120),
        run_backups(
            listed(&devices),
            creds("correct-horse"),
            patient(root.clone(), port),
            Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
            "20261210-120000".into(),
            tx,
            CancellationToken::new(),
        ),
    )
    .await
    .expect("the devices were never read together: the run waited at the first");
    assert!(run.failed.is_empty(), "{:?}", run.failed);
    assert_eq!(
        gate.peak(),
        4,
        "four devices are read at once, never more than four"
    );
    // Whatever order they finished in, the run lists them as they were
    // listed, so one run reads the same as the next.
    let names: Vec<&str> = run.saved.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        devices.iter().map(|(_, n)| *n).collect::<Vec<_>>(),
        "{names:?}"
    );
    std::fs::remove_dir_all(&root).ok();
}

/// Under the second-factor tick nobody can approve four pushes at once:
/// one device is logged in to and read at a time.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn under_a_second_factor_one_device_is_backed_up_at_a_time() {
    let devices = [
        ("127.0.4.1", "DUO-SW-1"),
        ("127.0.4.2", "DUO-SW-2"),
        ("127.0.4.3", "DUO-SW-3"),
    ];
    // Each device is held while it is read, so that another being read
    // beside it would be inside with it.
    let gate = Gate::holding(Duration::from_millis(300));
    let port = start_on(&devices, &gate).await;
    let root = temp_root("second-factor-serial");
    let mut opts = patient(root.clone(), port);
    opts.second_factor = true;
    let (tx, _rx) = mpsc::channel(1024);
    let run = run_backups(
        listed(&devices),
        creds("correct-horse"),
        opts,
        Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
        "20261210-120000".into(),
        tx,
        CancellationToken::new(),
    )
    .await;
    assert!(run.failed.is_empty(), "{:?}", run.failed);
    assert_eq!(run.saved.len(), 3);
    assert_eq!(gate.arrivals(), 3);
    assert_eq!(gate.peak(), 1, "two devices were read at the same time");
    std::fs::remove_dir_all(&root).ok();
}

/// Stop starts no other device, and the ones already being read are let
/// finish: a configuration half read is not filed, and a login under way
/// is not cut off.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stop_lets_the_devices_under_way_finish_and_starts_no_other() {
    let devices = [
        ("127.0.5.1", "STOP-SW-1"),
        ("127.0.5.2", "STOP-SW-2"),
        ("127.0.5.3", "STOP-SW-3"),
        ("127.0.5.4", "STOP-SW-4"),
        ("127.0.5.5", "STOP-SW-5"),
        ("127.0.5.6", "STOP-SW-6"),
    ];
    let gate = Gate::closed();
    let port = start_on(&devices, &gate).await;
    let root = temp_root("stop-in-flight");
    let (tx, mut rx) = mpsc::channel(1024);
    let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
    let cancel = CancellationToken::new();
    let run = tokio::spawn(run_backups(
        listed(&devices),
        creds("correct-horse"),
        patient(root.clone(), port),
        Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
        "20261210-120000".into(),
        tx,
        cancel.clone(),
    ));
    // Run one after another, the first device holds the gate alone and the
    // rest never come; four together is the run's own doing.
    let together = tokio::time::timeout(Duration::from_secs(120), gate.until_arrived(4)).await;
    cancel.cancel();
    gate.release();
    let run = tokio::time::timeout(Duration::from_secs(300), run)
        .await
        .expect("the run ended")
        .unwrap();
    drain.await.unwrap();
    assert!(together.is_ok(), "four devices were never read together");
    assert!(run.cancelled);
    assert_eq!(gate.arrivals(), 4, "a device was started after Stop");
    let names: Vec<&str> = run.saved.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        ["STOP-SW-1", "STOP-SW-2", "STOP-SW-3", "STOP-SW-4"],
        "the four under way were filed whole"
    );
    assert!(run.failed.is_empty(), "{:?}", run.failed);
    std::fs::remove_dir_all(&root).ok();
}

/// Two devices that call themselves the same, read at the same time: each
/// configuration is kept, neither written over the other.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_devices_of_one_name_read_together_are_both_kept() {
    let devices = [("127.0.6.1", "SAME-NAME"), ("127.0.6.2", "SAME-NAME")];
    let gate = Gate::meeting(2);
    let port = start_on(&devices, &gate).await;
    let root = temp_root("same-name-together");
    let (tx, _rx) = mpsc::channel(1024);
    let run = tokio::time::timeout(
        Duration::from_secs(120),
        run_backups(
            listed(&devices),
            creds("correct-horse"),
            patient(root.clone(), port),
            Arc::new(std::sync::Mutex::new(HostKeyStore::new())),
            "20261210-120000".into(),
            tx,
            CancellationToken::new(),
        ),
    )
    .await
    .expect("the two were never read together: the run waited at the first");
    assert!(run.failed.is_empty(), "{:?}", run.failed);
    assert_eq!(run.saved.len(), 2);
    assert_ne!(run.saved[0].path, run.saved[1].path, "{:?}", run.saved);
    for s in &run.saved {
        assert!(std::path::Path::new(&s.path).exists(), "{}", s.path);
    }
    std::fs::remove_dir_all(&root).ok();
}
