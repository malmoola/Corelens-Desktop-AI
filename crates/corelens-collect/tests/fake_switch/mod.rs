//! A fake IOS switch served by russh, for the session engines to log
//! into: it echoes what is typed, answers a few `show` commands and
//! refuses the rest as IOS does. Each one records what it saw.
#![allow(dead_code)] // each test binary uses part of it

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::server::{self, Auth as SshAuth, Msg, Session};
use russh::{Channel, ChannelId};

/// One per connection (russh clones the handler); `pending` holds input
/// until a newline, the way a real console does — scrapli writes the
/// command and the return as two packets, and answering the first would
/// hand it the whole reply as the echo.
#[derive(Clone, Default)]
pub struct FakeSwitch {
    pending: String,
    tap: Tap,
}

/// What one fake switch saw: how many times a password was offered to it,
/// and every line typed to it, in order.
#[derive(Clone, Default)]
pub struct Tap {
    pub offered: Arc<AtomicUsize>,
    pub typed: Arc<Mutex<Vec<String>>>,
}

impl Tap {
    pub fn offered(&self) -> usize {
        self.offered.load(Ordering::SeqCst)
    }

    pub fn typed(&self) -> Vec<String> {
        self.typed.lock().unwrap().clone()
    }
}

impl server::Handler for FakeSwitch {
    type Error = russh::Error;

    async fn auth_password(&mut self, _user: &str, password: &str) -> Result<SshAuth, Self::Error> {
        self.tap.offered.fetch_add(1, Ordering::SeqCst);
        if password == "correct-horse-fixture" {
            Ok(SshAuth::Accept)
        } else {
            Ok(SshAuth::Reject {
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

    #[allow(clippy::too_many_arguments)]
    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _term: &str,
        _cw: u32,
        _rh: u32,
        _pw: u32,
        _ph: u32,
        _modes: &[(russh::Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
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
        session.data(channel, format!("{body}SW1#").into_bytes())?;
        Ok(())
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

/// A fake switch offering `preferred`, and what it sees.
pub async fn start_offering(preferred: russh::Preferred) -> (u16, Tap) {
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
            let config = Arc::clone(&config);
            let seen = seen.clone();
            tokio::spawn(async move {
                let _ = server::run_stream(
                    config,
                    stream,
                    FakeSwitch {
                        pending: String::new(),
                        tap: seen.clone(),
                    },
                )
                .await;
            });
        }
    });
    (port, tap)
}
