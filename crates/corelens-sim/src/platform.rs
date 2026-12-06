//! How each platform's CLI looks from a session: its prompts, what it says
//! to a command it does not know, the session commands (paging, width) it
//! accepts quietly, its pager's marker and how the marker is wiped, and how
//! a context shows in its prompt. Taken from the prompt patterns and
//! `on_open` commands in `resources/catalog/*.yaml`, which the engines use
//! to recognise the device, so the simulator is held to what they expect.

use serde::Deserialize;

// Platforms built from vendor documentation for the Rust session engine's
// per-OS agreement work, one module each. None is hardware evidence.
pub(crate) mod aireos;
mod aoscx;
pub(crate) mod aoss;
mod iosxr;
mod s300;
mod viptela;

pub mod dialect;

mod arubaos;
mod comware;
mod exos;
mod fortiswitch;
mod icx;
mod vrp;

mod cumulus;
mod routeros;
mod sonic;
mod vyatta;

mod dell_os10;
mod esxi;
mod linux;
mod onyx;
mod windows;

use dialect::Dialect;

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
    /// AOS-CX, the Aruba CX switches (`platform/aoscx.rs`).
    Aoscx,
    /// AOS-S, the ArubaOS-Switch and ProCurve switches (`platform/aoss.rs`).
    Aoss,
    /// IOS XR, Cisco's service-provider routers (`platform/iosxr.rs`).
    CiscoIosxr,
    /// The Cisco 300 series managed switches (`platform/s300.rs`).
    CiscoS300,
    /// Viptela OS, the vEdge routers of Cisco SD-WAN (`platform/viptela.rs`).
    CiscoViptela,
    /// AireOS, the Cisco wireless LAN controllers (`platform/aireos.rs`).
    CiscoWlcAireos,
    // Each platform below is a module of its own, built from its vendor's
    // documentation (see `dialect`).
    HpeComware,
    HuaweiVrp,
    RuckusIcx,
    ExtremeExos,
    ArubaOs,
    Fortiswitch,
    /// MikroTik RouterOS, from its documentation (`platform/routeros.rs`).
    MikrotikRouteros,
    /// Ubiquiti EdgeOS, Vyatta's shell, from its documentation
    /// (`platform/vyatta.rs`).
    UbiquitiEdgeos,
    /// VyOS, Vyatta's shell, from its documentation (`platform/vyatta.rs`).
    Vyos,
    /// NVIDIA Cumulus Linux with NCLU, from its documentation
    /// (`platform/cumulus.rs`).
    Cumulus,
    /// NVIDIA Cumulus Linux with NVUE, from its documentation
    /// (`platform/cumulus.rs`).
    CumulusNvue,
    /// SONiC, from its command reference (`platform/sonic.rs`).
    Sonic,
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
            (CiscoIos | CiscoNxos | CiscoAsa | AristaEos, Mode::Config(_)) => {
                format!("{host}(config)#")
            }
            (CiscoFtd, _) => "> ".into(),
            (Fortios, Mode::Config(path)) if !path.is_empty() => format!(
                "{host} ({}) # ",
                path.last().map(String::as_str).unwrap_or_default()
            ),
            (Fortios, _) => format!("{host} # "),
            (Panos | Junos, Mode::Config(_)) => format!("{user}@{host}# "),
            (Panos | Junos, _) => format!("{user}@{host}> "),
            (Aoscx, mode) => aoscx::prompt(host, mode),
            (Aoss, mode) => aoss::prompt(host, mode),
            (CiscoIosxr, mode) => iosxr::prompt(host, mode),
            (CiscoS300, mode) => s300::prompt(host, mode),
            (CiscoViptela, mode) => viptela::prompt(host, mode),
            (CiscoWlcAireos, mode) => aireos::prompt(host, mode),
            (HpeComware | HuaweiVrp | RuckusIcx | ExtremeExos | ArubaOs | Fortiswitch, _) => {
                self.added(|d| d.prompt(host, user, mode, 0))
            }
            (MikrotikRouteros, _) => routeros::prompt(host, user),
            (UbiquitiEdgeos | Vyos, mode) => {
                vyatta::prompt(host, user, matches!(mode, Mode::Config(_)))
            }
            (Cumulus | CumulusNvue, _) => cumulus::prompt(host, user),
            (Sonic, _) => sonic::prompt(host, user),
            (Onyx, m) => onyx::prompt(host, m),
            (DellOs10, m) => dell_os10::prompt(host, m),
            (Esxi, _) => esxi::prompt(host, user),
            (Linux, _) => linux::prompt(host, user),
            (Windows, _) => windows::prompt(user),
        }
    }

    /// The prompt after `count` commands typed in the session: the same as
    /// [`Platform::prompt`] but where the platform's prompt counts them.
    pub fn prompt_after(self, host: &str, user: &str, mode: &Mode, count: usize) -> String {
        match self.dialect() {
            Some(d) => d.prompt(host, user, mode, count),
            None => self.prompt(host, user, mode),
        }
    }

    /// The module of a platform that answers through [`Dialect`]; `None` for
    /// the first eight and for those whose modules the matches here call.
    pub fn dialect(self) -> Option<&'static dyn Dialect> {
        use Platform::*;
        match self {
            CiscoIos | CiscoNxos | CiscoAsa | CiscoFtd | Fortios | Panos | AristaEos | Junos => {
                None
            }
            Aoscx | Aoss | CiscoIosxr | CiscoS300 | CiscoViptela | CiscoWlcAireos => None,
            MikrotikRouteros | UbiquitiEdgeos | Vyos | Cumulus | CumulusNvue | Sonic => None,
            Onyx | DellOs10 | Esxi | Linux | Windows => None,
            HpeComware => Some(&comware::Comware),
            HuaweiVrp => Some(&vrp::Vrp),
            RuckusIcx => Some(&icx::Icx),
            ExtremeExos => Some(&exos::Exos),
            ArubaOs => Some(&arubaos::ArubaOs),
            Fortiswitch => Some(&fortiswitch::FortiSwitch),
        }
    }

    fn added<T>(self, f: impl FnOnce(&dyn Dialect) -> T) -> T {
        f(self.dialect().expect("an added platform has its dialect"))
    }

    /// The reply to a command the device does not have.
    pub fn unknown(self, command: &str) -> String {
        use Platform::*;
        match self {
            CiscoIos | AristaEos => {
                "              ^\n% Invalid input detected at '^' marker.\n".into()
            }
            CiscoNxos => "                ^\n% Invalid command at '^' marker.\n".into(),
            CiscoAsa => "          ^\nERROR: % Invalid input detected at '^' marker.\n".into(),
            CiscoFtd => format!("Invalid command: {command}\n"),
            Fortios => "Unknown action 0\nCommand fail. Return code -1\n".into(),
            Panos => format!(
                "Unknown command: {}\nInvalid syntax.\n",
                command.split_whitespace().last().unwrap_or(command)
            ),
            Junos => format!(
                "                ^\nsyntax error, expecting <command>.\n{}\n",
                command
            ),
            Aoscx => aoscx::unknown(command),
            Aoss => aoss::unknown(command),
            CiscoIosxr => iosxr::unknown(),
            CiscoS300 => s300::unknown(),
            CiscoViptela => viptela::unknown(command),
            CiscoWlcAireos => aireos::unknown(),
            HpeComware | HuaweiVrp | RuckusIcx | ExtremeExos | ArubaOs | Fortiswitch => {
                self.added(|d| d.unknown(command))
            }
            MikrotikRouteros => routeros::unknown(command),
            UbiquitiEdgeos | Vyos => vyatta::unknown(command),
            Cumulus => cumulus::unknown(cumulus::Cli::Nclu, command),
            CumulusNvue => cumulus::unknown(cumulus::Cli::Nvue, command),
            Sonic => sonic::unknown(command),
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
            CiscoIos | CiscoNxos | AristaEos => {
                starts("terminal length")
                    || starts("terminal width")
                    || starts("terminal no monitor")
                    || starts("terminal monitor")
            }
            CiscoAsa => starts("terminal pager") || starts("terminal width"),
            CiscoFtd => starts("terminal pager"),
            Fortios => starts("set output") || starts("set console"),
            Panos => starts("set cli"),
            Junos => starts("set cli"),
            Aoscx => aoscx::is_session_command(&c),
            Aoss => aoss::is_session_command(&c),
            CiscoIosxr => iosxr::is_session_command(&c),
            CiscoS300 => s300::is_session_command(&c),
            CiscoViptela => viptela::is_session_command(&c),
            CiscoWlcAireos => aireos::is_session_command(&c),
            // Their session commands are the dialect's `said`.
            HpeComware | HuaweiVrp | RuckusIcx | ExtremeExos | ArubaOs | Fortiswitch => false,
            MikrotikRouteros => false,
            UbiquitiEdgeos => vyatta::is_session_command(vyatta::Shell::Edgeos, command),
            Vyos => vyatta::is_session_command(vyatta::Shell::Vyos, command),
            Cumulus | CumulusNvue | Sonic => false,
            Onyx => onyx::is_session_command(&starts),
            DellOs10 => dell_os10::is_session_command(&starts),
            Esxi | Linux | Windows => false,
        }
    }

    /// The command that asks to be privileged, where there is one.
    pub fn escalates(self, command: &str) -> bool {
        if matches!(self, Platform::Aoscx | Platform::Aoss | Platform::CiscoS300) {
            return command.trim() == "enable";
        }
        if let Some(d) = self.dialect() {
            return d.escalates(command);
        }
        matches!(
            self,
            Platform::CiscoIos
                | Platform::CiscoNxos
                | Platform::CiscoAsa
                | Platform::AristaEos
                | Platform::Onyx
        ) && command.trim() == "enable"
    }

    /// What `enable` asks first where the login says it asks for a user
    /// name (`Login::enable_asks_user`), as each platform words it.
    pub fn enable_user_prompt(self) -> &'static str {
        match self {
            Platform::RuckusIcx => "User Name:",
            _ => "Username: ",
        }
    }

    /// Whether `enable` asks for a password where the login has one. Onyx's
    /// does not.
    pub fn enable_asks_password(self) -> bool {
        !matches!(self, Platform::Onyx)
    }

    /// Whether the platform has a pager at all: a shell (ESXi, a Linux host,
    /// Windows, Cumulus, SONiC) prints a reply whole, whatever a device's
    /// `page_lines` says.
    pub fn has_pager(self) -> bool {
        !matches!(
            self,
            Platform::Esxi
                | Platform::Linux
                | Platform::Windows
                | Platform::Cumulus
                | Platform::CumulusNvue
                | Platform::Sonic
        )
    }

    pub fn enters_config(self, command: &str) -> bool {
        let c = command.trim();
        match self {
            Platform::CiscoIos | Platform::CiscoNxos | Platform::CiscoAsa | Platform::AristaEos => {
                c == "configure terminal"
                    || c == "conf t"
                    || c == "configure"
                    || c.starts_with("configure session")
            }
            Platform::Panos | Platform::Junos => {
                c == "configure" || c == "configure private" || c == "configure exclusive"
            }
            // FortiOS: every `config <path>` nests one deeper.
            Platform::Fortios => c.starts_with("config "),
            Platform::CiscoFtd => false,
            Platform::Aoscx => aoscx::enters_config(c),
            Platform::Aoss => aoss::enters_config(c),
            Platform::CiscoIosxr => iosxr::enters_config(c),
            Platform::CiscoS300 => s300::enters_config(c),
            Platform::CiscoViptela => viptela::enters_config(c),
            Platform::CiscoWlcAireos => aireos::enters_config(c),
            // Entered through the dialect's `said`.
            Platform::HpeComware
            | Platform::HuaweiVrp
            | Platform::RuckusIcx
            | Platform::ExtremeExos
            | Platform::ArubaOs
            | Platform::Fortiswitch => false,
            Platform::MikrotikRouteros => false,
            Platform::UbiquitiEdgeos | Platform::Vyos => vyatta::enters_config(c),
            Platform::Cumulus | Platform::CumulusNvue | Platform::Sonic => false,
            Platform::Onyx => onyx::enters_config(c),
            Platform::DellOs10 => dell_os10::enters_config(c),
            Platform::Esxi | Platform::Linux | Platform::Windows => false,
        }
    }

    pub fn is_logout(self, command: &str) -> bool {
        match self {
            Platform::MikrotikRouteros => routeros::is_logout(command),
            _ => matches!(command.trim(), "exit" | "logout" | "quit"),
        }
    }

    /// The page length a session starts with when its device pages: a vty's
    /// 24 lines on every platform simulated.
    pub fn page_length(self) -> usize {
        self.dialect().map(|d| d.page_length()).unwrap_or(24)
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
            (CiscoIos | CiscoNxos | AristaEos, ["terminal" | "term", "length" | "len", n]) => {
                lines(n)
            }
            (CiscoAsa | CiscoFtd, ["terminal", "pager", n] | ["terminal", "pager", "lines", n]) => {
                lines(n)
            }
            (Junos, ["set", "cli", "screen-length", n]) => lines(n),
            (Panos, ["set", "cli", "pager", "off"]) => Some(None),
            (Panos, ["set", "cli", "pager", "on"]) => Some(Some(self.page_length())),
            (Onyx, w) => onyx::sets_paging(w),
            (DellOs10, w) => dell_os10::sets_paging(w),
            (UbiquitiEdgeos, w) => vyatta::sets_paging(vyatta::Shell::Edgeos, w),
            (Vyos, w) => vyatta::sets_paging(vyatta::Shell::Vyos, w),
            (Aoscx, words) => aoscx::sets_paging(words, self.page_length()),
            (Aoss, words) => aoss::sets_paging(words, self.page_length()),
            (CiscoIosxr, words) => iosxr::sets_paging(words),
            (CiscoS300, words) => s300::sets_paging(words, self.page_length()),
            (CiscoViptela, words) => viptela::sets_paging(words, self.page_length()),
            (CiscoWlcAireos, words) => aireos::sets_paging(words, self.page_length()),
            // Set through the dialect's `said`.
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
            Junos => format!(
                "---(more {}%)---",
                (to * 100).checked_div(total).unwrap_or(100).min(99)
            ),
            Aoscx => aoscx::MORE.into(),
            Aoss => aoss::MORE.into(),
            CiscoIosxr => iosxr::MORE.into(),
            CiscoS300 => s300::MORE.into(),
            CiscoViptela => viptela::MORE.into(),
            CiscoWlcAireos => aireos::MORE.into(),
            HpeComware | HuaweiVrp | RuckusIcx | ExtremeExos | ArubaOs | Fortiswitch => {
                self.added(|d| d.more(from, to, total))
            }
            MikrotikRouteros => routeros::MORE.into(),
            UbiquitiEdgeos | Vyos => vyatta::MORE.into(),
            // A Linux shell has no pager (`has_pager`).
            Cumulus | CumulusNvue | Sonic => String::new(),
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
            CiscoIos | AristaEos | CiscoIosxr => format!(
                "{}{}{}",
                "\x08".repeat(width),
                " ".repeat(width),
                "\x08".repeat(width)
            ),
            CiscoNxos | Panos | Onyx => "\r\x1b[K".into(),
            CiscoAsa | CiscoFtd | Fortios | Junos | CiscoS300 | CiscoViptela | CiscoWlcAireos
            | DellOs10 | Esxi | Linux | Windows => format!("\r{}\r", " ".repeat(width)),
            Aoscx => aoscx::WIPE.into(),
            Aoss => aoss::WIPE.into(),
            HpeComware | HuaweiVrp | RuckusIcx | ExtremeExos | ArubaOs | Fortiswitch => {
                self.added(|d| d.wipe(marker))
            }
            MikrotikRouteros => format!("\r{}\r", " ".repeat(width)),
            UbiquitiEdgeos | Vyos => vyatta::WIPE.into(),
            Cumulus | CumulusNvue | Sonic => String::new(),
        }
    }

    /// The user a login was for and the rows its options set, where the
    /// platform takes options on the user name (RouterOS's `+cet511w4098h`).
    pub fn login(self, user: &str) -> (&str, Option<usize>) {
        match self {
            Platform::MikrotikRouteros => routeros::login(user),
            _ => (user, None),
        }
    }

    /// What follows the line end of a typed command before its reply,
    /// where the platform draws more than the echo (RouterOS draws the
    /// prompt and the command again).
    pub fn after_echo(self, prompt: &str, line: &str) -> String {
        match self {
            Platform::MikrotikRouteros => routeros::second_echo(prompt, line),
            _ => String::new(),
        }
    }

    /// The prompt as it ends a reply.
    pub fn closing_prompt(self, prompt: String) -> String {
        match self {
            Platform::MikrotikRouteros => routeros::closing_prompt(&prompt),
            _ => prompt,
        }
    }

    /// A command that asks for its reply unpaged, as the command itself
    /// (RouterOS's `print without-paging`).
    pub fn unpaged(self, command: &str) -> Option<&str> {
        match self {
            Platform::MikrotikRouteros => routeros::without_paging(command),
            _ => None,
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
