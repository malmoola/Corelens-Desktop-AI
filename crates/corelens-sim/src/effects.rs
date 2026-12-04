//! What configuration lines do to a simulated network.
//!
//! ```text
//! <network>/effects/<name>.yaml   lines typed on one device, and the
//!                                 replies of any device they change
//! ```
//!
//! An effect has three parts. `when` is a device and the configuration lines
//! that trigger it, in order, compared with whitespace and case normalised:
//! the first line opens the context (`interface GigabitEthernet1/0/3`), the
//! rest follow it in that context, and other lines of the same context may
//! stand between them. `overrides` are the replies it changes, in a
//! scenario's shape, for any device, the triggering device's
//! `show running-config` with the lines applied among them. `undone_by` is
//! either the lines that take it back, matched the same way, or
//! `configure_replace` alone. `moves` lists the facts the effect moves, per
//! device and table (the collection's tables: `interface`, `route`, `stp`,
//! …), each set of keys marked `predicted` (what working out the change's
//! reach should account for), `unpredicted` (moves, but only further
//! computation or the device's housekeeping says so) or `regression`
//! (nothing in the change reaches it).
//!
//! An effect applies the moment its last line is typed, in whatever session
//! typed it, and from then on every session of every device is answered
//! from it before the recorded replies. A copy of the running configuration
//! to flash remembers which effects of that device were in force, and
//! `configure replace` from that copy puts exactly those back, whichever
//! way the effect is undone otherwise. A session that never types a
//! trigger sees only the recorded replies.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Deserialize;

use crate::network::{rewrite_addresses, slug, LoadError, Network, Override};

/// The device and the lines that set an effect off.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct When {
    pub device: String,
    pub lines: Vec<String>,
}

/// What takes an effect back: `{lines: [...]}` or `configure_replace`.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum UndoneBy {
    /// These lines, typed on the effect's device (`no shutdown`).
    Lines { lines: Vec<String> },
    /// Only restoring a copy taken before it.
    Only(OnlyBy),
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnlyBy {
    /// `configure replace` from a copy taken before the effect.
    ConfigureReplace,
}

/// How a fact an effect moves stands to a prediction of the change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoveKind {
    /// What working out the change's reach accounts for.
    Predicted,
    /// Moves, but only a fuller computation (OSPF's further away) or the
    /// device's own housekeeping (ARP, MAC learning, counters) says so.
    Unpredicted,
    /// Nothing in the change reaches it: the regression a check after the
    /// change has to catch.
    Regression,
}

/// Facts of one table on one device that an effect moves.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Moves {
    pub device: String,
    /// The collection table the facts are rows of (`interface`, `route`, …).
    pub table: String,
    /// Each fact as the table keys it: an interface, a prefix, a neighbour.
    pub keys: Vec<String>,
    pub kind: MoveKind,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Effect {
    pub name: String,
    /// What the lines do, as an engineer would put it.
    #[serde(default)]
    pub description: String,
    pub when: When,
    pub overrides: Vec<Override>,
    /// The facts it moves, on devices whose replies it changes.
    pub moves: Vec<Moves>,
    pub undone_by: UndoneBy,
    #[serde(skip)]
    pub dir: PathBuf,
}

/// One reply an effect changes, ready to lay over the recorded one.
#[derive(Debug, Clone)]
struct Edit {
    device: String,
    key: String,
    command: String,
    text: Option<String>,
    replace: Vec<(String, String)>,
    remove: bool,
}

impl Edit {
    fn apply(&self, base: Option<String>) -> Option<String> {
        if self.remove {
            return None;
        }
        let mut reply = self.text.clone().or(base)?;
        for (from, to) in &self.replace {
            reply = reply.replace(from.as_str(), to);
        }
        Some(reply)
    }

    /// `apply`, refusing a `from` that is not in the reply as the replaces
    /// before it left it. A reply already gone stays gone.
    fn apply_checked(&self, base: Option<String>) -> Result<Option<String>, String> {
        if self.remove {
            return Ok(None);
        }
        let Some(mut reply) = self.text.clone().or(base) else { return Ok(None) };
        for (from, to) in &self.replace {
            if !reply.contains(from.as_str()) {
                return Err(format!("`{}`'s `{}` has no `{from}` to replace", self.device, self.command));
            }
            reply = reply.replace(from.as_str(), to);
        }
        Ok(Some(reply))
    }
}

#[derive(Debug, Clone)]
struct Resolved {
    name: String,
    device: String,
    trigger: Vec<String>,
    undo: Option<Vec<String>>,
    edits: Vec<Edit>,
}

impl Resolved {
    /// The replies this effect edits, each once.
    fn touched(&self) -> Vec<(&str, &str)> {
        let mut out: Vec<(&str, &str)> = Vec::new();
        for e in &self.edits {
            if !out.contains(&(e.device.as_str(), e.key.as_str())) {
                out.push((e.device.as_str(), e.key.as_str()));
            }
        }
        out
    }
}

#[derive(Debug, Default)]
struct State {
    /// The effects in force, in the order they were set off.
    active: Vec<usize>,
    /// (device, file) → the effects of that device in force when the copy
    /// was taken.
    copies: BTreeMap<(String, String), Vec<usize>>,
}

/// The effects of a network being served, and which are in force: shared by
/// every session of every device.
#[derive(Debug, Default)]
pub struct Effects {
    resolved: Vec<Resolved>,
    state: Mutex<State>,
}

/// A configuration line as compared: single spaces, lowercase.
pub fn normalise(line: &str) -> String {
    line.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase()
}

/// A line that opens a configuration context of its own, ending whatever
/// context a trigger was being typed in.
fn opens_context(line: &str) -> bool {
    const OPENERS: [&str; 15] = ["interface ", "router ", "line ", "vlan ", "route-map ", "policy-map ", "class-map ", "ip access-list ", "ipv6 access-list ", "ip dhcp pool ", "vrf definition ", "ip vrf ", "key chain ", "archive", "exit"];
    OPENERS.iter().any(|o| line.starts_with(o) || line == o.trim_end())
}

/// A line only global configuration takes. IOS runs a line the current
/// context does not take at global configuration when it can, and the
/// session stays there, so such a line ends the context as an opener does.
/// Its `no` form does the same.
fn is_global(line: &str) -> bool {
    const GLOBAL: [&str; 34] = [
        "hostname ", "ip route ", "ipv6 route ", "username ", "enable ", "service ", "banner ", "aaa ", "snmp-server ", "ntp ", "clock ", "boot ",
        "crypto ", "ip domain", "ip name-server ", "ip ssh ", "ip http ", "ip routing", "ipv6 unicast-routing", "ip default-gateway ", "ip dhcp excluded-address ",
        "ip dhcp snooping vlan ", "logging host ", "logging buffered", "logging trap ", "logging console", "vtp ", "errdisable ", "cdp run", "lldp run",
        "spanning-tree mode ", "spanning-tree vlan ", "spanning-tree extend ", "monitor session ",
    ];
    let line = line.strip_prefix("no ").unwrap_or(line);
    // `spanning-tree portfast default` and the like set the default for
    // every port; without `default` they belong to an interface.
    opens_context(line) || GLOBAL.iter().any(|g| line.starts_with(g) || line == g.trim_end()) || (line.starts_with("spanning-tree ") && line.ends_with(" default"))
}

/// Whether `wanted` was completed by the last of `lines`: its first line
/// opened the context and the rest followed in order inside it. An empty
/// line in `lines` is the session leaving configuration mode, and a line
/// only global configuration takes ends the context too.
fn completes(lines: &[String], wanted: &[String]) -> bool {
    let (Some(last), Some(end)) = (lines.last(), wanted.last()) else { return false };
    if last != end {
        return false;
    }
    let mut at = 0;
    for line in lines {
        if *line == wanted[0] {
            at = 1;
        } else if at > 0 && at < wanted.len() && *line == wanted[at] {
            at += 1;
        } else if at > 0 && (line.is_empty() || is_global(line)) {
            at = 0;
        }
    }
    at == wanted.len()
}

impl Network {
    /// The effects beside the network, by file name, each checked against
    /// the network's replies as a scenario is.
    pub fn effects(&self) -> Result<Vec<Effect>, LoadError> {
        let dir = self.root.join("effects");
        let Ok(entries) = std::fs::read_dir(&dir) else { return Ok(Vec::new()) };
        let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "yaml")).collect();
        paths.sort();
        let mut out = Vec::new();
        for path in &paths {
            let text = std::fs::read_to_string(path).map_err(|e| LoadError::Io(path.clone(), e))?;
            let mut e: Effect = serde_yaml_ng::from_str(&text).map_err(|err| LoadError::Yaml(path.clone(), err.to_string()))?;
            e.dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
            out.push(e);
        }
        Effects::new(self, &out)?;
        Ok(out)
    }
}

impl Effects {
    /// No effects: every reply is the recorded one.
    pub fn none() -> Effects {
        Effects::default()
    }

    /// `effects` laid ready over `network`'s replies. Each must name devices
    /// the network has, and each override a reply the device has (or brings
    /// its own), with every `from` it replaces present in it as the edits
    /// before it left it, as a scenario's are checked. Two effects that edit
    /// one reply must each find their text with the other in force.
    pub fn new(network: &Network, effects: &[Effect]) -> Result<Effects, LoadError> {
        let pairs = network.management_pairs();
        let mut resolved = Vec::new();
        for e in effects {
            let bad = |why: String| LoadError::Invalid(format!("effect {}: {why}", e.name));
            if network.device(&e.when.device).is_none() {
                return Err(bad(format!("no device `{}` in the network", e.when.device)));
            }
            let trigger: Vec<String> = e.when.lines.iter().map(|l| normalise(l)).filter(|l| !l.is_empty()).collect();
            if trigger.is_empty() {
                return Err(bad("`when` names no lines".into()));
            }
            let undo = match &e.undone_by {
                UndoneBy::Lines { lines } => {
                    let lines: Vec<String> = lines.iter().map(|l| normalise(l)).filter(|l| !l.is_empty()).collect();
                    if lines.is_empty() {
                        return Err(bad("`undone_by` names no lines".into()));
                    }
                    Some(lines)
                }
                UndoneBy::Only(OnlyBy::ConfigureReplace) => None,
            };
            if e.overrides.is_empty() {
                return Err(bad("changes no reply".into()));
            }
            let mut edits: Vec<Edit> = Vec::new();
            for o in &e.overrides {
                let Some(device) = network.device(&o.device) else { return Err(bad(format!("no device `{}` in the network", o.device))) };
                let Some(command) = &o.command else { return Err(bad(format!("an override of `{}` names no command; a device down or refusing is a scenario's", o.device))) };
                if o.down || o.refuse_login {
                    return Err(bad("a device down or refusing is a scenario's, not an effect's".into()));
                }
                let key = slug(command);
                let base = device.replies.get(&key);
                let text = match (&o.text, &o.file) {
                    (Some(t), None) => Some(t.clone()),
                    (None, Some(f)) => {
                        let path = e.dir.join(f);
                        Some(std::fs::read_to_string(&path).map_err(|err| LoadError::Io(path.clone(), err))?)
                    }
                    (None, None) => None,
                    (Some(_), Some(_)) => return Err(bad("text or file, not both".into())),
                };
                let text = text.map(|t| rewrite_addresses(&t, &pairs));
                let replace: Vec<(String, String)> = o.replace.iter().map(|r| (rewrite_addresses(&r.from, &pairs), rewrite_addresses(&r.to, &pairs))).collect();
                let edit = Edit { device: o.device.clone(), key, command: command.clone(), text, replace, remove: o.remove };
                // The reply as this effect's earlier edits of it leave it.
                let mut before = base.cloned();
                for earlier in edits.iter().filter(|x| x.device == edit.device && x.key == edit.key) {
                    before = earlier.apply(before);
                }
                if edit.text.is_none() && before.is_none() {
                    return Err(bad(format!("`{}` has no `{command}` to {}", o.device, if o.remove { "remove" } else { "edit" })));
                }
                edit.apply_checked(before).map_err(bad)?;
                edits.push(edit);
            }
            if e.moves.is_empty() {
                return Err(bad("lists no fact it moves".into()));
            }
            for m in &e.moves {
                if m.table.trim().is_empty() || m.keys.is_empty() || m.keys.iter().any(|k| k.trim().is_empty()) {
                    return Err(bad(format!("a fact it moves on `{}` names no table or key", m.device)));
                }
                if !e.overrides.iter().any(|o| o.device == m.device) {
                    return Err(bad(format!("moves facts on `{}`, whose replies it does not change", m.device)));
                }
            }
            resolved.push(Resolved { name: e.name.clone(), device: e.when.device.clone(), trigger, undo, edits });
        }
        for (i, a) in resolved.iter().enumerate() {
            for (_, b) in resolved.iter().enumerate().filter(|(j, _)| *j != i) {
                let both = b.touched();
                for (device, key) in a.touched().into_iter().filter(|t| both.contains(t)) {
                    let base = network.device(device).and_then(|d| d.replies.get(key)).cloned();
                    let mut reply = b.edits.iter().filter(|x| x.device == device && x.key == key).fold(base, |r, x| x.apply(r));
                    for x in a.edits.iter().filter(|x| x.device == device && x.key == key) {
                        reply = x.apply_checked(reply).map_err(|why| LoadError::Invalid(format!("effect {}: with effect {} in force, {why}", a.name, b.name)))?;
                    }
                }
            }
        }
        Ok(Effects { resolved, state: Mutex::new(State::default()) })
    }

    /// The names of the effects in force, in the order they were set off.
    pub fn active(&self) -> Vec<String> {
        self.state.lock().map(|s| s.active.iter().map(|&i| self.resolved[i].name.clone()).collect()).unwrap_or_default()
    }

    /// A configuration line was typed on `device`; `lines` is everything its
    /// session typed, normalised, the new line last.
    pub fn typed(&self, device: &str, lines: &[String]) {
        let Ok(mut s) = self.state.lock() else { return };
        for (i, r) in self.resolved.iter().enumerate().filter(|(_, r)| r.device == device) {
            if completes(lines, &r.trigger) && !s.active.contains(&i) {
                s.active.push(i);
            } else if r.undo.as_ref().is_some_and(|u| completes(lines, u)) {
                s.active.retain(|&a| a != i);
            }
        }
    }

    /// The running configuration of `device` was copied to `file`.
    pub fn copied(&self, device: &str, file: &str) {
        let Ok(mut s) = self.state.lock() else { return };
        let kept: Vec<usize> = s.active.iter().copied().filter(|&i| self.resolved[i].device == device).collect();
        s.copies.insert((device.to_string(), file.to_ascii_lowercase()), kept);
    }

    /// Whether `device` has a copy called `file`.
    pub fn has_copy(&self, device: &str, file: &str) -> bool {
        self.state.lock().is_ok_and(|s| s.copies.contains_key(&(device.to_string(), file.to_ascii_lowercase())))
    }

    /// `device`'s running configuration replaced from `file`: its effects
    /// are those in force when the copy was taken. False when there is no
    /// such copy.
    pub fn replaced(&self, device: &str, file: &str) -> bool {
        let Ok(mut s) = self.state.lock() else { return false };
        let Some(kept) = s.copies.get(&(device.to_string(), file.to_ascii_lowercase())).cloned() else { return false };
        s.active.retain(|i| self.resolved[*i].device != device || kept.contains(i));
        for i in kept {
            if !s.active.contains(&i) {
                s.active.push(i);
            }
        }
        true
    }

    /// The reply to the command `key` on `device` with the effects in force
    /// laid over `base`: `None` when no effect in force touches it,
    /// `Some(None)` when one removed it.
    pub fn reply(&self, device: &str, key: &str, base: Option<&String>) -> Option<Option<String>> {
        let s = self.state.lock().ok()?;
        let mut touched = false;
        let mut reply = base.cloned();
        for &i in &s.active {
            for e in self.resolved[i].edits.iter().filter(|e| e.device == device && e.key == key) {
                touched = true;
                reply = e.apply(reply);
            }
        }
        touched.then_some(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(l: &[&str]) -> Vec<String> {
        l.iter().map(|x| normalise(x)).collect()
    }

    #[test]
    fn a_trigger_completes_in_its_own_context_and_only_on_its_last_line() {
        let want = lines(&["interface GigabitEthernet1/0/3", "shutdown"]);
        assert!(completes(&lines(&["interface  GigabitEthernet1/0/3", "  SHUTDOWN"]), &want));
        assert!(completes(&lines(&["interface GigabitEthernet1/0/3", "description x", "shutdown"]), &want), "another line of the same context may stand between");
        assert!(!completes(&lines(&["interface GigabitEthernet1/0/3", "interface GigabitEthernet1/0/4", "shutdown"]), &want), "another interface's shutdown");
        assert!(!completes(&lines(&["interface GigabitEthernet1/0/3", "", "shutdown"]), &want), "the session left configuration mode between");
        assert!(!completes(&lines(&["interface GigabitEthernet1/0/3", "shutdown", "description x"]), &want), "already counted when it completed");
        assert!(!completes(&lines(&["interface GigabitEthernet1/0/3", "no shutdown"]), &want));
    }

    #[test]
    fn a_global_configuration_line_ends_the_trigger_s_context() {
        // A line the interface does not take runs at global configuration
        // and leaves the session there, where a bare `shutdown` is refused.
        let want = lines(&["interface GigabitEthernet1/0/3", "shutdown"]);
        for global in ["ip route 0.0.0.0 0.0.0.0 192.0.2.1", "hostname SW-1", "username x privilege 1 secret not-a-real-secret", "no interface Vlan99", "spanning-tree mode rapid-pvst", "spanning-tree portfast default", "snmp-server location here", "ntp server 192.0.2.5", "no ip route 0.0.0.0 0.0.0.0 192.0.2.1"] {
            assert!(!completes(&lines(&["interface GigabitEthernet1/0/3", global, "shutdown"]), &want), "{global}");
        }
        // Lines an interface takes keep the context open.
        for own in ["description USER-PORT", "switchport access vlan 10", "spanning-tree portfast", "spanning-tree bpduguard enable", "ip dhcp snooping trust", "no ip address", "logging event link-status", "service-policy input x", "ip ospf cost 10"] {
            assert!(completes(&lines(&["interface GigabitEthernet1/0/3", own, "shutdown"]), &want), "{own}");
        }
    }
}
