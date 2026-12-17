//! The fake FortiGate: FortiOS's `config` / `edit` / `set` hierarchy, a
//! configuration transaction of the session's own (`execute
//! config-transaction start`, `commit`, `abort`), and a save mode
//! (`config system global`, `set cfg-save`): every change saved as it is
//! made, saved only by `execute cfg save`, or, in revert mode, put back to
//! what was saved when the revert timeout runs out on the fake's clock, as
//! the unit's reboot would.
//!
//! Built from Fortinet's CLI reference and administration guide, as the
//! procedure it serves is; none of it is a capture. Its replies to the
//! interface reads are the simulator's branch FortiGate's.

use super::*;

/// `get system status`, which names the FortiGate.
pub(super) const STATUS: &str = "Version: FortiGate-60F v7.2.5,build1517,230606 (GA.F)\r\nVirus-DB: 1.00000(2018-04-09 18:07)\r\nSerial-Number: FGT60FTK00000000\r\nHostname: FGT-FIXTURE\r\nOperation Mode: NAT\r\nCurrent virtual domain: root\r\nMax number of virtual domains: 10\r\n";

/// What FortiOS prints for a command it does not take.
fn parse_error(command: &str) -> String {
    let first = command.split_whitespace().next().unwrap_or(command);
    format!("Command parse error before '{first}'\r\nCommand fail. Return code -61\r\n")
}

/// The running configuration it starts with, as `show` prints it.
pub(super) fn running() -> Vec<String> {
    let community = format!("        set name \"{COMMUNITY}\"");
    [
        "config system global",
        "    set hostname \"FGT-FIXTURE\"",
        "    set timezone \"UTC\"",
        "end",
        "config system interface",
        "    edit \"port1\"",
        "        set ip 192.0.2.10 255.255.255.0",
        "        set allowaccess ping https ssh",
        "        set description \"uplink\"",
        "    next",
        "    edit \"port5\"",
        "        set description \"spare\"",
        "    next",
        "end",
        "config system snmp community",
        "    edit 1",
        community.as_str(),
        "    next",
        "end",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// One session's place in the hierarchy (each `config …` or `edit …` it
/// is inside, outermost first) and its transaction, a workspace of its own
/// that reaches the running configuration only when committed.
#[derive(Clone, Default)]
pub(super) struct Session {
    pub stack: Vec<String>,
    pub txn: Option<Vec<String>>,
}

impl Session {
    /// The prompt: the last word of the block it is in, in brackets.
    pub fn prompt(&self) -> String {
        match self.stack.last() {
            None => "FGT-FIXTURE # ".into(),
            Some(head) => {
                let word = head
                    .split_whitespace()
                    .last()
                    .unwrap_or("")
                    .trim_matches('"');
                format!("FGT-FIXTURE ({word}) # ")
            }
        }
    }
}

/// A block of the hierarchy: its own line, its settings, the blocks in it.
#[derive(Clone, Default)]
struct Node {
    head: String,
    sets: Vec<String>,
    children: Vec<Node>,
}

/// `edit port5` and `edit "port5"` are the same entry.
fn canonical(head: &str) -> String {
    let mut words = head.split_whitespace();
    let first = words.next().unwrap_or("");
    let rest: Vec<String> = words.map(|w| w.trim_matches('"').to_string()).collect();
    match first {
        "edit" => match rest.first() {
            Some(name) if name.parse::<u64>().is_ok() => format!("edit {name}"),
            Some(name) => format!("edit \"{name}\""),
            None => "edit".into(),
        },
        _ => format!("{first} {}", rest.join(" ")),
    }
}

fn parse(lines: &[String]) -> Node {
    let mut stack: Vec<Node> = vec![Node::default()];
    for l in lines.iter().map(|l| l.trim()) {
        let first = l.split_whitespace().next().unwrap_or("");
        match first {
            "config" | "edit" => stack.push(Node {
                head: canonical(l),
                ..Node::default()
            }),
            "end" | "next" if stack.len() > 1 => {
                let done = stack.pop().unwrap_or_default();
                if let Some(top) = stack.last_mut() {
                    top.children.push(done);
                }
            }
            "set" => {
                if let Some(top) = stack.last_mut() {
                    top.sets.push(l.to_string());
                }
            }
            _ => {}
        }
    }
    while stack.len() > 1 {
        let done = stack.pop().unwrap_or_default();
        if let Some(top) = stack.last_mut() {
            top.children.push(done);
        }
    }
    stack.pop().unwrap_or_default()
}

fn render(root: &Node) -> Vec<String> {
    fn walk(n: &Node, depth: usize, out: &mut Vec<String>) {
        let config = n.head.starts_with("config");
        if config && n.sets.is_empty() && n.children.is_empty() {
            return;
        }
        let pad = "    ".repeat(depth);
        out.push(format!("{pad}{}", n.head));
        for s in &n.sets {
            out.push(format!("{pad}    {s}"));
        }
        for c in &n.children {
            walk(c, depth + 1, out);
        }
        out.push(format!("{pad}{}", if config { "end" } else { "next" }));
    }
    let mut out = Vec::new();
    for c in &root.children {
        walk(c, 0, &mut out);
    }
    out
}

/// The block at `path`, made where it is not there yet.
fn at<'n>(root: &'n mut Node, path: &[String]) -> &'n mut Node {
    let mut n = root;
    for head in path {
        let i = match n.children.iter().position(|c| &c.head == head) {
            Some(i) => i,
            None => {
                n.children.push(Node {
                    head: head.clone(),
                    ..Node::default()
                });
                n.children.len() - 1
            }
        };
        n = &mut n.children[i];
    }
    n
}

/// Settings FortiOS keeps only in an encrypted form.
const SECRET_KEYS: &[&str] = &[
    "psksecret",
    "password",
    "passwd",
    "secret",
    "key",
    "ppk-secret",
];

/// The fake's stand-in for FortiOS's encryption of a secret: not the
/// unit's, and never the value itself.
fn encrypted(value: &str) -> String {
    let hex: String = value
        .trim_matches('"')
        .bytes()
        .rev()
        .map(|b| format!("{:02x}", b ^ 0x5a))
        .collect();
    format!("FAKE{hex}==")
}

/// What one configuration line does to the block at `path`.
fn apply(lines: &[String], path: &[String], line: &str) -> Vec<String> {
    let mut root = parse(lines);
    let node = at(&mut root, path);
    let words: Vec<&str> = line.split_whitespace().collect();
    match words.first().copied() {
        Some("set") => {
            // `show` prints a block's settings in an order of its own,
            // whatever order they were set in: one set again keeps its
            // place. A secret set in clear is kept, and shown, in an
            // encrypted form; one set in that form is kept as given.
            let key = words.get(1).copied().unwrap_or("");
            let set = match words.get(2) {
                Some(v) if SECRET_KEYS.contains(&key) && *v != "ENC" => {
                    format!("set {key} ENC {}", encrypted(&words[2..].join(" ")))
                }
                _ => line.trim().to_string(),
            };
            match node
                .sets
                .iter()
                .position(|s| s.split_whitespace().nth(1) == Some(key))
            {
                Some(at) => node.sets[at] = set,
                None => node.sets.push(set),
            }
        }
        Some("append") => {
            // `append <key> <values>` adds to a list setting.
            let key = words.get(1).copied().unwrap_or("");
            let more = words.get(2..).unwrap_or_default().join(" ");
            match node
                .sets
                .iter()
                .position(|s| s.split_whitespace().nth(1) == Some(key))
            {
                Some(at) => node.sets[at] = format!("{} {more}", node.sets[at]),
                None => node.sets.push(format!("set {key} {more}")),
            }
        }
        Some("move") => {
            // `move <entry> before|after <entry>` in a table.
            let name = |w: Option<&&str>| canonical(&format!("edit {}", w.copied().unwrap_or("")));
            let (x, y) = (name(words.get(1)), name(words.get(3)));
            if let Some(xi) = node.children.iter().position(|c| c.head == x) {
                if node.children.iter().any(|c| c.head == y) {
                    let entry = node.children.remove(xi);
                    let yi = node
                        .children
                        .iter()
                        .position(|c| c.head == y)
                        .unwrap_or_default();
                    let at = if words.get(2) == Some(&"after") {
                        yi + 1
                    } else {
                        yi
                    };
                    node.children.insert(at, entry);
                }
            }
        }
        Some("unset") => {
            let key = words.get(1).copied().unwrap_or("");
            node.sets
                .retain(|s| s.split_whitespace().nth(1) != Some(key));
        }
        Some("delete") => {
            let gone = canonical(&format!("edit {}", words[1..].join(" ")));
            node.children.retain(|c| c.head != gone);
        }
        _ => {}
    }
    render(&root)
}

/// The configuration a session's changes go to: its transaction, or the
/// running configuration.
fn target<'a>(s: &'a mut Shared, sess: &'a mut Session) -> &'a mut Vec<String> {
    match sess.txn.as_mut() {
        Some(txn) => txn,
        None => &mut s.running,
    }
}

/// The running configuration moved: saved at once in automatic mode, and
/// in revert mode put back when the revert timeout runs out unless saved
/// first.
fn running_moved(s: &mut Shared) {
    match platform_save_mode(&s.running) {
        Mode::Automatic => s.startup = s.running.clone(),
        Mode::Manual => {}
        Mode::Revert(timeout) => {
            if s.unconfirmed.is_none() && s.running != s.startup {
                let saved = s.startup.clone();
                s.start_timer(
                    saved,
                    Duration::from_secs(u64::from(timeout.unwrap_or(600))),
                );
            }
        }
    }
}

enum Mode {
    Automatic,
    Manual,
    Revert(Option<u32>),
}

/// The save mode, read the way the unit keeps it (the procedure reads it
/// with its own parser; this one is the fake's).
fn platform_save_mode(running: &[String]) -> Mode {
    let root = parse(running);
    let global = root
        .children
        .iter()
        .find(|c| c.head == "config system global");
    let setting = |key: &str| {
        global
            .and_then(|g| {
                g.sets
                    .iter()
                    .find(|s| s.split_whitespace().nth(1) == Some(key))
            })
            .and_then(|s| s.split_whitespace().nth(2))
            .map(|v| v.trim_matches('"').to_string())
    };
    match setting("cfg-save").as_deref() {
        Some("manual") => Mode::Manual,
        Some("revert") => Mode::Revert(setting("cfg-revert-timeout").and_then(|t| t.parse().ok())),
        _ => Mode::Automatic,
    }
}

/// Sets `cfg-save` (and the revert timeout, where given) in the running
/// and the saved configuration both, as a unit set up that way long ago.
pub(super) fn set_save_mode(s: &mut Shared, mode: &str, timeout: Option<u32>) {
    let global = ["config system global".to_string()];
    let mut lines = apply(&s.running, &global, &format!("set cfg-save {mode}"));
    if let Some(t) = timeout {
        lines = apply(&lines, &global, &format!("set cfg-revert-timeout {t}"));
    }
    s.running = lines.clone();
    s.startup = lines;
}

/// The unit's own NICs: the ports `get system interface physical` names.
fn nics() -> Vec<&'static str> {
    include_str!("../../../../crates/corelens-sim/networks/branch-fortigate/fgt-1/get-system-interface-physical.txt")
        .lines()
        .filter_map(|l| l.trim().strip_prefix("==[")?.strip_suffix(']'))
        .collect()
}

/// `get hardware nic`: a heading, then a tab and a name on each line.
fn nic_list() -> String {
    let mut out = String::from("The following NICs are available:\r\n");
    for name in nics() {
        out.push_str(&format!("\t{name}\r\n"));
    }
    out
}

/// `get hardware nic <name>`: one NIC's page, with the address it answers
/// with; `None` for a name the unit does not list. Every address is
/// invented, one per port.
fn nic_page(name: &str) -> Option<String> {
    let at = nics().iter().position(|n| *n == name.trim())?;
    let mac = format!("02:5e:00:00:01:{:02x}", at + 1);
    Some(format!(
        "Description         :FortiASIC NP6XLITE Adapter\r\n\
         Driver Name         :FortiASIC NP6XLITE Driver\r\n\
         Current_HWaddr       {mac}\r\n\
         Permanent_HWaddr     {mac}\r\n\
         ========== Link Status ==========\r\n\
         Admin               :up\r\n\
         netdev status       :up\r\n"
    ))
}

/// The reply to one line on a FortiGate.
pub(super) fn answer(sess: &mut Session, s: &mut Shared, command: &str) -> String {
    let c = command.trim();
    let lower = c.to_ascii_lowercase();
    let first = lower.split_whitespace().next().unwrap_or("");
    if c.is_empty() {
        return String::new();
    }
    if sess.stack.is_empty() {
        if let Some(f) = s.shows.get(&lower).cloned() {
            let running = s.running.clone();
            return f(&running).replace('\n', "\r\n");
        }
        if s.refuse.iter().any(|r| c.contains(r.as_str())) {
            return parse_error(c);
        }
        return match lower.as_str() {
            "show" => render(&parse(&s.running)).iter().map(|l| format!("{l}\r\n")).collect(),
            "get system status" => STATUS.into(),
            // One block of the running configuration, as `show <path>`
            // prints a block of its own: its first and last line alone
            // where nothing in it is set. A path outside the tree's own
            // top-level words (`show version`, which the platform probes
            // send) is refused as the unit refuses it.
            l if l.strip_prefix("show ").is_some_and(|p| {
                matches!(
                    p.split_whitespace().next(),
                    Some(
                        "system"
                            | "firewall"
                            | "router"
                            | "vpn"
                            | "user"
                            | "log"
                            | "switch-controller"
                            | "wireless-controller"
                    )
                )
            }) =>
            {
                let head = canonical(&format!("config {}", &c[5..]));
                let mut root = parse(&s.running);
                root.children.retain(|n| n.head == head);
                let mut lines = render(&root);
                if lines.is_empty() {
                    lines = vec![head, "end".into()];
                }
                lines.iter().map(|l| format!("{l}\r\n")).collect()
            }
            "get system interface physical" => include_str!("../../../../crates/corelens-sim/networks/branch-fortigate/fgt-1/get-system-interface-physical.txt").replace('\n', "\r\n"),
            "get hardware nic" => nic_list(),
            // Its FortiLink aggregate, as a 60F on 7.6.8 lists and
            // describes one.
            "diagnose netlink aggregate list" => include_str!("../../../../crates/corelens-discover/fixtures/fortigate_site/diagnose_netlink_aggregate_list.txt").replace('\n', "\r\n"),
            // The name as the unit spells it: FortiOS names are case
            // sensitive.
            "diagnose netlink aggregate name fortilink" if c.ends_with(" Fortilink") => include_str!("../../../../crates/corelens-discover/fixtures/fortigate_site/diagnose_netlink_aggregate_name_fortilink.txt").replace('\n', "\r\n"),
            // A name the unit does not list is refused as a real one refuses it.
            l if l.starts_with("get hardware nic ") => nic_page(&l["get hardware nic ".len()..])
                .unwrap_or_else(|| "Command fail. Return code -1\r\n".into()),
            "get system interface" => include_str!("../../../../crates/corelens-sim/networks/branch-fortigate/fgt-1/get-system-interface.txt").replace('\n', "\r\n"),
            "execute config-transaction commit" => match sess.txn.take() {
                Some(txn) => {
                    s.running = txn;
                    running_moved(s);
                    String::new()
                }
                None => "No configuration transaction is running.\r\nCommand fail. Return code -1\r\n".into(),
            },
            "execute config-transaction abort" => match sess.txn.take() {
                Some(_) => String::new(),
                None => "No configuration transaction is running.\r\nCommand fail. Return code -1\r\n".into(),
            },
            "execute cfg save" => {
                s.startup = s.running.clone();
                s.stop_timer();
                String::new()
            }
            l if l == "execute config-transaction start" || l.strip_prefix("execute config-transaction start ").is_some_and(|n| n.trim().parse::<u32>().is_ok_and(|n| (1..=60).contains(&n))) => {
                if sess.txn.is_some() {
                    return "A configuration transaction is already running.\r\nCommand fail. Return code -1\r\n".into();
                }
                sess.txn = Some(s.running.clone());
                String::new()
            }
            _ if first == "config" => {
                sess.stack.push(canonical(c));
                String::new()
            }
            _ => parse_error(c),
        };
    }
    // Inside a block.
    if s.refuse.iter().any(|r| c.contains(r.as_str())) {
        return parse_error(c);
    }
    match first {
        "config" | "edit" => {
            let head = canonical(c);
            if first == "edit" {
                let path = sess.stack.clone();
                let lines = target(s, sess).clone();
                let mut root = parse(&lines);
                at(&mut root, &[path, vec![head.clone()]].concat());
                *target(s, sess) = render(&root);
                if sess.txn.is_none() {
                    running_moved(s);
                }
            }
            sess.stack.push(head);
            String::new()
        }
        "next" => {
            if sess.stack.last().is_some_and(|h| h.starts_with("edit")) {
                sess.stack.pop();
            }
            String::new()
        }
        "end" => {
            if sess.stack.last().is_some_and(|h| h.starts_with("edit")) {
                sess.stack.pop();
            }
            sess.stack.pop();
            String::new()
        }
        "set" | "unset" | "delete" | "move" | "append" => {
            if !s.ignore.iter().any(|r| c.contains(r.as_str())) {
                let path = sess.stack.clone();
                let lines = apply(target(s, sess), &path, c);
                *target(s, sess) = lines;
                if sess.txn.is_none() {
                    running_moved(s);
                }
            }
            String::new()
        }
        _ => parse_error(c),
    }
}
