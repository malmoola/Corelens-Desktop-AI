//! The platforms the simulator learned after its first eight, each as its
//! vendor documents its CLI (the documents are named in each platform's
//! module under `src/platform/`): the prompt in each view, how a session
//! leaves, the pager's marker and wipe, the session command that turns the
//! pager off, and the words for a command the device does not have. None of
//! it is evidence about hardware.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use corelens_sim::network::{Device, DeviceSpec, Login};
use corelens_sim::{Console, Platform};

fn device(platform: &str, extra: &str, replies: &[(&str, String)]) -> Arc<Device> {
    let spec: DeviceSpec = serde_yaml_ng::from_str(&format!(
        "{{name: SW-1, address: 127.99.0.1, platform: {platform}{extra}}}"
    ))
    .unwrap();
    let login = Login {
        username: "sim".into(),
        password: "not-a-real-password".into(),
        enable: Some("not-a-real-enable".into()),
        enable_asks_user: false,
    };
    Arc::new(Device {
        spec,
        login,
        replies: replies
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect::<BTreeMap<_, _>>(),
    })
}

fn console(d: Arc<Device>) -> Console {
    Console::new(d, "sim", Arc::new(Mutex::new(Vec::new())))
}

/// What the console prints for `line` typed and ended.
fn typed(c: &mut Console, line: &str) -> String {
    String::from_utf8_lossy(&c.input(format!("{line}\r").as_bytes())).into_owned()
}

fn lines(n: usize) -> String {
    (1..=n)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n")
}

// ------------------------------------------------------------- Comware

#[test]
fn comware_shows_user_view_and_system_view_and_quit_leaves_each() {
    let mut c = console(device("hpe_comware", "", &[]));
    assert!(String::from_utf8_lossy(&c.greeting()).ends_with("<SW-1>"));
    assert!(typed(&mut c, "system-view").ends_with("[SW-1]"));
    assert!(typed(&mut c, "quit").ends_with("<SW-1>"));
    assert!(typed(&mut c, "system-view").ends_with("[SW-1]"));
    assert!(typed(&mut c, "return").ends_with("<SW-1>"));
    typed(&mut c, "quit");
    assert!(c.is_closed(), "quit in user view ends the session");
}

#[test]
fn comware_refuses_a_command_it_does_not_have_with_its_own_words() {
    let mut c = console(device("hpe_comware", "", &[]));
    let out = typed(&mut c, "show version");
    assert!(
        out.contains("% Unrecognized command found at '^' position."),
        "{out:?}"
    );
    assert!(out.ends_with("<SW-1>"));
}

#[test]
fn comware_pages_at_its_marker_wipes_it_with_the_cursor_and_screen_length_disable_stops_it() {
    let d = device(
        "hpe_comware",
        ", page_lines: 3",
        &[("display-version", lines(6))],
    );
    let mut c = console(Arc::clone(&d));
    let out = typed(&mut c, "display version");
    assert!(out.ends_with("line 3\r\n  ---- More ----"), "{out:?}");
    let next = String::from_utf8_lossy(&c.input(b" ")).into_owned();
    assert!(
        next.starts_with(&format!("\x1b[16D{}\x1b[16Dline 4", " ".repeat(16))),
        "{next:?}"
    );
    let mut c = console(d);
    assert_eq!(
        typed(&mut c, "screen-length disable"),
        "screen-length disable\r\n<SW-1>"
    );
    assert!(
        typed(&mut c, "display version").ends_with("line 6\r\n<SW-1>"),
        "no pager once it is disabled"
    );
}

// ----------------------------------------------------------------- VRP

#[test]
fn vrp_shows_user_view_and_system_view_and_quit_leaves_each() {
    let mut c = console(device("huawei_vrp", "", &[]));
    assert!(String::from_utf8_lossy(&c.greeting()).ends_with("<SW-1>"));
    assert!(typed(&mut c, "system-view").ends_with("[SW-1]"));
    assert!(typed(&mut c, "return").ends_with("<SW-1>"));
    typed(&mut c, "quit");
    assert!(c.is_closed(), "quit in user view ends the session");
}

#[test]
fn vrp_refuses_a_command_it_does_not_have_with_its_own_words() {
    let mut c = console(device("huawei_vrp", "", &[]));
    let out = typed(&mut c, "show version");
    assert!(
        out.contains("Error: Unrecognized command found at '^' position."),
        "{out:?}"
    );
    assert!(out.ends_with("<SW-1>"));
}

#[test]
fn vrp_turns_paging_off_for_the_terminal_and_asks_before_it_changes_the_width() {
    let d = device(
        "huawei_vrp",
        ", page_lines: 3",
        &[("display-version", lines(6))],
    );
    let mut c = console(d);
    assert!(typed(&mut c, "display version").ends_with("  ---- More ----"));
    let mut c = console(device(
        "huawei_vrp",
        ", page_lines: 3",
        &[("display-version", lines(6))],
    ));
    let out = typed(&mut c, "screen-length 0 temporary");
    assert!(
        out.contains(
            "Info: The configuration takes effect on the current user terminal interface only."
        ),
        "{out:?}"
    );
    assert!(out.ends_with("<SW-1>"));
    let out = typed(&mut c, "screen-width 256");
    assert!(out.ends_with("Continue? [Y/N]:"), "{out:?}");
    assert!(
        typed(&mut c, "y").ends_with("<SW-1>"),
        "the answer brings the prompt back"
    );
    assert!(
        typed(&mut c, "display version").ends_with("line 6\r\n<SW-1>"),
        "no pager once it is off"
    );
}

// ----------------------------------------------------------------- ICX

#[test]
fn icx_names_ssh_in_its_prompt_takes_the_enable_password_and_exits_a_mode_at_a_time() {
    let mut c = console(device("ruckus_icx", ", privileged: false", &[]));
    assert!(String::from_utf8_lossy(&c.greeting()).ends_with("SSH@SW-1>"));
    assert!(typed(&mut c, "enable").ends_with("Password: "));
    assert!(typed(&mut c, "not-a-real-enable").ends_with("SSH@SW-1#"));
    assert!(typed(&mut c, "configure terminal").ends_with("SSH@SW-1(config)#"));
    assert!(typed(&mut c, "exit").ends_with("SSH@SW-1#"));
    assert!(typed(&mut c, "exit").ends_with("SSH@SW-1>"));
    typed(&mut c, "exit");
    assert!(c.is_closed(), "exit in user EXEC ends the session");
}

#[test]
fn icx_refuses_a_command_it_does_not_have_with_its_own_words() {
    let mut c = console(device("ruckus_icx", "", &[]));
    let out = typed(&mut c, "display version");
    assert!(
        out.contains("Invalid input -> display version\r\nType ? for a list"),
        "{out:?}"
    );
    assert!(out.ends_with("SSH@SW-1#"));
}

#[test]
fn icx_pages_at_its_long_marker_blanks_it_and_skip_page_display_stops_it() {
    let d = device(
        "ruckus_icx",
        ", page_lines: 3",
        &[("show-version", lines(6))],
    );
    let mut c = console(Arc::clone(&d));
    let marker = "--More--, next page: Space, next line: Return key, quit: Control-c";
    assert!(typed(&mut c, "show version").ends_with(&format!("line 3\r\n{marker}")));
    let next = String::from_utf8_lossy(&c.input(b" ")).into_owned();
    assert!(
        next.starts_with(&format!("\r{}\rline 4", " ".repeat(marker.len()))),
        "{next:?}"
    );
    let mut c = console(d);
    assert_eq!(
        typed(&mut c, "skip-page-display"),
        "skip-page-display\r\nSSH@SW-1#"
    );
    assert!(typed(&mut c, "show version").ends_with("line 6\r\nSSH@SW-1#"));
}

// ---------------------------------------------------------------- EXOS

#[test]
fn exos_counts_commands_in_its_prompt_and_exit_ends_the_session() {
    let mut c = console(device("extreme_exos", "", &[]));
    assert!(String::from_utf8_lossy(&c.greeting()).ends_with("SW-1.1 # "));
    assert!(typed(&mut c, "disable clipaging").ends_with("SW-1.2 # "));
    assert!(
        typed(&mut c, "").ends_with("SW-1.2 # "),
        "an empty line is not counted"
    );
    assert!(typed(&mut c, "show version").ends_with("SW-1.3 # "));
    typed(&mut c, "exit");
    assert!(c.is_closed());
}

#[test]
fn exos_refuses_a_command_it_does_not_have_with_its_own_words() {
    let mut c = console(device("extreme_exos", "", &[]));
    let out = typed(&mut c, "display version");
    assert!(
        out.contains("%% Invalid input detected at '^' marker."),
        "{out:?}"
    );
}

#[test]
fn exos_pages_at_its_press_space_prompt_blanks_it_and_disable_clipaging_stops_it() {
    let d = device(
        "extreme_exos",
        ", page_lines: 3",
        &[("show-version", lines(6))],
    );
    let mut c = console(Arc::clone(&d));
    let marker = "Press <SPACE> to continue or <Q> to quit:";
    assert!(typed(&mut c, "show version").ends_with(&format!("line 3\r\n{marker}")));
    let next = String::from_utf8_lossy(&c.input(b" ")).into_owned();
    assert!(
        next.starts_with(&format!("\r{}\rline 4", " ".repeat(marker.len()))),
        "{next:?}"
    );
    let mut c = console(d);
    assert_eq!(
        typed(&mut c, "disable clipaging"),
        "disable clipaging\r\nSW-1.2 # "
    );
    assert_eq!(
        typed(&mut c, "disable cli prompting"),
        "disable cli prompting\r\nSW-1.3 # "
    );
    assert!(typed(&mut c, "show version").ends_with("line 6\r\nSW-1.4 # "));
}

// ------------------------------------------------------------- ArubaOS

#[test]
fn arubaos_names_its_host_in_parentheses_takes_the_enable_password_and_pages_off_only_once_enabled()
{
    let d = device(
        "aruba_os",
        ", privileged: false, page_lines: 3",
        &[("show-version", lines(6))],
    );
    let mut c = console(d);
    assert!(String::from_utf8_lossy(&c.greeting()).ends_with("(SW-1) >"));
    assert!(
        typed(&mut c, "no paging").contains("% Invalid input detected at '^' marker."),
        "not in user mode"
    );
    assert!(typed(&mut c, "enable").ends_with("Password: "));
    assert!(typed(&mut c, "not-a-real-enable").ends_with("(SW-1) #"));
    assert!(typed(&mut c, "configure terminal").ends_with("(SW-1) (config) #"));
    assert!(typed(&mut c, "exit").ends_with("(SW-1) #"));
    assert_eq!(typed(&mut c, "no paging"), "no paging\r\n(SW-1) #");
    assert!(typed(&mut c, "show version").ends_with("line 6\r\n(SW-1) #"));
    assert!(typed(&mut c, "disable").ends_with("(SW-1) >"));
    typed(&mut c, "exit");
    assert!(c.is_closed());
}

#[test]
fn arubaos_pages_at_its_marker_and_blanks_it() {
    let mut c = console(device(
        "aruba_os",
        ", page_lines: 3",
        &[("show-version", lines(6))],
    ));
    let marker = "--More-- (q) quit (u) pageup (/) search (n) repeat";
    assert!(typed(&mut c, "show version").ends_with(&format!("line 3\r\n{marker}")));
    let next = String::from_utf8_lossy(&c.input(b" ")).into_owned();
    assert!(
        next.starts_with(&format!("\r{}\rline 4", " ".repeat(marker.len()))),
        "{next:?}"
    );
}

// --------------------------------------------------------- FortiSwitch

#[test]
fn fortiswitch_shows_its_prompt_and_object_and_exit_ends_the_session() {
    let mut c = console(device("fortiswitch", "", &[]));
    assert!(String::from_utf8_lossy(&c.greeting()).ends_with("SW-1 # "));
    assert!(typed(&mut c, "config system interface").ends_with("SW-1 (interface) # "));
    assert!(typed(&mut c, "end").ends_with("SW-1 # "));
    let out = typed(&mut c, "show version");
    assert!(
        out.contains("command parse error before 'version'\r\nCommand fail. Return code -61"),
        "{out:?}"
    );
    typed(&mut c, "exit");
    assert!(c.is_closed());
}

#[test]
fn fortiswitch_pages_at_more_and_blanks_it() {
    let mut c = console(device(
        "fortiswitch",
        ", page_lines: 3",
        &[("get-system-status", lines(6))],
    ));
    assert!(typed(&mut c, "get system status").ends_with("line 3\r\n--More-- "));
    let next = String::from_utf8_lossy(&c.input(b" ")).into_owned();
    assert!(
        next.starts_with(&format!("\r{}\rline 4", " ".repeat(9))),
        "{next:?}"
    );
}

#[test]
fn fortiswitch_may_wait_for_its_banner_to_be_accepted() {
    let mut c = console(device(
        "fortiswitch",
        ", banner: simulated, banner_accept: true",
        &[],
    ));
    assert!(String::from_utf8_lossy(&c.greeting()).ends_with("(Press 'a' to accept):"));
    assert!(String::from_utf8_lossy(&c.input(b"a")).ends_with("SW-1 # "));
}

/// Each added platform by its catalog's name.
const ADDED: &[(&str, Platform)] = &[
    ("hpe_comware", Platform::HpeComware),
    ("huawei_vrp", Platform::HuaweiVrp),
    ("ruckus_icx", Platform::RuckusIcx),
    ("extreme_exos", Platform::ExtremeExos),
    ("aruba_os", Platform::ArubaOs),
    ("fortiswitch", Platform::Fortiswitch),
];

#[test]
fn the_added_platforms_are_named_as_their_catalogs() {
    for (name, platform) in ADDED {
        let d = device(name, "", &[]);
        assert_eq!(d.spec.platform, *platform);
    }
}
