//! How each platform's CLI looks from a session: its prompts, what it says
//! to a command it does not know, and the session commands (paging, width,
//! contexts) it accepts quietly. Taken from the prompt patterns and
//! `on_open` commands in `resources/catalog/*.yaml`, which the engines use
//! to recognise the device, so the simulator is held to what they expect.

use serde::Deserialize;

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
            CiscoAsa => starts("terminal pager") || starts("terminal width") || starts("changeto"),
            CiscoFtd => starts("terminal pager"),
            Fortios => starts("set output") || starts("set console"),
            Panos => starts("set cli"),
            Junos => starts("set cli"),
        }
    }

    /// The command that asks to be privileged, where there is one.
    pub fn escalates(self, command: &str) -> bool {
        matches!(self, Platform::CiscoIos | Platform::CiscoNxos | Platform::CiscoAsa | Platform::AristaEos) && command.trim() == "enable"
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
        }
    }

    pub fn is_logout(self, command: &str) -> bool {
        matches!(command.trim(), "exit" | "logout" | "quit")
    }
}
