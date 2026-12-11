//! A device behind a jump server, reached through an SSH direct-tcpip
//! channel the jump server opens: nothing is typed on the jump server,
//! and the far device's own host key is checked by this client before
//! any credential is sent to it.
//!
//! Two SSH servers on the loopback. The jump server takes its own login
//! and opens a tunnel to one documentation address only, which it maps to
//! the device server's port; it refuses a session channel, so a client
//! that typed on it would fail. The device server draws a prompt and
//! answers `show version`. Both record what they were sent, so the tests
//! can say which login reached which server and that a refused key sent
//! nothing. Invented names, documentation addresses, obviously fake
//! secrets.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::keys::ssh_key::HashAlg;
use russh::server::{self, Auth, Msg, Session};
use russh::{Channel, ChannelId};

use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::{
    Bastion, Credentials, Device, Handshake, Received, Secret, SshError, SshOptions,
};

/// The address the device has, which only the jump server can reach.
const FAR: &str = "198.51.100.7";

#[derive(Default)]
struct Seen {
    /// Each login offered, as `user:password`.
    logins: Vec<String>,
    /// Each session channel asked for.
    sessions: usize,
    /// Each tunnel asked for, as `host:port`.
    tunnels: Vec<String>,
    /// Everything typed into a shell.
    typed: String,
}

#[derive(Clone)]
struct JumpServer {
    device_port: u16,
    seen: Arc<Mutex<Seen>>,
}

impl server::Handler for JumpServer {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        self.seen
            .lock()
            .unwrap()
            .logins
            .push(format!("{user}:{password}"));
        if user == "jumper" && password == "jump-not-real" {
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
        _c: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _s: &mut Session,
    ) -> Result<(), Self::Error> {
        // Nothing is typed on a jump server: a session is refused.
        self.seen.lock().unwrap().sessions += 1;
        reply
            .reject(russh::ChannelOpenFailure::AdministrativelyProhibited)
            .await;
        Ok(())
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
        self.seen
            .lock()
            .unwrap()
            .tunnels
            .push(format!("{host_to_connect}:{port_to_connect}"));
        if host_to_connect != FAR || port_to_connect != 22 {
            reply
                .reject(russh::ChannelOpenFailure::ConnectFailed)
                .await;
            return Ok(());
        }
        let Ok(mut far) = tokio::net::TcpStream::connect(("127.0.0.1", self.device_port)).await
        else {
            reply
                .reject(russh::ChannelOpenFailure::ConnectFailed)
                .await;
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

#[derive(Clone)]
struct FarDevice {
    seen: Arc<Mutex<Seen>>,
}

impl server::Handler for FarDevice {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        self.seen
            .lock()
            .unwrap()
            .logins
            .push(format!("{user}:{password}"));
        if user == "netops" && password == "device-not-real" {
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
        _c: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _s: &mut Session,
    ) -> Result<(), Self::Error> {
        self.seen.lock().unwrap().sessions += 1;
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
        session.data(channel, b"\r\nedge-1#".to_vec())?;
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let text = String::from_utf8_lossy(data).to_string();
        self.seen.lock().unwrap().typed.push_str(&text);
        let reply = match text.trim() {
            "show version" => "show version\r\nExample OS, Version 1.2.3\r\nedge-1#".to_string(),
            other => format!("{other}\r\nedge-1#"),
        };
        session.data(channel, reply.into_bytes())?;
        Ok(())
    }
}

/// A server with a fresh key on a loopback port; its port and the key's
/// SHA-256 fingerprint as the host-key store writes it.
async fn serve<H: server::Handler + Clone + Send + 'static>(handler: H) -> (u16, String) {
    let key =
        russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519).unwrap();
    let fingerprint = key.public_key().fingerprint(HashAlg::Sha256).to_string();
    let config = Arc::new(server::Config {
        inactivity_timeout: Some(Duration::from_secs(30)),
        auth_rejection_time: Duration::from_millis(1),
        keys: vec![key],
        ..Default::default()
    });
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
    (port, fingerprint)
}

struct Bed {
    jump_port: u16,
    jump_key: String,
    device_key: String,
    jump: Arc<Mutex<Seen>>,
    device: Arc<Mutex<Seen>>,
}

async fn bed() -> Bed {
    let device = Arc::new(Mutex::new(Seen::default()));
    let (device_port, device_key) = serve(FarDevice {
        seen: Arc::clone(&device),
    })
    .await;
    let jump = Arc::new(Mutex::new(Seen::default()));
    let (jump_port, jump_key) = serve(JumpServer {
        device_port,
        seen: Arc::clone(&jump),
    })
    .await;
    Bed {
        jump_port,
        jump_key,
        device_key,
        jump,
        device,
    }
}

fn device_login() -> Credentials {
    Credentials {
        username: "netops".into(),
        password: Secret::new("device-not-real"),
        enable_password: None,
    }
}

fn jump_server(port: u16) -> Bastion {
    Bastion {
        host: "127.0.0.1".into(),
        port,
        credentials: Credentials {
            username: "jumper".into(),
            password: Secret::new("jump-not-real"),
            enable_password: None,
        },
    }
}

fn options() -> SshOptions {
    SshOptions {
        port: 22,
        connect_timeout: Duration::from_secs(5),
        auth_timeout: Duration::from_secs(10),
        command_timeout: Duration::from_secs(10),
        ..SshOptions::default()
    }
}

fn handshake() -> Handshake {
    Handshake {
        legacy: false,
        patience: Duration::from_secs(10),
        keepalive: None,
    }
}

/// Reads the session until `needle` has gone by, or gives up.
async fn read_until(device: &mut Device, needle: &str) -> String {
    let mut seen = String::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), async {
        while !seen.contains(needle) {
            match device.next_bytes(Duration::from_secs(5)).await {
                Received::Data(bytes) => seen.push_str(&String::from_utf8_lossy(&bytes)),
                Received::Quiet => {}
                Received::Closed => break,
            }
        }
    })
    .await;
    seen
}

#[tokio::test]
async fn a_device_behind_a_jump_server_is_reached_through_a_tunnel() {
    let bed = bed().await;
    let store = Arc::new(Mutex::new(HostKeyStore::new()));
    let mut device = Device::connect_engine_through(
        FAR,
        &device_login(),
        options(),
        Arc::clone(&store),
        &handshake(),
        &jump_server(bed.jump_port),
    )
    .await
    .expect("a session on the far device through the jump server");

    assert!(read_until(&mut device, "edge-1#").await.contains("edge-1#"));
    device.send_bytes(b"show version\n").await.unwrap();
    let reply = read_until(&mut device, "Version 1.2.3").await;
    assert!(reply.contains("Example OS, Version 1.2.3"), "{reply:?}");
    device.close().await;

    // Each key is remembered under its own address: the far device's
    // under the address the tunnel went to, checked by this client.
    let store = store.lock().unwrap();
    assert_eq!(store.known(FAR, 22), Some(bed.device_key.clone()));
    assert_eq!(store.known("127.0.0.1", bed.jump_port), Some(bed.jump_key));

    // Each login went only to its own server, and the jump server was
    // asked for a tunnel, never for a session.
    let jump = bed.jump.lock().unwrap();
    assert_eq!(jump.logins, vec!["jumper:jump-not-real".to_string()]);
    assert_eq!(jump.tunnels, vec![format!("{FAR}:22")]);
    assert_eq!(jump.sessions, 0, "nothing is typed on a jump server");
    let far = bed.device.lock().unwrap();
    assert_eq!(far.logins, vec!["netops:device-not-real".to_string()]);
    assert!(far.typed.contains("show version"));
}

#[tokio::test]
async fn a_far_device_presenting_another_key_is_refused_before_its_login_is_sent() {
    let bed = bed().await;
    let store = Arc::new(Mutex::new(HostKeyStore::from_pairs([(
        format!("{FAR}:22"),
        "SHA256:AAAAnotTheKeyThisDeviceHasAAAAAAAAAAAAAAAAAA".to_string(),
    )])));
    let refused = Device::connect_engine_through(
        FAR,
        &device_login(),
        options(),
        Arc::clone(&store),
        &handshake(),
        &jump_server(bed.jump_port),
    )
    .await
    .err()
    .expect("a changed key is refused");
    match &refused {
        SshError::HostKeyChanged(why) => assert!(why.contains(FAR), "{why}"),
        other => panic!("expected a changed host key, got {other:?}"),
    }
    // The tunnel was opened, and nothing of the device's login went down it.
    assert_eq!(bed.jump.lock().unwrap().tunnels.len(), 1);
    let far = bed.device.lock().unwrap();
    assert!(far.logins.is_empty(), "{:?}", far.logins);
    assert_eq!(far.sessions, 0);
    assert!(far.typed.is_empty());
    // And the remembered key stands.
    assert_ne!(
        store.lock().unwrap().known(FAR, 22),
        Some(bed.device_key.clone())
    );
}

#[tokio::test]
async fn a_jump_server_presenting_another_key_is_refused_before_anything_is_sent() {
    let bed = bed().await;
    let store = Arc::new(Mutex::new(HostKeyStore::from_pairs([(
        format!("127.0.0.1:{}", bed.jump_port),
        "SHA256:AAAAnotTheJumpServersKeyAAAAAAAAAAAAAAAAAAAAA".to_string(),
    )])));
    let refused = Device::connect_engine_through(
        FAR,
        &device_login(),
        options(),
        store,
        &handshake(),
        &jump_server(bed.jump_port),
    )
    .await
    .err()
    .expect("a changed key on the jump server is refused");
    assert!(
        matches!(refused, SshError::HostKeyChanged(ref why) if why.contains("127.0.0.1")),
        "{refused:?}"
    );
    let jump = bed.jump.lock().unwrap();
    assert!(jump.logins.is_empty(), "{:?}", jump.logins);
    assert!(jump.tunnels.is_empty());
    assert!(bed.device.lock().unwrap().logins.is_empty());
}

#[tokio::test]
async fn a_tunnel_the_jump_server_will_not_open_says_so_and_sends_nothing_on() {
    let bed = bed().await;
    let store = Arc::new(Mutex::new(HostKeyStore::new()));
    let refused = Device::connect_engine_through(
        "192.0.2.200",
        &device_login(),
        options(),
        Arc::clone(&store),
        &handshake(),
        &jump_server(bed.jump_port),
    )
    .await
    .err()
    .expect("a tunnel refused");
    match &refused {
        SshError::Hop { host, via, reason } => {
            assert_eq!(host, "192.0.2.200");
            assert_eq!(via, "127.0.0.1");
            assert!(reason.contains("tunnel"), "{reason}");
        }
        other => panic!("expected a refused tunnel, got {other:?}"),
    }
    assert!(bed.device.lock().unwrap().logins.is_empty());
    assert_eq!(store.lock().unwrap().known("192.0.2.200", 22), None);
}

#[tokio::test]
async fn the_jump_server_s_own_login_refused_is_named_as_the_jump_server_s() {
    let bed = bed().await;
    let mut wrong = jump_server(bed.jump_port);
    wrong.credentials.password = Secret::new("wrong-not-real");
    let refused = Device::connect_engine_through(
        FAR,
        &device_login(),
        options(),
        Arc::new(Mutex::new(HostKeyStore::new())),
        &handshake(),
        &wrong,
    )
    .await
    .err()
    .expect("the jump server's login refused");
    match &refused {
        SshError::Hop { host, via, reason } => {
            assert_eq!(host, FAR);
            assert_eq!(via, "127.0.0.1");
            assert!(reason.contains("refused"), "{reason}");
        }
        other => panic!("expected the jump server's refusal, got {other:?}"),
    }
    // The device's login was never offered to the jump server.
    let jump = bed.jump.lock().unwrap();
    assert!(
        jump.logins.iter().all(|l| !l.contains("device-not-real")),
        "{:?}",
        jump.logins
    );
    assert!(jump.tunnels.is_empty());
}
