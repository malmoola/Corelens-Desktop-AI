//! A terminal session to a device that stops taking what is typed: typing
//! returns, the session goes on being read, and what was typed goes, in
//! order, once the device takes it again.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::server::{self, Auth, Msg, Session};
use russh::{Channel, ChannelId};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Notify;

use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::{Credentials, Secret, Shell, SshOptions};
use corelens_discover::telnet::{ShellLogin, TelnetShell};

/// Only so that a session that hangs fails.
const WAIT: Duration = Duration::from_secs(30);

/// Far more than the sockets between the two hold.
fn paste() -> Vec<u8> {
    (0..8 * 1024 * 1024u32)
        .map(|i| b'a' + (i % 23) as u8)
        .collect()
}

#[derive(Clone)]
struct Busy {
    /// Set off by the test: from then on the device takes input.
    free: Arc<Notify>,
    freed: Arc<Mutex<bool>>,
    received: Arc<Mutex<Vec<u8>>>,
}

impl server::Handler for Busy {
    type Error = russh::Error;

    async fn auth_password(&mut self, _user: &str, _password: &str) -> Result<Auth, Self::Error> {
        Ok(Auth::Accept)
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

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.data(channel, b"SW1#".to_vec())?;
        Ok(())
    }

    async fn data(
        &mut self,
        _channel: ChannelId,
        data: &[u8],
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.received.lock().unwrap().extend_from_slice(data);
        let freed = *self.freed.lock().unwrap();
        if !freed {
            self.free.notified().await;
            *self.freed.lock().unwrap() = true;
        }
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn typing_at_a_busy_ssh_device_returns_and_goes_when_it_takes_more() {
    let key =
        russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519).unwrap();
    let config = Arc::new(server::Config {
        auth_rejection_time: Duration::from_millis(1),
        keys: vec![key],
        ..Default::default()
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let device = Busy {
        free: Arc::new(Notify::new()),
        freed: Arc::default(),
        received: Arc::default(),
    };
    let handler = device.clone();
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let _ = server::run_stream(config, stream, handler).await;
    });
    let credentials = Credentials {
        username: "admin".into(),
        password: Secret::new("not-a-real-password"),
        enable_password: None,
    };
    let options = SshOptions {
        port,
        connect_timeout: WAIT,
        silent_wait: corelens_discover::ssh::SIGN_IN_WAIT,
        prompt_wait: None,
        auth_timeout: WAIT,
        command_timeout: WAIT,
        login_transcript: None,
        support_capture: None,
        refuse_windows: false,
        max_output_bytes: corelens_discover::ssh::DEFAULT_MAX_OUTPUT_BYTES,
    };
    let store = Arc::new(Mutex::new(HostKeyStore::new()));
    let mut shell = Shell::open("127.0.0.1", &credentials, options, store, 80, 24, None)
        .await
        .expect("open a shell");
    assert_eq!(shell.read().await.unwrap(), b"SW1#");

    let typed = paste();
    tokio::time::timeout(WAIT, shell.send(&typed))
        .await
        .expect("typing returns though the device takes nothing")
        .unwrap();
    tokio::time::timeout(WAIT, shell.send(b"\rthe end\r"))
        .await
        .expect("and again")
        .unwrap();
    device.free.notify_one();
    let want = [&typed[..], b"\rthe end\r"].concat();
    let all_there = async {
        while device.received.lock().unwrap().len() < want.len() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::select! {
        more = shell.read() => panic!("the device said nothing more: {more:?}"),
        there = tokio::time::timeout(WAIT, all_there) => there.expect("all of it goes"),
    }
    assert!(
        *device.received.lock().unwrap() == want,
        "what was typed, whole and in order"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn typing_at_a_busy_telnet_device_returns_and_the_device_is_read() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let free = Arc::new(Notify::new());
    let wait_for = Arc::clone(&free);
    let typed = paste();
    let expected = typed.len() + 2;
    let device = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        // Speaks, and reads nothing until it is free.
        socket.write_all(b"SW1#").await.unwrap();
        wait_for.notified().await;
        let mut got = vec![0u8; expected];
        socket.read_exact(&mut got).await.unwrap();
        socket.write_all(b"done").await.unwrap();
        got
    });
    let mut shell = TelnetShell::open("127.0.0.1", port, ShellLogin::Ask, WAIT, WAIT, 80, 24)
        .await
        .unwrap();
    tokio::time::timeout(WAIT, shell.send(&typed))
        .await
        .expect("typing returns though the device takes nothing")
        .unwrap();
    shell.send(b"ab").await.unwrap();
    let said = tokio::time::timeout(WAIT, shell.read())
        .await
        .expect("the device is read meanwhile");
    assert_eq!(said.unwrap(), b"SW1#");
    free.notify_one();
    let said = tokio::time::timeout(WAIT, shell.read())
        .await
        .expect("all of it goes while the session is read");
    assert_eq!(said.unwrap(), b"done");
    let got = device.await.unwrap();
    assert!(
        got == [&typed[..], b"ab"].concat(),
        "what was typed, whole and in order"
    );
}
