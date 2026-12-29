//! An engine's session against devices of an older build: one that offers
//! a group exchange beside something quicker, one whose largest group is
//! 2048 bits, one whose group is too small to accept, one that has only a
//! DSA host key, one whose only cipher is `3des-cbc`.
//!
//! Each device is an SSH server on the loopback that offers exactly the
//! algorithms its test names and answers a group exchange with the group
//! its test gives it. It counts the connections made to it, the groups it
//! was asked for and the logins it was offered, so a test can say that a
//! connection was made once more and no further, and that no login went
//! to a device whose key exchange did not complete.
//!
//! What this proves is the client's side of each exchange against russh's
//! server. None of it has met the equipment it is written for. Invented
//! names, documentation addresses, obviously fake secrets.

use std::borrow::Cow;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::kex::dh::groups::{DhGroup, DH_GROUP1, DH_GROUP14};
use russh::keys::ssh_key::private::{DsaKeypair, DsaPrivateKey};
use russh::keys::ssh_key::public::DsaPublicKey;
use russh::keys::ssh_key::Mpint;
use russh::keys::{Algorithm, PrivateKey};
use russh::server::{self, Auth, Msg, Session};
use russh::{cipher, kex, mac, Channel, ChannelId, Preferred};

use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::{
    Bastion, Credentials, Device, Handshake, NotOpened, Secret, SshError, SshOptions,
    GROUP_EXCHANGE_BITS,
};

/// What one device saw.
#[derive(Default)]
struct Seen {
    /// Connections made to it.
    connections: AtomicUsize,
    /// Each group it was asked for: the smallest, the preferred and the
    /// largest size, in bits.
    groups_asked: Mutex<Vec<(usize, usize, usize)>>,
    /// Logins it was offered, by any method, the query for its methods
    /// included.
    logins: AtomicUsize,
}

#[derive(Clone)]
struct OldDevice {
    /// The group it answers a group exchange with.
    group: DhGroup,
    seen: Arc<Seen>,
}

impl server::Handler for OldDevice {
    type Error = russh::Error;

    async fn lookup_dh_gex_group(
        &mut self,
        asked: &russh::client::GexParams,
    ) -> Result<Option<DhGroup>, Self::Error> {
        self.seen.groups_asked.lock().unwrap().push((
            asked.min_group_size(),
            asked.preferred_group_size(),
            asked.max_group_size(),
        ));
        Ok(Some(self.group.clone()))
    }

    async fn auth_none(&mut self, _user: &str) -> Result<Auth, Self::Error> {
        self.seen.logins.fetch_add(1, Ordering::SeqCst);
        Ok(Auth::reject())
    }

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        self.seen.logins.fetch_add(1, Ordering::SeqCst);
        if user == "netops" && password == "device-not-real" {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    async fn channel_open_session(
        &mut self,
        _c: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _s: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _t: &str,
        _cw: u32,
        _rh: u32,
        _pw: u32,
        _ph: u32,
        _m: &[(russh::Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        session.data(channel, b"\r\nold-sw-1#".to_vec())?;
        Ok(())
    }
}

/// A device on a loopback port that offers `preferred`, has the host key
/// `key` and answers a group exchange with `group`.
async fn serve(preferred: Preferred, key: PrivateKey, group: DhGroup) -> (u16, Arc<Seen>) {
    let config = Arc::new(server::Config {
        inactivity_timeout: Some(Duration::from_secs(30)),
        auth_rejection_time: Duration::from_millis(1),
        keys: vec![key],
        preferred,
        ..Default::default()
    });
    let seen = Arc::new(Seen::default());
    let handler = OldDevice {
        group,
        seen: Arc::clone(&seen),
    };
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            handler.seen.connections.fetch_add(1, Ordering::SeqCst);
            let (config, handler) = (Arc::clone(&config), handler.clone());
            tokio::spawn(async move {
                let _ = server::run_stream(config, stream, handler).await;
            });
        }
    });
    (port, seen)
}

/// What a device offers when only its key exchanges are its test's.
fn with_kex(names: &[kex::Name]) -> Preferred {
    Preferred {
        kex: Cow::Owned(names.to_vec()),
        ..Preferred::DEFAULT
    }
}

fn ed25519_key() -> PrivateKey {
    PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap()
}

fn bytes_of(hex: &str) -> Vec<u8> {
    let digits: Vec<u8> = hex
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .map(|b| (b as char).to_digit(16).expect("a hex digit") as u8)
        .collect();
    assert_eq!(digits.len() % 2, 0, "whole bytes");
    digits
        .chunks(2)
        .map(|pair| (pair[0] << 4) | pair[1])
        .collect()
}

/// A DSA host key of the size old switches have (1024 bits, a 160-bit
/// subgroup). The numbers are the sample key printed in RFC 6979, appendix
/// A.2.1: public, a secret of nothing, and here only so that no test waits
/// on a key being generated.
fn dsa_key() -> PrivateKey {
    let number = |hex: &str| Mpint::from_positive_bytes(&bytes_of(hex));
    let p = number(
        "86F5CA03DCFEB225063FF830A0C769B9DD9D6153AD91D7CE27F787C43278B447
         E6533B86B18BED6E8A48B784A14C252C5BE0DBF60B86D6385BD2F12FB763ED88
         73ABFD3F5BA2E0A8C0A59082EAC056935E529DAF7C610467899C77ADEDFC846C
         881870B7B19B2B58F9BE0521A17002E3BDD6B86685EE90B3D9A1B02B782B1779",
    );
    let q = number("996F967F6C8E388D9E28D01E205FBA957A5698B1");
    let g = number(
        "07B0F92546150B62514BB771E2A0C0CE387F03BDA6C56B505209FF25FD3C133D
         89BBCD97E904E09114D9A7DEFDEADFC9078EA544D2E401AEECC40BB9FBBF78FD
         87995A10A1C27CB7789B594BA7EFB5C4326A9FE59A070E136DB77175464ADCA4
         17BE5DCE2F40D10A46A3A3943F26AB7FD9C0398FF8C76EE0A56826A8A88F1DBD",
    );
    let y = number(
        "5DF5E01DED31D0297E274E1691C192FE5868FEF9E19A84776454B100CF16F653
         92195A38B90523E2542EE61871C0440CB87C322FC4B4D2EC5E1E7EC766E1BE8D
         4CE935437DC11C3C8FD426338933EBFE739CB3465F4D3668C5E473508253B1E6
         82F65CBDC4FAE93C2EA212390E54905A86E2223170B44EAA7DA5DD9FFCFB7F3B",
    );
    let x = number("411602CB19A6CCC34494D79D98EF1E7ED5AF25F7");
    let public = DsaPublicKey::new(p, q, g, y).expect("the sample key's public numbers");
    let private = DsaPrivateKey::new(x).expect("the sample key's private number");
    PrivateKey::from(DsaKeypair::new(public, private).expect("the sample key"))
}

fn login() -> Credentials {
    Credentials {
        username: "netops".into(),
        password: Secret::new("device-not-real"),
        enable_password: None,
    }
}

fn options(port: u16) -> SshOptions {
    SshOptions {
        port,
        connect_timeout: Duration::from_secs(5),
        auth_timeout: Duration::from_secs(10),
        command_timeout: Duration::from_secs(10),
        ..SshOptions::default()
    }
}

fn handshake(legacy: bool) -> Handshake {
    Handshake {
        legacy,
        patience: Duration::from_secs(20),
        keepalive: None,
        banners: Vec::new(),
    }
}

fn store() -> Arc<Mutex<HostKeyStore>> {
    Arc::new(Mutex::new(HostKeyStore::new()))
}

/// An engine's session to the device on `port`.
async fn open(port: u16, legacy: bool) -> Result<Device, Box<NotOpened>> {
    Device::open_for_engine(
        "127.0.0.1",
        &login(),
        options(port),
        store(),
        &handshake(legacy),
        None,
    )
    .await
}

fn refusal(opened: Result<Device, Box<NotOpened>>) -> NotOpened {
    match opened {
        Ok(_) => panic!("the session must not open"),
        Err(refused) => *refused,
    }
}

/// A device that offers a group exchange beside NIST ECDH uses the ECDH:
/// it is not asked to find a group at all.
#[tokio::test]
async fn ecdh_is_chosen_before_a_group_exchange_the_device_also_offers() {
    let (port, seen) = serve(
        with_kex(&[kex::DH_GEX_SHA256, kex::ECDH_SHA2_NISTP256]),
        ed25519_key(),
        DH_GROUP14,
    )
    .await;
    let device = open(port, false).await.expect("the session opens");
    let agreed = device.negotiated().expect("what was agreed").clone();
    device.close().await;
    assert_eq!(agreed.kex, "ecdh-sha2-nistp256");
    assert!(!agreed.older, "{agreed}");
    assert!(
        seen.groups_asked.lock().unwrap().is_empty(),
        "no group was asked for"
    );
}

/// A device whose only key exchange is a group exchange and whose largest
/// group is 2048 bits is connected to: it is asked for 2048 to 8192 bits,
/// 4096 for preference.
#[tokio::test]
async fn a_device_whose_largest_group_is_2048_bits_is_connected_to() {
    let (port, seen) = serve(with_kex(&[kex::DH_GEX_SHA256]), ed25519_key(), DH_GROUP14).await;
    let device = open(port, false).await.expect("a 2048-bit group is taken");
    let agreed = device.negotiated().expect("what was agreed").clone();
    device.close().await;
    assert_eq!(agreed.kex, "diffie-hellman-group-exchange-sha256");
    assert_eq!(GROUP_EXCHANGE_BITS, (2048, 4096, 8192));
    assert_eq!(
        *seen.groups_asked.lock().unwrap(),
        vec![GROUP_EXCHANGE_BITS]
    );
    assert_eq!(seen.connections.load(Ordering::SeqCst), 1);
}

/// A device that answers the group exchange with a 1024-bit group is not
/// connected to with the newer algorithms alone: the failure is said as a
/// key exchange that did not complete, the device is known to speak SSH,
/// one connection was made and no login was offered.
#[tokio::test]
async fn a_group_too_small_is_said_as_that_and_no_second_connection_is_made() {
    let (port, seen) = serve(
        with_kex(&[kex::DH_GEX_SHA256, kex::DH_G14_SHA1]),
        ed25519_key(),
        DH_GROUP1,
    )
    .await;
    let refused = refusal(open(port, false).await);
    assert!(
        matches!(refused.error, SshError::KeyExchange { again: false, .. }),
        "{:?}",
        refused.error
    );
    assert!(refused.error.key_exchange_refused());
    assert!(!refused.error.no_common_algorithm());
    assert!(refused.ssh_answered, "the device's SSH server answered");
    let said = refused.error.to_string();
    assert!(
        said.contains("127.0.0.1 answered SSH but the key exchange did not complete"),
        "{said}"
    );
    assert!(said.contains("between 2048 and 8192 bits"), "{said}");
    assert_eq!(
        *seen.groups_asked.lock().unwrap(),
        vec![GROUP_EXCHANGE_BITS]
    );
    assert_eq!(seen.connections.load(Ordering::SeqCst), 1);
    assert_eq!(seen.logins.load(Ordering::SeqCst), 0);
}

/// With the older algorithms allowed, the same device is connected to once
/// more with the group exchanges left out, and the fixed group both sides
/// have is used: two connections, one group asked for, a session.
#[tokio::test]
async fn with_the_older_algorithms_a_refused_group_is_followed_by_a_fixed_group() {
    let (port, seen) = serve(
        with_kex(&[kex::DH_GEX_SHA256, kex::DH_GEX_SHA1, kex::DH_G14_SHA1]),
        ed25519_key(),
        DH_GROUP1,
    )
    .await;
    let device = open(port, true)
        .await
        .expect("the second connection opens the session");
    let agreed = device.negotiated().expect("what was agreed").clone();
    device.close().await;
    assert_eq!(agreed.kex, "diffie-hellman-group14-sha1");
    assert!(agreed.older, "{agreed}");
    assert_eq!(
        seen.groups_asked.lock().unwrap().len(),
        1,
        "the second connection asked for no group"
    );
    assert_eq!(seen.connections.load(Ordering::SeqCst), 2);
}

/// A device with nothing but a group exchange, and a group too small, is
/// connected to once more and no further: said as a key exchange that did
/// not complete either time, with no login offered and no third try.
#[tokio::test]
async fn a_device_with_only_a_small_group_is_tried_once_more_and_no_further() {
    let (port, seen) = serve(with_kex(&[kex::DH_GEX_SHA1]), ed25519_key(), DH_GROUP1).await;
    let refused = refusal(open(port, true).await);
    assert!(
        matches!(refused.error, SshError::KeyExchange { again: true, .. }),
        "{:?}",
        refused.error
    );
    assert!(refused.ssh_answered);
    assert!(!refused.error.no_common_algorithm());
    assert!(
        refused
            .error
            .to_string()
            .ends_with("connecting once more without group exchange did not open a session either"),
        "{}",
        refused.error
    );
    assert_eq!(seen.connections.load(Ordering::SeqCst), 2);
    assert_eq!(seen.groups_asked.lock().unwrap().len(), 1);
    assert_eq!(seen.logins.load(Ordering::SeqCst), 0);
}

/// The address the device behind the jump server has.
const FAR: &str = "198.51.100.7";

#[derive(Default)]
struct JumpSeen {
    logins: usize,
    tunnels: usize,
}

#[derive(Clone)]
struct JumpServer {
    device_port: u16,
    seen: Arc<Mutex<JumpSeen>>,
}

impl server::Handler for JumpServer {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        self.seen.lock().unwrap().logins += 1;
        if user == "jumper" && password == "jump-not-real" {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host_to_connect: &str,
        port_to_connect: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.seen.lock().unwrap().tunnels += 1;
        if host_to_connect != FAR || port_to_connect != 22 {
            reply.reject(russh::ChannelOpenFailure::ConnectFailed).await;
            return Ok(());
        }
        let Ok(mut far) = tokio::net::TcpStream::connect(("127.0.0.1", self.device_port)).await
        else {
            reply.reject(russh::ChannelOpenFailure::ConnectFailed).await;
            return Ok(());
        };
        reply.accept().await;
        tokio::spawn(async move {
            let mut near = channel.into_stream();
            let _ = tokio::io::copy_bidirectional(&mut near, &mut far).await;
        });
        Ok(())
    }
}

/// Through a jump server the second connection is a second tunnel asked of
/// the same jump-server connection: the jump server takes its login once.
#[tokio::test]
async fn through_a_jump_server_the_second_connection_is_a_second_tunnel() {
    let (device_port, seen) = serve(
        with_kex(&[kex::DH_GEX_SHA256, kex::DH_G14_SHA1]),
        ed25519_key(),
        DH_GROUP1,
    )
    .await;
    let jump_seen = Arc::new(Mutex::new(JumpSeen::default()));
    let jump = JumpServer {
        device_port,
        seen: Arc::clone(&jump_seen),
    };
    let config = Arc::new(server::Config {
        inactivity_timeout: Some(Duration::from_secs(30)),
        auth_rejection_time: Duration::from_millis(1),
        keys: vec![ed25519_key()],
        ..Default::default()
    });
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let jump_port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (config, jump) = (Arc::clone(&config), jump.clone());
            tokio::spawn(async move {
                let _ = server::run_stream(config, stream, jump).await;
            });
        }
    });

    let bastion = Bastion {
        host: "127.0.0.1".into(),
        port: jump_port,
        credentials: Credentials {
            username: "jumper".into(),
            password: Secret::new("jump-not-real"),
            enable_password: None,
        },
    };
    let device = Device::connect_engine_through(
        FAR,
        &login(),
        options(22),
        store(),
        &handshake(true),
        &bastion,
    )
    .await
    .expect("the second tunnel opens the session");
    let agreed = device.negotiated().expect("what was agreed").clone();
    device.close().await;
    assert_eq!(agreed.kex, "diffie-hellman-group14-sha1");
    assert_eq!(seen.connections.load(Ordering::SeqCst), 2);
    let jump_seen = jump_seen.lock().unwrap();
    assert_eq!(jump_seen.logins, 1, "the jump server took its login once");
    assert_eq!(jump_seen.tunnels, 2);
}

/// A device with a DSA host key and no other is connected to where the
/// older algorithms are allowed, and the session says it runs on them.
#[tokio::test]
async fn a_device_with_only_a_dsa_host_key_is_reached_with_the_older_algorithms() {
    let offers = Preferred {
        key: Cow::Owned(vec![Algorithm::Dsa]),
        ..Preferred::DEFAULT
    };
    let (port, seen) = serve(offers, dsa_key(), DH_GROUP14).await;
    let device = open(port, true).await.expect("a DSA host key is accepted");
    let agreed = device.negotiated().expect("what was agreed").clone();
    device.close().await;
    assert_eq!(agreed.host_key, "ssh-dss");
    assert!(agreed.older, "{agreed}");
    assert_eq!(seen.connections.load(Ordering::SeqCst), 1);
}

/// Without the older algorithms the same device is offered no DSA: it is
/// said to agree on no host key, with the kind it offers, and no login is
/// sent.
#[tokio::test]
async fn a_dsa_host_key_is_not_offered_without_the_older_algorithms() {
    let offers = Preferred {
        key: Cow::Owned(vec![Algorithm::Dsa]),
        ..Preferred::DEFAULT
    };
    let (port, seen) = serve(offers, dsa_key(), DH_GROUP14).await;
    let refused = refusal(open(port, false).await);
    assert!(refused.error.no_common_algorithm(), "{:?}", refused.error);
    assert_eq!(
        refused.error.device_offers(),
        Some(("host key", vec!["ssh-dss".to_string()]))
    );
    assert!(refused.ssh_answered);
    assert_eq!(seen.logins.load(Ordering::SeqCst), 0);
}

/// A device whose only cipher is `3des-cbc` is connected to where the
/// older algorithms are allowed, and is offered no such cipher without
/// them.
#[tokio::test]
async fn a_device_with_only_3des_is_reached_with_the_older_algorithms_alone() {
    let offers = || Preferred {
        cipher: Cow::Owned(vec![cipher::TRIPLE_DES_CBC]),
        mac: Cow::Owned(vec![mac::HMAC_SHA1]),
        ..Preferred::DEFAULT
    };
    let (port, _) = serve(offers(), ed25519_key(), DH_GROUP14).await;
    let device = open(port, true).await.expect("3des-cbc is spoken");
    let agreed = device.negotiated().expect("what was agreed").clone();
    device.close().await;
    assert_eq!(agreed.cipher, "3des-cbc");
    assert_eq!(agreed.mac, "hmac-sha1");
    assert!(agreed.older, "{agreed}");

    let (port, seen) = serve(offers(), ed25519_key(), DH_GROUP14).await;
    let refused = refusal(open(port, false).await);
    assert!(refused.error.no_common_algorithm(), "{:?}", refused.error);
    assert_eq!(
        refused.error.device_offers(),
        Some(("cipher", vec!["3des-cbc".to_string()]))
    );
    assert_eq!(seen.logins.load(Ordering::SeqCst), 0);
}

/// A server on the loopback that says it is `version`.
async fn serve_as(version: &'static str) -> (u16, Arc<Seen>) {
    let config = Arc::new(server::Config {
        server_id: russh::SshId::Standard(version.into()),
        auth_rejection_time: Duration::from_millis(1),
        keys: vec![ed25519_key()],
        ..Default::default()
    });
    let seen = Arc::new(Seen::default());
    let handler = OldDevice {
        group: DH_GROUP14,
        seen: Arc::clone(&seen),
    };
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (config, handler) = (Arc::clone(&config), handler.clone());
            tokio::spawn(async move {
                let _ = server::run_stream(config, stream, handler).await;
            });
        }
    });
    (port, seen)
}

/// A discovery's session to a server that says it runs on Windows ends
/// before any login, the question of which logins it takes included. The
/// same server is logged in to where the person asked for that, and one
/// that says anything else is logged in to by a discovery.
#[tokio::test]
async fn a_discovery_sends_no_login_to_a_windows_ssh_server() {
    let to = |port: u16, refuse_windows: bool| async move {
        let options = SshOptions {
            refuse_windows,
            ..options(port)
        };
        let (login, handshake) = (login(), handshake(false));
        Device::open_for_engine("127.0.0.1", &login, options, store(), &handshake, None).await
    };
    let (port, seen) = serve_as("SSH-2.0-OpenSSH_for_Windows_9.5").await;
    let refused = refusal(to(port, true).await);
    assert!(
        matches!(refused.error, SshError::WindowsHost { .. }),
        "{}",
        refused.error
    );
    assert!(refused.ssh_answered, "telnet is not tried after it");
    assert_eq!(seen.logins.load(Ordering::SeqCst), 0, "no login was sent");

    to(port, false).await.expect("a person's own").close().await;
    let (port, _) = serve_as("SSH-2.0-Cisco-1.25").await;
    to(port, true).await.expect("a switch").close().await;
}
