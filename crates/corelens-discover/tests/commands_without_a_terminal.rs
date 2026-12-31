//! Drives [`Remote`] against a fake server: a connection that asks for no
//! terminal and no shell, and runs each command on a channel of its own
//! with its input written to it and its two streams read apart.
//!
//! The server here is an SSH server and nothing more: it takes one
//! password, counts what it is asked, and answers a command it knows by
//! returning what it read, which is enough to show what reaches it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::server::{self, Auth, Msg, Session};
use russh::{Channel, ChannelId};

use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::{Credentials, Remote, Running, Secret, SshError, SshOptions, Wrote};

/// Nobody's password: the fake server knows it and nothing else does.
const PASSWORD: &str = "not-a-real-password";

#[derive(Default)]
struct Seen {
    logins: AtomicUsize,
    refused: AtomicUsize,
    terminals: AtomicUsize,
    shells: AtomicUsize,
    commands: Mutex<Vec<String>>,
}

struct Connection {
    seen: Arc<Seen>,
    /// What each channel's command has read so far.
    read: HashMap<ChannelId, (String, Vec<u8>)>,
}

impl server::Handler for Connection {
    type Error = russh::Error;

    async fn auth_password(&mut self, _user: &str, password: &str) -> Result<Auth, Self::Error> {
        if password == PASSWORD {
            self.seen.logins.fetch_add(1, Ordering::SeqCst);
            Ok(Auth::Accept)
        } else {
            self.seen.refused.fetch_add(1, Ordering::SeqCst);
            Ok(Auth::reject())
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
        self.seen.terminals.fetch_add(1, Ordering::SeqCst);
        session.channel_success(channel)?;
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.seen.shells.fetch_add(1, Ordering::SeqCst);
        session.channel_success(channel)?;
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        let line = String::from_utf8_lossy(data).to_string();
        self.seen.commands.lock().unwrap().push(line.clone());
        self.read.insert(channel, (line, Vec::new()));
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        if let Some((_, read)) = self.read.get_mut(&channel) {
            read.extend_from_slice(data);
        }
        Ok(())
    }

    /// The command's input has ended: `shout` writes it back in capitals,
    /// warns on the other stream and ends with 3; `wait` never ends;
    /// anything else is not a command it has.
    async fn channel_eof(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let Some((line, read)) = self.read.remove(&channel) else {
            return Ok(());
        };
        match line.as_str() {
            "shout" => {
                let said = String::from_utf8_lossy(&read).to_uppercase();
                session.data(channel, said.into_bytes())?;
                session.extended_data(channel, 1, b"a warning\n".to_vec())?;
                session.exit_status_request(channel, 3)?;
            }
            "wait" => return Ok(()),
            _ => {
                session.extended_data(channel, 1, b"no such command\n".to_vec())?;
                session.exit_status_request(channel, 127)?;
            }
        }
        session.eof(channel)?;
        session.close(channel)?;
        Ok(())
    }
}

async fn start_server() -> (u16, Arc<Seen>) {
    let key = russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519)
        .expect("generate host key");
    let config = Arc::new(server::Config {
        inactivity_timeout: Some(Duration::from_secs(30)),
        auth_rejection_time: Duration::from_millis(1),
        keys: vec![key],
        ..Default::default()
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Seen::default());
    let all = Arc::clone(&seen);
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let handler = Connection {
                seen: Arc::clone(&all),
                read: HashMap::new(),
            };
            let config = Arc::clone(&config);
            tokio::spawn(async move {
                let _ = server::run_stream(config, stream, handler).await;
            });
        }
    });
    (port, seen)
}

fn login(password: &str) -> Credentials {
    Credentials {
        username: "reader".into(),
        password: Secret::new(password),
        enable_password: None,
    }
}

fn to(port: u16) -> SshOptions {
    SshOptions {
        port,
        ..SshOptions::default()
    }
}

fn store() -> Arc<Mutex<HostKeyStore>> {
    Arc::new(Mutex::new(HostKeyStore::new()))
}

/// Everything a command wrote, each stream apart, and its exit status.
async fn all_of(mut running: Running) -> (String, String, Option<u32>) {
    let (mut out, mut err, mut code) = (Vec::new(), Vec::new(), None);
    loop {
        match running.next(Duration::from_secs(10)).await {
            Wrote::Out(b) => out.extend(b),
            Wrote::Err(b) => err.extend(b),
            Wrote::Exit(c) => code = Some(c),
            Wrote::Closed => break,
            Wrote::Quiet => panic!("the command never ended"),
        }
    }
    running.close().await;
    (
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
        code,
    )
}

#[tokio::test]
async fn a_command_is_given_its_input_and_read_as_two_streams_with_its_status() {
    let (port, seen) = start_server().await;
    let known = store();
    let remote = Remote::connect("127.0.0.1", &login(PASSWORD), to(port), Arc::clone(&known))
        .await
        .unwrap();
    let mut running = remote.start("shout").await.unwrap();
    running.write(b"one line\n").await.unwrap();
    running.write("caf\u{e9}\n".as_bytes()).await.unwrap();
    running.end_input().await.unwrap();
    assert_eq!(
        all_of(running).await,
        (
            "ONE LINE\nCAF\u{c9}\n".to_string(),
            "a warning\n".to_string(),
            Some(3)
        )
    );

    // A second command goes on the same connection, on a channel of its
    // own, and a line the server does not know is answered as it answers.
    assert!(remote.is_open());
    let mut second = remote.start("no-such-thing").await.unwrap();
    second.end_input().await.unwrap();
    let (out, err, code) = all_of(second).await;
    assert_eq!(
        (out.as_str(), err.as_str(), code),
        ("", "no such command\n", Some(127))
    );
    remote.close().await;

    assert_eq!(seen.logins.load(Ordering::SeqCst), 1);
    assert_eq!(seen.refused.load(Ordering::SeqCst), 0);
    assert_eq!(*seen.commands.lock().unwrap(), ["shout", "no-such-thing"]);
    // No terminal and no shell were asked for.
    assert_eq!(seen.terminals.load(Ordering::SeqCst), 0);
    assert_eq!(seen.shells.load(Ordering::SeqCst), 0);
    // The key it showed is remembered.
    assert!(known.lock().unwrap().known("127.0.0.1", port).is_some());
}

#[tokio::test]
async fn a_command_that_writes_nothing_is_quiet_and_not_ended() {
    let (port, _seen) = start_server().await;
    let remote = Remote::connect("127.0.0.1", &login(PASSWORD), to(port), store())
        .await
        .unwrap();
    let mut running = remote.start("wait").await.unwrap();
    running.end_input().await.unwrap();
    assert!(matches!(
        running.next(Duration::from_millis(200)).await,
        Wrote::Quiet
    ));
    // Given up on here, the connection still takes another command.
    running.close().await;
    let mut other = remote.start("shout").await.unwrap();
    other.write(b"still here\n").await.unwrap();
    other.end_input().await.unwrap();
    assert_eq!(all_of(other).await.0, "STILL HERE\n");
    remote.close().await;
}

#[tokio::test]
async fn a_server_whose_key_changed_is_sent_no_login() {
    let (port, seen) = start_server().await;
    let known = store();
    known
        .lock()
        .unwrap()
        .remember("127.0.0.1", port, "SHA256:not-the-key-this-server-shows");
    let refused = Remote::connect("127.0.0.1", &login(PASSWORD), to(port), known)
        .await
        .err()
        .expect("no connection");
    assert!(matches!(refused, SshError::HostKeyChanged(_)), "{refused}");
    assert_eq!(seen.logins.load(Ordering::SeqCst), 0);
    assert_eq!(seen.refused.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_refused_password_is_offered_once() {
    let (port, seen) = start_server().await;
    let refused = Remote::connect("127.0.0.1", &login("another-fixture"), to(port), store())
        .await
        .err()
        .expect("no connection");
    assert!(matches!(refused, SshError::AuthFailed { .. }), "{refused}");
    assert_eq!(seen.logins.load(Ordering::SeqCst), 0);
    assert_eq!(seen.refused.load(Ordering::SeqCst), 1);
    assert!(seen.commands.lock().unwrap().is_empty());
}
