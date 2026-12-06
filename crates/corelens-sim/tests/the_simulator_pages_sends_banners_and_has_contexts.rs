//! Over SSH, as a client meets them: a banner before the login and one
//! after it, a pager that stops a reply until a key is pressed, and a
//! context entered and left, on the simulated firewalls of
//! `networks/firewall-contexts` and a paging campus switch. Then the real
//! Python sidecar collects those firewalls, entering each VDOM the FortiGate
//! lists and reading each one's own rows.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use corelens_catalog::load_dir;
use corelens_collect::run::{collect_device, Quiet, RunOptions, Target};
use corelens_collect::sidecar::{Auth, Sidecar, SidecarLocation};
use corelens_sim::{Network, Simulator};
use russh::client::{self, Handle};
use russh::keys::PublicKeyOrCertificate;
use russh::{Channel, ChannelMsg};

fn networks() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("networks")
}

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A bare client that keeps the banner the server sent before the login.
struct Client {
    banner: Arc<Mutex<String>>,
}

impl client::Handler for Client {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        _key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        // Loopback only, to the simulator this test started.
        Ok(true)
    }

    async fn auth_banner(
        &mut self,
        banner: &str,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        self.banner.lock().unwrap().push_str(banner);
        Ok(())
    }
}

struct Shell {
    _handle: Handle<Client>,
    channel: Channel<client::Msg>,
    before_login: String,
}

async fn shell(address: &str, port: u16) -> Shell {
    let banner = Arc::new(Mutex::new(String::new()));
    let mut handle = client::connect(
        Arc::new(client::Config::default()),
        (address, port),
        Client {
            banner: Arc::clone(&banner),
        },
    )
    .await
    .unwrap();
    let auth = handle
        .authenticate_password("sim", "not-a-real-password")
        .await
        .unwrap();
    assert!(matches!(auth, client::AuthResult::Success), "{auth:?}");
    let channel = handle.channel_open_session().await.unwrap();
    channel
        .request_pty(false, "xterm", 200, 24, 0, 0, &[])
        .await
        .unwrap();
    channel.request_shell(false).await.unwrap();
    let before_login = banner.lock().unwrap().clone();
    Shell {
        _handle: handle,
        channel,
        before_login,
    }
}

impl Shell {
    /// What arrives until the text ends with `end`.
    async fn until(&mut self, end: &str) -> String {
        let mut got = String::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while !got.ends_with(end) {
            let msg = tokio::time::timeout_at(deadline, self.channel.wait())
                .await
                .unwrap_or_else(|_| panic!("no {end:?} after {got:?}"));
            match msg {
                Some(ChannelMsg::Data { data }) => got.push_str(&String::from_utf8_lossy(&data)),
                Some(_) => {}
                None => panic!("the channel closed after {got:?}"),
            }
        }
        got
    }

    async fn send(&self, text: &str) {
        self.channel
            .data_bytes(text.as_bytes().to_vec())
            .await
            .unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_banner_comes_before_the_login_and_another_after_it() {
    let net = Network::load(networks().join("firewall-contexts")).unwrap();
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let mut asa = shell("127.41.1.2", sim.port()).await;
    assert!(
        asa.before_login.contains("Authorised access only"),
        "{:?}",
        asa.before_login
    );
    let greeting = asa.until("ASA-MC#").await;
    assert!(
        greeting.contains("This is a simulated ASA."),
        "{greeting:?}"
    );
    assert!(
        !greeting.contains("Authorised access only"),
        "the pre-login banner is not shown again: {greeting:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_paging_switch_stops_at_more_until_a_key_and_terminal_length_0_stops_it() {
    let net = Network::load(networks().join("campus"))
        .unwrap()
        .paging_on();
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let mut sw = shell("127.31.1.11", sim.port()).await;
    sw.until("DIST-1#").await;
    sw.send("show version\r").await;
    let first = sw.until(" --More-- ").await;
    assert_eq!(
        first.matches("\r\n").count(),
        25,
        "the echo's line end, then a page of 24 lines: {first:?}"
    );
    sw.send(" ").await;
    let rest = sw.until("DIST-1#").await;
    assert!(
        rest.starts_with("\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08          \x08"),
        "the marker is wiped: {rest:?}"
    );
    sw.send("terminal length 0\r").await;
    sw.until("DIST-1#").await;
    sw.send("show version\r").await;
    let whole = sw.until("DIST-1#").await;
    assert!(!whole.contains("--More--"), "{whole:?}");
    assert_eq!(
        sim.paged()
            .iter()
            .map(|a| a.command.as_str())
            .collect::<Vec<_>>(),
        ["show version"]
    );
}

/// An exec channel has no terminal, so nothing pages on it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_command_over_an_exec_channel_is_never_paged() {
    let net = Network::load(networks().join("campus"))
        .unwrap()
        .paging_on();
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let mut handle = client::connect(
        Arc::new(client::Config::default()),
        ("127.31.1.11", sim.port()),
        Client {
            banner: Arc::new(Mutex::new(String::new())),
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        handle
            .authenticate_password("sim", "not-a-real-password")
            .await
            .unwrap(),
        client::AuthResult::Success
    ));
    let mut channel = handle.channel_open_session().await.unwrap();
    channel.exec(true, "show version").await.unwrap();
    let mut got = String::new();
    while let Some(msg) = tokio::time::timeout(Duration::from_secs(10), channel.wait())
        .await
        .unwrap()
    {
        if let ChannelMsg::Data { data } = msg {
            got.push_str(&String::from_utf8_lossy(&data));
        }
    }
    assert!(
        got.lines().count() > 24 && !got.contains("--More--"),
        "{got:?}"
    );
    assert!(sim.paged().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_firewall_enters_a_context_it_has_and_answers_from_it() {
    let net = Network::load(networks().join("firewall-contexts")).unwrap();
    let sim = Simulator::start(&net, None, 0).await.unwrap();

    let mut asa = shell("127.41.1.2", sim.port()).await;
    asa.until("ASA-MC#").await;
    asa.send("changeto context CUST-A\r").await;
    asa.until("ASA-MC/CUST-A#").await;
    asa.send("show nameif\r").await;
    let nameif = asa.until("ASA-MC/CUST-A#").await;
    assert!(
        nameif.contains("inside") && !nameif.contains("management"),
        "{nameif:?}"
    );
    asa.send("changeto system\r").await;
    asa.until("\r\nASA-MC#").await;

    let mut pa = shell("127.41.1.3", sim.port()).await;
    pa.until("sim@PA-MV> ").await;
    pa.send("set system setting target-vsys vsys2\r").await;
    pa.until("sim@PA-MV(vsys2)> ").await;
    pa.send("show running security-policy\r").await;
    let rules = pa.until("sim@PA-MV(vsys2)> ").await;
    assert!(
        rules.contains("lab-to-internet") && !rules.contains("trust-to-internet-web"),
        "{rules:?}"
    );

    let mut fgt = shell("127.41.1.1", sim.port()).await;
    let greeting = fgt.until("FGT-VD # ").await;
    assert!(
        greeting.contains("This is a simulated FortiGate."),
        "{greeting:?}"
    );
    fgt.send("config vdom\r").await;
    fgt.until("FGT-VD (vdom) # ").await;
    fgt.send("edit BRANCH\r").await;
    fgt.until("FGT-VD (BRANCH) # ").await;
    fgt.send("show firewall policy\r").await;
    let policy = fgt.until("FGT-VD (BRANCH) # ").await;
    assert!(
        policy.contains("BRANCH-to-Internet") && !policy.contains("LAN-to-Internet"),
        "{policy:?}"
    );
    fgt.send("end\r").await;
    fgt.until("FGT-VD # ").await;
}

fn dev_sidecar() -> Option<SidecarLocation> {
    let templates = repo().join("resources/templates/ntc");
    if let Ok(python) = std::env::var("CORELENS_SIDECAR_PYTHON") {
        let cwd = std::env::var("CORELENS_SIDECAR_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| repo().join("sidecar"));
        return Some(SidecarLocation {
            python: PathBuf::from(python),
            cwd,
            templates_dir: templates,
        });
    }
    let venv = repo().join("sidecar/.venv/bin/python");
    venv.exists().then(|| SidecarLocation {
        python: venv,
        cwd: repo().join("sidecar"),
        templates_dir: templates,
    })
}

/// The sidecar finds the FortiGate's two VDOMs, runs each per-VDOM step in
/// each, and reads each VDOM's own policy and routes; the ASA's contexts
/// and the Palo Alto's virtual systems are found. Needs the development
/// sidecar; without one it says so and passes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_sidecar_reads_each_vdom_of_a_simulated_fortigate() {
    let Some(location) = dev_sidecar() else {
        eprintln!("skipped: no development sidecar (sidecar/.venv or CORELENS_SIDECAR_PYTHON)");
        return;
    };
    let net = Network::load(networks().join("firewall-contexts")).unwrap();
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let catalogs = load_dir(&repo().join("resources/catalog")).unwrap();
    let mut sidecar = Sidecar::spawn(&location).await.expect("the sidecar starts");
    let auth = Auth {
        username: "sim".into(),
        password: "not-a-real-password".into(),
        enable: Some("not-a-real-enable".into()),
        private_key: None,
    };
    let mut runs = Vec::new();
    for host in ["127.41.1.1", "127.41.1.2", "127.41.1.3"] {
        let target = Target {
            host: host.into(),
            port: sim.port(),
            os_hint: None,
            role_override: None,
            known_host_key: None,
            transport: Default::default(),
            via: Vec::new(),
        };
        runs.push(
            collect_device(
                &mut sidecar,
                &catalogs,
                &target,
                &auth,
                &RunOptions::default(),
                &Quiet,
            )
            .await,
        );
    }
    sidecar.quit().await;

    let fgt = &runs[0];
    assert_eq!(fgt.failure, None, "{:?}", fgt.log);
    assert_eq!(
        (fgt.context_kind.as_deref(), fgt.contexts.clone()),
        (Some("vdom"), vec!["BRANCH".to_string(), "root".to_string()])
    );
    let rows_in = |cmd: &str, vdom: &str| {
        let r = fgt
            .results
            .iter()
            .find(|r| r.step.cmd == cmd && r.step.context.as_ref().is_some_and(|(_, n)| n == vdom))
            .unwrap_or_else(|| panic!("`{cmd}` was not run in {vdom}"));
        assert_eq!(
            r.outcome.status, "ok",
            "`{cmd}` in {vdom}: {:?}",
            r.outcome.error
        );
        r.outcome.rows.len()
    };
    assert_eq!(
        (
            rows_in("show firewall policy", "root"),
            rows_in("show firewall policy", "BRANCH")
        ),
        (3, 1)
    );
    assert!(
        rows_in("get router info routing-table all", "root")
            > rows_in("get router info routing-table all", "BRANCH")
    );
    assert_eq!(rows_in("get router info routing-table all", "BRANCH"), 3);

    let asa = &runs[1];
    assert_eq!(asa.failure, None, "{:?}", asa.log);
    assert!(
        asa.contexts.contains(&"admin".to_string()) && asa.contexts.contains(&"CUST-A".to_string()),
        "{:?}",
        asa.contexts
    );
    let pa = &runs[2];
    assert_eq!(pa.failure, None, "{:?}", pa.log);
    assert_eq!(pa.contexts, vec!["vsys1".to_string(), "vsys2".to_string()]);

    // Entering a VDOM is the only configuration word a reading session typed.
    let typed: Vec<String> = sim
        .asked()
        .iter()
        .filter(|a| a.command.starts_with("config ") || a.command.starts_with("edit "))
        .map(|a| a.command.clone())
        .filter(|c| {
            !matches!(
                c.as_str(),
                "config vdom" | "config global" | "edit root" | "edit BRANCH"
            )
        })
        .collect();
    assert!(typed.is_empty(), "{typed:?}");
}
