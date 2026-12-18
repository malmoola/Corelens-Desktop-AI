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
//! `configure_replace` alone. `alongside` holds replies that hold only while
//! another effect is in force too (`with`) or is not (`without`), where
//! the two together answer otherwise than either alone. `moves` lists the
//! facts the effect moves, per
//! device and table (the collection's tables: `interface`, `route`, `stp`,
//! …), each set of keys marked `predicted` (what working out the change's
//! reach should account for), `unpredicted` (moves, but only further
//! computation or the device's housekeeping says so) or `regression`
//! (nothing in the change reaches it).
//!
//! An effect applies the moment its last line is typed, in whatever session
//! typed it, and from then on every session of every device is answered
//! from it before the recorded replies. A reply depends only on which
//! effects are in force, not on the order they were set off: a reply an
//! effect brings whole is laid first (one brought `with` another effect
//! over one brought without), then every replace, in the order the effects
//! are loaded, those `with` another effect last. Every combination of the
//! effects that edit one reply is checked on load.
//!
//! Under a scenario, an effect that brings whole a reply the scenario
//! changed, or replaces text the scenario took away, would answer from the
//! healthy network where the scenario says otherwise; it is left out, and
//! its lines change nothing. A copy of the running configuration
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
    /// Each fact keyed as two runs' facts are compared
    /// (`corelens_topology::diff::facts_of`): an interface by the name a
    /// command prints, a route as `prefix length`, a neighbour by protocol,
    /// port and name.
    pub keys: Vec<String>,
    pub kind: MoveKind,
}

/// Replies that hold only while other effects are, or are not, in force.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Alongside {
    /// Effects that must be in force too.
    #[serde(default)]
    pub with: Vec<String>,
    /// Effects that must not be.
    #[serde(default)]
    pub without: Vec<String>,
    pub overrides: Vec<Override>,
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
    /// Replies that hold only beside, or apart from, other effects.
    #[serde(default)]
    pub alongside: Vec<Alongside>,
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
    /// Effects that must be in force too for it to hold.
    with: Vec<String>,
    /// Effects that must not be.
    without: Vec<String>,
}

impl Edit {
    /// Whether it holds with the effects named `active` in force.
    fn holds(&self, active: &[&str]) -> bool {
        self.with.iter().all(|w| active.contains(&w.as_str()))
            && !self.without.iter().any(|w| active.contains(&w.as_str()))
    }
}

/// `base` with `edits` laid over it, each with the name of its effect, in
/// the order the effects are loaded: the reply brought whole (one brought
/// `with` another effect over one brought without), then every replace,
/// those `with` another effect last. A removal leaves no reply. `checked`
/// refuses a replace whose text is not there, an edit of a reply there is
/// none of, and two replies brought whole at one rank; the error names the
/// effect whose edit failed.
fn lay(
    edits: &[(&str, &Edit)],
    base: Option<&String>,
    checked: bool,
) -> Result<Option<String>, (String, String)> {
    if let Some((name, e)) = edits.iter().find(|(_, e)| e.remove) {
        if checked && base.is_none() {
            return Err((
                name.to_string(),
                format!("`{}` has no `{}` to remove", e.device, e.command),
            ));
        }
        return Ok(None);
    }
    let mut reply = base.cloned();
    for conditional in [false, true] {
        let whole: Vec<&(&str, &Edit)> = edits
            .iter()
            .filter(|(_, e)| e.text.is_some() && e.with.is_empty() != conditional)
            .collect();
        if checked && whole.len() > 1 {
            let (name, e) = whole[1];
            let names: Vec<&str> = whole.iter().map(|(n, _)| *n).collect();
            return Err((
                name.to_string(),
                format!(
                    "`{}`'s `{}` is brought whole by {} at once; `with` says which holds",
                    e.device,
                    e.command,
                    names.join(" and ")
                ),
            ));
        }
        if let Some((_, e)) = whole.last() {
            reply = e.text.clone();
        }
    }
    let Some(mut reply) = reply else {
        if let Some((name, e)) = edits.first().filter(|_| checked) {
            return Err((
                name.to_string(),
                format!("`{}` has no `{}` to edit", e.device, e.command),
            ));
        }
        return Ok(None);
    };
    for conditional in [false, true] {
        for (name, e) in edits
            .iter()
            .filter(|(_, e)| e.with.is_empty() != conditional)
        {
            for (from, to) in &e.replace {
                if checked && !reply.contains(from.as_str()) {
                    return Err((
                        name.to_string(),
                        format!(
                            "`{}`'s `{}` has no `{from}` to replace",
                            e.device, e.command
                        ),
                    ));
                }
                reply = reply.replace(from.as_str(), to);
            }
        }
    }
    Ok(Some(reply))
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
    /// (device, name) -> the modulus of each RSA key pair made on it while
    /// it was served. Keys live outside the running configuration, and
    /// outlive a configuration replaced.
    keys: BTreeMap<(String, String), u32>,
}

/// The effects of a network being served, and which are in force: shared by
/// every session of every device.
#[derive(Debug, Default)]
pub struct Effects {
    resolved: Vec<Resolved>,
    /// (effect, why) for each effect left out under a scenario.
    left_out: Vec<(String, String)>,
    state: Mutex<State>,
}

/// A configuration line as compared: single spaces, lowercase.
pub fn normalise(line: &str) -> String {
    line.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

/// A line that opens a configuration context of its own, ending whatever
/// context a trigger was being typed in.
fn opens_context(line: &str) -> bool {
    const OPENERS: [&str; 15] = [
        "interface ",
        "router ",
        "line ",
        "vlan ",
        "route-map ",
        "policy-map ",
        "class-map ",
        "ip access-list ",
        "ipv6 access-list ",
        "ip dhcp pool ",
        "vrf definition ",
        "ip vrf ",
        "key chain ",
        "archive",
        "exit",
    ];
    OPENERS
        .iter()
        .any(|o| line.starts_with(o) || line == o.trim_end())
}

/// A line only global configuration takes. IOS runs a line the current
/// context does not take at global configuration when it can, and the
/// session stays there, so such a line ends the context as an opener does.
/// Its `no` form does the same.
fn is_global(line: &str) -> bool {
    const GLOBAL: [&str; 34] = [
        "hostname ",
        "ip route ",
        "ipv6 route ",
        "username ",
        "enable ",
        "service ",
        "banner ",
        "aaa ",
        "snmp-server ",
        "ntp ",
        "clock ",
        "boot ",
        "crypto ",
        "ip domain",
        "ip name-server ",
        "ip ssh ",
        "ip http ",
        "ip routing",
        "ipv6 unicast-routing",
        "ip default-gateway ",
        "ip dhcp excluded-address ",
        "ip dhcp snooping vlan ",
        "logging host ",
        "logging buffered",
        "logging trap ",
        "logging console",
        "vtp ",
        "errdisable ",
        "cdp run",
        "lldp run",
        "spanning-tree mode ",
        "spanning-tree vlan ",
        "spanning-tree extend ",
        "monitor session ",
    ];
    let line = line.strip_prefix("no ").unwrap_or(line);
    // `spanning-tree portfast default` and the like set the default for
    // every port; without `default` they belong to an interface.
    opens_context(line)
        || GLOBAL
            .iter()
            .any(|g| line.starts_with(g) || line == g.trim_end())
        || (line.starts_with("spanning-tree ") && line.ends_with(" default"))
}

/// Whether `wanted` was completed by the last of `lines`: its first line
/// opened the context and the rest followed in order inside it. An empty
/// line in `lines` is the session leaving configuration mode, and a line
/// only global configuration takes ends the context too.
fn completes(lines: &[String], wanted: &[String]) -> bool {
    let (Some(last), Some(end)) = (lines.last(), wanted.last()) else {
        return false;
    };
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
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return Ok(Vec::new());
        };
        let mut paths: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "yaml"))
            .collect();
        paths.sort();
        let mut out = Vec::new();
        for path in &paths {
            let text = std::fs::read_to_string(path).map_err(|e| LoadError::Io(path.clone(), e))?;
            let mut e: Effect = serde_yaml_ng::from_str(&text)
                .map_err(|err| LoadError::Yaml(path.clone(), err.to_string()))?;
            e.dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
            out.push(e);
        }
        Effects::new(self, &out)?;
        Ok(out)
    }
}

/// `e` read against `network`: its devices, lines and edits, without yet
/// checking that each edit finds its reply and text. `names` are every
/// effect of the network, which `with` and `without` must name.
fn resolve(network: &Network, e: &Effect, names: &[&str]) -> Result<Resolved, LoadError> {
    let bad = |why: String| LoadError::Invalid(format!("effect {}: {why}", e.name));
    resolve_in(network, e, names).map_err(|why| match why {
        Why::Io(path, err) => LoadError::Io(path, err),
        Why::Said(why) => bad(why),
    })
}

enum Why {
    Io(PathBuf, std::io::Error),
    Said(String),
}

impl From<String> for Why {
    fn from(why: String) -> Why {
        Why::Said(why)
    }
}

impl From<&str> for Why {
    fn from(why: &str) -> Why {
        Why::Said(why.to_string())
    }
}

fn resolve_in(network: &Network, e: &Effect, names: &[&str]) -> Result<Resolved, Why> {
    let pairs = network.management_pairs();
    if network.device(&e.when.device).is_none() {
        return Err(format!("no device `{}` in the network", e.when.device).into());
    }
    let trigger: Vec<String> = e
        .when
        .lines
        .iter()
        .map(|l| normalise(l))
        .filter(|l| !l.is_empty())
        .collect();
    if trigger.is_empty() {
        return Err("`when` names no lines".into());
    }
    let undo = match &e.undone_by {
        UndoneBy::Lines { lines } => {
            let lines: Vec<String> = lines
                .iter()
                .map(|l| normalise(l))
                .filter(|l| !l.is_empty())
                .collect();
            if lines.is_empty() {
                return Err("`undone_by` names no lines".into());
            }
            Some(lines)
        }
        UndoneBy::Only(OnlyBy::ConfigureReplace) => None,
    };
    if e.overrides.is_empty() && e.alongside.is_empty() {
        return Err("changes no reply".into());
    }
    for a in &e.alongside {
        if a.overrides.is_empty()
            || (a.with.is_empty() && a.without.is_empty())
            || a.with.iter().any(|w| a.without.contains(w))
        {
            return Err("an `alongside` entry needs overrides, and effects `with` or `without` it, never both for one effect".into());
        }
        for other in a.with.iter().chain(&a.without) {
            if *other == e.name || !names.contains(&other.as_str()) {
                return Err(format!(
                    "`alongside` names `{other}`, which is not another effect of the network"
                )
                .into());
            }
        }
    }
    let mut edits: Vec<Edit> = Vec::new();
    let groups = std::iter::once((&[][..], &[][..], &e.overrides)).chain(
        e.alongside
            .iter()
            .map(|a| (&a.with[..], &a.without[..], &a.overrides)),
    );
    for (with, without, overrides) in groups {
        for o in overrides {
            if network.device(&o.device).is_none() {
                return Err(format!("no device `{}` in the network", o.device).into());
            }
            let Some(command) = &o.command else {
                return Err(format!("an override of `{}` names no command; a device down or refusing is a scenario's", o.device).into());
            };
            if o.down || o.refuse_login {
                return Err("a device down or refusing is a scenario's, not an effect's".into());
            }
            let text = match (&o.text, &o.file) {
                (Some(t), None) => Some(t.clone()),
                (None, Some(f)) => {
                    let path = e.dir.join(f);
                    Some(std::fs::read_to_string(&path).map_err(|err| Why::Io(path.clone(), err))?)
                }
                (None, None) => None,
                (Some(_), Some(_)) => return Err("text or file, not both".into()),
            };
            let text = text.map(|t| rewrite_addresses(&t, &pairs));
            let replace: Vec<(String, String)> = o
                .replace
                .iter()
                .map(|r| {
                    (
                        rewrite_addresses(&r.from, &pairs),
                        rewrite_addresses(&r.to, &pairs),
                    )
                })
                .collect();
            edits.push(Edit {
                device: o.device.clone(),
                key: slug(command),
                command: command.clone(),
                text,
                replace,
                remove: o.remove,
                with: with.to_vec(),
                without: without.to_vec(),
            });
        }
    }
    if e.moves.is_empty() {
        return Err("lists no fact it moves".into());
    }
    for m in &e.moves {
        if m.table.trim().is_empty()
            || m.keys.is_empty()
            || m.keys.iter().any(|k| k.trim().is_empty())
        {
            return Err(format!("a fact it moves on `{}` names no table or key", m.device).into());
        }
        if !edits.iter().any(|x| x.device == m.device) {
            return Err(format!(
                "moves facts on `{}`, whose replies it does not change",
                m.device
            )
            .into());
        }
    }
    Ok(Resolved {
        name: e.name.clone(),
        device: e.when.device.clone(),
        trigger,
        undo,
        edits,
    })
}

/// Every reply the effects edit, laid over `network`'s with every
/// combination of the effects that edit it, or that its edits name, in
/// force, laid in the order they are loaded and in the reverse: each must
/// find its reply and its text, and at most one reply may be brought whole
/// at once.
fn check(network: &Network, resolved: &[Resolved]) -> Result<(), LoadError> {
    let mut replies: Vec<(&str, &str)> = Vec::new();
    for t in resolved.iter().flat_map(Resolved::touched) {
        if !replies.contains(&t) {
            replies.push(t);
        }
    }
    for (device, key) in replies {
        let mut relevant: Vec<usize> = Vec::new();
        for (i, r) in resolved.iter().enumerate() {
            for e in r
                .edits
                .iter()
                .filter(|e| e.device == device && e.key == key)
            {
                if !relevant.contains(&i) {
                    relevant.push(i);
                }
                for other in e.with.iter().chain(&e.without) {
                    if let Some(j) = resolved
                        .iter()
                        .position(|x| &x.name == other)
                        .filter(|j| !relevant.contains(j))
                    {
                        relevant.push(j);
                    }
                }
            }
        }
        relevant.sort();
        if relevant.len() > 12 {
            return Err(LoadError::Invalid(format!(
                "{} effects edit `{device}`'s `{key}`; at most 12 can be checked together",
                relevant.len()
            )));
        }
        let base = network.device(device).and_then(|d| d.replies.get(key));
        for mask in 1u32..(1 << relevant.len()) {
            let set: Vec<usize> = relevant
                .iter()
                .enumerate()
                .filter(|(b, _)| mask & (1 << b) != 0)
                .map(|(_, &i)| i)
                .collect();
            let active: Vec<&str> = set.iter().map(|&i| resolved[i].name.as_str()).collect();
            let edits: Vec<(&str, &Edit)> = set
                .iter()
                .flat_map(|&i| {
                    resolved[i]
                        .edits
                        .iter()
                        .filter(|e| e.device == device && e.key == key && e.holds(&active))
                        .map(move |e| (resolved[i].name.as_str(), e))
                })
                .collect();
            if edits.is_empty() {
                continue;
            }
            // In the order they are laid, and the other way round: no
            // effect's replace may lean on the order the files are named in.
            let mut reversed: Vec<(&str, &Edit)> = Vec::new();
            for &i in set.iter().rev() {
                reversed.extend(edits.iter().filter(|(n, _)| *n == resolved[i].name));
            }
            for order in [&edits, &reversed] {
                lay(order, base, true).map_err(|(name, why)| {
                    let others: Vec<String> = active
                        .iter()
                        .filter(|n| **n != name)
                        .map(|n| format!("effect {n}"))
                        .collect();
                    if others.is_empty() {
                        LoadError::Invalid(format!("effect {name}: {why}"))
                    } else {
                        LoadError::Invalid(format!(
                            "effect {name}: with {} in force, {why}",
                            others.join(", ")
                        ))
                    }
                })?;
            }
        }
    }
    Ok(())
}

impl Effects {
    /// No effects: every reply is the recorded one.
    pub fn none() -> Effects {
        Effects::default()
    }

    /// `effects` laid ready over `network`'s replies. Each must name devices
    /// the network has, and each override a reply the device has (or brings
    /// its own), with every `from` it replaces present in it as the edits
    /// laid before it left it, as a scenario's are checked, whichever of the
    /// other effects that edit the same reply are in force.
    pub fn new(network: &Network, effects: &[Effect]) -> Result<Effects, LoadError> {
        let names: Vec<&str> = effects.iter().map(|e| e.name.as_str()).collect();
        let mut resolved = Vec::new();
        for e in effects {
            resolved.push(resolve(network, e, &names)?);
        }
        check(network, &resolved)?;
        Ok(Effects {
            resolved,
            left_out: Vec::new(),
            state: Mutex::new(State::default()),
        })
    }

    /// `effects` laid ready over `network`, which is `healthy` with a
    /// scenario laid over it. Each is checked against the healthy network as
    /// `new` checks it; one that brings whole a reply the scenario changed,
    /// or does not find its reply or text in the scenario's, is left out.
    pub fn under(
        healthy: &Network,
        network: &Network,
        effects: &[Effect],
    ) -> Result<Effects, LoadError> {
        Effects::new(healthy, effects)?;
        let names: Vec<&str> = effects.iter().map(|e| e.name.as_str()).collect();
        let mut resolved = Vec::new();
        let mut left_out = Vec::new();
        for e in effects {
            let r = resolve(network, e, &names)?;
            let changed = r.edits.iter().find(|x| {
                x.text.is_some()
                    && healthy
                        .device(&x.device)
                        .and_then(|d| d.replies.get(&x.key))
                        != network
                            .device(&x.device)
                            .and_then(|d| d.replies.get(&x.key))
            });
            if let Some(x) = changed {
                left_out.push((
                    r.name.clone(),
                    format!(
                        "it brings `{}`'s `{}` whole, and the scenario changes that reply",
                        x.device, x.command
                    ),
                ));
            } else if let Err(why) = check(network, std::slice::from_ref(&r)) {
                left_out.push((r.name.clone(), why.to_string()));
            } else {
                resolved.push(r);
            }
        }
        check(network, &resolved)?;
        Ok(Effects {
            resolved,
            left_out,
            state: Mutex::new(State::default()),
        })
    }

    /// (effect, why) for each effect left out under the scenario served.
    pub fn left_out(&self) -> &[(String, String)] {
        &self.left_out
    }

    /// The names of the effects in force, in the order they were set off.
    pub fn active(&self) -> Vec<String> {
        self.state
            .lock()
            .map(|s| {
                s.active
                    .iter()
                    .map(|&i| self.resolved[i].name.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// A configuration line was typed on `device`; `lines` is everything its
    /// session typed, normalised, the new line last.
    pub fn typed(&self, device: &str, lines: &[String]) {
        let Ok(mut s) = self.state.lock() else { return };
        for (i, r) in self
            .resolved
            .iter()
            .enumerate()
            .filter(|(_, r)| r.device == device)
        {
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
        let kept: Vec<usize> = s
            .active
            .iter()
            .copied()
            .filter(|&i| self.resolved[i].device == device)
            .collect();
        s.copies
            .insert((device.to_string(), file.to_ascii_lowercase()), kept);
    }

    /// Whether `device` has a copy called `file`.
    pub fn has_copy(&self, device: &str, file: &str) -> bool {
        self.state.lock().is_ok_and(|s| {
            s.copies
                .contains_key(&(device.to_string(), file.to_ascii_lowercase()))
        })
    }

    /// `device`'s running configuration replaced from `file`: its effects
    /// are those in force when the copy was taken. False when there is no
    /// such copy.
    pub fn replaced(&self, device: &str, file: &str) -> bool {
        let Ok(mut s) = self.state.lock() else {
            return false;
        };
        let Some(kept) = s
            .copies
            .get(&(device.to_string(), file.to_ascii_lowercase()))
            .cloned()
        else {
            return false;
        };
        s.active
            .retain(|i| self.resolved[*i].device != device || kept.contains(i));
        for i in kept {
            if !s.active.contains(&i) {
                s.active.push(i);
            }
        }
        true
    }

    /// An RSA key pair named `name` was made on `device`.
    pub fn key_made(&self, device: &str, name: &str, modulus: u32) {
        if let Ok(mut s) = self.state.lock() {
            s.keys
                .insert((device.to_string(), name.to_string()), modulus);
        }
    }

    /// The RSA key pairs of `device`, by name, with their modulus.
    pub fn keys(&self, device: &str) -> Vec<(String, u32)> {
        self.state.lock().map_or_else(
            |_| Vec::new(),
            |s| {
                s.keys
                    .iter()
                    .filter(|((d, _), _)| d == device)
                    .map(|((_, n), m)| (n.clone(), *m))
                    .collect()
            },
        )
    }

    /// The reply to the command `key` on `device` with the effects in force
    /// laid over `base`: `None` when no edit of an effect in force holds
    /// for it, `Some(None)` when one removed it.
    pub fn reply(&self, device: &str, key: &str, base: Option<&String>) -> Option<Option<String>> {
        let s = self.state.lock().ok()?;
        self.laid(&s.active, device, key, base)
    }

    /// The reply to the command `key` on `device` as `configure replace`
    /// from `file` would leave it: the effects of `device` in force when the
    /// copy was taken, every other device's as they are now, laid over
    /// `base`. `None` when there is no such copy, `Some(None)` when the
    /// reply would be gone.
    pub fn reply_as_copied(
        &self,
        device: &str,
        file: &str,
        key: &str,
        base: Option<&String>,
    ) -> Option<Option<String>> {
        let s = self.state.lock().ok()?;
        let kept = s
            .copies
            .get(&(device.to_string(), file.to_ascii_lowercase()))?;
        let mut set: Vec<usize> = s
            .active
            .iter()
            .copied()
            .filter(|&i| self.resolved[i].device != device)
            .collect();
        set.extend(kept.iter().copied());
        Some(match self.laid(&set, device, key, base) {
            Some(laid) => laid,
            None => base.cloned(),
        })
    }

    /// The effects `set` laid over `base`, as [`Self::reply`] says.
    fn laid(
        &self,
        set: &[usize],
        device: &str,
        key: &str,
        base: Option<&String>,
    ) -> Option<Option<String>> {
        let active: Vec<&str> = set
            .iter()
            .map(|&i| self.resolved[i].name.as_str())
            .collect();
        let mut order = set.to_vec();
        order.sort();
        let edits: Vec<(&str, &Edit)> = order
            .iter()
            .flat_map(|&i| {
                self.resolved[i]
                    .edits
                    .iter()
                    .filter(|e| e.device == device && e.key == key && e.holds(&active))
                    .map(move |e| (self.resolved[i].name.as_str(), e))
            })
            .collect();
        if edits.is_empty() {
            return None;
        }
        Some(lay(&edits, base, false).ok().flatten())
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
        assert!(completes(
            &lines(&["interface  GigabitEthernet1/0/3", "  SHUTDOWN"]),
            &want
        ));
        assert!(
            completes(
                &lines(&[
                    "interface GigabitEthernet1/0/3",
                    "description x",
                    "shutdown"
                ]),
                &want
            ),
            "another line of the same context may stand between"
        );
        assert!(
            !completes(
                &lines(&[
                    "interface GigabitEthernet1/0/3",
                    "interface GigabitEthernet1/0/4",
                    "shutdown"
                ]),
                &want
            ),
            "another interface's shutdown"
        );
        assert!(
            !completes(
                &lines(&["interface GigabitEthernet1/0/3", "", "shutdown"]),
                &want
            ),
            "the session left configuration mode between"
        );
        assert!(
            !completes(
                &lines(&[
                    "interface GigabitEthernet1/0/3",
                    "shutdown",
                    "description x"
                ]),
                &want
            ),
            "already counted when it completed"
        );
        assert!(!completes(
            &lines(&["interface GigabitEthernet1/0/3", "no shutdown"]),
            &want
        ));
    }

    #[test]
    fn a_global_configuration_line_ends_the_trigger_s_context() {
        // A line the interface does not take runs at global configuration
        // and leaves the session there, where a bare `shutdown` is refused.
        let want = lines(&["interface GigabitEthernet1/0/3", "shutdown"]);
        for global in [
            "ip route 0.0.0.0 0.0.0.0 192.0.2.1",
            "hostname SW-1",
            "username x privilege 1 secret not-a-real-secret",
            "no interface Vlan99",
            "spanning-tree mode rapid-pvst",
            "spanning-tree portfast default",
            "snmp-server location here",
            "ntp server 192.0.2.5",
            "no ip route 0.0.0.0 0.0.0.0 192.0.2.1",
        ] {
            assert!(
                !completes(
                    &lines(&["interface GigabitEthernet1/0/3", global, "shutdown"]),
                    &want
                ),
                "{global}"
            );
        }
        // Lines an interface takes keep the context open.
        for own in [
            "description USER-PORT",
            "switchport access vlan 10",
            "spanning-tree portfast",
            "spanning-tree bpduguard enable",
            "ip dhcp snooping trust",
            "no ip address",
            "logging event link-status",
            "service-policy input x",
            "ip ospf cost 10",
        ] {
            assert!(
                completes(
                    &lines(&["interface GigabitEthernet1/0/3", own, "shutdown"]),
                    &want
                ),
                "{own}"
            );
        }
    }
}
