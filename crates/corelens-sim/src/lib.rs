//! A simulated network for development and tests.
//!
//! Every simulated device is an SSH server on its own loopback address
//! (or, where its `transport` says so, a telnet server on the same port,
//! `telnet.rs`)
//! (all of 127.0.0.0/8 answers on Linux and Windows), answering each
//! command from recorded text (`network.rs`), so every engine that reaches a
//! device — the crawl, the collector through its session, Diagnose, the AI's
//! show command, the change pipeline, the terminal — reaches a simulated one
//! the same way, by address. Nothing here opens a connection to anything:
//! it only listens, on loopback.
//!
//! ```no_run
//! # async fn f() -> Result<(), Box<dyn std::error::Error>> {
//! let net = corelens_sim::Network::load("crates/corelens-sim/networks/campus")?;
//! let scenario = net.scenario("vlan-missing-on-trunk")?;
//! let sim = corelens_sim::Simulator::start(&net, Some(&scenario), 0).await?;
//! // … point an engine at the addresses in `net`, on `sim.port()` …
//! let asked = sim.asked(); // every command each device was sent
//! # Ok(()) }
//! ```

pub mod console;
pub mod effects;
pub mod network;
pub mod platform;
pub mod telnet;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::keys::PrivateKey;
use russh::server::{self, Auth, Msg, Session};
use russh::{Channel, ChannelId};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

pub use console::{Asked, Console};
pub use effects::{Alongside, Effect, Effects, MoveKind, Moves};
pub use network::{Device, Expect, LoadError, Network, Override, Reach, Scenario};
pub use platform::Platform;
pub use telnet::TelnetLogin;

/// Every command every device was sent, in order.
pub type Journal = Arc<Mutex<Vec<Asked>>>;

/// The configuration lines each finished session typed: (device, lines).
pub(crate) type Configured = Arc<Mutex<Vec<(String, Vec<String>)>>>;

/// A host key that stays the same for a device across runs, so an engine
/// that remembers host keys sees the same device each time. Derived from the
/// network's and the device's names; not secret, and only ever used on
/// loopback.
fn host_key(network: &str, device: &str) -> PrivateKey {
    let mut seed = [0u8; 32];
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for (i, chunk) in seed.chunks_mut(8).enumerate() {
        for b in network
            .bytes()
            .chain([0u8])
            .chain(device.bytes())
            .chain([i as u8])
        {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        chunk.copy_from_slice(&h.to_le_bytes());
    }
    PrivateKey::from(Ed25519Keypair::from_seed(&seed))
}

#[derive(Clone)]
struct Handler {
    device: Arc<Device>,
    refuse: bool,
    journal: Journal,
    paged: Journal,
    user: String,
    consoles: HashMap<ChannelId, Arc<Mutex<Console>>>,
    /// Sessions that ended, with what they configured, for the change
    /// pipeline's tests to read.
    configured: Configured,
    /// What configuration lines do, shared by every device's sessions.
    effects: Arc<Effects>,
    /// The devices that are up, which a device's own `ssh` reaches.
    neighbours: Arc<Vec<Arc<Device>>>,
    /// Each SSH password offered, by device name.
    ssh_logins: Arc<Mutex<Vec<String>>>,
}

impl Handler {
    fn console(&self, channel: ChannelId) -> Option<Arc<Mutex<Console>>> {
        self.consoles.get(&channel).cloned()
    }

    fn keep_configured(&self, console: &Console) {
        if !console.configured.is_empty() {
            if let Ok(mut c) = self.configured.lock() {
                c.push((self.device.spec.name.clone(), console.configured.clone()));
            }
        }
    }
}

impl server::Handler for Handler {
    type Error = russh::Error;

    /// The device's pre-login banner, sent before the client authenticates.
    async fn authentication_banner(&mut self) -> Result<Option<String>, Self::Error> {
        Ok(self.device.spec.login_banner.as_deref().map(|b| {
            if b.ends_with('\n') {
                b.to_string()
            } else {
                format!("{b}\n")
            }
        }))
    }

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        if let Ok(mut l) = self.ssh_logins.lock() {
            l.push(self.device.spec.name.clone());
        }
        // RouterOS takes terminal options after a `+` on the user name.
        let (name, _) = self.device.spec.platform.login(user);
        if !self.refuse
            && name == self.device.login.username
            && password == self.device.login.password
        {
            self.user = user.to_string();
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
        channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        let console = Console::new(
            Arc::clone(&self.device),
            &self.user,
            Arc::clone(&self.journal),
        )
        .with_effects(Arc::clone(&self.effects))
        .with_paged(Arc::clone(&self.paged))
        .with_neighbours(Arc::clone(&self.neighbours));
        self.consoles
            .insert(channel.id(), Arc::new(Mutex::new(console)));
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
        session.channel_success(channel)?;
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        if let Some(console) = self.console(channel) {
            let greeting = console.lock().map(|mut c| c.greeting()).unwrap_or_default();
            session.data(channel, greeting)?;
        }
        Ok(())
    }

    /// One command over an exec channel: its reply, then the channel closes.
    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        let Some(console) = self.console(channel) else {
            return Ok(());
        };
        let reply = {
            let Ok(mut c) = console.lock() else {
                return Ok(());
            };
            c.without_pager();
            let mut line = data.to_vec();
            line.push(b'\n');
            let out = c.input(&line);
            // The echo and the prompt belong to a shell, not to exec.
            let text = String::from_utf8_lossy(&out).to_string();
            let body = text
                .split_once("\r\n")
                .map(|(_, b)| b.to_string())
                .unwrap_or_default();
            let prompt = c.prompt();
            body.strip_suffix(prompt.as_str())
                .unwrap_or(&body)
                .to_string()
        };
        session.data(channel, reply.into_bytes())?;
        session.exit_status_request(channel, 0)?;
        session.eof(channel)?;
        session.close(channel)?;
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let Some(console) = self.console(channel) else {
            return Ok(());
        };
        let (out, closed) = {
            let Ok(mut c) = console.lock() else {
                return Ok(());
            };
            let out = c.input(data);
            let closed = c.is_closed();
            if closed {
                self.keep_configured(&c);
            }
            (out, closed)
        };
        if !out.is_empty() {
            session.data(channel, out)?;
        }
        if closed {
            session.eof(channel)?;
            session.close(channel)?;
        }
        Ok(())
    }

    async fn channel_close(
        &mut self,
        channel: ChannelId,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        if let Some(console) = self.consoles.remove(&channel) {
            if let Ok(c) = console.lock() {
                if !c.is_closed() {
                    self.keep_configured(&c);
                }
            }
        }
        Ok(())
    }
}

/// A network being served.
pub struct Simulator {
    port: u16,
    journal: Journal,
    paged: Journal,
    configured: Configured,
    effects: Arc<Effects>,
    tasks: Vec<JoinHandle<()>>,
    listening: Vec<(String, SocketAddr)>,
    network: String,
    telnet_logins: telnet::TelnetLogins,
    ssh_logins: Arc<Mutex<Vec<String>>>,
}

#[derive(Debug)]
pub enum StartError {
    Load(LoadError),
    Bind(String, std::io::Error),
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StartError::Load(e) => write!(f, "{e}"),
            StartError::Bind(a, e) => write!(f, "cannot listen on {a}: {e}"),
        }
    }
}

impl std::error::Error for StartError {}

impl From<LoadError> for StartError {
    fn from(e: LoadError) -> Self {
        StartError::Load(e)
    }
}

/// Whether the client opened with an SSH version line: what an SSH client
/// sends at once, and a telnet client never sends. A client that says
/// nothing for a moment is waiting to be asked, as telnet does.
async fn speaks_ssh(stream: &tokio::net::TcpStream) -> bool {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(500);
    let mut seen = [0u8; 4];
    loop {
        match tokio::time::timeout_at(deadline, stream.peek(&mut seen)).await {
            Ok(Ok(n)) if n >= 4 => return &seen == b"SSH-",
            Ok(Ok(n)) if n > 0 && b"SSH-".starts_with(&seen[..n]) => {
                tokio::time::sleep(Duration::from_millis(10)).await
            }
            _ => return false,
        }
    }
}

/// A listener on every address of 127.0.0.0/8 the network uses, all on one
/// port: `port`, or where that is 0 one free on all of them, found by
/// binding the first and the rest after it. The listeners found are the
/// ones the devices answer on, so the port is never let go between being
/// found free and being listened on, where anything else could take it.
async fn listen_on_all(
    addresses: &[&str],
    port: u16,
) -> Result<(u16, Vec<TcpListener>), StartError> {
    if port != 0 {
        let mut held = Vec::new();
        for a in addresses {
            let address = format!("{a}:{port}");
            held.push(
                TcpListener::bind(&address)
                    .await
                    .map_err(|e| StartError::Bind(address, e))?,
            );
        }
        return Ok((port, held));
    }
    let any = |e| StartError::Bind("127.0.0.0/8".into(), e);
    'next: for _ in 0..50 {
        let first = TcpListener::bind((addresses.first().copied().unwrap_or("127.0.0.1"), 0))
            .await
            .map_err(any)?;
        let port = first.local_addr().map_err(any)?.port();
        let mut held = vec![first];
        for a in addresses.iter().skip(1) {
            match TcpListener::bind((*a, port)).await {
                Ok(l) => held.push(l),
                Err(_) => continue 'next,
            }
        }
        return Ok((port, held));
    }
    Err(any(std::io::Error::other("no port free on every address")))
}

impl Simulator {
    /// Serves every device of `network` (with `scenario` laid over it) on
    /// its own address at `port`; 0 picks a port free on all of them. The
    /// network's effects are laid over the replies as their lines are typed.
    pub async fn start(
        network: &Network,
        scenario: Option<&Scenario>,
        port: u16,
    ) -> Result<Simulator, StartError> {
        let net = match scenario {
            Some(s) => network.with(s)?,
            None => network.clone(),
        };
        // Under a scenario, an effect that would answer from the healthy
        // network where the scenario says otherwise is left out.
        let effects = Arc::new(match scenario {
            Some(_) => Effects::under(network, &net, &network.effects()?)?,
            None => Effects::new(&net, &network.effects()?)?,
        });
        let up: Vec<Arc<Device>> = net
            .devices
            .iter()
            .filter(|d| !scenario.is_some_and(|s| s.is_down(&d.spec.name)))
            .map(|d| Arc::new(d.clone()))
            .collect();
        let neighbours = Arc::new(up.clone());
        let addresses: Vec<&str> = up.iter().map(|d| d.spec.address.as_str()).collect();
        let (port, listeners) = listen_on_all(&addresses, port).await?;
        let journal: Journal = Arc::new(Mutex::new(Vec::new()));
        let paged: Journal = Arc::new(Mutex::new(Vec::new()));
        let configured: Configured = Arc::new(Mutex::new(Vec::new()));
        let telnet_logins: telnet::TelnetLogins = Arc::new(Mutex::new(Vec::new()));
        let ssh_logins: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let shared = telnet::Shared {
            journal: Arc::clone(&journal),
            paged: Arc::clone(&paged),
            effects: Arc::clone(&effects),
            neighbours: Arc::clone(&neighbours),
            logins: Arc::clone(&telnet_logins),
            configured: Arc::clone(&configured),
        };
        let mut tasks = Vec::new();
        let mut listening = Vec::new();
        for (device, listener) in up.iter().zip(listeners) {
            let address = format!("{}:{port}", device.spec.address);
            listening.push((
                device.spec.name.clone(),
                listener
                    .local_addr()
                    .map_err(|e| StartError::Bind(address.clone(), e))?,
            ));
            let refuse = scenario.is_some_and(|s| s.refuses_login(&device.spec.name));
            let config = Arc::new(server::Config {
                inactivity_timeout: Some(Duration::from_secs(600)),
                auth_rejection_time: Duration::from_millis(1),
                auth_rejection_time_initial: Some(Duration::from_millis(1)),
                keys: vec![host_key(&net.spec.name, &device.spec.name)],
                ..Default::default()
            });
            let handler = Handler {
                device: Arc::clone(device),
                refuse,
                journal: Arc::clone(&journal),
                paged: Arc::clone(&paged),
                user: String::new(),
                consoles: HashMap::new(),
                configured: Arc::clone(&configured),
                effects: Arc::clone(&effects),
                neighbours: Arc::clone(&neighbours),
                ssh_logins: Arc::clone(&ssh_logins),
            };
            let reach = device.spec.transport;
            let device = Arc::clone(device);
            let shared = shared.clone();
            tasks.push(tokio::spawn(async move {
                while let Ok((stream, _)) = listener.accept().await {
                    let config = Arc::clone(&config);
                    let handler = handler.clone();
                    let device = Arc::clone(&device);
                    let shared = shared.clone();
                    tokio::spawn(async move {
                        // An SSH-only device is SSH, as it always was. One
                        // that answers telnet tells the two apart by what
                        // the client says first: an SSH client its version
                        // line, a telnet client nothing.
                        let ssh = reach == Reach::Ssh || speaks_ssh(&stream).await;
                        match (ssh, reach) {
                            (true, Reach::Ssh | Reach::Both) => {
                                let _ = server::run_stream(config, stream, handler).await;
                            }
                            (false, Reach::Telnet | Reach::Both) => {
                                telnet::serve(stream, device, shared, refuse).await
                            }
                            // SSH to a device without it, as a closed port answers.
                            _ => drop(stream),
                        }
                    });
                }
            }));
        }
        Ok(Simulator {
            port,
            journal,
            paged,
            configured,
            effects,
            tasks,
            listening,
            network: net.spec.name.clone(),
            telnet_logins,
            ssh_logins,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The device, by name, of every SSH password offered so far, in order
    /// (never the password).
    pub fn ssh_logins(&self) -> Vec<String> {
        self.ssh_logins
            .lock()
            .map(|l| l.clone())
            .unwrap_or_default()
    }

    /// Every telnet connection made so far, and how far its login went.
    pub fn telnet_logins(&self) -> Vec<TelnetLogin> {
        self.telnet_logins
            .lock()
            .map(|l| l.clone())
            .unwrap_or_default()
    }

    /// (device name, address and port) of every device answering.
    pub fn listening(&self) -> &[(String, SocketAddr)] {
        &self.listening
    }

    /// Where each device answers and the SSH host key it shows there.
    pub fn host_keys(&self) -> Vec<(SocketAddr, PrivateKey)> {
        self.listening
            .iter()
            .map(|(name, at)| (*at, host_key(&self.network, name)))
            .collect()
    }

    /// Every command sent so far, in order.
    pub fn asked(&self) -> Vec<Asked> {
        self.journal.lock().map(|j| j.clone()).unwrap_or_default()
    }

    /// Every command whose reply stopped at its device's pager, in order.
    pub fn paged(&self) -> Vec<Asked> {
        self.paged.lock().map(|p| p.clone()).unwrap_or_default()
    }

    /// The configuration lines each finished session typed, per device.
    pub fn configured(&self) -> Vec<(String, Vec<String>)> {
        self.configured
            .lock()
            .map(|c| c.clone())
            .unwrap_or_default()
    }

    /// The effects in force, in the order their lines were typed.
    pub fn effects_in_force(&self) -> Vec<String> {
        self.effects.active()
    }

    /// (effect, why) for each of the network's effects left out under the
    /// scenario served: its lines change nothing.
    pub fn effects_left_out(&self) -> Vec<(String, String)> {
        self.effects.left_out().to_vec()
    }

    /// Stops listening. Sessions already open end with their connections.
    pub fn stop(self) {
        drop(self);
    }
}

impl Drop for Simulator {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_keeps_its_host_key_and_two_devices_differ() {
        let a = host_key("campus", "CORE-1")
            .public_key()
            .to_openssh()
            .unwrap();
        assert_eq!(
            a,
            host_key("campus", "CORE-1")
                .public_key()
                .to_openssh()
                .unwrap()
        );
        assert_ne!(
            a,
            host_key("campus", "CORE-2")
                .public_key()
                .to_openssh()
                .unwrap()
        );
    }

    /// The port chosen for a network is held from the moment it is found
    /// until its devices listen on it: a port found free and let go can be
    /// taken by anything else in between.
    #[tokio::test]
    async fn the_port_found_free_is_held_until_the_devices_listen() {
        let addresses = ["127.31.250.1", "127.31.250.2"];
        let (port, _held) = listen_on_all(&addresses, 0).await.unwrap();
        for a in addresses {
            assert!(
                TcpListener::bind((a, port)).await.is_err(),
                "{a}:{port} was let go before a device listened on it"
            );
        }
    }
}
