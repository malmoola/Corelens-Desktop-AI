//! How each platform's CLI looks from a session: its prompts, what it says
//! to a command it does not know, the session commands (paging, width) it
//! accepts quietly, its pager's marker and how the marker is wiped, and how
//! a context shows in its prompt. Taken from the prompt patterns and
//! `on_open` commands in `resources/catalog/*.yaml`, which the engines use
//! to recognise the device, so the simulator is held to what they expect.

use serde::Deserialize;

// Platforms added one operating system at a time, each in a module of its own.
mod onyx;
mod dell_os10;
mod esxi;
mod linux;
mod windows;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    /// IOS and IOS-XE, the 9800 wireless controller among them.
    CiscoIos,
    CiscoNxos,
    CiscoAsa,
    /// FTD's own CLI (`>`), as reached by SSH to the device.
    CiscoFtd,
    Fortios,
    Panos,
    AristaEos,
    Junos,
    // Added one operating system at a time, each from its vendor's
    // documentation, in a module of its own under `platform/`.
    /// NVIDIA Onyx (MLNX-OS Ethernet): `platform/onyx.rs`.
    Onyx,
    /// Dell SmartFabric OS10: `platform/dell_os10.rs`.
    DellOs10,
    /// VMware ESXi's shell: `platform/esxi.rs`.
    Esxi,
    /// A Linux host's shell, Proxmox VE among them (catalog `hosts`): `platform/linux.rs`.
    Linux,
    /// Windows over OpenSSH with PowerShell as its shell: `platform/windows.rs`.
    Windows,
}

/// Where in the CLI a session is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    /// User EXEC (`>` on Cisco-like platforms).
    Exec,
    /// Privileged EXEC (`#`).
    Privileged,
    /// Configuration, with the nested context names FortiOS shows.
    Config(Vec<String>),
}

impl Platform {
    pub fn prompt(self, host: &str, user: &str, mode: &Mode) -> String {
        use Platform::*;
        match (self, mode) {
            (CiscoIos | CiscoNxos | CiscoAsa | AristaEos, Mode::Exec) => format!("{host}>"),
            (CiscoIos | CiscoNxos | CiscoAsa | AristaEos, Mode::Privileged) => format!("{host}#"),
            (CiscoIos | CiscoNxos | CiscoAsa | AristaEos, Mode::Config(_)) => format!("{host}(config)#"),
            (CiscoFtd, _) => "> ".into(),
            (Fortios, Mode::Config(path)) if !path.is_empty() => format!("{host} ({}) # ", path.last().map(String::as_str).unwrap_or_default()),
            (Fortios, _) => format!("{host} # "),
            (Panos | Junos, Mode::Config(_)) => format!("{user}@{host}# "),
            (Panos | Junos, _) => format!("{user}@{host}> "),
            (Onyx, m) => onyx::prompt(host, m),
            (DellOs10, m) => dell_os10::prompt(host, m),
            (Esxi, _) => esxi::prompt(host, user),
            (Linux, _) => linux::prompt(host, user),
            (Windows, _) => windows::prompt(user),
        }
    }

    /// The reply to a command the device does not have.
    pub fn unknown(self, command: &str) -> String {
        use Platform::*;
        match self {
            CiscoIos | AristaEos => "              ^\n% Invalid input detected at '^' marker.\n".into(),
            CiscoNxos => "                ^\n% Invalid command at '^' marker.\n".into(),
            CiscoAsa => "          ^\nERROR: % Invalid input detected at '^' marker.\n".into(),
            CiscoFtd => format!("Invalid command: {command}\n"),
            Fortios => "Unknown action 0\nCommand fail. Return code -1\n".into(),
            Panos => format!("Unknown command: {}\nInvalid syntax.\n", command.split_whitespace().last().unwrap_or(command)),
            Junos => format!("                ^\nsyntax error, expecting <command>.\n{}\n", command),
            Onyx => onyx::unknown(command),
            DellOs10 => dell_os10::unknown(),
            Esxi => esxi::unknown(command),
            Linux => linux::unknown(command),
            Windows => windows::unknown(command),
        }
    }

    /// Session commands answered with nothing: paging, width, the
    /// output mode. Matched on their first words.
    pub fn is_session_command(self, command: &str) -> bool {
        let c = command.trim().to_ascii_lowercase();
        let starts = |p: &str| c == p || c.starts_with(&format!("{p} "));
        use Platform::*;
        match self {
            CiscoIos | CiscoNxos | AristaEos => starts("terminal length") || starts("terminal width") || starts("terminal no monitor") || starts("terminal monitor"),
            CiscoAsa => starts("terminal pager") || starts("terminal width"),
            CiscoFtd => starts("terminal pager"),
            Fortios => starts("set output") || starts("set console"),
            Panos => starts("set cli"),
            Junos => starts("set cli"),
            Onyx => onyx::is_session_command(&starts),
            DellOs10 => dell_os10::is_session_command(&starts),
            Esxi | Linux | Windows => false,
        }
    }

    /// The command that asks to be privileged, where there is one.
    pub fn escalates(self, command: &str) -> bool {
        matches!(self, Platform::CiscoIos | Platform::CiscoNxos | Platform::CiscoAsa | Platform::AristaEos | Platform::Onyx) && command.trim() == "enable"
    }

    /// Whether `enable` asks for a password where the login has one. Onyx's
    /// does not.
    pub fn enable_asks_password(self) -> bool {
        !matches!(self, Platform::Onyx)
    }

    /// Whether the platform has a pager at all. A shell prints a reply
    /// whole.
    pub fn has_pager(self) -> bool {
        !matches!(self, Platform::Esxi | Platform::Linux | Platform::Windows)
    }

    pub fn enters_config(self, command: &str) -> bool {
        let c = command.trim();
        match self {
            Platform::CiscoIos | Platform::CiscoNxos | Platform::CiscoAsa | Platform::AristaEos => {
                c == "configure terminal" || c == "conf t" || c == "configure" || c.starts_with("configure session")
            }
            Platform::Panos | Platform::Junos => c == "configure" || c == "configure private" || c == "configure exclusive",
            // FortiOS: every `config <path>` nests one deeper.
            Platform::Fortios => c.starts_with("config "),
            Platform::CiscoFtd => false,
            Platform::Onyx => onyx::enters_config(c),
            Platform::DellOs10 => dell_os10::enters_config(c),
            Platform::Esxi | Platform::Linux | Platform::Windows => false,
        }
    }

    pub fn is_logout(self, command: &str) -> bool {
        matches!(command.trim(), "exit" | "logout" | "quit")
    }

    /// The page length a session starts with when its device pages: a vty's
    /// 24 lines on every platform simulated.
    pub fn page_length(self) -> usize {
        24
    }

    /// What a session command does to paging, where it is one that sets it:
    /// `Some(None)` turns it off, `Some(Some(n))` pages at `n` lines.
    /// FortiOS has none: its paging is the console's configuration.
    pub fn sets_paging(self, command: &str) -> Option<Option<usize>> {
        let lower = command.trim().to_ascii_lowercase();
        let words: Vec<&str> = lower.split_whitespace().collect();
        let lines = |n: &str| n.parse::<usize>().ok().map(|n| (n > 0).then_some(n));
        use Platform::*;
        match (self, words.as_slice()) {
            (CiscoIos | CiscoNxos | AristaEos, ["terminal" | "term", "length" | "len", n]) => lines(n),
            (CiscoAsa | CiscoFtd, ["terminal", "pager", n] | ["terminal", "pager", "lines", n]) => lines(n),
            (Junos, ["set", "cli", "screen-length", n]) => lines(n),
            (Panos, ["set", "cli", "pager", "off"]) => Some(None),
            (Panos, ["set", "cli", "pager", "on"]) => Some(Some(self.page_length())),
            (Onyx, w) => onyx::sets_paging(w),
            (DellOs10, w) => dell_os10::sets_paging(w),
            _ => None,
        }
    }

    /// The pager's marker after a page, given the lines on screen (`from`
    /// to `to`, counted from 1) and the reply's whole length. Written from
    /// each vendor's documentation and the patterns netmiko and scrapli
    /// match; not checked against a device.
    pub fn more(self, from: usize, to: usize, total: usize) -> String {
        use Platform::*;
        match self {
            CiscoIos | AristaEos => " --More-- ".into(),
            // NX-OS draws its marker in reverse video.
            CiscoNxos => "\x1b[7m--More--\x1b[m".into(),
            CiscoAsa | CiscoFtd => "<--- More --->".into(),
            Fortios => "--More-- ".into(),
            // PAN-OS pages through `less`, which names the lines on screen.
            Panos => format!("lines {from}-{to} "),
            Junos => format!("---(more {}%)---", (to * 100).checked_div(total).unwrap_or(100).min(99)),
            Onyx => onyx::more(from, to),
            DellOs10 => dell_os10::MORE.into(),
            // A shell has no pager.
            Esxi | Linux | Windows => String::new(),
        }
    }

    /// What takes a marker off the line once a key is pressed: backspaces
    /// over it on IOS and EOS, an erase-line code where the terminal is
    /// driven by escape codes, spaces between carriage returns elsewhere.
    pub fn wipe(self, marker: &str) -> String {
        let width = visible_width(marker);
        use Platform::*;
        match self {
            CiscoIos | AristaEos => format!("{}{}{}", "\x08".repeat(width), " ".repeat(width), "\x08".repeat(width)),
            CiscoNxos | Panos | Onyx => "\r\x1b[K".into(),
            CiscoAsa | CiscoFtd | Fortios | Junos | DellOs10 | Esxi | Linux | Windows => format!("\r{}\r", " ".repeat(width)),
        }
    }

    /// The prompt's host part inside a context: `FW-1/CUST-A` on an ASA,
    /// `PA-1(vsys2)` on PAN-OS. FortiOS shows its VDOM as a configuration
    /// path instead.
    pub fn in_context(self, host: &str, context: Option<&str>) -> String {
        match (self, context) {
            (Platform::CiscoAsa, Some(c)) => format!("{host}/{c}"),
            (Platform::Panos, Some(c)) => format!("{host}({c})"),
            _ => host.to_string(),
        }
    }
}

/// Columns a text takes on a terminal: its characters less escape codes.
fn visible_width(text: &str) -> usize {
    let mut width = 0;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // CSI: `ESC [`, parameters, then one final letter.
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else if !c.is_control() {
            width += 1;
        }
    }
    width
}
