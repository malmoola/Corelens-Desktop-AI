//! A device that answered SSH and agreed on none of the newer algorithms is
//! connected to again with the older ones. Should that second connection
//! fail before its own key exchange (refused, or not answered in time), the
//! device has still shown it runs an SSH server: its login never goes to
//! telnet in clear text.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use corelens_catalog::{load_dir, Catalog};
use corelens_collect::run::{collect_device, RunOptions, Target, Transport, ViaHop};
use corelens_collect::session::{Allowed, CollectorSession, Reply, SessionError};
use corelens_collect::sidecar::Auth;
use serde_json::{json, Value};

fn catalogs() -> Vec<Catalog> {
    load_dir(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog")).unwrap()
}

/// The first connection answers and agrees on nothing newer; every later
/// one fails before anything answers.
#[derive(Clone, Default)]
struct OldSwitchThatStopsAnswering {
    opens: Arc<Mutex<Vec<String>>>,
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
        Ok(if first {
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
