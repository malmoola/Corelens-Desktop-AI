//! A device that answered SSH and agreed on none of the newer algorithms is
//! connected to again with the older ones. Should that second connection
//! fail before its own key exchange (refused, or not answered in time), the
//! device has still shown it runs an SSH server: its login never goes to
//! telnet in clear text.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use corelens_catalog::{load_dir, Catalog};
use corelens_collect::run::{collect_device, RunOptions, Target, Transport, ViaHop};
use corelens_collect::session::{Allowed, Auth, CollectorSession, Reply, SessionError};
use serde_json::{json, Value};

fn catalogs() -> Vec<Catalog> {
    load_dir(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog")).unwrap()
}

/// The first connection answers and agrees on nothing newer; every later
/// one fails before anything answers.
#[derive(Clone, Default)]
struct OldSwitchThatStopsAnswering {
    opens: Arc<Mutex<Vec<String>>>,
    /// The first connection's key exchange starts and does not complete
    /// (a group too small), where it otherwise agrees on no algorithm.
    small_group: bool,
}

impl CollectorSession for OldSwitchThatStopsAnswering {
    async fn open(
        &mut self,
        session: &str,
        _host: &str,
        _port: u16,
        _os: &str,
        _auth: &Auth,
        _spec: &Value,
        _connect_ms: u64,
        _auth_ms: u64,
        _known: Option<&str>,
        transport: &str,
        _via: &[ViaHop],
    ) -> Result<Reply, SessionError> {
        let first = {
            let mut opens = self.opens.lock().unwrap();
            opens.push(transport.to_string());
            opens.len() == 1
        };
        Ok(if first && self.small_group {
            Reply {
                status: "error".into(),
                session: Some(session.into()),
                error: Some("the key exchange did not complete".into()),
                extra: [
                    ("ssh_key_exchange_refused".to_string(), json!(true)),
                    ("ssh_answered".to_string(), json!(true)),
                ]
                .into(),
                ..Default::default()
            }
        } else if first {
            Reply {
                status: "error".into(),
                session: Some(session.into()),
                error: Some("no common key exchange algorithm".into()),
                extra: [
                    ("ssh_no_common_algorithm".to_string(), json!(true)),
                    ("ssh_answered".to_string(), json!(true)),
                ]
                .into(),
                ..Default::default()
            }
        } else {
            Reply {
                status: "timeout".into(),
                session: Some(session.into()),
                error: Some("connection not answered in time".into()),
                ..Default::default()
            }
        })
    }
    async fn run(
        &mut self,
        session: &str,
        _cmd: &Allowed,
        _parser: &str,
        _also: &[String],
        _timeout_ms: u64,
    ) -> Result<Reply, SessionError> {
        Ok(Reply {
            status: "ok".into(),
            session: Some(session.into()),
            ..Default::default()
        })
    }
    async fn switch(
        &mut self,
        session: &str,
        _kind: &str,
        _name: Option<&str>,
    ) -> Result<Reply, SessionError> {
        Ok(Reply {
            status: "ok".into(),
            session: Some(session.into()),
            ..Default::default()
        })
    }
    async fn close(&mut self, session: &str) -> Result<Reply, SessionError> {
        Ok(Reply {
            status: "ok".into(),
            session: Some(session.into()),
            ..Default::default()
        })
    }
    async fn quit(self) {}
}

#[tokio::test]
async fn a_failed_reconnect_with_the_older_algorithms_never_goes_to_telnet() {
    let catalogs = catalogs();
    let mut device = OldSwitchThatStopsAnswering::default();
    let target = Target {
        host: "192.0.2.30".into(),
        port: 22,
        os_hint: Some("cisco_ios".into()),
        transport: Transport::SshThenTelnet,
        ..Default::default()
    };
    let auth = Auth {
        username: "reader".into(),
        password: "not-a-real-password-fixture".into(),
        enable: None,
        private_key: None,
    };
    let run = collect_device(
        &mut device,
        &catalogs,
        &target,
        &auth,
        &RunOptions::default(),
        &corelens_collect::run::Quiet,
    )
    .await;
    let opens = device.opens.lock().unwrap().clone();
    assert_eq!(opens, ["ssh", "ssh_legacy"], "{:?}", run.log);
    assert!(run.failure.is_some(), "{:?}", run.log);
}

fn target() -> Target {
    Target {
        host: "192.0.2.30".into(),
        port: 22,
        os_hint: Some("cisco_ios".into()),
        transport: Transport::SshThenTelnet,
        ..Default::default()
    }
}

fn auth() -> Auth {
    Auth {
        username: "reader".into(),
        password: "not-a-real-password-fixture".into(),
        enable: None,
        private_key: None,
    }
}

/// A device whose key exchange with the newer algorithms started and did
/// not complete (the group it offers is too small) is connected to once
/// more with the older ones allowed, as one that agreed on nothing is: the
/// session engine then leaves the group exchanges out. Its login never
/// goes to telnet, and without the second connection the device was not
/// reached at all unless its address was listed by hand.
#[tokio::test]
async fn a_key_exchange_that_did_not_complete_is_followed_by_the_older_algorithms() {
    let catalogs = catalogs();
    let mut device = OldSwitchThatStopsAnswering {
        small_group: true,
        ..Default::default()
    };
    let run = collect_device(
        &mut device,
        &catalogs,
        &target(),
        &auth(),
        &RunOptions::default(),
        &corelens_collect::run::Quiet,
    )
    .await;
    let opens = device.opens.lock().unwrap().clone();
    assert_eq!(opens, ["ssh", "ssh_legacy"], "{:?}", run.log);
    assert!(
        run.log.iter().any(|l| l
            == "the SSH key exchange with 192.0.2.30 did not complete with the newer algorithms; connecting again with the older ones allowed, which leaves the group exchanges out if it stops there again"),
        "{:?}",
        run.log
    );
    assert!(run.failure.is_some(), "{:?}", run.log);
}

/// In a run that forbids the older algorithms the same device is not
/// connected to again, the log says so, and its login still does not go
/// to telnet.
#[tokio::test]
async fn a_key_exchange_that_did_not_complete_is_not_retried_where_older_ssh_is_forbidden() {
    let catalogs = catalogs();
    let mut device = OldSwitchThatStopsAnswering {
        small_group: true,
        ..Default::default()
    };
    let options = RunOptions {
        forbid_older_ssh: true,
        ..Default::default()
    };
    let run = collect_device(
        &mut device,
        &catalogs,
        &target(),
        &auth(),
        &options,
        &corelens_collect::run::Quiet,
    )
    .await;
    let opens = device.opens.lock().unwrap().clone();
    assert_eq!(opens, ["ssh"], "{:?}", run.log);
    assert!(
        run.log.iter().any(|l| l
            == "the SSH key exchange with 192.0.2.30 did not complete with the newer algorithms; the older ones are not allowed in this run, so it was not connected to again"),
        "{:?}",
        run.log
    );
    assert!(run.failure.is_some(), "{:?}", run.log);
}
