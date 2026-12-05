//! The platforms built from vendor documentation for the Rust session
//! engine's per-OS work, each held to what its guides say a session sees:
//! the prompt, the pager and its wipe, the command that turns paging off,
//! the refusal, and the login and logout quirks. None of this is hardware
//! evidence; it pins the simulator to the documents it was written from.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use corelens_sim::network::{Device, DeviceSpec, Login};
use corelens_sim::{Console, Journal};

/// A device of `platform` (its name in `network.yaml`).
fn device(platform: &str, privileged: bool, replies: &[(&str, &str)]) -> Arc<Device> {
    let spec: DeviceSpec = serde_yaml_ng::from_str(&format!("{{name: SW-1, address: 127.61.9.1, platform: {platform}, privileged: {privileged}}}")).unwrap();
    Arc::new(Device {
        spec,
        login: Login { username: "sim".into(), password: "not-a-real-password".into(), enable: Some("not-a-real-enable".into()) },
        replies: replies.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<BTreeMap<_, _>>(),
    })
}

fn console(d: Arc<Device>) -> (Console, Journal) {
    let journal: Journal = Arc::new(Mutex::new(Vec::new()));
    (Console::new(d, "sim", Arc::clone(&journal)), journal)
}

fn paging(platform: &str, lines: usize) -> Console {
    let mut d = (*device(platform, true, &[("show-long", "line 1\nline 2\nline 3\nline 4\nline 5")])).clone();
    d.spec.page_lines = Some(lines);
    console(Arc::new(d)).0
}

fn said(c: &mut Console, typed: &str) -> String {
    String::from_utf8_lossy(&c.input(typed.as_bytes())).into_owned()
}

/// AOS-CX: `name#`, a whole line of help after `-- MORE --` that an
/// erase-line code takes off, `no page` for the session, and the word it
/// could not read named after `Invalid input:`.
#[test]
fn aoscx_pages_with_its_help_line_and_no_page_stops_it() {
    let mut c = paging("aoscx", 2);
    assert_eq!(c.prompt(), "SW-1#");
    let first = said(&mut c, "show long\n");
    assert!(first.ends_with("line 1\r\nline 2\r\n-- MORE --, next page: Space, next line: Enter, quit: Control-C"), "{first:?}");
    let next = said(&mut c, " ");
    assert!(next.starts_with("\r\x1b[Kline 3\r\nline 4\r\n-- MORE --"), "{next:?}");
    said(&mut c, "q");
    assert!(said(&mut c, "no page\n").ends_with("SW-1#"));
    let whole = said(&mut c, "show long\n");
    assert!(whole.contains("line 5") && whole.ends_with("SW-1#"), "{whole:?}");
    assert!(said(&mut c, "show nothing\n").contains("Invalid input: nothing"));
}

/// An AOS-CX operator (`name>`) reaches the manager's `#` with `enable`.
#[test]
fn an_aoscx_operator_enables_with_the_password() {
    let (mut c, _) = console(device("aoscx", false, &[]));
    assert_eq!(c.prompt(), "SW-1>");
    assert!(said(&mut c, "enable\n").ends_with("Password: "));
    assert!(said(&mut c, "not-a-real-enable\n").ends_with("SW-1#"));
}
