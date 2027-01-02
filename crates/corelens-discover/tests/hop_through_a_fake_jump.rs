//! 1: `Device::hop_to` drives a real channel into a second device.
//!
//! One SSH server stands in for a jump host: on a shell it draws its own
//! prompt; given an `ssh` command it answers the fingerprint question, then a
//! password prompt, then draws the *target's* prompt and answers a couple of
//! that target's commands — exactly the sequence captured when
//! sshing from an SN2010 to a 6200. The test logs in, hops, and checks it
//! landed at the target and can read the target's `show version`.
//!
//! 2: `open_shell_through` does the same for a person: logs in to the jump,
//! works out how that device spells `ssh`, hops, and hands back the channel
//! as an interactive shell on the far device.

use std::sync::Arc;
use std::time::Duration;

use russh::server::{self, Auth, Msg, Session};
use russh::{Channel, ChannelId};

use corelens_discover::hop::{HopDialect, HopError};
use corelens_discover::hostkeys::HostKeyStore;
use corelens_discover::ssh::{
    open_shell_through, Credentials, Device, Secret, SshError, SshOptions,
};

/// How far into the hop this connection has got.
#[derive(Clone, Copy, PartialEq)]
enum Stage {
    AtJump,
    AskedFingerprint,
    AskedPassword,
    AtTarget,
    /// A target that does not take the password: asked for it once.
    Refuses,
    /// And asked for it again. Whatever is typed now is taken as a
    /// password and lets the session in, so a client that types the
    /// password a second time is seen to land.
    RefusedOnce,
    /// The `ssh` client said why it gave up and nothing follows: no
    /// prompt, and no answer to anything typed.
    Silent,
}

#[derive(Clone)]
struct JumpHost {
    stage: Stage,
    /// The target is the one that shows a notice before its login and
    /// after it.
    noticed: bool,
    /// The name of the box a password lets the session into.
    lands: &'static str,
}

/// The key the device at 198.51.100.13 shows.
const FAR_KEY: &str = "SHA256:AAAAfakeAAAAfakeAAAAfakeAAAAfakeAAAAfakeAAA";

/// A notice in words a failed `ssh` also uses.
const NOTICE: &str = "This system is for authorised use only.\r\nAccess denied to anyone else; a connection closed without notice is logged.\r\n";

impl server::Handler for JumpHost {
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
        _c: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _s: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn pty_request(
        &mut self,
        _c: ChannelId,
        _t: &str,
        _cw: u32,
        _rh: u32,
        _pw: u32,
        _ph: u32,
        _m: &[(russh::Pty, u32)],
        _s: &mut Session,
    ) -> Result<(), Self::Error> {
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.data(channel, b"\r\nnetops@leaf-b02:mgmt:~$ ".to_vec())?;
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
        let reply: String = match self.stage {
            Stage::AtJump => {
                if command.starts_with("ssh ") && command.contains("198.51.100.4") {
                    self.stage = Stage::AskedFingerprint;
                    // The echo, then the fingerprint question.
                    format!("{command}\r\nThe authenticity of host '198.51.100.4' can't be established.\r\nED25519 key fingerprint is SHA256:Example.\r\nAre you sure you want to continue connecting (yes/no/[fingerprint])? ")
                } else if command.starts_with("ssh ") && command.contains("198.51.100.13") {
                    self.stage = Stage::AskedFingerprint;
                    format!("{command}\r\nThe authenticity of host '198.51.100.13' can't be established.\r\nED25519 key fingerprint is {FAR_KEY}.\r\nAre you sure you want to continue connecting (yes/no/[fingerprint])? ")
                } else if command.starts_with("ssh ") && command.contains("198.51.100.8") {
                    // A target with a notice before its password question.
                    self.noticed = true;
                    self.stage = Stage::AskedPassword;
                    format!("{command}\r\n{NOTICE}netops@198.51.100.8's password: ")
                } else if command.starts_with("ssh ") && command.contains("198.51.100.9") {
                    self.stage = Stage::Refuses;
                    format!("{command}\r\nnetops@198.51.100.9's password: ")
                } else if command.starts_with("ssh ") && command.contains("198.51.100.10") {
                    // Nothing listens there: the client says so, and the
                    // jump host's own prompt is back.
                    format!("{command}\r\nssh: connect to host 198.51.100.10 port 22: Connection refused\r\nnetops@leaf-b02:mgmt:~$ ")
                } else if command.starts_with("ssh ") && command.contains("198.51.100.11") {
                    self.stage = Stage::Silent;
                    format!("{command}\r\nssh: connect to host 198.51.100.11 port 22: No route to host\r\n")
                } else if command.starts_with("ssh ") && command.contains("198.51.100.12") {
                    // Two boxes on one address: one on 22, one on 2222.
                    self.stage = Stage::AskedPassword;
                    self.lands = if command.contains(" -p 2222 ") {
                        "inner-2222"
                    } else {
                        "outer-22"
                    };
                    format!("{command}\r\nnetops@198.51.100.12's password: ")
                } else if command == "terminal length 0" || command == "no page" {
                    // paging attempts on the jump host before any hop
                    "\r\nnetops@leaf-b02:mgmt:~$ ".into()
                } else {
                    format!("{command}\r\nnetops@leaf-b02:mgmt:~$ ")
                }
            }
            Stage::AskedFingerprint => {
                // Whatever came (the "yes"), move to the password prompt.
                self.stage = Stage::AskedPassword;
                "\r\nWarning: Permanently added '198.51.100.4'.\r\nnetops@198.51.100.4's password: ".into()
            }
            Stage::AskedPassword if self.noticed => {
                // The same notice after the login, then the target's prompt.
                self.stage = Stage::AtTarget;
                format!("\r\n{NOTICE}cx-1# ")
            }
            Stage::AskedPassword => {
                // The password line: land at the target's prompt.
                self.stage = Stage::AtTarget;
                format!("\r\nLast login: 2026-10-06 17:13:33\r\n{}# ", self.lands)
            }
            Stage::Refuses => {
                // Asked again, in no other words: what a network device's
                // own `ssh` does with a password the far end did not take.
                self.stage = Stage::RefusedOnce;
                "\r\nnetops@198.51.100.9's password: ".into()
            }
            Stage::RefusedOnce => {
                self.stage = Stage::AtTarget;
                "\r\ncx-1# ".into()
            }
            Stage::Silent => return Ok(()),
            Stage::AtTarget => match command {
                "exit" => {
                    self.stage = Stage::AtJump;
                    "\r\nnetops@leaf-b02:mgmt:~$ ".into()
                }
                "terminal length 0" => "\r\ncx-1# ".into(),
                "no page" => "\r\ncx-1# ".into(),
                "show version" => "ArubaOS-CX\r\n(c) Copyright 2017-2026 Hewlett Packard Enterprise\r\nVersion : ML.10.18.1002\r\ncx-1# ".into(),
                other => format!("{other}\r\n% Invalid input\r\ncx-1# "),
            },
        };
        session.data(channel, reply.into_bytes())?;
        Ok(())
    }
}

/// Starts the jump host on a port the system picks, and returns the port.
/// Bound once and kept: picked, let go and bound again, another program
/// could be handed it in between.
async fn start() -> u16 {
    let key =
        russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519).unwrap();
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
            let config = Arc::clone(&config);
            tokio::spawn(async move {
                let _ = server::run_stream(
                    config,
                    stream,
                    JumpHost {
                        stage: Stage::AtJump,
                        noticed: false,
                        lands: "cx-1",
                    },
                )
                .await;
            });
        }
    });
    port
}

#[tokio::test]
async fn a_device_hops_from_a_jump_host_into_the_next_device() {
    let port = start().await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let creds = Credentials {
        username: "netops".into(),
        password: Secret::new("correct-horse"),
        enable_password: None,
    };
    let options = SshOptions {
        port,
        connect_timeout: Duration::from_secs(5),
        auth_timeout: Duration::from_secs(10),
        command_timeout: Duration::from_secs(10),
        ..SshOptions::default()
    };

    // Log in to the jump host.
    let mut device = Device::connect("127.0.0.1", &creds, options, store, None)
        .await
        .expect("login to the jump host");
    assert_eq!(device.hostname(), "leaf-b02");

    // Hop from it into the next device over its own OpenSSH.
    device
        .hop_to(
            HopDialect::OpenSsh,
            "netops",
            "198.51.100.4",
            &Secret::new("correct-horse"),
            None,
        )
        .await
        .expect("the hop lands");
    assert_eq!(
        device.hostname(),
        "cx-1",
        "we are at the target's prompt now"
    );

    // And we can drive the target: its banner reads as AOS-CX.
    let version = device.run("show version").await.expect("run on the target");
    assert!(
        version.contains("ArubaOS-CX") && version.contains("ML.10.18.1002"),
        "{version:?}"
    );
}

#[tokio::test]
async fn a_hop_to_a_dead_address_fails_with_a_reason() {
    let port = start().await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let creds = Credentials {
        username: "netops".into(),
        password: Secret::new("correct-horse"),
        enable_password: None,
    };
    let options = SshOptions {
        port,
        connect_timeout: Duration::from_secs(5),
        auth_timeout: Duration::from_secs(3),
        command_timeout: Duration::from_secs(3),
        ..SshOptions::default()
    };
    let mut device = Device::connect("127.0.0.1", &creds, options, store, None)
        .await
        .unwrap();
    // The jump host only knows how to reach 198.51.100.4; anything else just
    // echoes back its own prompt, so the hop never lands and times out with a
    // hop error naming the device it could not reach.
    let err = device
        .hop_to(
            HopDialect::OpenSsh,
            "netops",
            "10.0.0.99",
            &Secret::new("x"),
            None,
        )
        .await
        .unwrap_err();
    assert!(
        matches!(err, corelens_discover::ssh::SshError::Hop { .. }),
        "{err:?}"
    );
    assert!(err.to_string().contains("10.0.0.99"), "{err}");
}

/// Reads the shell until `needle` has gone by, or gives up.
async fn read_until(shell: &mut corelens_discover::ssh::Shell, needle: &str) -> String {
    let mut seen = String::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), async {
        while !seen.contains(needle) {
            match shell.read().await {
                Some(bytes) => seen.push_str(&String::from_utf8_lossy(&bytes)),
                None => break,
            }
        }
    })
    .await;
    seen
}

#[tokio::test]
async fn a_shell_opened_through_a_jump_is_a_shell_on_the_far_device() {
    let port = start().await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    // The first login is refused by the jump; the second is the one that
    // gets in, and so the one the hop is made with.
    let logins = [
        Credentials {
            username: "netops".into(),
            password: Secret::new("not-this-one"),
            enable_password: None,
        },
        Credentials {
            username: "netops".into(),
            password: Secret::new("correct-horse"),
            enable_password: None,
        },
    ];
    let options = SshOptions {
        port,
        connect_timeout: Duration::from_secs(5),
        auth_timeout: Duration::from_secs(10),
        command_timeout: Duration::from_secs(10),
        ..SshOptions::default()
    };

    let (mut shell, landed, taken) = open_shell_through(
        "127.0.0.1",
        &logins,
        "198.51.100.4",
        22,
        options,
        store,
        120,
        40,
        None,
    )
    .await
    .expect("a shell through the jump host");
    assert_eq!(landed, "cx-1", "the name of the device the shell is on");
    assert_eq!(taken, 1, "the login that got in is the second");
    assert_eq!(
        shell.host(),
        "198.51.100.4",
        "and the session is the far device's, not the jump's"
    );

    // The far device drew its prompt while the login was read, and draws it
    // no second time until something is typed: the session starts with it,
    // and with no trace of the password.
    let first = read_until(&mut shell, "cx-1#").await;
    assert!(first.trim_end().ends_with("cx-1#"), "{first:?}");
    assert!(!first.contains("correct-horse"), "{first:?}");

    // Raw bytes in, the far device's own answer out.
    shell
        .send(b"show version\n")
        .await
        .expect("typing into the far device");
    let seen = read_until(&mut shell, "ML.10.18.1002").await;
    assert!(
        seen.contains("ArubaOS-CX") && seen.contains("ML.10.18.1002"),
        "{seen:?}"
    );
}

/// A target whose SSH answers on another port than 22 is reached on it: the
/// command typed on the device passed through carries the port, and the box
/// that answers on 22 at the same address is not the one landed on.
#[tokio::test]
async fn a_shell_through_a_neighbour_reaches_the_target_on_its_own_port() {
    let port = start().await;
    let logins = [Credentials {
        username: "netops".into(),
        password: Secret::new("correct-horse"),
        enable_password: None,
    }];
    for (target_port, name) in [(2222, "inner-2222"), (22, "outer-22")] {
        let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
        let options = SshOptions {
            port,
            connect_timeout: Duration::from_secs(5),
            auth_timeout: Duration::from_secs(10),
            command_timeout: Duration::from_secs(10),
            ..SshOptions::default()
        };
        let (mut shell, landed, _) = open_shell_through(
            "127.0.0.1",
            &logins,
            "198.51.100.12",
            target_port,
            options,
            store,
            120,
            40,
            None,
        )
        .await
        .expect("a shell through the jump host");
        assert_eq!(landed, name);
        let first = read_until(&mut shell, name).await;
        assert!(first.contains(name), "its prompt, nothing typed: {first:?}");
    }
}

/// The target's address is typed into the jump device's command line. One
/// that holds more than an address (a `;` and a command, a line break and a
/// command) was typed there as it stood, and what followed the address ran
/// on the device passed through, under the engineer's login.
#[tokio::test]
async fn a_target_that_is_not_an_address_is_never_typed_on_the_device_passed_through() {
    let port = start().await;
    let logins = [Credentials {
        username: "netops".into(),
        password: Secret::new("correct-horse"),
        enable_password: None,
    }];
    for target in [
        "198.51.100.4; touch /tmp/x",
        "198.51.100.4\nreload",
        "198.51.100.4 && reboot",
        "$(reboot)198.51.100.4",
        "-oProxyCommand=x 198.51.100.4",
    ] {
        let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
        let options = SshOptions {
            port,
            connect_timeout: Duration::from_secs(5),
            auth_timeout: Duration::from_secs(3),
            command_timeout: Duration::from_secs(3),
            ..SshOptions::default()
        };
        let err = match open_shell_through(
            "127.0.0.1",
            &logins,
            target,
            22,
            options,
            store,
            120,
            40,
            None,
        )
        .await
        {
            Ok(_) => panic!("{target:?} was typed on the jump device and a session opened"),
            Err(e) => e,
        };
        assert!(matches!(err, SshError::Hop { .. }), "{target:?}: {err:?}");
        assert!(
            err.to_string().contains("not an address"),
            "{target:?}: {err}"
        );
    }
    // A user name is typed there too.
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let options = SshOptions {
        port,
        connect_timeout: Duration::from_secs(5),
        auth_timeout: Duration::from_secs(3),
        command_timeout: Duration::from_secs(3),
        ..SshOptions::default()
    };
    let device = Device::connect("127.0.0.1", &logins[0], options, store, None)
        .await
        .unwrap();
    let mut device = device;
    let err = device
        .hop_to(
            HopDialect::OpenSsh,
            "netops; reboot",
            "198.51.100.4",
            &Secret::new("correct-horse"),
            None,
        )
        .await
        .unwrap_err();
    assert!(
        matches!(err, SshError::Hop { .. }) && err.to_string().contains("user name"),
        "{err}"
    );
    // And the session is still the jump's own, with nothing typed into it.
    assert_eq!(device.hostname(), "leaf-b02");
}

#[tokio::test]
async fn a_jump_that_cannot_reach_the_target_says_which_device_it_could_not_reach() {
    let port = start().await;
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let logins = [Credentials {
        username: "netops".into(),
        password: Secret::new("correct-horse"),
        enable_password: None,
    }];
    let options = SshOptions {
        port,
        connect_timeout: Duration::from_secs(5),
        auth_timeout: Duration::from_secs(3),
        command_timeout: Duration::from_secs(3),
        ..SshOptions::default()
    };
    let err = match open_shell_through(
        "127.0.0.1",
        &logins,
        "10.0.0.99",
        22,
        options,
        store,
        120,
        40,
        None,
    )
    .await
    {
        Ok(_) => panic!("there is no such device behind the jump"),
        Err(e) => e,
    };
    assert!(matches!(err, SshError::Hop { .. }), "{err:?}");
    assert!(err.to_string().contains("10.0.0.99"), "{err}");
}

/// The jump host, logged in to, with the hop's own deadline far enough
/// away that only what the hop reads can end it sooner.
async fn at_the_jump_host() -> Device {
    at_the_jump_host_with(Arc::new(std::sync::Mutex::new(HostKeyStore::new()))).await
}

async fn at_the_jump_host_with(store: Arc<std::sync::Mutex<HostKeyStore>>) -> Device {
    let port = start().await;
    let creds = Credentials {
        username: "netops".into(),
        password: Secret::new("correct-horse"),
        enable_password: None,
    };
    let options = SshOptions {
        port,
        connect_timeout: Duration::from_secs(5),
        auth_timeout: Duration::from_secs(20),
        command_timeout: Duration::from_secs(20),
        ..SshOptions::default()
    };
    Device::connect("127.0.0.1", &creds, options, store, None)
        .await
        .expect("login to the jump host")
}

/// Why a hop to `address` from the jump host did not land, and how long
/// it took to say so.
async fn refused_hop(address: &str) -> (String, Duration) {
    let mut device = at_the_jump_host().await;
    let started = std::time::Instant::now();
    let err = device
        .hop_to(
            HopDialect::OpenSsh,
            "netops",
            address,
            &Secret::new("correct-horse"),
            None,
        )
        .await
        .expect_err("the hop does not land");
    let waited = started.elapsed();
    match err {
        SshError::Hop { host, reason, .. } => {
            assert_eq!(host, address);
            (reason, waited)
        }
        other => panic!("{other:?}"),
    }
}

/// A next device whose notice says "access denied" and "connection closed",
/// before its password question and again after the login, is hopped into:
/// the words are a notice where its question or its prompt follows them.
#[tokio::test]
async fn a_notice_that_reads_as_a_failure_does_not_fail_the_hop() {
    let mut device = at_the_jump_host().await;
    device
        .hop_to(
            HopDialect::OpenSsh,
            "netops",
            "198.51.100.8",
            &Secret::new("correct-horse"),
            None,
        )
        .await
        .expect("the notice is not a failure");
    assert_eq!(device.hostname(), "cx-1");
    let version = device.run("show version").await.expect("run on the target");
    assert!(version.contains("ML.10.18.1002"), "{version:?}");
}

/// A next device that asks for the password again did not take it: the
/// hop fails as a refused login at once, where it used to wait out its
/// whole time for a prompt, and the password is not typed a second time
/// (the jump host would have let a second one in).
#[tokio::test]
async fn a_password_asked_for_again_fails_the_hop_and_is_typed_once() {
    let (reason, waited) = refused_hop("198.51.100.9").await;
    assert_eq!(reason, HopError::Rejected.describe());
    assert!(waited < Duration::from_secs(8), "waited {waited:?}");
}

/// A password refused on the port the hop named is not typed again on 22:
/// something answered on that port, and what is on 22 can be another box.
#[tokio::test]
async fn a_login_refused_on_a_named_port_is_not_tried_on_22() {
    let mut device = at_the_jump_host().await;
    let err = device
        .hop_typing(
            HopDialect::OpenSsh
                .ssh_command_in_run("netops", "198.51.100.9", 2222, Default::default())
                .0,
            2222,
            "netops",
            "198.51.100.9",
            &Secret::new("correct-horse"),
            None,
        )
        .await
        .expect_err("the hop does not land");
    match err {
        SshError::Hop { reason, .. } => assert_eq!(reason, HopError::Rejected.describe()),
        other => panic!("{other:?}"),
    }
}

/// What the client says when nothing listens is the failure once the jump
/// host's own prompt is back, without waiting for the deadline.
#[tokio::test]
async fn a_refused_connection_fails_the_hop_when_the_prompt_is_back() {
    let (reason, waited) = refused_hop("198.51.100.10").await;
    assert_eq!(reason, HopError::Unreachable.describe());
    assert!(waited < Duration::from_secs(8), "waited {waited:?}");
}

/// Where the client says why it gave up and no prompt follows, the hop is
/// given up on as that failure after a short wait, not at its deadline
/// forty seconds on, and not as a prompt that never came.
#[tokio::test]
async fn a_failure_no_prompt_follows_is_given_up_on_after_a_short_wait() {
    let (reason, waited) = refused_hop("198.51.100.11").await;
    assert_eq!(reason, HopError::Unreachable.describe());
    assert!(
        waited < corelens_discover::hop::SETTLE + Duration::from_secs(10),
        "waited {waited:?}"
    );
}

/// The key a device shows when it is hopped to is remembered, and another
/// one shown later ends the hop before the password is typed.
#[tokio::test]
async fn a_changed_key_at_the_far_end_of_a_hop_ends_it() {
    let store = Arc::new(std::sync::Mutex::new(HostKeyStore::new()));
    let secret = Secret::new("correct-horse");
    let mut first = at_the_jump_host_with(Arc::clone(&store)).await;
    first
        .hop_to(
            HopDialect::OpenSsh,
            "netops",
            "198.51.100.13",
            &secret,
            None,
        )
        .await
        .expect("a first meeting lands");
    let kept: Vec<(String, String)> = store
        .lock()
        .unwrap()
        .entries()
        .map(|(h, k)| (h.to_string(), k.to_string()))
        .collect();
    assert!(
        kept.iter()
            .any(|(h, k)| h.contains("198.51.100.13") && k == FAR_KEY),
        "{kept:?}"
    );

    // The same device, remembered with another key.
    let other = "SHA256:BBBBfakeBBBBfakeBBBBfakeBBBBfakeBBBBfakeBBB";
    let changed = Arc::new(std::sync::Mutex::new(HostKeyStore::from_pairs(
        kept.into_iter().map(|(h, k)| {
            let k = if k == FAR_KEY { other.to_string() } else { k };
            (h, k)
        }),
    )));
    let mut second = at_the_jump_host_with(changed).await;
    let err = second
        .hop_to(
            HopDialect::OpenSsh,
            "netops",
            "198.51.100.13",
            &secret,
            None,
        )
        .await
        .expect_err("a changed key is refused");
    assert!(err.to_string().contains("198.51.100.13"), "{err}");
    assert!(matches!(err, SshError::HostKeyChanged(_)), "{err}");
    assert_eq!(second.hostname(), "leaf-b02");
}
