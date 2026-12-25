//! Forwarding against syslog servers on loopback: plain TCP, TLS with a
//! throwaway CA made here, and UDP. Fixture values only.

use std::io::Read;
use std::net::{TcpListener, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::*;
use crate::mcp::ledger;
use crate::mcp::redact::Secrets;

const P: &str = "p1";

fn state() -> AppState {
    super::super::roundtrip::app_state()
}

fn note(state: &AppState, n: i64) -> ledger::Appended {
    ledger::note(
        state,
        &Secrets::default(),
        Some(P),
        "note",
        "test",
        json!({ "n": n }),
    )
    .unwrap()
}

fn head_seq(state: &AppState) -> i64 {
    head(&state.db.lock().unwrap(), &ledger::project_chain(P))
        .unwrap()
        .0
}

fn status_of(state: &AppState) -> Status {
    status(&state.db.lock().unwrap(), P).unwrap()
}

/// One message as received: its header and its record.
#[derive(Debug, Clone)]
struct Got {
    header: String,
    record: Value,
}

fn parse(message: &[u8]) -> Got {
    let text = std::str::from_utf8(message).expect("UTF-8");
    let (header, json) = text
        .split_once('\u{feff}')
        .expect("the MSG starts with a byte-order mark");
    Got {
        header: header.to_string(),
        record: serde_json::from_str(json).expect("the MSG is JSON"),
    }
}

/// A syslog server on loopback that reads octet-counted messages, over
/// TCP or TLS, until it is stopped; stopping closes every connection.
struct Server {
    port: u16,
    got: Arc<Mutex<Vec<Got>>>,
    connections: Arc<Mutex<usize>>,
    /// Connections read to their end: each is read whole before the next
    /// is accepted.
    ended: Arc<Mutex<usize>>,
    /// Looks at the listener that found no connection waiting.
    idle: Arc<Mutex<u64>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    tls: Option<Arc<rustls::ServerConfig>>,
    /// The port held, bound and not listening, while the server is
    /// stopped: a connection to it is refused, and no other socket on the
    /// machine can take it before the server comes back.
    reserved: Option<socket2::Socket>,
}

/// The longest a test waits for what it waits on: only a hang guard, far
/// beyond what anything here takes on a machine however busy.
const HANG: Duration = Duration::from_secs(120);

/// Looks at `done` until it holds; failing, after [`HANG`], with `what`.
fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + HANG;
    while !done() {
        assert!(Instant::now() < deadline, "waited {HANG:?} for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A socket bound to `port` on loopback without listening: it keeps the
/// port, and a connection to it is refused. None where the system will not
/// bind it while the port is still being let go.
fn reserve(port: u16) -> Option<socket2::Socket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let socket = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP)).ok()?;
    #[cfg(unix)]
    socket.set_reuse_address(true).ok()?;
    socket
        .bind(&std::net::SocketAddr::from(([127, 0, 0, 1], port)).into())
        .ok()?;
    Some(socket)
}

impl Server {
    fn start(
        port: u16,
        tls: Option<Arc<rustls::ServerConfig>>,
        got: Arc<Mutex<Vec<Got>>>,
    ) -> Server {
        Server::start_held(port, tls, got, None)
    }

    /// A server that, after accepting a connection, waits while `held` is
    /// set before it answers on it: over TLS, before the handshake.
    fn start_held(
        port: u16,
        tls: Option<Arc<rustls::ServerConfig>>,
        got: Arc<Mutex<Vec<Got>>>,
        held: Option<Arc<AtomicBool>>,
    ) -> Server {
        let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
        Server::on(listener, tls, got, held)
    }

    /// A server on a listener already bound.
    fn on(
        listener: TcpListener,
        tls: Option<Arc<rustls::ServerConfig>>,
        got: Arc<Mutex<Vec<Got>>>,
        held: Option<Arc<AtomicBool>>,
    ) -> Server {
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let (connections, ended, idle) = (
            Arc::new(Mutex::new(0)),
            Arc::new(Mutex::new(0)),
            Arc::new(Mutex::new(0)),
        );
        let (s, g, c, e, i, t) = (
            stop.clone(),
            got.clone(),
            connections.clone(),
            ended.clone(),
            idle.clone(),
            tls.clone(),
        );
        let thread = std::thread::spawn(move || {
            while !s.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((sock, _)) => {
                        *c.lock().unwrap() += 1;
                        while held.as_ref().is_some_and(|h| h.load(Ordering::SeqCst))
                            && !s.load(Ordering::SeqCst)
                        {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        sock.set_nonblocking(false).unwrap();
                        sock.set_read_timeout(Some(Duration::from_millis(20)))
                            .unwrap();
                        match &t {
                            None => read_frames(sock, &s, &g),
                            Some(config) => {
                                let conn = rustls::ServerConnection::new(config.clone()).unwrap();
                                read_frames(rustls::StreamOwned::new(conn, sock), &s, &g);
                            }
                        }
                        *e.lock().unwrap() += 1;
                    }
                    Err(_) => {
                        *i.lock().unwrap() += 1;
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
            }
        });
        Server {
            port,
            got,
            connections,
            ended,
            idle,
            stop,
            thread: Some(thread),
            tls,
            reserved: None,
        }
    }

    fn halt(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            t.join().unwrap();
        }
    }

    /// Stops listening; the port is kept, so connecting to it is refused
    /// until the server comes back.
    fn stop(&mut self) {
        self.halt();
        self.reserved = reserve(self.port);
    }

    /// The same server again, on the same port, keeping what it received.
    fn restart(&mut self) {
        self.halt();
        let reserved = self.reserved.take();
        drop(reserved);
        // Bound again at once; a moment while the system lets go of the
        // port is waited out.
        let deadline = Instant::now() + HANG;
        let listener = loop {
            match TcpListener::bind(("127.0.0.1", self.port)) {
                Ok(l) => break l,
                Err(_) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50))
                }
                Err(e) => panic!("the port could not be bound again: {e}"),
            }
        };
        *self = Server::on(listener, self.tls.clone(), self.got.clone(), None);
    }

    fn received(&self) -> Vec<Got> {
        self.got.lock().unwrap().clone()
    }

    /// Waits until at least `n` messages arrived.
    fn wait_for(&self, n: usize) -> Vec<Got> {
        wait_until(&format!("{n} messages to arrive"), || {
            self.got.lock().unwrap().len() >= n
        });
        self.received()
    }

    /// Waits until a connection has been accepted: the worker is then
    /// opening it, held until the server is released.
    fn wait_for_connection(&self) {
        wait_until("the worker to dial", || {
            *self.connections.lock().unwrap() > 0
        });
    }

    /// Everything that was ever sent to it, once every connection to it
    /// has been closed by the sender: each accepted one is read to its
    /// end, and a look at the listener begun after this was called found
    /// none waiting, so nothing is still on its way.
    fn quiet(&self) -> Vec<Got> {
        let from = *self.idle.lock().unwrap();
        wait_until(
            "every connection to be read to its end and none to wait",
            || {
                // Two looks on: the second was begun after this call.
                *self.idle.lock().unwrap() >= from + 2
                    && *self.ended.lock().unwrap() == *self.connections.lock().unwrap()
            },
        );
        self.received()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.halt();
    }
}

/// Reads `LEN SP MSG` frames from one connection until it ends or the
/// server stops; dropping the stream closes it.
fn read_frames(mut stream: impl Read, stop: &AtomicBool, got: &Mutex<Vec<Got>>) {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    while !stop.load(Ordering::SeqCst) {
        match stream.read(&mut chunk) {
            Ok(0) => return,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue
            }
            Err(_) => return,
        }
        while let Some(space) = buf.iter().position(|b| *b == b' ') {
            let len: usize = std::str::from_utf8(&buf[..space])
                .unwrap()
                .parse()
                .expect("octet counting");
            if buf.len() < space + 1 + len {
                break;
            }
            let message: Vec<u8> = buf[space + 1..space + 1 + len].to_vec();
            buf.drain(..space + 1 + len);
            got.lock().unwrap().push(parse(&message));
        }
    }
}

fn seqs(got: &[Got]) -> Vec<i64> {
    got.iter()
        .map(|g| g.record["seq"].as_i64().unwrap())
        .collect()
}

/// A certificate valid from yesterday for thirty days: short enough for
/// every system's rules on server certificates.
fn valid_now(params: &mut rcgen::CertificateParams) {
    let at = |days: i64| {
        let (y, m, d) =
            crate::terminal::civil_from_days(crate::mcp::now_ms().div_euclid(86_400_000) + days);
        rcgen::date_time_ymd(y as i32, m as u8, d as u8)
    };
    params.not_before = at(-1);
    params.not_after = at(30);
}

/// A throwaway CA, and a server certificate it signed for 127.0.0.1: the
/// CA's certificate as PEM, and the server's configuration.
fn authority(name: &str) -> (String, Arc<rustls::ServerConfig>) {
    use rcgen::{
        BasicConstraints, CertificateParams, CertifiedIssuer, DnType, ExtendedKeyUsagePurpose,
        IsCa, KeyPair, KeyUsagePurpose, SanType,
    };
    let mut ca = CertificateParams::new(Vec::<String>::new()).unwrap();
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    ca.distinguished_name.push(DnType::CommonName, name);
    valid_now(&mut ca);
    let ca = CertifiedIssuer::self_signed(ca, KeyPair::generate().unwrap()).unwrap();
    let mut leaf = CertificateParams::new(Vec::<String>::new()).unwrap();
    leaf.subject_alt_names = vec![SanType::IpAddress(std::net::IpAddr::from([127, 0, 0, 1]))];
    leaf.distinguished_name
        .push(DnType::CommonName, "syslog.example");
    leaf.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    leaf.key_usages = vec![
        KeyUsagePurpose::DigitalSignature,
        KeyUsagePurpose::KeyEncipherment,
    ];
    valid_now(&mut leaf);
    let key = KeyPair::generate().unwrap();
    let cert = leaf.signed_by(&key, &ca).unwrap();
    let chain = vec![cert.der().clone(), ca.der().clone()];
    let key = rustls_pki_types::PrivateKeyDer::try_from(key.serialize_der()).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .unwrap();
    (ca.pem(), Arc::new(config))
}

fn turn_on_to(state: &AppState, port: u16, transport: &str, ca: Option<&str>) -> Status {
    set(
        state,
        P,
        true,
        Some("127.0.0.1"),
        Some(port),
        Some(transport),
        ca,
    )
    .unwrap()
}

/// Everything written before forwarding was turned on stays here; the
/// record of turning it on and every record after it arrive, in order,
/// once each, with the hashes the ledger holds.
#[test]
fn a_loopback_listener_receives_every_record_after_opt_in_and_nothing_before() {
    let state = state();
    let server = Server::start(0, None, Default::default());
    for n in 1..=3 {
        note(&state, n);
    }
    let mut links = Links::default();
    assert_eq!(
        pump(&state, P, &mut links).unwrap(),
        0,
        "off by default: nothing is sent"
    );
    assert!(
        server.quiet().is_empty() && *server.connections.lock().unwrap() == 0,
        "and nothing is even dialled"
    );
    let before = head_seq(&state);
    let on = turn_on_to(&state, server.port, "tcp", None);
    assert!(
        on.enabled && on.sent_seq == before && on.pending == 1,
        "{on:?}"
    );
    for n in 4..=6 {
        note(&state, n);
    }
    assert_eq!(pump(&state, P, &mut links).unwrap(), 4);
    let got = server.wait_for(4);
    assert_eq!(
        seqs(&got),
        (before + 1..=before + 4).collect::<Vec<_>>(),
        "nothing before turning on, everything after"
    );
    assert_eq!(
        got[0].record["kind"], ON_KIND,
        "the first is the record of turning it on"
    );
    let kept = ledger::records(&state.db.lock().unwrap(), &ledger::project_chain(P)).unwrap();
    for g in &got {
        let seq = g.record["seq"].as_i64().unwrap();
        let (_, kind, _, body) = kept.iter().find(|(s, ..)| *s == seq).unwrap();
        assert_eq!(&g.record["kind"], kind);
        // The body as kept, whose hash the chain holds.
        let text = g.record["body"].as_str().unwrap();
        assert_eq!(serde_json::from_str::<Value>(text).unwrap(), *body);
        assert_eq!(
            ledger::sha256_hex(text.as_bytes()),
            g.record["bodyHash"].as_str().unwrap()
        );
        // And the record's own hash, which a server can work out again.
        let mut fields = g.record.as_object().unwrap().clone();
        for k in ["hash", "body"] {
            fields.remove(k);
        }
        assert_eq!(
            ledger::sha256_hex(ledger::canonical(&Value::Object(fields)).as_bytes()),
            g.record["hash"].as_str().unwrap(),
            "seq {seq}"
        );
    }
    assert_eq!(
        pump(&state, P, &mut links).unwrap(),
        0,
        "a second pass sends nothing again"
    );
    drop(links);
    assert_eq!(server.quiet().len(), 4);
    let s = status_of(&state);
    assert_eq!(
        (s.sent_seq, s.pending, s.last_error.as_deref()),
        (before + 4, 0, None)
    );
}

/// The server stops, records are written meanwhile, it comes back: each
/// is sent once, in order, nothing lost and nothing twice.
fn outage(transport: &str) {
    let state = state();
    let (ca, tls) = if transport == "tls" {
        let (ca, c) = authority("Example syslog CA");
        (Some(ca), Some(c))
    } else {
        (None, None)
    };
    let mut server = Server::start(0, tls, Default::default());
    note(&state, 1);
    let start = head_seq(&state);
    turn_on_to(&state, server.port, transport, ca.as_deref());
    note(&state, 2);
    let mut links = Links::default();
    assert_eq!(pump(&state, P, &mut links).unwrap(), 2);
    assert_eq!(server.wait_for(2).len(), 2);
    assert_eq!(writing::to(server.port).0, 2, "each record is written once");

    server.stop();
    for n in 3..=7 {
        note(&state, n);
    }
    let down = pump(&state, P, &mut links).unwrap_err();
    assert!(down.contains("127.0.0.1"), "{down}");
    assert!(pump(&state, P, &mut links).is_err(), "still down");
    let s = status_of(&state);
    assert_eq!(
        (s.sent_seq, s.pending),
        (start + 2, 5),
        "the five wait in the ledger: {s:?}"
    );
    assert!(s.last_error.is_some());

    server.restart();
    note(&state, 8);
    assert_eq!(pump(&state, P, &mut links).unwrap(), 6);
    // Closed by the sender, so everything it sent is read: one record too
    // many would be seen.
    drop(links);
    let got = server.quiet();
    assert_eq!(
        seqs(&got),
        (start + 1..=start + 8).collect::<Vec<_>>(),
        "every record once, in order"
    );
    for w in got.windows(2) {
        assert_eq!(
            w[1].record["prevHash"], w[0].record["hash"],
            "each links to the one before"
        );
    }
    let s = status_of(&state);
    assert_eq!((s.sent_seq, s.pending, s.last_error), (start + 8, 0, None));
}

#[test]
fn over_tcp_when_the_listener_stops_and_comes_back_nothing_is_lost_or_duplicated() {
    outage("tcp");
}

#[test]
fn over_tls_when_the_listener_stops_and_comes_back_nothing_is_lost_or_duplicated() {
    outage("tls");
}

/// A server whose certificate no trusted authority signed is refused:
/// nothing is sent and the cursor stays. There is no way to skip the check.
#[test]
fn tls_verifies_the_servers_certificate() {
    let state = state();
    let (_, tls) = authority("Example syslog CA");
    let server = Server::start(0, Some(tls), Default::default());
    let (other, _) = authority("Another example CA");
    for ca in [None, Some(other.as_str())] {
        set(&state, P, false, None, None, None, None).unwrap();
        turn_on_to(&state, server.port, "tls", ca);
        let mut links = Links::default();
        let refused = pump(&state, P, &mut links).unwrap_err();
        assert!(
            refused.contains("TLS") && refused.to_lowercase().contains("certificate"),
            "{refused}"
        );
        assert!(server.quiet().is_empty());
        let s = status_of(&state);
        assert_eq!(s.pending, 1, "{s:?}");
        assert!(
            s.last_error
                .as_deref()
                .is_some_and(|e| e.contains("certificate")),
            "{s:?}"
        );
    }
    let text = include_str!("forward.rs");
    assert!(
        !text.contains("danger_accept")
            && !text.contains("NoVerifier")
            && !text.contains("insecure"),
        "no switch turns verification off"
    );
}

/// Turning forwarding off stops the next record at once: the connection
/// is closed, nothing written after is sent, nor the record of turning it
/// off. Turning it on again starts from then, not from where it stopped.
#[test]
fn turning_it_off_stops_sending_at_once() {
    let state = state();
    let server = Server::start(0, None, Default::default());
    turn_on_to(&state, server.port, "tcp", None);
    let mut links = Links::default();
    assert_eq!(pump(&state, P, &mut links).unwrap(), 1);
    assert_eq!(server.wait_for(1).len(), 1);
    note(&state, 1);
    let off = set(&state, P, false, None, None, None, None).unwrap();
    assert!(!off.enabled && off.pending == 0, "{off:?}");
    note(&state, 2);
    assert_eq!(pump(&state, P, &mut links).unwrap(), 0);
    assert!(links.0.is_empty(), "the connection is closed");
    assert_eq!(
        server.quiet().len(),
        1,
        "nothing after turning it off, the record written just before included"
    );
    let kinds: Vec<String> = ledger::records(&state.db.lock().unwrap(), &ledger::project_chain(P))
        .unwrap()
        .into_iter()
        .map(|(_, k, ..)| k)
        .collect();
    assert!(
        kinds.contains(&OFF_KIND.to_string()),
        "turning it off is recorded here: {kinds:?}"
    );
    let again_from = head_seq(&state);
    turn_on_to(&state, server.port, "tcp", None);
    assert_eq!(pump(&state, P, &mut links).unwrap(), 1);
    let got = server.wait_for(2);
    assert_eq!(seqs(&got)[1], again_from + 1, "on again: from then on");
    assert_eq!(got[1].record["kind"], ON_KIND);
    drop(links);
    assert_eq!(server.quiet().len(), 2, "and nothing more");
}

/// A send that raced with turning off, or on again, never moves the cursor
/// of the forwarding now on; turning on again to the same server keeps
/// what is queued, and changing the server needs it off first.
#[test]
fn the_cursor_belongs_to_the_forwarding_that_is_on() {
    let state = state();
    let to = Destination::checked("127.0.0.1", Some(9), Transport::Tcp, None).unwrap();
    turn_on_to(&state, 9, "tcp", None);
    note(&state, 1);
    let queued = status_of(&state);
    assert_eq!(queued.pending, 2);
    // On again to the same place: nothing queued is skipped.
    assert!(!turn_on(&state.db.lock().unwrap(), P, &to, 1).unwrap());
    assert_eq!(status_of(&state), queued);
    let elsewhere = set(
        &state,
        P,
        true,
        Some("127.0.0.2"),
        Some(9),
        Some("tcp"),
        None,
    )
    .unwrap_err();
    assert!(elsewhere.contains("Turn it off"), "{elsewhere}");
    // A send under the generation before: the cursor does not move.
    let conn = state.db.lock().unwrap();
    let g = config(&conn, P).unwrap().unwrap().generation;
    turn_off(&conn, P).unwrap();
    turn_on(&conn, P, &to, 2).unwrap();
    let now = config(&conn, P).unwrap().unwrap();
    let moved = conn.execute("UPDATE syslog_forward SET sent_seq = 99 WHERE project_id = ?1 AND generation = ?2 AND enabled = 1", params![P, g]).unwrap();
    assert_eq!(moved, 0);
    assert_eq!(config(&conn, P).unwrap().unwrap().sent_seq, now.sent_seq);
}

/// A message is the record as the ledger keeps it: a secret written to it
/// was removed before it was kept, an erased body goes as erased, the
/// application's chain is never sent, and nothing else is added.
#[test]
fn a_message_holds_the_record_as_kept_and_nothing_more() {
    let state = state();
    let server = Server::start(0, None, Default::default());
    turn_on_to(&state, server.port, "tcp", None);
    let vault = Secrets::new(vec!["fixture-vault-value-7".into()]);
    let body = json!({ "device": "SW-EXAMPLE-1", "reply": "enable secret 5 $1$mERr$hx5rVt7rPNoS4wqbXKX7m0\nbanner fixture-vault-value-7" });
    let secret = ledger::note(&state, &vault, Some(P), "command.sent", "test", body).unwrap();
    let erased = note(&state, 2);
    {
        let conn = state.db.lock().unwrap();
        ledger::erase(
            &conn,
            &ledger::project_chain(P),
            erased.seq,
            erased.seq,
            "held a secret",
            5,
            "test",
        )
        .unwrap();
    }
    ledger::note(
        &state,
        &Secrets::default(),
        None,
        "app.note",
        "test",
        json!({ "workspace": "Example Corp B" }),
    )
    .unwrap();
    let mut links = Links::default();
    let sent = pump(&state, P, &mut links).unwrap();
    drop(links);
    let got = server.quiet();
    assert_eq!(got.len(), sent);
    let all = format!("{got:?}");
    for leaked in [
        "$1$mERr",
        "fixture-vault-value-7",
        "Example Corp B",
        "app.note",
    ] {
        assert!(!all.contains(leaked), "{leaked} was sent: {all}");
    }
    assert!(
        got.iter()
            .all(|g| g.record["chain"] == ledger::project_chain(P)),
        "only this project's chain"
    );
    let s = got.iter().find(|g| g.record["seq"] == secret.seq).unwrap();
    assert!(s.record["body"].as_str().unwrap().contains(redact::MARK));
    let e = got.iter().find(|g| g.record["seq"] == erased.seq).unwrap();
    assert_eq!(e.record["erased"], "held a secret");
    assert!(e.record.get("body").is_none());
    let keys: Vec<&str> = s
        .record
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        [
            "actor",
            "atMs",
            "body",
            "bodyHash",
            "chain",
            "hash",
            "kind",
            "prevHash",
            "projectId",
            "seq"
        ],
        "the record's fields and nothing else"
    );
    // RFC 5424: priority (log audit, informational), version, time, no
    // host name, the app, no process, the kind, no structured data.
    let h = &s.header;
    assert!(
        h.starts_with("<110>1 ") && h.ends_with(" - corelens - command.sent - "),
        "{h}"
    );
    let time = h.split(' ').nth(1).unwrap();
    assert!(
        time.len() == 24 && time.ends_with('Z') && &time[10..11] == "T" && &time[19..20] == ".",
        "{time}"
    );
}

/// A body longer than the transport takes is left out, its hashes kept;
/// over UDP each record is one datagram.
#[test]
fn over_udp_each_record_is_a_datagram_and_a_long_body_is_left_out() {
    let state = state();
    let server = UdpSocket::bind("127.0.0.1:0").unwrap();
    server
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    turn_on_to(&state, server.local_addr().unwrap().port(), "udp", None);
    ledger::note(
        &state,
        &Secrets::default(),
        Some(P),
        "note",
        "test",
        json!({ "text": "x".repeat(DATAGRAM_LIMIT) }),
    )
    .unwrap();
    note(&state, 2);
    let mut links = Links::default();
    assert_eq!(pump(&state, P, &mut links).unwrap(), 3);
    let mut got = Vec::new();
    let mut buf = vec![0u8; 65_536];
    for _ in 0..3 {
        let n = server.recv(&mut buf).unwrap();
        assert!(n <= DATAGRAM_LIMIT);
        got.push(parse(&buf[..n]));
    }
    assert_eq!(got[0].record["kind"], ON_KIND);
    let long = &got[1].record;
    assert!(
        long.get("body").is_none()
            && long["bodyOmitted"]["limit"] == DATAGRAM_LIMIT
            && long["bodyHash"].is_string(),
        "{long}"
    );
    assert_eq!(got[2].record["body"], "{\"n\":2}");
}

#[test]
fn a_destination_is_a_host_alone_and_a_ca_holds_no_key() {
    let ok = |h: &str| Destination::checked(h, None, Transport::Tls, None);
    assert_eq!(ok(" syslog.example ").unwrap().port, 6514);
    assert_eq!(
        Destination::checked("192.0.2.5", None, Transport::Udp, None)
            .unwrap()
            .port,
        514
    );
    assert_eq!(ok("[2001:db8::5]").unwrap().host, "2001:db8::5");
    for bad in [
        "",
        "tls://syslog.example",
        "syslog.example:6514",
        "user@syslog.example",
        "syslog.example/path",
        "two words",
    ] {
        assert!(ok(bad).is_err(), "{bad}");
    }
    assert!(Destination::checked("syslog.example", Some(0), Transport::Tcp, None).is_err());
    let (ca, _) = authority("Example syslog CA");
    assert!(Destination::checked("syslog.example", None, Transport::Tls, Some(&ca)).is_ok());
    assert!(
        Destination::checked("syslog.example", None, Transport::Tcp, Some(&ca))
            .unwrap_err()
            .contains("only over TLS")
    );
    assert!(Destination::checked(
        "syslog.example",
        None,
        Transport::Tls,
        Some("not a certificate")
    )
    .is_err());
    let with_key = format!(
        "{ca}\n-----BEGIN PRIVATE KEY-----\nMC4CAQAwBQYDK2VwBCIEIA==\n-----END PRIVATE KEY-----\n"
    );
    assert!(
        Destination::checked("syslog.example", None, Transport::Tls, Some(&with_key))
            .unwrap_err()
            .contains("private key")
    );
    assert!(Transport::parse("http").is_err());
}

/// Deleting a project takes its forwarding with it.
#[test]
fn a_deleted_projects_forwarding_goes_with_it() {
    let state = state();
    turn_on_to(&state, 9, "tcp", None);
    let conn = state.db.lock().unwrap();
    crate::db::delete_project(&conn, P).unwrap();
    assert!(config(&conn, P).unwrap().is_none());
    conn.execute("INSERT INTO syslog_forward (project_id, host, port, transport) VALUES ('gone', '127.0.0.1', 9, 'tcp')", []).unwrap();
    assert_eq!(purge_orphans(&conn).unwrap(), 1);
}

/// Nothing connects before forwarding is on: a project never set, and one
/// turned off, are not dialled.
#[test]
fn nothing_is_dialled_while_it_is_off() {
    let state = state();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    note(&state, 1);
    let mut links = Links::default();
    assert_eq!(pump(&state, P, &mut links).unwrap(), 0);
    let port = listener.local_addr().unwrap().port();
    turn_on_to(&state, port, "tcp", None);
    set(&state, P, false, None, None, None, None).unwrap();
    assert_eq!(pump(&state, P, &mut links).unwrap(), 0);
    assert!(listener.accept().is_err(), "no connection was made");
    assert!(enabled_projects(&state.db.lock().unwrap())
        .unwrap()
        .is_empty());
}

/// Forwarding turned off while the connection is still being opened: once
/// it is open, nothing is written on it, the record of turning it on
/// included.
#[test]
fn turning_it_off_while_the_connection_opens_sends_nothing() {
    let state = state();
    let (ca, tls) = authority("Example syslog CA");
    let held = Arc::new(AtomicBool::new(true));
    let server = Server::start_held(0, Some(tls), Default::default(), Some(held.clone()));
    turn_on_to(&state, server.port, "tls", Some(&ca));
    std::thread::scope(|s| {
        let pumping = s.spawn(|| {
            let mut links = Links::default();
            let sent = pump(&state, P, &mut links);
            (sent, links.0.is_empty())
        });
        server.wait_for_connection();
        let off = set(&state, P, false, None, None, None, None).unwrap();
        assert!(!off.enabled, "{off:?}");
        assert!(
            !pumping.is_finished(),
            "the connection is still being opened"
        );
        held.store(false, Ordering::SeqCst);
        let (sent, closed) = pumping.join().unwrap();
        assert_eq!(sent.unwrap(), 0);
        assert!(closed, "the connection is closed");
    });
    assert!(
        server.quiet().is_empty(),
        "nothing reaches the server after turning it off"
    );
}

/// A body erased while the connection is still being opened goes as
/// erased: the record is read again just before it is written.
#[test]
fn a_body_erased_while_the_connection_opens_goes_as_erased() {
    let state = state();
    let (ca, tls) = authority("Example syslog CA");
    let held = Arc::new(AtomicBool::new(true));
    let server = Server::start_held(0, Some(tls), Default::default(), Some(held.clone()));
    turn_on_to(&state, server.port, "tls", Some(&ca));
    let first = head_seq(&state);
    std::thread::scope(|s| {
        let pumping = s.spawn(|| pump(&state, P, &mut Links::default()));
        server.wait_for_connection();
        {
            let conn = state.db.lock().unwrap();
            ledger::erase(
                &conn,
                &ledger::project_chain(P),
                first,
                first,
                "held a secret",
                5,
                "test",
            )
            .unwrap();
        }
        assert!(
            !pumping.is_finished(),
            "the connection is still being opened"
        );
        held.store(false, Ordering::SeqCst);
        assert_eq!(
            pumping.join().unwrap().unwrap(),
            2,
            "the record, and the record of erasing it"
        );
    });
    let got = server.wait_for(2);
    let r = &got
        .iter()
        .find(|g| g.record["seq"] == first)
        .unwrap()
        .record;
    assert_eq!(r["erased"], "held a secret", "{r}");
    assert!(r.get("body").is_none(), "{r}");
}

/// A server that stops without reading what it was sent resets the
/// connection; what was sent over it is sent again to the server that
/// comes back, so nothing is lost. A record may arrive twice, with its
/// number and hash to tell.
#[test]
fn records_a_server_reset_unread_are_sent_again() {
    let state = state();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let start = head_seq(&state);
    turn_on_to(&state, port, "tcp", None);
    for n in 1..=5 {
        note(&state, n);
    }
    let mut links = Links::default();
    assert_eq!(pump(&state, P, &mut links).unwrap(), 6);
    // Accepted and never read: closing it once what was sent is there
    // resets the connection.
    let (held, _) = listener.accept().unwrap();
    held.set_read_timeout(Some(HANG)).unwrap();
    assert!(held.peek(&mut [0u8; 1]).expect("what was sent arrives") > 0);
    drop(held);
    // The server comes back on the same listener, so the port is never
    // free for another socket to take meanwhile.
    let server = Server::on(listener, None, Default::default(), None);
    // The next pass after the reset reaches the worker sends again; one
    // before it finds nothing new to send.
    wait_until("the records to be sent again", || {
        pump(&state, P, &mut links).unwrap();
        server.received().len() >= 6
    });
    let got = server.received();
    let mut arrived = seqs(&got);
    arrived.dedup();
    assert_eq!(
        arrived,
        (start + 1..=start + 6).collect::<Vec<_>>(),
        "every record reaches the server that came back"
    );
    let s = status_of(&state);
    assert_eq!((s.sent_seq, s.pending), (start + 6, 0), "{s:?}");
}

/// Local only keeps the ledger on this computer: forwarding cannot be
/// turned on for a project of a local-only workspace, nor while this
/// computer's switch is on, and nothing is dialled.
#[test]
fn local_only_refuses_turning_forwarding_on() {
    use crate::workspace_settings::LOCAL_ONLY;
    for app_wide in [false, true] {
        let state = state();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        {
            let conn = state.db.lock().unwrap();
            if app_wide {
                crate::db::set_setting(&conn, LOCAL_ONLY, Some("1")).unwrap();
            } else {
                let ws = crate::workspaces::create(&conn, "Example Customer").unwrap();
                crate::workspaces::move_project(&conn, P, &ws.id).unwrap();
                crate::workspace_settings::set(&conn, &ws.id, LOCAL_ONLY, Some("1")).unwrap();
            }
        }
        let refused = set(
            &state,
            P,
            true,
            Some("127.0.0.1"),
            Some(port),
            Some("tcp"),
            None,
        )
        .unwrap_err();
        assert!(
            refused.contains("Local only"),
            "app-wide {app_wide}: {refused}"
        );
        assert!(!status_of(&state).enabled, "app-wide {app_wide}: still off");
        note(&state, 1);
        let mut links = Links::default();
        assert_eq!(pump(&state, P, &mut links).unwrap(), 0);
        assert!(
            listener.accept().is_err(),
            "app-wide {app_wide}: no connection was made"
        );
    }
}

/// Forwarding already on stops sending once the project's workspace is
/// made local only, or the project is moved into one: nothing more leaves
/// this computer, forwarding is turned off and the reason is kept for the
/// page. Nothing waits to be sent later.
#[test]
fn local_only_turned_on_later_stops_sending() {
    use crate::workspace_settings::LOCAL_ONLY;
    for moved in [false, true] {
        let state = state();
        let server = Server::start(0, None, Default::default());
        let (here, strict) = {
            let conn = state.db.lock().unwrap();
            let here = crate::workspaces::create(&conn, "Example Customer").unwrap();
            crate::workspaces::move_project(&conn, P, &here.id).unwrap();
            let strict = crate::workspaces::create(&conn, "Other Customer").unwrap();
            crate::workspace_settings::set(&conn, &strict.id, LOCAL_ONLY, Some("1")).unwrap();
            (here.id, strict.id)
        };
        turn_on_to(&state, server.port, "tcp", None);
        let mut links = Links::default();
        assert_eq!(pump(&state, P, &mut links).unwrap(), 1);
        server.wait_for(1);
        {
            let conn = state.db.lock().unwrap();
            if moved {
                crate::workspaces::move_project(&conn, P, &strict).unwrap();
            } else {
                crate::workspace_settings::set(&conn, &here, LOCAL_ONLY, Some("1")).unwrap();
            }
        }
        note(&state, 1);
        note(&state, 2);
        let refused = pump(&state, P, &mut links).unwrap_err();
        assert!(refused.contains("Local only"), "moved {moved}: {refused}");
        assert_eq!(
            server.quiet().len(),
            1,
            "moved {moved}: nothing more was sent"
        );
        let s = status_of(&state);
        assert!(
            !s.enabled && s.pending == 0,
            "moved {moved}: turned off, nothing waits: {s:?}"
        );
        assert!(
            s.last_error
                .as_deref()
                .is_some_and(|e| e.contains("Local only")),
            "moved {moved}: {s:?}"
        );
    }
}

/// How local only is turned on for the project, in a test.
#[derive(Debug, Clone, Copy)]
enum Strict {
    Computer,
    Workspace,
    Moved,
}

/// Puts the project in a workspace of its own and returns a function that
/// turns local only on, or off again, the way named.
fn local_only_switch(state: &AppState, how: Strict) -> impl Fn(&AppState, bool) {
    use crate::workspace_settings::LOCAL_ONLY;
    let (here, strict) = {
        let conn = state.db.lock().unwrap();
        let here = crate::workspaces::create(&conn, "Example Customer").unwrap();
        crate::workspaces::move_project(&conn, P, &here.id).unwrap();
        let strict = crate::workspaces::create(&conn, "Other Customer").unwrap();
        crate::workspace_settings::set(&conn, &strict.id, LOCAL_ONLY, Some("1")).unwrap();
        (here.id, strict.id)
    };
    move |state: &AppState, on: bool| {
        let conn = state.db.lock().unwrap();
        match how {
            Strict::Computer => {
                crate::db::set_setting(&conn, LOCAL_ONLY, on.then_some("1")).unwrap()
            }
            Strict::Workspace => {
                crate::workspace_settings::set(&conn, &here, LOCAL_ONLY, on.then_some("1")).unwrap()
            }
            Strict::Moved => {
                crate::workspaces::move_project(&conn, P, if on { &strict } else { &here }).unwrap()
            }
        }
    }
}

/// Local only coming on turns forwarding off, as turning it off by hand
/// does, even when nothing is written after: the next pass notices, the
/// ledger says forwarding was turned off and why, and the page reads it
/// as off with the reason.
#[test]
fn local_only_turns_forwarding_off_with_its_reason() {
    for how in [Strict::Computer, Strict::Workspace, Strict::Moved] {
        let state = state();
        let server = Server::start(0, None, Default::default());
        let switch = local_only_switch(&state, how);
        turn_on_to(&state, server.port, "tcp", None);
        let mut links = Links::default();
        assert_eq!(pump(&state, P, &mut links).unwrap(), 1);
        server.wait_for(1);
        let generation = config(&state.db.lock().unwrap(), P)
            .unwrap()
            .unwrap()
            .generation;
        switch(&state, true);
        let _ = pump(&state, P, &mut links);
        let s = status_of(&state);
        assert!(!s.enabled, "{how:?}: off: {s:?}");
        assert!(
            s.last_error
                .as_deref()
                .is_some_and(|e| e.contains("Local only")),
            "{how:?}: the reason is kept: {s:?}"
        );
        assert_eq!(s.off_reason.as_deref(), Some("localOnly"), "{how:?}: {s:?}");
        let c = config(&state.db.lock().unwrap(), P).unwrap().unwrap();
        assert!(
            c.generation > generation,
            "{how:?}: a new generation, as turning it off by hand makes"
        );
        let kept = ledger::records(&state.db.lock().unwrap(), &ledger::project_chain(P)).unwrap();
        let (_, kind, _, body) = kept.last().unwrap();
        assert_eq!(kind, OFF_KIND, "{how:?}: the ledger says it was turned off");
        assert_eq!(body["reason"], "localOnly", "{how:?}: and why: {body}");
        assert_eq!(server.quiet().len(), 1, "{how:?}: nothing more was sent");
        // Off stays off once local only is turned off again.
        switch(&state, false);
        assert_eq!(pump(&state, P, &mut links).unwrap(), 0);
        assert!(!status_of(&state).enabled, "{how:?}: still off");
        assert_eq!(server.quiet().len(), 1);
    }
}

/// Nothing written while local only is on ever leaves this computer: not
/// once local only is turned off, nor once forwarding is turned on again,
/// which sends only what is written from then on.
#[test]
fn records_written_while_local_only_was_on_are_never_sent() {
    for how in [Strict::Computer, Strict::Workspace, Strict::Moved] {
        let state = state();
        let server = Server::start(0, None, Default::default());
        let switch = local_only_switch(&state, how);
        turn_on_to(&state, server.port, "tcp", None);
        let mut links = Links::default();
        assert_eq!(pump(&state, P, &mut links).unwrap(), 1);
        server.wait_for(1);
        switch(&state, true);
        let kept_here: Vec<i64> = (1..=3).map(|n| note(&state, n).seq).collect();
        let _ = pump(&state, P, &mut links);
        switch(&state, false);
        let _ = pump(&state, P, &mut links);
        let again = turn_on_to(&state, server.port, "tcp", None);
        assert!(again.enabled, "{how:?}: {again:?}");
        let after = note(&state, 4).seq;
        while pump(&state, P, &mut links).unwrap() > 0 {}
        drop(links);
        let got = server.quiet();
        let sent = seqs(&got);
        assert!(
            sent.iter().all(|s| !kept_here.contains(s)),
            "{how:?}: {sent:?} holds one of {kept_here:?}"
        );
        assert!(
            sent.contains(&after),
            "{how:?}: what is written after turning on again is sent: {sent:?}"
        );
        assert_eq!(
            got.iter().filter(|g| g.record["kind"] == ON_KIND).count(),
            2,
            "{how:?}: both turnings on are sent"
        );
        assert!(
            got.iter().all(|g| g.record["kind"] != OFF_KIND),
            "{how:?}: the turning off under local only is not"
        );
    }
}

/// Turning a local-only switch on, or moving the project, turns forwarding
/// off at once, before any pass of the worker: local only turned off again
/// before the next pass sends nothing written meanwhile either.
#[test]
fn local_only_coming_on_is_followed_at_once() {
    for how in [Strict::Computer, Strict::Workspace, Strict::Moved] {
        let state = state();
        let server = Server::start(0, None, Default::default());
        let switch = local_only_switch(&state, how);
        turn_on_to(&state, server.port, "tcp", None);
        let mut links = Links::default();
        assert_eq!(pump(&state, P, &mut links).unwrap(), 1);
        server.wait_for(1);
        assert_eq!(
            follow_local_only(&state),
            0,
            "{how:?}: local only is off: nothing changes"
        );
        assert!(status_of(&state).enabled);
        switch(&state, true);
        assert_eq!(follow_local_only(&state), 1, "{how:?}");
        note(&state, 1);
        switch(&state, false);
        assert_eq!(pump(&state, P, &mut links).unwrap(), 0, "{how:?}");
        let s = status_of(&state);
        assert!(
            !s.enabled && s.off_reason.as_deref() == Some("localOnly"),
            "{how:?}: {s:?}"
        );
        assert_eq!(server.quiet().len(), 1, "{how:?}: nothing more was sent");
    }
}

/// A second project beside `P`, for the page's project to differ from the
/// open one.
fn another_project(state: &AppState, id: &str) {
    let package: crate::db::ProjectPackage = serde_json::from_value(json!({
        "meta": { "id": id, "name": "Other project", "customer": "Other Co", "site": "Branch", "created_at": 1, "updated_at": 1 },
        "document_version": 1,
        "document": crate::mcp::project::fixture::document()
    }))
    .unwrap();
    crate::db::upsert_project(&state.db.lock().unwrap(), &package).unwrap();
}

fn open(state: &AppState, project: &str) {
    *state.open_project.lock().unwrap() = Some(project.to_string());
}

/// The page names the project it was sent from. When another project was
/// opened meanwhile, turning forwarding on or off, or reading it, is
/// refused: no project's forwarding is turned on to a server meant for
/// another, and turning one off never lands on another while the one meant
/// keeps sending.
#[test]
fn the_page_sets_only_the_project_it_was_sent_from() {
    let state = state();
    another_project(&state, "p2");
    let enabled = |p: &str| status(&state.db.lock().unwrap(), p).unwrap().enabled;
    // Turning on from P's page, after p2 was opened.
    open(&state, "p2");
    let on = forward_set_for(
        &state,
        P,
        true,
        Some("127.0.0.1"),
        Some(9),
        Some("tcp"),
        None,
    );
    assert!(on.is_err(), "refused: {on:?}");
    assert!(!enabled("p2"), "p2 never opted in");
    assert!(!enabled(P), "nor was P turned on");
    assert!(
        forward_status_for(&state, P).is_err(),
        "P's status is not read while p2 is open"
    );
    // Turning on from P's page while P is open.
    open(&state, P);
    assert!(
        forward_set_for(
            &state,
            P,
            true,
            Some("127.0.0.1"),
            Some(9),
            Some("tcp"),
            None
        )
        .unwrap()
        .enabled
    );
    assert!(forward_status_for(&state, P).unwrap().enabled);
    // Turning off from P's page, after p2 was opened.
    open(&state, "p2");
    assert!(forward_set_for(&state, P, false, None, None, None, None).is_err());
    assert!(enabled(P), "refused, and the page says so: P is still on");
    assert!(!enabled("p2"));
    // And from P's page while P is open.
    open(&state, P);
    assert!(
        !forward_set_for(&state, P, false, None, None, None, None)
            .unwrap()
            .enabled
    );
    assert!(!enabled(P));
}

/// Only the certificates of a pasted CA are kept: a key in a form without
/// a "PRIVATE KEY" header pasted beside it (a PuTTY key file, bare base64)
/// is never stored, nor shown back to the page.
#[test]
fn only_the_pasted_certificates_are_kept() {
    let state = state();
    let (ca, _) = authority("Example syslog CA");
    let putty = "PuTTY-User-Key-File-3: ssh-ed25519\nEncryption: none\nComment: fixture\nPublic-Lines: 2\nAAAAC3NzaC1lZDI1NTE5AAAAIFIXTUREFIXTUREFIXTUREFIXTUREFIXTUREFIXTUR\nPrivate-Lines: 1\nAAAAIFIXTUREPRIVATEFIXTUREPRIVATEFIXTUREPRIVATEFIXTUREPRIV\nPrivate-MAC: 0000000000000000000000000000000000000000000000000000000000000000\n";
    let bare = "MC4CAQAwBQYDK2VwBCIEIFIXTUREFIXTUREFIXTUREFIXTUREFIXTUREFIXTUREFIX\n";
    for extra in [putty, bare] {
        for paste in [format!("{ca}\n{extra}"), format!("{extra}\n{ca}")] {
            let to =
                Destination::checked("127.0.0.1", Some(9), Transport::Tls, Some(&paste)).unwrap();
            let kept = to.ca_pem.clone().unwrap();
            assert!(
                !kept.contains("FIXTURE") && !kept.contains("PuTTY") && !kept.contains("Private-"),
                "only the certificate is kept: {kept}"
            );
            assert_eq!(
                certificates(&kept).unwrap(),
                certificates(&ca).unwrap(),
                "the certificate itself is kept whole"
            );
        }
    }
    let shown = set(
        &state,
        P,
        true,
        Some("127.0.0.1"),
        Some(9),
        Some("tls"),
        Some(&format!("{ca}\n{putty}")),
    )
    .unwrap();
    let shown = shown.ca_pem.unwrap();
    assert!(
        !shown.contains("PuTTY") && !shown.contains("FIXTURE"),
        "the page is shown only the certificate: {shown}"
    );
    let stored: String = state
        .db
        .lock()
        .unwrap()
        .query_row(
            "SELECT ca_pem FROM syslog_forward WHERE project_id = ?1",
            [P],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, shown);
}

/// A server that reads `chunk` bytes of what it is sent every `every`, as
/// a collector applying backpressure does; over TLS when given a config.
fn trickling_server(
    tls: Option<Arc<rustls::ServerConfig>>,
    chunk: usize,
    every: Duration,
    stop: Arc<AtomicBool>,
) -> (u16, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let thread = std::thread::spawn(move || {
        let (sock, _) = listener.accept().unwrap();
        sock.set_read_timeout(Some(Duration::from_millis(50)))
            .unwrap();
        let mut stream: Box<dyn Read> = match tls {
            None => Box::new(sock),
            Some(config) => Box::new(rustls::StreamOwned::new(
                rustls::ServerConnection::new(config).unwrap(),
                sock,
            )),
        };
        let mut buf = vec![0u8; chunk];
        while !stop.load(Ordering::SeqCst) {
            let mut read = 0;
            while read < chunk && !stop.load(Ordering::SeqCst) {
                match stream.read(&mut buf[read..]) {
                    Ok(0) => return,
                    Ok(n) => read += n,
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) => {}
                    Err(_) => return,
                }
            }
            std::thread::sleep(every);
        }
    });
    (port, thread)
}

/// A message being written to a server that keeps reading, only slowly,
/// gives up once its time is spent, however much each write moved: the
/// gate it holds, which turning forwarding off waits for, is held no longer
/// than that.
#[test]
fn a_message_is_written_within_its_time_or_not_at_all() {
    let (ca, tls) = authority("Example syslog CA");
    for (transport, config) in [(Transport::Tcp, None), (Transport::Tls, Some(tls))] {
        let stop = Arc::new(AtomicBool::new(false));
        // A trickle of 400 KB a second: a message that waited for each
        // write to move something, rather than for its whole time, would
        // take half a minute or more once the buffers between are full.
        let (port, server) =
            trickling_server(config, 4 * 1024, Duration::from_millis(10), stop.clone());
        let ca = (transport == Transport::Tls).then(|| ca.clone());
        let to = Destination::checked("127.0.0.1", Some(port), transport, ca.as_deref()).unwrap();
        let mut link = Link::open(&to).unwrap();
        let within = Duration::from_millis(1000);
        // Far more than the trickle takes away in that time, once the
        // buffers between are full; each write still moves some of it.
        let message = vec![b'x'; 16 * 1024 * 1024];
        // Room for a busy machine to be late in waking the sender, and
        // still far short of the time the trickle would take.
        let late = Duration::from_secs(5);
        // The system keeps a write's timeout in its own ticks, and may round
        // it up by one.
        let tick = Duration::from_millis(20);
        let mut gave_up = false;
        for _ in 0..16 {
            write_times::watch();
            let started = Instant::now();
            let sent = link.send_within(&message, within);
            let took = started.elapsed();
            assert!(
                took < within + late,
                "{transport:?}: a send took {took:?}, more than its {within:?}"
            );
            // However late the machine runs, what the sender asks for is
            // exact: every write begun before the message's deadline, and
            // given no longer than what is left of it.
            let writes = write_times::taken();
            assert!(!writes.is_empty(), "{transport:?}: the message was written");
            for (i, w) in writes.iter().enumerate() {
                assert!(
                    w.deadline == writes[0].deadline,
                    "{transport:?}: write {i} worked to a deadline of its own"
                );
                assert!(
                    w.looked < w.deadline,
                    "{transport:?}: write {i} was begun after the deadline"
                );
                let timeout = w
                    .timeout
                    .unwrap_or_else(|| panic!("{transport:?}: write {i} was given no time limit"));
                assert!(
                    w.looked + timeout <= w.deadline + tick,
                    "{transport:?}: write {i} was given {timeout:?} with {:?} left",
                    w.deadline - w.looked
                );
            }
            if sent.is_err() {
                gave_up = true;
                break;
            }
        }
        assert!(gave_up, "{transport:?}: the buffers never filled");
        stop.store(true, Ordering::SeqCst);
        drop(link);
        server.join().unwrap();
    }
}

/// A server that accepts and reads nothing until told to, then reads every
/// frame it is sent. Its receive buffer is made as small as the system
/// allows before the connection is accepted, so the connection fills after
/// little more than one record whatever the system's loopback would hold.
fn held_server(
    go: Arc<AtomicBool>,
    got: Arc<Mutex<Vec<Got>>>,
    stop: Arc<AtomicBool>,
) -> (u16, JoinHandle<()>) {
    use socket2::{Domain, Protocol, Socket, Type};
    let socket = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP)).unwrap();
    socket.set_recv_buffer_size(4096).unwrap();
    socket
        .bind(&std::net::SocketAddr::from(([127, 0, 0, 1], 0)).into())
        .unwrap();
    socket.listen(1).unwrap();
    let listener: TcpListener = socket.into();
    let port = listener.local_addr().unwrap().port();
    let thread = std::thread::spawn(move || {
        let (sock, _) = listener.accept().unwrap();
        while !go.load(Ordering::SeqCst) && !stop.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(10));
        }
        sock.set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        read_frames(sock, &stop, &got);
    });
    (port, thread)
}

/// Waits until the worker writing to `port` is held inside one write: a
/// record begun and not finished, and no other begun, for `still`. Returns
/// how many records it had begun, the held one included.
fn held_in_a_write(port: u16, still: Duration, finished: impl Fn() -> bool) -> u64 {
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut seen = writing::to(port);
    let mut since = Instant::now();
    loop {
        assert!(
            !finished(),
            "the worker finished: the connection never filled"
        );
        let now = writing::to(port);
        if now != seen {
            (seen, since) = (now, Instant::now());
        } else if now.1 && since.elapsed() >= still {
            return now.0;
        }
        assert!(
            Instant::now() < deadline,
            "the worker was never held inside a write: {now:?}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Local only coming on waits for a record already being written, and
/// once the change is saved nothing more is written: no record checked
/// before it leaves after it.
#[test]
fn a_record_being_written_is_out_before_local_only_is_saved() {
    let state = state();
    let switch = local_only_switch(&state, Strict::Computer);
    let (go, stop, got) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
        Arc::new(Mutex::new(Vec::new())),
    );
    let (port, server) = held_server(go.clone(), got.clone(), stop.clone());
    turn_on_to(&state, port, "tcp", None);
    // More than the connection holds while the server reads nothing, even
    // where the system will not make the buffers small.
    let pad = "x".repeat(60_000);
    for n in 0..600 {
        ledger::note(
            &state,
            &Secrets::default(),
            Some(P),
            "note",
            "test",
            json!({ "n": n, "pad": pad }),
        )
        .unwrap();
    }
    std::thread::scope(|s| {
        let pumping = s.spawn(|| pump(&state, P, &mut Links::default()));
        // The worker is now stuck writing a record it checked under local
        // only off.
        let held = held_in_a_write(port, Duration::from_secs(1), || pumping.is_finished());
        let saved = Arc::new(AtomicBool::new(false));
        let saving = {
            let saved = saved.clone();
            let (state, switch) = (&state, &switch);
            s.spawn(move || {
                saving_local_only(|| switch(state, true));
                saved.store(true, Ordering::SeqCst);
                state
                    .db
                    .lock()
                    .unwrap()
                    .query_row(
                        "SELECT sent_seq FROM syslog_forward WHERE project_id = ?1",
                        [P],
                        |r| r.get::<_, i64>(0),
                    )
                    .unwrap()
            })
        };
        // As long as that record is still being written, the save waits.
        let watched = Instant::now();
        while watched.elapsed() < Duration::from_millis(500) {
            let done = saved.load(Ordering::SeqCst);
            assert!(
                !(done && writing::to(port) == (held, true)),
                "local only is not saved while a record checked before it is still being written"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        // Windows can still finish a write that seemed stuck (it grows its
        // buffers); then the save goes through after that record, which is
        // what is promised. Where the record is still being written, the save
        // must still be waiting.
        if writing::to(port) == (held, true) {
            assert!(
                !saved.load(Ordering::SeqCst),
                "local only is not saved while a record checked before it is still being written"
            );
        }
        go.store(true, Ordering::SeqCst);
        let sent_when_saved = saving.join().unwrap();
        let refused = pumping.join().unwrap().unwrap_err();
        assert!(refused.contains("Local only"), "{refused}");
        // The worker has closed the connection: once the server has read to
        // its end, it holds everything that ever left, and all of it was
        // handed over before the save.
        let deadline = Instant::now() + Duration::from_secs(30);
        while !server.is_finished() {
            assert!(
                Instant::now() < deadline,
                "the server never saw the connection end"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let received = seqs(&got.lock().unwrap());
        assert!(
            received.iter().all(|s| *s <= sent_when_saved),
            "sent after local only was saved: {received:?} beyond {sent_when_saved}"
        );
        assert!(!status_of(&state).enabled);
    });
    stop.store(true, Ordering::SeqCst);
    server.join().unwrap();
}

/// The worker on a thread of its own, rung from this thread in place of
/// the application's worker.
fn own_worker() -> Arc<Worker> {
    let w = Arc::new(Worker::default());
    TEST_WORKER.with(|t| *t.borrow_mut() = Some(Arc::clone(&w)));
    w
}

/// Stops the test's worker when dropped, so a failed assertion ends the
/// test rather than leaving it waiting on the worker's thread.
struct StopsWorker(Arc<Worker>);

impl Drop for StopsWorker {
    fn drop(&mut self) {
        self.0.bell.stop();
    }
}

fn passes(w: &Worker) -> u64 {
    w.last.lock().unwrap().0
}

/// Whether the last pass found anything to forward.
fn busy(w: &Worker) -> bool {
    w.last.lock().unwrap().1
}

/// With forwarding off everywhere the worker makes one pass at start and
/// then none, records written or not, until forwarding is turned on; then
/// it is woken and sends. Turned off again,
/// it goes back to sleep; stopped, it ends.
#[test]
fn the_worker_sleeps_while_nothing_is_forwarded_and_wakes_when_it_is_turned_on() {
    let state = state();
    let w = own_worker();
    let server = Server::start(0, None, Default::default());
    std::thread::scope(|s| {
        let worker = {
            let (state, w) = (&state, Arc::clone(&w));
            s.spawn(move || run(state, &w))
        };
        let _stops = StopsWorker(Arc::clone(&w));
        wait_until("the first pass", || passes(&w) == 1);
        assert!(!busy(&w), "nothing is forwarded");
        wait_until("the worker to sleep", || w.bell.asleep());
        for n in 1..=20 {
            note(&state, n);
        }
        assert!(w.bell.asleep(), "a record written while off does not ring");
        // Longer than a look used to wait: still no pass, so nothing but a
        // ring wakes it.
        std::thread::sleep(POLL + Duration::from_millis(500));
        assert_eq!(passes(&w), 1, "no pass while nothing is forwarded");
        assert!(
            server.quiet().is_empty() && *server.connections.lock().unwrap() == 0,
            "and nothing is dialled"
        );

        // Asleep without a timer, it can only have sent this because
        // turning forwarding on rang it.
        turn_on_to(&state, server.port, "tcp", None);
        let got = server.wait_for(1);
        assert_eq!(
            got[0].record["kind"], ON_KIND,
            "the record of turning it on"
        );
        // The pass that sent it is counted when it ends.
        wait_until("the pass that sent it", || passes(&w) > 1);
        note(&state, 21);
        assert_eq!(server.wait_for(2).len(), 2, "a record written is sent");

        set(&state, P, false, None, None, None, None).unwrap();
        wait_until("the worker to go back to sleep", || w.bell.asleep());
        let asleep = passes(&w);
        assert!(!busy(&w));
        for n in 22..=30 {
            note(&state, n);
        }
        assert!(w.bell.asleep(), "no ring for a record written while off");
        assert_eq!(passes(&w), asleep, "and no pass");
        assert_eq!(server.quiet().len(), 2, "nothing after turning it off");

        stop();
        worker.join().unwrap();
    });
    assert_eq!(
        *server.connections.lock().unwrap(),
        1,
        "one connection, closed"
    );
}

/// A pass that cannot read which projects forward does not take that for
/// none: the worker keeps looking, uninvited, and a record written meanwhile
/// still rings it. Once the read works again and nothing is forwarded, it
/// sleeps.
#[test]
fn the_worker_keeps_looking_while_it_cannot_read_what_is_forwarded() {
    let state = state();
    let rename = |from: &str, to: &str| {
        state
            .db
            .lock()
            .unwrap()
            .execute_batch(&format!("ALTER TABLE {from} RENAME TO {to}"))
            .unwrap();
    };
    rename("syslog_forward", "syslog_forward_held");
    assert!(
        pass(&state, &mut Links::default(), &mut Retry::new()),
        "an unread pass looks again"
    );
    let w = own_worker();
    std::thread::scope(|s| {
        let worker = {
            let (state, w) = (&state, Arc::clone(&w));
            s.spawn(move || run(state, &w))
        };
        let _stops = StopsWorker(Arc::clone(&w));
        wait_until("the first pass", || passes(&w) >= 1);
        assert!(busy(&w), "it does not know that nothing is forwarded");
        assert!(!w.bell.asleep(), "so it does not sleep untimed");
        assert!(w.awake.load(Ordering::SeqCst), "and a record rings it");
        // A second pass with nobody ringing: it looked again by itself.
        wait_until("a second pass, unrung", || passes(&w) >= 2);
        assert!(busy(&w));
        rename("syslog_forward_held", "syslog_forward");
        wait_until("the worker to sleep once it can read", || w.bell.asleep());
        assert!(!busy(&w));
        stop();
        worker.join().unwrap();
    });
}

/// A worker stopped while it sleeps ends at once; one stopped while it
/// forwards ends after its pass, its connection dropped.
#[test]
fn the_worker_ends_when_stopped_asleep_or_awake() {
    let state = state();
    let w = own_worker();
    std::thread::scope(|s| {
        let worker = {
            let (state, w) = (&state, Arc::clone(&w));
            s.spawn(move || run(state, &w))
        };
        let _stops = StopsWorker(Arc::clone(&w));
        wait_until("the worker to sleep", || w.bell.asleep());
        stop();
        worker.join().unwrap();
    });
    let state = super::super::roundtrip::app_state();
    let w = own_worker();
    let server = Server::start(0, None, Default::default());
    turn_on_to(&state, server.port, "tcp", None);
    std::thread::scope(|s| {
        let worker = {
            let (state, w) = (&state, Arc::clone(&w));
            s.spawn(move || run(state, &w))
        };
        let _stops = StopsWorker(Arc::clone(&w));
        server.wait_for(1);
        wait_until("the pass that sent it", || busy(&w));
        stop();
        worker.join().unwrap();
    });
    assert_eq!(server.quiet().len(), 1);
}
