//! Crawls a small fake network end to end.
//!
//! Two SSH servers stand in for two switches, on 127.0.0.1 and 127.0.0.2 — the
//! whole of 127.0.0.0/8 is loopback, so both can listen on the same port and
//! the crawler can reach them the way it would reach real devices, by address
//! alone.
//!
//! The topology is deliberately awkward:
//!
//! * SW1 advertises SW2, and SW2 advertises SW1 straight back. A crawler
//!   without a visited set loops between them forever.
//! * SW2 also advertises an access point, which must appear in the results and
//!   must not be logged into.
//! * SW2 advertises an Aruba switch over LLDP only, which a CDP-only crawl
//!   would never see.

use std::sync::Arc;
use std::time::Duration;

use russh::server::{self, Auth, Msg, Session};
use russh::{Channel, ChannelId};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use corelens_discover::crawl::{crawl, CrawlEvent, CrawlOptions};
use corelens_discover::filter::DiscoveryFilter;
use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::{Credentials, Secret, SshOptions};
use corelens_discover::types::DeviceClass;
use corelens_probe::sweep::parse_cidr;

/// The lab harness, as the example it is: its own code is what is run here.
#[allow(dead_code)]
#[path = "../examples/crawl_live.rs"]
mod crawl_live;

/// CDP as SW1 sees the world: one neighbour, SW2 at 127.0.0.2.
fn sw1_cdp() -> String {
    "-------------------------\r\n\
     Device ID: SW2.lab.example.com\r\n\
     Entry address(es):\r\n  IP address: 127.0.0.2\r\n\
     Platform: cisco WS-C2960X-24TS-L,  Capabilities: Switch IGMP\r\n\
     Interface: GigabitEthernet1/0/1,  Port ID (outgoing port): GigabitEthernet1/0/2\r\n\
     Holdtime : 137 sec\r\n\r\n\
     Total cdp entries displayed : 1\r\n"
        .into()
}

/// SW2 points back at SW1 — the loop — and adds an access point.
fn sw2_cdp() -> String {
    "-------------------------\r\n\
     Device ID: SW1.lab.example.com\r\n\
     Entry address(es):\r\n  IP address: 127.0.0.1\r\n\
     Platform: cisco WS-C3850-48P,  Capabilities: Router Switch\r\n\
     Interface: GigabitEthernet1/0/2,  Port ID (outgoing port): GigabitEthernet1/0/1\r\n\
     Holdtime : 140 sec\r\n\r\n\
     -------------------------\r\n\
     Device ID: AP-FLOOR2\r\n\
     Entry address(es):\r\n  IP address: 127.0.0.9\r\n\
     Platform: cisco AIR-CAP2702I-E-K9,  Capabilities: Trans-Bridge\r\n\
     Interface: GigabitEthernet1/0/7,  Port ID (outgoing port): GigabitEthernet0\r\n\
     Holdtime : 155 sec\r\n\r\n\
     Total cdp entries displayed : 2\r\n"
        .into()
}

/// An Aruba switch, visible over LLDP only.
fn sw2_lldp() -> String {
    "------------------------------------------------\r\n\
     Local Intf: Gi1/0/12\r\n\
     Chassis id: 001a.2b3c.4d5e\r\n\
     Port id: 001a.2b3c.4d60\r\n\
     Port Description: 1/1/1\r\n\
     System Name: ARUBA-EDGE-1\r\n\r\n\
     System Description:\r\n\
     ArubaOS-CX GL_10.09.1010, Aruba 6300M\r\n\r\n\
     Time remaining: 97 seconds\r\n\
     Enabled Capabilities: B,R\r\n\
     Management Addresses:\r\n    IP: 203.0.113.40\r\n\r\n\
     Total entries displayed: 1\r\n"
        .into()
}

/// Which dialect a fake switch answers in.
///
/// A Dell's answers are a different shape, and the crawl has to notice
/// from `show version` alone. Testing the parsers proves they read Dell output;
/// only this proves the crawl ever hands them any.
/// Every command every fake was asked, by the port its network listens on
/// and its hostname. Each test's network has a port of its own, so what one
/// test's fakes were asked is never read as another's.
static ASKED: std::sync::Mutex<Vec<(u16, String, String)>> = std::sync::Mutex::new(Vec::new());

/// The next hop a Cisco-worded fake names as its default route, by its
/// hostname. A fake with none here has no default route to show.
static DEFAULT_ROUTES: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

fn default_route_of(hostname: &str, next_hop: &str) {
    DEFAULT_ROUTES
        .lock()
        .unwrap()
        .push((hostname.to_string(), next_hop.to_string()));
}

fn asked_of(port: u16, hostname: &str) -> Vec<String> {
    ASKED
        .lock()
        .unwrap()
        .iter()
        .filter(|(p, h, _)| *p == port && h == hostname)
        .map(|(_, _, c)| c.clone())
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Flavour {
    Cisco,
    DellOs10,
    /// Answers only Junos's spellings, with Junos's refusal for the rest.
    Junos,
    /// A bash shell — every Cisco spelling is `command not found`.
    Cumulus,
    /// Cumulus 5 — NCLU gone, NVUE answering from real
    /// captures.
    Cumulus5,
    /// An Aruba CX 6200 on 10.18, with a real login
    /// banner and the lines after it, answering real AOS-CX captures.
    ArubaCx,
    /// A FortiGate 60F on 7.6, answering with the layouts the
    /// collector was proven on in a lab.
    FortiGate76,
    /// A FortiGate 60F on 7.6 with a site behind it: a switch and access
    /// points it manages, a device list of two pages, leases and its ARP
    /// table, each in the device's own layout; what a FortiGate has no
    /// such command for is refused the way it refuses.
    FortiGateSite,
    /// A UniFi switch in its BusyBox shell: its own commands answered in a
    /// USW-Lite-8-PoE's layouts, everything else `not found`. Its `lldp`,
    /// where not empty, is the management address the switch on its port
    /// 4 advertises, in place of one outside the test network.
    Unifi,
    /// A BusyBox shell with nothing a crawl knows on it: every command is
    /// `not found`.
    BusyBox,
    /// A command line that refuses in FortiOS's words and answers nothing
    /// FortiOS answers, `get system status` included.
    ParseErrorOnly,
}

#[derive(Clone)]
struct FakeSwitch {
    /// The port its network listens on; set when it starts.
    port: u16,
    flavour: Flavour,
    hostname: String,
    cdp: String,
    lldp: String,
    loopback: String,
    /// `show ip arp`, for resolving a neighbour that advertises no address.
    arp: String,
    /// `show mac address-table`, for resolving one by the port it is on.
    macs: String,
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
        if self.flavour == Flavour::ArubaCx {
            // A real 6200 after the password — HPE's legend,
            // the registration nag, `Last login` and the login count — then
            // the prompt (`fixtures/aoscx/ssh_login.txt`, reduced).
            let login = include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/fixtures/aoscx/ssh_login.txt"
            ));
            let lines: Vec<&str> = login.lines().collect();
            let shown: Vec<&str> = lines[6..25]
                .iter()
                .chain(lines[27..29].iter())
                .copied()
                .collect();
            session.data(
                channel,
                format!("{}\r\n{}# ", shown.join("\r\n"), self.hostname).into_bytes(),
            )?;
            return Ok(());
        }
        session.data(channel, format!("\r\n{}#", self.hostname).into_bytes())?;
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let line = String::from_utf8_lossy(data);
        let command = line.trim();
        // What each fake was asked, so a test can say what it was not.
        if let Ok(mut asked) = ASKED.lock() {
            asked.push((self.port, self.hostname.clone(), command.to_string()));
        }

        if self.flavour == Flavour::DellOs10 {
            let body = dell_answer(command, &self.hostname_address());
            session.data(
                channel,
                format!("{command}\r\n{body}{}#", self.hostname).into_bytes(),
            )?;
            return Ok(());
        }
        if self.flavour == Flavour::Cumulus {
            let body = cumulus_answer(command, &self.hostname_address());
            session.data(
                channel,
                format!("{command}\r\n{body}{}#", self.hostname).into_bytes(),
            )?;
            return Ok(());
        }
        if self.flavour == Flavour::Cumulus5 {
            let mut body = cumulus5_answer(command).replace("\r\n", "\n");
            if !body.is_empty() && !body.ends_with('\n') {
                body.push('\n');
            }
            let body = body.replace('\n', "\r\n");
            session.data(
                channel,
                format!("{command}\r\n{body}{}$ ", self.hostname).into_bytes(),
            )?;
            return Ok(());
        }
        if self.flavour == Flavour::FortiGate76 || self.flavour == Flavour::FortiGateSite {
            let mut body = if self.flavour == Flavour::FortiGateSite {
                fortigate_site_answer(command)
            } else {
                fortigate76_answer(command)
            };
            if !body.is_empty() && !body.ends_with('\n') {
                body.push('\n');
            }
            let body = body.replace("\r\n", "\n").replace('\n', "\r\n");
            session.data(
                channel,
                format!("{command}\r\n{body}{} # ", self.hostname).into_bytes(),
            )?;
            return Ok(());
        }
        if self.flavour == Flavour::ParseErrorOnly {
            let word = command.split_whitespace().last().unwrap_or("");
            session.data(
                channel,
                format!(
                    "{command}\r\ncommand parse error before '{word}'\r\nCommand fail. Return code -61\r\n{} # ",
                    self.hostname
                )
                .into_bytes(),
            )?;
            return Ok(());
        }
        if self.flavour == Flavour::Unifi || self.flavour == Flavour::BusyBox {
            let body = if self.flavour == Flavour::Unifi {
                unifi_answer(command, &self.hostname_address(), &self.lldp)
            } else {
                busybox_refusal(command)
            }
            .replace('\n', "\r\n");
            session.data(
                channel,
                format!("{command}\r\n{body}{}# ", self.hostname).into_bytes(),
            )?;
            return Ok(());
        }
        if self.flavour == Flavour::ArubaCx {
            let mut body = aruba_cx_answer(command).replace("\r\n", "\n");
            if !body.is_empty() && !body.ends_with('\n') {
                body.push('\n');
            }
            let body = body.replace('\n', "\r\n");
            session.data(
                channel,
                format!("{command}\r\n{body}{}# ", self.hostname).into_bytes(),
            )?;
            return Ok(());
        }
        if self.flavour == Flavour::Junos {
            let body = junos_answer(command, &self.hostname_address());
            session.data(
                channel,
                format!("{command}\r\n{body}{}#", self.hostname).into_bytes(),
            )?;
            return Ok(());
        }

        let body: String = match command {
            "terminal length 0" | "enable" => String::new(),
            "show cdp neighbors detail" => self.cdp.clone(),
            "show lldp neighbors detail" => self.lldp.clone(),
            "show ip arp" => self.arp.clone(),
            "show mac address-table" => self.macs.clone(),
            "show ip interface brief" => format!(
                "Interface              IP-Address      OK? Method Status                Protocol\r\n\
                 GigabitEthernet1/0/1   {}        YES NVRAM  up                    up\r\n\
                 Loopback0              {}       YES NVRAM  up                    up\r\n",
                self.hostname_address(),
                self.loopback
            ),
            "show version" => format!(
                "Cisco IOS Software, C2960X Software, Version 15.2(4)E7\r\n\
                 cisco WS-C2960X-24TS-L (APM86XXX) processor\r\n\
                 Model number            : WS-C2960X-24TS-L\r\n\
                 {}{} uptime is 3 weeks\r\n",
                self.serial_line(),
                self.hostname
            ),
            // IOS's answer to the one route, its next hop starred.
            "show ip route 0.0.0.0" => DEFAULT_ROUTES
                .lock()
                .unwrap()
                .iter()
                .find(|(h, _)| *h == self.hostname)
                .map(|(_, hop)| {
                    format!(
                        "Routing entry for 0.0.0.0/0, supernet\r\n  \
                         Known via \"static\", distance 1, metric 0, candidate default path\r\n  \
                         Routing Descriptor Blocks:\r\n  \
                         * {hop}\r\n      \
                         Route metric is 0, traffic share count is 1\r\n"
                    )
                })
                .unwrap_or_else(|| "% Network not in table\r\n".into()),
            _ => "% Invalid input detected at '^' marker.\r\n".into(),
        };

        session.data(
            channel,
            format!("{command}\r\n{body}{}#", self.hostname).into_bytes(),
        )?;
        Ok(())
    }
}

/// The name two of the fakes share: switches nobody has named yet.
const UNNAMED: &str = "Switch";

impl FakeSwitch {
    fn hostname_address(&self) -> String {
        if self.hostname == "SW1" {
            "127.0.0.1".into()
        } else if self.hostname == UNNAMED || self.hostname.starts_with("ARP-") {
            // Each of the namesakes at its own address: the one whose last
            // part its loopback ends in.
            format!(
                "127.0.0.{}",
                self.loopback.rsplit('.').next().unwrap_or("2")
            )
        } else {
            "127.0.0.2".into()
        }
    }

    /// A chassis serial, for the fakes that need telling apart.
    fn serial_line(&self) -> String {
        if self.hostname == UNNAMED {
            format!(
                "System Serial Number            : FAKE{:0>7}\r\n",
                self.loopback.rsplit('.').next().unwrap_or("0")
            )
        } else {
            String::new()
        }
    }
}

/// The fakes of one test's network: each on its own loopback address, all
/// on one port, as a crawl dials every device on the same port.
///
/// The port is found by binding it on every address at once, and taken
/// again from the start if any address already has it: picked and let go,
/// another program could be handed it before the fakes were listening.
/// Addresses that must refuse are held on the port too, bound and never
/// listening, so that nothing else can answer there while the test runs.
struct Network {
    port: u16,
    listeners: std::sync::Mutex<std::collections::HashMap<String, tokio::net::TcpListener>>,
    _refusing: Vec<tokio::net::TcpSocket>,
}

impl Network {
    async fn on(live: &[&str], refusing: &[&str]) -> Network {
        'pick: for _ in 0..1_000 {
            let first = tokio::net::TcpListener::bind((live[0], 0)).await.unwrap();
            let port = first.local_addr().unwrap().port();
            let mut listeners = std::collections::HashMap::from([(live[0].to_string(), first)]);
            for ip in &live[1..] {
                let Ok(l) = tokio::net::TcpListener::bind((*ip, port)).await else {
                    continue 'pick;
                };
                listeners.insert(ip.to_string(), l);
            }
            let mut held = Vec::new();
            for ip in refusing {
                let socket = tokio::net::TcpSocket::new_v4().unwrap();
                if socket
                    .bind(std::net::SocketAddr::new(ip.parse().unwrap(), port))
                    .is_err()
                {
                    continue 'pick;
                }
                held.push(socket);
            }
            return Network {
                port,
                listeners: std::sync::Mutex::new(listeners),
                _refusing: held,
            };
        }
        panic!("no port was free on every one of {live:?} and {refusing:?}");
    }

    /// Starts, on `ip`, something that says `first` when a connection
    /// opens and never anything more, the way an SSH server sends its
    /// version line. Returns the count of bytes sent to it.
    async fn start_saying(
        &self,
        ip: &str,
        first: &'static [u8],
    ) -> Arc<std::sync::atomic::AtomicUsize> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = self
            .listeners
            .lock()
            .unwrap()
            .remove(ip)
            .unwrap_or_else(|| panic!("{ip} is not one of this network's"));
        let sent = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = Arc::clone(&sent);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let counted = Arc::clone(&counted);
                tokio::spawn(async move {
                    let _ = stream.write_all(first).await;
                    let mut buf = [0u8; 1024];
                    while let Ok(n) = stream.read(&mut buf).await {
                        if n == 0 {
                            break;
                        }
                        counted.fetch_add(n, std::sync::atomic::Ordering::SeqCst);
                    }
                });
            }
        });
        sent
    }

    /// Starts a switch on `ip`, one of the addresses the network was made on.
    async fn start(&self, ip: &str, mut switch: FakeSwitch) {
        let listener = self
            .listeners
            .lock()
            .unwrap()
            .remove(ip)
            .unwrap_or_else(|| panic!("{ip} is not one of this network's"));
        switch.port = self.port;
        let key =
            russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519)
                .expect("host key");
        let config = Arc::new(server::Config {
            inactivity_timeout: Some(Duration::from_secs(30)),
            auth_rejection_time: Duration::from_millis(1),
            keys: vec![key],
            ..Default::default()
        });
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let config = Arc::clone(&config);
                let switch = switch.clone();
                tokio::spawn(async move {
                    let _ = server::run_stream(config, stream, switch).await;
                });
            }
        });
    }
}

async fn start_network() -> u16 {
    let net = Network::on(&["127.0.0.1", "127.0.0.2", "127.0.0.4"], &[]).await;
    net.start(
        "127.0.0.1",
        FakeSwitch {
            port: 0,
            flavour: Flavour::Cisco,
            hostname: "SW1".into(),
            cdp: sw1_cdp(),
            lldp: sw1_lldp(),
            loopback: "10.255.0.1".into(),
            // SW1 has seen the silent switch and knows its address.
            arp: concat!(
                "Protocol  Address          Age (min)  Hardware Addr   Type   Interface\r\n",
                "Internet  127.0.0.4               0   e81c.ba00.0002  ARPA   Vlan1\r\n",
                "Internet  127.0.0.9               0   7456.3c00.0001  ARPA   Vlan1\r\n",
            )
            .into(),
            // Gi0/5 has learned exactly one address, so whatever is on the far
            // end is the thing holding it. Gi0/6 has two, so it leads to
            // another switch and picking one of them would be a guess.
            macs: concat!(
                "Vlan    Mac Address       Type        Ports\r\n",
                "   1    7456.3c00.0001    DYNAMIC     Gi0/5\r\n",
                "   1    aaaa.bbbb.cccc    DYNAMIC     Gi0/6\r\n",
                "   1    aaaa.bbbb.cccd    DYNAMIC     Gi0/6\r\n",
            )
            .into(),
        },
    )
    .await;
    net.start(
        "127.0.0.2",
        FakeSwitch {
            port: 0,
            flavour: Flavour::Cisco,
            hostname: "SW2".into(),
            cdp: sw2_cdp(),
            lldp: sw2_lldp(),
            loopback: "10.255.0.2".into(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    // The switch SW1 can see but that advertises no address of its own. It is
    // reachable — the point is that its address has to be worked out from the
    // chassis id and SW1's ARP table before anything can reach it.
    net.start(
        "127.0.0.4",
        FakeSwitch {
            port: 0,
            flavour: Flavour::Cisco,
            hostname: "SILENT-SW".into(),
            cdp: String::new(),
            lldp: String::new(),
            loopback: "10.255.0.4".into(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    net.port
}

/// A switch that advertises a chassis id and no management address, which is
/// what a FortiSwitch does and what left one undrawable on the real network.
fn sw1_lldp() -> String {
    concat!(
        // A switch that advertises a chassis id and no management address,
        // which is what a FortiSwitch does.
        "------------------------------------------------\r\n",
        "Local Intf: Gi0/9\r\n",
        "Chassis id: e81c.ba00.0002\r\n",
        "Port id: port24\r\n",
        "System Name: SILENT-SW\r\n\r\n",
        "System Description:\r\n",
        "FortiSwitch-224E v7.6.1\r\n\r\n",
        "Time remaining: 96 seconds\r\n",
        "System Capabilities: B,R\r\n",
        "Enabled Capabilities: B\r\n\r\n",
        // A name and nothing else. Its port has learned exactly one address,
        // so the switch knows where it is even though it never said.
        "------------------------------------------------\r\n",
        "Local Intf: Gi0/5\r\n",
        "Chassis id: DESKTOP-QUIET\r\n",
        "Port id: eth0\r\n",
        "System Name: DESKTOP-QUIET\r\n\r\n",
        "Time remaining: 96 seconds\r\n",
        "System Capabilities: S\r\n",
        "Enabled Capabilities: S\r\n\r\n",
        // The same, but its port carries two addresses, so which one it is
        // cannot be established.
        "------------------------------------------------\r\n",
        "Local Intf: Gi0/6\r\n",
        "Chassis id: CROWDED-PORT\r\n",
        "Port id: eth0\r\n",
        "System Name: CROWDED-PORT\r\n\r\n",
        "Time remaining: 96 seconds\r\n",
        "System Capabilities: S\r\n",
        "Enabled Capabilities: S\r\n\r\n",
        "Total entries displayed: 3\r\n",
    )
    .into()
}

/// How a Dell PowerSwitch on OS10 answers.
///
/// The point of this is as much what it *refuses* as what it returns: a Dell
/// has no CDP and does not know `show lldp neighbors detail`, so every Cisco
/// question the crawl asks comes back as an error. If the crawl has no Dell
/// arm, the device is reached, logged into, and yields nothing — which is a
/// green test and a blank diagram.
///
/// Dell's shapes, invented values.
/// Cumulus Linux 4.4 on an SN2010, from NVIDIA's documented layouts.
/// A bash shell: anything it lacks is `command not found`.
fn cumulus_answer(command: &str, address: &str) -> String {
    let word = command.split_whitespace().next().unwrap_or("");
    match command {
        "terminal length 0" | "no page" => format!("-bash: {word}: command not found\r\n"),
        "export PAGER=cat VTYSH_PAGER=cat" => String::new(),
        "net show system" => concat!(
            "Hostname......... LAB-CUMULUS-1\r\n",
            "Build............ Cumulus Linux 4.4.0\r\n",
            "Model............ Mlnx X86 MSN2010\r\n",
            "Serial Number.... MT0000EXAMPLE\r\n",
            "Product Name..... MSN2010\r\n",
        )
        .into(),
        "lldpctl" => concat!(
            "-------------------------------------------------------------------------------\r\n",
            "LLDP neighbors:\r\n",
            "-------------------------------------------------------------------------------\r\n",
            "Interface:    swp51, via: LLDP, RID: 1, Time: 0 day, 00:01:23\r\n",
            "  Chassis:\r\n",
            "    ChassisID:    mac 00:1c:73:aa:bb:cc\r\n",
            "    SysName:      spine01\r\n",
            "    MgmtIP:       203.0.113.1\r\n",
            "    Capability:   Bridge, on\r\n",
            "  Port:\r\n",
            "    PortID:       ifname swp1\r\n",
        )
        .into(),
        "ip -4 -o addr show" => format!(
            "1: lo    inet 127.0.0.1/8 scope host lo\\       valid_lft forever\r\n\
             2: eth0    inet {address}/8 scope global eth0\\       valid_lft forever\r\n\
             1: lo    inet 10.255.0.21/32 scope global lo\\       valid_lft forever\r\n"
        ),
        "ip neigh show" => "10.9.9.9 dev swp1 lladdr 00:50:56:aa:bb:cc REACHABLE\r\n".into(),
        "bridge fdb show" => "00:50:56:aa:bb:cc dev swp1 vlan 10 master bridge\r\n44:38:39:00:00:11 dev swp1 vlan 10 master bridge permanent\r\n".into(),
        "net show interface bonds" => concat!(
            "    Name     Speed   MTU   Mode     Summary\r\n",
            "--  -------  ------  ----  -------  ----------------------------------\r\n",
            "UP  bond01   2G      9216  802.3ad  Bond Members: swp1(UP), swp2(UP)\r\n",
        )
        .into(),
        _ if word.starts_with('/') => format!("-bash: {word}: No such file or directory\r\n"),
        _ => format!("-bash: {word}: command not found\r\n"),
    }
}

/// An SN2010 on Cumulus 5.18, answering with real
/// captures (`fixtures/cumulus5/`, reduced). `-o json` is answered
/// in NVIDIA's schema where a capture's values could be carried over, and
/// refused for the LLDP view — so both the JSON reading and the fall-back
/// to the captured table are exercised in one crawl.
fn cumulus5_answer(command: &str) -> String {
    macro_rules! capture {
        ($f:literal) => {
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/fixtures/cumulus5/",
                $f
            ))
            .to_string()
        };
    }
    let word = command.split_whitespace().next().unwrap_or("");
    match command {
        "export PAGER=cat VTYSH_PAGER=cat" => String::new(),
        "nv show system" => "                   operational          applied\n-----------------  -------------------  -----------------\nuptime             5:07:49\nhostname           leaf-b02             leaf-b02\nproduct-name       Cumulus Linux\n".into(),
        "nv show platform" => capture!("nv_show_platform.txt"),
        "nv show system version" => capture!("nv_show_system_version.txt"),
        "nv show interface" => capture!("nv_show_interface.txt"),
        "nv show interface -o json" => r#"{"bond1": {"type": "bond", "link": {"oper-status": "up", "admin-status": "up", "speed": "10G", "mtu": 9216}, "bond": {"member": {"swp49": {}, "swp50": {}}}},
 "eth0": {"type": "eth", "link": {"oper-status": "up", "admin-status": "up", "speed": "1G", "mtu": 1500}, "ip": {"address": {"127.0.0.2/8": {}}, "vrf": "mgmt"}},
 "vlan110": {"type": "svi", "link": {"oper-status": "up", "admin-status": "up"}, "ip": {"address": {"10.66.110.3/24": {}}, "vrr": {"address": {"10.66.110.1/24": {}}}}},
 "vlan250": {"type": "svi", "link": {"oper-status": "up", "admin-status": "up"}, "ip": {"address": {"10.66.250.3/29": {}}}}}"#.into(),
        // The switch's answer — names, descriptions, models, and no address the reader found.
        "nv show interface lldp-detail -o json" => r#"{"swp1": {"lldp": {"neighbor": {"cx-1": {"chassis": {"system-name": "cx-1", "system-description": "HPE ANW JL727A  ML.10.18.1002", "capability": {"is-bridge": "on"}}, "port": {"name": "1/1/50"}}}}}, "swp9": {"lldp": {"neighbor": {"access-a1.lab.example.net": {"chassis": {"system-name": "access-a1.lab.example.net"}, "lldp-med": {"inventory": {"model": "WS-C3560-24PS"}}}}}}}"#.into(),
        "nv show interface lldp-detail" => capture!("lldpcli_show_neighbors_details.txt"),
        "nv show vrf -o json" => r#"{"default": {"table": 254}, "mgmt": {"table": 1001}}"#.into(),
        "nv show vrf default router rib ipv4 route -o json" => r#"{"0.0.0.0/0": {"route-entry": {"1": {"protocol": "ospf", "distance": 110, "metric": 10, "flags": {"selected": {}, "installed": {}}, "via-entry": {"10.66.250.1": {"type": "ip-address", "interface": "vlan250"}}}}},
 "10.66.110.0/24": {"route-entry": {"1": {"protocol": "connected", "distance": 0, "metric": 0, "flags": {"selected": {}}, "via-entry": {"vlan110": {"type": "interface", "interface": "vlan110"}}}}}}"#.into(),
        "nv show vrf default router rib ipv6 route -o json" | "nv show vrf mgmt router rib ipv6 route -o json" => "{}".into(),
        "nv show vrf default router rib ipv6 route" => capture!("nv_show_rib_ipv6_route.txt"),
        "nv show vrf mgmt router rib ipv4 route -o json" => r#"{"0.0.0.0/0": {"route-entry": {"1": {"protocol": "static", "distance": 1, "metric": 0, "flags": {"selected": {}}, "via-entry": {"127.0.0.1": {"type": "ip-address", "interface": "eth0"}}}}}}"#.into(),
        "nv show vrf default router rib ipv4 route 0.0.0.0/0 -o json" => r#"{"route-entry": {"1": {"protocol": "ospf", "flags": {"selected": {}}, "via-entry": {"10.66.250.1": {"interface": "vlan250"}}}}}"#.into(),
        "nv show bridge domain -o json" => r#"{"br_default": {"type": "vlan-aware"}}"#.into(),
        "nv show bridge domain br_default vlan -o json" => "not json\n".into(),
        "nv show bridge domain br_default vlan" => capture!("nv_show_bridge_domain_vlan.txt"),
        "nv show bridge domain br_default port -o json" => "Error: The requested item does not exist.\n".into(),
        "nv show bridge domain br_default port vlan" => capture!("nv_show_bridge_domain_port_vlan.txt"),
        "nv show bridge domain br_default stp -o json" => "Error: The requested item does not exist.\n".into(),
        "nv show bridge domain br_default stp" => capture!("nv_show_bridge_domain_stp.txt"),
        "nv show bridge domain br_default stp port" => capture!("nv_show_bridge_domain_stp_port.txt"),
        "nv show nve vxlan -o json" => r#"{"enable": "off"}"#.into(),
        "ip neigh show" => "10.66.110.50 dev vlan110 lladdr 00:50:56:aa:bb:cc REACHABLE\n".into(),
        "bridge fdb show" => "00:50:56:aa:bb:cc dev swp2 vlan 110 master br_default\n1c:34:da:00:28:3f dev swp2 vlan 110 master br_default permanent\n".into(),
        _ if word == "nv" => "Error: The requested item does not exist.\n".into(),
        _ => format!("-bash: {word}: command not found\n"),
    }
}

/// An Aruba CX 6200. `show version` and `show system` are
/// real captures (serial and MAC replaced); the tables are
/// ntc-templates' captures of real AOS-CX output — the ones the collector's
/// templates are verified on. Anything else is refused the way AOS-CX
/// refuses it.
fn aruba_cx_answer(command: &str) -> String {
    macro_rules! ntc {
        ($f:literal) => {
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../resources/templates/tests/aruba_aoscx/",
                $f
            ))
            .to_string()
        };
    }
    let word = command.split_whitespace().next().unwrap_or("");
    match command {
        "no page" => String::new(),
        "show version" => "-----------------------------------------------------------------------------\nAOS-CX\n(c) Copyright 2017-2026 Hewlett Packard Enterprise Development LP\n-----------------------------------------------------------------------------\nVersion      : ML.10.18.1002\nBuild Date   : 2026-08-27 04:58:32 UTC\nBuild ID     : AOS-CX:ML.10.18.1002:0ea5714e629d:202608270437\nActive Image : primary\n".into(),
        "show system" => "Hostname               : cx-1\nSystem Description     : ML.10.18.1002\nVendor                 : HPE ANW\nProduct Name           : JL727A 6200F 48G CL4 4SFP+370W Swch\nChassis Serial Nbr     : XX00EXAMPLE\nBase MAC Address       : 00005e-005301\nAOS-CX Version         : ML.10.18.1002\nUp Time                : 1 week, 5 days, 14 hours, 15 minutes\n".into(),
        "show lldp neighbor-info detail" => ntc!("show_lldp_neighbors-info_detail/show_lldp_neighbors-info_detail.raw"),
        "show mac-address-table" => ntc!("show_mac-address-table/show_mac-address-table.raw"),
        "show arp all-vrfs" => ntc!("show_arp_all-vrfs/show_arp_all-vrfs.raw"),
        "show interface" => ntc!("show_interface/show_interface2.raw"),
        "show ip route all-vrfs" | "show ip route 0.0.0.0/0" => ntc!("show_ip_route_all-vrfs/show_ip_route_all-vrfs.raw"),
        "show ipv6 route all-vrfs" => "No ipv6 routes configured\n".into(),
        "show vlan" => ntc!("show_vlan/show_vlan.raw"),
        _ => format!("Invalid input: {word}\n"),
    }
}

/// The lab FortiGate's 7.6 replies, every value invented,
/// from `fixtures/fortios76/`. Every Cisco spelling is refused the way
/// FortiOS refuses it.
fn fortigate76_answer(command: &str) -> String {
    macro_rules! lab {
        ($f:literal) => {
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/fixtures/fortios76/",
                $f
            ))
            .to_string()
        };
    }
    match command {
        "get system status" => lab!("get_system_status_fortigate.txt"),
        "get system interface" => lab!("get_system_interface_fortigate.txt"),
        "get router info routing-table all" | "get router info routing-table details 0.0.0.0" => lab!("get_router_info_routing_table_all_fortigate.txt"),
        "get system arp" => "Address           Age(min)   Hardware Addr      Interface\n192.0.2.22        0          00:00:5e:00:53:22 internal\n".into(),
        _ => "Unknown action 0\nCommand fail. Return code -1\n".into(),
    }
}

/// A FortiGate with a site behind it (`fixtures/fortigate_site`). The
/// device list is the whole of both pages, as a session that answered the
/// question between them returns it; a `y` sent after that is refused, and
/// so is every command a FortiGate does not have.
fn fortigate_site_answer(command: &str) -> String {
    macro_rules! site {
        ($f:literal) => {
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/fixtures/fortigate_site/",
                $f
            ))
            .to_string()
        };
    }
    match command {
        "get system status"
        | "get router info routing-table all"
        | "get router info routing-table details 0.0.0.0" => fortigate76_answer(command),
        "get system performance status" => "Uptime: 30 days,  22 hours,  22 minutes\n".into(),
        "get system interface" => site!("get_system_interface.txt"),
        "get system arp" => site!("get_system_arp.txt"),
        "get hardware nic" => site!("get_hardware_nic.txt"),
        "get hardware nic a" => site!("get_hardware_nic_a.txt"),
        "get hardware nic internal1" => site!("get_hardware_nic_internal1.txt"),
        "get hardware nic wan1" => site!("get_hardware_nic_wan1.txt"),
        "show switch-controller managed-switch" => {
            site!("show_switch_controller_managed_switch.txt")
        }
        "get wireless-controller wtp-status" => site!("get_wireless_controller_wtp_status.txt"),
        "diagnose user-device-store device memory list" => {
            site!("diagnose_user_device_store_device_memory_list.txt")
        }
        "execute dhcp lease-list" => site!("execute_dhcp_lease_list.txt"),
        "y" | "terminal length 0" => "Unknown action 0\n".into(),
        _ if command.starts_with("get switch ") => {
            "ambiguous command before 'lldp'\nCommand fail. Return code -7\n".into()
        }
        _ => format!(
            "command parse error before '{}'\nCommand fail. Return code -61\n",
            command.split_whitespace().last().unwrap_or("")
        ),
    }
}

/// A Junos EX, from Juniper's documented layouts. Every
/// Cisco spelling is refused the way Junos refuses it.
fn junos_answer(command: &str, address: &str) -> String {
    let unknown = "                 ^\r\nunknown command.\r\n";
    match command {
        "terminal length 0" | "enable" | "set cli screen-length 0" => String::new(),
        "show version" => "Hostname: LAB-JUNOS-1\r\nModel: ex4300-48t\r\nJunos: 21.4R3-S1.5\r\n".into(),
        "show chassis hardware" => concat!(
            "Hardware inventory:\r\n",
            "Item             Version  Part number  Serial number     Description\r\n",
            "Chassis                                PE3717190123      EX4300-48T\r\n",
        )
        .into(),
        "show interfaces terse" => format!(
            "Interface               Admin Link Proto    Local                 Remote\r\n\
             ge-0/0/0                up    up\r\n\
             ge-0/0/0.0              up    up   inet     {address}/8\r\n\
             lo0.0                   up    up   inet     10.255.0.7          --> 0/0\r\n"
        ),
        "show lldp neighbors" => concat!(
            "Local Interface    Parent Interface    Chassis Id          Port info          System Name\r\n",
            "ge-0/0/1           -                   00:1c:73:aa:bb:cc   Ethernet1          leaf1\r\n",
        )
        .into(),
        "show arp no-resolve" => concat!(
            "MAC Address       Address         Interface                Flags\r\n",
            "00:50:56:aa:bb:cc 10.9.9.9        irb.100 [ge-0/0/3.0]     none\r\n",
        )
        .into(),
        "show ethernet-switching table" => concat!(
            "   Vlan                MAC                 MAC         Age    Logical                NH        RTR\r\n",
            "   name                address             flags              interface              Index     ID\r\n",
            "   v100                00:50:56:aa:bb:cc   D             -   ge-0/0/3.0             0         0\r\n",
        )
        .into(),
        "show lacp interfaces" => concat!(
            "Aggregated interface: ae0\r\n",
            "    LACP state:       Role   Exp   Def  Dist  Col  Syn  Aggr  Timeout  Activity\r\n",
            "      ge-0/0/10       Actor    No    No   Yes  Yes  Yes   Yes     Fast    Active\r\n",
            "      ge-0/0/10     Partner    No    No   Yes  Yes  Yes   Yes     Fast    Active\r\n",
        )
        .into(),
        _ => unknown.into(),
    }
}

fn dell_answer(command: &str, address: &str) -> String {
    let invalid = "% Error: Invalid input at \"^\" marker.\r\n";
    match command {
        "terminal length 0" | "enable" => String::new(),
        "show version" => concat!(
            "Dell EMC Networking OS10 Enterprise\r\n",
            "Copyright (c) 1999-2024 by Dell Inc. All Rights Reserved.\r\n",
            "OS Version: 10.5.4.2\r\n",
            "System Type: S5248F-ON\r\n",
        )
        .into(),
        // OS10's LLDP table, which the Cisco reader cannot make sense of.
        "show lldp neighbors" => concat!(
            "Loc PortID          Rem Host Name   Rem Port Id            Rem Chassis Id\r\n",
            "-------------------------------------------------------------------------\r\n",
            "ethernet1/1/2       SW1             GigabitEthernet1/0/24  aa:bb:cc:00:22:01\r\n",
        )
        .into(),
        "show mac address-table" => concat!(
            "VlanId  Mac Address         Type       Interface\r\n",
            "10      aa:bb:cc:00:22:01   dynamic    ethernet1/1/2\r\n",
        )
        .into(),
        "show port-channel summary" => concat!(
            "Group Port-Channel      Type   Protocol  Member Ports\r\n",
            "10    port-channel10 (U) Eth    DYNAMIC   1/1/9(P) 1/1/10(P)\r\n",
        )
        .into(),
        "show ip interface brief" => format!(
            "Interface                Status     IP Address          Description\r\n\
             ethernet1/1/1            up         {address}/8\r\n"
        ),
        _ => invalid.into(),
    }
}

/// What BusyBox's shell answers anything that is not one of its programs:
/// `-sh: <word>: not found`, each side of a pipe for itself, the right
/// side first (`show ip route | include 0.0.0.0` is two refusals).
fn busybox_refusal(command: &str) -> String {
    let mut words: Vec<&str> = command
        .split('|')
        .filter_map(|part| part.split_whitespace().next())
        .collect();
    words.reverse();
    words
        .iter()
        .map(|w| format!("-sh: {w}: not found\n"))
        .collect()
}

/// A USW-Lite-8-PoE on firmware 7.6.11, in the layouts the switch prints,
/// every value invented.
fn unifi_answer(command: &str, address: &str, port_4_neighbour: &str) -> String {
    match command {
        "mca-cli-op info" => format!(
            "\nModel:       USW-Lite-8-PoE\n\
             Version:     7.6.11.17272\n\
             MAC Address: 02:5e:00:00:10:a8\n\
             IP Address:  {address}\n\
             Hostname:    LAB-USW\n\
             Uptime:      1817665 seconds\n\
             NTP:         Synchronized\n\
             \n\
             Status:      Connected (http://unifi.example.net:8080/inform)\n"
        ),
        "mca-dump" => {
            let dump = UNIFI_DUMP.replace("{address}", address);
            if port_4_neighbour.is_empty() {
                dump
            } else {
                dump.replace("192.0.2.7", port_4_neighbour)
            }
        }
        "swctrl lldp show" => "\
Port  Chassis ID           Remote Port ID     System Name
----- -------------------- ------------------ ------------------
   8  02:5E:00:10:00:01    lan2               CORE-FW.lab.example.net
   4  02:5E:00:20:00:80    Gi0/1              DIST-SW.lab.example.net
   3  02:5E:00:30:02:68    02:5E:00:30:02:68  AP-LOBBY
"
        .into(),
        "swctrl mac show" => "\
port vlan mac-address       ip-address      hostname          uptime     age wireless-type
---- ---- ----------------- --------------- ---------------- ------- ------- -------------
   3   14 02:5e:00:40:75:37 198.51.100.4                      848074     117
   1    1 02:5e:00:50:00:0c 192.0.2.50                       1817540     903
   4    1 02:5e:00:20:00:81                                  1817573     129
   8   14 02:5e:00:10:00:01 198.51.100.1                     1817570     116
   8    1 02:5e:00:10:00:01 127.0.0.9                        1817570     110
   8    1 02:5e:00:10:00:05                                  1817574     125
Total number of entries: 6
"
        .into(),
        // What `grep` prints of the configuration the controller pushed:
        // the VLANs first, then each port's lines with its own VLAN modes.
        "grep -e ^switch.port. -e ^switch.vlan. /tmp/system.cfg" => "\
switch.vlan.1.id=1
switch.vlan.1.mode=untagged
switch.vlan.1.status=enabled
switch.vlan.2.id=14
switch.vlan.2.mode=tagged
switch.vlan.2.status=enabled
switch.vlan.3.id=30
switch.vlan.3.mode=tagged
switch.vlan.3.status=enabled
switch.port.1.name=Front desk
switch.port.1.lldpmed.opmode=enabled
switch.port.1.lldpmed.topology_notify=disabled
switch.port.1.stp.port_mode=enabled
switch.port.1.stp.edge=auto
switch.port.1.stp.bpdu_guard=disabled
switch.port.1.keepalive=disabled
switch.port.1.eee=disabled
switch.port.1.opmode=switch
switch.port.1.poe=shutdown
switch.port.1.pvid=30
switch.port.1.port-security=disabled
switch.vlan.1.port.1.mode=tagged
switch.vlan.2.port.1.mode=tagged
switch.vlan.3.port.1.mode=untagged
switch.port.2.name=Port 2
switch.port.2.lldpmed.opmode=enabled
switch.port.2.opmode=switch
switch.port.2.poe=auto
switch.port.2.port-security=disabled
switch.port.4.name=To distribution
switch.port.4.lldpmed.opmode=enabled
switch.port.4.opmode=switch
switch.port.4.poe=auto
switch.port.4.port-security=disabled
switch.port.8.name=Port 8
switch.port.8.lldpmed.opmode=enabled
switch.port.8.opmode=switch
switch.port.8.port-security=disabled
"
        .into(),
        _ => busybox_refusal(command),
    }
}

/// `mca-dump`, reduced to the keys a crawl reads and a few it must not.
const UNIFI_DUMP: &str = r#"{
        "architecture": "mips",
        "gateway_ip": "192.0.2.1",
        "gateway_mac": "02:5e:00:10:00:01",
        "guest_token": "not-a-real-token",
        "hostname": "LAB-USW",
        "if_table": [
                {
                        "ip": "{address}",
                        "mac": "02:5e:00:00:10:a8",
                        "name": "eth0",
                        "netmask": "255.0.0.0",
                        "num_port": 8,
                        "rx_bytes": 332571218
                }
        ],
        "inform_url": "http://unifi.example.net:8080/inform",
        "ip": "{address}",
        "lldp_table": [
                {
                        "chassis_id": "02:5E:00:30:02:68",
                        "is_wired": true,
                        "local_port_idx": 3,
                        "local_port_name": "Port 3",
                        "mgmt_ips": [
                                "fd00:0192:0000:0002:0000:0000:0000:0002",
                                "192.0.2.22"
                        ],
                        "port_descr": "eth0",
                        "port_id": "02:5E:00:30:02:68"
                },
                {
                        "chassis_id": "02:5E:00:20:00:80",
                        "is_wired": true,
                        "local_port_idx": 4,
                        "local_port_name": "Port 4",
                        "mgmt_ips": [
                                "192.0.2.7"
                        ],
                        "port_descr": "UPLINK-LAB-USW-Port4",
                        "port_id": "Gi0/1"
                },
                {
                        "chassis_id": "02:5E:00:10:00:01",
                        "is_wired": true,
                        "local_port_idx": 8,
                        "local_port_name": "Port 8",
                        "port_descr": "",
                        "port_id": "lan2"
                }
        ],
        "mac": "02:5e:00:00:10:a8",
        "model": "USL8LP",
        "model_display": "USW-Lite-8-PoE",
        "netmask": "255.0.0.0",
        "port_table": [
                {
                        "enable": true,
                        "full_duplex": false,
                        "is_uplink": false,
                        "media": "GE",
                        "port_idx": 1,
                        "speed": 100,
                        "stp_pathcost": 200000,
                        "stp_role": "designated",
                        "stp_state": "forwarding",
                        "up": true
                },
                {
                        "enable": true,
                        "full_duplex": false,
                        "is_uplink": false,
                        "media": "GE",
                        "port_idx": 2,
                        "speed": 0,
                        "stp_pathcost": 20000,
                        "stp_role": "disabled",
                        "stp_state": "disabled",
                        "up": false
                },
                {
                        "enable": true,
                        "full_duplex": true,
                        "is_uplink": false,
                        "media": "GE",
                        "port_idx": 4,
                        "speed": 1000,
                        "stp_bridge_id": "02:5e:00:20:00:80",
                        "stp_pathcost": 20000,
                        "stp_role": "designated",
                        "stp_state": "forwarding",
                        "up": true
                },
                {
                        "enable": true,
                        "full_duplex": true,
                        "is_uplink": true,
                        "media": "GE",
                        "port_idx": 8,
                        "speed": 1000,
                        "stp_bridge_id": "02:5e:00:10:00:00",
                        "stp_pathcost": 20000,
                        "stp_role": "designated",
                        "stp_state": "forwarding",
                        "up": true
                }
        ],
        "root_switch": "02:5e:00:00:10:a8",
        "serial": "025E000010A8",
        "service_mac": "02:5e:00:00:10:a9",
        "stp_priority": 32768,
        "uplink": "eth0",
        "uptime": 1817665,
        "uptime_str": "21d54m25s",
        "version": "7.6.11.17272"
}
"#;

fn creds() -> Credentials {
    Credentials {
        username: "admin".into(),
        password: Secret::new("correct-horse"),
        enable_password: None,
    }
}

fn options(port: u16) -> CrawlOptions {
    CrawlOptions {
        filter: DiscoveryFilter {
            // 127.0.0.0/8 keeps the crawl on the fake network; the Aruba's
            // 203.0.113.40 is outside it and must not be dialled.
            subnets: vec![parse_cidr("127.0.0.0/8").unwrap()],
            ..Default::default()
        },
        ssh: SshOptions {
            port,
            connect_timeout: Duration::from_secs(5),
            silent_wait: corelens_discover::ssh::SIGN_IN_WAIT,
            prompt_wait: None,
            auth_timeout: Duration::from_secs(10),
            command_timeout: Duration::from_secs(10),
            login_transcript: None,
            support_capture: None,
            refuse_windows: false,
            max_output_bytes: corelens_discover::ssh::DEFAULT_MAX_OUTPUT_BYTES,
        },
        ..Default::default()
    }
}

#[tokio::test]
async fn crawls_two_switches_without_looping_between_them() {
    let port = start_network().await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, mut rx) = mpsc::channel(256);

    let result = crawl(
        "127.0.0.1",
        creds(),
        options(port),
        store,
        tx,
        CancellationToken::new(),
    )
    .await;

    let names: Vec<&str> = result.devices.iter().map(|d| d.hostname.as_str()).collect();
    assert_eq!(
        names,
        vec!["SW1", "SW2", "SILENT-SW"],
        "both switches plus the one whose address came from ARP, each once"
    );
    assert!(
        result.failures.is_empty(),
        "unexpected failures: {:?}",
        result.failures
    );
    assert!(!result.cancelled);
    // Each says the port it was logged in to on, for whatever asks it
    // something afterwards.
    for d in &result.devices {
        assert_eq!(d.details.ssh_port, Some(port), "{}", d.hostname);
        assert_eq!(d.details.telnet_port, None, "{}", d.hostname);
    }

    // SW2 advertises SW1 back. Without a visited set this never terminates,
    // and the fact that it did is the assertion.
    let reached = rx
        .try_recv()
        .into_iter()
        .chain(std::iter::from_fn(|| rx.try_recv().ok()))
        .filter(|e| matches!(e, CrawlEvent::Reached(_)))
        .count();
    assert_eq!(reached, 3, "one Reached event per device, no repeats");
}

/// A neighbour as CDP prints it.
fn cdp_entry(name: &str, address: &str, local: &str, remote: &str) -> String {
    format!(
        "-------------------------\r\n\
         Device ID: {name}\r\n\
         Entry address(es):\r\n  IP address: {address}\r\n\
         Platform: cisco WS-C2960X-24TS-L,  Capabilities: Switch IGMP\r\n\
         Interface: {local},  Port ID (outgoing port): {remote}\r\n\
         Holdtime : 137 sec\r\n\r\n"
    )
}

/// Two switches nobody has named, both still `Switch`, each cabled to the
/// core, and a third switch behind the second. They are two devices: each
/// has its own serial and its own address.
///
/// The crawl knew a device by its name: it logged in to the first `Switch`,
/// would not dial the second because "Switch" had been reached, and so
/// never saw the switch behind it either.
#[tokio::test]
async fn two_switches_of_one_name_are_both_crawled_and_what_is_behind_them() {
    let net = Network::on(
        &["127.0.0.1", "127.0.0.11", "127.0.0.12", "127.0.0.13"],
        &[],
    )
    .await;
    let port = net.port;
    let cisco = |hostname: &str, loopback: &str, cdp: String| FakeSwitch {
        port: 0,
        flavour: Flavour::Cisco,
        hostname: hostname.into(),
        cdp,
        lldp: String::new(),
        loopback: loopback.into(),
        arp: String::new(),
        macs: String::new(),
    };
    net.start(
        "127.0.0.1",
        cisco(
            "SW1",
            "10.255.0.1",
            cdp_entry(
                UNNAMED,
                "127.0.0.11",
                "GigabitEthernet1/0/11",
                "GigabitEthernet0/1",
            ) + &cdp_entry(
                UNNAMED,
                "127.0.0.12",
                "GigabitEthernet1/0/12",
                "GigabitEthernet0/1",
            ),
        ),
    )
    .await;
    net.start(
        "127.0.0.11",
        cisco(
            UNNAMED,
            "10.255.0.11",
            cdp_entry(
                "SW1",
                "127.0.0.1",
                "GigabitEthernet0/1",
                "GigabitEthernet1/0/11",
            ),
        ),
    )
    .await;
    net.start(
        "127.0.0.12",
        cisco(
            UNNAMED,
            "10.255.0.12",
            cdp_entry(
                "SW1",
                "127.0.0.1",
                "GigabitEthernet0/1",
                "GigabitEthernet1/0/12",
            ) + &cdp_entry(
                "BEHIND",
                "127.0.0.13",
                "GigabitEthernet0/2",
                "GigabitEthernet0/1",
            ),
        ),
    )
    .await;
    net.start(
        "127.0.0.13",
        cisco(
            "BEHIND",
            "10.255.0.13",
            cdp_entry(
                UNNAMED,
                "127.0.0.12",
                "GigabitEthernet0/1",
                "GigabitEthernet0/2",
            ),
        ),
    )
    .await;

    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);
    let result = crawl(
        "127.0.0.1",
        creds(),
        options(port),
        store,
        tx,
        CancellationToken::new(),
    )
    .await;

    let mut reached: Vec<(String, String, Option<String>)> = result
        .devices
        .iter()
        .map(|d| (d.hostname.clone(), d.address.clone(), d.serial.clone()))
        .collect();
    reached.sort();
    assert_eq!(
        reached,
        vec![
            ("BEHIND".to_string(), "127.0.0.13".to_string(), None),
            ("SW1".to_string(), "127.0.0.1".to_string(), None),
            (
                UNNAMED.to_string(),
                "127.0.0.11".to_string(),
                Some("FAKE0000011".to_string())
            ),
            (
                UNNAMED.to_string(),
                "127.0.0.12".to_string(),
                Some("FAKE0000012".to_string())
            ),
        ],
        "both switches called Switch, and the one behind the second"
    );
    assert!(
        result.failures.is_empty(),
        "unexpected failures: {:?}",
        result.failures
    );
    // Each was logged in to once: a name seen again is dialled only at an
    // address its device is not already known by.
    // (Of this test's network only: what was asked is kept by port.)
    let logins = |host: &str| {
        asked_of(port, host)
            .iter()
            .filter(|c| c.as_str() == "show version")
            .count()
    };
    assert_eq!(logins("BEHIND"), 1);
    assert_eq!(logins(UNNAMED), 2, "one for each of the two");
}

/// One estate, more than one login.
///
/// Sites migrate between TACACS realms and appliances keep their own local
/// account. On the network this was built against, the Cisco and the
/// FortiSwitch take different passwords, so a crawl with one credential set
/// reached one of them and never both.
#[tokio::test]
async fn a_rejected_password_falls_back_to_the_next_credential() {
    let port = start_network().await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);

    let wrong = Credentials {
        username: "netops".into(),
        password: Secret::new("not-the-password"),
        enable_password: None,
    };
    let mut opts = options(port);
    opts.fallback_credentials = vec![creds()];

    let result = crawl(
        "127.0.0.1",
        wrong,
        opts,
        store,
        tx,
        CancellationToken::new(),
    )
    .await;

    let names: Vec<&str> = result.devices.iter().map(|d| d.hostname.as_str()).collect();
    assert_eq!(
        names,
        vec!["SW1", "SW2", "SILENT-SW"],
        "the second credential should get in"
    );
    assert!(result.failures.is_empty(), "{:?}", result.failures);
}

/// A login bound to a subnet is tried on the devices in it, before the
/// run's own — with the run's login wrong everywhere, the bound one is the only
/// way in, and a device outside the subnet stays out.
#[tokio::test]
async fn a_login_bound_to_a_subnet_is_used_on_devices_inside_it_only() {
    use corelens_discover::bindings::{Binding, Scope};
    let port = start_network().await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);

    let wrong = Credentials {
        username: "netops".into(),
        password: Secret::new("not-the-password"),
        enable_password: None,
    };
    let mut opts = options(port);
    opts.bindings = vec![Binding {
        scope: Scope::parse("subnet", "127.0.0.1/32").unwrap(),
        ssh: Some(creds()),
        snmp: None,
    }];

    let result = crawl(
        "127.0.0.1",
        wrong,
        opts,
        store,
        tx,
        CancellationToken::new(),
    )
    .await;

    let names: Vec<&str> = result.devices.iter().map(|d| d.hostname.as_str()).collect();
    assert!(
        names.contains(&"SW1"),
        "the bound login gets into the device it is bound to: {names:?}"
    );
    assert!(
        !names.contains(&"SW2"),
        "and is not tried outside its subnet: {names:?}"
    );
    assert!(
        result.failures.iter().any(|f| f.address == "127.0.0.2"),
        "SW2 fails on the run's own login: {:?}",
        result.failures
    );
}

/// Two seeds in one network do not crawl it twice, and each seed that
/// is its own island is reached.
#[tokio::test]
async fn several_seeds_share_one_visited_set() {
    let port = start_network().await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);
    let seeds = vec!["127.0.0.2".to_string(), "127.0.0.1".to_string()];
    let result = corelens_discover::crawl::crawl_from(
        &seeds,
        creds(),
        options(port),
        store,
        tx,
        CancellationToken::new(),
    )
    .await;
    let mut names: Vec<&str> = result.devices.iter().map(|d| d.hostname.as_str()).collect();
    names.sort();
    assert_eq!(names, vec!["SILENT-SW", "SW1", "SW2"], "each device once");
}

/// The fallback is for a rejected password and nothing else.
#[tokio::test]
async fn every_credential_being_wrong_still_reports_one_failure() {
    let port = start_network().await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);

    let wrong = |p: &str| Credentials {
        username: "netops".into(),
        password: Secret::new(p),
        enable_password: None,
    };
    let mut opts = options(port);
    opts.fallback_credentials = vec![wrong("also-wrong")];

    let result = crawl(
        "127.0.0.1",
        wrong("wrong"),
        opts,
        store,
        tx,
        CancellationToken::new(),
    )
    .await;

    assert!(result.devices.is_empty());
    assert_eq!(
        result.failures.len(),
        1,
        "one device, one failure: {:?}",
        result.failures
    );
    assert!(
        result.failures[0].reason.contains("rejected"),
        "the last rejection is what to report: {:?}",
        result.failures[0]
    );
}

/// LLDP does not require a management address, and plenty of devices do not
/// advertise one. Without resolving it there is nowhere to connect, and no
/// credential can help — a FortiSwitch sat undrawable on the real network for
/// exactly this reason.
#[tokio::test]
async fn a_neighbour_that_advertises_no_address_is_resolved_from_arp() {
    let port = start_network().await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);

    let result = crawl(
        "127.0.0.1",
        creds(),
        options(port),
        store,
        tx,
        CancellationToken::new(),
    )
    .await;

    let silent = result
        .devices
        .iter()
        .find(|d| d.hostname == "SILENT-SW")
        .expect("the switch with no advertised address should have been reached");
    // Its chassis id is e81c.ba00.0002 and SW1's ARP table maps that to
    // 127.0.0.4. Nothing else in the crawl knows that address.
    assert_eq!(silent.address, "127.0.0.4");

    // And it is one device, not two: the same switch must not appear once as
    // an addressless neighbour and again as a reached device.
    assert_eq!(
        result
            .devices
            .iter()
            .filter(|d| d.hostname == "SILENT-SW")
            .count(),
        1
    );
}

/// A device that announces a name and no address at all.
///
/// The switch learned exactly one address on that port, so the thing on the
/// far end is what holds it. LABDESKTOP01 on the real network is found this
/// way and no other.
#[tokio::test]
async fn a_neighbour_with_only_a_name_is_resolved_from_the_port_it_is_on() {
    let port = start_network().await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);

    let result = crawl(
        "127.0.0.1",
        creds(),
        options(port),
        store,
        tx,
        CancellationToken::new(),
    )
    .await;

    let sw1 = result
        .devices
        .iter()
        .find(|d| d.hostname == "SW1")
        .expect("SW1");
    let quiet = sw1
        .neighbors
        .iter()
        .find(|n| n.short_name == "DESKTOP-QUIET")
        .expect("the device that announces only a name");
    assert_eq!(quiet.address(), Some("127.0.0.9"));

    // And the port with two addresses on it is left alone: the far end is
    // another switch, and choosing one of them would be a guess.
    let crowded = sw1
        .neighbors
        .iter()
        .find(|n| n.short_name == "CROWDED-PORT")
        .expect("the neighbour on the shared port");
    assert_eq!(
        crowded.address(),
        None,
        "a port with more than one address must not be guessed from"
    );
}

#[tokio::test]
async fn an_access_point_is_recorded_but_never_logged_into() {
    let port = start_network().await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);

    let result = crawl(
        "127.0.0.1",
        creds(),
        options(port),
        store,
        tx,
        CancellationToken::new(),
    )
    .await;

    // Nothing tried to log into it — there is no SSH server on 127.0.0.9, so a
    // crawl that tried would have recorded a failure.
    assert!(
        !result.failures.iter().any(|f| f.address == "127.0.0.9"),
        "the crawler dialled an access point: {:?}",
        result.failures
    );
    assert!(!result.devices.iter().any(|d| d.hostname.contains("AP")));

    // But it is still in the results, because it belongs on a diagram.
    let ap = result
        .not_visited
        .iter()
        .find(|n| n.short_name == "AP-FLOOR2")
        .expect("the access point should be reported, just not crawled");
    assert_eq!(ap.class, DeviceClass::AccessPoint);
}

#[tokio::test]
async fn a_switch_only_lldp_can_see_is_found() {
    // The Aruba. A CDP-only crawl misses it silently.
    let port = start_network().await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);

    let result = crawl(
        "127.0.0.1",
        creds(),
        options(port),
        store,
        tx,
        CancellationToken::new(),
    )
    .await;

    let aruba = result
        .not_visited
        .iter()
        .find(|n| n.short_name == "ARUBA-EDGE-1")
        .expect("LLDP-only neighbour missing from the results");
    assert_eq!(aruba.class, DeviceClass::Switch);
    assert_eq!(aruba.addresses[0].ip, "203.0.113.40");

    // It is a switch, so it would normally be crawled — but its address is
    // outside the subnet filter, which is what keeps a crawl inside an estate.
    assert!(
        !result.failures.iter().any(|f| f.address == "203.0.113.40"),
        "the crawler left the subnet filter: {:?}",
        result.failures
    );
}

#[tokio::test]
async fn the_probe_target_is_the_loopback_not_the_address_dialled() {
    // The point of running `show ip interface brief` during a crawl.
    let port = start_network().await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);

    let result = crawl(
        "127.0.0.1",
        creds(),
        options(port),
        store,
        tx,
        CancellationToken::new(),
    )
    .await;

    let sw1 = result.devices.iter().find(|d| d.hostname == "SW1").unwrap();
    assert_eq!(sw1.address, "127.0.0.1", "reached on the seed address");
    assert_eq!(
        sw1.probe_target, "10.255.0.1",
        "a probe should aim at the loopback, which stays up when a port does not"
    );
    assert_eq!(sw1.class, DeviceClass::Switch);
    assert_eq!(sw1.platform.as_deref(), Some("WS-C2960X-24TS-L"));
    // The maker of the dialect it was recognised as, for the inventory.
    assert_eq!(sw1.details.vendor.as_deref(), Some("Cisco"));
}

#[tokio::test]
async fn a_hop_limit_stops_the_crawl_going_further() {
    let port = start_network().await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);

    let result = crawl(
        "127.0.0.1",
        creds(),
        CrawlOptions {
            max_hops: 0,
            ..options(port)
        },
        store,
        tx,
        CancellationToken::new(),
    )
    .await;

    assert_eq!(result.devices.len(), 1, "only the seed should be visited");
    assert_eq!(result.devices[0].hostname, "SW1");
    // Its neighbours are still reported — they were seen, just not followed.
    assert!(result.not_visited.iter().any(|n| n.short_name == "SW2"));
}

#[tokio::test]
async fn one_unreachable_device_does_not_end_the_crawl() {
    // The failure mode the Python original had: an exception deep in the
    // recursion takes the whole survey with it.
    let port = start_network().await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);

    // Seed with a dead address first; the crawl should report it and stop
    // there, having nothing else queued — then prove the same run style works
    // from a live seed.
    let dead = crawl(
        "127.0.0.3",
        creds(),
        options(port),
        Arc::clone(&store),
        tx.clone(),
        CancellationToken::new(),
    )
    .await;
    assert_eq!(dead.devices.len(), 0);
    assert_eq!(
        dead.failures.len(),
        1,
        "the failure should be recorded, not thrown"
    );
    assert!(
        dead.failures[0].reason.contains("127.0.0.3"),
        "got: {:?}",
        dead.failures[0]
    );

    let live = crawl(
        "127.0.0.1",
        creds(),
        options(port),
        store,
        tx,
        CancellationToken::new(),
    )
    .await;
    assert_eq!(live.devices.len(), 3, "a later crawl is unaffected");
}

#[tokio::test]
async fn wrong_credentials_fail_every_device_rather_than_hanging() {
    let port = start_network().await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);

    let result = crawl(
        "127.0.0.1",
        Credentials {
            username: "admin".into(),
            password: Secret::new("wrong"),
            enable_password: None,
        },
        options(port),
        store,
        tx,
        CancellationToken::new(),
    )
    .await;

    assert!(result.devices.is_empty());
    assert_eq!(result.failures.len(), 1);
    let reason = &result.failures[0].reason;
    assert!(
        !reason.contains("wrong"),
        "the password leaked into a failure: {reason}"
    );
}

/// A port that accepts a connection and then says nothing, the way a device
/// behind a half-open firewall does. Counts how often it was dialled.
async fn silent_listener(ip: &str) -> (u16, Arc<std::sync::atomic::AtomicUsize>) {
    let listener = tokio::net::TcpListener::bind((ip, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = Arc::clone(&count);
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((stream, _)) = listener.accept().await {
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            held.push(stream);
        }
    });
    (port, count)
}

fn quick(port: u16) -> CrawlOptions {
    let mut o = options(port);
    o.ssh.connect_timeout = Duration::from_millis(300);
    o.ssh.silent_wait = Duration::from_millis(300);
    o
}

/// A device that never answered is tried again, as many times as the
/// run allows, and says so.
#[tokio::test]
async fn a_device_that_does_not_answer_is_retried() {
    let (port, dialled) = silent_listener("127.0.0.1").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, mut rx) = mpsc::channel(256);
    let mut opts = quick(port);
    opts.retries = 2;
    let result = crawl(
        "127.0.0.1",
        creds(),
        opts,
        store,
        tx,
        CancellationToken::new(),
    )
    .await;
    assert_eq!(result.failures.len(), 1);
    assert_eq!(
        dialled.load(std::sync::atomic::Ordering::SeqCst),
        3,
        "the first try and two more"
    );
    let retries = std::iter::from_fn(|| rx.try_recv().ok())
        .filter(|e| matches!(e, CrawlEvent::Retrying { .. }))
        .count();
    assert_eq!(retries, 2);
}

/// A default route to a public address is the provider's router. It is not
/// logged in to although the subnet limit holds its block, and it is on the
/// diagram as where the firewall's traffic leaves.
#[tokio::test]
async fn a_public_default_gateway_is_not_logged_in_to_and_is_still_the_way_out() {
    let net = Network::on(&["127.0.0.2"], &[]).await;
    let port = net.port;
    net.start(
        "127.0.0.2",
        FakeSwitch {
            port: 0,
            flavour: Flavour::FortiGate76,
            hostname: "LAB-FGT-EDGE".into(),
            cdp: String::new(),
            lldp: String::new(),
            loopback: String::new(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, mut rx) = mpsc::channel(1024);
    let mut o = quick(port);
    o.retries = 0;
    // The limit names the outside block, as a list of a firewall's
    // connected networks does.
    o.filter.subnets.push(parse_cidr("203.0.113.0/24").unwrap());
    let result = crawl("127.0.0.2", creds(), o, store, tx, CancellationToken::new()).await;
    let fgt = device(&result, "LAB-FGT-EDGE");
    assert_eq!(fgt.default_next_hop.as_deref(), Some("203.0.113.1"));
    assert!(
        result.failures.is_empty(),
        "the provider's router was dialled: {:?}",
        result.failures
    );
    let events: Vec<CrawlEvent> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CrawlEvent::Visiting { address, .. } if address == "203.0.113.1")),
        "the provider's router was dialled"
    );
    let out = fgt
        .neighbors
        .iter()
        .find(|n| n.address() == Some("203.0.113.1"))
        .expect("the way out is a neighbour of the firewall");
    assert_eq!(out.discovered_by.label(), "Default route");
    assert_eq!(out.class, DeviceClass::Router);
    assert!(
        result
            .not_visited
            .iter()
            .any(|n| n.address() == Some("203.0.113.1")),
        "listed among what was seen and not logged in to: {:?}",
        result.not_visited
    );
}

/// A firewall with two providers at equal cost has two next hops on its
/// default route, each on its own interface. Both are kept beside the one
/// the device is known by, which stays the first, and each way out is on
/// the interface its own line of the table names.
#[tokio::test]
async fn each_next_hop_of_an_equal_cost_default_route_is_kept_with_its_interface() {
    let net = Network::on(&["127.0.0.2"], &[]).await;
    let port = net.port;
    net.start(
        "127.0.0.2",
        FakeSwitch {
            port: 0,
            flavour: Flavour::FortiGate76,
            hostname: "LAB-FGT-TWO-WAYS".into(),
            cdp: String::new(),
            lldp: String::new(),
            loopback: String::new(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(1024);
    let mut o = quick(port);
    o.retries = 0;
    let result = crawl("127.0.0.2", creds(), o, store, tx, CancellationToken::new()).await;
    let fgt = device(&result, "LAB-FGT-TWO-WAYS");
    assert_eq!(fgt.default_next_hop.as_deref(), Some("203.0.113.1"));
    let json = serde_json::to_value(fgt).unwrap();
    assert_eq!(
        json["defaultNextHops"],
        serde_json::json!([
            { "address": "203.0.113.1", "interface": "wan2" },
            { "address": "198.51.100.1", "interface": "wan1" },
        ]),
        "every next hop, the device's one default next hop first"
    );
    // The way out is on the interface its own line names, which a route
    // with two next hops and one interface could not say. The second next
    // hop is an address this firewall has on an interface of its own, and
    // a device is not its own way out.
    let way_out = fgt
        .neighbors
        .iter()
        .find(|n| n.address() == Some("203.0.113.1"))
        .expect("the provider's router is a way out");
    assert_eq!(way_out.local_interface.as_deref(), Some("wan2"));
    assert!(!fgt
        .neighbors
        .iter()
        .any(|n| n.address() == Some("198.51.100.1")));
    assert!(
        result.failures.is_empty(),
        "a provider's router was dialled: {:?}",
        result.failures
    );
}

/// A gateway nothing but a route named is one address with no name, class
/// or neighbour behind it: it gets one connection try, whatever the run's
/// retries are. The address is one in the carrier-grade NAT block, which is
/// inside an estate and which nothing here answers on.
#[tokio::test]
async fn a_gateway_only_a_route_named_gets_one_connection_try() {
    let net = Network::on(&["127.0.0.1"], &[]).await;
    let port = net.port;
    default_route_of("EDGE-ONE-TRY", "100.64.0.9");
    net.start(
        "127.0.0.1",
        FakeSwitch {
            port: 0,
            flavour: Flavour::Cisco,
            hostname: "EDGE-ONE-TRY".into(),
            cdp: String::new(),
            lldp: String::new(),
            loopback: "10.255.0.1".into(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, mut rx) = mpsc::channel(1024);
    let mut o = quick(port);
    o.retries = 2;
    o.filter.subnets.push(parse_cidr("100.64.0.0/24").unwrap());
    let result = crawl("127.0.0.1", creds(), o, store, tx, CancellationToken::new()).await;
    let edge = device(&result, "EDGE-ONE-TRY");
    assert_eq!(edge.default_next_hop.as_deref(), Some("100.64.0.9"));
    assert_eq!(
        result
            .failures
            .iter()
            .map(|f| f.address.as_str())
            .collect::<Vec<_>>(),
        ["100.64.0.9"],
        "it was followed, and did not answer"
    );
    let events: Vec<CrawlEvent> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    let dialled = events
        .iter()
        .filter(|e| matches!(e, CrawlEvent::Visiting { address, .. } if address == "100.64.0.9"))
        .count();
    assert_eq!(dialled, 1);
    let retries = events
        .iter()
        .filter(|e| matches!(e, CrawlEvent::Retrying { .. }))
        .count();
    assert_eq!(retries, 0, "one try");
}

/// A switch with one CDP neighbour at `neighbour` that says nothing of what
/// it is, and at that address something whose SSH version line is `line`.
/// Returns the crawl's result under `classes` ticked, and how many bytes
/// were sent to the neighbour.
async fn crawl_past_a_neighbour_saying(
    name: &str,
    neighbour: &str,
    line: &'static [u8],
    classes: Vec<DeviceClass>,
) -> (corelens_discover::crawl::CrawlResult, usize) {
    crawl_past_a_neighbour_reached(name, neighbour, line, classes, None).await
}

/// [`crawl_past_a_neighbour_saying`], with how the run reaches what a
/// device found where that is not straight from here.
async fn crawl_past_a_neighbour_reached(
    name: &str,
    neighbour: &str,
    line: &'static [u8],
    classes: Vec<DeviceClass>,
    reach: Option<corelens_discover::crawl::ReachMode>,
) -> (corelens_discover::crawl::CrawlResult, usize) {
    let net = Network::on(&["127.0.0.1", neighbour], &[]).await;
    net.start(
        "127.0.0.1",
        FakeSwitch {
            port: 0,
            flavour: Flavour::Cisco,
            hostname: name.into(),
            cdp: format!(
                "-------------------------\r\n\
                 Device ID: undescribed\r\n\
                 Entry address(es):\r\n  IP address: {neighbour}\r\n\
                 Platform: generic,  Capabilities: \r\n\
                 Interface: GigabitEthernet1/0/1,  Port ID (outgoing port): eth0\r\n\
                 Holdtime : 137 sec\r\n\r\n"
            ),
            lldp: String::new(),
            loopback: "10.255.0.1".into(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    let sent = net.start_saying(neighbour, line).await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(1024);
    let mut o = quick(net.port);
    o.filter.crawl_classes = classes;
    if let Some(reach) = reach {
        o.reach = reach;
    }
    // What answers there never goes on with a session: one short try.
    o.retries = 0;
    o.per_host_timeout = Duration::from_secs(3);
    let result = crawl("127.0.0.1", creds(), o, store, tx, CancellationToken::new()).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    (result, sent.load(std::sync::atomic::Ordering::SeqCst))
}

/// The same holds where the run reaches a neighbour through the device
/// that found it and falls back to a session of its own when that hop does
/// not land: before that direct session, the server is found out and
/// nothing is sent to it from here.
#[tokio::test]
async fn an_undescribed_server_is_sent_nothing_when_a_hop_falls_back_to_a_direct_session() {
    use corelens_discover::crawl::FailureKind;
    let (result, sent) = crawl_past_a_neighbour_reached(
        "HOP-BY-A-SERVER",
        "127.0.0.12",
        b"SSH-2.0-OpenSSH_8.9p1 Ubuntu-3ubuntu0.6\r\n",
        all_but_servers(),
        Some(corelens_discover::crawl::ReachMode::ThroughParentThenDirect),
    )
    .await;
    assert_eq!(sent, 0, "nothing was sent to the server");
    let failed: Vec<_> = result
        .failures
        .iter()
        .map(|f| (f.address.as_str(), f.kind))
        .collect();
    assert_eq!(failed, [("127.0.0.12", FailureKind::ServerHost)]);
    device(&result, "HOP-BY-A-SERVER");
}

/// The kinds a run logs in to with Unclassified ticked and Servers not.
fn all_but_servers() -> Vec<DeviceClass> {
    let mut classes = DeviceClass::INFRASTRUCTURE.to_vec();
    classes.push(DeviceClass::Unknown);
    classes
}

/// A neighbour that says nothing of what it is, is a server by what its SSH
/// server says first. With Unclassified ticked under "Log in to" and
/// Servers not, nothing at all is sent to it, not the start of an SSH
/// session and so no login, and the run says why.
#[tokio::test]
async fn an_undescribed_server_is_sent_nothing_unless_servers_is_ticked() {
    use corelens_discover::crawl::FailureKind;
    const UBUNTU: &[u8] = b"SSH-2.0-OpenSSH_8.9p1 Ubuntu-3ubuntu0.6\r\n";
    let (result, sent) =
        crawl_past_a_neighbour_saying("BY-A-SERVER", "127.0.0.9", UBUNTU, all_but_servers()).await;
    assert_eq!(sent, 0, "nothing was sent to the server");
    let failed: Vec<_> = result
        .failures
        .iter()
        .map(|f| (f.address.as_str(), f.kind))
        .collect();
    assert_eq!(failed, [("127.0.0.9", FailureKind::ServerHost)]);
    let said = &result.failures[0].reason;
    assert!(
        said.contains("Servers is not ticked") && said.contains("Ubuntu"),
        "{said}"
    );
    device(&result, "BY-A-SERVER");

    // With Servers ticked as well it is dialled as any other address is.
    let mut with_servers = all_but_servers();
    with_servers.push(DeviceClass::Server);
    let (result, sent) =
        crawl_past_a_neighbour_saying("BY-A-SERVER-2", "127.0.0.10", UBUNTU, with_servers).await;
    assert!(sent > 0, "an SSH session was begun");
    assert!(result
        .failures
        .iter()
        .all(|f| f.kind != FailureKind::ServerHost));

    // A network device's line holds nothing back.
    let (result, sent) = crawl_past_a_neighbour_saying(
        "BY-A-SWITCH",
        "127.0.0.11",
        b"SSH-2.0-OpenSSH_8.4p1 Debian-5\r\n",
        all_but_servers(),
    )
    .await;
    assert!(sent > 0, "an SSH session was begun");
    assert!(result
        .failures
        .iter()
        .all(|f| f.kind != FailureKind::ServerHost));
}

/// The gateway of a switch is often an address its routers share (HSRP,
/// VRRP), which none of them lists among its interfaces and which may take
/// no login. Where the router that answers for it was read, it is no device
/// that failed: it is said to be that router's, in the table of the run too.
#[tokio::test]
async fn a_shared_gateway_address_of_a_device_that_was_read_is_no_failed_device() {
    let gateway = "100.64.7.254";
    let run = |arp: &'static str| async move {
        let net = Network::on(&["127.0.0.1", "127.0.0.2"], &[]).await;
        let port = net.port;
        default_route_of("ARP-ACC-OF-A-GROUP", gateway);
        for (at, name, cdp, arp, loopback) in [
            (
                "127.0.0.1",
                "ARP-ACC-OF-A-GROUP",
                sw1_cdp(),
                "",
                "10.255.0.1",
            ),
            (
                "127.0.0.2",
                "ARP-DIST-OF-A-GROUP",
                String::new(),
                arp,
                "10.255.0.2",
            ),
        ] {
            net.start(
                at,
                FakeSwitch {
                    port: 0,
                    flavour: Flavour::Cisco,
                    hostname: name.into(),
                    cdp,
                    lldp: String::new(),
                    loopback: loopback.into(),
                    arp: arp.into(),
                    macs: String::new(),
                },
            )
            .await;
        }
        let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
        let (tx, mut rx) = mpsc::channel(1024);
        let mut o = quick(port);
        for inside in ["127.0.0.0/24", "100.64.7.0/24"] {
            o.filter.subnets.push(parse_cidr(inside).unwrap());
        }
        let result = crawl("127.0.0.1", creds(), o, store, tx, CancellationToken::new()).await;
        assert_eq!(result.devices.len(), 2, "{:?}", result.failures);
        let mut last = String::new();
        while let Ok(e) = rx.try_recv() {
            match e {
                CrawlEvent::Failed { failure } if failure.address == gateway => {
                    last = "failed".into()
                }
                CrawlEvent::Skipped { name, reason } if name == gateway => last = reason,
                _ => {}
            }
        }
        (
            result
                .failures
                .iter()
                .map(|f| f.address.clone())
                .collect::<Vec<_>>(),
            last,
        )
    };
    let table = "Protocol  Address          Age (min)  Hardware Addr   Type   Interface\r\n\
                 Internet  127.0.0.2               -   0200.5e00.5311  ARPA   Vlan99\r\n\
                 Internet  100.64.7.254            -   0000.0c07.ac63  ARPA   Vlan99\r\n";
    let (failed, said) = run(table).await;
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(
        said,
        "the gateway address ARP-DIST-OF-A-GROUP (127.0.0.2) shares with other routers"
    );
    // One the device merely heard of may be the address of routers nobody read.
    let heard = "Internet  100.64.7.254            3   0000.0c07.ac63  ARPA   Vlan99\r\n";
    let (failed, said) = run(heard).await;
    assert_eq!((failed, said.as_str()), (vec![gateway.into()], "failed"));
}

/// A device that takes longer than the per-device limit is given up on.
#[tokio::test]
async fn a_device_that_takes_too_long_is_given_up_on() {
    let (port, _) = silent_listener("127.0.0.1").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);
    let mut opts = options(port);
    opts.ssh.connect_timeout = Duration::from_secs(30);
    opts.per_host_timeout = Duration::from_millis(400);
    opts.retries = 0;
    let started = std::time::Instant::now();
    let result = crawl(
        "127.0.0.1",
        creds(),
        opts,
        store,
        tx,
        CancellationToken::new(),
    )
    .await;
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(result.failures.len(), 1);
    assert!(
        result.failures[0].reason.contains("gave up"),
        "{:?}",
        result.failures[0]
    );
}

/// Several devices are worked on at once, up to the limit.
///
/// Seen by the devices themselves: how many of them a run has connected to
/// at the same moment. Four at once, with a limit of four, is all four held
/// open together; one at a time waits out each device before the next.
#[tokio::test]
async fn devices_are_visited_side_by_side() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let addresses = ["127.0.0.1", "127.0.0.3", "127.0.0.4", "127.0.0.5"];
    let net = Network::on(&addresses, &[]).await;
    let port = net.port;
    let seeds: Vec<String> = addresses.iter().map(|s| s.to_string()).collect();

    // Silent devices that count who is connected. Each connection is held
    // until the client lets it go, or until `release_at` are connected at
    // once, when every one of them is let go.
    struct Held {
        live: AtomicUsize,
        peak: AtomicUsize,
        release_at: AtomicUsize,
        release: tokio::sync::watch::Sender<bool>,
    }
    let held = Arc::new(Held {
        live: AtomicUsize::new(0),
        peak: AtomicUsize::new(0),
        release_at: AtomicUsize::new(usize::MAX),
        release: tokio::sync::watch::channel(false).0,
    });
    let listeners: Vec<_> = addresses
        .iter()
        .map(|ip| net.listeners.lock().unwrap().remove(*ip).unwrap())
        .collect();
    for listener in listeners {
        let held = Arc::clone(&held);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let held = Arc::clone(&held);
                tokio::spawn(async move {
                    use tokio::io::AsyncReadExt;
                    let now = held.live.fetch_add(1, Ordering::SeqCst) + 1;
                    held.peak.fetch_max(now, Ordering::SeqCst);
                    if now >= held.release_at.load(Ordering::SeqCst) {
                        held.release.send_replace(true);
                    }
                    let mut released = held.release.subscribe();
                    let mut buf = [0u8; 256];
                    loop {
                        tokio::select! {
                            r = stream.read(&mut buf) => if matches!(r, Ok(0) | Err(_)) { break },
                            _ = released.wait_for(|r| *r) => break,
                        }
                    }
                    drop(stream);
                    held.live.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
    }
    let run = |concurrency: usize, connect_timeout: Duration| {
        let seeds = seeds.clone();
        async move {
            let mut opts = quick(port);
            opts.ssh.connect_timeout = connect_timeout;
            opts.ssh.silent_wait = connect_timeout;
            opts.retries = 0;
            opts.concurrency = concurrency;
            let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
            let (tx, _rx) = mpsc::channel(256);
            corelens_discover::crawl::crawl_from(
                &seeds,
                creds(),
                opts,
                store,
                tx,
                CancellationToken::new(),
            )
            .await
            .failures
            .len()
        }
    };

    // Four at once: every device is let go as soon as all four are
    // connected, so this ends then. Run one at a time it would never get
    // there, and would end only at each device's connect limit.
    held.release_at.store(4, Ordering::SeqCst);
    let failed = run(4, Duration::from_secs(30)).await;
    assert_eq!(failed, 4);
    assert_eq!(
        held.peak.load(Ordering::SeqCst),
        4,
        "four at once never had all four connected together"
    );

    // One at a time: each device is held until the client gives up on it,
    // so the run takes at least the four connect limits end to end. Load
    // can only make it longer.
    held.release.send_replace(false);
    held.release_at.store(usize::MAX, Ordering::SeqCst);
    let started = std::time::Instant::now();
    let failed = run(1, Duration::from_millis(500)).await;
    let one_by_one = started.elapsed();
    assert_eq!(failed, 4);
    assert!(one_by_one >= Duration::from_millis(1_900), "{one_by_one:?}");
}

/// Stopping a run stops it now, not after the slowest device.
#[tokio::test]
async fn cancelling_stops_visits_in_progress() {
    let (port, dialled) = silent_listener("127.0.0.1").await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);
    let mut opts = options(port);
    opts.ssh.connect_timeout = Duration::from_secs(30);
    let cancel = CancellationToken::new();
    let stopper = cancel.clone();
    // Stopped once the device is being visited, which is the case under
    // test; the time from Stop to the run's end is what is measured.
    let stopped_at = tokio::spawn(async move {
        while dialled.load(std::sync::atomic::Ordering::SeqCst) == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        stopper.cancel();
        std::time::Instant::now()
    });
    let result = tokio::time::timeout(
        Duration::from_secs(120),
        crawl("127.0.0.1", creds(), opts, store, tx, cancel),
    )
    .await
    .expect("the device was never dialled, or Stop never ended the run");
    let ended = std::time::Instant::now();
    assert!(result.cancelled);
    let stopped_at = stopped_at.await.unwrap();
    assert!(
        ended - stopped_at < Duration::from_secs(3),
        "{:?} from Stop to the end",
        ended - stopped_at
    );
}

/// A device read to the end as the run is stopped is on the result: Stop
/// ends the visits still under way, and a visit that had finished by then
/// is not one of them.
///
/// The run is held where it announces the second address, by an event
/// channel nothing is taking from, until the first device has been read;
/// then it is stopped and let go, so the stop and the finished visit are
/// both waiting when it looks.
#[tokio::test]
async fn a_device_read_to_the_end_as_the_run_is_stopped_is_kept() {
    let net = Network::on(&["127.0.0.2"], &["127.0.0.9"]).await;
    let port = net.port;
    net.start(
        "127.0.0.2",
        FakeSwitch {
            port: 0,
            flavour: Flavour::Cisco,
            hostname: "READ-AS-STOPPED".into(),
            cdp: String::new(),
            lldp: String::new(),
            loopback: "10.255.0.7".into(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, mut rx) = mpsc::channel(1);
    let mut o = options(port);
    o.concurrency = 2;
    o.retries = 0;
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let seeds = ["127.0.0.2".to_string(), "127.0.0.9".to_string()];
    let run = corelens_discover::crawl::crawl_from(&seeds, creds(), o, store, tx, cancel);
    let hold_and_stop = async move {
        // Taken up to the second address being announced as waiting. The
        // first is then dispatched, and the run waits to say it is
        // visiting the second.
        loop {
            match rx
                .recv()
                .await
                .expect("the run ended before both were queued")
            {
                CrawlEvent::Queued { address, .. } if address == "127.0.0.9" => break,
                _ => {}
            }
        }
        // Read to the end: it has been asked something, and nothing more
        // for a second.
        let mut asked = 0;
        let mut quiet = 0;
        while asked == 0 || quiet < 20 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let now = asked_of(port, "READ-AS-STOPPED").len();
            quiet = if now == asked { quiet + 1 } else { 0 };
            asked = now;
        }
        stop.cancel();
        while rx.recv().await.is_some() {}
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(60), async {
        tokio::join!(run, hold_and_stop)
    })
    .await
    .expect("the run did not end");
    assert!(result.cancelled);
    assert_eq!(
        result
            .devices
            .iter()
            .map(|d| d.hostname.as_str())
            .collect::<Vec<_>>(),
        ["READ-AS-STOPPED"],
        "the device that had been read to the end"
    );
}

/// The debug log has to answer the question a crawl that "missed"
/// something always raises: did it not see the device, or see it and decline?
/// The first real log could not say — one device, then a ninety-second gap.
///
/// This network has every kind of decision in it: a loop, a device found
/// through ARP, an access point the crawl must never log into, and a switch
/// outside the subnet limit. Each must appear, followed or declined, with its
/// reason — and the password it logged in with must not.
#[tokio::test]
async fn the_debug_log_says_what_was_followed_and_why_the_rest_was_not() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("crawl.log");
    corelens_discover::debuglog::start(&path, "Corelens test").expect("start the log");

    let port = start_network().await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);
    let result = crawl(
        "127.0.0.1",
        creds(),
        options(port),
        store,
        tx,
        CancellationToken::new(),
    )
    .await;

    // A device whose dialect has no CDP reading at all is logged too. The
    // log is global, so this runs while this test holds it on rather than in
    // a test of its own that another could switch it off under.
    let junos = Network::on(&["127.0.0.3"], &[]).await;
    let junos_port = junos.port;
    junos
        .start(
            "127.0.0.3",
            FakeSwitch {
                port: 0,
                flavour: Flavour::Junos,
                hostname: "admin@LOG-JUNOS-1".into(),
                cdp: String::new(),
                lldp: String::new(),
                loopback: "10.255.0.2".into(),
                arp: String::new(),
                macs: String::new(),
            },
        )
        .await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);
    let junos = crawl(
        "127.0.0.3",
        creds(),
        options(junos_port),
        store,
        tx,
        CancellationToken::new(),
    )
    .await;
    corelens_discover::debuglog::stop();
    let log = std::fs::read_to_string(&path).expect("the log is there");
    assert_eq!(
        junos.devices.len(),
        1,
        "a Junos is read with the log on: {:?}",
        junos.failures
    );
    assert!(log.contains("reached as LOG-JUNOS-1"), "{log}");

    // The run, from both ends.
    assert!(log.contains("started from 127.0.0.1"), "{log}");
    assert!(log.contains("subnet limit: 127.0.0.0/8"), "{log}");
    assert!(
        log.contains("finished after")
            && log.contains(&format!("{} reached", result.devices.len())),
        "the end of the run and its count:\n{log}",
    );

    // Every device reached says so, with what it had.
    for d in &result.devices {
        assert!(
            log.contains(&format!("reached as {}", d.hostname)),
            "{} missing:\n{log}",
            d.hostname
        );
    }
    assert!(log.contains("CDP gave"), "per-protocol counts:\n{log}");

    // Followed, and declined with the reason — the part that was missing.
    assert!(log.contains("following SW2 at"), "{log}");
    assert!(
        log.contains("not following AP-FLOOR2 — an access point is not a kind this run logs into"),
        "the access point, and why:\n{log}",
    );
    assert!(
        log.contains("outside the subnet limit"),
        "the switch beyond the limit, and why:\n{log}"
    );
    assert!(
        log.contains("already reached"),
        "the loop back to SW1, and why:\n{log}"
    );

    assert!(
        !log.contains("correct-horse"),
        "the password reached the log:\n{log}"
    );
}

/// A Junos is identified from `show version`, asked its own
/// questions and none of Cisco's, and what it answers is read — the fake
/// refuses every other spelling the way Junos does.
#[tokio::test]
async fn a_junos_answering_in_its_own_dialect_is_read() {
    let net = Network::on(&["127.0.0.2"], &[]).await;
    let port = net.port;
    net.start(
        "127.0.0.2",
        FakeSwitch {
            port: 0,
            flavour: Flavour::Junos,
            // The prompt Junos draws is `user@host>`; the fake ends every
            // prompt in `#`, and the part that matters is the `@`.
            hostname: "admin@LAB-JUNOS-1".into(),
            cdp: String::new(),
            lldp: String::new(),
            loopback: "10.255.0.7".into(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);
    let result = crawl(
        "127.0.0.2",
        creds(),
        options(port),
        store,
        tx,
        CancellationToken::new(),
    )
    .await;
    assert_eq!(result.failures.len(), 0, "{:?}", result.failures);
    assert_eq!(result.devices.len(), 1, "{:?}", result.devices);
    let j = &result.devices[0];
    assert_eq!(j.hostname, "LAB-JUNOS-1", "the host after the @");
    assert_eq!(j.platform.as_deref(), Some("ex4300-48t"));
    assert_eq!(j.class, DeviceClass::Switch);
    assert_eq!(
        j.serial.as_deref(),
        Some("PE3717190123"),
        "from show chassis hardware"
    );
    assert!(
        j.addresses.iter().any(|a| a.ip == "10.255.0.7"),
        "from show interfaces terse: {:?}",
        j.addresses
    );
    assert_eq!(
        j.port_channels
            .iter()
            .map(|p| (p.name.as_str(), p.members.clone()))
            .collect::<Vec<_>>(),
        [("ae0", vec!["ge-0/0/10".to_string()])]
    );
    let seen: Vec<&str> = result
        .not_visited
        .iter()
        .map(|n| n.short_name.as_str())
        .collect();
    assert!(seen.contains(&"leaf1"), "the LLDP table was read: {seen:?}");
    assert!(
        j.attached
            .iter()
            .any(|a| a.mac == "005056aabbcc" && a.address.as_deref() == Some("10.9.9.9")),
        "the switching table and the ARP table met: {:?}",
        j.attached
    );
}

/// A Cumulus switch answers every Cisco spelling with bash's
/// `command not found`; the crawl must not take that for an identity, must
/// find the platform at `net show system`, and must then read it the
/// platform's own way.
#[tokio::test]
async fn a_cumulus_switch_in_a_bash_shell_is_identified_and_read() {
    let net = Network::on(&["127.0.0.2"], &[]).await;
    let port = net.port;
    net.start(
        "127.0.0.2",
        FakeSwitch {
            port: 0,
            flavour: Flavour::Cumulus,
            // `cumulus@LAB-CUMULUS-1:mgmt:~$` in life; the fake ends every
            // prompt in `#`, and what matters is the part after the `@`.
            hostname: "cumulus@LAB-CUMULUS-1:mgmt:~".into(),
            cdp: String::new(),
            lldp: String::new(),
            loopback: "10.255.0.21".into(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);
    let result = crawl(
        "127.0.0.2",
        creds(),
        options(port),
        store,
        tx,
        CancellationToken::new(),
    )
    .await;
    assert_eq!(result.failures.len(), 0, "{:?}", result.failures);
    assert_eq!(result.devices.len(), 1, "{:?}", result.devices);
    let c = &result.devices[0];
    assert_eq!(
        c.hostname, "LAB-CUMULUS-1",
        "the host after the @, before the :"
    );
    assert_eq!(c.platform.as_deref(), Some("MSN2010"));
    assert_eq!(c.class, DeviceClass::Switch);
    assert_eq!(c.serial.as_deref(), Some("MT0000EXAMPLE"));
    assert!(
        c.addresses.iter().any(|a| a.ip == "10.255.0.21"),
        "from ip addr: {:?}",
        c.addresses
    );
    assert!(
        !c.addresses.iter().any(|a| a.ip == "127.0.0.1"),
        "the loopback's own address is not one"
    );
    assert_eq!(
        c.port_channels
            .iter()
            .map(|p| (p.name.as_str(), p.members.len()))
            .collect::<Vec<_>>(),
        [("bond01", 2)]
    );
    let spine = result
        .not_visited
        .iter()
        .find(|n| n.short_name == "spine01")
        .expect("lldpctl was read");
    assert_eq!(
        spine.addresses.first().map(|a| a.ip.as_str()),
        Some("203.0.113.1"),
        "with the address a crawl goes on by"
    );
    assert!(
        c.attached
            .iter()
            .any(|a| a.mac == "005056aabbcc" && a.address.as_deref() == Some("10.9.9.9")),
        "fdb and neighbours met: {:?}",
        c.attached
    );
    // Once known for what it is, it is asked only its own questions.
    let asked = asked_of(port, "cumulus@LAB-CUMULUS-1:mgmt:~");
    for cisco in [
        "show vlan brief",
        "show interfaces status",
        "show interfaces trunk",
        "show spanning-tree",
        "show switch",
        "show ip route",
        "show cdp neighbors detail",
        "show ip policy",
    ] {
        assert!(
            !asked.contains(&cisco.to_string()),
            "a Cumulus was asked `{cisco}`: {asked:?}"
        );
    }
    assert!(
        asked.contains(&"net show system".to_string()) && asked.contains(&"lldpctl".to_string()),
        "{asked:?}"
    );
}

/// A UniFi switch answers SSH with a BusyBox shell whose prompt is its
/// name, its model code and its firmware, and which has none of a network
/// operating system's commands. It was taken for a Cisco that answered:
/// its refusal of `show version` became its model and its software, its
/// prompt its name, and the one device that could say what is on its ports
/// said nothing. It is known by `mca-cli-op info` and read with its own
/// four commands, none of which changes anything on it.
#[tokio::test]
async fn a_unifi_switch_in_its_busybox_shell_is_identified_and_read() {
    let net = Network::on(&["127.0.0.2"], &[]).await;
    let port = net.port;
    let prompt = "LAB-USW-US.7.6.11";
    net.start(
        "127.0.0.2",
        FakeSwitch {
            port: 0,
            flavour: Flavour::Unifi,
            hostname: prompt.into(),
            cdp: String::new(),
            lldp: String::new(),
            loopback: String::new(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);
    let result = crawl(
        "127.0.0.2",
        creds(),
        options(port),
        store,
        tx,
        CancellationToken::new(),
    )
    .await;
    assert_eq!(result.failures.len(), 0, "{:?}", result.failures);
    assert_eq!(result.devices.len(), 1, "{:?}", result.devices);
    let c = &result.devices[0];
    assert_eq!(
        c.hostname, "LAB-USW",
        "its own name, not its prompt with the model code and firmware"
    );
    assert_eq!(c.platform.as_deref(), Some("USW-Lite-8-PoE"));
    assert_eq!(c.class, DeviceClass::Switch);
    assert_eq!(c.version.as_deref(), Some("7.6.11.17272"));
    assert_eq!(c.serial.as_deref(), Some("025E000010A8"));
    assert_eq!(c.details.uptime_seconds, Some(1_817_665));
    assert_eq!(c.default_next_hop.as_deref(), Some("192.0.2.1"));
    assert_eq!(
        c.addresses
            .iter()
            .map(|a| (a.ip.as_str(), a.interface.as_deref(), a.is_management))
            .collect::<Vec<_>>(),
        [("127.0.0.2", Some("eth0"), true)]
    );
    for said in [&c.platform, &c.version, &c.serial] {
        assert!(
            !said.as_deref().unwrap_or("").contains("not found"),
            "a refusal is not what a device is: {said:?}"
        );
    }

    // Each neighbour once: its name from one reply, its port and address
    // from the other.
    let neighbour = |name: &str| {
        let found: Vec<_> = c
            .neighbors
            .iter()
            .filter(|n| n.short_name == name)
            .collect();
        assert_eq!(found.len(), 1, "{name}: {:?}", c.neighbors);
        found[0]
    };
    assert_eq!(c.neighbors.len(), 3, "{:?}", c.neighbors);
    let dist = neighbour("DIST-SW");
    assert_eq!(dist.local_interface.as_deref(), Some("Port 4"));
    assert_eq!(
        dist.remote_interface.as_deref(),
        Some("Gi0/1"),
        "its port, not the description somebody gave that port"
    );
    assert_eq!(dist.addresses[0].ip, "192.0.2.7");
    assert_eq!(dist.chassis_id.as_deref(), Some("02:5e:00:20:00:80"));
    let ap = neighbour("AP-LOBBY");
    assert_eq!(ap.local_interface.as_deref(), Some("Port 3"));
    assert_eq!(
        ap.remote_interface.as_deref(),
        Some("eth0"),
        "a port id that is a MAC says less than the port's description"
    );
    assert_eq!(ap.addresses[0].ip, "192.0.2.22");
    // The firewall advertised no address. The switch saw its MAC with one
    // in each VLAN; the one inside the crawl's limit is where it is.
    let fw = neighbour("CORE-FW");
    assert_eq!(fw.local_interface.as_deref(), Some("Port 8"));
    assert_eq!(fw.remote_interface.as_deref(), Some("lan2"));
    assert_eq!(fw.addresses[0].ip, "127.0.0.9");
    // From the switch's forwarding table, which lists the address each MAC
    // was seen using: it has no ARP table, and does not say it had.
    assert_eq!(fw.address_source.as_deref(), Some("mac_table"));
    assert!(
        fw.addresses.iter().any(|a| a.ip == "198.51.100.1"),
        "and the other beside it: {:?}",
        fw.addresses
    );

    // What is plugged into a port with no neighbour on it is attached
    // here; what was learned on an uplink is behind somebody else.
    assert_eq!(
        c.attached
            .iter()
            .map(|a| (a.mac.as_str(), a.port.as_str(), a.address.as_deref()))
            .collect::<Vec<_>>(),
        [("025e0050000c", "Port 1", Some("192.0.2.50"))],
    );

    // Asked its own questions and nobody else's.
    let asked = asked_of(port, prompt);
    for own in [
        "mca-cli-op info",
        "mca-dump",
        "swctrl lldp show",
        "swctrl mac show",
    ] {
        assert_eq!(
            asked.iter().filter(|a| *a == own).count(),
            1,
            "`{own}` once: {asked:?}"
        );
    }
    for other in asked.iter().filter(|a| {
        ["show ", "display ", "get ", "net ", "nv ", "/"]
            .iter()
            .any(|p| a.starts_with(p))
    }) {
        assert_eq!(
            other, "show version",
            "the one question that found a shell: {asked:?}"
        );
    }
}

/// A crawl of a UniFi switch read its neighbours and its MAC table and
/// none of its ports: no port list, no VLANs and no spanning tree, all of
/// which the switch states in the reply already read and in the port and
/// VLAN lines of its configuration. They are read into the same lists a
/// Cisco switch's are, the configuration only when the run wants VLANs.
#[tokio::test]
async fn a_unifi_switch_s_ports_vlans_and_spanning_tree_are_read() {
    let prompt = "LAB-USW-US.7.6.11";
    let config = "grep -e ^switch.port. -e ^switch.vlan. /tmp/system.cfg";
    let crawl_it = |details: corelens_discover::crawl::DetailOptions| async move {
        let net = Network::on(&["127.0.0.2"], &[]).await;
        let port = net.port;
        net.start(
            "127.0.0.2",
            FakeSwitch {
                port: 0,
                flavour: Flavour::Unifi,
                hostname: prompt.into(),
                cdp: String::new(),
                lldp: String::new(),
                loopback: String::new(),
                arp: String::new(),
                macs: String::new(),
            },
        )
        .await;
        let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
        let (tx, _rx) = mpsc::channel(256);
        let result = crawl(
            "127.0.0.2",
            creds(),
            CrawlOptions {
                details,
                ..options(port)
            },
            store,
            tx,
            CancellationToken::new(),
        )
        .await;
        assert_eq!(result.devices.len(), 1, "{:?}", result.failures);
        (result.devices[0].details.clone(), asked_of(port, prompt))
    };

    let (d, asked) = crawl_it(Default::default()).await;
    assert_eq!(
        d.ports
            .iter()
            .map(|p| (
                p.port.as_str(),
                p.description.as_str(),
                p.status.as_str(),
                p.vlan.as_str(),
                p.duplex.as_str(),
                p.speed.as_str(),
                p.media.as_str()
            ))
            .collect::<Vec<_>>(),
        [
            (
                "Port 1",
                "Front desk",
                "connected",
                "trunk",
                "half",
                "100",
                "GE"
            ),
            // Its own number is no name, and a port that is down has no speed.
            ("Port 2", "", "notconnect", "trunk", "", "", "GE"),
            (
                "Port 4",
                "To distribution",
                "connected",
                "trunk",
                "full",
                "1000",
                "GE"
            ),
            ("Port 8", "", "connected", "trunk", "full", "1000", "GE"),
        ]
    );
    assert_eq!(
        d.port_vlans
            .iter()
            .map(|p| (
                p.port.as_str(),
                p.mode.as_str(),
                p.vlan,
                p.trunk_vlans.as_slice()
            ))
            .collect::<Vec<_>>(),
        [
            ("Port 1", "trunk", Some(30), &[1u16, 14, 30][..]),
            ("Port 2", "trunk", Some(1), &[1, 14, 30][..]),
            ("Port 4", "trunk", Some(1), &[1, 14, 30][..]),
            ("Port 8", "trunk", Some(1), &[1, 14, 30][..]),
        ]
    );
    assert_eq!(
        d.vlans.iter().map(|v| v.id).collect::<Vec<_>>(),
        [1, 14, 30]
    );
    assert_eq!(d.spanning_tree.len(), 1, "{:?}", d.spanning_tree);
    let tree = &d.spanning_tree[0];
    assert!(tree.is_root, "the root's MAC is its own: {tree:?}");
    assert_eq!(tree.root_bridge.as_deref(), Some("02:5e:00:00:10:a8"));
    assert_eq!(tree.bridge_address.as_deref(), Some("02:5e:00:00:10:a8"));
    assert_eq!(tree.root_priority, Some(32768));
    assert_eq!(tree.root_port, None);
    assert_eq!(
        tree.ports
            .iter()
            .map(|p| (p.port.as_str(), p.role.as_str(), p.state.as_str(), p.cost))
            .collect::<Vec<_>>(),
        [
            ("Port 1", "Desg", "FWD", Some(200_000)),
            ("Port 4", "Desg", "FWD", Some(20_000)),
            ("Port 8", "Desg", "FWD", Some(20_000)),
        ],
        "a port with no link takes no part and is no blocked port"
    );
    assert!(!tree.ports.iter().any(|p| p.is_blocked()));
    assert_eq!(
        asked.iter().filter(|a| *a == config).count(),
        1,
        "{asked:?}"
    );
    assert!(
        !asked.iter().any(|a| a.starts_with("swctrl poe")),
        "nothing is kept of a port's power, so it is not asked: {asked:?}"
    );

    // A run that wants neither is asked for neither.
    let (d, asked) = crawl_it(corelens_discover::crawl::DetailOptions {
        vlans: false,
        spanning_tree: false,
        ..Default::default()
    })
    .await;
    assert!(d.ports.is_empty() && d.port_vlans.is_empty() && d.vlans.is_empty());
    assert!(d.spanning_tree.is_empty());
    assert!(!asked.iter().any(|a| a == config), "{asked:?}");
}

/// Filling a drawn link in from its devices asked a UniFi switch for no
/// neighbour and no MAC table, and for two interface listings its shell
/// has not got. It is asked what a crawl asks it: the two replies that
/// hold its neighbours, read as one list, and its MAC table.
#[tokio::test]
async fn a_unifi_switch_says_who_is_on_its_ports_when_a_drawn_link_is_checked() {
    let net = Network::on(&["127.0.0.2"], &[]).await;
    let port = net.port;
    let prompt = "LAB-USW-US.7.6.11";
    net.start(
        "127.0.0.2",
        FakeSwitch {
            port: 0,
            flavour: Flavour::Unifi,
            hostname: prompt.into(),
            cdp: String::new(),
            lldp: String::new(),
            loopback: String::new(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let mut device = corelens_discover::ssh::Device::connect(
        "127.0.0.2",
        &creds(),
        options(port).ssh,
        store,
        None,
    )
    .await
    .expect("the switch takes the login");
    let links = corelens_discover::devicelinks::read(&mut device).await;
    device.close().await;

    assert_eq!(links.hostname, "LAB-USW", "its name, not its prompt");
    assert_eq!(links.family, "UniFi switch");
    assert_eq!(links.serials, ["025E000010A8"]);
    assert_eq!(
        links
            .neighbors
            .iter()
            .map(|n| (
                n.short_name.as_str(),
                n.local_interface.as_deref(),
                n.remote_interface.as_deref(),
                n.address()
            ))
            .collect::<Vec<_>>(),
        [
            ("AP-LOBBY", Some("Port 3"), Some("eth0"), Some("192.0.2.22")),
            ("DIST-SW", Some("Port 4"), Some("Gi0/1"), Some("192.0.2.7")),
            ("CORE-FW", Some("Port 8"), Some("lan2"), None),
        ],
        "each neighbour once, its name from one reply and its port and address from the other"
    );
    assert_eq!(links.macs.len(), 6, "{:?}", links.macs);
    assert!(
        links
            .macs
            .iter()
            .any(|m| m.mac == "025e0050000c" && m.port == "Port 1"),
        "{:?}",
        links.macs
    );
    assert_eq!(
        links
            .ports
            .iter()
            .map(|p| (p.port.as_str(), p.media.as_str(), p.speed.as_str()))
            .collect::<Vec<_>>(),
        [
            ("Port 1", "GE", "100"),
            ("Port 2", "GE", ""),
            ("Port 4", "GE", "1000"),
            ("Port 8", "GE", "1000"),
        ]
    );
    assert!(links.own.is_empty());
    // One refusal found the shell; after it, only what the switch answers.
    assert_eq!(
        links.commands,
        [
            "show version",
            "mca-cli-op info",
            "mca-dump",
            "swctrl lldp show",
            "swctrl mac show",
        ]
    );
    let asked = asked_of(port, prompt);
    assert!(
        !asked.iter().any(|a| a.starts_with("show interface")),
        "{asked:?}"
    );
}

/// A UniFi switch's replies name a neighbour, its port and its address
/// and nothing of what it is, so a neighbour only it gave an address for
/// was a plain box nobody logged in to, even where another switch had
/// heard the same chassis say it is a switch and had no address for it.
/// The two reports are of one box: it is what the one says, at the
/// address the other gives, whichever device was read first. What nothing
/// else describes stays unknown, whatever it is called.
#[tokio::test]
async fn a_neighbour_a_unifi_switch_cannot_class_is_what_another_report_says_it_is() {
    for unifi_first in [true, false] {
        let net = Network::on(&["127.0.0.2", "127.0.0.43", "127.0.0.44"], &[]).await;
        let port = net.port;
        net.start(
            "127.0.0.2",
            FakeSwitch {
                port: 0,
                flavour: Flavour::Unifi,
                hostname: "LAB-USW-US.7.6.11".into(),
                cdp: String::new(),
                lldp: "127.0.0.44".into(),
                loopback: String::new(),
                arp: String::new(),
                macs: String::new(),
            },
        )
        .await;
        // It hears the same chassis, which says what it is and advertises
        // no address; no ARP table has its MAC.
        net.start(
            "127.0.0.43",
            FakeSwitch {
                port: 0,
                flavour: Flavour::Cisco,
                hostname: "ARP-HEARER".into(),
                cdp: String::new(),
                lldp: format!(
                    "{}Total entries displayed: 1\r\n",
                    lldp_without_address("Gi1/0/9", "DIST-SW", "025e.0020.0080", "025e.0020.0082"),
                ),
                loopback: "10.255.0.43".into(),
                arp: String::new(),
                macs: String::new(),
            },
        )
        .await;
        net.start(
            "127.0.0.44",
            FakeSwitch {
                port: 0,
                flavour: Flavour::Cisco,
                hostname: "ARP-DIST".into(),
                cdp: String::new(),
                lldp: String::new(),
                loopback: "10.255.0.44".into(),
                arp: String::new(),
                macs: String::new(),
            },
        )
        .await;
        let seeds = if unifi_first {
            ["127.0.0.2".to_string(), "127.0.0.43".to_string()]
        } else {
            ["127.0.0.43".to_string(), "127.0.0.2".to_string()]
        };
        let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
        let (tx, _rx) = mpsc::channel(4096);
        let result = corelens_discover::crawl::crawl_from(
            &seeds,
            creds(),
            CrawlOptions {
                // One at a time, so the order read is the order given.
                concurrency: 1,
                ..options(port)
            },
            store,
            tx,
            CancellationToken::new(),
        )
        .await;
        let order = if unifi_first {
            "the UniFi switch read first"
        } else {
            "the UniFi switch read last"
        };

        let hearer = device(&result, "ARP-HEARER");
        let said = hearer.neighbors[0].class;
        assert!(said.is_infrastructure(), "{said:?}");
        let unifi = device(&result, "LAB-USW");
        let class_of = |name: &str| {
            unifi
                .neighbors
                .iter()
                .find(|n| n.short_name == name)
                .unwrap_or_else(|| panic!("{name}: {:?}", unifi.neighbors))
                .class
        };
        assert_eq!(class_of("DIST-SW"), said, "{order}");
        assert!(
            result.devices.iter().any(|d| d.address == "127.0.0.44"),
            "{order}: logged in to at the address the UniFi switch gave: {:?} {:?}",
            result
                .devices
                .iter()
                .map(|d| &d.address)
                .collect::<Vec<_>>(),
            result.failures,
        );
        // Nothing else describes these two, and a name is no description.
        assert_eq!(class_of("AP-LOBBY"), DeviceClass::Unknown, "{order}");
        assert_eq!(class_of("CORE-FW"), DeviceClass::Unknown, "{order}");
        assert!(result.failures.is_empty(), "{order}: {:?}", result.failures);
    }
}

/// A device that refuses every version spelling has said nothing about
/// what it is. The first refusal was kept as its banner, so a box with a
/// BusyBox shell was a model called `-sh: show: not found` running software
/// of the same name. It is reached, under the name in its prompt, and what
/// it is stays unknown.
#[tokio::test]
async fn a_device_that_refuses_every_version_command_has_no_model_or_software() {
    let net = Network::on(&["127.0.0.2"], &[]).await;
    let port = net.port;
    net.start(
        "127.0.0.2",
        FakeSwitch {
            port: 0,
            flavour: Flavour::BusyBox,
            hostname: "LAB-BOX".into(),
            cdp: String::new(),
            lldp: String::new(),
            loopback: String::new(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);
    let result = crawl(
        "127.0.0.2",
        creds(),
        options(port),
        store,
        tx,
        CancellationToken::new(),
    )
    .await;
    assert_eq!(result.failures.len(), 0, "{:?}", result.failures);
    assert_eq!(result.devices.len(), 1, "{:?}", result.devices);
    let c = &result.devices[0];
    assert_eq!(c.hostname, "LAB-BOX");
    assert_eq!(c.platform, None);
    assert_eq!(c.version, None);
    assert_eq!(c.serial, None);
    assert_eq!(c.class, DeviceClass::Unknown);
    assert!(c.neighbors.is_empty() && c.attached.is_empty());
    assert_eq!(
        c.addresses
            .iter()
            .map(|a| a.ip.as_str())
            .collect::<Vec<_>>(),
        ["127.0.0.2"],
        "the address that answered is still a fact"
    );
    // A shell is asked the version spellings a shell runs, not every
    // network operating system's.
    let asked = asked_of(port, "LAB-BOX");
    for spelling in ["mca-cli-op info", "net show system", "nv show system"] {
        assert!(asked.contains(&spelling.to_string()), "{asked:?}");
    }
    for spelling in ["display version", "show sysinfo", "/system resource print"] {
        assert!(!asked.contains(&spelling.to_string()), "{asked:?}");
    }
}

/// A host with a Unix shell that is no platform read through one is asked
/// its version, in the spellings a shell runs, and nothing after: not the
/// neighbour, table and routing commands of a network operating system,
/// every one of which it would refuse.
#[tokio::test]
async fn an_unrecognised_shell_is_asked_nothing_after_its_version() {
    let net = Network::on(&["127.0.0.2"], &[]).await;
    let port = net.port;
    net.start(
        "127.0.0.2",
        FakeSwitch {
            port: 0,
            flavour: Flavour::BusyBox,
            hostname: "LAB-HOST".into(),
            cdp: String::new(),
            lldp: String::new(),
            loopback: String::new(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);
    let result = crawl(
        "127.0.0.2",
        creds(),
        options(port),
        store,
        tx,
        CancellationToken::new(),
    )
    .await;
    assert_eq!(result.failures.len(), 0, "{:?}", result.failures);
    assert_eq!(result.devices.len(), 1, "{:?}", result.devices);
    assert_eq!(result.devices[0].hostname, "LAB-HOST");
    let asked = asked_of(port, "LAB-HOST");
    let version_spellings = [
        "show version",
        "mca-cli-op info",
        "net show system",
        "nv show system",
    ];
    let after: Vec<&String> = asked
        .iter()
        .filter(|c| {
            !version_spellings.contains(&c.as_str())
                && ["show ", "get ", "display ", "ip ", "net ", "nv "]
                    .iter()
                    .any(|start| c.starts_with(start))
        })
        .collect();
    assert!(after.is_empty(), "asked after its version: {after:?}");
}

/// An SN2010 on Cumulus 5. NCLU is gone,
/// so `net show system` is refused like every Cisco spelling; the crawl must
/// find it at `nv show system`, name it from NVUE's platform and version,
/// read the JSON where it reads and the captured table where it does not,
/// and ask none of Cumulus 4's or Cisco's questions after it knows.
#[tokio::test]
async fn a_cumulus_5_switch_is_identified_and_read_through_nvue() {
    let net = Network::on(&["127.0.0.2"], &[]).await;
    let port = net.port;
    net.start(
        "127.0.0.2",
        FakeSwitch {
            port: 0,
            flavour: Flavour::Cumulus5,
            hostname: "netops@leaf-b02:mgmt:~".into(),
            cdp: String::new(),
            lldp: String::new(),
            loopback: String::new(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);
    let mut o = options(port);
    o.details = corelens_discover::crawl::DetailOptions {
        routes: true,
        spanning_tree: true,
        vlans: true,
        vrfs: true,
        overlay: true,
    };
    // Discover everything: its private neighbour and its gateway are
    // followed beyond the subnet named; nothing answers there in this test,
    // so they fail and are the only failures.
    o.filter.follow_anywhere = true;
    let result = crawl("127.0.0.2", creds(), o, store, tx, CancellationToken::new()).await;
    let mut failed: Vec<&str> = result.failures.iter().map(|f| f.address.as_str()).collect();
    failed.sort();
    assert_eq!(
        failed,
        ["10.66.250.1", "10.77.0.7"],
        "{:?}",
        result.failures
    );
    assert_eq!(result.devices.len(), 1, "{:?}", result.devices);
    let c = &result.devices[0];
    assert_eq!(c.hostname, "leaf-b02");
    assert_eq!(
        c.platform.as_deref(),
        Some("MSN2010"),
        "from nv show platform"
    );
    assert_eq!(c.serial.as_deref(), Some("MT0000EXMP"));
    assert_eq!(
        c.version.as_deref(),
        Some("5.18.0"),
        "from nv show system version"
    );
    assert_eq!(c.class, DeviceClass::Switch);
    // The JSON's addresses; VRR's shared one is not this box's.
    assert!(
        c.addresses.iter().any(|a| a.ip == "10.66.250.3"),
        "{:?}",
        c.addresses
    );
    assert!(
        !c.addresses.iter().any(|a| a.ip == "10.66.110.1"),
        "{:?}",
        c.addresses
    );
    assert_eq!(
        c.port_channels
            .iter()
            .map(|p| (p.name.as_str(), p.members.clone()))
            .collect::<Vec<_>>(),
        [("bond1", vec!["swp49".to_string(), "swp50".to_string()])],
        "{:?}",
        asked_of(port, "netops@leaf-b02:mgmt:~")
    );
    // The LLDP view refused JSON; its table was read, CDP included.
    let cx = result
        .not_visited
        .iter()
        .find(|n| n.short_name == "cx-1")
        .expect("the 6200 was seen");
    assert_eq!(
        cx.addresses.first().map(|a| a.ip.as_str()),
        Some("198.51.100.4")
    );
    assert!(
        result.not_visited.iter().any(|n| n.short_name == "wlc-a1"),
        "heard over CDP: {:?}",
        result
            .not_visited
            .iter()
            .map(|n| &n.short_name)
            .collect::<Vec<_>>()
    );
    assert_eq!(c.default_next_hop.as_deref(), Some("10.66.250.1"));
    let d = &c.details;
    assert!(
        d.routes
            .iter()
            .any(|r| r.prefix == "0.0.0.0/0" && r.next_hops == ["10.66.250.1"]),
        "{:?}",
        d.routes
    );
    assert!(
        d.routes.iter().any(|r| r.prefix == "fe80::/64"),
        "the IPv6 table fell back to the captured one: {:?}",
        d.routes
    );
    assert_eq!(d.vrf_routes.keys().collect::<Vec<_>>(), ["mgmt"]);
    assert_eq!(
        d.vlans.len(),
        23,
        "the captured VLAN table, after the JSON did not read"
    );
    assert!(d
        .port_vlans
        .iter()
        .any(|p| p.port == "bond1" && p.mode == "trunk" && p.trunk_vlans.contains(&250)));
    assert_eq!(d.spanning_tree.len(), 1);
    assert!(
        d.spanning_tree[0].is_root
            && d.spanning_tree[0]
                .ports
                .iter()
                .any(|p| p.port == "peerlink" && p.state == "FWD")
    );
    assert!(d.overlay.is_none(), "VXLAN is off");
    assert!(
        c.attached
            .iter()
            .any(|a| a.mac == "005056aabbcc" && a.address.as_deref() == Some("10.66.110.50")),
        "fdb and neighbours met: {:?}",
        c.attached
    );
    let asked = asked_of(port, "netops@leaf-b02:mgmt:~");
    for never in [
        "show vlan brief",
        "show spanning-tree",
        "show ip route",
        "show cdp neighbors detail",
        "show vrf",
        "net show route",
        "lldpctl",
    ] {
        assert!(
            !asked.contains(&never.to_string()),
            "a Cumulus 5 was asked `{never}`: {asked:?}"
        );
    }
    assert!(
        !asked.iter().any(|a| a.starts_with("sudo")),
        "never sudo: {asked:?}"
    );
}

/// An Aruba CX 6200 on 10.18. The login prints
/// HPE's legend, `Last login` and the login count before the prompt; the
/// banner says `AOS-CX`, not `ArubaOS-CX`; and the switch is then read with
/// what the collector reads it with — `show interface` for addresses and
/// LAGs, `show arp all-vrfs`, every VRF's routes, `show vlan` — and asked
/// none of Cisco's spellings.
#[tokio::test]
async fn an_aruba_cx_6200_is_logged_into_past_its_banner_and_read_the_collectors_way() {
    let net = Network::on(&["127.0.0.2"], &[]).await;
    let port = net.port;
    net.start(
        "127.0.0.2",
        FakeSwitch {
            port: 0,
            flavour: Flavour::ArubaCx,
            hostname: "cx-1".into(),
            cdp: String::new(),
            lldp: String::new(),
            loopback: String::new(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);
    let mut o = options(port);
    o.details = corelens_discover::crawl::DetailOptions {
        routes: true,
        vlans: true,
        vrfs: true,
        ..Default::default()
    };
    // Discover everything: its private neighbours are followed beyond the
    // subnet named; nothing answers there in this test, so they are the
    // only failures.
    o.filter.follow_anywhere = true;
    let result = crawl("127.0.0.2", creds(), o, store, tx, CancellationToken::new()).await;
    let mut failed: Vec<&str> = result.failures.iter().map(|f| f.address.as_str()).collect();
    failed.sort();
    assert_eq!(
        failed,
        ["10.252.15.17", "10.252.15.18", "172.25.0.189"],
        "{:?}",
        result.failures
    );
    assert_eq!(result.devices.len(), 1, "{:?}", result.devices);
    let cx = &result.devices[0];
    assert_eq!(cx.hostname, "cx-1");
    assert_eq!(
        cx.platform.as_deref(),
        Some("JL727A 6200F 48G CL4 4SFP+370W Swch")
    );
    assert_eq!(cx.serial.as_deref(), Some("XX00EXAMPLE"));
    assert_eq!(cx.class, DeviceClass::Switch);
    assert!(
        cx.addresses.iter().any(|a| a.ip == "10.1.2.1"),
        "from show interface: {:?}",
        cx.addresses
    );
    assert_eq!(
        cx.port_channels
            .iter()
            .map(|p| (p.name.as_str(), p.members.len()))
            .collect::<Vec<_>>(),
        [("lag1", 2)]
    );
    assert_eq!(cx.default_next_hop.as_deref(), Some("172.25.0.189"));
    assert!(cx
        .details
        .routes
        .iter()
        .any(|r| r.prefix == "0.0.0.0/0" && r.next_hops.len() == 2));
    assert_eq!(cx.details.vlans.first().map(|v| v.id), Some(1));
    assert!(cx
        .details
        .port_vlans
        .iter()
        .any(|p| p.port == "lag1" && p.vlan == Some(666)));
    assert!(!result.not_visited.is_empty(), "the LLDP table was read");
    let asked = asked_of(port, "cx-1");
    for cisco in [
        "show etherchannel summary",
        "show cdp neighbors detail",
        "show interfaces status",
        "show vlan brief",
        "show ip interface brief",
        "show ip route",
    ] {
        assert!(
            !asked.contains(&cisco.to_string()),
            "a CX was asked `{cisco}`: {asked:?}"
        );
    }
    assert!(
        asked.contains(&"show arp all-vrfs".to_string()),
        "{asked:?}"
    );
}

/// A FortiGate on 7.6 is read the way the collector reads it in a
/// lab — its 7.6 interface list, and its routing table with
/// each route's interface, which the classic crawler never asked for.
#[tokio::test]
async fn a_fortigate_on_7_6_gives_its_routing_table_to_the_classic_crawler() {
    let net = Network::on(&["127.0.0.2"], &[]).await;
    let port = net.port;
    net.start(
        "127.0.0.2",
        FakeSwitch {
            port: 0,
            flavour: Flavour::FortiGate76,
            hostname: "LAB-FGT".into(),
            cdp: String::new(),
            lldp: String::new(),
            loopback: String::new(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);
    let mut o = options(port);
    o.details = corelens_discover::crawl::DetailOptions {
        routes: true,
        ..Default::default()
    };
    let result = crawl("127.0.0.2", creds(), o, store, tx, CancellationToken::new()).await;
    assert_eq!(result.failures.len(), 0, "{:?}", result.failures);
    let fgt = &result.devices[0];
    assert_eq!(fgt.platform.as_deref(), Some("FortiGate-60F"));
    assert_eq!(fgt.serial.as_deref(), Some("FGTFAKE0000001"));
    assert!(
        fgt.addresses.iter().any(|a| a.ip == "198.51.100.1"),
        "vlan20, a logical interface: {:?}",
        fgt.addresses
    );
    let routes = &fgt.details.routes;
    let default = routes
        .iter()
        .find(|r| r.prefix == "0.0.0.0/0")
        .expect("the default route");
    assert_eq!(default.next_hops, ["203.0.113.1", "198.51.100.1"]);
    assert_eq!(default.interface.as_deref(), Some("wan2"));
    assert!(routes
        .iter()
        .any(|r| r.prefix == "172.16.1.0/24" && r.interface.as_deref() == Some("internal")));
    assert_eq!(fgt.default_next_hop.as_deref(), Some("203.0.113.1"));
    assert!(asked_of(port, "LAB-FGT").contains(&"get router info routing-table all".to_string()));
}

#[tokio::test]
async fn a_dell_answering_in_its_own_dialect_is_still_read() {
    // Every Cisco question this device is asked comes back as an
    // error: no CDP, and no `show lldp neighbors detail`. Without the Dell arm
    // the crawl logs in successfully and learns nothing — a device on the
    // diagram with no links, which is the failure this test exists to catch.
    let net = Network::on(&["127.0.0.2"], &[]).await;
    let port = net.port;
    net.start(
        "127.0.0.2",
        FakeSwitch {
            port: 0,
            flavour: Flavour::DellOs10,
            hostname: "LAB-DELL-1".into(),
            cdp: String::new(),
            lldp: String::new(),
            loopback: "10.255.0.9".into(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;

    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);
    let result = crawl(
        "127.0.0.2",
        creds(),
        options(port),
        store,
        tx,
        CancellationToken::new(),
    )
    .await;

    assert_eq!(result.failures.len(), 0, "{:?}", result.failures);
    assert_eq!(result.devices.len(), 1, "{:?}", result.devices);
    let dell = &result.devices[0];
    assert_eq!(dell.hostname, "LAB-DELL-1");
    assert_eq!(dell.class, DeviceClass::Switch, "S5248F-ON is a switch");

    // The neighbour came out of the four-column table, which means the crawl
    // noticed the platform and asked the Dell question.
    let seen: Vec<&str> = result
        .not_visited
        .iter()
        .map(|n| n.short_name.as_str())
        .collect();
    assert!(
        seen.contains(&"SW1"),
        "the OS10 LLDP table was not read: {seen:?}"
    );
    let sw1 = result
        .not_visited
        .iter()
        .find(|n| n.short_name == "SW1")
        .expect("SW1");
    assert_eq!(sw1.local_interface.as_deref(), Some("ethernet1/1/2"));
    assert_eq!(
        sw1.remote_interface.as_deref(),
        Some("GigabitEthernet1/0/24"),
        "a remote port id is read by column, not by splitting on spaces",
    );
}

/// A ticked subnet is swept for the login port, and a device no
/// neighbour names is logged into and identified as well. Unticked, the same
/// crawl reaches only the seed.
#[tokio::test]
async fn a_ticked_subnet_reaches_a_device_no_neighbour_names() {
    // The rest of the /29 is held too: it must refuse, whatever else runs here.
    let net = Network::on(
        &["127.0.0.66", "127.0.0.69"],
        &["127.0.0.65", "127.0.0.67", "127.0.0.68", "127.0.0.70"],
    )
    .await;
    let port = net.port;
    for (addr, name) in [("127.0.0.66", "SEED-SW"), ("127.0.0.69", "LONE-RTR")] {
        net.start(
            addr,
            FakeSwitch {
                port: 0,
                flavour: Flavour::Cisco,
                hostname: name.into(),
                cdp: String::new(),
                lldp: String::new(),
                loopback: String::new(),
                arp: String::new(),
                macs: String::new(),
            },
        )
        .await;
    }
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));

    let (tx, _rx) = mpsc::channel(256);
    let without = crawl(
        "127.0.0.66",
        creds(),
        options(port),
        Arc::clone(&store),
        tx,
        CancellationToken::new(),
    )
    .await;
    assert_eq!(
        without
            .devices
            .iter()
            .map(|d| d.hostname.as_str())
            .collect::<Vec<_>>(),
        ["SEED-SW"]
    );

    let (tx, mut rx) = mpsc::channel(4096);
    let mut o = options(port);
    o.scan_subnets =
        corelens_discover::subnetscan::parse_scan_subnets(&["127.0.0.64/29".into()]).unwrap();
    let with = crawl(
        "127.0.0.66",
        creds(),
        o,
        store,
        tx,
        CancellationToken::new(),
    )
    .await;
    let mut names: Vec<&str> = with.devices.iter().map(|d| d.hostname.as_str()).collect();
    names.sort();
    assert_eq!(names, ["LONE-RTR", "SEED-SW"], "{:?}", with.failures);
    assert!(with.failures.is_empty(), "{:?}", with.failures);
    let mut scanned = None;
    while let Ok(e) = rx.try_recv() {
        if let corelens_discover::crawl::CrawlEvent::Scanned {
            subnet,
            tried,
            answered,
        } = e
        {
            scanned = Some((subnet, tried, answered));
        }
    }
    assert_eq!(scanned, Some(("127.0.0.64/29".to_string(), 6, 2)));
}

/// An LLDP entry as a Catalyst prints it for a neighbour that advertises
/// no management address: its chassis MAC and the MAC its frames came from.
fn lldp_without_address(local: &str, name: &str, chassis: &str, peer: &str) -> String {
    format!(
        "------------------------------------------------\r\n\
         Local Intf: {local}\r\n\
         Chassis id: {chassis}\r\n\
         Port id: 610\r\n\
         Port Description: xe-0/1/0\r\n\
         System Name: {name}\r\n\r\n\
         System Description:\r\n\
         Juniper Networks, Inc. ex2300-48t Ethernet Switch, kernel JUNOS 18.1R3.3\r\n\r\n\
         Time remaining: 101 seconds\r\n\
         System Capabilities: B,R\r\n\
         Enabled Capabilities: B,R\r\n\
         Management Addresses - not advertised\r\n\
         Vlan ID: - not advertised\r\n\r\n\
         Peer Source MAC: {peer}\r\n\r\n"
    )
}

/// An access point's LLDP entry: its default name, its MAC and its address.
fn lldp_access_point(local: &str, chassis: &str, address: &str) -> String {
    format!(
        "------------------------------------------------\r\n\
         Local Intf: {local}\r\n\
         Chassis id: {chassis}\r\n\
         Port id: eth1\r\n\
         System Name: ap-01\r\n\r\n\
         System Description:\r\n\
         Wireless access point\r\n\r\n\
         Time remaining: 101 seconds\r\n\
         System Capabilities: B,W\r\n\
         Enabled Capabilities: W\r\n\
         Management Addresses:\r\n    IP: {address}\r\n\r\n"
    )
}

/// A neighbour that advertises no address of its own, where the switch
/// that hears it has no ARP entry for it: another switch's ARP table has
/// its chassis MAC, on two VLANs. The address inside the crawl's limit is
/// taken, the other kept beside it, both marked as from ARP, and the
/// neighbour is crawled there. A neighbour whose chassis MAC is in no ARP
/// table is found by the MAC its frames came from. And three access points
/// left with one default name are three devices, not one.
#[tokio::test]
async fn a_neighbour_with_no_address_is_found_in_any_arp_table_and_crawled() {
    let net = Network::on(&["127.0.0.31", "127.0.0.32", "127.0.0.33"], &[]).await;
    let port = net.port;
    net.start(
        "127.0.0.31",
        FakeSwitch {
            port: 0,
            flavour: Flavour::Cisco,
            hostname: "ARP-SW1".into(),
            cdp: cdp_entry(
                "ARP-SW2",
                "127.0.0.32",
                "GigabitEthernet1/0/1",
                "GigabitEthernet1/0/2",
            ),
            lldp: format!(
                "{}{}Total entries displayed: 2\r\n",
                lldp_without_address("Te1/0/9", "ARP-EX", "0200.5e00.532a", "0200.5e00.53aa"),
                lldp_without_address("Te1/0/10", "ARP-PEER", "0200.5e00.5399", "0200.5e00.53f7"),
            ),
            loopback: "10.255.0.31".into(),
            arp: concat!(
                "Protocol  Address          Age (min)  Hardware Addr   Type   Interface\r\n",
                "Internet  198.51.100.77           1   0200.5e00.53f7  ARPA   Vlan11\r\n",
            )
            .into(),
            macs: String::new(),
        },
    )
    .await;
    net.start(
        "127.0.0.32",
        FakeSwitch {
            port: 0,
            flavour: Flavour::Cisco,
            hostname: "ARP-SW2".into(),
            cdp: cdp_entry(
                "ARP-SW1",
                "127.0.0.31",
                "GigabitEthernet1/0/2",
                "GigabitEthernet1/0/1",
            ),
            lldp: format!(
                "{}{}{}Total entries displayed: 3\r\n",
                lldp_access_point("Gi1/0/5", "0200.5e00.0a01", "198.51.100.101"),
                lldp_access_point("Gi1/0/6", "0200.5e00.0a02", "198.51.100.102"),
                lldp_access_point("Gi1/0/7", "0200.5e00.0a03", "198.51.100.103"),
            ),
            loopback: "10.255.0.32".into(),
            arp: concat!(
                "Protocol  Address          Age (min)  Hardware Addr   Type   Interface\r\n",
                "Internet  198.51.100.31           1   0200.5e00.532a  ARPA   Vlan11\r\n",
                "Internet  127.0.0.33             85   0200.5e00.532a  ARPA   Vlan110\r\n",
            )
            .into(),
            macs: String::new(),
        },
    )
    .await;
    net.start(
        "127.0.0.33",
        FakeSwitch {
            port: 0,
            flavour: Flavour::Cisco,
            hostname: "ARP-EX".into(),
            cdp: String::new(),
            lldp: String::new(),
            loopback: "10.255.0.33".into(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(4096);
    let result = crawl(
        "127.0.0.31",
        creds(),
        options(port),
        store,
        tx,
        CancellationToken::new(),
    )
    .await;

    let ex = result
        .devices
        .iter()
        .find(|d| d.hostname == "ARP-EX")
        .unwrap_or_else(|| {
            panic!(
                "the neighbour with no address was not crawled: {:?} {:?}",
                result
                    .devices
                    .iter()
                    .map(|d| &d.hostname)
                    .collect::<Vec<_>>(),
                result.failures
            )
        });
    assert_eq!(ex.address, "127.0.0.33");

    let sw1 = result
        .devices
        .iter()
        .find(|d| d.hostname == "ARP-SW1")
        .expect("ARP-SW1");
    let seen = |name: &str| {
        sw1.neighbors
            .iter()
            .find(|n| n.short_name == name)
            .unwrap_or_else(|| panic!("{name}: {:#?}", sw1.neighbors))
    };
    let ex = seen("ARP-EX");
    let ips: Vec<(&str, bool)> = ex
        .addresses
        .iter()
        .map(|a| (a.ip.as_str(), a.is_management))
        .collect();
    assert_eq!(ips, [("127.0.0.33", true), ("198.51.100.31", false)]);
    assert_eq!(ex.address_source.as_deref(), Some("arp"));
    let peer = seen("ARP-PEER");
    assert_eq!(peer.address(), Some("198.51.100.77"));
    assert_eq!(peer.address_source.as_deref(), Some("arp"));

    let aps: std::collections::BTreeSet<Option<&str>> = result
        .not_visited
        .iter()
        .filter(|n| n.short_name == "ap-01")
        .map(|n| n.chassis_id.as_deref())
        .collect();
    assert_eq!(aps.len(), 3, "{:#?}", result.not_visited);
}

/// A neighbour on a public address is the estate's own only where the
/// person says so. With no subnet listed at all it is still not offered a
/// login: it is on the device that heard it and among what was seen and
/// not logged in to, and nothing was dialled, so nothing failed.
#[tokio::test]
async fn a_neighbour_on_a_public_address_is_not_dialled_when_no_subnet_is_listed() {
    let net = Network::on(&["127.0.0.2"], &[]).await;
    let port = net.port;
    net.start(
        "127.0.0.2",
        FakeSwitch {
            port: 0,
            flavour: Flavour::Cisco,
            hostname: "EDGE-SW-PUB".into(),
            cdp: concat!(
                "-------------------------\r\n",
                "Device ID: PROVIDER-RTR\r\n",
                "Entry address(es): \r\n",
                "  IP address: 203.0.113.9\r\n",
                "Platform: cisco ISR4331/K9,  Capabilities: Router \r\n",
                "Interface: GigabitEthernet0/1,  Port ID (outgoing port): GigabitEthernet0/0/0\r\n",
                "Holdtime : 150 sec\r\n\r\n",
                "Version :\r\n",
                "Cisco IOS Software [Invented], ISR Software (X86_64_LINUX_IOSD-UNIVERSALK9-M), Version 17.9.4a, RELEASE SOFTWARE (fc3)\r\n\r\n",
                "advertisement version: 2\r\n\r\n",
                "Total cdp entries displayed : 1\r\n",
            )
            .into(),
            lldp: String::new(),
            loopback: String::new(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(1024);
    let mut o = quick(port);
    o.retries = 0;
    // No subnet limit at all.
    o.filter.subnets.clear();
    let result = corelens_discover::crawl::crawl_from(
        &["127.0.0.2".to_string()],
        creds(),
        o,
        store,
        tx,
        CancellationToken::new(),
    )
    .await;
    assert!(result.failures.is_empty(), "{:?}", result.failures);
    let heard = &device(&result, "EDGE-SW-PUB").neighbors;
    assert!(
        heard.iter().any(|n| n.short_name == "PROVIDER-RTR"),
        "{heard:?}"
    );
    assert_eq!(
        result
            .not_visited
            .iter()
            .map(|n| n.short_name.as_str())
            .collect::<Vec<_>>(),
        ["PROVIDER-RTR"]
    );
}

/// A FortiGate with a site behind it and the switch its access point is
/// plugged into, both crawled: the FortiGate at 127.0.0.2, the switch at
/// 127.0.0.5. The switch hears three things: the FortiGate's managed switch
/// on Gi0/9, another maker's switch on Gi0/1 over LLDP, and through that
/// switch, over CDP on the same port, an access point that is plugged into
/// it.
async fn crawl_a_fortigate_site() -> (corelens_discover::crawl::CrawlResult, u16) {
    let net = Network::on(&["127.0.0.2", "127.0.0.5"], &[]).await;
    let port = net.port;
    net.start(
        "127.0.0.2",
        FakeSwitch {
            port: 0,
            flavour: Flavour::FortiGateSite,
            hostname: "LAB-FGT-HQ".into(),
            cdp: String::new(),
            lldp: String::new(),
            loopback: String::new(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    net.start(
        "127.0.0.5",
        FakeSwitch {
            port: 0,
            flavour: Flavour::Cisco,
            hostname: "ARP-SW-A".into(),
            cdp: concat!(
                "-------------------------\r\n",
                "Device ID: AP-FAR\r\n",
                "Entry address(es): \r\n",
                "  IP address: 192.0.2.61\r\n",
                "Platform: FortiAP-U431F,  Capabilities: Switch Host \r\n",
                "Interface: GigabitEthernet0/1,  Port ID (outgoing port): eth1\r\n",
                "Holdtime : 117 sec\r\n\r\n",
                "Version :\r\n",
                "FortiAP-U431F v7.0,build0159,251209 (GA)\r\n\r\n",
                "advertisement version: 2\r\n\r\n",
                "Total cdp entries displayed : 1\r\n",
            )
            .into(),
            lldp: concat!(
                "------------------------------------------------\r\n",
                "Local Intf: Gi0/1\r\n",
                "Chassis id: 025e.0000.0050\r\n",
                "Port id: Port 4\r\n",
                "Port Description: Port 4\r\n",
                "System Name: EDGE-SW\r\n\r\n",
                "System Description: \r\n",
                "UBNT-USL8L\r\n\r\n",
                "Time remaining: 91 seconds\r\n",
                "System Capabilities: B\r\n",
                "Enabled Capabilities: B\r\n",
                "Management Addresses:\r\n",
                "    IP: 192.0.2.50\r\n",
                "Vlan ID: 1\r\n\r\n",
                "------------------------------------------------\r\n",
                "Local Intf: Gi0/9\r\n",
                "Chassis id: 025e.0000.0009\r\n",
                "Port id: port8\r\n",
                "Port Description: port8\r\n",
                "System Name: S000FAKESWITCH01\r\n\r\n",
                "System Description: \r\n",
                "FortiSwitch-224E v7.6.1,build1047,241217 (GA)\r\n\r\n",
                "Time remaining: 117 seconds\r\n",
                "System Capabilities: B,R\r\n",
                "Enabled Capabilities: B,R\r\n",
                "Management Addresses - not advertised\r\n",
                "Vlan ID: - not advertised\r\n\r\n",
                "Total entries displayed: 2\r\n",
            )
            .into(),
            loopback: "10.255.0.5".into(),
            arp: String::new(),
            // The firewall's `internal1`, by that port's own MAC.
            macs: concat!(
                "Vlan    Mac Address       Type        Ports\r\n",
                "   1    025e.0000.00a2    DYNAMIC     Gi0/2\r\n",
            )
            .into(),
        },
    )
    .await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(1024);
    let seeds = vec!["127.0.0.2".to_string(), "127.0.0.5".to_string()];
    let result = corelens_discover::crawl::crawl_from(
        &seeds,
        creds(),
        options(port),
        store,
        tx,
        CancellationToken::new(),
    )
    .await;
    assert_eq!(result.failures.len(), 0, "{:?}", result.failures);
    (result, port)
}

fn device<'a>(
    result: &'a corelens_discover::crawl::CrawlResult,
    name: &str,
) -> &'a corelens_discover::crawl::CrawledDevice {
    result
        .devices
        .iter()
        .find(|d| d.hostname == name)
        .unwrap_or_else(|| panic!("{name} was not reached"))
}

/// A crawl seeded at the FortiGate alone: the switch it never hears itself,
/// but that one of its access points names as the port it is plugged into,
/// is logged in to. The access point is still not.
#[tokio::test]
async fn the_switch_an_access_point_names_is_followed_from_its_controller() {
    let net = Network::on(&["127.0.0.2", "127.0.0.5"], &[]).await;
    let port = net.port;
    net.start(
        "127.0.0.2",
        FakeSwitch {
            port: 0,
            flavour: Flavour::FortiGateSite,
            hostname: "LAB-FGT-HQ".into(),
            cdp: String::new(),
            lldp: String::new(),
            loopback: String::new(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    net.start(
        "127.0.0.5",
        FakeSwitch {
            port: 0,
            flavour: Flavour::Cisco,
            hostname: "ARP-SW-A".into(),
            cdp: String::new(),
            lldp: String::new(),
            loopback: "10.255.0.5".into(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(1024);
    let mut opts = options(port);
    opts.max_hops = 3;
    let result = corelens_discover::crawl::crawl_from(
        &["127.0.0.2".to_string()],
        creds(),
        opts,
        store,
        tx,
        CancellationToken::new(),
    )
    .await;
    let switch = device(&result, "ARP-SW-A");
    assert_eq!(
        switch.reached_by,
        corelens_discover::crawl::ReachedBy::Ssh,
        "{switch:?}"
    );
    let ap = device(&result, "LAB-AP-LOBBY");
    assert_eq!(ap.reached_by, corelens_discover::crawl::ReachedBy::Reported);
}

/// A session answers the question a FortiGate prints between the pages of
/// its device list, and returns the whole list with the question still in
/// it. The list is then complete: nothing more is sent.
#[tokio::test]
async fn a_device_list_whose_pages_the_session_already_turned_is_not_paged_again() {
    let (result, port) = crawl_a_fortigate_site().await;
    let asked = asked_of(port, "LAB-FGT-HQ");
    assert!(
        asked.contains(&"diagnose user-device-store device memory list".to_string()),
        "{asked:?}"
    );
    assert_eq!(
        asked.iter().filter(|c| *c == "y").count(),
        0,
        "the list had ended: {asked:?}"
    );
    // Both pages were read.
    let fgt = device(&result, "LAB-FGT-HQ");
    assert!(
        fgt.attached.iter().any(|a| a.mac == "025e00000031")
            && fgt.attached.iter().any(|a| a.mac == "025e00000021"),
        "{:?}",
        fgt.attached
    );
}

/// FortiOS is known from how it refuses `show version`. From there it is
/// asked in its own words only: no other platform's neighbour, address or
/// MAC table command, and nothing only a FortiSwitch has.
#[tokio::test]
async fn a_fortigate_is_asked_nothing_in_another_platforms_words() {
    let (_, port) = crawl_a_fortigate_site().await;
    let asked = asked_of(port, "LAB-FGT-HQ");
    let foreign: Vec<&String> = asked
        .iter()
        .filter(|c| {
            [
                "show cdp",
                "show lldp",
                "show ip",
                "show arp",
                "show mac",
                "show etherchannel",
                "get switch ",
                "diagnose switch-controller",
                "diagnose switch ",
            ]
            .iter()
            .any(|p| c.starts_with(p))
        })
        .collect();
    assert!(foreign.is_empty(), "{foreign:?} of {asked:?}");
    // Its own were asked.
    for own in [
        "get system status",
        "get system interface",
        "get system arp",
        "show switch-controller managed-switch",
        "get wireless-controller wtp-status",
    ] {
        assert!(asked.contains(&own.to_string()), "{own} of {asked:?}");
    }
}

/// A FortiGate lists its NICs and is asked about each by name, as the
/// catalog collector asks: each NIC's MAC is one of the firewall's own.
/// The switch port that learned one is kept, as where the firewall is
/// plugged in, and nothing lists that MAC as a host.
#[tokio::test]
async fn a_fortigates_nics_are_asked_for_their_macs_which_are_its_own() {
    let (result, port) = crawl_a_fortigate_site().await;
    let asked: Vec<String> = asked_of(port, "LAB-FGT-HQ")
        .into_iter()
        .filter(|c| c.starts_with("get hardware nic"))
        .collect();
    assert_eq!(
        asked,
        [
            "get hardware nic",
            "get hardware nic a",
            "get hardware nic internal1",
            "get hardware nic wan1"
        ]
    );
    let fgt = device(&result, "LAB-FGT-HQ");
    let own: Vec<(&str, &str)> = fgt
        .details
        .own_macs
        .iter()
        .map(|m| (m.port.as_str(), m.mac.as_str()))
        .collect();
    assert_eq!(
        own,
        [
            ("a", "025e000000a1"),
            ("internal1", "025e000000a2"),
            ("wan1", "025e000000a3")
        ]
    );
    let switch = device(&result, "ARP-SW-A");
    assert!(
        switch
            .attached
            .iter()
            .any(|a| a.mac == "025e000000a2" && a.port == "Gi0/2"),
        "{:?}",
        switch.attached
    );
    // A switch is not asked: it has no such command.
    assert!(!asked_of(port, "ARP-SW-A")
        .iter()
        .any(|c| c.starts_with("get hardware")));
}

/// What a FortiGate runs is what `get system status` says, and each field
/// names the command it was read from. The release is the number alone:
/// the status line puts the model before it and the build after.
#[tokio::test]
async fn a_fortigates_software_is_read_from_its_status() {
    let (result, _) = crawl_a_fortigate_site().await;
    let fgt = device(&result, "LAB-FGT-HQ");
    assert_eq!(fgt.version.as_deref(), Some("7.6.7"));
    assert_eq!(fgt.evidence["class"].source, "ssh:get system status");
    assert_eq!(fgt.evidence["platform"].source, "ssh:get system status");
    assert_eq!(fgt.evidence["addresses"].source, "ssh:get system interface");
    assert_eq!(
        fgt.evidence["uptime"].source,
        "ssh:get system performance status"
    );
    assert_eq!(
        fgt.details.uptime_seconds,
        Some(30 * 86_400 + 22 * 3_600 + 22 * 60)
    );
}

/// A FortiGate knows a host by the interface or the SSID it is behind,
/// which is a network and not a socket: each sighting says which kind of
/// place it names.
#[tokio::test]
async fn a_fortigates_sighting_says_it_is_on_an_interface_or_an_ssid() {
    let (result, _) = crawl_a_fortigate_site().await;
    let fgt = serde_json::to_value(device(&result, "LAB-FGT-HQ")).unwrap();
    let kind_of = |mac: &str| {
        fgt["attached"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["mac"] == mac)
            .unwrap_or_else(|| panic!("{mac} in {}", fgt["attached"]))["portKind"]
            .clone()
    };
    assert_eq!(kind_of("025e00000031"), "l3_interface", "a wired host");
    assert_eq!(kind_of("025e00000032"), "l3_interface", "a lease only");
    assert_eq!(kind_of("025e00000021"), "ssid", "a wireless client");
    assert_eq!(kind_of("025e00000022"), "ssid", "a wireless lease only");
}

/// A device the crawl knows as a device — reached, described by its
/// controller, or heard as a neighbour — is not also handed over as a host
/// behind one of the FortiGate's interfaces; nor is the FortiGate itself.
#[tokio::test]
async fn a_device_the_crawl_knows_is_not_also_a_host_behind_the_fortigate() {
    let (result, _) = crawl_a_fortigate_site().await;
    let fgt = device(&result, "LAB-FGT-HQ");
    let listed: Vec<(&str, Option<&str>, Option<&str>)> = fgt
        .attached
        .iter()
        .map(|a| (a.mac.as_str(), a.address.as_deref(), a.hostname.as_deref()))
        .collect();
    for (mac, what) in [
        ("025e00000005", "the switch that was logged into"),
        ("025e00000002", "the FortiGate's own name"),
        ("025e00000041", "an access point it manages"),
        ("025e00000050", "a switch another device hears"),
    ] {
        assert!(
            !listed.iter().any(|(m, _, _)| *m == mac),
            "{what}: {listed:?}"
        );
    }
    // The hosts are still there.
    let mut macs: Vec<&str> = listed.iter().map(|(m, _, _)| *m).collect();
    macs.sort_unstable();
    assert_eq!(
        macs,
        [
            "025e00000016",
            "025e00000021",
            "025e00000022",
            "025e00000031",
            "025e00000032"
        ]
    );
}

/// The router a FortiGate sends everything else to answers ARP for its
/// own address, and is in the FortiGate's list under its MAC with the
/// address of some host beyond it. That is no host attached to the
/// FortiGate. A router inside the network whose entry gives its own address
/// is what it says it is, and stays.
#[tokio::test]
async fn the_router_a_fortigate_forwards_through_is_not_a_host_attached_to_it() {
    let (result, _) = crawl_a_fortigate_site().await;
    let fgt = device(&result, "LAB-FGT-HQ");
    assert_eq!(fgt.default_next_hop.as_deref(), Some("203.0.113.1"));
    assert!(
        !fgt.attached
            .iter()
            .any(|a| a.mac == "00005e00016b" || a.address.as_deref() == Some("203.0.113.77")),
        "{:?}",
        fgt.attached
    );
    let inside = fgt
        .attached
        .iter()
        .find(|a| a.mac == "025e00000016")
        .expect("the next hop of a route inside the network");
    assert_eq!(
        (inside.address.as_deref(), inside.hostname.as_deref()),
        (Some("192.0.2.22"), Some("lab-router"))
    );
}

/// A wireless client names the access point it is on by the name that
/// access point's own device carries: from the device store, which gives
/// the name, and from a lease, which gives only the serial. A wired host
/// names none.
#[tokio::test]
async fn a_wireless_client_of_a_fortigate_names_its_access_point() {
    let (result, _) = crawl_a_fortigate_site().await;
    let fgt = device(&result, "LAB-FGT-HQ");
    let lobby = device(&result, "LAB-AP-LOBBY");
    let on = |mac: &str| {
        fgt.attached
            .iter()
            .find(|a| a.mac == mac)
            .unwrap_or_else(|| panic!("{mac} in {:?}", fgt.attached))
            .access_point
            .clone()
    };
    assert_eq!(on("025e00000021").as_deref(), Some(lobby.hostname.as_str()));
    assert_eq!(on("025e00000022").as_deref(), Some(lobby.hostname.as_str()));
    assert_eq!(on("025e00000031"), None, "a wired host");
    let json = serde_json::to_value(fgt).unwrap();
    let sent = |mac: &str| {
        json["attached"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["mac"] == mac)
            .unwrap()
            .clone()
    };
    assert_eq!(sent("025e00000022")["accessPoint"], "LAB-AP-LOBBY");
    assert!(sent("025e00000031").get("accessPoint").is_none());
}

/// Everything a FortiGate manages is listed as managed by it: its switch
/// and each of its access points, the one whose wired port names a switch
/// this run logged in to and the one whose does not. None of them is a
/// cable from the FortiGate; each access point keeps the cable its own
/// port reported, and none is offered a login because it is on the list.
#[tokio::test]
async fn everything_a_fortigate_manages_is_listed_as_managed_with_a_cable_known_or_not() {
    use corelens_discover::types::{DeviceClass, Protocol};
    let (result, _) = crawl_a_fortigate_site().await;
    let fgt = device(&result, "LAB-FGT-HQ");
    let managed = &fgt.details.managed;
    assert_eq!(
        managed
            .iter()
            .map(|m| (m.short_name.as_str(), m.discovered_by, m.class))
            .collect::<Vec<_>>(),
        [
            ("S000FAKESWITCH01", Protocol::FortiLink, DeviceClass::Switch),
            (
                "LAB-AP-LOBBY",
                Protocol::Controller,
                DeviceClass::AccessPoint
            ),
            (
                "LAB-AP-YARD",
                Protocol::Controller,
                DeviceClass::AccessPoint
            ),
        ],
        "{managed:?}"
    );
    for m in managed {
        assert_eq!(
            (m.local_interface.as_deref(), m.remote_interface.as_deref()),
            (None, None),
            "{}: a relation names no port",
            m.short_name
        );
        assert!(
            !fgt.neighbors.iter().any(|n| n.short_name == m.short_name),
            "{} is no cable of the firewall's: {:?}",
            m.short_name,
            fgt.neighbors
        );
    }
    // The controller's own word for each access point.
    let lobby = &managed[1];
    assert_eq!(lobby.addresses[0].ip, "192.0.2.41");
    assert_eq!(lobby.chassis_id.as_deref(), Some("02:5e:00:00:00:41"));
    assert_eq!(lobby.serial.as_deref(), Some("FP231FFAKE00001"));
    assert_eq!(lobby.platform.as_deref(), Some("FP231F"));
    // Each keeps the cable its own wired port reported.
    assert_eq!(
        device(&result, "LAB-AP-LOBBY").neighbors[0].short_name,
        "ARP-SW-A"
    );
    assert_eq!(
        device(&result, "LAB-AP-YARD").neighbors[0].short_name,
        "EDGE-SW"
    );
    // A device the run knows is not also one it only saw.
    assert!(
        !result
            .not_visited
            .iter()
            .any(|n| n.short_name.starts_with("LAB-AP-")),
        "{:?}",
        result.not_visited
    );
}

/// A FortiGate manages its switch over the network, whatever the switch is
/// plugged into. It says so; it is not a cable. The cable is the one the
/// switch that hears it reports, with both ports.
#[tokio::test]
async fn a_switch_a_fortigate_manages_is_managed_by_it_and_not_cabled_to_it() {
    let (result, _) = crawl_a_fortigate_site().await;
    let fgt = device(&result, "LAB-FGT-HQ");
    assert!(
        !fgt.neighbors
            .iter()
            .any(|n| n.short_name == "S000FAKESWITCH01"),
        "{:?}",
        fgt.neighbors
    );
    let said = serde_json::to_value(fgt).unwrap();
    let managed: Vec<&str> = said["managed"]
        .as_array()
        .map(|m| m.iter().filter_map(|n| n["shortName"].as_str()).collect())
        .unwrap_or_default();
    // The switch first, then the access points it manages as well.
    assert_eq!(
        managed,
        ["S000FAKESWITCH01", "LAB-AP-LOBBY", "LAB-AP-YARD"],
        "{}",
        said["managed"]
    );
    assert_eq!(said["managed"][0]["discoveredBy"], "fortiLink");
    // The one cable to it.
    let cables: Vec<(&str, Option<&str>, Option<&str>)> = result
        .devices
        .iter()
        .flat_map(|d| {
            d.neighbors
                .iter()
                .filter(|n| n.short_name == "S000FAKESWITCH01")
                .map(|n| {
                    (
                        d.hostname.as_str(),
                        n.local_interface.as_deref(),
                        n.remote_interface.as_deref(),
                    )
                })
        })
        .collect();
    assert_eq!(cables, [("ARP-SW-A", Some("Gi0/9"), Some("port8"))]);
}

/// An access point tells its controller what its wired port is plugged
/// into: the switch's port by its own name where LLDP gave one, and the
/// address the switch advertised.
#[tokio::test]
async fn an_access_points_uplink_is_the_switchs_port_by_name_at_its_address() {
    let (result, _) = crawl_a_fortigate_site().await;
    let lobby = device(&result, "LAB-AP-LOBBY");
    let up = &lobby.neighbors[0];
    assert_eq!(up.short_name, "ARP-SW-A");
    assert_eq!(up.local_interface.as_deref(), Some("eth1"));
    assert_eq!(up.remote_interface.as_deref(), Some("Gi0/8"));
    assert_eq!(
        up.addresses
            .iter()
            .map(|a| a.ip.as_str())
            .collect::<Vec<_>>(),
        ["127.0.0.5"]
    );
    // A switch whose port id is the bare word keeps its description.
    let yard = device(&result, "LAB-AP-YARD");
    let up = &yard.neighbors[0];
    assert_eq!(up.remote_interface.as_deref(), Some("Port 3"));
    assert_eq!(
        up.addresses
            .iter()
            .map(|a| a.ip.as_str())
            .collect::<Vec<_>>(),
        ["192.0.2.50"],
        "the link-local one is no address to reach it on"
    );
}

/// What an LLDP neighbour runs is given apart from the description that
/// said it, as its model is: the version where the description has one,
/// nothing where it has none. On the device that heard it and among what
/// was seen and not logged in to.
#[tokio::test]
async fn an_lldp_neighbours_version_is_what_it_runs_and_not_its_whole_description() {
    let (result, _) = crawl_a_fortigate_site().await;
    let switch = device(&result, "ARP-SW-A");
    let heard = |name: &str| {
        switch
            .neighbors
            .iter()
            .find(|n| n.short_name == name)
            .unwrap_or_else(|| panic!("{name}: {:?}", switch.neighbors))
    };
    let managed = heard("S000FAKESWITCH01");
    assert_eq!(managed.platform.as_deref(), Some("FortiSwitch-224E"));
    assert_eq!(
        managed.version.as_deref(),
        Some("v7.6.1,build1047,241217 (GA)")
    );
    // A description that is a model and nothing else names no version.
    let edge = heard("EDGE-SW");
    assert_eq!(edge.platform.as_deref(), Some("UBNT-USL8L"));
    assert_eq!(edge.version, None);
    // And it is still classed by what the description said.
    assert_eq!(managed.class, corelens_discover::types::DeviceClass::Switch);
    for n in &result.not_visited {
        if n.discovered_by == corelens_discover::types::Protocol::Lldp {
            assert!(
                n.version
                    .as_deref()
                    .is_none_or(|v| !v.contains("FortiSwitch") && !v.contains("UBNT")),
                "{}: {:?}",
                n.short_name,
                n.version
            );
        }
    }
    // An access point's own wired neighbour, relayed by its controller with
    // a description cut off inside the word `Version`, has none either.
    let lobby = device(&result, "LAB-AP-LOBBY");
    assert_eq!(lobby.neighbors[0].version, None);
}

/// An access point its controller describes offers no login of its own.
/// Dialled as well, and answering nothing there, it is one device the crawl
/// knows and not also a device it failed to reach.
#[tokio::test]
async fn an_access_point_its_controller_describes_is_not_also_a_failure() {
    let net = Network::on(&["127.0.0.2"], &[]).await;
    let port = net.port;
    net.start(
        "127.0.0.2",
        FakeSwitch {
            port: 0,
            flavour: Flavour::FortiGateSite,
            hostname: "LAB-FGT-APS".into(),
            cdp: String::new(),
            lldp: String::new(),
            loopback: String::new(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(1024);
    let mut o = quick(port);
    o.retries = 0;
    // The access point's own address is dialled as well as its controller.
    let seeds = vec!["127.0.0.2".to_string(), "192.0.2.41".to_string()];
    let result = corelens_discover::crawl::crawl_from(
        &seeds,
        creds(),
        o,
        store,
        tx,
        CancellationToken::new(),
    )
    .await;
    let lobby = device(&result, "LAB-AP-LOBBY");
    assert_eq!(lobby.address, "192.0.2.41");
    assert!(
        !result.failures.iter().any(|f| f.address == "192.0.2.41"),
        "{:?}",
        result.failures
    );
}

/// CDP frames pass through a switch that does not speak CDP; LLDP frames
/// stop at the first bridge. On a port where LLDP names a bridge and CDP
/// names another box, that box is behind the bridge: known, and not cabled
/// to this port.
#[tokio::test]
async fn a_neighbour_heard_through_another_switch_is_not_cabled_to_this_one() {
    let (result, _) = crawl_a_fortigate_site().await;
    let sw = device(&result, "ARP-SW-A");
    let on_port: Vec<&str> = sw
        .neighbors
        .iter()
        .filter(|n| {
            n.local_interface
                .as_deref()
                .is_some_and(|p| corelens_discover::crawl::same_interface(p, "Gi0/1"))
        })
        .map(|n| n.short_name.as_str())
        .collect();
    assert_eq!(on_port, ["EDGE-SW"]);
    assert!(
        !sw.neighbors.iter().any(|n| n.short_name == "AP-FAR"),
        "{:?}",
        sw.neighbors
    );
    // Still a device the crawl knows of.
    let far = result
        .not_visited
        .iter()
        .find(|n| n.short_name == "AP-FAR")
        .expect("heard, so listed");
    assert_eq!(far.addresses[0].ip, "192.0.2.61");
    assert_eq!(far.local_interface, None);
}

/// A FortiGate lists its outside interface first. The address a probe aims
/// at is the one the device answered on, not whichever is listed first.
#[tokio::test]
async fn a_fortigate_is_probed_on_the_address_it_answered_on() {
    let (result, _) = crawl_a_fortigate_site().await;
    let fgt = device(&result, "LAB-FGT-HQ");
    assert_eq!(fgt.addresses[0].ip, "203.0.113.5", "{:?}", fgt.addresses);
    assert_eq!(fgt.probe_target, "127.0.0.2");
    let management: Vec<&str> = fgt
        .addresses
        .iter()
        .filter(|a| a.is_management)
        .map(|a| a.ip.as_str())
        .collect();
    assert_eq!(management, ["127.0.0.2"]);
}

/// A device that refuses `show version` in FortiOS's words is asked for
/// FortiOS's status. One that states neither a version nor a serial there
/// may be something else, and is still walked through the tables every
/// unrecognised device is asked for; what FortiOS alone has is asked too.
#[tokio::test]
async fn a_device_that_only_refuses_like_fortios_is_still_asked_the_usual_tables() {
    let net = Network::on(&["127.0.0.2"], &[]).await;
    let port = net.port;
    net.start(
        "127.0.0.2",
        FakeSwitch {
            port: 0,
            flavour: Flavour::ParseErrorOnly,
            hostname: "LAB-ODD".into(),
            cdp: String::new(),
            lldp: String::new(),
            loopback: String::new(),
            arp: String::new(),
            macs: String::new(),
        },
    )
    .await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let (tx, _rx) = mpsc::channel(256);
    let result = crawl(
        "127.0.0.2",
        creds(),
        options(port),
        store,
        tx,
        CancellationToken::new(),
    )
    .await;
    assert_eq!(result.failures.len(), 0, "{:?}", result.failures);
    let odd = &result.devices[0];
    assert_eq!(
        (odd.platform.as_deref(), odd.version.as_deref()),
        (None, None)
    );
    assert_eq!(odd.probe_target, "127.0.0.2");
    assert_eq!(odd.evidence["addresses"].source, "ssh:reached-on");
    let asked = asked_of(port, "LAB-ODD");
    assert_eq!(
        asked.iter().filter(|c| *c == "get system status").count(),
        1,
        "{asked:?}"
    );
    for usual in [
        "show cdp neighbors detail",
        "show lldp neighbors detail",
        "show ip interface brief",
        "show mac address-table",
        "get system interface",
        "get switch lldp neighbors-summary",
    ] {
        assert!(asked.contains(&usual.to_string()), "{usual} of {asked:?}");
    }
}

fn harness_args(port: u16, more: &[&str]) -> crawl_live::Args {
    let port = port.to_string();
    crawl_live::parse_args(
        ["--seeds", "127.0.0.1", "--user", "admin", "--port", &port]
            .iter()
            .chain(more)
            .map(|a| a.to_string()),
    )
    .expect("the arguments read")
}

/// The lab harness against a fake, as it is run with nothing but a seed
/// and a login: the seed alone is logged in to, and the report gives what
/// it is, what it hears and on which ports, how many devices are attached
/// to each port, and each device it named with why it was not logged in
/// to. The neighbours' addresses are dialled by nothing: no fake is there.
#[tokio::test]
async fn the_lab_harness_reports_the_seed_and_why_the_rest_was_not_logged_in_to() {
    let net = Network::on(&["127.0.0.1"], &["127.0.0.2", "127.0.0.4"]).await;
    let port = net.port;
    net.start(
        "127.0.0.1",
        FakeSwitch {
            port: 0,
            flavour: Flavour::Cisco,
            hostname: "SW1".into(),
            cdp: sw1_cdp(),
            lldp: sw1_lldp(),
            loopback: "10.255.0.1".into(),
            arp: concat!(
                "Protocol  Address          Age (min)  Hardware Addr   Type   Interface\r\n",
                "Internet  127.0.0.4               0   e81c.ba00.0002  ARPA   Vlan1\r\n",
                "Internet  192.0.2.31              0   025e.0000.0031  ARPA   Vlan1\r\n",
            )
            .into(),
            // Two hosts on one port and one on another, with no neighbour
            // heard on either.
            macs: concat!(
                "Vlan    Mac Address       Type        Ports\r\n",
                "   1    025e.0000.0031    DYNAMIC     Gi0/3\r\n",
                "   1    025e.0000.0032    DYNAMIC     Gi0/3\r\n",
                "   1    025e.0000.0041    DYNAMIC     Gi0/4\r\n",
            )
            .into(),
        },
    )
    .await;
    let args = harness_args(port, &[]);
    assert_eq!(args.max_hops, 0, "seeds only unless asked");
    let logins = crawl_live::logins(&args.user, |name| {
        (name == "CV_PASS").then(|| "correct-horse".to_string())
    })
    .unwrap();
    let report = crawl_live::run(&args, &logins).await.unwrap();
    for line in [
        "1 device(s), 1 logged in to, 0 failed",
        "\nSW1\n",
        "  class            Switch",
        "  model            WS-C2960X-24TS-L",
        "  version          15.2(4)E7",
        "  serial           -",
        "  address          10.255.0.1",
        "  reached          logged in",
        "  default next hop -",
        "    GigabitEthernet1/0/1 -> SW2 GigabitEthernet1/0/2 (CDP) 127.0.0.2",
        "    Gi0/9 -> SILENT-SW port24 (LLDP) 127.0.0.4",
        "  attached devices (3 on 2 port(s))",
        "    Gi0/3: 2",
        "    Gi0/4: 1",
        "  SW2 (127.0.0.2): it would be hop 1, past --max-hops 0",
        "  SILENT-SW (127.0.0.4): it would be hop 1, past --max-hops 0",
    ] {
        assert!(report.contains(line), "no {line:?} in:\n{report}");
    }
    assert!(!report.contains("correct-horse"), "{report}");
    assert!(
        !report.contains("Refused"),
        "nothing past the seed was dialled:\n{report}"
    );
}

/// The harness with a hop allowed, a first login the devices reject and a
/// second they take, and a folder to write to: the report and each reply
/// are there, and no secret is in any of them. One of the secrets here is a
/// word a device says, so that it would be seen if nothing took it out.
#[tokio::test]
async fn the_lab_harness_writes_only_where_told_and_never_a_secret() {
    let port = start_network().await;
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("run");
    let args = harness_args(
        port,
        &[
            "--max-hops",
            "1",
            "--subnet-limit",
            "127.0.0.0/8",
            "--out",
            out.to_str().unwrap(),
        ],
    );
    let logins = crawl_live::logins(&args.user, |name| match name {
        "CV_PASS" => Some("not-the-password".into()),
        "CV_USER2" => Some("admin".into()),
        "CV_PASS2" => Some("correct-horse".into()),
        "CV_ENABLE2" => Some("ARUBA-EDGE-1".into()),
        _ => None,
    })
    .unwrap();
    assert_eq!(logins.len(), 2);
    let report = crawl_live::run(&args, &logins).await.unwrap();
    for line in [
        "3 device(s), 3 logged in to, 0 failed",
        "login admin and 1 more",
        "subnet limit 127.0.0.0/8",
        "\nSW2\n",
        "\nSILENT-SW\n",
        // The name that is also a secret here, taken out of the report.
        "    Gi1/0/12 -> [redacted] 1/1/1 (LLDP) 203.0.113.40",
        "  AP-FLOOR2 (127.0.0.9): it would be hop 2, past --max-hops 1",
    ] {
        assert!(report.contains(line), "no {line:?} in:\n{report}");
    }
    assert_eq!(
        std::fs::read_to_string(out.join("report.txt")).unwrap(),
        report
    );
    // Everything written, read back: the report and every reply.
    fn files_under(dir: &std::path::Path, into: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                files_under(&path, into);
            } else {
                into.push(path);
            }
        }
    }
    let mut written = Vec::new();
    files_under(&out, &mut written);
    assert!(
        written
            .iter()
            .any(|p| p.starts_with(out.join("replies").join("127.0.0.2"))),
        "{written:?}"
    );
    for path in &written {
        let text = std::fs::read_to_string(path).unwrap();
        for secret in ["not-the-password", "correct-horse", "ARUBA-EDGE-1"] {
            assert!(!text.contains(secret), "{secret} in {}", path.display());
        }
    }
    // A password as an argument is refused before anything is dialled.
    let refused = crawl_live::parse_args(
        ["--seeds", "127.0.0.1", "--user", "admin", "--password", "x"].map(String::from),
    );
    assert!(
        refused.is_err_and(|e| e.contains("never an argument")),
        "a password on the command line"
    );
}
