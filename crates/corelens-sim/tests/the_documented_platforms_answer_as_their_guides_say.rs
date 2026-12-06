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
    let spec: DeviceSpec = serde_yaml_ng::from_str(&format!(
        "{{name: SW-1, address: 127.61.9.1, platform: {platform}, privileged: {privileged}}}"
    ))
    .unwrap();
    Arc::new(Device {
        spec,
        login: Login {
            username: "sim".into(),
            password: "not-a-real-password".into(),
            enable: Some("not-a-real-enable".into()),
            enable_asks_user: false,
        },
        replies: replies
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<BTreeMap<_, _>>(),
    })
}

fn console(d: Arc<Device>) -> (Console, Journal) {
    let journal: Journal = Arc::new(Mutex::new(Vec::new()));
    (Console::new(d, "sim", Arc::clone(&journal)), journal)
}

fn paging(platform: &str, lines: usize) -> Console {
    let mut d = (*device(
        platform,
        true,
        &[("show-long", "line 1\nline 2\nline 3\nline 4\nline 5")],
    ))
    .clone();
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
    assert!(
        first.ends_with(
            "line 1\r\nline 2\r\n-- MORE --, next page: Space, next line: Enter, quit: Control-C"
        ),
        "{first:?}"
    );
    let next = said(&mut c, " ");
    assert!(
        next.starts_with("\r\x1b[Kline 3\r\nline 4\r\n-- MORE --"),
        "{next:?}"
    );
    said(&mut c, "q");
    assert!(said(&mut c, "no page\n").ends_with("SW-1#"));
    let whole = said(&mut c, "show long\n");
    assert!(
        whole.contains("line 5") && whole.ends_with("SW-1#"),
        "{whole:?}"
    );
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

/// AOS-S holds its notice on "Press any key to continue" until a key
/// arrives, which is not typed into the first line.
#[test]
fn aoss_waits_on_any_key_before_its_first_prompt() {
    let (mut c, _) = console(device("aoss", true, &[("show-version", "WC.16.11.0021")]));
    let hello = String::from_utf8_lossy(&c.greeting()).into_owned();
    assert!(
        hello.ends_with("\x1b[2KPress any key to continue"),
        "{hello:?}"
    );
    assert!(
        !hello.contains("SW-1#"),
        "no prompt before the key: {hello:?}"
    );
    assert_eq!(said(&mut c, "\n"), "\r\nSW-1# ");
    assert!(said(&mut c, "show version\n").contains("WC.16.11.0021"));
}

/// AOS-S's `logout` asks whether to log out, one key answering: `n`
/// stays, `y` ends the session. With configuration typed and unsaved it
/// first asks whether to save. A length of 0 is refused, `no page` stops
/// the pager, and `exit` at the manager's level is the operator's prompt.
#[test]
fn aoss_asks_before_it_logs_out_and_pages_until_no_page() {
    let (mut c, _) = console(device("aoss", true, &[]));
    c.greeting();
    said(&mut c, "\n");
    assert!(said(&mut c, "logout\n").ends_with("Do you want to log out [y/n]? "));
    assert_eq!(said(&mut c, "x"), "", "only y or n answers");
    assert_eq!(said(&mut c, "n"), "n\r\nSW-1# ");
    said(&mut c, "logout\n");
    assert_eq!(said(&mut c, "y"), "y\r\n");
    assert!(c.is_closed());

    let (mut c, _) = console(device("aoss", true, &[]));
    c.greeting();
    said(&mut c, "\n");
    said(&mut c, "configure\n");
    said(&mut c, "hostname SW-2\n");
    said(&mut c, "end\n");
    assert!(
        said(&mut c, "logout\n").ends_with("Do you want to save current configuration [y/n/^C]? ")
    );
    assert_eq!(said(&mut c, "n"), "n\r\nDo you want to log out [y/n]? ");
    said(&mut c, "y");
    assert!(c.is_closed());

    let mut c = paging("aoss", 2);
    c.greeting();
    said(&mut c, "\n");
    assert!(said(&mut c, "terminal length 0\n").contains("Invalid input: 0"));
    assert!(said(&mut c, "show long\n")
        .ends_with("-- MORE --, next page: Space, next line: Enter, quit: Control-C"));
    said(&mut c, "q");
    assert!(said(&mut c, "no page\n").ends_with("SW-1# "));
    assert!(said(&mut c, "show long\n").ends_with("line 5\r\nSW-1# "));
    assert!(said(&mut c, "exit\n").ends_with("SW-1> "));
    assert!(said(&mut c, "exit\n").ends_with("Do you want to log out [y/n]? "));
}

/// IOS XR: the prompt names the route processor, there is no `enable`,
/// `terminal length 0` stops IOS's `--More--` (taken off with
/// backspaces), and a length past 512 is refused.
#[test]
fn iosxr_names_its_route_processor_and_pages_as_ios_does() {
    let mut c = paging("cisco_iosxr", 2);
    assert_eq!(c.prompt(), "RP/0/RSP0/CPU0:SW-1#");
    let first = said(&mut c, "show long\n");
    assert!(first.ends_with("line 2\r\n --More-- "), "{first:?}");
    let next = said(&mut c, " ");
    assert!(
        next.starts_with(&format!(
            "{0}{1}{0}line 3",
            "\x08".repeat(10),
            " ".repeat(10)
        )),
        "{next:?}"
    );
    said(&mut c, "q");
    assert!(
        said(&mut c, "terminal length 513\n").contains("% Invalid input detected at '^' marker.")
    );
    assert!(said(&mut c, "terminal length 0\n").ends_with("RP/0/RSP0/CPU0:SW-1#"));
    assert!(said(&mut c, "show long\n").ends_with("line 5\r\nRP/0/RSP0/CPU0:SW-1#"));
    assert!(said(&mut c, "configure\n").ends_with("RP/0/RSP0/CPU0:SW-1(config)#"));
}

/// The Cisco 300 series: `enable` asks for its password, `terminal length`
/// is a word it does not know, and `terminal datadump` stops its line of
/// keys, which spaces between carriage returns take off.
#[test]
fn the_300_series_pages_until_datadump_and_knows_no_terminal_length() {
    let (mut c, _) = console(device("cisco_s300", false, &[]));
    assert_eq!(c.prompt(), "SW-1>");
    assert!(said(&mut c, "enable\n").ends_with("Password: "));
    assert!(said(&mut c, "not-a-real-enable\n").ends_with("SW-1#"));

    let mut c = paging("cisco_s300", 2);
    assert!(said(&mut c, "terminal length 0\n").contains("% Unrecognized command"));
    let marker = "More: <space>,  Quit: q or CTRL+Z, One line: <return> ";
    assert!(said(&mut c, "show long\n").ends_with(&format!("line 2\r\n{marker}")));
    let next = said(&mut c, " ");
    assert!(
        next.starts_with(&format!("\r{}\rline 3", " ".repeat(marker.len()))),
        "{next:?}"
    );
    said(&mut c, "q");
    said(&mut c, "terminal datadump\n");
    assert!(said(&mut c, "show long\n").ends_with("line 5\r\nSW-1#"));
}

/// Viptela OS: `name# `, no `enable`, `paginate false` for the session,
/// and a word it does not know marked with a caret and refused.
#[test]
fn viptela_pages_until_paginate_false_and_refuses_with_a_caret() {
    let mut c = paging("cisco_viptela", 2);
    assert_eq!(c.prompt(), "SW-1# ");
    assert!(said(&mut c, "terminal length 0\n").contains("^\r\nsyntax error: unknown argument"));
    let first = said(&mut c, "show long\n");
    assert!(first.ends_with("line 2\r\n--More--"), "{first:?}");
    assert!(said(&mut c, " ").starts_with("\r        \rline 3"));
    said(&mut c, "q");
    said(&mut c, "paginate false\n");
    assert!(said(&mut c, "show long\n").ends_with("line 5\r\nSW-1# "));
    assert!(said(&mut c, "config\n").ends_with("SW-1(config)# "));
}

/// AireOS asks for the user (echoed) and the password (not) in the shell,
/// asks again where either is wrong, and `config paging disable` stops its
/// `--More-- or (q)uit`.
#[test]
fn aireos_logs_in_in_the_shell_and_pages_until_paging_is_disabled() {
    let (mut c, _) = console(device(
        "cisco_wlc_aireos",
        true,
        &[("show-long", "line 1\nline 2\nline 3\nline 4\nline 5")],
    ));
    let hello = String::from_utf8_lossy(&c.greeting()).into_owned();
    assert!(hello.ends_with("(Cisco Controller)\r\nUser: "), "{hello:?}");
    assert_eq!(said(&mut c, "sim\n"), "sim\r\nPassword:");
    assert_eq!(
        said(&mut c, "wrong\n"),
        "\r\nUser: ",
        "a wrong password asks again"
    );
    said(&mut c, "sim\n");
    assert_eq!(said(&mut c, "not-a-real-password\n"), "\r\n(SW-1) >");
    assert!(said(&mut c, "show nothing\n")
        .contains("Incorrect Usage. Use the '?' or <TAB> key to list commands."));
    assert!(said(&mut c, "config paging disable\n").ends_with("(SW-1) >"));
    assert!(said(&mut c, "show long\n").ends_with("line 5\r\n(SW-1) >"));
    said(&mut c, "logout\n");
    assert!(c.is_closed(), "nothing unsaved: logout ends the session");

    let (mut c, _) = console(device("cisco_wlc_aireos", true, &[]));
    c.greeting();
    said(&mut c, "sim\n");
    said(&mut c, "not-a-real-password\n");
    assert!(said(&mut c, "config\n").ends_with("(SW-1) config>"));
    said(&mut c, "sysname WLC-2\n");
    said(&mut c, "exit\n");
    assert!(said(&mut c, "logout\n").ends_with("Would you like to save them now? (y/N) "));
    assert!(!c.is_closed());
    said(&mut c, "n\n");
    assert!(c.is_closed());
}
