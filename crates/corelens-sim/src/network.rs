//! A simulated network on disk, and the scenarios laid over it.
//!
//! ```text
//! <network>/network.yaml            devices, addresses, platforms, the login
//! <network>/<device dir>/*.txt      one reply per command, in the support
//!                                   capture's layout: `NNN-show-ip-arp.txt`,
//!                                   `show-ip-arp.txt` or `show ip arp.txt`
//! <network>/scenarios/<name>.yaml   a fault: replies replaced, added or
//!                                   removed, a device down or refusing
//! <network>/effects/<name>.yaml     what configuration lines typed on a
//!                                   device change (`effects.rs`)
//! ```
//!
//! The layout is the one a support capture writes (`<host>/NNN-command.txt`),
//! so a capture from a real site becomes a simulated network by adding a
//! `network.yaml` beside it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::platform::Platform;

/// The login every device of a network takes unless it names its own.
#[derive(Debug, Clone, Deserialize)]
pub struct Login {
    pub username: String,
    pub password: String,
    /// The enable (privileged) password, where the platform asks for one.
    #[serde(default)]
    pub enable: Option<String>,
    /// `enable` asks for a user name before the enable password: an AOS-S
    /// switch with a manager user name set, or an ICX with
    /// `aaa authentication enable` to its local users. The user name is
    /// the login's own.
    #[serde(default)]
    pub enable_asks_user: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DeviceSpec {
    /// The name the device gives itself (its prompt).
    pub name: String,
    /// The loopback address it answers on, e.g. `127.31.1.1`.
    pub address: String,
    /// Its management address as the recorded text gives it (`10.255.1.11`).
    /// Every reply of every device has it rewritten to `address`, so that a
    /// neighbour table names an address the simulator answers on and an
    /// engine can follow it.
    #[serde(default)]
    pub mgmt: Option<String>,
    pub platform: Platform,
    /// The folder of replies, relative to the network; the name lowercased
    /// when absent.
    #[serde(default)]
    pub dir: Option<String>,
    /// Logs in already privileged (most estates set privilege 15 on the
    /// login). False means `enable` and its password are needed first.
    #[serde(default = "yes")]
    pub privileged: bool,
    /// Its own login, where it differs from the network's.
    #[serde(default)]
    pub login: Option<Login>,
    /// Text shown before the first prompt.
    #[serde(default)]
    pub banner: Option<String>,
    /// For platforms whose prompt carries the user (`admin@PA-EDGE>`).
    #[serde(default)]
    pub prompt_user: Option<String>,
    /// The OS a collection plan names for a device the recognising pass
    /// cannot read: an AireOS controller asks for its user again in the
    /// shell, so a collection is told the catalog to open it with.
    #[serde(default)]
    pub os_hint: Option<String>,
    /// Commands answered with another command's reply (`show run` →
    /// `show running-config`), for the abbreviations engines send.
    #[serde(default)]
    pub aliases: BTreeMap<String, String>,
    /// Commands the device refuses although a reply file shares their file
    /// name: `show mac-address-table` and `show mac address-table` are one
    /// file name, and a Catalyst 9000 knows only the second. A session
    /// command listed here is refused too, as command authorization refuses
    /// `terminal length 0`, and paging stays as it was.
    #[serde(default)]
    pub refuse: Vec<String>,
    /// The console stops every this many lines at its platform's pager
    /// marker (`--More--`, `<--- More --->`, `---(more 40%)---`, `lines
    /// 1-24`) and waits for a key: space for the next page, Enter for one
    /// line, `q` to stop. A session turns it off with its platform's own
    /// command (`terminal length 0`, `terminal pager 0`, `set cli
    /// screen-length 0`, `set cli pager off`); a FortiGate only with
    /// `config system console` / `set output standard`, a configuration
    /// change.
    #[serde(default)]
    pub page_lines: Option<usize>,
    /// Text the SSH server sends before the login (an SSH authentication
    /// banner, as `banner login` or a pre-login banner is carried).
    #[serde(default)]
    pub login_banner: Option<String>,
    /// FortiOS's post-login banner: `banner` is followed by
    /// `(Press 'a' to accept):` and the prompt comes only once `a` is
    /// pressed. Any other key ends the session.
    #[serde(default)]
    pub banner_accept: bool,
    /// The device's contexts: an ASA's security contexts, a FortiGate's
    /// VDOMs, a Palo Alto's virtual systems. The replies inside one are in
    /// `<device dir>/<context>/`; a command with no reply there is answered
    /// as at the top.
    #[serde(default)]
    pub contexts: Vec<String>,
    /// How the device is reached, on the network's one port: `ssh` (the
    /// default), `telnet` (telnet alone; an SSH client is hung up on) or
    /// `both` (told apart by what the client sends first).
    #[serde(default)]
    pub transport: Reach,
    /// The one port its SSH answers on to the network's other devices,
    /// where a hop that names another is refused: 22 for a device behind a
    /// forward that only the first one has. Any port when not given.
    #[serde(default)]
    pub hop_port: Option<u16>,
    /// The fingerprint of its host key, where the client of a device that
    /// hops to it shows one and asks whether to go on.
    #[serde(default)]
    pub hop_key: Option<String>,
}

/// How a simulated device is reached.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reach {
    #[default]
    Ssh,
    Telnet,
    Both,
}

impl Reach {
    /// It answers SSH.
    pub fn ssh(self) -> bool {
        self != Reach::Telnet
    }

    /// It answers telnet.
    pub fn telnet(self) -> bool {
        self != Reach::Ssh
    }
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
pub struct NetworkSpec {
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Where the recorded text came from: `authored` (written by hand,
    /// consistent across devices, values invented) or `captured` (a real
    /// device's output, reduced). Every network shipped today is authored.
    pub source: String,
    pub login: Login,
    pub devices: Vec<DeviceSpec>,
}

/// One device with its replies loaded, keyed by command slug.
#[derive(Debug, Clone)]
pub struct Device {
    pub spec: DeviceSpec,
    pub login: Login,
    pub replies: BTreeMap<String, String>,
}

impl Device {
    /// The recorded reply to a command as the device would answer it: a
    /// command that only asks for its reply unpaged (RouterOS's
    /// `without-paging`) answers with the reply recorded for the whole
    /// line, or else with the command's own reply, as the console does.
    pub fn reply_to(&self, command: &str) -> Option<&String> {
        self.replies.get(&slug(command)).or_else(|| {
            self.spec
                .platform
                .unpaged(command)
                .and_then(|c| self.replies.get(&slug(c)))
        })
    }
}

#[derive(Debug, Clone)]
pub struct Network {
    pub root: PathBuf,
    pub spec: NetworkSpec,
    pub devices: Vec<Device>,
}

/// What a fault does to one device.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Override {
    /// The device's name, as in `network.yaml`.
    pub device: String,
    /// The command whose reply changes. Absent for whole-device faults.
    #[serde(default)]
    pub command: Option<String>,
    /// The new reply, inline.
    #[serde(default)]
    pub text: Option<String>,
    /// The new reply, from a file relative to the scenario's folder.
    #[serde(default)]
    pub file: Option<String>,
    /// The command no longer has a reply (answered as an unknown command).
    #[serde(default)]
    pub remove: bool,
    /// Every occurrence of `from` in the reply becomes `to`: small edits to a
    /// long reply without copying it.
    #[serde(default)]
    pub replace: Vec<Replace>,
    /// The device does not answer at all: nothing listens on its address.
    #[serde(default)]
    pub down: bool,
    /// The device refuses every login.
    #[serde(default)]
    pub refuse_login: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Replace {
    pub from: String,
    pub to: String,
}

/// What a scenario says the right diagnosis is: the score's answer key.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expect {
    /// A short id for the root cause, e.g. `vlan-missing-on-trunk`.
    pub cause: String,
    /// The device(s) the cause is on.
    #[serde(default)]
    pub devices: Vec<String>,
    /// The interface, VLAN, peer or rule the cause names, where it has one.
    #[serde(default)]
    pub subject: Option<String>,
    /// The commands whose output proves it: the evidence a right answer
    /// cites, as `DEVICE: command`.
    #[serde(default)]
    pub evidence: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub name: String,
    /// The fault, as the engineer on site would find it described.
    pub fault: String,
    /// What a user would report: the symptom an investigation starts from.
    pub symptom: String,
    pub expect: Expect,
    #[serde(default)]
    pub overrides: Vec<Override>,
    #[serde(skip)]
    pub dir: PathBuf,
}

#[derive(Debug)]
pub enum LoadError {
    Io(PathBuf, std::io::Error),
    Yaml(PathBuf, String),
    Invalid(String),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            LoadError::Yaml(p, e) => write!(f, "{}: {e}", p.display()),
            LoadError::Invalid(s) => f.write_str(s),
        }
    }
}

impl std::error::Error for LoadError {}

/// A command as a file name: lowercase letters and digits, anything else a
/// hyphen, none at either end — the support capture's own rule.
pub fn slug(command: &str) -> String {
    let mut out = String::with_capacity(command.len());
    let mut last_dash = true;
    for c in command.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// The command slug a reply file stands for: the stem, without the
/// capture's `NNN-` sequence prefix.
fn file_slug(name: &str) -> Option<String> {
    let stem = name.strip_suffix(".txt")?;
    let stem = match stem.split_once('-') {
        Some((n, rest)) if n.len() == 3 && n.bytes().all(|b| b.is_ascii_digit()) => rest,
        _ => stem,
    };
    Some(slug(stem))
}

/// The key a reply inside a context is kept under, beside the device's own:
/// a command's slug never holds a `/`.
pub fn in_context(context: &str, slug: &str) -> String {
    format!("{context}/{slug}")
}

/// `text` with every whole address `from` written as `to`: not inside a
/// longer number (`10.255.1.1` is not rewritten inside `10.255.1.11`).
pub fn rewrite_addresses(text: &str, pairs: &[(String, String)]) -> String {
    let mut out = text.to_string();
    for (from, to) in pairs {
        let mut result = String::with_capacity(out.len());
        let mut rest = out.as_str();
        while let Some(i) = rest.find(from.as_str()) {
            let before = rest[..i].chars().last();
            let after = rest[i + from.len()..].chars().next();
            let after2 = rest[i + from.len()..].chars().nth(1);
            let joined_before = before.is_some_and(|c| c.is_ascii_digit() || c == '.');
            let joined_after = after.is_some_and(|c| c.is_ascii_digit())
                || (after == Some('.') && after2.is_some_and(|c| c.is_ascii_digit()));
            result.push_str(&rest[..i]);
            result.push_str(if joined_before || joined_after {
                from
            } else {
                to
            });
            rest = &rest[i + from.len()..];
        }
        result.push_str(rest);
        out = result;
    }
    out
}

fn read(path: &Path) -> Result<String, LoadError> {
    std::fs::read_to_string(path).map_err(|e| LoadError::Io(path.to_path_buf(), e))
}

fn replies_in(dir: &Path) -> Result<BTreeMap<String, String>, LoadError> {
    let mut replies = BTreeMap::new();
    let entries = std::fs::read_dir(dir).map_err(|e| LoadError::Io(dir.to_path_buf(), e))?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file())
        .collect();
    files.sort();
    for path in files {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(key) = file_slug(name) else { continue };
        if replies.insert(key.clone(), read(&path)?).is_some() {
            return Err(LoadError::Invalid(format!(
                "{}: two files answer `{key}`",
                dir.display()
            )));
        }
    }
    Ok(replies)
}

impl Network {
    /// The file each of a device's replies was read from, by its key (as
    /// `Asked::reply` names it); empty for a device not in the network.
    pub fn reply_files(&self, device: &str) -> BTreeMap<String, PathBuf> {
        let mut out = BTreeMap::new();
        let Some(d) = self.spec.devices.iter().find(|d| d.name == device) else {
            return out;
        };
        let dir = self
            .root
            .join(d.dir.clone().unwrap_or_else(|| d.name.to_lowercase()));
        let files_in = |dir: &Path| -> Vec<(String, PathBuf)> {
            let mut found: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.is_file())
                .filter_map(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .and_then(file_slug)
                        .map(|k| (k, p.clone()))
                })
                .collect();
            found.sort();
            found
        };
        out.extend(files_in(&dir));
        for c in d.contexts.iter().map(String::as_str).chain(["global"]) {
            out.extend(
                files_in(&dir.join(c))
                    .into_iter()
                    .map(|(k, p)| (in_context(c, &k), p)),
            );
        }
        out
    }

    pub fn load(root: impl AsRef<Path>) -> Result<Network, LoadError> {
        let root = root.as_ref().to_path_buf();
        let path = root.join("network.yaml");
        let spec: NetworkSpec = serde_yaml_ng::from_str(&read(&path)?)
            .map_err(|e| LoadError::Yaml(path.clone(), e.to_string()))?;
        if spec.source != "authored" && spec.source != "captured" {
            return Err(LoadError::Invalid(format!(
                "{}: source is `authored` or `captured`",
                path.display()
            )));
        }
        let mut devices = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for d in &spec.devices {
            if !seen.insert(d.name.clone()) || !seen.insert(format!("@{}", d.address)) {
                return Err(LoadError::Invalid(format!(
                    "{}: `{}` or its address is listed twice",
                    path.display(),
                    d.name
                )));
            }
            if !d.contexts.is_empty()
                && !matches!(
                    d.platform,
                    Platform::CiscoAsa | Platform::Fortios | Platform::Panos
                )
            {
                return Err(LoadError::Invalid(format!(
                    "{}: `{}` has contexts, which only an ASA, a FortiGate or a Palo Alto has",
                    path.display(),
                    d.name
                )));
            }
            if d.banner_accept
                && (!matches!(d.platform, Platform::Fortios | Platform::Fortiswitch)
                    || d.banner.is_none())
            {
                return Err(LoadError::Invalid(format!(
                    "{}: `{}`: banner_accept is FortiOS's and FortiSwitchOS's, after a banner",
                    path.display(),
                    d.name
                )));
            }
            let dir = root.join(d.dir.clone().unwrap_or_else(|| d.name.to_lowercase()));
            let mut replies = replies_in(&dir)?;
            // FortiOS's global scope has its own replies where it has a folder.
            let global = (d.platform == Platform::Fortios
                && !d.contexts.is_empty()
                && dir.join("global").is_dir())
            .then(|| "global".to_string());
            for c in d.contexts.iter().chain(global.as_ref()) {
                if c.is_empty() || c.contains(['/', '\\']) || c.starts_with('.') {
                    return Err(LoadError::Invalid(format!(
                        "{}: `{}` names a context `{c}` that is no folder name",
                        path.display(),
                        d.name
                    )));
                }
                let inside = dir.join(c);
                if inside.is_dir() {
                    for (key, reply) in replies_in(&inside)? {
                        replies.insert(in_context(c, &key), reply);
                    }
                }
            }
            devices.push(Device {
                spec: d.clone(),
                login: d.login.clone().unwrap_or_else(|| spec.login.clone()),
                replies,
            });
        }
        let mut net = Network {
            root,
            spec,
            devices,
        };
        net.rewrite_management();
        Ok(net)
    }

    /// Each device's management address, wherever any reply names it, as
    /// the address the simulator answers on.
    fn rewrite_management(&mut self) {
        let pairs = self.management_pairs();
        if pairs.is_empty() {
            return;
        }
        for d in &mut self.devices {
            for reply in d.replies.values_mut() {
                *reply = rewrite_addresses(reply, &pairs);
            }
        }
    }

    /// (management address, loopback address) of every device that names
    /// one: the rewrite every reply goes through.
    pub fn management_pairs(&self) -> Vec<(String, String)> {
        self.devices
            .iter()
            .filter_map(|d| d.spec.mgmt.clone().map(|m| (m, d.spec.address.clone())))
            .collect()
    }

    /// The network with every device paging as its platform does by
    /// default, where the network does not set a length itself. A FortiGate
    /// is left as its network has it: whether it pages is its console's
    /// configuration, which its own replies state.
    pub fn paging_on(&self) -> Network {
        let mut net = self.clone();
        for d in &mut net.devices {
            if d.spec.page_lines.is_none()
                && d.spec.platform != Platform::Fortios
                && d.spec.platform.has_pager()
            {
                d.spec.page_lines = Some(d.spec.platform.page_length());
            }
        }
        net
    }

    pub fn device(&self, name: &str) -> Option<&Device> {
        self.devices.iter().find(|d| d.spec.name == name)
    }

    /// The scenarios beside the network, by name.
    pub fn scenarios(&self) -> Result<Vec<Scenario>, LoadError> {
        let dir = self.root.join("scenarios");
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return Ok(Vec::new());
        };
        let mut paths: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "yaml"))
            .collect();
        paths.sort();
        paths.iter().map(|p| self.scenario_at(p)).collect()
    }

    pub fn scenario(&self, name: &str) -> Result<Scenario, LoadError> {
        self.scenario_at(&self.root.join("scenarios").join(format!("{name}.yaml")))
    }

    fn scenario_at(&self, path: &Path) -> Result<Scenario, LoadError> {
        let mut s: Scenario = serde_yaml_ng::from_str(&read(path)?)
            .map_err(|e| LoadError::Yaml(path.to_path_buf(), e.to_string()))?;
        s.dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
        for o in &s.overrides {
            if self.device(&o.device).is_none() {
                return Err(LoadError::Invalid(format!(
                    "{}: no device `{}` in the network",
                    path.display(),
                    o.device
                )));
            }
        }
        for d in &s.expect.devices {
            if self.device(d).is_none() {
                return Err(LoadError::Invalid(format!(
                    "{}: expects a device `{d}` the network does not have",
                    path.display()
                )));
            }
        }
        Ok(s)
    }

    /// The network with a scenario laid over it.
    pub fn with(&self, scenario: &Scenario) -> Result<Network, LoadError> {
        let mut net = self.clone();
        for o in &scenario.overrides {
            let device = net
                .devices
                .iter_mut()
                .find(|d| d.spec.name == o.device)
                .expect("checked on load");
            let Some(command) = &o.command else { continue };
            let key = slug(command);
            if o.remove {
                if device.replies.remove(&key).is_none() {
                    return Err(LoadError::Invalid(format!(
                        "{}: `{}` has no `{command}` to remove",
                        scenario.name, o.device
                    )));
                }
                continue;
            }
            let mut reply = match (&o.text, &o.file) {
                (Some(t), None) => t.clone(),
                (None, Some(f)) => read(&scenario.dir.join(f))?,
                (None, None) => device.replies.get(&key).cloned().ok_or_else(|| {
                    LoadError::Invalid(format!(
                        "{}: `{}` has no `{command}` to edit",
                        scenario.name, o.device
                    ))
                })?,
                (Some(_), Some(_)) => {
                    return Err(LoadError::Invalid(format!(
                        "{}: text or file, not both",
                        scenario.name
                    )))
                }
            };
            for r in &o.replace {
                if !reply.contains(&r.from) {
                    return Err(LoadError::Invalid(format!(
                        "{}: `{}`'s `{command}` has no `{}` to replace",
                        scenario.name, o.device, r.from
                    )));
                }
                reply = reply.replace(&r.from, &r.to);
            }
            device.replies.insert(key, reply);
        }
        // A reply the scenario brought names management addresses as the
        // healthy network's replies did before loading.
        net.rewrite_management();
        Ok(net)
    }
}

impl Scenario {
    pub fn is_down(&self, device: &str) -> bool {
        self.overrides.iter().any(|o| o.device == device && o.down)
    }

    pub fn refuses_login(&self, device: &str) -> bool {
        self.overrides
            .iter()
            .any(|o| o.device == device && o.refuse_login)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_and_its_capture_file_name_agree() {
        assert_eq!(slug("show ip arp"), "show-ip-arp");
        assert_eq!(
            slug("  show interfaces Gi1/0/1 | include MTU "),
            "show-interfaces-gi1-0-1-include-mtu"
        );
        assert_eq!(
            file_slug("004-show-ip-arp.txt").as_deref(),
            Some("show-ip-arp")
        );
        assert_eq!(file_slug("show ip arp.txt").as_deref(), Some("show-ip-arp"));
        assert_eq!(file_slug("show-ip-arp.txt").as_deref(), Some("show-ip-arp"));
        assert_eq!(file_slug("notes.md"), None);
    }

    fn written(label: &str, yaml: &str, files: &[(&str, &str)]) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("corelens-sim-net-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("network.yaml"), yaml).unwrap();
        for (path, text) in files {
            let p = root.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        root
    }

    #[test]
    fn a_context_s_replies_are_loaded_from_its_folder_and_only_where_the_platform_has_contexts() {
        let login = "login: {username: sim, password: not-a-real-password}\n";
        let root = written(
            "ctx",
            &format!("name: t\nsource: authored\n{login}devices:\n  - {{name: FGT, address: 127.31.9.1, mgmt: 10.9.9.1, platform: fortios, contexts: [root, B]}}\n"),
            &[("fgt/get-system-status.txt", "Hostname: FGT"), ("fgt/B/show-firewall-policy.txt", "policy at 10.9.9.1"), ("fgt/global/show-system-global.txt", "global"), ("fgt/other/show-x.txt", "not a context")],
        );
        let net = Network::load(&root).unwrap();
        let r = &net.devices[0].replies;
        assert_eq!(
            r.get(&in_context("B", "show-firewall-policy"))
                .map(String::as_str),
            Some("policy at 127.31.9.1"),
            "rewritten like any reply"
        );
        assert!(r.contains_key(&in_context("global", "show-system-global")));
        assert!(
            !r.keys().any(|k| k.starts_with("other/")),
            "a folder that names no context is not read"
        );
        let _ = std::fs::remove_dir_all(&root);

        let root = written("ctx-ios", &format!("name: t\nsource: authored\n{login}devices:\n  - {{name: SW, address: 127.31.9.2, platform: cisco_ios, contexts: [a]}}\n"), &[("sw/show-version.txt", "x")]);
        assert!(Network::load(&root)
            .unwrap_err()
            .to_string()
            .contains("only an ASA, a FortiGate or a Palo Alto"));
        let _ = std::fs::remove_dir_all(&root);
        let root = written("accept-ios", &format!("name: t\nsource: authored\n{login}devices:\n  - {{name: SW, address: 127.31.9.3, platform: cisco_ios, banner: hi, banner_accept: true}}\n"), &[("sw/show-version.txt", "x")]);
        assert!(Network::load(&root)
            .unwrap_err()
            .to_string()
            .contains("banner_accept"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn paging_on_pages_every_device_but_a_fortigate_at_its_platform_s_length() {
        let root = written(
            "paging",
            "name: t\nsource: authored\nlogin: {username: sim, password: not-a-real-password}\ndevices:\n  - {name: SW, address: 127.31.9.4, platform: cisco_ios}\n  - {name: J, address: 127.31.9.5, platform: junos, page_lines: 40}\n  - {name: F, address: 127.31.9.6, platform: fortios}\n",
            &[("sw/show-version.txt", "x"), ("j/show-version.txt", "x"), ("f/get-system-status.txt", "x")],
        );
        let net = Network::load(&root).unwrap().paging_on();
        let lines: Vec<Option<usize>> = net.devices.iter().map(|d| d.spec.page_lines).collect();
        assert_eq!(lines, [Some(24), Some(40), None]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_management_address_is_rewritten_only_where_it_stands_whole() {
        let pairs = vec![("10.255.1.1".to_string(), "127.31.1.1".to_string())];
        assert_eq!(
            rewrite_addresses(
                "IP address: 10.255.1.1\n10.255.1.11 and 10.255.1.1.\n110.255.1.1 10.255.1.1/32",
                &pairs
            ),
            "IP address: 127.31.1.1\n10.255.1.11 and 127.31.1.1.\n110.255.1.1 127.31.1.1/32"
        );
    }
}
